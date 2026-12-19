use std::io::Read;

use flate2::read::GzDecoder;
use max_proto::payload::{
    AssetsGetByIdsRequest, AssetsGetRequest, AssetsGetResponse, LottieAsset, StickerCreateRequest,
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
        let bytes = self.client.media().download_url_to_bytes(url).await?;
        decode_lottie_bytes(&bytes)
    }
}

/// Decompress a `.tgs` (gzip-compressed) or plain JSON `rlottie` asset into `LottieAsset`.
pub fn decode_lottie_bytes(bytes: &[u8]) -> Result<LottieAsset, ClientError> {
    let raw_json = if bytes.starts_with(&[0x1F, 0x8B]) {
        let mut decoder = GzDecoder::new(bytes);
        let mut out = String::new();
        decoder.read_to_string(&mut out).map_err(|e| {
            ClientError::InvalidArgument(format!("failed to gunzip TGS/rlottie asset: {e}"))
        })?;
        out
    } else {
        std::str::from_utf8(bytes)
            .map_err(|e| {
                ClientError::InvalidArgument(format!("invalid UTF-8 in rlottie asset: {e}"))
            })?
            .to_owned()
    };

    let parsed: serde_json::Value = serde_json::from_str(&raw_json).map_err(|e| {
        ClientError::InvalidArgument(format!("invalid JSON in rlottie asset: {e}"))
    })?;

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
}
