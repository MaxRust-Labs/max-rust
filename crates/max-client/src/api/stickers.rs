use std::io::Read;

use flate2::read::GzDecoder;
use max_proto::payload::{
    AssetsAddRequest, AssetsGetByIdsRequest, AssetsGetRequest, AssetsGetResponse,
    AssetsListModifyRequest, AssetsModifyResponse, AssetsMoveRequest, AssetsRemoveRequest,
    AssetsSyncRequest, AssetsSyncResponse, LottieAsset, StickerCreateRequest,
    StickerCreateResponse, StickerSuggestRequest, StickerSuggestResponse, StickerUploadRequest,
    StickerUploadResponse,
};
use max_proto::Opcode;

use crate::error::ClientError;
use crate::MaxClient;

/// Stickers & animated `rlottie` / TGS asset APIs (`client.stickers()`).
pub struct StickersApi<'a> {
    client: &'a MaxClient,
}

impl<'a> StickersApi<'a> {
    pub(crate) fn new(client: &'a MaxClient) -> Self {
        Self { client }
    }

    pub async fn suggest(
        &self,
        query: impl Into<String>,
        count: Option<i32>,
    ) -> Result<StickerSuggestResponse, ClientError> {
        let req = StickerSuggestRequest {
            query: query.into(),
            count,
        };
        self.client.raw_rpc(Opcode::StickerSuggest, &req).await
    }

    pub async fn create(
        &self,
        req: StickerCreateRequest,
    ) -> Result<StickerCreateResponse, ClientError> {
        self.client.raw_rpc(Opcode::StickerCreate, &req).await
    }

    pub async fn request_upload(
        &self,
        count: i32,
        sticker_set_id: Option<i64>,
        lottie: Option<bool>,
    ) -> Result<StickerUploadResponse, ClientError> {
        let req = StickerUploadRequest {
            count,
            sticker_set_id,
            lottie,
        };
        self.client.raw_rpc(Opcode::StickerUpload, &req).await
    }

    pub async fn assets(
        &self,
        asset_type: Option<String>,
        sync: Option<i64>,
        count: Option<i32>,
    ) -> Result<AssetsGetResponse, ClientError> {
        let req = AssetsGetRequest {
            asset_type,
            sync,
            count,
        };
        self.client.raw_rpc(Opcode::AssetsGet, &req).await
    }

    pub async fn sets_by_ids(
        &self,
        ids: Vec<i64>,
        asset_type: Option<String>,
    ) -> Result<AssetsGetResponse, ClientError> {
        let req = AssetsGetByIdsRequest { asset_type, ids };
        self.client.raw_rpc(Opcode::AssetsGetByIds, &req).await
    }

    #[cfg(feature = "media")]
    pub async fn upload_bytes(
        &self,
        filename: &str,
        bytes: Vec<u8>,
        sticker_set_id: Option<i64>,
        lottie: Option<bool>,
    ) -> Result<(i64, Option<String>), ClientError> {
        let upload = self.request_upload(1, sticker_set_id, lottie).await?;
        let target_url = upload
            .info
            .first()
            .map(|i| i.url.clone())
            .or(upload.url)
            .ok_or_else(|| ClientError::Http("STICKER_UPLOAD returned no upload URL".to_owned()))?;
        crate::api::media::validate_http_url(&target_url)?;
        let sticker_id = upload.info.first().map(|i| i.sticker_id).unwrap_or(0);
        let token = upload.info.first().and_then(|i| i.token.clone());

        let part = reqwest::multipart::Part::bytes(bytes).file_name(filename.to_owned());
        let form = reqwest::multipart::Form::new().part("file", part);
        let resp = self
            .client
            .media()
            .http_client()?
            .post(&target_url)
            .multipart(form)
            .send()
            .await
            .map_err(|e| ClientError::Http(e.to_string()))?;
        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(ClientError::Http(format!("HTTP {status}: {body}")));
        }
        Ok((sticker_id, token))
    }

    #[cfg(feature = "media")]
    pub async fn download_lottie(&self, url: &str) -> Result<LottieAsset, ClientError> {
        let mut bytes = Vec::new();
        let limits = crate::api::media::TransferLimits {
            max_bytes: MAX_LOTTIE_UNCOMPRESSED_BYTES,
            ..Default::default()
        };
        self.client
            .media()
            .download_url_to_writer(url, &mut bytes, limits)
            .await?;
        decode_lottie_bytes(&bytes)
    }

    /// Synchronize sticker/emoji sets via `ASSETS_SYNC (30)` (`i2e.java:230`).
    pub async fn sync(&self, updates_sync: Vec<i64>) -> Result<AssetsSyncResponse, ClientError> {
        if updates_sync.is_empty() {
            return Err(ClientError::InvalidArgument(
                "updates_sync must not be empty".into(),
            ));
        }
        let req = AssetsSyncRequest { updates_sync };
        self.client.raw_rpc(Opcode::AssetsSync, &req).await
    }

    /// Add an asset set via `ASSETS_ADD (29)` (`i2e.java:170`).
    pub async fn add_asset(
        &self,
        asset_type: impl Into<String>,
        id: i64,
    ) -> Result<AssetsModifyResponse, ClientError> {
        if id == 0 {
            return Err(ClientError::InvalidArgument("id must be non-zero".into()));
        }
        let req = AssetsAddRequest {
            asset_type: asset_type.into(),
            id,
        };
        self.client.raw_rpc(Opcode::AssetsAdd, &req).await
    }

    /// Remove asset sets via `ASSETS_REMOVE (259)` (`i2e.java:205`).
    pub async fn remove_assets(
        &self,
        asset_type: impl Into<String>,
        ids: Vec<i64>,
    ) -> Result<AssetsModifyResponse, ClientError> {
        if ids.is_empty() {
            return Err(ClientError::InvalidArgument("ids must not be empty".into()));
        }
        let req = AssetsRemoveRequest {
            asset_type: asset_type.into(),
            ids,
        };
        self.client.raw_rpc(Opcode::AssetsRemove, &req).await
    }

    /// Reorder an asset set via `ASSETS_MOVE (260)` (`y60.java:35`).
    pub async fn move_asset(
        &self,
        asset_type: impl Into<String>,
        id: i64,
        prev_id: Option<i64>,
        position: Option<i32>,
    ) -> Result<AssetsModifyResponse, ClientError> {
        if id == 0 {
            return Err(ClientError::InvalidArgument("id must be non-zero".into()));
        }
        if prev_id.unwrap_or(0) <= 0 && position.unwrap_or(-1) < 0 {
            return Err(ClientError::InvalidArgument(
                "prev_id or position must be set".into(),
            ));
        }
        let req = AssetsMoveRequest {
            asset_type: asset_type.into(),
            id,
            prev_id: prev_id.filter(|&p| p > 0),
            position: if prev_id.unwrap_or(0) > 0 {
                None
            } else {
                position
            },
        };
        self.client.raw_rpc(Opcode::AssetsMove, &req).await
    }

    /// Replace/reorder an asset list via `ASSETS_LIST_MODIFY (261)` (`w60.java:32`).
    pub async fn modify_asset_list(
        &self,
        asset_type: impl Into<String>,
        ids: Vec<i64>,
        update_time: Option<i64>,
    ) -> Result<AssetsModifyResponse, ClientError> {
        let req = AssetsListModifyRequest {
            asset_type: asset_type.into(),
            ids,
            update_time,
        };
        self.client.raw_rpc(Opcode::AssetsListModify, &req).await
    }
}

/// Hard cap on decompressed `.tgs` / `rlottie` JSON payloads (prevents gzip-bomb OOM, `V04`).
const MAX_LOTTIE_UNCOMPRESSED_BYTES: u64 = 4 * 1024 * 1024;

/// Decompress a `.tgs` (gzip-compressed) or plain JSON `rlottie` asset into `LottieAsset`.
pub fn decode_lottie_bytes(bytes: &[u8]) -> Result<LottieAsset, ClientError> {
    if bytes.is_empty() {
        return Err(ClientError::InvalidArgument(
            "empty rlottie asset".to_owned(),
        ));
    }
    let raw_json = if bytes.starts_with(&[0x1F, 0x8B]) {
        let decoder = GzDecoder::new(bytes);
        let mut limited = decoder.take(MAX_LOTTIE_UNCOMPRESSED_BYTES + 1);
        let mut out = String::new();
        limited.read_to_string(&mut out).map_err(|e| {
            ClientError::InvalidArgument(format!("failed to gunzip TGS/rlottie asset: {e}"))
        })?;
        if out.len() as u64 > MAX_LOTTIE_UNCOMPRESSED_BYTES {
            return Err(ClientError::InvalidArgument(
                "decompressed TGS/rlottie asset exceeds 4 MiB limit".to_owned(),
            ));
        }
        out
    } else {
        if bytes.len() as u64 > MAX_LOTTIE_UNCOMPRESSED_BYTES {
            return Err(ClientError::InvalidArgument(
                "rlottie JSON asset exceeds 4 MiB limit".to_owned(),
            ));
        }
        std::str::from_utf8(bytes)
            .map_err(|e| {
                ClientError::InvalidArgument(format!("invalid UTF-8 in rlottie asset: {e}"))
            })?
            .to_owned()
    };

    let parsed: serde_json::Value = serde_json::from_str(&raw_json)
        .map_err(|e| ClientError::InvalidArgument(format!("invalid JSON in rlottie asset: {e}")))?;
    if !parsed.is_object() {
        return Err(ClientError::InvalidArgument(
            "rlottie asset root must be a JSON object".to_owned(),
        ));
    }

    Ok(LottieAsset {
        version: parsed
            .get("v")
            .and_then(|v| v.as_str())
            .map(ToOwned::to_owned),
        frame_rate: parsed.get("fr").and_then(|v| v.as_f64()),
        width: parsed
            .get("w")
            .and_then(|v| v.as_u64())
            .and_then(|n| u32::try_from(n).ok()),
        height: parsed
            .get("h")
            .and_then(|v| v.as_u64())
            .and_then(|n| u32::try_from(n).ok()),
        raw_json,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::GzEncoder;
    use flate2::Compression;
    use std::io::Write;

    #[test]
    fn decodes_plain_and_gzipped_tgs_rlottie_assets() {
        let lottie_json = r#"{"v":"5.7.4","fr":60,"ip":0,"op":60,"w":512,"h":512,"layers":[]}"#;

        let plain = decode_lottie_bytes(lottie_json.as_bytes()).unwrap();
        assert_eq!(plain.version.as_deref(), Some("5.7.4"));
        assert_eq!(plain.frame_rate, Some(60.0));
        assert_eq!(plain.width, Some(512));
        assert_eq!(plain.height, Some(512));

        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(lottie_json.as_bytes()).unwrap();
        let tgs_bytes = encoder.finish().unwrap();

        let tgs = decode_lottie_bytes(&tgs_bytes).unwrap();
        assert_eq!(tgs.version.as_deref(), Some("5.7.4"));
        assert_eq!(tgs.width, Some(512));
        assert_eq!(tgs.height, Some(512));
    }

    #[test]
    fn v04_rejects_corrupt_empty_non_object_and_oversized_lottie_assets() {
        let valid_json = r#"{"v":"5.7.4","fr":60,"w":512,"h":512,"layers":[]}"#;

        // Corrupt / missing / non-object payloads fail cleanly without panicking.
        assert!(decode_lottie_bytes(&[]).is_err());
        assert!(decode_lottie_bytes(&[0x1F, 0x8B, 0x08, 0x00, 0xFF, 0xFF]).is_err());
        assert!(decode_lottie_bytes(&[0xFF, 0xFE, 0xFD]).is_err());
        assert!(decode_lottie_bytes(b"{broken json").is_err());
        assert!(decode_lottie_bytes(b"[1,2,3]").is_err());

        // Gzip bomb (> 4 MiB uncompressed) is stopped early with an explicit error.
        let oversized = vec![b' '; (MAX_LOTTIE_UNCOMPRESSED_BYTES as usize) + 1024];
        let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(&oversized).unwrap();
        let bomb = encoder.finish().unwrap();
        assert!(decode_lottie_bytes(&bomb).is_err());

        // Healthy sticker in the same batch remains readable.
        let items = [b"" as &[u8], b"{bad", valid_json.as_bytes()];
        let decoded: Vec<_> = items
            .iter()
            .filter_map(|b| decode_lottie_bytes(b).ok())
            .collect();
        assert_eq!(decoded.len(), 1);
        assert_eq!(decoded[0].version.as_deref(), Some("5.7.4"));
    }

    #[test]
    fn asset_01_05_catalog_accounts_deltas_fallback_and_refresh_race() {
        let mut catalog = AssetCatalog::new();
        let e1 = catalog.begin_refresh();
        catalog.upsert_set(
            e1,
            AssetCatalogSet {
                id: 10,
                version: 1,
                origin: AssetOrigin::AndroidConfirmed,
                items: vec![AssetCatalogItem {
                    id: 1001,
                    set_id: 10,
                    asset_type: "sticker".into(),
                    fallback_text: ":wave:".into(),
                    origin: AssetOrigin::AndroidConfirmed,
                }],
                removed: false,
            },
        );
        catalog.record_recent(1, 1001, 10);
        catalog.set_favorite(1, 1001, true);
        assert!(!catalog.is_favorite(2, 1001));
        assert!(catalog.recents(2).is_empty());

        // Resolve known and unknown resources safely.
        assert_eq!(catalog.resolve_text(1001, "fallback"), ":wave:");
        assert_eq!(catalog.resolve_text(9999, "[emoji]"), "[emoji]");

        // Delta invalidates only changed set.
        catalog.invalidate_sets([10]);
        assert_eq!(catalog.missing_or_stale_sets(), vec![10]);

        // Clear cache invalidates older in-flight refresh epoch.
        let stale_epoch = catalog.begin_refresh();
        catalog.clear_cache();
        assert!(!catalog.upsert_set(
            stale_epoch,
            AssetCatalogSet {
                id: 20,
                version: 1,
                origin: AssetOrigin::Candidate,
                items: Vec::new(),
                removed: false,
            },
        ));
        assert!(catalog.set(20).is_none());

        // Removed set stays inaccessible without breaking fallback text.
        catalog.mark_set_removed(10);
        assert_eq!(catalog.resolve_text(1001, "safe text"), "safe text");
    }
}

// ---------------------------------------------------------------------------
// 0.64.0 · Typed sticker/animoji catalog, account state & deltas (ASSET-01..05)
// ---------------------------------------------------------------------------

use std::collections::{BTreeMap, BTreeSet};

/// Data origin distinguishing confirmed formats from candidates (`ASSET-01`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssetOrigin {
    AndroidConfirmed,
    WebConfirmed,
    Candidate,
    LocalFallback,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetCatalogSection {
    pub id: String,
    pub title: String,
    pub set_ids: Vec<i64>,
    pub origin: AssetOrigin,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetCatalogItem {
    pub id: i64,
    pub set_id: i64,
    pub asset_type: String,
    pub fallback_text: String,
    pub origin: AssetOrigin,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetCatalogSet {
    pub id: i64,
    pub version: i64,
    pub origin: AssetOrigin,
    pub items: Vec<AssetCatalogItem>,
    pub removed: bool,
}

/// Offline-readable catalog with per-account recents/favorites and epoch-guarded refresh.
#[derive(Debug, Default)]
pub struct AssetCatalog {
    epoch: u64,
    sections: Vec<AssetCatalogSection>,
    sets: BTreeMap<i64, AssetCatalogSet>,
    items_by_id: BTreeMap<i64, AssetCatalogItem>,
    stale_sets: BTreeSet<i64>,
    removed_sets: BTreeSet<i64>,
    recents_by_account: BTreeMap<i64, Vec<i64>>,
    favorites_by_account: BTreeMap<i64, BTreeSet<i64>>,
}

impl AssetCatalog {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_sections(&mut self, sections: Vec<AssetCatalogSection>) {
        self.sections = sections;
    }

    pub fn sections(&self) -> &[AssetCatalogSection] {
        &self.sections
    }

    pub fn begin_refresh(&self) -> u64 {
        self.epoch
    }

    pub fn clear_cache(&mut self) {
        self.epoch = self.epoch.saturating_add(1);
        self.sets.clear();
        self.items_by_id.clear();
        self.stale_sets.clear();
    }

    /// Commit a refreshed set only if `epoch` matches current cache epoch.
    pub fn upsert_set(&mut self, epoch: u64, set: AssetCatalogSet) -> bool {
        if epoch != self.epoch {
            return false;
        }
        if self.removed_sets.contains(&set.id) || set.removed {
            self.mark_set_removed(set.id);
            return true;
        }
        self.stale_sets.remove(&set.id);
        for item in &set.items {
            self.items_by_id.insert(item.id, item.clone());
        }
        self.sets.insert(set.id, set);
        true
    }

    pub fn set(&self, set_id: i64) -> Option<&AssetCatalogSet> {
        self.sets.get(&set_id)
    }

    pub fn invalidate_sets(&mut self, set_ids: impl IntoIterator<Item = i64>) {
        for id in set_ids {
            if !self.removed_sets.contains(&id) {
                self.stale_sets.insert(id);
            }
        }
    }

    pub fn missing_or_stale_sets(&self) -> Vec<i64> {
        self.stale_sets.iter().copied().collect()
    }

    pub fn mark_set_removed(&mut self, set_id: i64) {
        self.removed_sets.insert(set_id);
        self.stale_sets.remove(&set_id);
        if let Some(mut old) = self.sets.remove(&set_id) {
            old.removed = true;
            for item in old.items {
                self.items_by_id.remove(&item.id);
            }
        }
    }

    /// Resolve a legacy message asset ID with a safe textual fallback (`ASSET-04`).
    pub fn resolve_text<'a>(&'a self, asset_id: i64, fallback: &'a str) -> &'a str {
        if let Some(item) = self.items_by_id.get(&asset_id) {
            if !self.removed_sets.contains(&item.set_id) && !item.fallback_text.is_empty() {
                return &item.fallback_text;
            }
        }
        fallback
    }

    pub fn record_recent(&mut self, account_id: i64, asset_id: i64, max_len: usize) {
        if max_len == 0 {
            return;
        }
        let list = self.recents_by_account.entry(account_id).or_default();
        list.retain(|&id| id != asset_id);
        list.insert(0, asset_id);
        if list.len() > max_len {
            list.truncate(max_len);
        }
    }

    pub fn recents(&self, account_id: i64) -> &[i64] {
        self.recents_by_account
            .get(&account_id)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn set_favorite(&mut self, account_id: i64, asset_id: i64, favorite: bool) {
        let set = self.favorites_by_account.entry(account_id).or_default();
        if favorite {
            set.insert(asset_id);
        } else {
            set.remove(&asset_id);
        }
    }

    pub fn is_favorite(&self, account_id: i64, asset_id: i64) -> bool {
        self.favorites_by_account
            .get(&account_id)
            .is_some_and(|s| s.contains(&asset_id))
    }
}
