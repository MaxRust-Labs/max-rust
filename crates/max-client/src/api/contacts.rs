use max_proto::payload::{
    Contact, ContactInfoByPhoneRequest, ContactInfoByPhoneResponse, ContactInfoRequest,
    ContactInfoResponse, ContactListRequest, ContactListResponse, ContactPresenceRequest,
    ContactPresenceResponse, ContactUpdateRequest, ContactUpdateResponse, ContactsSyncRequest,
    ContactsSyncResponse, SyncAddressBookRequest, SyncAddressBookResponse,
};
use max_proto::Opcode;

use crate::error::ClientError;
use crate::MaxClient;

const CONTACT_CHUNK_SIZE: usize = 50;

// Draining marks IDs as requested. Return the unfinished suffix on RPC
// failure or cancellation, without losing IDs discovered during the await.
struct PendingLookups<'a> {
    client: &'a MaxClient,
    batches: std::collections::VecDeque<Vec<i64>>,
}

impl Drop for PendingLookups<'_> {
    fn drop(&mut self) {
        if self.batches.is_empty() {
            return;
        }
        let mut cache = self
            .client
            .cache()
            .write()
            .unwrap_or_else(|e| e.into_inner());
        for id in self.batches.drain(..).flatten() {
            if !cache.contacts.contains_key(&id) {
                cache.pending_contact_ids.push(id);
            }
        }
    }
}

pub struct ContactsApi<'a> {
    client: &'a MaxClient,
}

impl<'a> ContactsApi<'a> {
    pub(crate) fn new(client: &'a MaxClient) -> Self {
        Self { client }
    }

    pub async fn sync(&self, contacts_sync: i64) -> Result<ContactsSyncResponse, ClientError> {
        let req = ContactsSyncRequest { contacts_sync };
        let resp: ContactsSyncResponse = self.client.raw_rpc(Opcode::Login2, &req).await?;
        {
            let mut cache = self.client.shared.cache.write().unwrap();
            cache.apply_contacts(resp.contacts.clone());
            cache.apply_presence_map(resp.presence.clone());
        }
        #[cfg(feature = "sqlite")]
        if let Some(sqlite) = self.client.shared.sqlite.clone() {
            crate::runtime::report_storage_error(
                &self.client.shared,
                "upsert_contacts",
                sqlite.upsert_contacts(&resp.contacts).await,
            );
        }
        Ok(resp)
    }

    /// Fetch contacts by ID (`CONTACT_INFO (32)`), automatically chunking into batches of 50.
    pub async fn get(&self, contact_ids: &[i64]) -> Result<Vec<Contact>, ClientError> {
        if contact_ids.is_empty() {
            return Ok(Vec::new());
        }
        let mut all = Vec::with_capacity(contact_ids.len());
        for chunk in contact_ids.chunks(CONTACT_CHUNK_SIZE) {
            let req = ContactInfoRequest {
                contact_ids: chunk.to_vec(),
                chat_id: None,
            };
            let resp: ContactInfoResponse = self.client.raw_rpc(Opcode::ContactInfo, &req).await?;
            self.client
                .shared
                .cache
                .write()
                .unwrap()
                .apply_contacts(resp.contacts.clone());
            #[cfg(feature = "sqlite")]
            if let Some(sqlite) = self.client.shared.sqlite.clone() {
                crate::runtime::report_storage_error(
                    &self.client.shared,
                    "upsert_contacts",
                    sqlite.upsert_contacts(&resp.contacts).await,
                );
            }
            all.extend(resp.contacts);
        }
        Ok(all)
    }

    /// Resolve any unknown contact IDs currently queued in `ClientCache`.
    pub async fn resolve_missing_from_cache(&self) -> Result<Vec<Contact>, ClientError> {
        let batches = self
            .client
            .shared
            .cache
            .write()
            .unwrap()
            .drain_unknown_contact_batches();
        let mut all = Vec::new();
        let mut pending = PendingLookups {
            client: self.client,
            batches: batches.into(),
        };
        while let Some(batch) = pending.batches.front() {
            all.extend(self.get(batch).await?);
            pending.batches.pop_front();
        }
        Ok(all)
    }

    pub async fn find_by_phone(
        &self,
        phone: impl Into<String>,
    ) -> Result<Option<Contact>, ClientError> {
        let req = ContactInfoByPhoneRequest {
            phone: phone.into(),
        };
        let resp: ContactInfoByPhoneResponse = self
            .client
            .raw_rpc(Opcode::ContactInfoByPhone, &req)
            .await?;
        if let Some(c) = &resp.contact {
            self.client
                .shared
                .cache
                .write()
                .unwrap()
                .apply_contacts(vec![c.clone()]);
            #[cfg(feature = "sqlite")]
            if let Some(sqlite) = self.client.shared.sqlite.clone() {
                crate::runtime::report_storage_error(
                    &self.client.shared,
                    "upsert_contact",
                    sqlite.upsert_contact(c).await,
                );
            }
        }
        Ok(resp.contact)
    }

    pub async fn add(
        &self,
        contact_id: i64,
        first_name: Option<String>,
        last_name: Option<String>,
    ) -> Result<ContactUpdateResponse, ClientError> {
        let req = ContactUpdateRequest::add(contact_id, first_name, last_name);
        self.update(req).await
    }

    async fn update(
        &self,
        req: ContactUpdateRequest,
    ) -> Result<ContactUpdateResponse, ClientError> {
        let resp: ContactUpdateResponse = self.client.raw_rpc(Opcode::ContactUpdate, &req).await?;
        if let Some(c) = &resp.contact {
            self.client
                .shared
                .cache
                .write()
                .unwrap()
                .apply_contacts(vec![c.clone()]);
            #[cfg(feature = "sqlite")]
            if let Some(sqlite) = self.client.shared.sqlite.clone() {
                crate::runtime::report_storage_error(
                    &self.client.shared,
                    "upsert_contact",
                    sqlite.upsert_contact(c).await,
                );
            }
        }
        Ok(resp)
    }

    pub async fn remove(&self, contact_id: i64) -> Result<ContactUpdateResponse, ClientError> {
        let req = ContactUpdateRequest::remove(contact_id);
        self.update(req).await
    }

    pub async fn block(&self, contact_id: i64) -> Result<ContactUpdateResponse, ClientError> {
        let req = ContactUpdateRequest::block(contact_id);
        self.update(req).await
    }

    pub async fn unblock(&self, contact_id: i64) -> Result<ContactUpdateResponse, ClientError> {
        let req = ContactUpdateRequest::unblock(contact_id);
        self.update(req).await
    }

    /// Read one server page. Missing entries on a page do not imply unblocking.
    pub async fn blocked_list(
        &self,
        from: Option<i32>,
        count: i32,
    ) -> Result<ContactListResponse, ClientError> {
        let req = ContactListRequest::blocked(from, count);
        self.client.raw_rpc(Opcode::ContactList, &req).await
    }

    pub async fn presence(
        &self,
        contact_ids: Vec<i64>,
    ) -> Result<ContactPresenceResponse, ClientError> {
        let req = ContactPresenceRequest { contact_ids };
        let resp: ContactPresenceResponse =
            self.client.raw_rpc(Opcode::ContactPresence, &req).await?;
        self.client
            .shared
            .cache
            .write()
            .unwrap()
            .apply_presence_map(resp.presence.clone());
        Ok(resp)
    }

    /// Synchronize contacts explicitly via `SYNC (21)` (`t1h.java:303`).
    /// Never sets `reset_contacts: true` unless explicitly requested by the caller.
    pub async fn sync_address_book(
        &self,
        contact_list: std::collections::BTreeMap<String, Vec<String>>,
        reset_contacts: bool,
    ) -> Result<SyncAddressBookResponse, ClientError> {
        let req = SyncAddressBookRequest {
            contact_list,
            reset_contacts: reset_contacts.then_some(true),
        };
        let resp: SyncAddressBookResponse = self.client.raw_rpc(Opcode::Sync, &req).await?;
        if !resp.contacts.is_empty() {
            self.client
                .shared
                .cache
                .write()
                .unwrap_or_else(|e| e.into_inner())
                .apply_contacts(resp.contacts.clone());
        }
        Ok(resp)
    }

    // --- 0.38.0 · Contact rename, photos & photo removal (OP-01) ---

    /// Rename an existing contact via `CONTACT_UPDATE (34)` (`action: "UPDATE"`, `OP-01`).
    /// On RPC error, existing contact name in memory and SQLite is preserved unchanged.
    pub async fn rename(
        &self,
        contact_id: i64,
        first_name: impl Into<String>,
        last_name: Option<String>,
    ) -> Result<ContactUpdateResponse, ClientError> {
        let req = ContactUpdateRequest::rename(contact_id, first_name, last_name);
        let resp: ContactUpdateResponse = self.client.raw_rpc(Opcode::ContactUpdate, &req).await?;
        if let Some(c) = &resp.contact {
            self.client
                .shared
                .cache
                .write()
                .unwrap_or_else(|e| e.into_inner())
                .apply_contacts(vec![c.clone()]);
            #[cfg(feature = "sqlite")]
            if let Some(sqlite) = self.client.shared.sqlite.clone() {
                crate::runtime::report_storage_error(
                    &self.client.shared,
                    "upsert_contact",
                    sqlite.upsert_contact(c).await,
                );
            }
        }
        Ok(resp)
    }

    /// Fetch profile photos of a contact via `CONTACT_PHOTOS (39)` (`OP-01`).
    pub async fn photos(
        &self,
        contact_id: i64,
        from: i64,
        count: i64,
    ) -> Result<max_proto::payload::ContactPhotosResponse, ClientError> {
        let req = max_proto::payload::ContactPhotosRequest {
            contact_id,
            from,
            count,
        };
        self.client.raw_rpc(Opcode::ContactPhotos, &req).await
    }

    /// Remove a contact/profile photo by ID via `REMOVE_CONTACT_PHOTO (43)` (`OP-01`).
    pub async fn remove_photo(&self, photo_id: i64) -> Result<(), ClientError> {
        let req = max_proto::payload::RemoveContactPhotoRequest { photo_id };
        self.client
            .raw_rpc_unit(Opcode::RemoveContactPhoto, &req)
            .await
    }
}
