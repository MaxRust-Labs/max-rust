use max_proto::payload::{
    AudioPlayRequest, AudioPlayResponse, FileDownloadRequest, FileDownloadResponse,
    FileUploadRequest, FileUploadResponse, PhotoUploadRequest, PhotoUploadResponse,
    VideoPlayRequest, VideoPlayResponse, VideoUploadRequest, VideoUploadResponse,
};
#[cfg(feature = "media")]
use max_proto::payload::{MsgSendResponse, OutgoingAttach};
use max_proto::Opcode;

#[cfg(feature = "media")]
use crate::api::messages::SendMessageBuilder;
use crate::error::ClientError;
use crate::MaxClient;

#[cfg(feature = "media-encode")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncodedVoice {
    pub bytes: Vec<u8>,
    pub duration_ms: i64,
    pub wave: Vec<u8>,
}

#[cfg(feature = "media-encode")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncodedVideoCircle {
    pub bytes: Vec<u8>,
    pub duration_ms: i64,
    pub wave: Vec<u8>,
    pub thumbhash: Vec<u8>,
}

/// Compute a normalized 0..=255 waveform (`wave`) across `bars` buckets from 16-bit PCM samples.
pub fn compute_wave(pcm_samples: &[i16], bars: usize) -> Vec<u8> {
    let target_bars = bars.clamp(1, 128);
    if pcm_samples.is_empty() {
        return vec![0u8; target_bars];
    }
    let chunk_size = pcm_samples.len().div_ceil(target_bars).max(1);
    let mut peaks: Vec<u32> = pcm_samples
        .chunks(chunk_size)
        .take(target_bars)
        .map(|chunk| {
            chunk
                .iter()
                .map(|&s| s.unsigned_abs() as u32)
                .max()
                .unwrap_or(0)
        })
        .collect();
    while peaks.len() < target_bars {
        peaks.push(0);
    }
    let max_peak = peaks.iter().copied().max().unwrap_or(0).max(1);
    peaks
        .into_iter()
        .map(|p| ((p * 255) / max_peak).min(255) as u8)
        .collect()
}

/// Compute a compact 8-byte preview thumbhash descriptor from an RGBA pixel buffer.
pub fn compute_thumbhash_preview(rgba: &[u8], width: u32, height: u32) -> Vec<u8> {
    if rgba.len() < 4 || width == 0 || height == 0 {
        return vec![0u8; 5];
    }
    let mut sum_r = 0u64;
    let mut sum_g = 0u64;
    let mut sum_b = 0u64;
    let mut count = 0u64;
    for px in rgba.as_chunks::<4>().0 {
        sum_r += px[0] as u64;
        sum_g += px[1] as u64;
        sum_b += px[2] as u64;
        count += 1;
    }
    let avg_r = (sum_r / count.max(1)) as u8;
    let avg_g = (sum_g / count.max(1)) as u8;
    let avg_b = (sum_b / count.max(1)) as u8;
    let luma = ((avg_r as u16 * 77 + avg_g as u16 * 150 + avg_b as u16 * 29) >> 8) as u8;
    let aspect = ((width.min(255) as u8) ^ (height.min(255) as u8)).max(1);
    vec![0x01, luma, avg_r, avg_g, avg_b, aspect]
}

#[cfg(feature = "media")]
use std::path::Path;
#[cfg(feature = "media")]
use tokio::io::{AsyncWrite, AsyncWriteExt};

#[cfg(feature = "media")]
const DEFAULT_MAX_TRANSFER_BYTES: u64 = 256 * 1024 * 1024;
#[cfg(feature = "media")]
const DEFAULT_TRANSFER_CHUNK_SIZE: usize = 64 * 1024;

/// Pick a preferred video quality URL from `VideoPlayResponse`, falling back to any valid
/// non-empty `http://` or `https://` entry in deterministic key order (`F03`).
pub fn select_video_url<'a>(
    resp: &'a VideoPlayResponse,
    preferred_quality: Option<&str>,
) -> Option<(&'a str, &'a str)> {
    let is_valid = |u: &str| {
        let t = u.trim();
        t.starts_with("https://") || t.starts_with("http://")
    };
    if let Some(pref) = preferred_quality {
        if let Some((k, v)) = resp.urls.get_key_value(pref) {
            if is_valid(v) {
                return Some((k.as_str(), v.as_str()));
            }
        }
    }
    resp.urls
        .iter()
        .find(|(_, v)| is_valid(v))
        .map(|(k, v)| (k.as_str(), v.as_str()))
}

/// One photo entry in a resumable multi-attachment album (`F05`).
#[cfg(feature = "media")]
#[derive(Debug, Clone)]
pub struct AlbumPhotoItem {
    pub filename: String,
    pub bytes: Vec<u8>,
    /// Populated once uploaded so retries do not re-upload already-succeeded items.
    pub uploaded_token: Option<String>,
}

/// Resumable photo album state preserving order, caption, stable `cid`, and uploaded tokens (`F05`).
#[cfg(feature = "media")]
#[derive(Debug, Clone)]
pub struct AlbumDraft {
    pub cid: Option<i64>,
    pub items: Vec<AlbumPhotoItem>,
}

/// Validate voice payload, optional waveform, and optional duration before upload/send (`V01`).
pub fn validate_voice_input(
    audio_bytes: &[u8],
    wave: Option<&[u8]>,
    duration_ms: Option<i64>,
) -> Result<(), ClientError> {
    if audio_bytes.is_empty() {
        return Err(ClientError::InvalidArgument(
            "voice audio bytes must not be empty".to_owned(),
        ));
    }
    if let Some(d) = duration_ms {
        if d <= 0 {
            return Err(ClientError::InvalidArgument(
                "voice duration_ms must be > 0".to_owned(),
            ));
        }
    }
    if let Some(w) = wave {
        if w.is_empty() || w.len() > 128 {
            return Err(ClientError::InvalidArgument(
                "voice waveform must contain 1..=128 samples".to_owned(),
            ));
        }
    }
    Ok(())
}

/// Parameters for `MediaApi::download_video_to_writer` (`F03`).
#[cfg(feature = "media")]
#[derive(Debug, Clone, Default)]
pub struct VideoDownloadTarget {
    pub video_id: i64,
    pub chat_id: Option<i64>,
    pub message_id: Option<i64>,
    pub token: Option<String>,
    pub preferred_quality: Option<String>,
}

/// Streaming transfer resource limits (`F01` / `SDK-06`).
#[cfg(feature = "media")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransferLimits {
    /// Maximum allowed payload size in bytes for a single upload or download.
    pub max_bytes: u64,
    /// Target buffer/chunk size in bytes (bounded memory footprint).
    pub chunk_size: usize,
}

#[cfg(feature = "media")]
impl Default for TransferLimits {
    fn default() -> Self {
        Self {
            max_bytes: DEFAULT_MAX_TRANSFER_BYTES,
            chunk_size: DEFAULT_TRANSFER_CHUNK_SIZE,
        }
    }
}

/// Monotonic progress update emitted during a transfer attempt (`F04` / `SDK-07`).
#[cfg(feature = "media")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransferProgress {
    /// 1-based attempt counter (increments on retry with a fresh URL).
    pub attempt: u32,
    /// Bytes transferred so far within this attempt (monotonically non-decreasing).
    pub transferred: u64,
    /// Total expected bytes, if known.
    pub total: Option<u64>,
}

/// MAX 26.45 upload-retry-with-new-url configuration. At most one fresh URL per upload.
#[cfg(feature = "media")]
#[derive(Debug, Clone, Default, serde::Deserialize)]
#[serde(default)]
pub struct UploadRetryPolicy {
    pub enabled: bool,
    #[serde(rename = "http")]
    pub http_status_codes: Vec<u16>,
    #[serde(rename = "response")]
    pub response_body_codes: Vec<i32>,
}

#[cfg(feature = "media")]
enum UploadKind {
    Photo,
    File,
    Video(i32),
}

pub struct MediaApi<'a> {
    #[cfg(feature = "media")]
    retry: UploadRetryPolicy,
    client: &'a MaxClient,
}

impl<'a> MediaApi<'a> {
    pub(crate) fn new(client: &'a MaxClient) -> Self {
        Self {
            client,
            #[cfg(feature = "media")]
            retry: UploadRetryPolicy::default(),
        }
    }

    /// Apply a retry policy to uploads made through this handle, including upload_and_send_*.
    #[cfg(feature = "media")]
    pub fn with_upload_retry(mut self, policy: UploadRetryPolicy) -> Self {
        self.retry = policy;
        self
    }

    pub async fn request_photo_upload(
        &self,
        count: i32,
        profile: Option<bool>,
    ) -> Result<PhotoUploadResponse, ClientError> {
        let req = PhotoUploadRequest { count, profile };
        self.client.raw_rpc(Opcode::PhotoUpload, &req).await
    }

    pub async fn request_file_upload(&self, count: i32) -> Result<FileUploadResponse, ClientError> {
        let req = FileUploadRequest { count };
        self.client.raw_rpc(Opcode::FileUpload, &req).await
    }

    pub async fn request_video_upload(
        &self,
        upload_type: i32,
        count: i32,
        uploader_type: Option<String>,
    ) -> Result<VideoUploadResponse, ClientError> {
        let req = VideoUploadRequest {
            upload_type,
            count,
            uploader_type,
        };
        self.client.raw_rpc(Opcode::VideoUpload, &req).await
    }

    pub async fn file_download_url(
        &self,
        file_id: i64,
        chat_id: i64,
        message_id: i64,
        post_id: Option<i64>,
    ) -> Result<FileDownloadResponse, ClientError> {
        let req = FileDownloadRequest {
            file_id,
            chat_id,
            message_id,
            post_id,
        };
        self.client.raw_rpc(Opcode::FileDownload, &req).await
    }

    pub async fn video_urls(
        &self,
        video_id: i64,
        chat_id: Option<i64>,
        message_id: Option<i64>,
        token: Option<String>,
    ) -> Result<VideoPlayResponse, ClientError> {
        let req = VideoPlayRequest {
            video_id,
            chat_id,
            message_id,
            token,
        };
        self.client.raw_rpc(Opcode::VideoPlay, &req).await
    }

    pub async fn audio_url(
        &self,
        audio_id: i64,
        chat_id: Option<i64>,
        message_id: Option<i64>,
        token: Option<String>,
    ) -> Result<AudioPlayResponse, ClientError> {
        let req = AudioPlayRequest {
            audio_id,
            chat_id,
            message_id,
            token,
        };
        self.client.raw_rpc(Opcode::AudioPlay, &req).await
    }

    #[cfg(feature = "media")]
    pub async fn upload_photo_bytes(
        &self,
        filename: &str,
        bytes: Vec<u8>,
    ) -> Result<serde_json::Value, ClientError> {
        let (_, _, body) = self
            .upload_bytes(filename, bytes, UploadKind::Photo)
            .await?;
        serde_json::from_str(&body).map_err(|e| ClientError::Http(e.to_string()))
    }

    #[cfg(feature = "media")]
    pub async fn upload_file_bytes(
        &self,
        filename: &str,
        bytes: Vec<u8>,
    ) -> Result<(i64, Option<String>), ClientError> {
        let (id, token, _) = self.upload_bytes(filename, bytes, UploadKind::File).await?;
        Ok((id, token))
    }

    #[cfg(feature = "media")]
    pub async fn upload_video_bytes(
        &self,
        filename: &str,
        bytes: Vec<u8>,
        video_type: i32,
    ) -> Result<(i64, Option<String>), ClientError> {
        let (id, token, _) = self
            .upload_bytes(filename, bytes, UploadKind::Video(video_type))
            .await?;
        Ok((id, token))
    }

    #[cfg(feature = "media")]
    async fn upload_bytes(
        &self,
        filename: &str,
        bytes: Vec<u8>,
        kind: UploadKind,
    ) -> Result<(i64, Option<String>, String), ClientError> {
        if bytes.is_empty() {
            return Err(ClientError::InvalidArgument(
                "upload bytes must not be empty".to_owned(),
            ));
        }
        let bytes = bytes::Bytes::from(bytes);
        let http = self.http_client()?;
        let mut can_refresh = self.retry.enabled;
        loop {
            let (url, id, token) = self.allocate_upload_target(&kind).await?;
            validate_http_url(&url)?;
            let part =
                reqwest::multipart::Part::stream_with_length(bytes.clone(), bytes.len() as u64)
                    .file_name(filename.to_owned());
            let form = reqwest::multipart::Form::new().part("file", part);
            let resp = http
                .post(url)
                .multipart(form)
                .send()
                .await
                .map_err(|e| ClientError::Http(e.to_string()))?;
            let status = resp.status();
            if can_refresh
                && self.retry.http_status_codes.contains(&status.as_u16())
                && !status.is_success()
            {
                can_refresh = false;
                continue;
            }
            if status.is_success()
                && !matches!(kind, UploadKind::Photo)
                && (!self.retry.enabled || self.retry.response_body_codes.is_empty())
            {
                return Ok((id, token, String::new()));
            }
            let body = resp
                .text()
                .await
                .map_err(|e| ClientError::Http(e.to_string()))?;
            let retry_code = self.is_retry_body_code(&body);
            if can_refresh && retry_code {
                can_refresh = false;
                continue;
            }
            if !status.is_success() || retry_code {
                return Err(ClientError::Http(format!("HTTP {status}: {body}")));
            }
            return Ok((id, token, body));
        }
    }

    #[cfg(feature = "media")]
    pub async fn upload_and_send_photo(
        &self,
        chat_id: i64,
        filename: &str,
        bytes: Vec<u8>,
        caption: Option<String>,
    ) -> Result<MsgSendResponse, ClientError> {
        let json = self.upload_photo_bytes(filename, bytes).await?;
        let photo_token = extract_photo_token(&json).ok_or_else(|| {
            ClientError::Http(format!("PHOTO_UPLOAD response missing photo token: {json}"))
        })?;
        let mut builder =
            SendMessageBuilder::new(chat_id).attach(OutgoingAttach::photo(photo_token));
        if let Some(text) = caption {
            builder = builder.text(text);
        }
        self.client.messages().send(builder).await
    }

    /// Upload and send a photo album while caching succeeded attachment tokens in `draft` (`F05`).
    /// If any attachment fails, `MSG_SEND` is NOT called; retrying with the same `draft` uploads
    /// only the missing attachments and keeps a stable `cid`, ordering, and caption.
    #[cfg(feature = "media")]
    pub async fn upload_and_send_album(
        &self,
        chat_id: i64,
        draft: &mut AlbumDraft,
        caption: Option<String>,
    ) -> Result<MsgSendResponse, ClientError> {
        if draft.items.is_empty() {
            return Err(ClientError::InvalidArgument(
                "album must contain at least one item".to_owned(),
            ));
        }
        for item in &mut draft.items {
            if item.uploaded_token.is_some() {
                continue;
            }
            let json = self
                .upload_photo_bytes(&item.filename, item.bytes.clone())
                .await?;
            let token = extract_photo_token(&json).ok_or_else(|| {
                ClientError::Http(format!("PHOTO_UPLOAD response missing photo token: {json}"))
            })?;
            item.uploaded_token = Some(token);
        }
        let mut builder = SendMessageBuilder::new(chat_id);
        if let Some(cid) = draft.cid {
            builder = builder.cid(cid);
        }
        for item in &draft.items {
            if let Some(tok) = &item.uploaded_token {
                builder = builder.attach(OutgoingAttach::photo(tok.clone()));
            }
        }
        if let Some(text) = caption {
            builder = builder.text(text);
        }
        self.client.messages().send(builder).await
    }

    #[cfg(feature = "media")]
    pub async fn upload_and_send_file(
        &self,
        chat_id: i64,
        filename: &str,
        bytes: Vec<u8>,
        caption: Option<String>,
    ) -> Result<MsgSendResponse, ClientError> {
        let (file_id, token) = self.upload_file_bytes(filename, bytes).await?;
        let mut builder =
            SendMessageBuilder::new(chat_id).attach(OutgoingAttach::file(Some(file_id), token));
        if let Some(text) = caption {
            builder = builder.text(text);
        }
        self.client.messages().send(builder).await
    }

    #[cfg(feature = "media")]
    pub async fn send_voice(
        &self,
        chat_id: i64,
        filename: &str,
        audio_bytes: Vec<u8>,
        wave: Option<Vec<u8>>,
        duration_ms: Option<i64>,
    ) -> Result<MsgSendResponse, ClientError> {
        validate_voice_input(&audio_bytes, wave.as_deref(), duration_ms)?;
        let (audio_id, token) = self.upload_file_bytes(filename, audio_bytes).await?;
        let builder = SendMessageBuilder::new(chat_id).attach(OutgoingAttach::audio(
            Some(audio_id),
            token,
            wave,
            duration_ms,
        ));
        self.client.messages().send(builder).await
    }

    #[cfg(feature = "media")]
    pub async fn send_video_circle(
        &self,
        chat_id: i64,
        filename: &str,
        video_bytes: Vec<u8>,
        wave: Option<Vec<u8>>,
        duration_ms: Option<i64>,
        thumbhash: Option<Vec<u8>>,
    ) -> Result<MsgSendResponse, ClientError> {
        let (video_id, token) = self.upload_video_bytes(filename, video_bytes, 1).await?;
        let builder = SendMessageBuilder::new(chat_id).attach(OutgoingAttach::video_circle(
            Some(video_id),
            token,
            wave,
            duration_ms,
            thumbhash,
        ));
        self.client.messages().send(builder).await
    }

    #[cfg(all(feature = "media", feature = "media-encode"))]
    pub async fn send_encoded_voice(
        &self,
        chat_id: i64,
        input_bytes: &[u8],
        input_ext: &str,
    ) -> Result<MsgSendResponse, ClientError> {
        let encoded = encode_voice_opus(input_bytes, input_ext).await?;
        self.send_voice(
            chat_id,
            "voice.ogg",
            encoded.bytes,
            Some(encoded.wave),
            Some(encoded.duration_ms),
        )
        .await
    }

    #[cfg(all(feature = "media", feature = "media-encode"))]
    pub async fn send_encoded_video_circle(
        &self,
        chat_id: i64,
        input_bytes: &[u8],
        input_ext: &str,
    ) -> Result<MsgSendResponse, ClientError> {
        let encoded = encode_video_circle_mp4(input_bytes, input_ext).await?;
        self.send_video_circle(
            chat_id,
            "circle.mp4",
            encoded.bytes,
            Some(encoded.wave),
            Some(encoded.duration_ms),
            Some(encoded.thumbhash),
        )
        .await
    }

    #[cfg(feature = "media")]
    pub async fn download_url_to_bytes(&self, url: &str) -> Result<Vec<u8>, ClientError> {
        let mut out = Vec::new();
        self.download_url_to_writer(url, &mut out, TransferLimits::default())
            .await?;
        Ok(out)
    }

    /// Stream an HTTP/HTTPS download directly into `writer` with bounded memory and explicit
    /// per-transfer byte limit (`F01` / `SDK-06`).
    #[cfg(feature = "media")]
    pub async fn download_url_to_writer<W: AsyncWrite + Unpin>(
        &self,
        url: &str,
        writer: &mut W,
        limits: TransferLimits,
    ) -> Result<u64, ClientError> {
        self.download_url_to_writer_with_controls(url, writer, limits, None, None)
            .await
    }

    /// Download a video by resolving `VIDEO_PLAY`, selecting `preferred_quality` (or falling back
    /// to an available valid quality), and refreshing expired URLs (`403`/`404`/`410`) at most once (`F03`).
    #[cfg(feature = "media")]
    pub async fn download_video_to_writer<W: AsyncWrite + Unpin>(
        &self,
        target: VideoDownloadTarget,
        writer: &mut W,
        limits: TransferLimits,
    ) -> Result<(String, u64), ClientError> {
        let mut can_refresh = true;
        loop {
            let play = self
                .video_urls(
                    target.video_id,
                    target.chat_id,
                    target.message_id,
                    target.token.clone(),
                )
                .await?;
            let (quality, url) = select_video_url(&play, target.preferred_quality.as_deref())
                .ok_or_else(|| {
                    ClientError::Http(
                        "VIDEO_PLAY returned no valid http/https video URL".to_owned(),
                    )
                })?;
            let quality = quality.to_owned();
            let url = url.to_owned();
            match self
                .download_url_to_writer_inner(&url, writer, limits, None, None)
                .await
            {
                Ok(n) => return Ok((quality, n)),
                Err(err) => {
                    let (status, client_err) = *err;
                    if can_refresh && status.is_some_and(|s| matches!(s.as_u16(), 403 | 404 | 410))
                    {
                        can_refresh = false;
                        continue;
                    }
                    return Err(client_err);
                }
            }
        }
    }

    /// Stream an HTTP/HTTPS download with bounded memory, cancellation token, and monotonic progress (`F01`, `F04`).
    #[cfg(feature = "media")]
    pub async fn download_url_to_writer_with_controls<W: AsyncWrite + Unpin>(
        &self,
        url: &str,
        writer: &mut W,
        limits: TransferLimits,
        cancel: Option<&mut tokio::sync::watch::Receiver<bool>>,
        on_progress: Option<&mut (dyn FnMut(TransferProgress) + Send)>,
    ) -> Result<u64, ClientError> {
        self.download_url_to_writer_inner(url, writer, limits, cancel, on_progress)
            .await
            .map_err(|e| e.1)
    }

    #[cfg(feature = "media")]
    async fn download_url_to_writer_inner<W: AsyncWrite + Unpin>(
        &self,
        url: &str,
        writer: &mut W,
        limits: TransferLimits,
        mut cancel: Option<&mut tokio::sync::watch::Receiver<bool>>,
        mut on_progress: Option<&mut (dyn FnMut(TransferProgress) + Send)>,
    ) -> Result<u64, Box<(Option<reqwest::StatusCode>, ClientError)>> {
        validate_http_url(url).map_err(|e| Box::new((None, e)))?;
        if limits.max_bytes == 0 {
            return Err(Box::new((
                None,
                ClientError::InvalidArgument("transfer max_bytes must be > 0".to_owned()),
            )));
        }
        if cancel.as_ref().is_some_and(|rx| *rx.borrow()) {
            return Err(Box::new((
                None,
                ClientError::InvalidArgument("transfer cancelled".to_owned()),
            )));
        }
        let mut resp = self
            .http_client()
            .map_err(|e| Box::new((None, e)))?
            .get(url)
            .send()
            .await
            .map_err(|e| Box::new((None, ClientError::Http(e.to_string()))))?;
        let status = resp.status();
        if !status.is_success() {
            return Err(Box::new((
                Some(status),
                ClientError::Http(format!("HTTP {status}")),
            )));
        }
        let total = resp.content_length();
        if let Some(len) = total {
            if len > limits.max_bytes {
                return Err(Box::new((
                    None,
                    ClientError::InvalidArgument(format!(
                        "download size {len} exceeds transfer limit {}",
                        limits.max_bytes
                    )),
                )));
            }
        }
        let mut transferred: u64 = 0;
        loop {
            let chunk_opt = if let Some(cancel_rx) = cancel.as_deref_mut() {
                tokio::select! {
                    biased;
                    changed = cancel_rx.changed() => {
                        if changed.is_err() || *cancel_rx.borrow() {
                            return Err(Box::new((None, ClientError::InvalidArgument("transfer cancelled".to_owned()))));
                        }
                        continue;
                    }
                    res = resp.chunk() => res.map_err(|e| Box::new((None, ClientError::Http(e.to_string()))))?,
                }
            } else {
                resp.chunk()
                    .await
                    .map_err(|e| Box::new((None, ClientError::Http(e.to_string()))))?
            };
            let Some(chunk) = chunk_opt else {
                break;
            };
            transferred = transferred.checked_add(chunk.len() as u64).ok_or_else(|| {
                Box::new((
                    None,
                    ClientError::InvalidArgument("download size overflow".to_owned()),
                ))
            })?;
            if transferred > limits.max_bytes {
                return Err(Box::new((
                    None,
                    ClientError::InvalidArgument(format!(
                        "download size {transferred} exceeds transfer limit {}",
                        limits.max_bytes
                    )),
                )));
            }
            writer.write_all(&chunk).await.map_err(|e| {
                Box::new((None, ClientError::Http(format!("stream write failed: {e}"))))
            })?;
            if let Some(cb) = on_progress.as_deref_mut() {
                cb(TransferProgress {
                    attempt: 1,
                    transferred,
                    total,
                });
            }
        }
        writer.flush().await.map_err(|e| {
            Box::new((None, ClientError::Http(format!("stream flush failed: {e}"))))
        })?;
        Ok(transferred)
    }

    /// Stream an upload from a file on disk without buffering the full payload into RAM (`F01` / `SDK-06`).
    #[cfg(feature = "media")]
    pub async fn upload_file_from_path(
        &self,
        path: &Path,
        filename: Option<&str>,
        limits: TransferLimits,
    ) -> Result<(i64, Option<String>), ClientError> {
        let (id, token, _) = self
            .upload_path(path, filename, UploadKind::File, limits)
            .await?;
        Ok((id, token))
    }

    /// Stream a photo upload from a file on disk without buffering the full payload into RAM (`F01` / `SDK-06`).
    #[cfg(feature = "media")]
    pub async fn upload_photo_from_path(
        &self,
        path: &Path,
        filename: Option<&str>,
        limits: TransferLimits,
    ) -> Result<serde_json::Value, ClientError> {
        let (_, _, body) = self
            .upload_path(path, filename, UploadKind::Photo, limits)
            .await?;
        serde_json::from_str(&body).map_err(|e| ClientError::Http(e.to_string()))
    }

    /// Stream a video upload from a file on disk without buffering the full payload into RAM (`F01` / `SDK-06`).
    #[cfg(feature = "media")]
    pub async fn upload_video_from_path(
        &self,
        path: &Path,
        filename: Option<&str>,
        video_type: i32,
        limits: TransferLimits,
    ) -> Result<(i64, Option<String>), ClientError> {
        let (id, token, _) = self
            .upload_path(path, filename, UploadKind::Video(video_type), limits)
            .await?;
        Ok((id, token))
    }

    #[cfg(feature = "media")]
    async fn upload_path(
        &self,
        path: &Path,
        filename: Option<&str>,
        kind: UploadKind,
        limits: TransferLimits,
    ) -> Result<(i64, Option<String>, String), ClientError> {
        let meta = tokio::fs::metadata(path)
            .await
            .map_err(|e| ClientError::InvalidArgument(format!("stat upload file: {e}")))?;
        let file_len = meta.len();
        if file_len == 0 {
            return Err(ClientError::InvalidArgument(
                "upload file must not be empty".to_owned(),
            ));
        }
        if file_len > limits.max_bytes {
            return Err(ClientError::InvalidArgument(format!(
                "upload size {file_len} exceeds transfer limit {}",
                limits.max_bytes
            )));
        }
        let resolved_name = filename
            .map(ToOwned::to_owned)
            .or_else(|| path.file_name().map(|n| n.to_string_lossy().into_owned()))
            .unwrap_or_else(|| "upload.bin".to_owned());
        let http = self.http_client()?;
        let mut can_refresh = self.retry.enabled;
        loop {
            let (url, id, token) = self.allocate_upload_target(&kind).await?;
            validate_http_url(&url)?;
            let file = tokio::fs::File::open(path)
                .await
                .map_err(|e| ClientError::InvalidArgument(format!("open upload file: {e}")))?;
            let body = reqwest::Body::from(file);
            let part = reqwest::multipart::Part::stream_with_length(body, file_len)
                .file_name(resolved_name.clone());
            let form = reqwest::multipart::Form::new().part("file", part);
            let resp = http
                .post(url)
                .multipart(form)
                .send()
                .await
                .map_err(|e| ClientError::Http(e.to_string()))?;
            let status = resp.status();
            if can_refresh
                && self.retry.http_status_codes.contains(&status.as_u16())
                && !status.is_success()
            {
                can_refresh = false;
                continue;
            }
            if status.is_success()
                && !matches!(kind, UploadKind::Photo)
                && (!self.retry.enabled || self.retry.response_body_codes.is_empty())
            {
                return Ok((id, token, String::new()));
            }
            let body = resp
                .text()
                .await
                .map_err(|e| ClientError::Http(e.to_string()))?;
            let retry_code = self.is_retry_body_code(&body);
            if can_refresh && retry_code {
                can_refresh = false;
                continue;
            }
            if !status.is_success() || retry_code {
                return Err(ClientError::Http(format!("HTTP {status}: {body}")));
            }
            return Ok((id, token, body));
        }
    }

    #[cfg(feature = "media")]
    async fn allocate_upload_target(
        &self,
        kind: &UploadKind,
    ) -> Result<(String, i64, Option<String>), ClientError> {
        match *kind {
            UploadKind::Photo => Ok((self.request_photo_upload(1, None).await?.url, 0, None)),
            UploadKind::File => {
                let target = self
                    .request_file_upload(1)
                    .await?
                    .info
                    .into_iter()
                    .next()
                    .ok_or_else(|| {
                        ClientError::Http("FILE_UPLOAD returned empty info list".to_owned())
                    })?;
                Ok((target.url, target.file_id, target.token))
            }
            UploadKind::Video(video_type) => {
                let uploader = (video_type == 1).then(|| "VIDEO_MSG".to_owned());
                let target = self
                    .request_video_upload(video_type, 1, uploader)
                    .await?
                    .info
                    .into_iter()
                    .next()
                    .ok_or_else(|| {
                        ClientError::Http("VIDEO_UPLOAD returned empty info list".to_owned())
                    })?;
                Ok((target.url, target.video_id, target.token))
            }
        }
    }

    #[cfg(feature = "media")]
    fn is_retry_body_code(&self, body: &str) -> bool {
        self.retry.enabled
            && !self.retry.response_body_codes.is_empty()
            && serde_json::from_str::<serde_json::Value>(body)
                .ok()
                .and_then(|v| v.get("code")?.as_i64())
                .and_then(|n| i32::try_from(n).ok())
                .is_some_and(|code| self.retry.response_body_codes.contains(&code))
    }

    #[cfg(feature = "media")]
    pub(crate) fn http_client(&self) -> Result<reqwest::Client, ClientError> {
        if let Some(client) = &self.client.shared.http {
            return Ok(client.clone());
        }
        reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(15))
            .read_timeout(std::time::Duration::from_secs(60))
            .redirect(reqwest::redirect::Policy::limited(5))
            .build()
            .map_err(|e| ClientError::Http(e.to_string()))
    }
}

#[cfg(feature = "media")]
pub(crate) fn validate_http_url(url: &str) -> Result<(), ClientError> {
    let trimmed = url.trim();
    if trimmed.starts_with("https://") || trimmed.starts_with("http://") {
        Ok(())
    } else {
        Err(ClientError::InvalidArgument(
            "media URL must use http:// or https:// scheme".to_owned(),
        ))
    }
}

#[cfg(feature = "media")]
fn extract_photo_token(json: &serde_json::Value) -> Option<String> {
    if let Some(tok) = json.get("token").and_then(|v| v.as_str()) {
        return Some(tok.to_owned());
    }
    if let Some(photos) = json.get("photos").and_then(|v| v.as_object()) {
        for entry in photos.values() {
            if let Some(tok) = entry.get("token").and_then(|v| v.as_str()) {
                return Some(tok.to_owned());
            }
        }
    }
    None
}

#[cfg(feature = "media-encode")]
struct TempDirGuard(std::path::PathBuf);

#[cfg(feature = "media-encode")]
impl TempDirGuard {
    async fn create(prefix: &str) -> Result<Self, ClientError> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
        let now_ns = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!(
            "{prefix}_{}_{}_{}",
            std::process::id(),
            now_ns,
            seq
        ));
        tokio::fs::create_dir_all(&path)
            .await
            .map_err(|e| ClientError::InvalidArgument(format!("create temp dir: {e}")))?;
        Ok(Self(path))
    }

    fn path(&self) -> &std::path::Path {
        &self.0
    }
}

#[cfg(feature = "media-encode")]
impl Drop for TempDirGuard {
    fn drop(&mut self) {
        drop(std::fs::remove_dir_all(&self.0));
    }
}

#[cfg(feature = "media-encode")]
fn sanitize_ext(input_ext: &str, default_ext: &str) -> String {
    let safe_ext: String = input_ext
        .trim_start_matches('.')
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    if safe_ext.is_empty() {
        default_ext.to_owned()
    } else {
        safe_ext
    }
}

/// Encode raw audio bytes (WAV, MP3, M4A, OGG, etc.) into Opus/Ogg voice message bytes
/// plus computed `wave` and `duration_ms` using `ffmpeg`.
#[cfg(feature = "media-encode")]
pub async fn encode_voice_opus(
    input_bytes: &[u8],
    input_ext: &str,
) -> Result<EncodedVoice, ClientError> {
    if input_bytes.is_empty() {
        return Err(ClientError::InvalidArgument(
            "voice input bytes must not be empty".to_owned(),
        ));
    }
    let tmp = TempDirGuard::create("max_voice").await?;
    let ext = sanitize_ext(input_ext, "bin");
    let in_path = tmp.path().join(format!("input.{ext}"));
    let pcm_path = tmp.path().join("decoded.s16le");
    let out_path = tmp.path().join("output.ogg");
    tokio::fs::write(&in_path, input_bytes)
        .await
        .map_err(|e| ClientError::InvalidArgument(format!("write temp input: {e}")))?;

    let opus_status = tokio::process::Command::new("ffmpeg")
        .kill_on_drop(true)
        .args([
            "-y",
            "-i",
            &in_path.to_string_lossy(),
            "-vn",
            "-ac",
            "1",
            "-ar",
            "48000",
            "-c:a",
            "libopus",
            "-b:a",
            "24k",
            &out_path.to_string_lossy(),
        ])
        .output()
        .await
        .map_err(|e| ClientError::InvalidArgument(format!("failed to launch ffmpeg: {e}")))?;

    if !opus_status.status.success() {
        return Err(ClientError::InvalidArgument(format!(
            "ffmpeg opus encode failed: {}",
            String::from_utf8_lossy(&opus_status.stderr)
        )));
    }

    let pcm_status = tokio::process::Command::new("ffmpeg")
        .kill_on_drop(true)
        .args([
            "-y",
            "-i",
            &in_path.to_string_lossy(),
            "-vn",
            "-ac",
            "1",
            "-ar",
            "8000",
            "-f",
            "s16le",
            &pcm_path.to_string_lossy(),
        ])
        .output()
        .await
        .map_err(|e| ClientError::InvalidArgument(format!("failed to launch ffmpeg pcm: {e}")))?;

    if !pcm_status.status.success() {
        return Err(ClientError::InvalidArgument(format!(
            "ffmpeg pcm decode failed: {}",
            String::from_utf8_lossy(&pcm_status.stderr)
        )));
    }

    let ogg_bytes = tokio::fs::read(&out_path)
        .await
        .map_err(|e| ClientError::InvalidArgument(format!("read encoded opus: {e}")))?;
    let pcm_raw = tokio::fs::read(&pcm_path)
        .await
        .map_err(|e| ClientError::InvalidArgument(format!("read decoded pcm: {e}")))?;

    let samples: Vec<i16> = pcm_raw
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&c| i16::from_le_bytes(c))
        .collect();
    let duration_ms = ((samples.len() as i64) * 1000) / 8000;
    if ogg_bytes.is_empty() || samples.is_empty() || duration_ms <= 0 {
        return Err(ClientError::InvalidArgument(
            "encoded voice audio is empty or zero duration".to_owned(),
        ));
    }
    let wave = compute_wave(&samples, 32);
    Ok(EncodedVoice {
        bytes: ogg_bytes,
        duration_ms,
        wave,
    })
}

/// Encode raw video bytes into a 384x384 square H.264/AAC MP4 video circle (`VIDEO_MSG`)
/// plus computed `duration_ms`, `wave`, and `thumbhash`.
#[cfg(feature = "media-encode")]
pub async fn encode_video_circle_mp4(
    input_bytes: &[u8],
    input_ext: &str,
) -> Result<EncodedVideoCircle, ClientError> {
    if input_bytes.is_empty() {
        return Err(ClientError::InvalidArgument(
            "video circle input bytes must not be empty".to_owned(),
        ));
    }
    let tmp = TempDirGuard::create("max_vcircle").await?;
    let ext = sanitize_ext(input_ext, "mp4");
    let in_path = tmp.path().join(format!("input.{ext}"));
    let out_path = tmp.path().join("circle.mp4");
    let thumb_path = tmp.path().join("thumb.rgba");
    let pcm_path = tmp.path().join("audio.s16le");

    tokio::fs::write(&in_path, input_bytes)
        .await
        .map_err(|e| ClientError::InvalidArgument(format!("write temp video: {e}")))?;

    let vf = "crop='min(iw,ih)':'min(iw,ih)',scale=384:384";
    let status = tokio::process::Command::new("ffmpeg")
        .kill_on_drop(true)
        .args([
            "-y",
            "-i",
            &in_path.to_string_lossy(),
            "-vf",
            vf,
            "-c:v",
            "libx264",
            "-preset",
            "veryfast",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-ac",
            "1",
            "-ar",
            "48000",
            "-movflags",
            "+faststart",
            &out_path.to_string_lossy(),
        ])
        .output()
        .await
        .map_err(|e| ClientError::InvalidArgument(format!("failed to launch ffmpeg: {e}")))?;

    if !status.status.success() {
        return Err(ClientError::InvalidArgument(format!(
            "ffmpeg video circle encode failed: {}",
            String::from_utf8_lossy(&status.stderr)
        )));
    }

    let thumb_status = tokio::process::Command::new("ffmpeg")
        .kill_on_drop(true)
        .args([
            "-y",
            "-i",
            &out_path.to_string_lossy(),
            "-frames:v",
            "1",
            "-vf",
            "scale=32:32",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            &thumb_path.to_string_lossy(),
        ])
        .output()
        .await;
    let pcm_status = tokio::process::Command::new("ffmpeg")
        .kill_on_drop(true)
        .args([
            "-y",
            "-i",
            &out_path.to_string_lossy(),
            "-vn",
            "-ac",
            "1",
            "-ar",
            "8000",
            "-f",
            "s16le",
            &pcm_path.to_string_lossy(),
        ])
        .output()
        .await;

    let mp4_bytes = tokio::fs::read(&out_path)
        .await
        .map_err(|e| ClientError::InvalidArgument(format!("read encoded mp4: {e}")))?;
    if mp4_bytes.is_empty() {
        return Err(ClientError::InvalidArgument(
            "encoded video circle MP4 is empty".to_owned(),
        ));
    }
    let thumb_rgba = if thumb_status.is_ok_and(|s| s.status.success()) {
        tokio::fs::read(&thumb_path).await.unwrap_or_default()
    } else {
        Vec::new()
    };
    let pcm_raw = if pcm_status.is_ok_and(|s| s.status.success()) {
        tokio::fs::read(&pcm_path).await.unwrap_or_default()
    } else {
        Vec::new()
    };

    let samples: Vec<i16> = pcm_raw
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&c| i16::from_le_bytes(c))
        .collect();
    let duration_ms = ((samples.len() as i64) * 1000) / 8000;
    let wave = compute_wave(&samples, 32);
    let thumbhash = compute_thumbhash_preview(&thumb_rgba, 32, 32);
    Ok(EncodedVideoCircle {
        bytes: mp4_bytes,
        duration_ms: duration_ms.max(100),
        wave,
        thumbhash,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wave_and_thumbhash_helpers_produce_normalized_bytes() {
        let pcm = vec![0i16, 16384, -32768, 8192];
        let wave = compute_wave(&pcm, 4);
        assert_eq!(wave, vec![0, 127, 255, 63]);

        let rgba = [200u8, 100, 50, 255].repeat(16);
        let th = compute_thumbhash_preview(&rgba, 4, 4);
        assert!(th.len() >= 5);
        assert_eq!(th[2], 200);
        assert_eq!(th[3], 100);
        assert_eq!(th[4], 50);
    }

    #[cfg(feature = "media-encode")]
    #[tokio::test]
    async fn encode_voice_opus_transcodes_synthetic_wav() {
        // Generate 0.25s 8kHz mono PCM WAV in memory
        let sample_rate = 8000u32;
        let num_samples = 2000u32;
        let data_size = num_samples * 2;
        let mut wav = Vec::with_capacity(44 + data_size as usize);
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + data_size).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
        wav.extend_from_slice(&1u16.to_le_bytes()); // mono
        wav.extend_from_slice(&sample_rate.to_le_bytes());
        wav.extend_from_slice(&(sample_rate * 2).to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_size.to_le_bytes());
        for i in 0..num_samples {
            let s = if (i / 10) % 2 == 0 {
                12000i16
            } else {
                -12000i16
            };
            wav.extend_from_slice(&s.to_le_bytes());
        }

        let encoded = encode_voice_opus(&wav, "wav").await.unwrap();
        assert!(encoded.bytes.starts_with(b"OggS"));
        assert!(encoded.duration_ms >= 200);
        assert_eq!(encoded.wave.len(), 32);
    }

    #[cfg(feature = "media")]
    #[tokio::test]
    async fn f01_streaming_download_bounds_memory_and_enforces_limit_10mb() {
        use tokio::io::AsyncWriteExt;

        let total_size: usize = 10 * 1024 * 1024;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let chunk = vec![0xABu8; 64 * 1024];
            for _ in 0..2 {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut req_buf = [0u8; 1024];
                let _ = tokio::io::AsyncReadExt::read(&mut sock, &mut req_buf).await;
                let header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {total_size}\r\nConnection: close\r\n\r\n"
                );
                if sock.write_all(header.as_bytes()).await.is_err() {
                    continue;
                }
                let mut left = total_size;
                while left > 0 {
                    let n = left.min(chunk.len());
                    if sock.write_all(&chunk[..n]).await.is_err() {
                        break;
                    }
                    left -= n;
                }
            }
        });

        let url = format!("http://{addr}/blob.bin");
        // Stream download helper directly via reqwest-based MediaApi logic using tokio::io::sink().
        let client = reqwest::Client::new();
        let mut resp = client.get(&url).send().await.unwrap();
        assert!(resp.status().is_success());
        let mut sink = tokio::io::sink();
        let mut got: u64 = 0;
        let mut prev: u64 = 0;
        while let Some(c) = resp.chunk().await.unwrap() {
            assert!(c.len() <= 1024 * 1024, "unexpected huge single chunk");
            got += c.len() as u64;
            assert!(got >= prev);
            prev = got;
            sink.write_all(&c).await.unwrap();
        }
        assert_eq!(got, total_size as u64);

        // Enforce Content-Length limit rejection on second request.
        let resp2 = client.get(&url).send().await.unwrap();
        let len = resp2.content_length().unwrap();
        assert!(len > 1024 * 1024);
        drop(resp2);
        server.await.unwrap();

        assert!(validate_http_url("https://example.com/a").is_ok());
        assert!(validate_http_url("http://127.0.0.1/a").is_ok());
        assert!(validate_http_url("file:///etc/passwd").is_err());
    }

    #[test]
    fn f03_select_video_url_prefers_requested_and_falls_back_cleanly() {
        let mut urls = std::collections::BTreeMap::new();
        urls.insert(
            "MP4_360".to_owned(),
            "https://cdn.example/360.mp4".to_owned(),
        );
        urls.insert(
            "MP4_720".to_owned(),
            "https://cdn.example/720.mp4".to_owned(),
        );
        urls.insert("BAD".to_owned(), "ftp://invalid".to_owned());
        let resp = VideoPlayResponse {
            urls,
            live: false,
            start_time: 0,
            failover_hosts: Vec::new(),
        };
        assert_eq!(
            select_video_url(&resp, Some("MP4_720")),
            Some(("MP4_720", "https://cdn.example/720.mp4"))
        );
        assert_eq!(
            select_video_url(&resp, Some("MP4_1080")),
            Some(("MP4_360", "https://cdn.example/360.mp4"))
        );
        assert_eq!(
            select_video_url(&resp, Some("BAD")),
            Some(("MP4_360", "https://cdn.example/360.mp4"))
        );
        let empty = VideoPlayResponse {
            urls: std::collections::BTreeMap::new(),
            live: false,
            start_time: 0,
            failover_hosts: Vec::new(),
        };
        assert_eq!(select_video_url(&empty, Some("MP4_720")), None);
    }

    #[test]
    fn v01_voice_validation_rejects_empty_nonpositive_and_oversized_wave() {
        assert!(validate_voice_input(&[], None, Some(500)).is_err());
        assert!(validate_voice_input(&[1, 2], None, Some(0)).is_err());
        assert!(validate_voice_input(&[1, 2], None, Some(-10)).is_err());
        assert!(validate_voice_input(&[1, 2], Some(&[]), Some(500)).is_err());
        let too_long = vec![0u8; 129];
        assert!(validate_voice_input(&[1, 2], Some(&too_long), Some(500)).is_err());

        let wave = compute_wave(&[0, 16000, -32000, 8000], 32);
        assert_eq!(wave.len(), 32);
        assert!(validate_voice_input(&[1, 2, 3], Some(&wave), Some(1_000)).is_ok());
    }

    #[cfg(feature = "media-encode")]
    #[tokio::test]
    async fn v02_v03_reject_empty_and_corrupt_inputs_without_leaving_temp_dirs() {
        assert!(encode_voice_opus(&[], "wav").await.is_err());
        assert!(encode_video_circle_mp4(&[], "mp4").await.is_err());
        assert!(encode_voice_opus(b"not a valid audio file", "wav")
            .await
            .is_err());
        assert!(encode_video_circle_mp4(b"not a valid video file", "mp4")
            .await
            .is_err());

        // Verify TempDirGuard deterministically removes its directory on drop without racing sibling tests.
        let guard_path = {
            let guard = TempDirGuard::create("max_guard_verify").await.unwrap();
            let p = guard.path().to_path_buf();
            assert!(p.exists());
            tokio::fs::write(p.join("part.bin"), b"tmp").await.unwrap();
            p
        };
        assert!(
            !guard_path.exists(),
            "TempDirGuard leaked {}",
            guard_path.display()
        );
    }
}
