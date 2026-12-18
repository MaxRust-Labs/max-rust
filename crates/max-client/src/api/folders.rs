use max_proto::payload::{
    FoldersDeleteRequest, FoldersGetByIdRequest, FoldersGetRequest, FoldersGetResponse,
    FoldersReorderRequest, FoldersUpdateRequest, FoldersUpdateResponse,
};
use max_proto::Opcode;

use crate::error::ClientError;
use crate::MaxClient;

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
        self.apply_folder_state(resp.folder_sync, &resp.folders, &resp.folders_order);
        Ok(resp)
    }

    pub async fn get_by_ids(
        &self,
        folder_ids: Vec<String>,
    ) -> Result<FoldersGetResponse, ClientError> {
        let req = FoldersGetByIdRequest { folder_ids };
        let resp: FoldersGetResponse = self.client.raw_rpc(Opcode::FoldersGetById, &req).await?;
        #[cfg(feature = "sqlite")]
        let (sync, all_folders, order) = {
            let mut cache = self.client.shared.cache.write().unwrap();
            for folder in &resp.folders {
                if let Some(pos) = cache.folders.iter().position(|f| f.id == folder.id) {
                    cache.folders[pos] = folder.clone();
                } else {
                    cache.folders.push(folder.clone());
                }
            }
            if !resp.folders_order.is_empty() {
                cache.folders_order = resp.folders_order.clone();
            }
            if resp.folder_sync != 0 {
                cache.folder_sync = resp.folder_sync;
            }
            (cache.folder_sync, cache.folders.clone(), cache.folders_order.clone())
        };
        #[cfg(not(feature = "sqlite"))]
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
                cache.folders_order = resp.folders_order.clone();
            }
            if resp.folder_sync != 0 {
                cache.folder_sync = resp.folder_sync;
            }
        }
        #[cfg(feature = "sqlite")]
        if let Some(sqlite) = self.client.shared.sqlite.clone() {
            sqlite.save_folders(sync, &all_folders, &order).await?;
        }
        Ok(resp)
    }

    pub async fn update(
        &self,
        req: FoldersUpdateRequest,
    ) -> Result<FoldersUpdateResponse, ClientError> {
        let resp: FoldersUpdateResponse = self.client.raw_rpc(Opcode::FoldersUpdate, &req).await?;
        if !resp.folders.is_empty() || resp.folder_sync != 0 {
            self.apply_folder_state(resp.folder_sync, &resp.folders, &resp.folders_order);
        } else if let Some(folder) = &resp.folder {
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
        Ok(resp)
    }

    pub async fn reorder(
        &self,
        folders_order: Vec<String>,
        folder_sync: Option<i64>,
    ) -> Result<FoldersUpdateResponse, ClientError> {
        let req = FoldersReorderRequest {
            folders_order: folders_order.clone(),
            folder_sync,
        };
        let resp: FoldersUpdateResponse = self.client.raw_rpc(Opcode::FoldersReorder, &req).await?;
        if !resp.folders.is_empty() || !resp.folders_order.is_empty() {
            self.apply_folder_state(resp.folder_sync, &resp.folders, &resp.folders_order);
        } else {
            self.client.shared.cache.write().unwrap().folders_order = folders_order;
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
            self.apply_folder_state(resp.folder_sync, &resp.folders, &resp.folders_order);
        } else {
            let mut cache = self.client.shared.cache.write().unwrap();
            cache.folders.retain(|f| !folder_ids.contains(&f.id));
            cache.folders_order.retain(|id| !folder_ids.contains(id));
        }
        Ok(resp)
    }

    fn apply_folder_state(
        &self,
        folder_sync: i64,
        folders: &[max_proto::payload::Folder],
        folders_order: &[String],
    ) {
        let mut cache = self.client.shared.cache.write().unwrap();
        if folders.is_empty() && !cache.folders.is_empty() && folder_sync == cache.folder_sync {
            return;
        }
        cache.folder_sync = folder_sync;
        cache.folders = folders.to_vec();
        cache.folders_order = folders_order.to_vec();
    }
}
