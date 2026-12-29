//! Modular storage traits (`StateStore`, `MediaStore`, `CryptoStore`), `StoreCipher`
//! (ChaCha20-Poly1305 + HKDF-SHA256 behind `e2ee`), stop-before-export/import guard,
//! 50 MiB `VACUUM INTO` space check, and atomic DB replacement with rollback
//! (`0.46.0`: `STOREX-01..STOREX-06`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;

use crate::error::ClientError;

/// Required free-space safety margin before `VACUUM INTO` or DB copy (`STOREX-05`: 50 MiB).
pub const DB_COPY_RESERVE_BYTES: u64 = 50 * 1024 * 1024;

// ---------------------------------------------------------------------------
// STOREX-01 · Modular storage traits compatible with existing SessionStore
// ---------------------------------------------------------------------------

/// Key-value state store isolated by `(account_id, namespace, key)` (`STOREX-01`).
pub trait StateStore: Send + Sync {
    fn get_bytes(
        &self,
        account_id: i64,
        namespace: &str,
        key: &str,
    ) -> Result<Option<Vec<u8>>, ClientError>;
    fn put_bytes(
        &self,
        account_id: i64,
        namespace: &str,
        key: &str,
        value: Vec<u8>,
    ) -> Result<(), ClientError>;
    fn delete_bytes(&self, account_id: i64, namespace: &str, key: &str) -> Result<(), ClientError>;
    fn purge_account(&self, account_id: i64) -> Result<usize, ClientError>;
}

/// Media index/metadata store trait (`STOREX-01`).
pub trait MediaStore: Send + Sync {
    fn lookup_path(&self, account_id: i64, media_id: &str) -> Result<Option<PathBuf>, ClientError>;
    fn record_path(
        &self,
        account_id: i64,
        media_id: &str,
        path: PathBuf,
    ) -> Result<(), ClientError>;
    fn remove_path(&self, account_id: i64, media_id: &str) -> Result<(), ClientError>;
}

/// Cryptographic key/state persistence trait (`STOREX-01`).
pub trait CryptoStore: Send + Sync {
    fn load_blob(&self, account_id: i64, label: &str) -> Result<Option<Vec<u8>>, ClientError>;
    fn save_blob(&self, account_id: i64, label: &str, data: Vec<u8>) -> Result<(), ClientError>;
    fn delete_blob(&self, account_id: i64, label: &str) -> Result<(), ClientError>;
}

type StateMap = BTreeMap<(i64, String, String), Vec<u8>>;
type MediaMap = BTreeMap<(i64, String), PathBuf>;
type CryptoMap = BTreeMap<(i64, String), Vec<u8>>;

/// In-memory reference implementation of `StateStore` / `MediaStore` / `CryptoStore`.
#[derive(Clone, Default)]
pub struct MemoryDomainStore {
    state: Arc<RwLock<StateMap>>,
    media: Arc<RwLock<MediaMap>>,
    crypto: Arc<RwLock<CryptoMap>>,
}

impl MemoryDomainStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl StateStore for MemoryDomainStore {
    fn get_bytes(
        &self,
        account_id: i64,
        namespace: &str,
        key: &str,
    ) -> Result<Option<Vec<u8>>, ClientError> {
        let guard = self
            .state
            .try_read()
            .map_err(|_| ClientError::InvalidArgument("state store lock busy".to_owned()))?;
        Ok(guard
            .get(&(account_id, namespace.to_owned(), key.to_owned()))
            .cloned())
    }

    fn put_bytes(
        &self,
        account_id: i64,
        namespace: &str,
        key: &str,
        value: Vec<u8>,
    ) -> Result<(), ClientError> {
        let mut guard = self
            .state
            .try_write()
            .map_err(|_| ClientError::InvalidArgument("state store lock busy".to_owned()))?;
        guard.insert((account_id, namespace.to_owned(), key.to_owned()), value);
        Ok(())
    }

    fn delete_bytes(&self, account_id: i64, namespace: &str, key: &str) -> Result<(), ClientError> {
        let mut guard = self
            .state
            .try_write()
            .map_err(|_| ClientError::InvalidArgument("state store lock busy".to_owned()))?;
        guard.remove(&(account_id, namespace.to_owned(), key.to_owned()));
        Ok(())
    }

    fn purge_account(&self, account_id: i64) -> Result<usize, ClientError> {
        let mut guard = self
            .state
            .try_write()
            .map_err(|_| ClientError::InvalidArgument("state store lock busy".to_owned()))?;
        let before = guard.len();
        guard.retain(|(acc, _, _), _| *acc != account_id);
        Ok(before - guard.len())
    }
}

impl MediaStore for MemoryDomainStore {
    fn lookup_path(&self, account_id: i64, media_id: &str) -> Result<Option<PathBuf>, ClientError> {
        let guard = self
            .media
            .try_read()
            .map_err(|_| ClientError::InvalidArgument("media store lock busy".to_owned()))?;
        Ok(guard.get(&(account_id, media_id.to_owned())).cloned())
    }

    fn record_path(
        &self,
        account_id: i64,
        media_id: &str,
        path: PathBuf,
    ) -> Result<(), ClientError> {
        let mut guard = self
            .media
            .try_write()
            .map_err(|_| ClientError::InvalidArgument("media store lock busy".to_owned()))?;
        guard.insert((account_id, media_id.to_owned()), path);
        Ok(())
    }

    fn remove_path(&self, account_id: i64, media_id: &str) -> Result<(), ClientError> {
        let mut guard = self
            .media
            .try_write()
            .map_err(|_| ClientError::InvalidArgument("media store lock busy".to_owned()))?;
        guard.remove(&(account_id, media_id.to_owned()));
        Ok(())
    }
}

impl CryptoStore for MemoryDomainStore {
    fn load_blob(&self, account_id: i64, label: &str) -> Result<Option<Vec<u8>>, ClientError> {
        let guard = self
            .crypto
            .try_read()
            .map_err(|_| ClientError::InvalidArgument("crypto store lock busy".to_owned()))?;
        Ok(guard.get(&(account_id, label.to_owned())).cloned())
    }

    fn save_blob(&self, account_id: i64, label: &str, data: Vec<u8>) -> Result<(), ClientError> {
        let mut guard = self
            .crypto
            .try_write()
            .map_err(|_| ClientError::InvalidArgument("crypto store lock busy".to_owned()))?;
        guard.insert((account_id, label.to_owned()), data);
        Ok(())
    }

    fn delete_blob(&self, account_id: i64, label: &str) -> Result<(), ClientError> {
        let mut guard = self
            .crypto
            .try_write()
            .map_err(|_| ClientError::InvalidArgument("crypto store lock busy".to_owned()))?;
        guard.remove(&(account_id, label.to_owned()));
        Ok(())
    }
}

/// Reusable contract test runner verifying isolation & CRUD on any `StateStore` (`STOREX-04`).
pub fn verify_state_store_contract(store: &dyn StateStore) -> Result<(), ClientError> {
    store.put_bytes(1, "ns", "k", b"alpha".to_vec())?;
    store.put_bytes(2, "ns", "k", b"beta".to_vec())?;
    if store.get_bytes(1, "ns", "k")? != Some(b"alpha".to_vec()) {
        return Err(ClientError::InvalidArgument(
            "account 1 mismatch".to_owned(),
        ));
    }
    if store.get_bytes(2, "ns", "k")? != Some(b"beta".to_vec()) {
        return Err(ClientError::InvalidArgument(
            "account 2 mismatch".to_owned(),
        ));
    }
    store.purge_account(1)?;
    if store.get_bytes(1, "ns", "k")?.is_some() {
        return Err(ClientError::InvalidArgument(
            "account 1 not purged".to_owned(),
        ));
    }
    if store.get_bytes(2, "ns", "k")? != Some(b"beta".to_vec()) {
        return Err(ClientError::InvalidArgument(
            "account 2 leaked on purge".to_owned(),
        ));
    }
    store.delete_bytes(2, "ns", "k")?;
    if store.get_bytes(2, "ns", "k")?.is_some() {
        return Err(ClientError::InvalidArgument(
            "account 2 delete failed".to_owned(),
        ));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// STOREX-02 · At-rest StoreCipher (ChaCha20-Poly1305 + HKDF-SHA256, e2ee gate)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KdfParams {
    pub version: u8,
    pub iterations: u32,
    pub salt: Vec<u8>,
}

#[cfg(feature = "e2ee")]
pub struct StoreCipher {
    master_key: [u8; 32],
    params: KdfParams,
}

#[cfg(feature = "e2ee")]
impl Drop for StoreCipher {
    fn drop(&mut self) {
        for byte in &mut self.master_key {
            // SAFETY: volatile write zeroes key bytes on drop without leaving plaintext key material.
            unsafe {
                std::ptr::write_volatile(byte, 0);
            }
        }
    }
}

#[cfg(feature = "e2ee")]
impl std::fmt::Debug for StoreCipher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StoreCipher")
            .field("master_key", &"[REDACTED]")
            .field("kdf_version", &self.params.version)
            .field("iterations", &self.params.iterations)
            .finish()
    }
}

#[cfg(feature = "e2ee")]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EncryptedStoreBlob {
    pub params: KdfParams,
    pub nonce: [u8; 12],
    pub ciphertext: Vec<u8>,
}

#[cfg(feature = "e2ee")]
impl StoreCipher {
    pub fn from_master_key(master_key: [u8; 32], params: KdfParams) -> Self {
        Self { master_key, params }
    }

    pub fn params(&self) -> &KdfParams {
        &self.params
    }

    /// Derive a domain-separated 32-byte subkey via HKDF-SHA256.
    pub fn derive_subkey(&self, purpose: &[u8]) -> Result<[u8; 32], ClientError> {
        use hkdf::Hkdf;
        use sha2::Sha256;
        let hk = Hkdf::<Sha256>::new(Some(&self.params.salt), &self.master_key);
        let mut out = [0u8; 32];
        hk.expand(purpose, &mut out)
            .map_err(|e| ClientError::InvalidArgument(format!("HKDF expand failed: {e}")))?;
        Ok(out)
    }

    pub fn encrypt(
        &self,
        purpose: &[u8],
        plaintext: &[u8],
    ) -> Result<EncryptedStoreBlob, ClientError> {
        use chacha20poly1305::aead::{Aead, KeyInit, Payload};
        use chacha20poly1305::{ChaCha20Poly1305, Nonce};
        use rand_core::{OsRng, RngCore};

        let subkey = self.derive_subkey(purpose)?;
        let cipher = ChaCha20Poly1305::new((&subkey).into());
        let mut nonce_bytes = [0u8; 12];
        OsRng.fill_bytes(&mut nonce_bytes);
        let ciphertext = cipher
            .encrypt(
                Nonce::from_slice(&nonce_bytes),
                Payload {
                    msg: plaintext,
                    aad: purpose,
                },
            )
            .map_err(|e| ClientError::InvalidArgument(format!("store encrypt failed: {e}")))?;
        Ok(EncryptedStoreBlob {
            params: self.params.clone(),
            nonce: nonce_bytes,
            ciphertext,
        })
    }

    pub fn decrypt(
        &self,
        purpose: &[u8],
        blob: &EncryptedStoreBlob,
    ) -> Result<Vec<u8>, ClientError> {
        use chacha20poly1305::aead::{Aead, KeyInit, Payload};
        use chacha20poly1305::{ChaCha20Poly1305, Nonce};

        if blob.params != self.params {
            return Err(ClientError::InvalidArgument(
                "KdfMismatch: stored KDF parameters differ from current cipher".to_owned(),
            ));
        }
        let subkey = self.derive_subkey(purpose)?;
        let cipher = ChaCha20Poly1305::new((&subkey).into());
        cipher
            .decrypt(
                Nonce::from_slice(&blob.nonce),
                Payload {
                    msg: &blob.ciphertext,
                    aad: purpose,
                },
            )
            .map_err(|_| {
                ClientError::InvalidArgument(
                    "store decryption failed (wrong key or tampered)".to_owned(),
                )
            })
    }
}

// ---------------------------------------------------------------------------
// STOREX-03 · Stop-before-export / import guard
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferGuardError {
    SessionStillActive,
    InvalidArchiveEntry,
}

/// Validates safe stop-before-export/import invariants (`STOREX-03`).
pub fn check_session_stopped_for_transfer(is_connected: bool) -> Result<(), ClientError> {
    if is_connected {
        return Err(ClientError::InvalidArgument(
            "session must be stopped before export or import".to_owned(),
        ));
    }
    Ok(())
}

/// Reject archive member paths containing traversal segments or absolute prefixes.
pub fn validate_archive_entry_path(entry: &str) -> Result<(), ClientError> {
    if entry.is_empty()
        || entry.starts_with('/')
        || entry.starts_with('\\')
        || entry.contains("..")
        || entry.contains(':')
    {
        return Err(ClientError::InvalidArgument(
            "unsafe archive entry path rejected".to_owned(),
        ));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// STOREX-05 · Free-space check for VACUUM INTO / DB copy (50 MiB reserve)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageSpaceStatus {
    Sufficient,
    Insufficient {
        available_bytes: u64,
        needed_bytes: u64,
    },
}

pub fn check_db_copy_space(db_size_bytes: u64, available_bytes: u64) -> StorageSpaceStatus {
    let needed_bytes = db_size_bytes.saturating_add(DB_COPY_RESERVE_BYTES);
    if available_bytes >= needed_bytes {
        StorageSpaceStatus::Sufficient
    } else {
        StorageSpaceStatus::Insufficient {
            available_bytes,
            needed_bytes,
        }
    }
}

// ---------------------------------------------------------------------------
// STOREX-06 · Atomic DB replacement with sidecar hygiene & rollback
// ---------------------------------------------------------------------------

/// Safely replace `target_db` with verified `staged_db` after callers stopped writes
/// and closed connections (`STOREX-06`). Rejects stale `-wal`/`-shm` files on the staged copy,
/// verifies integrity via `verify_fn`, syncs the copy, backups `target_db`, and rolls back on error.
pub fn atomic_replace_db_file<F>(
    target_db: &Path,
    staged_db: &Path,
    verify_fn: F,
) -> Result<(), ClientError>
where
    F: FnOnce(&Path) -> Result<(), ClientError>,
{
    if !staged_db.exists() {
        return Err(ClientError::InvalidArgument(
            "staged DB file does not exist".to_owned(),
        ));
    }
    for suffix in ["-wal", "-shm"] {
        let sidecar = PathBuf::from(format!("{}{}", staged_db.display(), suffix));
        if sidecar.exists() {
            return Err(ClientError::InvalidArgument(format!(
                "staged DB has uncheckpointed sidecar {}",
                sidecar.display()
            )));
        }
    }
    verify_fn(staged_db)?;

    // Ensure staged data is flushed to disk before swapping (read+write required for sync_all on Windows).
    let f = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(staged_db)
        .map_err(|e| ClientError::InvalidArgument(format!("open staged DB failed: {e}")))?;
    f.sync_all()
        .map_err(|e| ClientError::InvalidArgument(format!("sync staged DB failed: {e}")))?;
    drop(f);

    let backup = PathBuf::from(format!("{}.bak", target_db.display()));
    let had_target = target_db.exists();
    if had_target {
        std::fs::rename(target_db, &backup)
            .map_err(|e| ClientError::InvalidArgument(format!("backup target DB failed: {e}")))?;
    }

    // Remove stale target sidecars so old WAL/SHM never mix with the replaced DB.
    for suffix in ["-wal", "-shm"] {
        let sidecar = PathBuf::from(format!("{}{}", target_db.display(), suffix));
        if sidecar.exists() {
            drop(std::fs::remove_file(sidecar));
        }
    }

    if let Err(err) = std::fs::rename(staged_db, target_db) {
        if had_target && backup.exists() {
            drop(std::fs::rename(&backup, target_db));
        }
        return Err(ClientError::InvalidArgument(format!(
            "atomic DB swap failed (rolled back): {err}"
        )));
    }
    if backup.exists() {
        drop(std::fs::remove_file(&backup));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// 0.67.0 · Local chat organization, reminders & cleanup policy (ORG-01..05)
// ---------------------------------------------------------------------------

use std::collections::BTreeSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChatDisposition {
    Active,
    LocalArchived,
    ServerHidden,
    DeletePending,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageReminder {
    pub account_id: i64,
    pub chat_id: i64,
    pub message_id: i64,
    pub due_at_ms: i64,
    pub completed: bool,
    pub target_deleted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatCleanupEstimate {
    pub chat_id: i64,
    pub reclaimable_bytes: u64,
    pub skipped_active_outbox_items: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OrgSnapshot {
    pub dispositions: BTreeMap<(i64, i64), ChatDisposition>,
    pub labels: BTreeMap<(i64, i64), BTreeSet<String>>,
    pub favorites: BTreeSet<(i64, i64)>,
    pub local_pins: BTreeMap<i64, Vec<i64>>,
    pub reminders: Vec<MessageReminder>,
}

/// Account-scoped local archive, labels, pins, reminders & delete-undo without altering server state.
#[derive(Debug, Default)]
pub struct LocalChatOrgStore {
    inner: OrgSnapshot,
}

impl LocalChatOrgStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn export_snapshot(&self) -> OrgSnapshot {
        self.inner.clone()
    }

    pub fn from_snapshot(snap: OrgSnapshot) -> Self {
        Self { inner: snap }
    }

    pub fn set_archived(&mut self, account_id: i64, chat_id: i64, archived: bool) {
        if archived {
            self.inner
                .dispositions
                .insert((account_id, chat_id), ChatDisposition::LocalArchived);
        } else if self.inner.dispositions.get(&(account_id, chat_id))
            == Some(&ChatDisposition::LocalArchived)
        {
            self.inner
                .dispositions
                .insert((account_id, chat_id), ChatDisposition::Active);
        }
    }

    pub fn is_archived(&self, account_id: i64, chat_id: i64) -> bool {
        self.inner.dispositions.get(&(account_id, chat_id)) == Some(&ChatDisposition::LocalArchived)
    }

    pub fn mark_server_hidden(&mut self, account_id: i64, chat_id: i64) {
        self.inner
            .dispositions
            .insert((account_id, chat_id), ChatDisposition::ServerHidden);
    }

    pub fn mark_delete_pending(&mut self, account_id: i64, chat_id: i64) {
        self.inner
            .dispositions
            .insert((account_id, chat_id), ChatDisposition::DeletePending);
    }

    pub fn is_delete_pending(&self, account_id: i64, chat_id: i64) -> bool {
        self.inner.dispositions.get(&(account_id, chat_id)) == Some(&ChatDisposition::DeletePending)
    }

    /// Expose undo-delete for chats still in `DeletePending` (`ORG-03`).
    pub fn undo_delete(&mut self, account_id: i64, chat_id: i64) -> bool {
        if self.is_delete_pending(account_id, chat_id) {
            self.inner
                .dispositions
                .insert((account_id, chat_id), ChatDisposition::Active);
            return true;
        }
        false
    }

    pub fn add_label(&mut self, account_id: i64, chat_id: i64, label: impl Into<String>) {
        self.inner
            .labels
            .entry((account_id, chat_id))
            .or_default()
            .insert(label.into());
    }

    pub fn set_favorite(&mut self, account_id: i64, chat_id: i64, favorite: bool) {
        if favorite {
            self.inner.favorites.insert((account_id, chat_id));
        } else {
            self.inner.favorites.remove(&(account_id, chat_id));
        }
    }

    pub fn set_local_pins(&mut self, account_id: i64, ordered_chat_ids: Vec<i64>) {
        self.inner.local_pins.insert(account_id, ordered_chat_ids);
    }

    pub fn local_pins(&self, account_id: i64) -> &[i64] {
        self.inner
            .local_pins
            .get(&account_id)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn add_reminder(&mut self, account_id: i64, chat_id: i64, message_id: i64, due_at_ms: i64) {
        self.inner.reminders.push(MessageReminder {
            account_id,
            chat_id,
            message_id,
            due_at_ms,
            completed: false,
            target_deleted: false,
        });
    }

    pub fn mark_message_deleted(&mut self, account_id: i64, chat_id: i64, message_id: i64) {
        for r in &mut self.inner.reminders {
            if r.account_id == account_id && r.chat_id == chat_id && r.message_id == message_id {
                r.target_deleted = true;
            }
        }
    }

    pub fn reminders(&self, account_id: i64) -> Vec<&MessageReminder> {
        self.inner
            .reminders
            .iter()
            .filter(|r| r.account_id == account_id)
            .collect()
    }

    /// Estimate reclaimable local data while excluding chats with active outbox sends (`ORG-04`).
    pub fn estimate_cleanup(
        &self,
        _account_id: i64,
        chat_id: i64,
        cached_bytes: u64,
        active_outbox_items: usize,
    ) -> ChatCleanupEstimate {
        if active_outbox_items > 0 {
            ChatCleanupEstimate {
                chat_id,
                reclaimable_bytes: 0,
                skipped_active_outbox_items: active_outbox_items,
            }
        } else {
            ChatCleanupEstimate {
                chat_id,
                reclaimable_bytes: cached_bytes,
                skipped_active_outbox_items: 0,
            }
        }
    }
}

// ---------------------------------------------------------------------------
// 0.83.0 · FsmKey, FsmStateRecord, FsmStore & MemoryFsmStore (FSM-01..05)
// ---------------------------------------------------------------------------

pub const CURRENT_FSM_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct FsmKey {
    pub account_id: i64,
    pub chat_id: i64,
    pub thread_id: Option<i64>,
    pub user_id: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FsmStateRecord {
    pub schema_version: u32,
    pub revision: u64,
    pub state_name: String,
    pub data_json: String,
    pub expires_at_ms: Option<i64>,
    pub last_event_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FsmTransitionError {
    RevisionConflict { expected: u64, actual: u64 },
    UnsupportedSchemaVersion { version: u32 },
    Expired,
    DuplicateEvent { event_id: String },
}

pub trait FsmStore {
    fn get(&self, key: &FsmKey, now_ms: i64) -> Result<Option<FsmStateRecord>, FsmTransitionError>;
    fn compare_and_swap(
        &mut self,
        key: &FsmKey,
        expected_revision: u64,
        next: FsmStateRecord,
        now_ms: i64,
    ) -> Result<FsmStateRecord, FsmTransitionError>;
    fn clear(&mut self, key: &FsmKey);
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MemoryFsmStore {
    records: BTreeMap<FsmKey, FsmStateRecord>,
}

impl MemoryFsmStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn export_snapshot(&self) -> BTreeMap<FsmKey, FsmStateRecord> {
        self.records.clone()
    }

    pub fn from_snapshot(records: BTreeMap<FsmKey, FsmStateRecord>) -> Self {
        Self { records }
    }
}

impl FsmStore for MemoryFsmStore {
    fn get(&self, key: &FsmKey, now_ms: i64) -> Result<Option<FsmStateRecord>, FsmTransitionError> {
        let Some(rec) = self.records.get(key) else {
            return Ok(None);
        };
        if rec.schema_version != CURRENT_FSM_SCHEMA_VERSION {
            return Err(FsmTransitionError::UnsupportedSchemaVersion {
                version: rec.schema_version,
            });
        }
        if let Some(exp) = rec.expires_at_ms {
            if now_ms >= exp {
                return Err(FsmTransitionError::Expired);
            }
        }
        Ok(Some(rec.clone()))
    }

    fn compare_and_swap(
        &mut self,
        key: &FsmKey,
        expected_revision: u64,
        mut next: FsmStateRecord,
        now_ms: i64,
    ) -> Result<FsmStateRecord, FsmTransitionError> {
        if next.schema_version != CURRENT_FSM_SCHEMA_VERSION {
            return Err(FsmTransitionError::UnsupportedSchemaVersion {
                version: next.schema_version,
            });
        }
        let actual_revision = match self.records.get(key) {
            Some(existing) => {
                if let Some(exp) = existing.expires_at_ms {
                    if now_ms >= exp {
                        0
                    } else {
                        if let (Some(prev_ev), Some(next_ev)) = (
                            existing.last_event_id.as_deref(),
                            next.last_event_id.as_deref(),
                        ) {
                            if prev_ev == next_ev {
                                return Err(FsmTransitionError::DuplicateEvent {
                                    event_id: next_ev.to_owned(),
                                });
                            }
                        }
                        existing.revision
                    }
                } else {
                    if let (Some(prev_ev), Some(next_ev)) = (
                        existing.last_event_id.as_deref(),
                        next.last_event_id.as_deref(),
                    ) {
                        if prev_ev == next_ev {
                            return Err(FsmTransitionError::DuplicateEvent {
                                event_id: next_ev.to_owned(),
                            });
                        }
                    }
                    existing.revision
                }
            }
            None => 0,
        };
        if actual_revision != expected_revision {
            return Err(FsmTransitionError::RevisionConflict {
                expected: expected_revision,
                actual: actual_revision,
            });
        }
        next.revision = actual_revision.saturating_add(1);
        self.records.insert(key.clone(), next.clone());
        Ok(next)
    }

    fn clear(&mut self, key: &FsmKey) {
        self.records.remove(key);
    }
}

// ---------------------------------------------------------------------------
// 0.90.0 · SessionOwnerContract, LocalProcessFileLock & fencing (LEASE-01..05)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct SessionOwnerContract {
    pub account_id: i64,
    pub store_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct FencingToken(pub u64);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LeaseError {
    SessionBusy { owner_id: String },
    StaleFencingToken { expected_min: u64, actual: u64 },
    LeaseExpired,
    Io(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DistributedLease {
    pub contract: SessionOwnerContract,
    pub owner_id: String,
    pub fencing_token: FencingToken,
    pub expires_at_ms: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LeaseHandoffStep {
    StopIntake,
    FlushPositions,
    ShutdownClient,
    TransferLease,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeaseHandoffPlan {
    pub steps: Vec<LeaseHandoffStep>,
    pub completed: usize,
}

impl LeaseHandoffPlan {
    pub fn standard() -> Self {
        Self {
            steps: vec![
                LeaseHandoffStep::StopIntake,
                LeaseHandoffStep::FlushPositions,
                LeaseHandoffStep::ShutdownClient,
                LeaseHandoffStep::TransferLease,
            ],
            completed: 0,
        }
    }

    pub fn advance(&mut self) -> Option<LeaseHandoffStep> {
        let step = self.steps.get(self.completed).copied()?;
        self.completed += 1;
        Some(step)
    }

    pub fn is_complete(&self) -> bool {
        self.completed >= self.steps.len()
    }
}

/// Safe cross-process exclusive `.lock` file using `OpenOptions::create_new(true)`.
#[derive(Debug)]
pub struct LocalProcessFileLock {
    path: std::path::PathBuf,
    owner_id: String,
}

impl LocalProcessFileLock {
    pub fn acquire(
        path: impl Into<std::path::PathBuf>,
        owner_id: impl Into<String>,
    ) -> Result<Self, LeaseError> {
        let path = path.into();
        let owner_id = owner_id.into();
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut file) => {
                use std::io::Write;
                if let Err(err) = file.write_all(owner_id.as_bytes()) {
                    if std::fs::remove_file(&path).is_err() {
                        return Err(LeaseError::Io(format!("write+cleanup failed: {err}")));
                    }
                    return Err(LeaseError::Io(err.to_string()));
                }
                Ok(Self { path, owner_id })
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                let existing = std::fs::read_to_string(&path).unwrap_or_else(|_| "unknown".into());
                Err(LeaseError::SessionBusy {
                    owner_id: existing.trim().to_owned(),
                })
            }
            Err(err) => Err(LeaseError::Io(err.to_string())),
        }
    }

    pub fn owner_id(&self) -> &str {
        &self.owner_id
    }

    pub fn path(&self) -> &std::path::Path {
        &self.path
    }
}

impl Drop for LocalProcessFileLock {
    fn drop(&mut self) {
        if self.path.exists() {
            if let Err(_err) = std::fs::remove_file(&self.path) {
                // Best-effort cleanup during drop.
            }
        }
    }
}

#[derive(Debug, Default)]
pub struct SessionLeaseManager {
    leases: BTreeMap<SessionOwnerContract, DistributedLease>,
    next_token: u64,
}

impl SessionLeaseManager {
    pub fn new() -> Self {
        Self {
            leases: BTreeMap::new(),
            next_token: 1,
        }
    }

    pub fn acquire(
        &mut self,
        contract: SessionOwnerContract,
        owner_id: impl Into<String>,
        ttl_ms: i64,
        now_ms: i64,
    ) -> Result<DistributedLease, LeaseError> {
        let owner_id = owner_id.into();
        if let Some(existing) = self.leases.get(&contract) {
            if existing.expires_at_ms > now_ms && existing.owner_id != owner_id {
                return Err(LeaseError::SessionBusy {
                    owner_id: existing.owner_id.clone(),
                });
            }
        }
        let token = FencingToken(self.next_token);
        self.next_token = self.next_token.saturating_add(1);
        let lease = DistributedLease {
            contract: contract.clone(),
            owner_id,
            fencing_token: token,
            expires_at_ms: now_ms.saturating_add(ttl_ms.max(1)),
        };
        self.leases.insert(contract, lease.clone());
        Ok(lease)
    }

    pub fn validate_write(
        &self,
        contract: &SessionOwnerContract,
        token: FencingToken,
        now_ms: i64,
    ) -> Result<(), LeaseError> {
        let Some(active) = self.leases.get(contract) else {
            return Err(LeaseError::LeaseExpired);
        };
        if active.expires_at_ms <= now_ms {
            return Err(LeaseError::LeaseExpired);
        }
        if token.0 < active.fencing_token.0 {
            return Err(LeaseError::StaleFencingToken {
                expected_min: active.fencing_token.0,
                actual: token.0,
            });
        }
        Ok(())
    }

    pub fn transfer(
        &mut self,
        contract: &SessionOwnerContract,
        plan: &LeaseHandoffPlan,
        new_owner_id: impl Into<String>,
        ttl_ms: i64,
        now_ms: i64,
    ) -> Result<DistributedLease, LeaseError> {
        if !plan.is_complete() {
            return Err(LeaseError::Io("handoff plan incomplete".to_owned()));
        }
        let token = FencingToken(self.next_token);
        self.next_token = self.next_token.saturating_add(1);
        let lease = DistributedLease {
            contract: contract.clone(),
            owner_id: new_owner_id.into(),
            fencing_token: token,
            expires_at_ms: now_ms.saturating_add(ttl_ms.max(1)),
        };
        self.leases.insert(contract.clone(), lease.clone());
        Ok(lease)
    }
}

// ---------------------------------------------------------------------------
// 0.95.0 · ChatArchiveExporter & safe path validation (ARCHIVE-01..05)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ArchiveFormat {
    Json,
    Jsonl,
    Markdown,
    Html,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchiveExportScope {
    pub account_id: i64,
    pub chat_ids: Vec<i64>,
    pub from_ms: Option<i64>,
    pub to_ms: Option<i64>,
    pub include_attachments: bool,
    pub max_bytes_limit: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchiveMessageRecord {
    pub account_id: i64,
    pub chat_id: i64,
    pub message_id: i64,
    pub timestamp_ms: i64,
    pub sender: String,
    pub text: String,
    pub attachment_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchiveManifest {
    pub account_id: i64,
    pub format: ArchiveFormat,
    pub exported_messages: usize,
    pub exported_attachments: Vec<String>,
    pub skipped_reasons: Vec<String>,
    pub total_bytes: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchiveCheckpoint {
    pub last_message_id: Option<i64>,
    pub exported_count: usize,
    pub used_names: BTreeMap<String, usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArchiveExportError {
    Cancelled,
    ByteLimitExceeded { limit: usize, attempted: usize },
    UnsafePath { path: String },
}

#[derive(Debug, Default)]
pub struct ChatArchiveExporter;

impl ChatArchiveExporter {
    pub fn new() -> Self {
        Self
    }

    fn normalize_entry_path(raw: &str) -> Result<String, ArchiveExportError> {
        validate_archive_entry_path(raw).map_err(|_| ArchiveExportError::UnsafePath {
            path: raw.to_owned(),
        })?;
        if raw.contains('\\') || raw.contains('\0') {
            return Err(ArchiveExportError::UnsafePath {
                path: raw.to_owned(),
            });
        }
        for segment in raw.split('/') {
            if segment.is_empty() || segment == "." || segment == ".." {
                return Err(ArchiveExportError::UnsafePath {
                    path: raw.to_owned(),
                });
            }
        }
        Ok(raw.to_owned())
    }

    fn deduplicate_name(
        used: &mut BTreeMap<String, usize>,
        raw: &str,
    ) -> Result<String, ArchiveExportError> {
        let safe = Self::normalize_entry_path(raw)?;
        let count = used.entry(safe.clone()).or_insert(0);
        *count += 1;
        if *count == 1 {
            return Ok(safe);
        }
        if let Some((stem, ext)) = safe.rsplit_once('.') {
            Ok(format!("{stem}_{}.{ext}", *count))
        } else {
            Ok(format!("{safe}_{}", *count))
        }
    }

    pub fn export(
        &self,
        scope: &ArchiveExportScope,
        format: ArchiveFormat,
        records: &[ArchiveMessageRecord],
        checkpoint: &mut ArchiveCheckpoint,
        cancelled: bool,
    ) -> Result<(String, ArchiveManifest), ArchiveExportError> {
        if cancelled {
            return Err(ArchiveExportError::Cancelled);
        }

        let mut exported_rows: Vec<ArchiveMessageRecord> = Vec::new();
        let mut attachments: Vec<String> = Vec::new();
        let mut skipped_reasons: Vec<String> = Vec::new();

        for rec in records {
            if rec.account_id != scope.account_id {
                skipped_reasons.push(format!("foreign_account:{}", rec.message_id));
                continue;
            }
            if !scope.chat_ids.is_empty() && !scope.chat_ids.contains(&rec.chat_id) {
                skipped_reasons.push(format!("out_of_scope_chat:{}", rec.chat_id));
                continue;
            }
            if let Some(last_id) = checkpoint.last_message_id {
                if rec.message_id <= last_id {
                    continue;
                }
            }
            if let Some(from) = scope.from_ms {
                if rec.timestamp_ms < from {
                    continue;
                }
            }
            if let Some(to) = scope.to_ms {
                if rec.timestamp_ms > to {
                    continue;
                }
            }
            let mut row = rec.clone();
            if scope.include_attachments {
                if let Some(ref att) = rec.attachment_name {
                    let dedup = Self::deduplicate_name(&mut checkpoint.used_names, att)?;
                    attachments.push(dedup.clone());
                    row.attachment_name = Some(dedup);
                }
            } else {
                row.attachment_name = None;
            }
            exported_rows.push(row);
        }

        let output = match format {
            ArchiveFormat::Json => {
                serde_json::to_string_pretty(&exported_rows).unwrap_or_else(|_| "[]".to_owned())
            }
            ArchiveFormat::Jsonl => {
                let mut buf = String::new();
                for row in &exported_rows {
                    if let Ok(line) = serde_json::to_string(row) {
                        buf.push_str(&line);
                        buf.push('\n');
                    }
                }
                buf
            }
            ArchiveFormat::Markdown => {
                let mut buf = String::from("# Chat Archive\n\n");
                for row in &exported_rows {
                    buf.push_str(&format!(
                        "- **{}** (`{}`): {}\n",
                        row.sender, row.timestamp_ms, row.text
                    ));
                }
                buf
            }
            ArchiveFormat::Html => {
                let mut buf = String::from(
                    "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><title>Archive</title></head><body>\n",
                );
                for row in &exported_rows {
                    let sender = crate::text_tools::escape_html(&row.sender);
                    let text = crate::text_tools::escape_html(&row.text);
                    buf.push_str(&format!(
                        "<article><strong>{sender}</strong> <time>{}</time><p>{text}</p></article>\n",
                        row.timestamp_ms
                    ));
                }
                buf.push_str("</body></html>\n");
                buf
            }
        };

        let total_bytes = output.len();
        if total_bytes > scope.max_bytes_limit {
            return Err(ArchiveExportError::ByteLimitExceeded {
                limit: scope.max_bytes_limit,
                attempted: total_bytes,
            });
        }

        if let Some(last) = exported_rows.last() {
            checkpoint.last_message_id = Some(last.message_id);
        }
        checkpoint.exported_count += exported_rows.len();

        let manifest = ArchiveManifest {
            account_id: scope.account_id,
            format,
            exported_messages: exported_rows.len(),
            exported_attachments: attachments,
            skipped_reasons,
            total_bytes,
        };
        Ok((output, manifest))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_domain_store_passes_contract_suite() {
        let store = MemoryDomainStore::new();
        verify_state_store_contract(&store).unwrap();
        store.record_path(1, "m1", PathBuf::from("a.jpg")).unwrap();
        assert_eq!(
            store.lookup_path(1, "m1").unwrap(),
            Some(PathBuf::from("a.jpg"))
        );
        store.save_blob(1, "id", vec![1, 2, 3]).unwrap();
        assert_eq!(store.load_blob(1, "id").unwrap(), Some(vec![1, 2, 3]));
    }

    #[test]
    fn transfer_guards_and_space_budget() {
        assert!(check_session_stopped_for_transfer(true).is_err());
        assert!(check_session_stopped_for_transfer(false).is_ok());
        assert!(validate_archive_entry_path("../evil").is_err());
        assert!(validate_archive_entry_path("sessions/a.json").is_ok());

        assert_eq!(
            check_db_copy_space(10 * 1024 * 1024, 59 * 1024 * 1024),
            StorageSpaceStatus::Insufficient {
                available_bytes: 59 * 1024 * 1024,
                needed_bytes: 60 * 1024 * 1024,
            }
        );
        assert_eq!(
            check_db_copy_space(10 * 1024 * 1024, 60 * 1024 * 1024),
            StorageSpaceStatus::Sufficient
        );
    }

    #[test]
    fn atomic_replace_rejects_sidecar_and_preserves_target_on_verify_error() {
        let dir = std::env::temp_dir().join(format!("max_rust_storex_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("app.db");
        let staged = dir.join("staged.db");
        std::fs::write(&target, b"OLD_DB").unwrap();
        std::fs::write(&staged, b"NEW_DB").unwrap();

        // Failing verifier leaves original DB intact.
        assert!(atomic_replace_db_file(&target, &staged, |_| {
            Err(ClientError::InvalidArgument("corrupt".to_owned()))
        })
        .is_err());
        assert_eq!(std::fs::read(&target).unwrap(), b"OLD_DB");

        // Staged WAL sidecar rejected.
        let wal = dir.join("staged.db-wal");
        std::fs::write(&wal, b"wal").unwrap();
        assert!(atomic_replace_db_file(&target, &staged, |_| Ok(())).is_err());
        std::fs::remove_file(&wal).unwrap();

        // Clean swap succeeds.
        atomic_replace_db_file(&target, &staged, |_| Ok(())).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"NEW_DB");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(feature = "e2ee")]
    #[test]
    fn store_cipher_roundtrip_wrong_key_and_kdf_mismatch() {
        let p = KdfParams {
            version: 1,
            iterations: 100_000,
            salt: vec![7u8; 16],
        };
        let c1 = StoreCipher::from_master_key([1u8; 32], p.clone());
        let c2 = StoreCipher::from_master_key([2u8; 32], p);
        let blob = c1.encrypt(b"db-key", b"secret-data").unwrap();
        assert_eq!(c1.decrypt(b"db-key", &blob).unwrap(), b"secret-data");
        assert!(c2.decrypt(b"db-key", &blob).is_err());
        assert!(c1.decrypt(b"other-purpose", &blob).is_err());

        let c_diff = StoreCipher::from_master_key(
            [1u8; 32],
            KdfParams {
                version: 2,
                iterations: 100_000,
                salt: vec![7u8; 16],
            },
        );
        let err = c_diff.decrypt(b"db-key", &blob).unwrap_err().to_string();
        assert!(err.contains("KdfMismatch"));
    }

    #[test]
    fn org_01_05_archive_labels_pins_reminders_undo_and_cleanup() {
        let mut org = LocalChatOrgStore::new();
        org.set_archived(1, 10, true);
        org.add_label(1, 10, "work");
        org.set_favorite(1, 10, true);
        org.set_local_pins(1, vec![10, 20]);
        assert!(!org.is_archived(2, 10));

        org.add_reminder(1, 10, 500, 9_999);
        org.mark_message_deleted(1, 10, 500);
        let reminders = org.reminders(1);
        assert!(reminders[0].target_deleted);

        // Undoable delete restores chat from pending delete state.
        org.mark_delete_pending(1, 20);
        assert!(org.undo_delete(1, 20));
        assert!(!org.is_delete_pending(1, 20));

        // Cleanup estimate excludes chats with active outbox items.
        let est = org.estimate_cleanup(1, 10, 4_096, 2);
        assert_eq!(est.reclaimable_bytes, 0);
        assert_eq!(est.skipped_active_outbox_items, 2);
        let est_clean = org.estimate_cleanup(1, 10, 4_096, 0);
        assert_eq!(est_clean.reclaimable_bytes, 4_096);

        // Round-trip snapshot survives restart.
        let snap = org.export_snapshot();
        let restored = LocalChatOrgStore::from_snapshot(snap);
        assert!(restored.is_archived(1, 10));
        assert_eq!(restored.local_pins(1), &[10, 20]);
    }

    #[test]
    fn fsm_01_05_cas_conflict_restart_schema_version_and_dedup() {
        let mut store = MemoryFsmStore::new();
        let key = FsmKey {
            account_id: 1,
            chat_id: 10,
            thread_id: None,
            user_id: 42,
        };
        let r1 = FsmStateRecord {
            schema_version: CURRENT_FSM_SCHEMA_VERSION,
            revision: 0,
            state_name: "await_name".into(),
            data_json: "{}".into(),
            expires_at_ms: Some(10_000),
            last_event_id: Some("ev-1".into()),
        };
        let saved = store.compare_and_swap(&key, 0, r1.clone(), 1_000).unwrap();
        assert_eq!(saved.revision, 1);

        // Concurrent write with stale expected_revision fails.
        assert!(matches!(
            store.compare_and_swap(
                &key,
                0,
                FsmStateRecord {
                    last_event_id: Some("ev-2".into()),
                    ..r1.clone()
                },
                1_100
            ),
            Err(FsmTransitionError::RevisionConflict {
                expected: 0,
                actual: 1
            })
        ));

        // Duplicate event id is rejected.
        assert!(matches!(
            store.compare_and_swap(&key, 1, r1, 1_200),
            Err(FsmTransitionError::DuplicateEvent { .. })
        ));

        // Snapshot restart preserves record.
        let mut restored = MemoryFsmStore::from_snapshot(store.export_snapshot());
        assert_eq!(
            restored.get(&key, 2_000).unwrap().unwrap().state_name,
            "await_name"
        );

        // Unsupported schema version fails explicitly.
        let bad = FsmStateRecord {
            schema_version: 99,
            revision: 1,
            state_name: "x".into(),
            data_json: "{}".into(),
            expires_at_ms: None,
            last_event_id: Some("ev-3".into()),
        };
        assert!(matches!(
            restored.compare_and_swap(&key, 1, bad, 2_000),
            Err(FsmTransitionError::UnsupportedSchemaVersion { version: 99 })
        ));

        restored.clear(&key);
        assert!(restored.get(&key, 2_000).unwrap().is_none());
    }

    #[test]
    fn lease_01_05_file_lock_fencing_token_handoff_and_expiry() {
        let lock_path =
            std::env::temp_dir().join(format!("max_rust_lease_{}.lock", std::process::id()));
        {
            let lock1 = LocalProcessFileLock::acquire(&lock_path, "proc-a").unwrap();
            assert_eq!(lock1.owner_id(), "proc-a");
            assert!(matches!(
                LocalProcessFileLock::acquire(&lock_path, "proc-b"),
                Err(LeaseError::SessionBusy { ref owner_id }) if owner_id == "proc-a"
            ));
        }
        // Re-acquiring after drop succeeds.
        let lock2 = LocalProcessFileLock::acquire(&lock_path, "proc-b").unwrap();
        assert_eq!(lock2.owner_id(), "proc-b");
        drop(lock2);

        let mut mgr = SessionLeaseManager::new();
        let contract = SessionOwnerContract {
            account_id: 1,
            store_id: "main".into(),
        };
        let l1 = mgr
            .acquire(contract.clone(), "node-1", 5_000, 1_000)
            .unwrap();
        assert!(matches!(
            mgr.acquire(contract.clone(), "node-2", 5_000, 2_000),
            Err(LeaseError::SessionBusy { .. })
        ));

        let mut plan = LeaseHandoffPlan::standard();
        assert_eq!(plan.advance(), Some(LeaseHandoffStep::StopIntake));
        assert!(mgr
            .transfer(&contract, &plan, "node-2", 5_000, 2_000)
            .is_err());
        while plan.advance().is_some() {}
        let l2 = mgr
            .transfer(&contract, &plan, "node-2", 5_000, 2_000)
            .unwrap();
        assert!(l2.fencing_token > l1.fencing_token);

        // Late write from old owner is rejected as StaleFencingToken.
        assert!(matches!(
            mgr.validate_write(&contract, l1.fencing_token, 2_500),
            Err(LeaseError::StaleFencingToken { .. })
        ));
        assert!(mgr
            .validate_write(&contract, l2.fencing_token, 2_500)
            .is_ok());
    }

    #[test]
    fn archive_01_05_formats_xss_collision_limit_cancel_and_canary() {
        assert!(validate_archive_entry_path("../secret").is_err());
        assert!(validate_archive_entry_path("C:\\win\\sys").is_err());
        assert!(validate_archive_entry_path("media/photo.jpg").is_ok());

        let scope = ArchiveExportScope {
            account_id: 1,
            chat_ids: vec![10],
            from_ms: None,
            to_ms: None,
            include_attachments: true,
            max_bytes_limit: 4_096,
        };
        let rows = vec![
            ArchiveMessageRecord {
                account_id: 1,
                chat_id: 10,
                message_id: 1,
                timestamp_ms: 1_000,
                sender: "Alice".into(),
                text: "<script>alert(1)</script>".into(),
                attachment_name: Some("photo.jpg".into()),
            },
            ArchiveMessageRecord {
                account_id: 1,
                chat_id: 10,
                message_id: 2,
                timestamp_ms: 2_000,
                sender: "Bob".into(),
                text: "second".into(),
                attachment_name: Some("photo.jpg".into()),
            },
            ArchiveMessageRecord {
                account_id: 2,
                chat_id: 10,
                message_id: 3,
                timestamp_ms: 3_000,
                sender: "Eve".into(),
                text: "CANARY_LOGIN_TOKEN_999".into(),
                attachment_name: None,
            },
        ];

        let exporter = ChatArchiveExporter::new();
        let mut cp = ArchiveCheckpoint::default();
        assert_eq!(
            exporter.export(&scope, ArchiveFormat::Html, &rows, &mut cp, true),
            Err(ArchiveExportError::Cancelled)
        );

        let (html, manifest) = exporter
            .export(&scope, ArchiveFormat::Html, &rows, &mut cp, false)
            .unwrap();
        assert!(html.contains("&lt;script&gt;"));
        assert!(!html.contains("<script>"));
        assert!(!html.contains("http://") && !html.contains("https://"));
        assert!(!html.contains("CANARY_LOGIN_TOKEN_999"));
        assert_eq!(manifest.exported_messages, 2);
        assert_eq!(
            manifest.exported_attachments,
            vec!["photo.jpg".to_owned(), "photo_2.jpg".to_owned()]
        );

        // Resume from checkpoint skips already exported rows.
        let (_, manifest2) = exporter
            .export(&scope, ArchiveFormat::Jsonl, &rows, &mut cp, false)
            .unwrap();
        assert_eq!(manifest2.exported_messages, 0);

        // Tiny limit fails explicitly.
        let tiny = ArchiveExportScope {
            max_bytes_limit: 5,
            ..scope
        };
        let mut cp2 = ArchiveCheckpoint::default();
        assert!(matches!(
            exporter.export(&tiny, ArchiveFormat::Json, &rows, &mut cp2, false),
            Err(ArchiveExportError::ByteLimitExceeded { .. })
        ));
    }
}
