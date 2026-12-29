//! Disk LRU `MediaCache` with single-flight deduplication and generation invalidation,
//! pinned `keep_` region (`DeletedMediaKeeper`), `CacheJanitor`, download resume checks,
//! portable `ObjectStore`, and `CallSoundAssets` (`0.43.0`: `MEDX-06..MEDX-11`).

use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tokio::sync::{Mutex, Notify};

use crate::error::ClientError;

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Boxed future helper for `ObjectStore` without requiring `async_trait`.
pub type StoreBoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

// ---------------------------------------------------------------------------
// MEDX-06 · Deterministic keys, single-flight dedup, generation-safe MediaCache
// ---------------------------------------------------------------------------

/// Compute a deterministic, filesystem-safe hex cache key (64-bit FNV-1a x 2).
pub fn deterministic_cache_key(category: CacheCategory, logical_id: &str) -> String {
    let mut h1: u64 = 0xcbf2_9ce4_8422_2325;
    let mut h2: u64 = 0x9e37_79b9_7f4a_7c15;
    for b in category
        .dir_name()
        .bytes()
        .chain(std::iter::once(b':'))
        .chain(logical_id.bytes())
    {
        h1 ^= b as u64;
        h1 = h1.wrapping_mul(0x0100_0000_01b3);
        h2 ^= (b as u64).rotate_left(13);
        h2 = h2.wrapping_mul(0x517c_c1b7_2722_0a95);
    }
    format!("{h1:016x}{h2:016x}")
}

/// Logical storage bucket tracked by [`CacheJanitor`] (`MEDX-08`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CacheCategory {
    Photos,
    Videos,
    Files,
    Voice,
    Stickers,
    KeptMedia,
    Database,
}

impl CacheCategory {
    pub const ALL_LRU: [CacheCategory; 5] = [
        Self::Photos,
        Self::Videos,
        Self::Files,
        Self::Voice,
        Self::Stickers,
    ];

    pub const fn dir_name(self) -> &'static str {
        match self {
            Self::Photos => "photos",
            Self::Videos => "videos",
            Self::Files => "files",
            Self::Voice => "voice",
            Self::Stickers => "stickers",
            Self::KeptMedia => "kept_media",
            Self::Database => "database",
        }
    }
}

/// Configuration for [`MediaCache`] and [`DeletedMediaKeeper`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MediaCacheConfig {
    pub max_lru_bytes: u64,
    pub max_single_file_bytes: u64,
    pub max_keep_bytes: u64,
}

impl Default for MediaCacheConfig {
    fn default() -> Self {
        Self {
            max_lru_bytes: 256 * 1024 * 1024,
            max_single_file_bytes: 64 * 1024 * 1024,
            max_keep_bytes: 128 * 1024 * 1024,
        }
    }
}

/// Explicit outcome returned by [`MediaCache::keep_media`] (`MEDX-07`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeepOutcome {
    Stored(PathBuf),
    RegionFull {
        used_bytes: u64,
        limit_bytes: u64,
        requested_bytes: u64,
    },
    ExceedsSingleFileLimit,
}

/// Result of attempting to commit a fetched file under a captured generation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CacheCommitOutcome {
    Stored(PathBuf),
    StaleGeneration,
}

#[derive(Debug, Clone)]
struct IndexEntry {
    category: CacheCategory,
    path: PathBuf,
    size: u64,
    last_access_seq: u64,
}

#[derive(Default)]
struct CacheState {
    generation: u64,
    access_seq: u64,
    lru_bytes: u64,
    keep_bytes: u64,
    entries: HashMap<String, IndexEntry>,
    lru_order: BTreeMap<u64, String>,
    kept: HashMap<String, IndexEntry>,
    in_flight: HashMap<String, Arc<Notify>>,
}

/// Disk-backed LRU media cache with atomic writes, single-flight coalescing,
/// generation-safe `clear()`, and an isolated `keep_` region (`MEDX-06`, `MEDX-07`).
#[derive(Clone)]
pub struct MediaCache {
    root: PathBuf,
    config: MediaCacheConfig,
    state: Arc<Mutex<CacheState>>,
}

impl MediaCache {
    pub fn new(root: impl Into<PathBuf>, config: MediaCacheConfig) -> Self {
        Self {
            root: root.into(),
            config,
            state: Arc::new(Mutex::new(CacheState::default())),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub async fn generation(&self) -> u64 {
        self.state.lock().await.generation
    }

    fn lru_path(&self, category: CacheCategory, key: &str) -> PathBuf {
        self.root.join(category.dir_name()).join(key)
    }

    fn keep_path(&self, key: &str) -> PathBuf {
        self.root
            .join(CacheCategory::KeptMedia.dir_name())
            .join(format!("keep_{key}"))
    }

    /// Look up an existing cached file and bump its LRU access sequence.
    pub async fn get(&self, category: CacheCategory, logical_id: &str) -> Option<PathBuf> {
        let key = deterministic_cache_key(category, logical_id);
        let mut st = self.state.lock().await;
        st.access_seq += 1;
        let seq = st.access_seq;
        let (old_seq, exists, path, sz) = {
            let entry = st.entries.get(&key)?;
            (
                entry.last_access_seq,
                entry.path.exists(),
                entry.path.clone(),
                entry.size,
            )
        };
        st.lru_order.remove(&old_seq);
        if !exists {
            st.entries.remove(&key);
            st.lru_bytes = st.lru_bytes.saturating_sub(sz);
            return None;
        }
        if let Some(entry) = st.entries.get_mut(&key) {
            entry.last_access_seq = seq;
        }
        st.lru_order.insert(seq, key);
        Some(path)
    }

    /// Atomically commit `bytes` into the LRU cache only if `expected_generation` is still current.
    /// Prevents pre-`clear()` in-flight fetches from resurrecting stale entries.
    pub async fn put_with_generation(
        &self,
        category: CacheCategory,
        logical_id: &str,
        bytes: &[u8],
        expected_generation: u64,
    ) -> Result<CacheCommitOutcome, ClientError> {
        let size = bytes.len() as u64;
        if size > self.config.max_single_file_bytes {
            return Err(ClientError::InvalidArgument(format!(
                "file size {size} exceeds max_single_file_bytes {}",
                self.config.max_single_file_bytes
            )));
        }

        let key = deterministic_cache_key(category, logical_id);
        // Use a unique version suffix per write so an evicted path unlinked outside
        // the mutex can never delete a newer version of the same logical key (LRUPERF-03).
        let version = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let target = self.lru_path(category, &format!("{key}.{version}"));
        let tmp = target.with_extension(format!("tmp.{}.{version}", std::process::id()));

        {
            let st = self.state.lock().await;
            if st.generation != expected_generation {
                return Ok(CacheCommitOutcome::StaleGeneration);
            }
        }

        write_file_atomic(&tmp, &target, bytes)?;

        let to_remove = {
            let mut st = self.state.lock().await;
            if st.generation != expected_generation {
                // Do not insert stale result or delete any file created by a newer generation.
                drop(st);
                drop(std::fs::remove_file(&target));
                return Ok(CacheCommitOutcome::StaleGeneration);
            }

            let mut to_remove = Vec::new();
            if let Some(old) = st.entries.remove(&key) {
                st.lru_order.remove(&old.last_access_seq);
                st.lru_bytes = st.lru_bytes.saturating_sub(old.size);
                to_remove.push(old.path);
            }
            st.access_seq += 1;
            let seq = st.access_seq;
            st.lru_bytes = st.lru_bytes.saturating_add(size);
            st.lru_order.insert(seq, key.clone());
            st.entries.insert(
                key,
                IndexEntry {
                    category,
                    path: target.clone(),
                    size,
                    last_access_seq: seq,
                },
            );
            to_remove.extend(evict_lru_locked(&mut st, self.config.max_lru_bytes));
            to_remove
        };
        for p in to_remove {
            drop(std::fs::remove_file(p));
        }
        Ok(CacheCommitOutcome::Stored(target))
    }

    /// Fetch-or-get with single-flight deduplication: 20 concurrent callers share 1 fetch.
    pub async fn get_or_fetch<F, Fut>(
        &self,
        category: CacheCategory,
        logical_id: &str,
        fetch: F,
    ) -> Result<PathBuf, ClientError>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<Vec<u8>, ClientError>>,
    {
        let key = deterministic_cache_key(category, logical_id);
        let (notify, captured_gen) = loop {
            if let Some(path) = self.get(category, logical_id).await {
                return Ok(path);
            }
            let wait_notify = {
                let mut st = self.state.lock().await;
                if let Some(existing) = st.in_flight.get(&key) {
                    Some(Arc::clone(existing))
                } else {
                    let n = Arc::new(Notify::new());
                    let n_clone = Arc::clone(&n);
                    st.in_flight.insert(key.clone(), n);
                    break (n_clone, st.generation);
                }
            };
            if let Some(n) = wait_notify {
                n.notified().await;
            }
        };

        let fetch_res = fetch().await;
        let commit_res = match fetch_res {
            Ok(bytes) => {
                match self
                    .put_with_generation(category, logical_id, &bytes, captured_gen)
                    .await
                {
                    Ok(CacheCommitOutcome::Stored(p)) => Ok(p),
                    Ok(CacheCommitOutcome::StaleGeneration) => Err(ClientError::InvalidArgument(
                        "cache cleared during in-flight fetch".to_owned(),
                    )),
                    Err(e) => Err(e),
                }
            }
            Err(e) => Err(e),
        };

        {
            let mut st = self.state.lock().await;
            st.in_flight.remove(&key);
        }
        notify.notify_waiters();
        commit_res
    }

    /// Clear LRU entries and advance the cache generation counter so in-flight writes are ignored.
    /// Does NOT touch the pinned `keep_` region (`MEDX-07`).
    pub async fn clear(&self) {
        let paths_to_remove: Vec<PathBuf> = {
            let mut st = self.state.lock().await;
            st.generation = st.generation.saturating_add(1);
            st.lru_bytes = 0;
            st.lru_order.clear();
            st.entries.drain().map(|(_, e)| e.path).collect()
        };
        for p in paths_to_remove {
            drop(std::fs::remove_file(p));
        }
    }

    /// Save media for a deleted message in the pinned `keep_` region (`DeletedMediaKeeper`, `MEDX-07`).
    /// Never evicts LRU entries and never fails normal cache operations when full.
    pub async fn keep_media(
        &self,
        logical_id: &str,
        bytes: &[u8],
    ) -> Result<KeepOutcome, ClientError> {
        let size = bytes.len() as u64;
        if size > self.config.max_single_file_bytes {
            return Ok(KeepOutcome::ExceedsSingleFileLimit);
        }
        let key = deterministic_cache_key(CacheCategory::KeptMedia, logical_id);
        let mut st = self.state.lock().await;
        let existing_sz = st.kept.get(&key).map(|e| e.size).unwrap_or(0);
        let projected = st
            .keep_bytes
            .saturating_sub(existing_sz)
            .saturating_add(size);
        if projected > self.config.max_keep_bytes {
            return Ok(KeepOutcome::RegionFull {
                used_bytes: st.keep_bytes,
                limit_bytes: self.config.max_keep_bytes,
                requested_bytes: size,
            });
        }
        let target = self.keep_path(&key);
        let tmp = target.with_extension(format!(
            "keep.tmp.{}.{}",
            std::process::id(),
            TMP_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        write_file_atomic(&tmp, &target, bytes)?;
        st.access_seq += 1;
        let seq = st.access_seq;
        st.keep_bytes = projected;
        st.kept.insert(
            key,
            IndexEntry {
                category: CacheCategory::KeptMedia,
                path: target.clone(),
                size,
                last_access_seq: seq,
            },
        );
        Ok(KeepOutcome::Stored(target))
    }

    pub async fn get_kept(&self, logical_id: &str) -> Option<PathBuf> {
        let key = deterministic_cache_key(CacheCategory::KeptMedia, logical_id);
        let st = self.state.lock().await;
        st.kept
            .get(&key)
            .filter(|e| e.path.exists())
            .map(|e| e.path.clone())
    }

    /// Compute size breakdown across all categories (`CacheJanitor`, `MEDX-08`).
    pub async fn usage_by_category(&self, database_bytes: u64) -> BTreeMap<CacheCategory, u64> {
        let st = self.state.lock().await;
        let mut map = BTreeMap::new();
        for cat in CacheCategory::ALL_LRU {
            map.insert(cat, 0u64);
        }
        for e in st.entries.values() {
            *map.entry(e.category).or_insert(0) += e.size;
        }
        map.insert(CacheCategory::KeptMedia, st.keep_bytes);
        map.insert(CacheCategory::Database, database_bytes);
        map
    }
}

fn evict_lru_locked(st: &mut CacheState, max_lru_bytes: u64) -> Vec<PathBuf> {
    let mut removed_paths = Vec::new();
    while st.lru_bytes > max_lru_bytes {
        let Some((_, oldest_key)) = st.lru_order.pop_first() else {
            break;
        };
        if let Some(removed) = st.entries.remove(&oldest_key) {
            st.lru_bytes = st.lru_bytes.saturating_sub(removed.size);
            removed_paths.push(removed.path);
        }
    }
    removed_paths
}

fn write_file_atomic(tmp: &Path, target: &Path, bytes: &[u8]) -> Result<(), ClientError> {
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| ClientError::InvalidArgument(format!("cache mkdir failed: {e}")))?;
    }
    let write_res = (|| -> std::io::Result<()> {
        use std::io::Write;
        let mut file = std::fs::File::create(tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(tmp, target)?;
        Ok(())
    })();
    if let Err(e) = write_res {
        drop(std::fs::remove_file(tmp));
        return Err(ClientError::InvalidArgument(format!(
            "cache atomic write failed: {e}"
        )));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// MEDX-08 · Serialized debounced CacheJanitor
// ---------------------------------------------------------------------------

/// Coordinates debounced, serialized cache sweeps (`MEDX-08`).
pub struct CacheJanitor {
    cache: MediaCache,
    debounce: Duration,
    last_sweep: Mutex<Option<Instant>>,
}

impl CacheJanitor {
    pub fn new(cache: MediaCache, debounce: Duration) -> Self {
        Self {
            cache,
            debounce,
            last_sweep: Mutex::new(None),
        }
    }

    /// Run a debounced sweep returning category totals if executed, or `None` if debounced.
    pub async fn maybe_sweep(
        &self,
        now: Instant,
        database_bytes: u64,
    ) -> Option<BTreeMap<CacheCategory, u64>> {
        let mut last = self.last_sweep.lock().await;
        if let Some(prev) = *last {
            if now.saturating_duration_since(prev) < self.debounce {
                return None;
            }
        }
        *last = Some(now);
        Some(self.cache.usage_by_category(database_bytes).await)
    }
}

// ---------------------------------------------------------------------------
// MEDX-09 · Download resume validation & portable ObjectStore
// ---------------------------------------------------------------------------

/// Validate an HTTP `206 Partial Content` response before appending resumed bytes (`MEDX-09`).
pub fn validate_resume_response(
    expected_offset: u64,
    expected_etag: Option<&str>,
    content_range: Option<&str>,
    actual_etag: Option<&str>,
) -> Result<(), ClientError> {
    if let Some(exp) = expected_etag {
        if actual_etag != Some(exp) {
            return Err(ClientError::InvalidArgument(
                "resume ETag mismatch; restart download from byte 0".to_owned(),
            ));
        }
    }
    let cr = content_range.ok_or_else(|| {
        ClientError::InvalidArgument("missing Content-Range header on resume".to_owned())
    })?;
    let rest = cr
        .trim()
        .strip_prefix("bytes ")
        .ok_or_else(|| ClientError::InvalidArgument("invalid Content-Range unit".to_owned()))?;
    let (range_part, _) = rest
        .split_once('/')
        .ok_or_else(|| ClientError::InvalidArgument("invalid Content-Range format".to_owned()))?;
    let (start_s, _) = range_part
        .split_once('-')
        .ok_or_else(|| ClientError::InvalidArgument("invalid Content-Range start".to_owned()))?;
    let start: u64 = start_s.parse().map_err(|_| {
        ClientError::InvalidArgument("invalid Content-Range numeric start".to_owned())
    })?;
    if start != expected_offset {
        return Err(ClientError::InvalidArgument(format!(
            "Content-Range start {start} does not match expected offset {expected_offset}"
        )));
    }
    Ok(())
}

/// Abstract blob store allowing local disk or optional S3/MinIO/R2 backends (`MEDX-09`).
pub trait ObjectStore: Send + Sync {
    fn put<'a>(
        &'a self,
        key: &'a str,
        bytes: &'a [u8],
    ) -> StoreBoxFuture<'a, Result<(), ClientError>>;
    fn get<'a>(&'a self, key: &'a str) -> StoreBoxFuture<'a, Result<Option<Vec<u8>>, ClientError>>;
    fn delete<'a>(&'a self, key: &'a str) -> StoreBoxFuture<'a, Result<(), ClientError>>;
}

/// Local filesystem [`ObjectStore`] implementation.
#[derive(Debug, Clone)]
pub struct LocalDiskObjectStore {
    root: PathBuf,
}

impl LocalDiskObjectStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    fn object_path(&self, key: &str) -> Result<PathBuf, ClientError> {
        if key.is_empty() || key.contains("..") || key.starts_with('/') || key.starts_with('\\') {
            return Err(ClientError::InvalidArgument(
                "invalid object store key".to_owned(),
            ));
        }
        Ok(self.root.join(key))
    }
}

impl ObjectStore for LocalDiskObjectStore {
    fn put<'a>(
        &'a self,
        key: &'a str,
        bytes: &'a [u8],
    ) -> StoreBoxFuture<'a, Result<(), ClientError>> {
        Box::pin(async move {
            let target = self.object_path(key)?;
            let tmp = target.with_extension(format!(
                "obj.tmp.{}",
                TMP_COUNTER.fetch_add(1, Ordering::Relaxed)
            ));
            write_file_atomic(&tmp, &target, bytes)
        })
    }

    fn get<'a>(&'a self, key: &'a str) -> StoreBoxFuture<'a, Result<Option<Vec<u8>>, ClientError>> {
        Box::pin(async move {
            let path = self.object_path(key)?;
            match std::fs::read(&path) {
                Ok(data) => Ok(Some(data)),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(e) => Err(ClientError::InvalidArgument(format!(
                    "object store read failed: {e}"
                ))),
            }
        })
    }

    fn delete<'a>(&'a self, key: &'a str) -> StoreBoxFuture<'a, Result<(), ClientError>> {
        Box::pin(async move {
            let path = self.object_path(key)?;
            match std::fs::remove_file(&path) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(ClientError::InvalidArgument(format!(
                    "object store delete failed: {e}"
                ))),
            }
        })
    }
}

// ---------------------------------------------------------------------------
// MEDX-10 · Link preview size guard (SSRF check delegates to max-transport-native)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkPreviewLimits {
    pub max_html_bytes: usize,
    pub max_image_bytes: usize,
    pub max_thumb_dim: u32,
}

impl Default for LinkPreviewLimits {
    fn default() -> Self {
        Self {
            max_html_bytes: 512 * 1024,
            max_image_bytes: 5 * 1024 * 1024,
            max_thumb_dim: 512,
        }
    }
}

// ---------------------------------------------------------------------------
// MEDX-11 · CallSoundAssets manifest validator & local fallback
// ---------------------------------------------------------------------------

/// Canonical remote call sound asset keys from MAX `26.46.0` (`MEDX-11`).
pub const CALL_SOUND_KEYS: &[&str] = &[
    "finished",
    "gsm_redirect",
    "connecting",
    "connected",
    "busy",
    "record_start_v2",
    "record_stop_v2",
    "waiting",
    "hold_ru",
    "hold_en",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallSoundEntry {
    pub url: String,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CallSoundManifest {
    pub sounds: BTreeMap<String, CallSoundEntry>,
}

impl CallSoundManifest {
    /// Parse and strictly validate SHA-256 hex (`[0-9a-f]{64}`) and HTTPS URLs.
    pub fn parse_and_validate(json: &str) -> Result<Self, ClientError> {
        let manifest: Self = serde_json::from_str(json)
            .map_err(|e| ClientError::InvalidArgument(format!("invalid sound manifest: {e}")))?;
        for (key, entry) in &manifest.sounds {
            if !entry.url.starts_with("https://") {
                return Err(ClientError::InvalidArgument(format!(
                    "sound asset '{key}' URL must use https://"
                )));
            }
            let valid_hex = entry.sha256.len() == 64
                && entry
                    .sha256
                    .bytes()
                    .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
            if !valid_hex {
                return Err(ClientError::InvalidArgument(format!(
                    "sound asset '{key}' has invalid lowercase sha256 hex"
                )));
            }
        }
        Ok(manifest)
    }

    /// Resolve a remote sound key or fall back safely to the bundled local sound name.
    pub fn resolve_or_fallback<'a>(&'a self, key: &'a str) -> &'a str {
        self.sounds.get(key).map(|e| e.url.as_str()).unwrap_or(key)
    }
}

// ---------------------------------------------------------------------------
// 0.68.0 · Unified shared chat content library (LIBRARY-01..05)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SharedMediaCategory {
    Photo,
    Video,
    VideoCircle,
    Voice,
    Audio,
    File,
    Link,
    Contact,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedContentItem {
    pub chat_id: i64,
    pub message_id: i64,
    pub position: usize,
    pub category: SharedMediaCategory,
    pub author_id: i64,
    pub timestamp_ms: i64,
    pub album_id: Option<i64>,
    pub cache_key: Option<String>,
    pub local_available: bool,
    pub resource_ref: String,
}

/// Stable deduplicated shared-content index keyed by `(chat_id, message_id, position)`.
#[derive(Debug, Default)]
pub struct SharedContentLibrary {
    items: std::collections::BTreeMap<(i64, i64, usize), SharedContentItem>,
}

impl SharedContentLibrary {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn upsert(&mut self, item: SharedContentItem) {
        let key = (item.chat_id, item.message_id, item.position);
        self.items.insert(key, item);
    }

    pub fn merge_page(&mut self, items: impl IntoIterator<Item = SharedContentItem>) {
        for item in items {
            self.upsert(item);
        }
    }

    pub fn remove_message(&mut self, chat_id: i64, message_id: i64) {
        self.items
            .retain(|&(c, m, _), _| !(c == chat_id && m == message_id));
    }

    pub fn mark_cache_evicted(&mut self, cache_key: &str) -> usize {
        let mut updated = 0usize;
        for item in self.items.values_mut() {
            if item.cache_key.as_deref() == Some(cache_key) && item.local_available {
                item.local_available = false;
                updated += 1;
            }
        }
        updated
    }

    pub fn filter(
        &self,
        chat_id: i64,
        category: Option<SharedMediaCategory>,
    ) -> Vec<&SharedContentItem> {
        self.items
            .range((chat_id, i64::MIN, 0)..=(chat_id, i64::MAX, usize::MAX))
            .filter_map(|(_, item)| match category {
                Some(cat) if item.category != cat => None,
                _ => Some(item),
            })
            .collect()
    }

    pub fn album_items(&self, chat_id: i64, album_id: i64) -> Vec<&SharedContentItem> {
        self.items
            .range((chat_id, i64::MIN, 0)..=(chat_id, i64::MAX, usize::MAX))
            .filter_map(|(_, item)| (item.album_id == Some(album_id)).then_some(item))
            .collect()
    }
}

// ---------------------------------------------------------------------------
// 0.96.0 · PersonalDriveIndex over explicit target chat (DRIVE-01..05)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PersonalDriveConfig {
    pub account_id: i64,
    /// Must point to an existing chat explicitly chosen by the caller; never auto-created.
    pub target_chat_id: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct VirtualFolder {
    pub folder_id: String,
    pub name: String,
    pub parent_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DriveFileVersion {
    pub version: u32,
    pub message_id: i64,
    pub author_id: i64,
    pub size_bytes: u64,
    pub uploaded_at_ms: i64,
    pub url_expired: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DriveFileEntry {
    pub object_key: String,
    pub file_name: String,
    pub folder_id: Option<String>,
    pub authors: Vec<i64>,
    pub versions: Vec<DriveFileVersion>,
    pub source_deleted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct DriveRebuildReport {
    pub restored_files: usize,
    pub unrecoverable_local_metadata: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DriveError {
    AccessDenied,
    InvalidTargetChat,
    FolderNotFound { folder_id: String },
}

#[derive(Debug, Clone)]
pub struct PersonalDriveIndex {
    config: PersonalDriveConfig,
    folders: std::collections::BTreeMap<String, VirtualFolder>,
    files: std::collections::BTreeMap<String, DriveFileEntry>,
    message_to_key: std::collections::BTreeMap<i64, String>,
}

impl PersonalDriveIndex {
    pub fn new(config: PersonalDriveConfig) -> Result<Self, DriveError> {
        if config.target_chat_id == 0 {
            return Err(DriveError::InvalidTargetChat);
        }
        Ok(Self {
            config,
            folders: std::collections::BTreeMap::new(),
            files: std::collections::BTreeMap::new(),
            message_to_key: std::collections::BTreeMap::new(),
        })
    }

    pub fn config(&self) -> &PersonalDriveConfig {
        &self.config
    }

    pub fn ensure_scope(&self, account_id: i64, chat_id: i64) -> Result<(), DriveError> {
        if account_id != self.config.account_id || chat_id != self.config.target_chat_id {
            return Err(DriveError::AccessDenied);
        }
        Ok(())
    }

    pub fn create_folder(&mut self, folder: VirtualFolder) {
        self.folders.insert(folder.folder_id.clone(), folder);
    }

    pub fn upsert_file_ref(
        &mut self,
        account_id: i64,
        chat_id: i64,
        object_key: impl Into<String>,
        file_name: impl Into<String>,
        folder_id: Option<String>,
        version: DriveFileVersion,
    ) -> Result<(), DriveError> {
        self.ensure_scope(account_id, chat_id)?;
        if let Some(ref fid) = folder_id {
            if !self.folders.contains_key(fid) {
                return Err(DriveError::FolderNotFound {
                    folder_id: fid.clone(),
                });
            }
        }
        let key = object_key.into();
        self.message_to_key.insert(version.message_id, key.clone());
        let entry = self
            .files
            .entry(key.clone())
            .or_insert_with(|| DriveFileEntry {
                object_key: key,
                file_name: file_name.into(),
                folder_id,
                authors: Vec::new(),
                versions: Vec::new(),
                source_deleted: false,
            });
        if !entry.authors.contains(&version.author_id) {
            entry.authors.push(version.author_id);
        }
        if !entry
            .versions
            .iter()
            .any(|v| v.message_id == version.message_id)
        {
            entry.versions.push(version);
            entry
                .versions
                .sort_by_key(|v| (v.version, v.uploaded_at_ms));
        }
        Ok(())
    }

    pub fn mark_message_deleted(&mut self, message_id: i64) -> bool {
        let Some(key) = self.message_to_key.remove(&message_id) else {
            return false;
        };
        if let Some(entry) = self.files.get_mut(&key) {
            entry.source_deleted = true;
            return true;
        }
        false
    }

    pub fn mark_url_expired(&mut self, object_key: &str, message_id: i64) -> bool {
        if let Some(entry) = self.files.get_mut(object_key) {
            for v in &mut entry.versions {
                if v.message_id == message_id {
                    v.url_expired = true;
                    return true;
                }
            }
        }
        false
    }

    pub fn get(&self, object_key: &str) -> Option<&DriveFileEntry> {
        self.files.get(object_key)
    }

    pub fn len(&self) -> usize {
        self.files.len()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// Rebuilds the index from message history tuples: `(object_key, file_name, version, had_local_folder_meta)`.
    pub fn rebuild_from_history(
        &mut self,
        account_id: i64,
        chat_id: i64,
        items: Vec<(String, String, DriveFileVersion, bool)>,
    ) -> Result<DriveRebuildReport, DriveError> {
        self.ensure_scope(account_id, chat_id)?;
        let mut report = DriveRebuildReport::default();
        for (key, name, version, had_folder_meta) in items {
            let before = self.files.len();
            self.upsert_file_ref(account_id, chat_id, key, name, None, version)?;
            if self.files.len() > before {
                report.restored_files += 1;
            }
            if had_folder_meta {
                report.unrecoverable_local_metadata += 1;
            }
        }
        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    fn temp_cache_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "max_rust_mc_{tag}_{}_{}",
            std::process::id(),
            TMP_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[tokio::test]
    async fn twenty_concurrent_callers_trigger_exactly_one_fetch() {
        let dir = temp_cache_dir("sf");
        let cache = MediaCache::new(&dir, MediaCacheConfig::default());
        let fetches = Arc::new(AtomicUsize::new(0));

        let mut handles = Vec::new();
        for _ in 0..20 {
            let c = cache.clone();
            let f = Arc::clone(&fetches);
            handles.push(tokio::spawn(async move {
                c.get_or_fetch(CacheCategory::Photos, "img-42", || async move {
                    f.fetch_add(1, Ordering::SeqCst);
                    tokio::time::sleep(Duration::from_millis(25)).await;
                    Ok(b"hello-img".to_vec())
                })
                .await
            }));
        }
        for h in handles {
            let p = h.await.unwrap().unwrap();
            assert_eq!(std::fs::read(p).unwrap(), b"hello-img");
        }
        assert_eq!(fetches.load(Ordering::SeqCst), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn clear_invalidates_stale_in_flight_write_and_keeps_pinned_region() {
        let dir = temp_cache_dir("gen");
        let cache = MediaCache::new(
            &dir,
            MediaCacheConfig {
                max_lru_bytes: 100,
                max_single_file_bytes: 50,
                max_keep_bytes: 20,
            },
        );
        let gen0 = cache.generation().await;
        let kept = cache.keep_media("del-1", b"1234567890").await.unwrap();
        assert!(matches!(kept, KeepOutcome::Stored(_)));
        let overflow = cache.keep_media("del-2", b"12345678901").await.unwrap();
        assert!(matches!(overflow, KeepOutcome::RegionFull { .. }));

        cache.clear().await;
        let stale = cache
            .put_with_generation(CacheCategory::Photos, "p1", b"old", gen0)
            .await
            .unwrap();
        assert_eq!(stale, CacheCommitOutcome::StaleGeneration);
        assert!(cache.get(CacheCategory::Photos, "p1").await.is_none());
        assert!(cache.get_kept("del-1").await.is_some());

        let gen1 = cache.generation().await;
        let fresh = cache
            .put_with_generation(CacheCategory::Photos, "p1", b"new", gen1)
            .await
            .unwrap();
        assert!(matches!(fresh, CacheCommitOutcome::Stored(_)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn object_store_and_call_sound_manifest_work() {
        let dir = temp_cache_dir("obj");
        let store = LocalDiskObjectStore::new(&dir);
        store.put("a/b.bin", b"xyz").await.unwrap();
        assert_eq!(store.get("a/b.bin").await.unwrap(), Some(b"xyz".to_vec()));
        assert!(store.put("../escape", b"bad").await.is_err());
        store.delete("a/b.bin").await.unwrap();
        assert_eq!(store.get("a/b.bin").await.unwrap(), None);

        assert!(validate_resume_response(
            100,
            Some("\"e1\""),
            Some("bytes 100-199/500"),
            Some("\"e1\"")
        )
        .is_ok());
        assert!(validate_resume_response(
            100,
            Some("\"e1\""),
            Some("bytes 100-199/500"),
            Some("\"e2\"")
        )
        .is_err());

        let good_sha = "a".repeat(64);
        let manifest_json = format!(
            r#"{{"sounds":{{"finished":{{"url":"https://cdn.example/fin.ogg","sha256":"{good_sha}"}}}}}}"#
        );
        let m = CallSoundManifest::parse_and_validate(&manifest_json).unwrap();
        assert_eq!(
            m.resolve_or_fallback("finished"),
            "https://cdn.example/fin.ogg"
        );
        assert_eq!(m.resolve_or_fallback("busy"), "busy");

        let bad_json = r#"{"sounds":{"busy":{"url":"http://cdn.example/b.ogg","sha256":"abc"}}}"#;
        assert!(CallSoundManifest::parse_and_validate(bad_json).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn rel590_lru_eviction_order_overwrite_safety_and_index_consistency() {
        let dir = temp_cache_dir("lru590");
        let cache = MediaCache::new(
            &dir,
            MediaCacheConfig {
                max_lru_bytes: 30,
                max_single_file_bytes: 30,
                max_keep_bytes: 30,
            },
        );
        let gen = cache.generation().await;
        // Insert a (10), b (10), c (10) -> full at 30 bytes.
        let _ = cache
            .put_with_generation(CacheCategory::Photos, "a", &[1u8; 10], gen)
            .await
            .unwrap();
        let _ = cache
            .put_with_generation(CacheCategory::Photos, "b", &[2u8; 10], gen)
            .await
            .unwrap();
        let _ = cache
            .put_with_generation(CacheCategory::Photos, "c", &[3u8; 10], gen)
            .await
            .unwrap();
        // Touch "a" so "b" becomes LRU.
        assert!(cache.get(CacheCategory::Photos, "a").await.is_some());
        // Insert "d" (10) -> must evict "b", keep "a", "c", "d".
        let _ = cache
            .put_with_generation(CacheCategory::Photos, "d", &[4u8; 10], gen)
            .await
            .unwrap();
        assert!(cache.get(CacheCategory::Photos, "b").await.is_none());
        assert!(cache.get(CacheCategory::Photos, "a").await.is_some());
        assert!(cache.get(CacheCategory::Photos, "c").await.is_some());
        assert!(cache.get(CacheCategory::Photos, "d").await.is_some());

        // Overwriting "a" must unlink the old versioned file while preserving the new one.
        let old_a = cache.get(CacheCategory::Photos, "a").await.unwrap();
        let CacheCommitOutcome::Stored(new_a) = cache
            .put_with_generation(CacheCategory::Photos, "a", &[9u8; 10], gen)
            .await
            .unwrap()
        else {
            panic!("expected Stored");
        };
        assert_ne!(old_a, new_a);
        assert!(!old_a.exists());
        assert_eq!(std::fs::read(&new_a).unwrap(), vec![9u8; 10]);

        let st = cache.state.lock().await;
        assert_eq!(st.entries.len(), st.lru_order.len());
        assert!(st.lru_bytes <= 30);
        drop(st);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn library_01_05_dedups_by_message_position_filters_and_tracks_eviction() {
        let mut lib = SharedContentLibrary::new();
        // Same link in two different messages stays twice (two distinct sources).
        lib.upsert(SharedContentItem {
            chat_id: 1,
            message_id: 10,
            position: 0,
            category: SharedMediaCategory::Link,
            author_id: 5,
            timestamp_ms: 100,
            album_id: None,
            cache_key: None,
            local_available: false,
            resource_ref: "https://max.ru/a".into(),
        });
        lib.upsert(SharedContentItem {
            chat_id: 1,
            message_id: 11,
            position: 0,
            category: SharedMediaCategory::Link,
            author_id: 6,
            timestamp_ms: 200,
            album_id: None,
            cache_key: None,
            local_available: false,
            resource_ref: "https://max.ru/a".into(),
        });
        // Re-inserting same (chat_id, message_id, position) updates in place.
        lib.upsert(SharedContentItem {
            chat_id: 1,
            message_id: 10,
            position: 0,
            category: SharedMediaCategory::Link,
            author_id: 5,
            timestamp_ms: 100,
            album_id: None,
            cache_key: Some("k1".into()),
            local_available: true,
            resource_ref: "https://max.ru/a".into(),
        });
        assert_eq!(lib.filter(1, Some(SharedMediaCategory::Link)).len(), 2);
        assert_eq!(lib.mark_cache_evicted("k1"), 1);
        let links = lib.filter(1, Some(SharedMediaCategory::Link));
        assert!(links.iter().all(|i| !i.local_available));
        lib.remove_message(1, 10);
        assert_eq!(lib.filter(1, Some(SharedMediaCategory::Link)).len(), 1);
    }

    #[test]
    fn drive_01_05_scope_dedup_expiry_delete_and_rebuild() {
        assert_eq!(
            PersonalDriveIndex::new(PersonalDriveConfig {
                account_id: 1,
                target_chat_id: 0,
            })
            .unwrap_err(),
            DriveError::InvalidTargetChat
        );

        let mut drive = PersonalDriveIndex::new(PersonalDriveConfig {
            account_id: 1,
            target_chat_id: 77,
        })
        .unwrap();
        drive.create_folder(VirtualFolder {
            folder_id: "docs".into(),
            name: "Docs".into(),
            parent_id: None,
        });

        let v1 = DriveFileVersion {
            version: 1,
            message_id: 100,
            author_id: 10,
            size_bytes: 512,
            uploaded_at_ms: 1_000,
            url_expired: false,
        };
        let v2 = DriveFileVersion {
            version: 2,
            message_id: 101,
            author_id: 20,
            size_bytes: 1_024,
            uploaded_at_ms: 2_000,
            url_expired: false,
        };

        // Wrong account or chat is rejected.
        assert_eq!(
            drive.upsert_file_ref(2, 77, "obj-1", "a.pdf", Some("docs".into()), v1.clone()),
            Err(DriveError::AccessDenied)
        );
        drive
            .upsert_file_ref(1, 77, "obj-1", "a.pdf", Some("docs".into()), v1.clone())
            .unwrap();
        drive
            .upsert_file_ref(1, 77, "obj-1", "a.pdf", Some("docs".into()), v2)
            .unwrap();
        let entry = drive.get("obj-1").unwrap();
        assert_eq!(entry.authors, vec![10, 20]);
        assert_eq!(entry.versions.len(), 2);

        assert!(drive.mark_url_expired("obj-1", 100));
        assert!(drive.get("obj-1").unwrap().versions[0].url_expired);
        assert!(drive.mark_message_deleted(100));
        assert!(drive.get("obj-1").unwrap().source_deleted);

        let mut empty = PersonalDriveIndex::new(PersonalDriveConfig {
            account_id: 1,
            target_chat_id: 77,
        })
        .unwrap();
        let rep = empty
            .rebuild_from_history(1, 77, vec![("obj-1".into(), "a.pdf".into(), v1, true)])
            .unwrap();
        assert_eq!(rep.restored_files, 1);
        assert_eq!(rep.unrecoverable_local_metadata, 1);
    }
}
