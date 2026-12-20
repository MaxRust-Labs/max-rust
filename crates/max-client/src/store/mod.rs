#[cfg(feature = "json-store")]
use std::fs::{self, File};
#[cfg(feature = "json-store")]
use std::io::Write;
#[cfg(feature = "json-store")]
use std::path::{Path, PathBuf};
#[cfg(feature = "json-store")]
use std::sync::atomic::{AtomicU64, Ordering};

pub use max_core::{MemoryStore, SessionRecord, SessionStore, StoreError};

#[cfg(feature = "sqlite")]
pub mod sqlite;

#[cfg(feature = "sqlite")]
pub use sqlite::{
    FtsSearchHit, MessageCursor, MessageEditEntry, OutboxItem, OutboxStatus, SqliteStore,
};

#[cfg(feature = "json-store")]
static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Atomic JSON file-backed `SessionStore` (writes `<path>.tmp.<pid>.<n>` -> `sync_all()` -> rename).
#[cfg(feature = "json-store")]
#[derive(Debug, Clone)]
pub struct JsonFileStore {
    path: PathBuf,
}

#[cfg(feature = "json-store")]
impl JsonFileStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

#[cfg(feature = "json-store")]
impl SessionStore for JsonFileStore {
    fn load(&self) -> Result<Option<SessionRecord>, StoreError> {
        if !self.path.exists() {
            return Ok(None);
        }
        let data = fs::read_to_string(&self.path).map_err(|e| StoreError::Io(e.to_string()))?;
        let rec = serde_json::from_str(&data).map_err(|e| StoreError::Serde(e.to_string()))?;
        Ok(Some(rec))
    }

    fn save(&self, record: &SessionRecord) -> Result<(), StoreError> {
        if let Some(parent) = self.path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent).map_err(|e| StoreError::Io(e.to_string()))?;
        }
        let data =
            serde_json::to_string_pretty(record).map_err(|e| StoreError::Serde(e.to_string()))?;

        let pid = std::process::id();
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let file_name = self
            .path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("session.json");
        let tmp_path = self
            .path
            .with_file_name(format!("{file_name}.tmp.{pid}.{seq}"));

        let write_res = (|| -> Result<(), StoreError> {
            let mut file = File::create(&tmp_path).map_err(|e| StoreError::Io(e.to_string()))?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let perms = fs::Permissions::from_mode(0o600);
                file.set_permissions(perms)
                    .map_err(|e| StoreError::Io(e.to_string()))?;
            }
            file.write_all(data.as_bytes())
                .map_err(|e| StoreError::Io(e.to_string()))?;
            file.sync_all().map_err(|e| StoreError::Io(e.to_string()))?;
            drop(file);
            fs::rename(&tmp_path, &self.path).map_err(|e| StoreError::Io(e.to_string()))?;
            Ok(())
        })();

        if write_res.is_err() {
            let _ = fs::remove_file(&tmp_path);
        }
        write_res
    }
}
