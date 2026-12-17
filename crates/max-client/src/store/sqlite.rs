use std::collections::HashSet;
use std::path::Path;
use std::sync::{Arc, RwLock};

use max_core::{Clock, IntegrityBaseline, SessionRecord, SessionStore, StoreError, SystemClock};
use max_proto::payload::{
    Chat, Contact, Folder, Message, MessageReactionInfo, MsgSendRequest, NotifMsgReactionsChanged,
};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::{Row, SqlitePool};
use tokio::runtime::{Handle, RuntimeFlavor};

use crate::cache::{CachedMessage, ClientCache, SendStatus};

fn map_sqlx_err(err: sqlx::Error) -> StoreError {
    StoreError::Io(err.to_string())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageEditEntry {
    pub id: i64,
    pub chat_id: i64,
    pub message_id: i64,
    pub old_text: String,
    pub new_text: String,
    pub edited_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FtsSearchHit {
    pub chat_id: i64,
    pub message_id: i64,
    pub sender: i64,
    pub time: i64,
    pub text: String,
    pub snippet: String,
    pub deleted_remotely_at: Option<i64>,
}

#[derive(Debug, Clone)]
pub struct OutboxItem {
    pub id: i64,
    pub chat_id: i64,
    pub cid: i64,
    pub request: MsgSendRequest,
    pub attempts: i32,
    pub next_retry_at: i64,
    pub last_error: Option<String>,
    pub created_at: i64,
}

/// Asynchronous SQLite store (`sqlx`) for sessions, local cache, sync markers, E2EE keys, and outbox queue.
#[derive(Debug, Clone)]
pub struct SqliteStore {
    pool: SqlitePool,
    cached_session: Arc<RwLock<Option<SessionRecord>>>,
}

impl SqliteStore {
    pub async fn open(path: impl AsRef<Path>) -> Result<Self, StoreError> {
        let path_ref = path.as_ref();
        if path_ref == Path::new(":memory:") {
            return Self::open_in_memory().await;
        }
        if let Some(parent) = path_ref.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent).map_err(|e| StoreError::Io(e.to_string()))?;
        }
        let opts = SqliteConnectOptions::new()
            .filename(path_ref)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal);
        let pool = SqlitePoolOptions::new()
            .max_connections(5)
            .connect_with(opts)
            .await
            .map_err(map_sqlx_err)?;
        Self::from_pool_init(pool).await
    }

    pub async fn open_in_memory() -> Result<Self, StoreError> {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .map_err(map_sqlx_err)?;
        Self::from_pool_init(pool).await
    }

    async fn from_pool_init(pool: SqlitePool) -> Result<Self, StoreError> {
        let store = Self {
            pool,
            cached_session: Arc::new(RwLock::new(None)),
        };
        store.migrate().await?;
        let loaded = store.load_session_async().await?;
        *store.cached_session.write().unwrap() = loaded;
        Ok(store)
    }

    pub fn pool(&self) -> &SqlitePool {
        &self.pool
    }

    /// Apply embedded SQL schema migrations idempotently.
    pub async fn migrate(&self) -> Result<(), StoreError> {
        let statements = [
            "CREATE TABLE IF NOT EXISTS schema_migrations (
                version INTEGER PRIMARY KEY,
                applied_at INTEGER NOT NULL
            )",
            "CREATE TABLE IF NOT EXISTS session_state (
                id INTEGER PRIMARY KEY CHECK (id = 1),
                record_json TEXT NOT NULL,
                updated_at INTEGER NOT NULL
            )",
            "CREATE TABLE IF NOT EXISTS chats (
                chat_id INTEGER PRIMARY KEY,
                chat_type TEXT NOT NULL,
                title TEXT,
                last_event_time INTEGER NOT NULL,
                modified INTEGER NOT NULL,
                payload_json TEXT NOT NULL
            )",
            "CREATE TABLE IF NOT EXISTS messages (
                local_key TEXT PRIMARY KEY,
                chat_id INTEGER NOT NULL,
                message_id INTEGER NOT NULL,
                cid INTEGER,
                seq INTEGER NOT NULL DEFAULT 0,
                time INTEGER NOT NULL,
                sender INTEGER NOT NULL,
                status TEXT NOT NULL,
                payload_json TEXT NOT NULL
            )",
            "CREATE INDEX IF NOT EXISTS idx_messages_chat_time_seq
                ON messages (chat_id, time, seq, message_id)",
            "CREATE TABLE IF NOT EXISTS contacts (
                user_id INTEGER PRIMARY KEY,
                display_name TEXT NOT NULL,
                payload_json TEXT NOT NULL
            )",
            "CREATE TABLE IF NOT EXISTS folders (
                folder_id TEXT PRIMARY KEY,
                position INTEGER NOT NULL,
                payload_json TEXT NOT NULL
            )",
            "CREATE TABLE IF NOT EXISTS sync_markers (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            )",
            "CREATE TABLE IF NOT EXISTS outbox_queue (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                chat_id INTEGER NOT NULL,
                cid INTEGER NOT NULL,
                payload_json TEXT NOT NULL,
                attempts INTEGER NOT NULL DEFAULT 0,
                next_retry_at INTEGER NOT NULL,
                last_error TEXT,
                created_at INTEGER NOT NULL
            )",
            "CREATE INDEX IF NOT EXISTS idx_outbox_retry
                ON outbox_queue (next_retry_at, id)",
            "CREATE TABLE IF NOT EXISTS e2ee_identity (
                id INTEGER PRIMARY KEY CHECK (id = 1),
                private_key BLOB NOT NULL,
                public_key BLOB NOT NULL,
                created_at INTEGER NOT NULL
            )",
            "CREATE TABLE IF NOT EXISTS e2ee_keys (
                peer_id INTEGER PRIMARY KEY,
                public_key BLOB NOT NULL,
                shared_secret BLOB,
                updated_at INTEGER NOT NULL
            )",
        ];

        for sql in statements {
            sqlx::query(sql)
                .execute(&self.pool)
                .await
                .map_err(map_sqlx_err)?;
        }

        let now = SystemClock.now_millis();
        sqlx::query("INSERT OR IGNORE INTO schema_migrations (version, applied_at) VALUES (1, ?)")
            .bind(now)
            .execute(&self.pool)
            .await
            .map_err(map_sqlx_err)?;

        // Idempotent v2 migration: Anti-Delete, Edit History, E2EE decrypted search text, FTS5, Integrity Baselines.
        let col_rows = sqlx::query("PRAGMA table_info(messages)")
            .fetch_all(&self.pool)
            .await
            .map_err(map_sqlx_err)?;
        let existing_cols: HashSet<String> = col_rows
            .into_iter()
            .filter_map(|r| r.try_get::<String, _>("name").ok())
            .collect();

        let alter_cols = [
            (
                "deleted_remotely_at",
                "ALTER TABLE messages ADD COLUMN deleted_remotely_at INTEGER",
            ),
            (
                "edit_count",
                "ALTER TABLE messages ADD COLUMN edit_count INTEGER NOT NULL DEFAULT 0",
            ),
            (
                "decrypted_text",
                "ALTER TABLE messages ADD COLUMN decrypted_text TEXT",
            ),
            (
                "search_text",
                "ALTER TABLE messages ADD COLUMN search_text TEXT NOT NULL DEFAULT ''",
            ),
        ];
        for (col_name, ddl) in alter_cols {
            if !existing_cols.contains(col_name) {
                sqlx::query(ddl)
                    .execute(&self.pool)
                    .await
                    .map_err(map_sqlx_err)?;
            }
        }

        let v2_statements = [
            "CREATE TABLE IF NOT EXISTS message_edit_history (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                chat_id INTEGER NOT NULL,
                message_id INTEGER NOT NULL,
                old_text TEXT NOT NULL,
                new_text TEXT NOT NULL,
                edited_at INTEGER NOT NULL
            )",
            "CREATE INDEX IF NOT EXISTS idx_edit_history_msg
                ON message_edit_history (chat_id, message_id, edited_at ASC)",
            "CREATE TABLE IF NOT EXISTS integrity_baselines (
                version TEXT PRIMARY KEY,
                abi TEXT NOT NULL,
                sig_hash BLOB NOT NULL,
                dex_meta BLOB NOT NULL,
                so_meta BLOB NOT NULL,
                updated_at INTEGER NOT NULL
            )",
            "CREATE VIRTUAL TABLE IF NOT EXISTS messages_fts USING fts5(
                local_key UNINDEXED,
                chat_id UNINDEXED,
                message_id UNINDEXED,
                body,
                tokenize='unicode61'
            )",
            "CREATE TRIGGER IF NOT EXISTS messages_fts_ai AFTER INSERT ON messages BEGIN
                INSERT INTO messages_fts(local_key, chat_id, message_id, body)
                VALUES (new.local_key, new.chat_id, new.message_id, new.search_text);
            END",
            "CREATE TRIGGER IF NOT EXISTS messages_fts_au AFTER UPDATE OF search_text ON messages BEGIN
                DELETE FROM messages_fts WHERE local_key = old.local_key;
                INSERT INTO messages_fts(local_key, chat_id, message_id, body)
                VALUES (new.local_key, new.chat_id, new.message_id, new.search_text);
            END",
            "CREATE TRIGGER IF NOT EXISTS messages_fts_ad AFTER DELETE ON messages BEGIN
                DELETE FROM messages_fts WHERE local_key = old.local_key;
            END",
        ];

        for sql in v2_statements {
            sqlx::query(sql)
                .execute(&self.pool)
                .await
                .map_err(map_sqlx_err)?;
        }

        let v2_applied = sqlx::query("SELECT 1 FROM schema_migrations WHERE version = 2")
            .fetch_optional(&self.pool)
            .await
            .map_err(map_sqlx_err)?
            .is_some();

        if !v2_applied {
            let existing_rows =
                sqlx::query("SELECT local_key, payload_json, decrypted_text FROM messages")
                    .fetch_all(&self.pool)
                    .await
                    .map_err(map_sqlx_err)?;
            for row in existing_rows {
                let local_key: String = row.try_get("local_key").map_err(map_sqlx_err)?;
                let payload_json: String = row.try_get("payload_json").map_err(map_sqlx_err)?;
                let decrypted: Option<String> =
                    row.try_get("decrypted_text").map_err(map_sqlx_err)?;
                let body = decrypted.unwrap_or_else(|| {
                    serde_json::from_str::<Message>(&payload_json)
                        .map(|m| m.text)
                        .unwrap_or_default()
                });
                sqlx::query("UPDATE messages SET search_text = ? WHERE local_key = ?")
                    .bind(&body)
                    .bind(&local_key)
                    .execute(&self.pool)
                    .await
                    .map_err(map_sqlx_err)?;
            }
            sqlx::query(
                "INSERT OR IGNORE INTO schema_migrations (version, applied_at) VALUES (2, ?)",
            )
            .bind(now)
            .execute(&self.pool)
            .await
            .map_err(map_sqlx_err)?;
        }

        Ok(())
    }

    pub async fn load_session_async(&self) -> Result<Option<SessionRecord>, StoreError> {
        let row = sqlx::query("SELECT record_json FROM session_state WHERE id = 1")
            .fetch_optional(&self.pool)
            .await
            .map_err(map_sqlx_err)?;
        let Some(row) = row else {
            return Ok(None);
        };
        let raw: String = row.try_get("record_json").map_err(map_sqlx_err)?;
        let rec: SessionRecord =
            serde_json::from_str(&raw).map_err(|e| StoreError::Serde(e.to_string()))?;
        *self.cached_session.write().unwrap() = Some(rec.clone());
        Ok(Some(rec))
    }

    pub async fn save_session_async(&self, record: &SessionRecord) -> Result<(), StoreError> {
        *self.cached_session.write().unwrap() = Some(record.clone());
        let json =
            serde_json::to_string(record).map_err(|e| StoreError::Serde(e.to_string()))?;
        let now = SystemClock.now_millis();
        sqlx::query(
            "INSERT INTO session_state (id, record_json, updated_at) VALUES (1, ?, ?)
             ON CONFLICT(id) DO UPDATE SET record_json = excluded.record_json, updated_at = excluded.updated_at",
        )
        .bind(json)
        .bind(now)
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;
        Ok(())
    }

    pub async fn upsert_chat(&self, chat: &Chat) -> Result<(), StoreError> {
        let json = serde_json::to_string(chat).map_err(|e| StoreError::Serde(e.to_string()))?;
        sqlx::query(
            "INSERT INTO chats (chat_id, chat_type, title, last_event_time, modified, payload_json)
             VALUES (?, ?, ?, ?, ?, ?)
             ON CONFLICT(chat_id) DO UPDATE SET
                chat_type = excluded.chat_type,
                title = excluded.title,
                last_event_time = excluded.last_event_time,
                modified = excluded.modified,
                payload_json = excluded.payload_json",
        )
        .bind(chat.id)
        .bind(&chat.chat_type)
        .bind(&chat.title)
        .bind(chat.last_event_time)
        .bind(chat.modified)
        .bind(json)
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;
        Ok(())
    }

    pub async fn upsert_chats(&self, chats: &[Chat]) -> Result<(), StoreError> {
        for chat in chats {
            self.upsert_chat(chat).await?;
        }
        Ok(())
    }

    pub async fn upsert_contact(&self, contact: &Contact) -> Result<(), StoreError> {
        let json = serde_json::to_string(contact).map_err(|e| StoreError::Serde(e.to_string()))?;
        let name = contact.display_name();
        sqlx::query(
            "INSERT INTO contacts (user_id, display_name, payload_json)
             VALUES (?, ?, ?)
             ON CONFLICT(user_id) DO UPDATE SET
                display_name = excluded.display_name,
                payload_json = excluded.payload_json",
        )
        .bind(contact.id)
        .bind(name)
        .bind(json)
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;
        Ok(())
    }

    pub async fn upsert_contacts(&self, contacts: &[Contact]) -> Result<(), StoreError> {
        for contact in contacts {
            self.upsert_contact(contact).await?;
        }
        Ok(())
    }

    pub async fn upsert_message(&self, chat_id: i64, cm: &CachedMessage) -> Result<(), StoreError> {
        let status = match &cm.status {
            SendStatus::Pending => "pending".to_owned(),
            SendStatus::Sent => "sent".to_owned(),
            SendStatus::Failed(reason) => format!("failed:{reason}"),
        };
        let payload_json =
            serde_json::to_string(&cm.msg).map_err(|e| StoreError::Serde(e.to_string()))?;

        if cm.msg.id != 0 {
            if let Some(cid) = cm.msg.cid {
                let pending_key = format!("cid:{chat_id}:{cid}");
                sqlx::query("DELETE FROM messages WHERE local_key = ?")
                    .bind(pending_key)
                    .execute(&self.pool)
                    .await
                    .map_err(map_sqlx_err)?;
            }
        }

        let local_key = if cm.msg.id != 0 {
            format!("id:{chat_id}:{}", cm.msg.id)
        } else if let Some(cid) = cm.msg.cid {
            format!("cid:{chat_id}:{cid}")
        } else {
            format!("tmp:{chat_id}:{}", cm.msg.time)
        };
        let seq = cm.msg.id.max(0);

        let mut final_deleted_at = cm.deleted_remotely_at;
        let mut final_edit_count = cm.edit_count;
        let mut final_decrypted = cm.decrypted_text.clone();

        if cm.msg.id != 0 {
            if let Some(existing) = sqlx::query(
                "SELECT payload_json, deleted_remotely_at, edit_count, decrypted_text
                 FROM messages WHERE local_key = ?",
            )
            .bind(&local_key)
            .fetch_optional(&self.pool)
            .await
            .map_err(map_sqlx_err)?
            {
                let old_json: String = existing.try_get("payload_json").map_err(map_sqlx_err)?;
                let old_deleted: Option<i64> = existing
                    .try_get("deleted_remotely_at")
                    .map_err(map_sqlx_err)?;
                let old_edits: i32 = existing.try_get("edit_count").map_err(map_sqlx_err)?;
                let old_decrypted: Option<String> =
                    existing.try_get("decrypted_text").map_err(map_sqlx_err)?;

                final_deleted_at = final_deleted_at.or(old_deleted);
                final_decrypted = final_decrypted.or(old_decrypted);
                final_edit_count = final_edit_count.max(old_edits);

                if let Ok(old_msg) = serde_json::from_str::<Message>(&old_json) {
                    if old_msg.text != cm.msg.text
                        && !old_msg.text.is_empty()
                        && !cm.msg.is_removed()
                    {
                        let edited_at = cm
                            .msg
                            .update_time
                            .unwrap_or_else(|| SystemClock.now_millis());
                        sqlx::query(
                            "INSERT INTO message_edit_history (chat_id, message_id, old_text, new_text, edited_at)
                             VALUES (?, ?, ?, ?, ?)",
                        )
                        .bind(chat_id)
                        .bind(cm.msg.id)
                        .bind(&old_msg.text)
                        .bind(&cm.msg.text)
                        .bind(edited_at)
                        .execute(&self.pool)
                        .await
                        .map_err(map_sqlx_err)?;
                        final_edit_count = old_edits.max(cm.edit_count) + 1;
                    }
                }
            }
        }

        let search_text = final_decrypted
            .as_deref()
            .unwrap_or(&cm.msg.text)
            .to_owned();

        sqlx::query(
            "INSERT INTO messages (local_key, chat_id, message_id, cid, seq, time, sender, status, payload_json, deleted_remotely_at, edit_count, decrypted_text, search_text)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(local_key) DO UPDATE SET
                message_id = excluded.message_id,
                cid = excluded.cid,
                seq = excluded.seq,
                time = excluded.time,
                sender = excluded.sender,
                status = excluded.status,
                payload_json = excluded.payload_json,
                deleted_remotely_at = COALESCE(excluded.deleted_remotely_at, messages.deleted_remotely_at),
                edit_count = excluded.edit_count,
                decrypted_text = COALESCE(excluded.decrypted_text, messages.decrypted_text),
                search_text = excluded.search_text",
        )
        .bind(local_key)
        .bind(chat_id)
        .bind(cm.msg.id)
        .bind(cm.msg.cid)
        .bind(seq)
        .bind(cm.msg.time)
        .bind(cm.msg.sender)
        .bind(status)
        .bind(payload_json)
        .bind(final_deleted_at)
        .bind(final_edit_count)
        .bind(final_decrypted)
        .bind(search_text)
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;
        Ok(())
    }

    pub async fn delete_messages(&self, chat_id: i64, message_ids: &[i64]) -> Result<(), StoreError> {
        for &msg_id in message_ids {
            sqlx::query("DELETE FROM messages WHERE chat_id = ? AND message_id = ?")
                .bind(chat_id)
                .bind(msg_id)
                .execute(&self.pool)
                .await
                .map_err(map_sqlx_err)?;
        }
        Ok(())
    }

    pub async fn mark_messages_deleted_remotely(
        &self,
        chat_id: i64,
        message_ids: &[i64],
        deleted_at_ms: i64,
    ) -> Result<(), StoreError> {
        for &msg_id in message_ids {
            sqlx::query(
                "UPDATE messages
                 SET deleted_remotely_at = COALESCE(deleted_remotely_at, ?)
                 WHERE chat_id = ? AND message_id = ?",
            )
            .bind(deleted_at_ms)
            .bind(chat_id)
            .bind(msg_id)
            .execute(&self.pool)
            .await
            .map_err(map_sqlx_err)?;
        }
        Ok(())
    }

    pub async fn get_edit_history(
        &self,
        chat_id: i64,
        message_id: i64,
    ) -> Result<Vec<MessageEditEntry>, StoreError> {
        let rows = sqlx::query(
            "SELECT id, chat_id, message_id, old_text, new_text, edited_at
             FROM message_edit_history
             WHERE chat_id = ? AND message_id = ?
             ORDER BY edited_at ASC, id ASC",
        )
        .bind(chat_id)
        .bind(message_id)
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            out.push(MessageEditEntry {
                id: row.try_get("id").map_err(map_sqlx_err)?,
                chat_id: row.try_get("chat_id").map_err(map_sqlx_err)?,
                message_id: row.try_get("message_id").map_err(map_sqlx_err)?,
                old_text: row.try_get("old_text").map_err(map_sqlx_err)?,
                new_text: row.try_get("new_text").map_err(map_sqlx_err)?,
                edited_at: row.try_get("edited_at").map_err(map_sqlx_err)?,
            });
        }
        Ok(out)
    }

    pub async fn save_decrypted_text(
        &self,
        chat_id: i64,
        message_id: i64,
        plaintext: &str,
    ) -> Result<(), StoreError> {
        sqlx::query(
            "UPDATE messages
             SET decrypted_text = ?, search_text = ?
             WHERE chat_id = ? AND message_id = ?",
        )
        .bind(plaintext)
        .bind(plaintext)
        .bind(chat_id)
        .bind(message_id)
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;
        Ok(())
    }

    pub async fn search_messages_fts(
        &self,
        query: &str,
        chat_id: Option<i64>,
        limit: i64,
    ) -> Result<Vec<FtsSearchHit>, StoreError> {
        let fts_query = sanitize_fts_query(query);
        if fts_query.is_empty() || limit <= 0 {
            return Ok(Vec::new());
        }

        let rows = match chat_id {
            Some(cid) => sqlx::query(
                "SELECT m.chat_id, m.message_id, m.sender, m.time, m.search_text,
                        snippet(messages_fts, 3, '[', ']', '...', 12) AS snip,
                        m.deleted_remotely_at
                 FROM messages_fts f
                 JOIN messages m ON m.local_key = f.local_key
                 WHERE messages_fts MATCH ? AND m.chat_id = ?
                 ORDER BY m.time DESC
                 LIMIT ?",
            )
            .bind(&fts_query)
            .bind(cid)
            .bind(limit)
            .fetch_all(&self.pool)
            .await
            .map_err(map_sqlx_err)?,
            None => sqlx::query(
                "SELECT m.chat_id, m.message_id, m.sender, m.time, m.search_text,
                        snippet(messages_fts, 3, '[', ']', '...', 12) AS snip,
                        m.deleted_remotely_at
                 FROM messages_fts f
                 JOIN messages m ON m.local_key = f.local_key
                 WHERE messages_fts MATCH ?
                 ORDER BY m.time DESC
                 LIMIT ?",
            )
            .bind(&fts_query)
            .bind(limit)
            .fetch_all(&self.pool)
            .await
            .map_err(map_sqlx_err)?,
        };

        let mut hits = Vec::with_capacity(rows.len());
        for row in rows {
            hits.push(FtsSearchHit {
                chat_id: row.try_get("chat_id").map_err(map_sqlx_err)?,
                message_id: row.try_get("message_id").map_err(map_sqlx_err)?,
                sender: row.try_get("sender").map_err(map_sqlx_err)?,
                time: row.try_get("time").map_err(map_sqlx_err)?,
                text: row.try_get("search_text").map_err(map_sqlx_err)?,
                snippet: row.try_get("snip").map_err(map_sqlx_err)?,
                deleted_remotely_at: row
                    .try_get("deleted_remotely_at")
                    .map_err(map_sqlx_err)?,
            });
        }
        Ok(hits)
    }

    pub async fn save_integrity_baseline(
        &self,
        version: &str,
        abi: &str,
        baseline: &IntegrityBaseline,
    ) -> Result<(), StoreError> {
        let now = SystemClock.now_millis();
        sqlx::query(
            "INSERT INTO integrity_baselines (version, abi, sig_hash, dex_meta, so_meta, updated_at)
             VALUES (?, ?, ?, ?, ?, ?)
             ON CONFLICT(version) DO UPDATE SET
                abi = excluded.abi,
                sig_hash = excluded.sig_hash,
                dex_meta = excluded.dex_meta,
                so_meta = excluded.so_meta,
                updated_at = excluded.updated_at",
        )
        .bind(version)
        .bind(abi)
        .bind(&baseline.sig_hash[..])
        .bind(&baseline.dex_meta[..])
        .bind(&baseline.so_meta[..])
        .bind(now)
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;
        Ok(())
    }

    pub async fn load_latest_integrity_baseline(
        &self,
        abi: &str,
    ) -> Result<Option<(String, IntegrityBaseline)>, StoreError> {
        let row = sqlx::query(
            "SELECT version, sig_hash, dex_meta, so_meta
             FROM integrity_baselines
             WHERE abi = ?
             ORDER BY updated_at DESC
             LIMIT 1",
        )
        .bind(abi)
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        let Some(row) = row else {
            return Ok(None);
        };
        let version: String = row.try_get("version").map_err(map_sqlx_err)?;
        let sig_vec: Vec<u8> = row.try_get("sig_hash").map_err(map_sqlx_err)?;
        let dex_vec: Vec<u8> = row.try_get("dex_meta").map_err(map_sqlx_err)?;
        let so_vec: Vec<u8> = row.try_get("so_meta").map_err(map_sqlx_err)?;
        let sig_hash: [u8; 32] = sig_vec
            .try_into()
            .map_err(|_| StoreError::Serde("invalid sig_hash length in integrity_baselines".into()))?;
        let dex_meta: [u8; 32] = dex_vec
            .try_into()
            .map_err(|_| StoreError::Serde("invalid dex_meta length in integrity_baselines".into()))?;
        let so_meta: [u8; 32] = so_vec
            .try_into()
            .map_err(|_| StoreError::Serde("invalid so_meta length in integrity_baselines".into()))?;
        Ok(Some((
            version,
            IntegrityBaseline {
                sig_hash,
                dex_meta,
                so_meta,
            },
        )))
    }

    /// Fetch up to `limit` messages for `chat_id` strictly before `before_time` (or latest if `None`),
    /// returned in chronological order `(time ASC, seq ASC)`.
    pub async fn list_messages_paginated(
        &self,
        chat_id: i64,
        before_time: Option<i64>,
        limit: i64,
    ) -> Result<Vec<CachedMessage>, StoreError> {
        let rows = match before_time {
            Some(before) => sqlx::query(
                "SELECT status, payload_json, deleted_remotely_at, edit_count, decrypted_text FROM messages
                 WHERE chat_id = ? AND time < ?
                 ORDER BY time DESC, seq DESC, message_id DESC
                 LIMIT ?",
            )
            .bind(chat_id)
            .bind(before)
            .bind(limit)
            .fetch_all(&self.pool)
            .await
            .map_err(map_sqlx_err)?,
            None => sqlx::query(
                "SELECT status, payload_json, deleted_remotely_at, edit_count, decrypted_text FROM messages
                 WHERE chat_id = ?
                 ORDER BY time DESC, seq DESC, message_id DESC
                 LIMIT ?",
            )
            .bind(chat_id)
            .bind(limit)
            .fetch_all(&self.pool)
            .await
            .map_err(map_sqlx_err)?,
        };

        let mut out = Vec::with_capacity(rows.len());
        for row in rows.into_iter().rev() {
            out.push(decode_message_row(&row)?);
        }
        Ok(out)
    }

    /// Fetch up to `limit` messages for `chat_id` strictly after `after_time`,
    /// returned in chronological order `(time ASC, seq ASC)`.
    pub async fn list_messages_after(
        &self,
        chat_id: i64,
        after_time: i64,
        limit: i64,
    ) -> Result<Vec<CachedMessage>, StoreError> {
        let rows = sqlx::query(
            "SELECT status, payload_json, deleted_remotely_at, edit_count, decrypted_text FROM messages
             WHERE chat_id = ? AND time > ?
             ORDER BY time ASC, seq ASC, message_id ASC
             LIMIT ?",
        )
        .bind(chat_id)
        .bind(after_time)
        .bind(limit)
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            out.push(decode_message_row(&row)?);
        }
        Ok(out)
    }

    pub async fn update_message_reaction_info(
        &self,
        chat_id: i64,
        message_id: i64,
        info: Option<&MessageReactionInfo>,
    ) -> Result<(), StoreError> {
        let Some(row) = sqlx::query(
            "SELECT payload_json FROM messages WHERE chat_id = ? AND message_id = ?",
        )
        .bind(chat_id)
        .bind(message_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx_err)?
        else {
            return Ok(());
        };

        let payload_json: String = row.try_get("payload_json").map_err(map_sqlx_err)?;
        let mut msg: Message =
            serde_json::from_str(&payload_json).map_err(|e| StoreError::Serde(e.to_string()))?;
        msg.reaction_info = info.cloned();
        let updated_json =
            serde_json::to_string(&msg).map_err(|e| StoreError::Serde(e.to_string()))?;
        sqlx::query("UPDATE messages SET payload_json = ? WHERE chat_id = ? AND message_id = ?")
            .bind(updated_json)
            .bind(chat_id)
            .bind(message_id)
            .execute(&self.pool)
            .await
            .map_err(map_sqlx_err)?;
        Ok(())
    }

    pub async fn apply_reactions_changed(
        &self,
        notif: &NotifMsgReactionsChanged,
    ) -> Result<(), StoreError> {
        let Some(row) = sqlx::query(
            "SELECT payload_json FROM messages WHERE chat_id = ? AND message_id = ?",
        )
        .bind(notif.chat_id)
        .bind(notif.message_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx_err)?
        else {
            return Ok(());
        };

        let payload_json: String = row.try_get("payload_json").map_err(map_sqlx_err)?;
        let mut msg: Message =
            serde_json::from_str(&payload_json).map_err(|e| StoreError::Serde(e.to_string()))?;
        let your_reaction = msg
            .reaction_info
            .as_ref()
            .and_then(|r| r.your_reaction.clone());
        msg.reaction_info = Some(MessageReactionInfo {
            counters: notif.counters.clone(),
            total_count: notif.total_count,
            your_reaction,
        });
        let updated_json =
            serde_json::to_string(&msg).map_err(|e| StoreError::Serde(e.to_string()))?;
        sqlx::query("UPDATE messages SET payload_json = ? WHERE chat_id = ? AND message_id = ?")
            .bind(updated_json)
            .bind(notif.chat_id)
            .bind(notif.message_id)
            .execute(&self.pool)
            .await
            .map_err(map_sqlx_err)?;
        Ok(())
    }

    pub async fn save_folders(
        &self,
        folder_sync: i64,
        folders: &[Folder],
        order: &[String],
    ) -> Result<(), StoreError> {
        sqlx::query("DELETE FROM folders")
            .execute(&self.pool)
            .await
            .map_err(map_sqlx_err)?;

        for (idx, folder) in folders.iter().enumerate() {
            let json =
                serde_json::to_string(folder).map_err(|e| StoreError::Serde(e.to_string()))?;
            sqlx::query(
                "INSERT INTO folders (folder_id, position, payload_json) VALUES (?, ?, ?)",
            )
            .bind(&folder.id)
            .bind(idx as i64)
            .bind(json)
            .execute(&self.pool)
            .await
            .map_err(map_sqlx_err)?;
        }

        self.set_sync_marker("folder_sync", &folder_sync.to_string())
            .await?;
        let order_json =
            serde_json::to_string(order).map_err(|e| StoreError::Serde(e.to_string()))?;
        self.set_sync_marker("folders_order", &order_json).await?;
        Ok(())
    }

    pub async fn set_sync_marker(&self, key: &str, value: &str) -> Result<(), StoreError> {
        sqlx::query(
            "INSERT INTO sync_markers (key, value) VALUES (?, ?)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        )
        .bind(key)
        .bind(value)
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;
        Ok(())
    }

    pub async fn get_sync_marker(&self, key: &str) -> Result<Option<String>, StoreError> {
        let row = sqlx::query("SELECT value FROM sync_markers WHERE key = ?")
            .bind(key)
            .fetch_optional(&self.pool)
            .await
            .map_err(map_sqlx_err)?;
        Ok(row.and_then(|r| r.try_get("value").ok()))
    }

    /// Hydrate an in-memory `ClientCache` from persisted SQLite tables on startup.
    pub async fn hydrate_cache(
        &self,
        cache: &mut ClientCache,
        per_chat_messages: i64,
    ) -> Result<(), StoreError> {
        let chat_rows = sqlx::query("SELECT payload_json FROM chats")
            .fetch_all(&self.pool)
            .await
            .map_err(map_sqlx_err)?;
        for row in chat_rows {
            let raw: String = row.try_get("payload_json").map_err(map_sqlx_err)?;
            let chat: Chat =
                serde_json::from_str(&raw).map_err(|e| StoreError::Serde(e.to_string()))?;
            let chat_id = chat.id;
            cache.upsert_chat(chat);
            if per_chat_messages > 0 {
                let msgs = self
                    .list_messages_paginated(chat_id, None, per_chat_messages)
                    .await?;
                if !msgs.is_empty() {
                    cache.messages.insert(chat_id, msgs);
                }
            }
        }

        let contact_rows = sqlx::query("SELECT payload_json FROM contacts")
            .fetch_all(&self.pool)
            .await
            .map_err(map_sqlx_err)?;
        for row in contact_rows {
            let raw: String = row.try_get("payload_json").map_err(map_sqlx_err)?;
            let contact: Contact =
                serde_json::from_str(&raw).map_err(|e| StoreError::Serde(e.to_string()))?;
            cache.contacts.insert(contact.id, contact);
        }

        let folder_rows =
            sqlx::query("SELECT payload_json FROM folders ORDER BY position ASC")
                .fetch_all(&self.pool)
                .await
                .map_err(map_sqlx_err)?;
        let mut folders = Vec::with_capacity(folder_rows.len());
        for row in folder_rows {
            let raw: String = row.try_get("payload_json").map_err(map_sqlx_err)?;
            let folder: Folder =
                serde_json::from_str(&raw).map_err(|e| StoreError::Serde(e.to_string()))?;
            folders.push(folder);
        }
        cache.folders = folders;
        if let Some(sync_str) = self.get_sync_marker("folder_sync").await? {
            if let Ok(sync) = sync_str.parse::<i64>() {
                cache.folder_sync = sync;
            }
        }
        if let Some(order_str) = self.get_sync_marker("folders_order").await? {
            if let Ok(order) = serde_json::from_str::<Vec<String>>(&order_str) {
                cache.folders_order = order;
            }
        }
        if let Some(my_id_str) = self.get_sync_marker("my_id").await? {
            if let Ok(my_id) = my_id_str.parse::<i64>() {
                cache.my_id = my_id;
                if let Some(me) = cache.contacts.get(&my_id) {
                    cache.my_name = me.display_name();
                }
            }
        }

        Ok(())
    }

    /// Persist a full `ClientCache` snapshot into SQLite.
    pub async fn persist_cache(&self, cache: &ClientCache) -> Result<(), StoreError> {
        if cache.my_id != 0 {
            self.set_sync_marker("my_id", &cache.my_id.to_string())
                .await?;
        }
        for chat in cache.chats.values() {
            self.upsert_chat(chat).await?;
        }
        for contact in cache.contacts.values() {
            self.upsert_contact(contact).await?;
        }
        for (&chat_id, list) in &cache.messages {
            for cm in list {
                self.upsert_message(chat_id, cm).await?;
            }
        }
        if !cache.folders.is_empty() || cache.folder_sync != 0 {
            self.save_folders(cache.folder_sync, &cache.folders, &cache.folders_order)
                .await?;
        }
        Ok(())
    }

    // -----------------------------------------------------------------------
    // Outbox queue for deferred / retryable message delivery
    // -----------------------------------------------------------------------

    pub async fn enqueue_outbox(
        &self,
        chat_id: i64,
        cid: i64,
        request: &MsgSendRequest,
        now_ms: i64,
    ) -> Result<i64, StoreError> {
        let json = serde_json::to_string(request).map_err(|e| StoreError::Serde(e.to_string()))?;
        let res = sqlx::query(
            "INSERT INTO outbox_queue (chat_id, cid, payload_json, attempts, next_retry_at, created_at)
             VALUES (?, ?, ?, 0, ?, ?)",
        )
        .bind(chat_id)
        .bind(cid)
        .bind(json)
        .bind(now_ms)
        .bind(now_ms)
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;
        Ok(res.last_insert_rowid())
    }

    pub async fn due_outbox(
        &self,
        now_ms: i64,
        limit: i64,
    ) -> Result<Vec<OutboxItem>, StoreError> {
        let rows = sqlx::query(
            "SELECT id, chat_id, cid, payload_json, attempts, next_retry_at, last_error, created_at
             FROM outbox_queue
             WHERE next_retry_at <= ?
             ORDER BY next_retry_at ASC, id ASC
             LIMIT ?",
        )
        .bind(now_ms)
        .bind(limit)
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        let mut items = Vec::with_capacity(rows.len());
        for row in rows {
            let payload_json: String = row.try_get("payload_json").map_err(map_sqlx_err)?;
            let request: MsgSendRequest = serde_json::from_str(&payload_json)
                .map_err(|e| StoreError::Serde(e.to_string()))?;
            items.push(OutboxItem {
                id: row.try_get("id").map_err(map_sqlx_err)?,
                chat_id: row.try_get("chat_id").map_err(map_sqlx_err)?,
                cid: row.try_get("cid").map_err(map_sqlx_err)?,
                request,
                attempts: row.try_get("attempts").map_err(map_sqlx_err)?,
                next_retry_at: row.try_get("next_retry_at").map_err(map_sqlx_err)?,
                last_error: row.try_get("last_error").map_err(map_sqlx_err)?,
                created_at: row.try_get("created_at").map_err(map_sqlx_err)?,
            });
        }
        Ok(items)
    }

    pub async fn mark_outbox_sent(&self, id: i64) -> Result<(), StoreError> {
        sqlx::query("DELETE FROM outbox_queue WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await
            .map_err(map_sqlx_err)?;
        Ok(())
    }

    pub async fn mark_outbox_retry(
        &self,
        id: i64,
        attempts: i32,
        next_retry_at: i64,
        last_error: &str,
    ) -> Result<(), StoreError> {
        sqlx::query(
            "UPDATE outbox_queue SET attempts = ?, next_retry_at = ?, last_error = ? WHERE id = ?",
        )
        .bind(attempts)
        .bind(next_retry_at)
        .bind(last_error)
        .bind(id)
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;
        Ok(())
    }

    // -----------------------------------------------------------------------
    // E2EE key storage helpers
    // -----------------------------------------------------------------------

    pub async fn save_e2ee_identity(
        &self,
        private_key: &[u8],
        public_key: &[u8],
        created_at: i64,
    ) -> Result<(), StoreError> {
        sqlx::query(
            "INSERT INTO e2ee_identity (id, private_key, public_key, created_at)
             VALUES (1, ?, ?, ?)
             ON CONFLICT(id) DO UPDATE SET
                private_key = excluded.private_key,
                public_key = excluded.public_key",
        )
        .bind(private_key)
        .bind(public_key)
        .bind(created_at)
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;
        Ok(())
    }

    pub async fn load_e2ee_identity(&self) -> Result<Option<(Vec<u8>, Vec<u8>)>, StoreError> {
        let row = sqlx::query("SELECT private_key, public_key FROM e2ee_identity WHERE id = 1")
            .fetch_optional(&self.pool)
            .await
            .map_err(map_sqlx_err)?;
        let Some(row) = row else {
            return Ok(None);
        };
        let priv_bytes: Vec<u8> = row.try_get("private_key").map_err(map_sqlx_err)?;
        let pub_bytes: Vec<u8> = row.try_get("public_key").map_err(map_sqlx_err)?;
        Ok(Some((priv_bytes, pub_bytes)))
    }

    pub async fn save_e2ee_peer_key(
        &self,
        peer_id: i64,
        public_key: &[u8],
        shared_secret: Option<&[u8]>,
        updated_at: i64,
    ) -> Result<(), StoreError> {
        sqlx::query(
            "INSERT INTO e2ee_keys (peer_id, public_key, shared_secret, updated_at)
             VALUES (?, ?, ?, ?)
             ON CONFLICT(peer_id) DO UPDATE SET
                public_key = excluded.public_key,
                shared_secret = excluded.shared_secret,
                updated_at = excluded.updated_at",
        )
        .bind(peer_id)
        .bind(public_key)
        .bind(shared_secret)
        .bind(updated_at)
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;
        Ok(())
    }

    pub async fn load_e2ee_peer_key(
        &self,
        peer_id: i64,
    ) -> Result<Option<(Vec<u8>, Option<Vec<u8>>)>, StoreError> {
        let row = sqlx::query("SELECT public_key, shared_secret FROM e2ee_keys WHERE peer_id = ?")
            .bind(peer_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(map_sqlx_err)?;
        let Some(row) = row else {
            return Ok(None);
        };
        let pub_bytes: Vec<u8> = row.try_get("public_key").map_err(map_sqlx_err)?;
        let shared: Option<Vec<u8>> = row.try_get("shared_secret").map_err(map_sqlx_err)?;
        Ok(Some((pub_bytes, shared)))
    }
}

impl SessionStore for SqliteStore {
    fn load(&self) -> Result<Option<SessionRecord>, StoreError> {
        Ok(self.cached_session.read().unwrap().clone())
    }

    fn save(&self, record: &SessionRecord) -> Result<(), StoreError> {
        *self.cached_session.write().unwrap() = Some(record.clone());
        match Handle::try_current() {
            Ok(handle) => match handle.runtime_flavor() {
                RuntimeFlavor::MultiThread => {
                    tokio::task::block_in_place(|| handle.block_on(self.save_session_async(record)))
                }
                RuntimeFlavor::CurrentThread => {
                    let store = self.clone();
                    let rec = record.clone();
                    handle.spawn(async move {
                        let _ = store.save_session_async(&rec).await;
                    });
                    Ok(())
                }
                _ => {
                    let store = self.clone();
                    let rec = record.clone();
                    handle.spawn(async move {
                        let _ = store.save_session_async(&rec).await;
                    });
                    Ok(())
                }
            },
            Err(_) => {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|e| StoreError::Io(e.to_string()))?;
                rt.block_on(self.save_session_async(record))
            }
        }
    }
}

fn sanitize_fts_query(raw: &str) -> String {
    raw.split_whitespace()
        .filter_map(|tok| {
            let cleaned: String = tok
                .chars()
                .filter(|c| !matches!(c, '"' | '\'' | '*' | '(' | ')' | ':' | '^' | '-'))
                .collect();
            if cleaned.is_empty() {
                None
            } else {
                Some(format!("\"{cleaned}\"*"))
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn decode_message_row(row: &sqlx::sqlite::SqliteRow) -> Result<CachedMessage, StoreError> {
    let status_str: String = row.try_get("status").map_err(map_sqlx_err)?;
    let payload_json: String = row.try_get("payload_json").map_err(map_sqlx_err)?;
    let deleted_remotely_at: Option<i64> = row
        .try_get("deleted_remotely_at")
        .map_err(map_sqlx_err)?;
    let edit_count: i32 = row.try_get("edit_count").map_err(map_sqlx_err)?;
    let decrypted_text: Option<String> = row.try_get("decrypted_text").map_err(map_sqlx_err)?;
    let msg = serde_json::from_str(&payload_json).map_err(|e| StoreError::Serde(e.to_string()))?;
    let status = if status_str == "pending" {
        SendStatus::Pending
    } else if let Some(reason) = status_str.strip_prefix("failed:") {
        SendStatus::Failed(reason.to_owned())
    } else {
        SendStatus::Sent
    };
    Ok(CachedMessage {
        msg,
        status,
        deleted_remotely_at,
        edit_count,
        decrypted_text,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use max_proto::payload::Message;

    #[tokio::test]
    async fn outbox_survives_reopen_and_repeated_migration() {
        let path = std::env::temp_dir().join(format!("max-reopen-{}-{}.sqlite",
            std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        let store = SqliteStore::open(&path).await.unwrap();
        let req = MsgSendRequest::text(500, None, 777, "offline".into(), None);
        let id = store.enqueue_outbox(500, 777, &req, 100).await.unwrap();
        store.mark_outbox_retry(id, 1, 200, "offline").await.unwrap();
        store.pool().close().await;
        let reopened = SqliteStore::open(&path).await.unwrap();
        reopened.migrate().await.unwrap();
        assert!(reopened.due_outbox(199, 10).await.unwrap().is_empty());
        let items = reopened.due_outbox(200, 10).await.unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!((items[0].id, items[0].cid, items[0].attempts), (id, 777, 1));
        reopened.pool().close().await;
        drop(reopened);
        drop(store);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn sqlite_store_session_cache_hydration_pagination_and_outbox() {
        let store = SqliteStore::open_in_memory().await.unwrap();
        assert!(store.load().unwrap().is_none());

        let mut rec = SessionRecord::new_random(1_700_000_000_000);
        rec.login_token = Some("sqlite_tok_123".into());
        store.save_session_async(&rec).await.unwrap();

        let loaded = store.load_session_async().await.unwrap().unwrap();
        assert_eq!(loaded, rec);
        assert_eq!(store.load().unwrap(), Some(rec));

        // Chats & paginated messages
        let chat = Chat {
            id: 500,
            chat_type: "DIALOG".into(),
            title: Some("Тест".into()),
            last_event_time: 3000,
            ..Default::default()
        };
        store.upsert_chat(&chat).await.unwrap();

        for i in 1..=5i64 {
            let cm = CachedMessage::sent(Message {
                id: i,
                time: i * 1000,
                sender: 10,
                text: format!("msg {i}"),
                ..Default::default()
            });
            store.upsert_message(500, &cm).await.unwrap();
        }

        let page1 = store.list_messages_paginated(500, None, 2).await.unwrap();
        assert_eq!(page1.len(), 2);
        assert_eq!(page1[0].msg.id, 4);
        assert_eq!(page1[1].msg.id, 5);

        let page2 = store.list_messages_paginated(500, Some(4000), 2).await.unwrap();
        assert_eq!(page2.len(), 2);
        assert_eq!(page2[0].msg.id, 2);
        assert_eq!(page2[1].msg.id, 3);

        // Folders + hydration
        let folders = vec![Folder {
            id: "f1".into(),
            title: "Работа".into(),
            ..Default::default()
        }];
        store
            .save_folders(42, &folders, &["f1".into()])
            .await
            .unwrap();

        let mut cache = ClientCache::new();
        store.hydrate_cache(&mut cache, 10).await.unwrap();
        assert_eq!(cache.chats.get(&500).unwrap().title.as_deref(), Some("Тест"));
        assert_eq!(cache.messages.get(&500).unwrap().len(), 5);
        assert_eq!(cache.folder_sync, 42);
        assert_eq!(cache.folders.len(), 1);

        // Outbox queue retry & completion
        let req = MsgSendRequest::text(500, None, 777, "offline msg".into(), None);
        let row_id = store.enqueue_outbox(500, 777, &req, 10_000).await.unwrap();
        let due = store.due_outbox(10_000, 10).await.unwrap();
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].id, row_id);
        assert_eq!(due[0].request.message.text.as_deref(), Some("offline msg"));

        store
            .mark_outbox_retry(row_id, 1, 20_000, "disconnected")
            .await
            .unwrap();
        assert!(store.due_outbox(15_000, 10).await.unwrap().is_empty());
        assert_eq!(store.due_outbox(20_000, 10).await.unwrap().len(), 1);

        store.mark_outbox_sent(row_id).await.unwrap();
        assert!(store.due_outbox(30_000, 10).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn sqlite_v2_antidelete_edit_history_fts5_and_integrity() {
        let store = SqliteStore::open_in_memory().await.unwrap();
        // Calling migrate() twice must be idempotent.
        store.migrate().await.unwrap();

        let original = CachedMessage::sent(Message {
            id: 101,
            time: 10_000,
            sender: 42,
            text: "Привет мир старый".into(),
            ..Default::default()
        });
        store.upsert_message(700, &original).await.unwrap();

        // Edit message
        let edited = CachedMessage::sent(Message {
            id: 101,
            time: 10_000,
            update_time: Some(12_000),
            sender: 42,
            text: "Привет мир обновлённый".into(),
            status: Some("EDITED".into()),
            ..Default::default()
        });
        store.upsert_message(700, &edited).await.unwrap();

        let history = store.get_edit_history(700, 101).await.unwrap();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].old_text, "Привет мир старый");
        assert_eq!(history[0].new_text, "Привет мир обновлённый");
        assert_eq!(history[0].edited_at, 12_000);

        // Anti-Delete
        store
            .mark_messages_deleted_remotely(700, &[101], 15_000)
            .await
            .unwrap();
        let loaded = store.list_messages_paginated(700, None, 10).await.unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].edit_count, 1);
        assert_eq!(loaded[0].deleted_remotely_at, Some(15_000));

        // FTS5 search including Cyrillic + syntax characters + deleted messages
        let hits = store
            .search_messages_fts("обновл", Some(700), 10)
            .await
            .unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].message_id, 101);
        assert_eq!(hits[0].deleted_remotely_at, Some(15_000));

        // Malformed FTS5 chars must not error
        let safe = store
            .search_messages_fts("\"unclosed (paren):*", None, 10)
            .await
            .unwrap();
        assert!(safe.is_empty());

        // Decrypted E2EE text updates search index
        store
            .save_decrypted_text(700, 101, "секретный ключ")
            .await
            .unwrap();
        let dec_hits = store.search_messages_fts("секрет", None, 10).await.unwrap();
        assert_eq!(dec_hits.len(), 1);
        assert_eq!(dec_hits[0].text, "секретный ключ");

        // Integrity baseline persistence
        let baseline = IntegrityBaseline {
            sig_hash: [0xAA; 32],
            dex_meta: [0xBB; 32],
            so_meta: [0xCC; 32],
        };
        store
            .save_integrity_baseline("26.45.0", "arm64-v8a", &baseline)
            .await
            .unwrap();
        let loaded_bl = store
            .load_latest_integrity_baseline("arm64-v8a")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(loaded_bl.0, "26.45.0");
        assert_eq!(loaded_bl.1, baseline);
    }

    #[tokio::test]
    async fn sqlite_persists_reactions_and_pages_after_time() {
        use max_proto::payload::{Reaction, ReactionCounter};

        let store = SqliteStore::open_in_memory().await.unwrap();
        for i in 1..=5_i64 {
            let msg = CachedMessage::sent(Message {
                id: i,
                time: i * 1_000,
                sender: 10,
                text: format!("msg {i}"),
                ..Default::default()
            });
            store.upsert_message(900, &msg).await.unwrap();
        }

        let info = MessageReactionInfo {
            counters: vec![ReactionCounter {
                reaction: Reaction::emoji("❤️"),
                count: 2,
            }],
            total_count: 2,
            your_reaction: Some(Reaction::emoji("❤️")),
        };
        store
            .update_message_reaction_info(900, 3, Some(&info))
            .await
            .unwrap();

        let notif = NotifMsgReactionsChanged {
            chat_id: 900,
            post_id: None,
            message_id: 3,
            total_count: 3,
            counters: vec![ReactionCounter {
                reaction: Reaction::emoji("❤️"),
                count: 3,
            }],
        };
        store.apply_reactions_changed(&notif).await.unwrap();

        let after = store.list_messages_after(900, 2_000, 2).await.unwrap();
        assert_eq!(after.len(), 2);
        assert_eq!(after[0].msg.id, 3);
        assert_eq!(after[1].msg.id, 4);
        let rx = after[0].msg.reaction_info.as_ref().unwrap();
        assert_eq!(rx.total_count, 3);
        assert_eq!(rx.your_reaction.as_ref().unwrap().id, "❤️");
    }
}
