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

// ---------------------------------------------------------------------------
// 0.66.0 · Address book normalization, vCard diff & selective sync (BOOK-01..05)
// ---------------------------------------------------------------------------

use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AvatarSource {
    Server,
    Device,
    LocalOverride,
    None,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddressBookRecord {
    pub contact_id: Option<i64>,
    pub normalized_phone: String,
    pub server_name: Option<String>,
    pub local_alias: Option<String>,
    pub device_name: Option<String>,
    pub avatar_source: AvatarSource,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BookMatchKind {
    Exact { contact_id: i64 },
    Ambiguous { candidate_ids: Vec<i64> },
    New,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BookDiffEntry {
    pub key: String,
    pub normalized_phone: String,
    pub match_kind: BookMatchKind,
    pub proposed_name: String,
    pub approved: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BookApplyResult {
    Applied {
        key: String,
        contact_id: Option<i64>,
    },
    SkippedUnapproved {
        key: String,
    },
    PermissionDenied {
        key: String,
    },
    AmbiguousManualReview {
        key: String,
        candidate_ids: Vec<i64>,
    },
}

pub fn normalize_phone_digits(raw: &str) -> String {
    let digits: String = raw.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.len() == 11 && digits.starts_with('8') {
        format!("+7{}", &digits[1..])
    } else if !digits.is_empty() {
        format!("+{digits}")
    } else {
        String::new()
    }
}

/// Manages local aliases, device entries, vCard diff and explicit approval before sync.
#[derive(Debug, Default)]
pub struct AddressBookStore {
    by_phone: BTreeMap<String, Vec<AddressBookRecord>>,
    aliases_by_id: BTreeMap<i64, String>,
    permission_granted: bool,
}

impl AddressBookStore {
    pub fn new(permission_granted: bool) -> Self {
        Self {
            by_phone: BTreeMap::new(),
            aliases_by_id: BTreeMap::new(),
            permission_granted,
        }
    }

    pub fn set_permission(&mut self, granted: bool) {
        self.permission_granted = granted;
    }

    pub fn upsert_server_contact(&mut self, contact_id: i64, phone: &str, name: impl Into<String>) {
        let norm = normalize_phone_digits(phone);
        let list = self.by_phone.entry(norm.clone()).or_default();
        if let Some(existing) = list.iter_mut().find(|r| r.contact_id == Some(contact_id)) {
            existing.server_name = Some(name.into());
            return;
        }
        list.push(AddressBookRecord {
            contact_id: Some(contact_id),
            normalized_phone: norm,
            server_name: Some(name.into()),
            local_alias: self.aliases_by_id.get(&contact_id).cloned(),
            device_name: None,
            avatar_source: AvatarSource::Server,
        });
    }

    pub fn set_local_alias(&mut self, contact_id: i64, alias: impl Into<String>) {
        let alias = alias.into();
        self.aliases_by_id.insert(contact_id, alias.clone());
        for list in self.by_phone.values_mut() {
            for rec in list.iter_mut().filter(|r| r.contact_id == Some(contact_id)) {
                rec.local_alias = Some(alias.clone());
            }
        }
    }

    pub fn remove_device_entry(&mut self, phone: &str) {
        let norm = normalize_phone_digits(phone);
        if let Some(list) = self.by_phone.get_mut(&norm) {
            for rec in list.iter_mut() {
                rec.device_name = None;
            }
            // Keep server contacts and local aliases intact even when removed from device.
            list.retain(|r| r.contact_id.is_some() || r.local_alias.is_some());
        }
    }

    /// Build a deduplicated diff without auto-merging ambiguous phone matches (`BOOK-02/03`).
    pub fn diff_vcard_import(&self, entries: &[(String, String)]) -> Vec<BookDiffEntry> {
        let mut seen = BTreeSet::new();
        let mut diff = Vec::new();
        for (raw_phone, name) in entries {
            let norm = normalize_phone_digits(raw_phone);
            if norm.is_empty() || !seen.insert(norm.clone()) {
                continue;
            }
            let match_kind = match self.by_phone.get(&norm) {
                Some(list) if list.len() > 1 => BookMatchKind::Ambiguous {
                    candidate_ids: list.iter().filter_map(|r| r.contact_id).collect(),
                },
                Some(list) if list.len() == 1 => match list[0].contact_id {
                    Some(id) => BookMatchKind::Exact { contact_id: id },
                    None => BookMatchKind::New,
                },
                _ => BookMatchKind::New,
            };
            diff.push(BookDiffEntry {
                key: norm.clone(),
                normalized_phone: norm,
                match_kind,
                proposed_name: name.clone(),
                approved: false,
            });
        }
        diff
    }

    /// Apply only user-approved non-ambiguous entries when permission is granted (`BOOK-04`).
    pub fn apply_selected(&mut self, diff: &[BookDiffEntry]) -> Vec<BookApplyResult> {
        let mut out = Vec::with_capacity(diff.len());
        for entry in diff {
            if !entry.approved {
                out.push(BookApplyResult::SkippedUnapproved {
                    key: entry.key.clone(),
                });
                continue;
            }
            if !self.permission_granted {
                out.push(BookApplyResult::PermissionDenied {
                    key: entry.key.clone(),
                });
                continue;
            }
            match &entry.match_kind {
                BookMatchKind::Ambiguous { candidate_ids } => {
                    out.push(BookApplyResult::AmbiguousManualReview {
                        key: entry.key.clone(),
                        candidate_ids: candidate_ids.clone(),
                    });
                }
                BookMatchKind::Exact { contact_id } => {
                    let list = self
                        .by_phone
                        .entry(entry.normalized_phone.clone())
                        .or_default();
                    if let Some(rec) = list.iter_mut().find(|r| r.contact_id == Some(*contact_id)) {
                        rec.device_name = Some(entry.proposed_name.clone());
                    }
                    out.push(BookApplyResult::Applied {
                        key: entry.key.clone(),
                        contact_id: Some(*contact_id),
                    });
                }
                BookMatchKind::New => {
                    self.by_phone
                        .entry(entry.normalized_phone.clone())
                        .or_default()
                        .push(AddressBookRecord {
                            contact_id: None,
                            normalized_phone: entry.normalized_phone.clone(),
                            server_name: None,
                            local_alias: None,
                            device_name: Some(entry.proposed_name.clone()),
                            avatar_source: AvatarSource::Device,
                        });
                    out.push(BookApplyResult::Applied {
                        key: entry.key.clone(),
                        contact_id: None,
                    });
                }
            }
        }
        out
    }

    pub fn export_selected_vcard(&self, phones: &[&str]) -> String {
        let mut out = String::new();
        for raw in phones {
            let norm = normalize_phone_digits(raw);
            if let Some(list) = self.by_phone.get(&norm) {
                for rec in list {
                    let display = rec
                        .local_alias
                        .as_deref()
                        .or(rec.server_name.as_deref())
                        .or(rec.device_name.as_deref())
                        .unwrap_or("Unknown");
                    out.push_str(&format!(
                        "BEGIN:VCARD\nVERSION:3.0\nFN:{display}\nTEL:{}\nEND:VCARD\n",
                        rec.normalized_phone
                    ));
                }
            }
        }
        out
    }

    pub fn records_for_phone(&self, phone: &str) -> &[AddressBookRecord] {
        let norm = normalize_phone_digits(phone);
        self.by_phone.get(&norm).map(Vec::as_slice).unwrap_or(&[])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn book_01_05_dedups_blocks_ambiguous_merge_and_preserves_alias() {
        let mut book = AddressBookStore::new(true);
        book.upsert_server_contact(1, "8 (999) 111-22-33", "Alice");
        book.upsert_server_contact(2, "+79991112233", "Alice Dup");
        book.upsert_server_contact(3, "+7 999 444-55-66", "Bob");
        book.set_local_alias(3, "Bobby");

        let incoming = vec![
            ("+7 999 111-22-33".into(), "Alice Imported".into()),
            ("89991112233".into(), "Alice Dup Imported".into()),
            ("+79994445566".into(), "Bob Device".into()),
        ];
        let mut diff = book.diff_vcard_import(&incoming);
        assert_eq!(diff.len(), 2); // Deduplicated normalized phone
        assert!(matches!(
            diff[0].match_kind,
            BookMatchKind::Ambiguous { .. }
        ));
        diff[0].approved = true;
        diff[1].approved = true;

        let results = book.apply_selected(&diff);
        assert!(matches!(
            results[0],
            BookApplyResult::AmbiguousManualReview { .. }
        ));
        assert!(matches!(
            results[1],
            BookApplyResult::Applied {
                contact_id: Some(3),
                ..
            }
        ));

        // Removing device entry preserves server contact and local alias.
        book.remove_device_entry("+79994445566");
        let bob = &book.records_for_phone("+79994445566")[0];
        assert_eq!(bob.local_alias.as_deref(), Some("Bobby"));
        assert!(bob.device_name.is_none());

        // Permission denied blocks network/device writes.
        book.set_permission(false);
        let denied = book.apply_selected(&diff);
        assert!(matches!(
            denied[1],
            BookApplyResult::PermissionDenied { .. }
        ));
    }
}
