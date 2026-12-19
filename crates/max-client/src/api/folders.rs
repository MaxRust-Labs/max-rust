use max_proto::payload::{
    FoldersDeleteRequest, FoldersGetByIdRequest, FoldersGetRequest, FoldersGetResponse,
    FoldersReorderRequest, FoldersUpdateRequest, FoldersUpdateResponse,
};
use max_proto::Opcode;

use crate::cache::dedup_folder_order;
use crate::error::ClientError;
use crate::MaxClient;

/// Folder synchronization and management API.
///
/// Protocol capability note (`L04`): `CONFIG (22)`, `CHAT_PERSONAL_CONFIG (61)`, and
/// `NOTIF_CONFIG (134)` notification-setting opcodes are not yet modeled with confirmed
/// payloads in `max-proto`; callers must not assume unverified mute/exception fields.
pub struct FoldersApi<'a> {
    client: &'a MaxClient,
}

impl<'a> FoldersApi<'a> {
    pub(crate) fn new(client: &'a MaxClient) -> Self {
        Self { client }
    }

    pub async fn list(&self, folder_sync: i64) -> Result<FoldersGetResponse, ClientError> {
        let req = FoldersGetRequest { folder_sync };
        let resp: FoldersGetResponse = self.client.raw_rpc(Opcode::FoldersGet, &req).await?;
        let changed = self.apply_folder_state(resp.folder_sync, &resp.folders, &resp.folders_order);
        if changed {
            self.persist_cache_folders().await?;
        }
        Ok(resp)
    }

    pub async fn get_by_ids(
        &self,
        folder_ids: Vec<String>,
    ) -> Result<FoldersGetResponse, ClientError> {
        let req = FoldersGetByIdRequest { folder_ids };
        let resp: FoldersGetResponse = self.client.raw_rpc(Opcode::FoldersGetById, &req).await?;
        {
            let mut cache = self.client.shared.cache.write().unwrap();
            for folder in &resp.folders {
                if let Some(pos) = cache.folders.iter().position(|f| f.id == folder.id) {
                    cache.folders[pos] = folder.clone();
                } else {
                    cache.folders.push(folder.clone());
                }
            }
            if !resp.folders_order.is_empty() {
                cache.folders_order = dedup_folder_order(&resp.folders_order);
            }
            if resp.folder_sync != 0 {
                cache.folder_sync = resp.folder_sync;
            }
        }
        self.persist_cache_folders().await?;
        Ok(resp)
    }

    pub async fn update(
        &self,
        req: FoldersUpdateRequest,
    ) -> Result<FoldersUpdateResponse, ClientError> {
        let resp: FoldersUpdateResponse = self.client.raw_rpc(Opcode::FoldersUpdate, &req).await?;
        if !resp.folders.is_empty() || resp.folder_sync != 0 {
            if self.apply_folder_state(resp.folder_sync, &resp.folders, &resp.folders_order) {
                self.persist_cache_folders().await?;
            }
        } else if let Some(folder) = &resp.folder {
            {
                let mut cache = self.client.shared.cache.write().unwrap();
                if let Some(pos) = cache.folders.iter().position(|f| f.id == folder.id) {
                    cache.folders[pos] = folder.clone();
                } else {
                    cache.folders.push(folder.clone());
                    if !cache.folders_order.contains(&folder.id) {
                        cache.folders_order.push(folder.id.clone());
                    }
                }
            }
            self.persist_cache_folders().await?;
        }
        Ok(resp)
    }

    pub async fn reorder(
        &self,
        folders_order: Vec<String>,
        folder_sync: Option<i64>,
    ) -> Result<FoldersUpdateResponse, ClientError> {
        let deduped_req_order = dedup_folder_order(&folders_order);
        let req = FoldersReorderRequest {
            folders_order: deduped_req_order.clone(),
            folder_sync,
        };
        let resp: FoldersUpdateResponse = self.client.raw_rpc(Opcode::FoldersReorder, &req).await?;
        if !resp.folders.is_empty() || !resp.folders_order.is_empty() {
            if self.apply_folder_state(resp.folder_sync, &resp.folders, &resp.folders_order) {
                self.persist_cache_folders().await?;
            }
        } else {
            {
                let mut cache = self.client.shared.cache.write().unwrap();
                cache.folders_order = deduped_req_order;
                if resp.folder_sync != 0 {
                    cache.folder_sync = resp.folder_sync;
                }
            }
            self.persist_cache_folders().await?;
        }
        Ok(resp)
    }

    pub async fn delete(
        &self,
        folder_ids: Vec<String>,
    ) -> Result<FoldersUpdateResponse, ClientError> {
        let req = FoldersDeleteRequest {
            folder_ids: folder_ids.clone(),
        };
        let resp: FoldersUpdateResponse = self.client.raw_rpc(Opcode::FoldersDelete, &req).await?;
        if !resp.folders.is_empty() || resp.folder_sync != 0 {
            if self.apply_folder_state(resp.folder_sync, &resp.folders, &resp.folders_order) {
                self.persist_cache_folders().await?;
            }
        } else {
            {
                let mut cache = self.client.shared.cache.write().unwrap();
                cache.folders.retain(|f| !folder_ids.contains(&f.id));
                cache.folders_order.retain(|id| !folder_ids.contains(id));
            }
            self.persist_cache_folders().await?;
        }
        Ok(resp)
    }

    fn apply_folder_state(
        &self,
        folder_sync: i64,
        folders: &[max_proto::payload::Folder],
        folders_order: &[String],
    ) -> bool {
        let mut cache = self.client.shared.cache.write().unwrap();
        if folders.is_empty() && !cache.folders.is_empty() && folder_sync == cache.folder_sync {
            return false;
        }
        cache.folder_sync = folder_sync;
        if !folders.is_empty() || folders_order.is_empty() {
            cache.folders = folders.to_vec();
        }
        if !folders_order.is_empty() || cache.folders.is_empty() {
            cache.folders_order = dedup_folder_order(folders_order);
        }
        true
    }

    async fn persist_cache_folders(&self) -> Result<(), ClientError> {
        #[cfg(feature = "sqlite")]
        if let Some(sqlite) = self.client.shared.sqlite.clone() {
            let (sync, all_folders, order) = {
                let cache = self.client.shared.cache.read().unwrap();
                (
                    cache.folder_sync,
                    cache.folders.clone(),
                    cache.folders_order.clone(),
                )
            };
            sqlite.save_folders(sync, &all_folders, &order).await?;
        }
        Ok(())
    }
}
