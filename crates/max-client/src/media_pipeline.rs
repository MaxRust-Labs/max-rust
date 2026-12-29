//! Pure-Rust media validation, MP4 `edts` sanitization, Range upload planning,
//! `NOTIF_ATTACH (136)` readiness correlation, RAII temp files, upload JSON parsing,
//! mojibake/filename sanitization, and orphan cleanup (`0.42.0`: `MEDX-01..MEDX-05c`).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use crate::error::ClientError;

// ---------------------------------------------------------------------------
// MEDX-01 · Pure-Rust OGG/Opus voice validator
// ---------------------------------------------------------------------------

/// Summary returned after validating an OGG/Opus voice payload (`MEDX-01`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedOpusVoice {
    pub channels: u8,
    pub pre_skip: u16,
    pub input_sample_rate: u32,
    pub bos_serial: u32,
    pub page_count: usize,
}

/// Compute standard Ogg CRC-32 (polynomial `0x04C1_1DB7`, init `0`, non-reflected, xorout `0`).
pub fn ogg_crc32(data: &[u8]) -> u32 {
    let mut crc = 0u32;
    for &byte in data {
        crc ^= (byte as u32) << 24;
        for _ in 0..8 {
            if (crc & 0x8000_0000) != 0 {
                crc = (crc << 1) ^ 0x04C1_1DB7;
            } else {
                crc <<= 1;
            }
        }
    }
    crc
}

/// Build a valid single-page Ogg CRC32 in place (helper used by tests and pure-Rust muxers).
pub fn patch_ogg_page_crc(page: &mut [u8]) {
    if page.len() < 27 {
        return;
    }
    page[22..26].copy_from_slice(&[0, 0, 0, 0]);
    let crc = ogg_crc32(page);
    page[22..26].copy_from_slice(&crc.to_le_bytes());
}

/// Strictly validate an OGG/Opus mono 48 kHz voice file without FFmpeg (`MEDX-01`).
/// Explicitly rejects WebM, WAV, and MP3 containers.
pub fn validate_ogg_opus_voice(bytes: &[u8]) -> Result<ValidatedOpusVoice, ClientError> {
    if bytes.is_empty() {
        return Err(ClientError::InvalidArgument(
            "voice payload is empty".to_owned(),
        ));
    }
    if bytes.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
        return Err(ClientError::InvalidArgument(
            "unsupported voice format: WebM (expected OGG/Opus mono 48 kHz)".to_owned(),
        ));
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WAVE" {
        return Err(ClientError::InvalidArgument(
            "unsupported voice format: WAV (expected OGG/Opus mono 48 kHz)".to_owned(),
        ));
    }
    if bytes.starts_with(b"ID3")
        || (bytes.len() >= 2 && bytes[0] == 0xFF && (bytes[1] & 0xE0) == 0xE0)
    {
        return Err(ClientError::InvalidArgument(
            "unsupported voice format: MP3 (expected OGG/Opus mono 48 kHz)".to_owned(),
        ));
    }

    let mut offset = 0usize;
    let mut page_count = 0usize;
    let mut validated_head: Option<(u8, u16, u32, u32)> = None;

    while offset < bytes.len() {
        if bytes.len() - offset < 27 {
            return Err(ClientError::InvalidArgument(
                "truncated OGG page header".to_owned(),
            ));
        }
        let header = &bytes[offset..offset + 27];
        if &header[0..4] != b"OggS" {
            return Err(ClientError::InvalidArgument(
                "invalid OGG capture pattern (expected OggS)".to_owned(),
            ));
        }
        let header_type = header[5];
        let serial = u32::from_le_bytes([header[14], header[15], header[16], header[17]]);
        let stored_crc = u32::from_le_bytes([header[22], header[23], header[24], header[25]]);
        let seg_count = header[26] as usize;
        let seg_table_end = offset
            .checked_add(27)
            .and_then(|v| v.checked_add(seg_count))
            .ok_or_else(|| ClientError::InvalidArgument("OGG header overflow".to_owned()))?;
        if seg_table_end > bytes.len() {
            return Err(ClientError::InvalidArgument(
                "truncated OGG segment table".to_owned(),
            ));
        }
        let body_len: usize = bytes[offset + 27..seg_table_end]
            .iter()
            .map(|&b| b as usize)
            .sum();
        let page_end = seg_table_end
            .checked_add(body_len)
            .ok_or_else(|| ClientError::InvalidArgument("OGG page overflow".to_owned()))?;
        if page_end > bytes.len() {
            return Err(ClientError::InvalidArgument(
                "truncated OGG page body".to_owned(),
            ));
        }

        let mut crc_copy = bytes[offset..page_end].to_vec();
        crc_copy[22..26].copy_from_slice(&[0, 0, 0, 0]);
        let actual_crc = ogg_crc32(&crc_copy);
        if actual_crc != stored_crc {
            return Err(ClientError::InvalidArgument(format!(
                "OGG page {page_count} CRC32 mismatch"
            )));
        }

        let body = &bytes[seg_table_end..page_end];
        if page_count == 0 {
            if (header_type & 0x02) == 0 {
                return Err(ClientError::InvalidArgument(
                    "first OGG page missing BOS flag".to_owned(),
                ));
            }
            if body.len() < 19 || &body[0..8] != b"OpusHead" {
                return Err(ClientError::InvalidArgument(
                    "first OGG page does not contain OpusHead".to_owned(),
                ));
            }
            let channels = body[9];
            if channels != 1 {
                return Err(ClientError::InvalidArgument(format!(
                    "voice Opus stream must be mono (got {channels} channels)"
                )));
            }
            let pre_skip = u16::from_le_bytes([body[10], body[11]]);
            let input_sample_rate = u32::from_le_bytes([body[12], body[13], body[14], body[15]]);
            if input_sample_rate != 48_000 {
                return Err(ClientError::InvalidArgument(format!(
                    "voice Opus sample rate must be 48000 Hz (got {input_sample_rate})"
                )));
            }
            validated_head = Some((channels, pre_skip, input_sample_rate, serial));
        }

        page_count += 1;
        offset = page_end;
    }

    let Some((channels, pre_skip, input_sample_rate, bos_serial)) = validated_head else {
        return Err(ClientError::InvalidArgument(
            "missing OpusHead BOS page".to_owned(),
        ));
    };

    Ok(ValidatedOpusVoice {
        channels,
        pre_skip,
        input_sample_rate,
        bos_serial,
        page_count,
    })
}

// ---------------------------------------------------------------------------
// MEDX-02 · Pure-Rust MP4 `edts` -> `free` sanitizer
// ---------------------------------------------------------------------------

/// Replace every `edts` box inside an MP4 container (`moov`/`trak` recursion) with `free`.
/// Returns the number of sanitized `edts` boxes. Does not require FFmpeg.
pub fn sanitize_mp4_edts_to_free(mp4: &mut [u8]) -> Result<usize, ClientError> {
    let len = mp4.len();
    sanitize_boxes(mp4, 0, len, 0)
}

fn sanitize_boxes(
    data: &mut [u8],
    start: usize,
    end: usize,
    depth: usize,
) -> Result<usize, ClientError> {
    if depth > 16 {
        return Err(ClientError::InvalidArgument(
            "MP4 box nesting exceeds safety limit".to_owned(),
        ));
    }
    let mut pos = start;
    let mut replaced = 0usize;
    while pos < end {
        if end - pos < 8 {
            return Err(ClientError::InvalidArgument(
                "truncated MP4 box header".to_owned(),
            ));
        }
        let size32 = u32::from_be_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]);
        let box_type = [data[pos + 4], data[pos + 5], data[pos + 6], data[pos + 7]];
        let (box_size, header_len) = if size32 == 1 {
            if end - pos < 16 {
                return Err(ClientError::InvalidArgument(
                    "truncated MP4 64-bit box header".to_owned(),
                ));
            }
            let size64 = u64::from_be_bytes([
                data[pos + 8],
                data[pos + 9],
                data[pos + 10],
                data[pos + 11],
                data[pos + 12],
                data[pos + 13],
                data[pos + 14],
                data[pos + 15],
            ]);
            let sz = usize::try_from(size64).map_err(|_| {
                ClientError::InvalidArgument("MP4 64-bit box size overflow".to_owned())
            })?;
            (sz, 16usize)
        } else if size32 == 0 {
            (end - pos, 8usize)
        } else {
            (size32 as usize, 8usize)
        };

        if box_size < header_len {
            return Err(ClientError::InvalidArgument(
                "MP4 box size smaller than header".to_owned(),
            ));
        }
        let box_end = pos
            .checked_add(box_size)
            .ok_or_else(|| ClientError::InvalidArgument("MP4 box end overflow".to_owned()))?;
        if box_end > end {
            return Err(ClientError::InvalidArgument(
                "MP4 box extends past parent boundary".to_owned(),
            ));
        }

        if &box_type == b"edts" {
            data[pos + 4..pos + 8].copy_from_slice(b"free");
            replaced += 1;
        } else if matches!(&box_type, b"moov" | b"trak") {
            replaced += sanitize_boxes(data, pos + header_len, box_end, depth + 1)?;
        }
        pos = box_end;
    }
    Ok(replaced)
}

// ---------------------------------------------------------------------------
// MEDX-03 · Sequential / opt-in parallel Range upload planner
// ---------------------------------------------------------------------------

/// One byte-range slice for resumable chunked uploads (`MEDX-03`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RangeChunk {
    pub index: usize,
    pub start: u64,
    pub end_inclusive: u64,
    pub total: u64,
}

impl RangeChunk {
    pub fn content_range_header(&self) -> String {
        format!("bytes {}-{}/{}", self.start, self.end_inclusive, self.total)
    }

    pub fn len(&self) -> u64 {
        self.end_inclusive.saturating_sub(self.start) + 1
    }

    pub fn is_empty(&self) -> bool {
        self.start > self.end_inclusive
    }
}

/// Upload plan enforcing sequential mode by default; parallel header is opt-in.
#[derive(Debug, Clone)]
pub struct RangeUploadPlan {
    pub total_bytes: u64,
    pub chunk_size: u64,
    pub parallel_enabled: bool,
    pub max_concurrency: usize,
    chunks: Vec<RangeChunk>,
}

impl RangeUploadPlan {
    pub fn new(
        total_bytes: u64,
        chunk_size: u64,
        parallel_enabled: bool,
        max_concurrency: usize,
    ) -> Result<Self, ClientError> {
        if chunk_size == 0 {
            return Err(ClientError::InvalidArgument(
                "chunk_size must be > 0".to_owned(),
            ));
        }
        let mut chunks = Vec::new();
        let mut start = 0u64;
        let mut index = 0usize;
        while start < total_bytes {
            let end_exclusive = start.saturating_add(chunk_size).min(total_bytes);
            chunks.push(RangeChunk {
                index,
                start,
                end_inclusive: end_exclusive - 1,
                total: total_bytes,
            });
            start = end_exclusive;
            index += 1;
        }
        let eff_conc = if parallel_enabled {
            max_concurrency.clamp(1, 8)
        } else {
            1
        };
        Ok(Self {
            total_bytes,
            chunk_size,
            parallel_enabled,
            max_concurrency: eff_conc,
            chunks,
        })
    }

    pub fn chunks(&self) -> &[RangeChunk] {
        &self.chunks
    }

    /// Returns `Some("parallel")` only when server support was explicitly enabled.
    pub fn uploading_mode_header(&self) -> Option<&'static str> {
        self.parallel_enabled.then_some("parallel")
    }
}

/// Monotonic, rate-limited progress emitter preventing backwards jumps and event floods.
#[derive(Debug)]
pub struct MonotonicProgressThrottle {
    min_interval: Duration,
    last_emitted: Option<Instant>,
    max_seen: u64,
}

impl MonotonicProgressThrottle {
    pub fn new(min_interval: Duration) -> Self {
        Self {
            min_interval,
            last_emitted: None,
            max_seen: 0,
        }
    }

    /// Returns `Some(clamped_bytes)` if an update should be emitted now.
    pub fn record(&mut self, transferred: u64, total: u64, now: Instant) -> Option<u64> {
        let clamped = transferred.max(self.max_seen).min(total);
        self.max_seen = clamped;
        let is_final = clamped >= total;
        let due = match self.last_emitted {
            None => true,
            Some(prev) => now.saturating_duration_since(prev) >= self.min_interval,
        };
        if is_final || due {
            self.last_emitted = Some(now);
            Some(clamped)
        } else {
            None
        }
    }
}

// ---------------------------------------------------------------------------
// MEDX-04 · `NOTIF_ATTACH (136)` readiness tracker (early push + account isolation)
// ---------------------------------------------------------------------------

/// Correlates server `NOTIF_ATTACH (136)` processing confirmations with uploads (`MEDX-04`).
/// Handles early pushes arriving before the HTTP response and ignores cross-account pushes.
#[derive(Debug, Default)]
pub struct AttachReadyTracker {
    ready: HashSet<(i64, i64)>,
    errors: HashMap<(i64, i64), String>,
}

impl AttachReadyTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn on_notif_attach(&mut self, account_id: i64, attach_id: i64, error: Option<String>) {
        let key = (account_id, attach_id);
        match error {
            Some(msg) => {
                self.errors.insert(key, msg);
            }
            None => {
                self.errors.remove(&key);
                self.ready.insert(key);
            }
        }
    }

    /// Check readiness strictly within `expected_account_id`.
    /// Returns `Some(Ok(()))` if ready, `Some(Err(reason))` if failed, `None` if pending.
    pub fn poll_status(
        &self,
        expected_account_id: i64,
        attach_id: i64,
    ) -> Option<Result<(), String>> {
        let key = (expected_account_id, attach_id);
        if let Some(err) = self.errors.get(&key) {
            return Some(Err(err.clone()));
        }
        if self.ready.contains(&key) {
            return Some(Ok(()));
        }
        None
    }

    pub fn clear_account(&mut self, account_id: i64) {
        self.ready.retain(|(acc, _)| *acc != account_id);
        self.errors.retain(|&(acc, _), _| acc != account_id);
    }
}

// ---------------------------------------------------------------------------
// MEDX-05 · RAII temp file handle & adaptive transfer timeout
// ---------------------------------------------------------------------------

/// RAII handle owning a temporary media file. Deletes the file on `Drop` unless persisted.
#[derive(Debug)]
pub struct MediaFileHandle {
    path: Option<PathBuf>,
}

impl MediaFileHandle {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: Some(path.into()),
        }
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Disarm automatic cleanup and return the owned path.
    pub fn persist(mut self) -> Option<PathBuf> {
        self.path.take()
    }
}

impl Drop for MediaFileHandle {
    fn drop(&mut self) {
        if let Some(p) = self.path.take() {
            drop(std::fs::remove_file(p));
        }
    }
}

/// Compute a speed-adaptive transfer timeout bounded by `[min_timeout, max_timeout]`.
pub fn adaptive_transfer_timeout(
    bytes: u64,
    estimated_bps: u64,
    min_timeout: Duration,
    max_timeout: Duration,
) -> Duration {
    let bps = estimated_bps.max(1024);
    let secs = bytes.div_ceil(bps).saturating_add(5);
    Duration::from_secs(secs).clamp(min_timeout, max_timeout.max(min_timeout))
}

// ---------------------------------------------------------------------------
// MEDX-05a · Strict upload HTTP 200 JSON parser (rejects error_msg/error_code)
// ---------------------------------------------------------------------------

/// Parsed upload response distinguishing valid tokens from HTTP-200 error bodies (`MEDX-05a`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParsedUploadToken {
    Photo {
        token: String,
    },
    Video {
        id: Option<i64>,
        token: Option<String>,
    },
}

pub fn parse_upload_response_json(
    body: &str,
    is_video: bool,
) -> Result<ParsedUploadToken, ClientError> {
    let val: serde_json::Value = serde_json::from_str(body)
        .map_err(|e| ClientError::InvalidArgument(format!("invalid upload JSON: {e}")))?;
    if let Some(err_msg) = val.get("error_msg").and_then(|v| v.as_str()) {
        return Err(ClientError::InvalidArgument(format!(
            "upload rejected by server: {err_msg}"
        )));
    }
    if let Some(err_code) = val.get("error_code").and_then(|v| v.as_i64()) {
        if err_code != 0 {
            return Err(ClientError::InvalidArgument(format!(
                "upload rejected with error_code {err_code}"
            )));
        }
    }
    if is_video {
        let obj = if let Some(arr) = val.as_array() {
            arr.first().ok_or_else(|| {
                ClientError::InvalidArgument("empty video upload response array".to_owned())
            })?
        } else {
            &val
        };
        let id = obj
            .get("videoId")
            .or_else(|| obj.get("id"))
            .and_then(|v| v.as_i64());
        let token = obj.get("token").and_then(|v| v.as_str()).map(str::to_owned);
        if id.is_none() && token.as_deref().is_none_or(str::is_empty) {
            return Err(ClientError::InvalidArgument(
                "video upload response missing id/token".to_owned(),
            ));
        }
        return Ok(ParsedUploadToken::Video { id, token });
    }

    if let Some(tok) = val.get("photoToken").and_then(|v| v.as_str()) {
        if !tok.is_empty() {
            return Ok(ParsedUploadToken::Photo {
                token: tok.to_owned(),
            });
        }
    }
    if let Some(photos) = val.get("photos").and_then(|v| v.as_object()) {
        for entry in photos.values() {
            if let Some(tok) = entry.get("token").and_then(|v| v.as_str()) {
                if !tok.is_empty() {
                    return Ok(ParsedUploadToken::Photo {
                        token: tok.to_owned(),
                    });
                }
            }
        }
    }
    Err(ClientError::InvalidArgument(
        "photo upload response missing token".to_owned(),
    ))
}

// ---------------------------------------------------------------------------
// MEDX-05b · Reversible Latin-1 mojibake repair & safe header/disk filenames
// ---------------------------------------------------------------------------

/// Attempt reversible repair of UTF-8 text mis-decoded as ISO-8859-1 (Latin-1).
/// Leaves valid non-Latin-1 Unicode (such as proper Cyrillic) untouched.
pub fn repair_latin1_mojibake(input: &str) -> String {
    if input.is_ascii() {
        return input.to_owned();
    }
    // Only consider strings where every character fits inside 0x00..=0xFF.
    if !input.chars().all(|c| (c as u32) <= 0xFF) {
        return input.to_owned();
    }
    let bytes: Vec<u8> = input.chars().map(|c| c as u8).collect();
    match String::from_utf8(bytes) {
        Ok(recovered) if recovered != input => recovered,
        _ => input.to_owned(),
    }
}

/// Strip CR, LF, quotes, backslashes, and semicolons from HTTP header parameters.
pub fn sanitize_header_param(raw: &str) -> String {
    raw.chars()
        .filter(|c| !matches!(c, '\r' | '\n' | '"' | '\\' | ';'))
        .collect::<String>()
        .trim()
        .to_owned()
}

/// Produce a safe single-segment filename for disk storage, separate from display names.
pub fn sanitize_disk_filename(display_name: &str) -> String {
    let repaired = repair_latin1_mojibake(display_name);
    let base = repaired.rsplit(['/', '\\']).next().unwrap_or("file").trim();
    let cleaned: String = base
        .chars()
        .map(|c| {
            if c.is_control()
                || matches!(
                    c,
                    '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' | ';'
                )
            {
                '_'
            } else {
                c
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches(['.', ' ']);
    if trimmed.is_empty() {
        "file".to_owned()
    } else {
        trimmed.chars().take(120).collect()
    }
}

// ---------------------------------------------------------------------------
// MEDX-05c · Orphaned upload temp cleanup scheduler & FD opening policy
// ---------------------------------------------------------------------------

/// Policy documenting eager vs lazy file descriptor opening (`share-eager-fd-opening`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FdOpeningPolicy {
    #[default]
    Eager,
    Lazy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CleanupReport {
    pub files_removed: usize,
    pub bytes_reclaimed: u64,
}

/// Scans an upload scratch directory and removes stale orphaned temp files.
#[derive(Debug, Clone)]
pub struct UploadsCleanupScheduler {
    scratch_dir: PathBuf,
    max_age: Duration,
}

impl UploadsCleanupScheduler {
    pub fn new(scratch_dir: impl Into<PathBuf>, max_age: Duration) -> Self {
        Self {
            scratch_dir: scratch_dir.into(),
            max_age,
        }
    }

    pub fn sweep(&self, now: SystemTime) -> Result<CleanupReport, ClientError> {
        let mut report = CleanupReport::default();
        let entries = match std::fs::read_dir(&self.scratch_dir) {
            Ok(rd) => rd,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(report),
            Err(e) => {
                return Err(ClientError::InvalidArgument(format!(
                    "failed to read upload scratch dir: {e}"
                )));
            }
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            let Ok(modified) = meta.modified() else {
                continue;
            };
            let age = now.duration_since(modified).unwrap_or(Duration::ZERO);
            if age >= self.max_age && std::fs::remove_file(&path).is_ok() {
                report.files_removed += 1;
                report.bytes_reclaimed += meta.len();
            }
        }
        Ok(report)
    }
}

// ---------------------------------------------------------------------------
// 0.89.0 · OperationTracker, ProgressUnit & MonotonicProgressThrottle (PROGRESS-01..05)
// ---------------------------------------------------------------------------

#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct OperationId(pub String);

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum OperationPhase {
    Queued,
    Running,
    Paused,
    Finalizing,
    Completed,
    Cancelled,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ProgressUnit {
    Bytes { done: u64, total: Option<u64> },
    Items { done: u64, total: Option<u64> },
    Steps { done: u64, total: Option<u64> },
    Indeterminate { label: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum OperationControlAction {
    Pause,
    Resume,
    Cancel,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum OperationOutcome {
    Succeeded,
    Partial { succeeded: u64, failed: u64 },
    Cancelled,
    Failed { reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct OperationSnapshot {
    pub id: OperationId,
    pub kind: String,
    pub phase: OperationPhase,
    pub progress: ProgressUnit,
    pub outcome: Option<OperationOutcome>,
    pub updated_at_ms: i64,
}

impl OperationSnapshot {
    pub fn is_terminal(&self) -> bool {
        matches!(
            self.phase,
            OperationPhase::Completed | OperationPhase::Cancelled | OperationPhase::Failed
        )
    }

    pub fn supported_controls(&self) -> Vec<(OperationControlAction, Option<&'static str>)> {
        match self.phase {
            OperationPhase::Queued | OperationPhase::Running => vec![
                (OperationControlAction::Pause, None),
                (OperationControlAction::Cancel, None),
            ],
            OperationPhase::Paused => vec![
                (OperationControlAction::Resume, None),
                (OperationControlAction::Cancel, None),
            ],
            OperationPhase::Finalizing => vec![
                (
                    OperationControlAction::Pause,
                    Some("cannot pause while finalizing"),
                ),
                (
                    OperationControlAction::Cancel,
                    Some("cannot cancel while finalizing"),
                ),
            ],
            OperationPhase::Completed | OperationPhase::Cancelled | OperationPhase::Failed => {
                Vec::new()
            }
        }
    }
}

/// Millisecond-based progress event throttle for [`OperationTracker`] (`PROGRESS-03`).
#[derive(Debug, Clone, Copy)]
pub struct OperationProgressThrottle {
    min_interval_ms: i64,
    last_emit_ms: Option<i64>,
}

impl OperationProgressThrottle {
    pub fn new(min_interval_ms: i64) -> Self {
        Self {
            min_interval_ms: min_interval_ms.max(0),
            last_emit_ms: None,
        }
    }

    pub fn should_emit(&mut self, now_ms: i64, force_terminal: bool) -> bool {
        if force_terminal {
            self.last_emit_ms = Some(now_ms);
            return true;
        }
        match self.last_emit_ms {
            None => {
                self.last_emit_ms = Some(now_ms);
                true
            }
            Some(prev) if now_ms.saturating_sub(prev) >= self.min_interval_ms => {
                self.last_emit_ms = Some(now_ms);
                true
            }
            Some(_) => false,
        }
    }
}

#[derive(Debug, Default)]
pub struct OperationTracker {
    snapshots: std::collections::BTreeMap<OperationId, OperationSnapshot>,
    throttles: std::collections::BTreeMap<OperationId, OperationProgressThrottle>,
}

impl OperationTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(
        &mut self,
        id: OperationId,
        kind: impl Into<String>,
        progress: ProgressUnit,
        throttle_ms: i64,
        now_ms: i64,
    ) -> OperationSnapshot {
        let snap = OperationSnapshot {
            id: id.clone(),
            kind: kind.into(),
            phase: OperationPhase::Queued,
            progress,
            outcome: None,
            updated_at_ms: now_ms,
        };
        self.throttles
            .insert(id.clone(), OperationProgressThrottle::new(throttle_ms));
        self.snapshots.insert(id, snap.clone());
        snap
    }

    pub fn update_progress(
        &mut self,
        id: &OperationId,
        progress: ProgressUnit,
        now_ms: i64,
    ) -> Option<OperationSnapshot> {
        let snap = self.snapshots.get_mut(id)?;
        if snap.is_terminal() {
            return None;
        }
        if snap.phase == OperationPhase::Queued {
            snap.phase = OperationPhase::Running;
        }
        snap.progress = progress;
        snap.updated_at_ms = now_ms;
        let emit = self
            .throttles
            .get_mut(id)
            .map(|t| t.should_emit(now_ms, false))
            .unwrap_or(true);
        if emit {
            Some(snap.clone())
        } else {
            None
        }
    }

    pub fn control(
        &mut self,
        id: &OperationId,
        action: OperationControlAction,
        now_ms: i64,
    ) -> Result<OperationSnapshot, &'static str> {
        let Some(snap) = self.snapshots.get_mut(id) else {
            return Err("operation not found");
        };
        if snap.is_terminal() {
            return Err("operation already terminal");
        }
        match action {
            OperationControlAction::Pause => {
                if matches!(snap.phase, OperationPhase::Queued | OperationPhase::Running) {
                    snap.phase = OperationPhase::Paused;
                    snap.updated_at_ms = now_ms;
                    Ok(snap.clone())
                } else {
                    Err("pause not allowed in current phase")
                }
            }
            OperationControlAction::Resume => {
                if snap.phase == OperationPhase::Paused {
                    snap.phase = OperationPhase::Running;
                    snap.updated_at_ms = now_ms;
                    Ok(snap.clone())
                } else {
                    Err("resume only allowed when paused")
                }
            }
            OperationControlAction::Cancel => {
                if snap.phase == OperationPhase::Finalizing {
                    return Err("cannot cancel while finalizing");
                }
                snap.phase = OperationPhase::Cancelled;
                snap.outcome = Some(OperationOutcome::Cancelled);
                snap.updated_at_ms = now_ms;
                if let Some(t) = self.throttles.get_mut(id) {
                    t.should_emit(now_ms, true);
                }
                Ok(snap.clone())
            }
        }
    }

    /// Transitions an operation to a terminal outcome exactly once.
    /// Returns `false` if a terminal outcome (`Completed`, `Cancelled`, `Failed`) was already set.
    pub fn finish(&mut self, id: &OperationId, outcome: OperationOutcome, now_ms: i64) -> bool {
        let Some(snap) = self.snapshots.get_mut(id) else {
            return false;
        };
        if snap.is_terminal() {
            return false;
        }
        snap.phase = match &outcome {
            OperationOutcome::Succeeded | OperationOutcome::Partial { .. } => {
                OperationPhase::Completed
            }
            OperationOutcome::Cancelled => OperationPhase::Cancelled,
            OperationOutcome::Failed { .. } => OperationPhase::Failed,
        };
        snap.outcome = Some(outcome);
        snap.updated_at_ms = now_ms;
        if let Some(t) = self.throttles.get_mut(id) {
            t.should_emit(now_ms, true);
        }
        true
    }

    pub fn snapshot(&self, id: &OperationId) -> Option<&OperationSnapshot> {
        self.snapshots.get(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_ogg_opus_page(channels: u8, sample_rate: u32, bos: bool) -> Vec<u8> {
        let mut body = Vec::new();
        body.extend_from_slice(b"OpusHead");
        body.push(1); // version
        body.push(channels);
        body.extend_from_slice(&312u16.to_le_bytes());
        body.extend_from_slice(&sample_rate.to_le_bytes());
        body.extend_from_slice(&0i16.to_le_bytes());
        body.push(0); // mapping family

        let mut page = Vec::new();
        page.extend_from_slice(b"OggS");
        page.push(0); // stream version
        page.push(if bos { 0x02 } else { 0x00 });
        page.extend_from_slice(&0u64.to_le_bytes()); // granule
        page.extend_from_slice(&42u32.to_le_bytes()); // serial
        page.extend_from_slice(&0u32.to_le_bytes()); // seq
        page.extend_from_slice(&0u32.to_le_bytes()); // crc placeholder
        page.push(1); // seg count
        page.push(body.len() as u8);
        page.extend_from_slice(&body);
        patch_ogg_page_crc(&mut page);
        page
    }

    #[test]
    fn ogg_opus_validator_accepts_valid_and_rejects_bad_formats() {
        let valid = build_ogg_opus_page(1, 48_000, true);
        let res = validate_ogg_opus_voice(&valid).unwrap();
        assert_eq!(res.channels, 1);
        assert_eq!(res.input_sample_rate, 48_000);
        assert_eq!(res.bos_serial, 42);

        let stereo = build_ogg_opus_page(2, 48_000, true);
        assert!(validate_ogg_opus_voice(&stereo).is_err());

        let bad_rate = build_ogg_opus_page(1, 16_000, true);
        assert!(validate_ogg_opus_voice(&bad_rate).is_err());

        let mut corrupted = valid.clone();
        let last = corrupted.len() - 1;
        corrupted[last] ^= 0x01;
        assert!(validate_ogg_opus_voice(&corrupted).is_err());

        assert!(validate_ogg_opus_voice(&[0x1A, 0x45, 0xDF, 0xA3, 0x00]).is_err());
        assert!(validate_ogg_opus_voice(b"RIFF\x00\x00\x00\x00WAVEfmt ").is_err());
        assert!(validate_ogg_opus_voice(b"ID3\x04\x00\x00").is_err());
    }

    #[test]
    fn mp4_edts_sanitizer_rewrites_nested_box_to_free() {
        // moov(24) -> trak(16) -> edts(8)
        let mut mp4 = Vec::new();
        mp4.extend_from_slice(&24u32.to_be_bytes());
        mp4.extend_from_slice(b"moov");
        mp4.extend_from_slice(&16u32.to_be_bytes());
        mp4.extend_from_slice(b"trak");
        mp4.extend_from_slice(&8u32.to_be_bytes());
        mp4.extend_from_slice(b"edts");

        let count = sanitize_mp4_edts_to_free(&mut mp4).unwrap();
        assert_eq!(count, 1);
        assert_eq!(&mp4[20..24], b"free");
    }

    #[test]
    fn range_plan_and_progress_throttle_work() {
        let plan = RangeUploadPlan::new(250, 100, false, 4).unwrap();
        assert_eq!(plan.chunks().len(), 3);
        assert_eq!(plan.chunks()[0].content_range_header(), "bytes 0-99/250");
        assert_eq!(plan.chunks()[2].content_range_header(), "bytes 200-249/250");
        assert_eq!(plan.max_concurrency, 1);
        assert!(plan.uploading_mode_header().is_none());

        let par = RangeUploadPlan::new(250, 100, true, 16).unwrap();
        assert_eq!(par.max_concurrency, 8);
        assert_eq!(par.uploading_mode_header(), Some("parallel"));

        let now = Instant::now();
        let mut thr = MonotonicProgressThrottle::new(Duration::from_millis(100));
        assert_eq!(thr.record(50, 200, now), Some(50));
        assert_eq!(thr.record(40, 200, now + Duration::from_millis(10)), None);
        assert_eq!(
            thr.record(200, 200, now + Duration::from_millis(20)),
            Some(200)
        );
    }

    #[test]
    fn attach_ready_tracker_handles_early_push_and_account_isolation() {
        let mut tr = AttachReadyTracker::new();
        tr.on_notif_attach(1, 555, None); // early push before HTTP finishes
        assert_eq!(tr.poll_status(1, 555), Some(Ok(())));
        assert_eq!(tr.poll_status(2, 555), None); // different account ignored
        tr.on_notif_attach(2, 555, Some("decode failed".to_owned()));
        assert_eq!(
            tr.poll_status(2, 555),
            Some(Err("decode failed".to_owned()))
        );
        tr.clear_account(1);
        assert_eq!(tr.poll_status(1, 555), None);
    }

    #[test]
    fn upload_json_parser_rejects_http_200_errors() {
        let err_json = r#"{"error_code": 102, "error_msg": "bad image"}"#;
        assert!(parse_upload_response_json(err_json, false).is_err());

        let photo = r#"{"photos": {"k1": {"token": "ptok"}}}"#;
        assert_eq!(
            parse_upload_response_json(photo, false).unwrap(),
            ParsedUploadToken::Photo {
                token: "ptok".to_owned()
            }
        );

        let video_arr = r#"[{"videoId": 77, "token": "vtok"}]"#;
        assert_eq!(
            parse_upload_response_json(video_arr, true).unwrap(),
            ParsedUploadToken::Video {
                id: Some(77),
                token: Some("vtok".to_owned())
            }
        );
    }

    #[test]
    fn mojibake_header_and_disk_filename_sanitization() {
        let utf8_cyr = "привет.txt";
        let mojibake: String = utf8_cyr.as_bytes().iter().map(|&b| b as char).collect();
        assert_eq!(repair_latin1_mojibake(&mojibake), "привет.txt");
        assert_eq!(repair_latin1_mojibake("привет.txt"), "привет.txt");

        assert_eq!(sanitize_header_param("a\"b\r\nc;d\\e"), "abcde");
        assert_eq!(
            sanitize_disk_filename("../../bad:name?.pdf"),
            "bad_name_.pdf"
        );
    }

    #[test]
    fn media_file_handle_and_cleanup_scheduler() {
        let dir = std::env::temp_dir().join(format!("max_rust_medx_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f1 = dir.join("orphan.tmp");
        std::fs::write(&f1, b"12345").unwrap();
        {
            let _h = MediaFileHandle::new(&f1);
        }
        assert!(!f1.exists());

        let f2 = dir.join("stale.tmp");
        std::fs::write(&f2, b"abcdef").unwrap();
        let sched = UploadsCleanupScheduler::new(&dir, Duration::ZERO);
        let rep = sched
            .sweep(SystemTime::now() + Duration::from_secs(1))
            .unwrap();
        assert_eq!(rep.files_removed, 1);
        assert_eq!(rep.bytes_reclaimed, 6);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn progress_01_05_cancel_complete_race_throttle_and_indeterminate() {
        let mut tracker = OperationTracker::new();
        let id = OperationId("op-1".into());
        tracker.register(
            id.clone(),
            "media_upload",
            ProgressUnit::Indeterminate {
                label: "preparing".into(),
            },
            100,
            0,
        );

        assert!(tracker
            .update_progress(
                &id,
                ProgressUnit::Bytes {
                    done: 10,
                    total: None
                },
                10
            )
            .is_some());
        // Throttled update inside 100ms window returns None.
        assert!(tracker
            .update_progress(
                &id,
                ProgressUnit::Bytes {
                    done: 20,
                    total: None
                },
                50
            )
            .is_none());

        // Cancel wins terminal race; later finish() returns false without overwriting outcome.
        let cancelled = tracker
            .control(&id, OperationControlAction::Cancel, 60)
            .unwrap();
        assert_eq!(cancelled.phase, OperationPhase::Cancelled);
        assert!(!tracker.finish(&id, OperationOutcome::Succeeded, 70));
        assert_eq!(
            tracker.snapshot(&id).unwrap().outcome,
            Some(OperationOutcome::Cancelled)
        );
    }
}
