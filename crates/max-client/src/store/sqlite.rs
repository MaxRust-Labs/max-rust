use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use max_core::{Clock, IntegrityBaseline, SessionRecord, SessionStore, StoreError, SystemClock};
use max_proto::payload::{
    CallHistoryEntry, Chat, Contact, Folder, Message, MessageReactionInfo, MsgSendRequest,
    NotifMsgReactionsChanged,
};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::{Connection, Row, SqliteConnection, SqlitePool};
use tokio::runtime::{Handle, RuntimeFlavor};

use crate::cache::{is_terminal_call_state, CachedMessage, ClientCache, SendStatus};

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MessageCursor {
    pub time: i64,
    pub seq: i64,
    pub message_id: i64,
    pub cid: Option<i64>,
}

impl MessageCursor {
    pub fn from_message(msg: &Message) -> Self {
        Self {
            time: msg.time,
            seq: msg.id.max(0),
            message_id: msg.id,
            cid: msg.cid,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutboxStatus {
    Pending,
    Sending,
    Uncertain,
    Failed,
}

impl OutboxStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Sending => "sending",
            Self::Uncertain => "uncertain",
            Self::Failed => "failed",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s {
            "sending" => Self::Sending,
            "uncertain" => Self::Uncertain,
            "failed" => Self::Failed,
            _ => Self::Pending,
        }
    }
}

#[derive(Debug, Clone)]
pub struct OutboxItem {
    pub id: i64,
    pub chat_id: i64,
    pub cid: i64,
    pub request: MsgSendRequest,
    pub status: OutboxStatus,
    pub account_id: i64,
    pub session_epoch: u64,
    pub attempts: i32,
    pub next_retry_at: i64,
    pub last_error: Option<String>,
    pub created_at: i64,
}

/// Asynchronous SQLite store (`sqlx`) for sessions, local cache, sync markers, E2EE keys, and outbox queue.
#[derive(Debug, Clone)]
pub struct SqliteStore {
    pool: SqlitePool,
    db_path: Option<PathBuf>,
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
            .busy_timeout(Duration::from_secs(5))
            .journal_mode(SqliteJournalMode::Wal);
        let pool = SqlitePoolOptions::new()
            .max_connections(5)
            .connect_with(opts)
            .await
            .map_err(map_sqlx_err)?;
        Self::from_pool_init(pool, Some(path_ref.to_path_buf())).await
    }

    pub async fn open_in_memory() -> Result<Self, StoreError> {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .map_err(map_sqlx_err)?;
        Self::from_pool_init(pool, None).await
    }

    async fn from_pool_init(
        pool: SqlitePool,
        db_path: Option<PathBuf>,
    ) -> Result<Self, StoreError> {
        let store = Self {
            pool,
            db_path,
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

        // Idempotent v3 migration: outbox status, account/session isolation, and cid indexes.
        let outbox_cols: HashSet<String> = sqlx::query("PRAGMA table_info(outbox_queue)")
            .fetch_all(&self.pool)
            .await
            .map_err(map_sqlx_err)?
            .into_iter()
            .filter_map(|r| r.try_get::<String, _>("name").ok())
            .collect();
        for (col_name, ddl) in [
            (
                "status",
                "ALTER TABLE outbox_queue ADD COLUMN status TEXT NOT NULL DEFAULT 'pending'",
            ),
            (
                "account_id",
                "ALTER TABLE outbox_queue ADD COLUMN account_id INTEGER NOT NULL DEFAULT 0",
            ),
            (
                "session_epoch",
                "ALTER TABLE outbox_queue ADD COLUMN session_epoch INTEGER NOT NULL DEFAULT 0",
            ),
        ] {
            if !outbox_cols.contains(col_name) {
                sqlx::query(ddl)
                    .execute(&self.pool)
                    .await
                    .map_err(map_sqlx_err)?;
            }
        }
        for sql in [
            "CREATE INDEX IF NOT EXISTS idx_messages_chat_cid ON messages (chat_id, cid)",
            "CREATE INDEX IF NOT EXISTS idx_messages_chat_keyset ON messages (chat_id, time, seq, message_id, cid)",
            "CREATE INDEX IF NOT EXISTS idx_outbox_chat_cid ON outbox_queue (chat_id, cid)",
            "CREATE TABLE IF NOT EXISTS message_ranges (
                chat_id INTEGER NOT NULL,
                start_time INTEGER NOT NULL,
                end_time INTEGER NOT NULL,
                PRIMARY KEY (chat_id, start_time, end_time)
            )",
        ] {
            sqlx::query(sql)
                .execute(&self.pool)
                .await
                .map_err(map_sqlx_err)?;
        }
        sqlx::query("INSERT OR IGNORE INTO schema_migrations (version, applied_at) VALUES (3, ?)")
            .bind(now)
            .execute(&self.pool)
            .await
            .map_err(map_sqlx_err)?;

        // Idempotent v4 migration: delete tombstones for SDK-04 anti-resurrection guarantees.
        sqlx::query(
            "CREATE TABLE IF NOT EXISTS deleted_messages (
                chat_id INTEGER NOT NULL,
                message_id INTEGER NOT NULL,
                deleted_at INTEGER NOT NULL,
                PRIMARY KEY (chat_id, message_id)
            )",
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;
        sqlx::query("INSERT OR IGNORE INTO schema_migrations (version, applied_at) VALUES (4, ?)")
            .bind(now)
            .execute(&self.pool)
            .await
            .map_err(map_sqlx_err)?;

        // Idempotent v5 migration: persistent call history deduplication by conversation_id.
        sqlx::query(
            "CREATE TABLE IF NOT EXISTS call_history (
                conversation_id TEXT PRIMARY KEY,
                chat_id INTEGER,
                caller_id INTEGER,
                is_video INTEGER NOT NULL DEFAULT 0,
                time INTEGER NOT NULL DEFAULT 0,
                duration INTEGER NOT NULL DEFAULT 0,
                state TEXT,
                updated_at INTEGER NOT NULL
            )",
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;
        sqlx::query(
            "CREATE INDEX IF NOT EXISTS idx_call_history_time
                ON call_history (time DESC, conversation_id ASC)",
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;
        // Covering lookup index for `ORDER BY id DESC LIMIT 1` in `upsert_message`
        // (avoids O(N) temp B-tree sort per edit).
        sqlx::query(
            "CREATE INDEX IF NOT EXISTS idx_edit_history_msg_id
                ON message_edit_history (chat_id, message_id, id DESC)",
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;
        sqlx::query("INSERT OR IGNORE INTO schema_migrations (version, applied_at) VALUES (5, ?)")
            .bind(now)
            .execute(&self.pool)
            .await
            .map_err(map_sqlx_err)?;

        // Idempotent v6 migration: persistent deleted message ranges for NOTIF_MSG_DELETE_RANGE (140).
        sqlx::query(
            "CREATE TABLE IF NOT EXISTS deleted_message_ranges (
                chat_id INTEGER NOT NULL,
                post_id INTEGER NOT NULL DEFAULT 0,
                start_time INTEGER NOT NULL,
                end_time INTEGER NOT NULL,
                deleted_at INTEGER NOT NULL,
                preserve INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (chat_id, post_id, start_time, end_time)
            )",
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;
        sqlx::query("INSERT OR IGNORE INTO schema_migrations (version, applied_at) VALUES (6, ?)")
            .bind(now)
            .execute(&self.pool)
            .await
            .map_err(map_sqlx_err)?;

        // Idempotent v7 migration: persistent multi-pin state per chat (`240`/`242`/`243`).
        sqlx::query(
            "CREATE TABLE IF NOT EXISTS pinned_message_states (
                chat_id INTEGER PRIMARY KEY,
                payload_json TEXT NOT NULL,
                updated_at INTEGER NOT NULL
            )",
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;
        sqlx::query("INSERT OR IGNORE INTO schema_migrations (version, applied_at) VALUES (7, ?)")
            .bind(now)
            .execute(&self.pool)
            .await
            .map_err(map_sqlx_err)?;

        Ok(())
    }

    /// Idempotently persist call history entries keyed by `conversation_id`.
    /// Preserves the earliest positive `time`, the maximum `duration`, and never overwrites
    /// a terminal `state` with a non-terminal one.
    pub async fn upsert_call_history(
        &self,
        entries: &[CallHistoryEntry],
    ) -> Result<(), StoreError> {
        if entries.is_empty() {
            return Ok(());
        }
        let now = SystemClock.now_millis();
        let mut tx = self.pool.begin().await.map_err(map_sqlx_err)?;
        for entry in entries {
            if entry.conversation_id.trim().is_empty() {
                continue;
            }
            let existing = sqlx::query(
                "SELECT chat_id, caller_id, is_video, time, duration, state
                 FROM call_history WHERE conversation_id = ?",
            )
            .bind(&entry.conversation_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_sqlx_err)?;

            let (chat_id, caller_id, is_video, time, duration, state) = match existing {
                Some(row) => {
                    let old_chat: Option<i64> = row.try_get("chat_id").map_err(map_sqlx_err)?;
                    let old_caller: Option<i64> = row.try_get("caller_id").map_err(map_sqlx_err)?;
                    let old_video: i64 = row.try_get("is_video").map_err(map_sqlx_err)?;
                    let old_time: i64 = row.try_get("time").map_err(map_sqlx_err)?;
                    let old_duration: i64 = row.try_get("duration").map_err(map_sqlx_err)?;
                    let old_state: Option<String> = row.try_get("state").map_err(map_sqlx_err)?;

                    let merged_time = match (old_time > 0, entry.time > 0) {
                        (true, true) => old_time.min(entry.time),
                        (false, true) => entry.time,
                        _ => old_time,
                    };
                    let old_term = is_terminal_call_state(old_state.as_deref());
                    let new_term = is_terminal_call_state(entry.state.as_deref());
                    let merged_state = if old_term && !new_term {
                        old_state
                    } else {
                        entry.state.clone().or(old_state)
                    };
                    (
                        entry.chat_id.or(old_chat),
                        entry.caller_id.or(old_caller),
                        (old_video != 0) || entry.is_video,
                        merged_time,
                        old_duration.max(entry.duration),
                        merged_state,
                    )
                }
                None => (
                    entry.chat_id,
                    entry.caller_id,
                    entry.is_video,
                    entry.time,
                    entry.duration,
                    entry.state.clone(),
                ),
            };

            sqlx::query(
                "INSERT INTO call_history (conversation_id, chat_id, caller_id, is_video, time, duration, state, updated_at)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?)
                 ON CONFLICT(conversation_id) DO UPDATE SET
                     chat_id = excluded.chat_id,
                     caller_id = excluded.caller_id,
                     is_video = excluded.is_video,
                     time = excluded.time,
                     duration = excluded.duration,
                     state = excluded.state,
                     updated_at = excluded.updated_at",
            )
            .bind(&entry.conversation_id)
            .bind(chat_id)
            .bind(caller_id)
            .bind(i64::from(is_video))
            .bind(time)
            .bind(duration)
            .bind(state)
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(map_sqlx_err)?;
        }
        tx.commit().await.map_err(map_sqlx_err)?;
        Ok(())
    }

    /// List deduplicated call history ordered newest-first.
    pub async fn list_call_history(
        &self,
        chat_id: Option<i64>,
        limit: i64,
    ) -> Result<Vec<CallHistoryEntry>, StoreError> {
        let rows = match chat_id {
            Some(cid) => sqlx::query(
                "SELECT conversation_id, chat_id, caller_id, is_video, time, duration, state
                 FROM call_history WHERE chat_id = ?
                 ORDER BY time DESC, conversation_id ASC LIMIT ?",
            )
            .bind(cid)
            .bind(limit)
            .fetch_all(&self.pool)
            .await
            .map_err(map_sqlx_err)?,
            None => sqlx::query(
                "SELECT conversation_id, chat_id, caller_id, is_video, time, duration, state
                 FROM call_history
                 ORDER BY time DESC, conversation_id ASC LIMIT ?",
            )
            .bind(limit)
            .fetch_all(&self.pool)
            .await
            .map_err(map_sqlx_err)?,
        };

        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let is_video_i64: i64 = row.try_get("is_video").map_err(map_sqlx_err)?;
            out.push(CallHistoryEntry {
                conversation_id: row.try_get("conversation_id").map_err(map_sqlx_err)?,
                chat_id: row.try_get("chat_id").map_err(map_sqlx_err)?,
                caller_id: row.try_get("caller_id").map_err(map_sqlx_err)?,
                is_video: is_video_i64 != 0,
                time: row.try_get("time").map_err(map_sqlx_err)?,
                duration: row.try_get("duration").map_err(map_sqlx_err)?,
                state: row.try_get("state").map_err(map_sqlx_err)?,
            });
        }
        Ok(out)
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
        let json = serde_json::to_string(record).map_err(|e| StoreError::Serde(e.to_string()))?;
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
        *self.cached_session.write().unwrap() = Some(record.clone());
        Ok(())
    }

    pub async fn upsert_chat(&self, chat: &Chat) -> Result<(), StoreError> {
        let left_key = format!("left_chat:{}", chat.id);
        let is_left = sqlx::query("SELECT 1 FROM sync_markers WHERE key = ? LIMIT 1")
            .bind(&left_key)
            .fetch_optional(&self.pool)
            .await
            .map_err(map_sqlx_err)?
            .is_some();
        if is_left {
            return Ok(());
        }
        let mut sanitized = chat.clone();
        if let Some(last_id) = sanitized
            .last_message
            .as_ref()
            .map(|m| m.id)
            .filter(|&id| id != 0)
        {
            if self.is_message_deleted_tombstone(chat.id, last_id).await? {
                sanitized.last_message = self.latest_message_in_db(chat.id).await?;
            }
        }
        if let Some(pinned_id) = sanitized
            .pinned_message
            .as_ref()
            .map(|m| m.id)
            .filter(|&id| id != 0)
        {
            if self
                .is_message_deleted_tombstone(chat.id, pinned_id)
                .await?
            {
                sanitized.pinned_message = None;
            }
        }
        let json =
            serde_json::to_string(&sanitized).map_err(|e| StoreError::Serde(e.to_string()))?;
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
        .bind(sanitized.id)
        .bind(&sanitized.chat_type)
        .bind(&sanitized.title)
        .bind(sanitized.last_event_time)
        .bind(sanitized.modified)
        .bind(json)
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;
        Ok(())
    }

    async fn latest_message_in_db(&self, chat_id: i64) -> Result<Option<Message>, StoreError> {
        let row = sqlx::query(
            "SELECT payload_json FROM messages
             WHERE chat_id = ?
             ORDER BY time DESC, seq DESC, message_id DESC
             LIMIT 1",
        )
        .bind(chat_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx_err)?;
        match row {
            Some(r) => {
                let raw: String = r.try_get("payload_json").map_err(map_sqlx_err)?;
                let msg: Message =
                    serde_json::from_str(&raw).map_err(|e| StoreError::Serde(e.to_string()))?;
                Ok(Some(msg))
            }
            None => Ok(None),
        }
    }

    pub async fn upsert_chats(&self, chats: &[Chat]) -> Result<(), StoreError> {
        for chat in chats {
            self.upsert_chat(chat).await?;
        }
        Ok(())
    }

    pub async fn get_chat(&self, chat_id: i64) -> Result<Option<Chat>, StoreError> {
        let row = sqlx::query("SELECT payload_json FROM chats WHERE chat_id = ?")
            .bind(chat_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(map_sqlx_err)?;
        match row {
            Some(r) => {
                let json: String = r.try_get("payload_json").map_err(map_sqlx_err)?;
                let chat: Chat =
                    serde_json::from_str(&json).map_err(|e| StoreError::Serde(e.to_string()))?;
                Ok(Some(chat))
            }
            None => Ok(None),
        }
    }

    pub async fn get_chats_by_ids(&self, chat_ids: &[i64]) -> Result<Vec<Chat>, StoreError> {
        let mut out = Vec::with_capacity(chat_ids.len());
        for &cid in chat_ids {
            if let Some(c) = self.get_chat(cid).await? {
                out.push(c);
            }
        }
        Ok(out)
    }

    pub async fn get_folders_by_ids(
        &self,
        folder_ids: &[String],
    ) -> Result<Vec<Folder>, StoreError> {
        let mut out = Vec::with_capacity(folder_ids.len());
        for fid in folder_ids {
            if let Some(row) = sqlx::query("SELECT payload_json FROM folders WHERE folder_id = ?")
                .bind(fid)
                .fetch_optional(&self.pool)
                .await
                .map_err(map_sqlx_err)?
            {
                let json: String = row.try_get("payload_json").map_err(map_sqlx_err)?;
                let folder: Folder =
                    serde_json::from_str(&json).map_err(|e| StoreError::Serde(e.to_string()))?;
                out.push(folder);
            }
        }
        Ok(out)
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

    pub(crate) const DEFAULT_WRITE_BATCH_SIZE: usize = 64;

    pub async fn upsert_message(&self, chat_id: i64, cm: &CachedMessage) -> Result<(), StoreError> {
        let mut tx = self.pool.begin().await.map_err(map_sqlx_err)?;
        self.upsert_message_in_tx(&mut tx, chat_id, cm).await?;
        tx.commit().await.map_err(map_sqlx_err)?;
        Ok(())
    }

    /// Persist a batch of messages for one chat using bounded transactions (`WRITEPERF-03`).
    /// Each chunk commits atomically; retrying the batch after failure is idempotent.
    pub(crate) async fn upsert_messages_batch(
        &self,
        chat_id: i64,
        messages: &[CachedMessage],
        max_batch: usize,
    ) -> Result<(), StoreError> {
        if messages.is_empty() {
            return Ok(());
        }
        let chunk_size = max_batch.clamp(1, 128);
        for chunk in messages.chunks(chunk_size) {
            let mut tx = self.pool.begin().await.map_err(map_sqlx_err)?;
            for cm in chunk {
                self.upsert_message_in_tx(&mut tx, chat_id, cm).await?;
            }
            tx.commit().await.map_err(map_sqlx_err)?;
        }
        Ok(())
    }

    async fn upsert_message_in_tx(
        &self,
        tx: &mut sqlx::SqliteConnection,
        chat_id: i64,
        cm: &CachedMessage,
    ) -> Result<(), StoreError> {
        let mut final_msg = cm.msg.clone();
        let mut final_deleted_at = cm.deleted_remotely_at;
        let mut final_edit_count = cm.edit_count;
        let mut final_decrypted = cm.decrypted_text.clone();
        let mut final_status = encode_send_status(&cm.status);

        if final_msg.id != 0 {
            let tombstoned = sqlx::query(
                "SELECT 1 FROM deleted_messages WHERE chat_id = ? AND message_id = ? LIMIT 1",
            )
            .bind(chat_id)
            .bind(final_msg.id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_sqlx_err)?
            .is_some();
            if tombstoned {
                return Ok(());
            }
            let in_deleted_range = sqlx::query(
                "SELECT 1 FROM deleted_message_ranges
                 WHERE chat_id = ? AND post_id = 0 AND preserve = 0
                   AND ? >= start_time AND ? <= end_time
                 LIMIT 1",
            )
            .bind(chat_id)
            .bind(final_msg.time)
            .bind(final_msg.time)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_sqlx_err)?
            .is_some();
            if in_deleted_range {
                return Ok(());
            }

            if let Some(cid) = final_msg.cid {
                let pending_key = format!("cid:{chat_id}:{cid}");
                if let Some(pending) = sqlx::query(
                    "SELECT payload_json, deleted_remotely_at, edit_count, decrypted_text
                     FROM messages WHERE local_key = ?",
                )
                .bind(&pending_key)
                .fetch_optional(&mut *tx)
                .await
                .map_err(map_sqlx_err)?
                {
                    let p_deleted: Option<i64> = pending
                        .try_get("deleted_remotely_at")
                        .map_err(map_sqlx_err)?;
                    let p_edits: i32 = pending.try_get("edit_count").map_err(map_sqlx_err)?;
                    let p_decrypted: Option<String> =
                        pending.try_get("decrypted_text").map_err(map_sqlx_err)?;
                    final_deleted_at = final_deleted_at.or(p_deleted);
                    final_edit_count = final_edit_count.max(p_edits);
                    final_decrypted = final_decrypted.or(p_decrypted);
                    if final_msg.reaction_info.is_none() {
                        if let Ok(p_json) = pending.try_get::<String, _>("payload_json") {
                            if let Ok(p_msg) = serde_json::from_str::<Message>(&p_json) {
                                final_msg.reaction_info = p_msg.reaction_info;
                            }
                        }
                    }
                }
                sqlx::query("DELETE FROM messages WHERE local_key = ?")
                    .bind(pending_key)
                    .execute(&mut *tx)
                    .await
                    .map_err(map_sqlx_err)?;
            }
        }

        let local_key = if final_msg.id != 0 {
            format!("id:{chat_id}:{}", final_msg.id)
        } else if let Some(cid) = final_msg.cid {
            format!("cid:{chat_id}:{cid}")
        } else {
            format!("tmp:{chat_id}:{}", final_msg.time)
        };
        let seq = final_msg.id.max(0);

        let mut existing_fts_key: Option<(i64, i64, String)> = None;

        if final_msg.id != 0 {
            if let Some(existing) = sqlx::query(
                "SELECT chat_id, message_id, status, payload_json, deleted_remotely_at, edit_count, decrypted_text, search_text
                 FROM messages WHERE local_key = ?",
            )
            .bind(&local_key)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_sqlx_err)?
            {
                let old_chat_id: i64 = existing.try_get("chat_id").map_err(map_sqlx_err)?;
                let old_message_id: i64 = existing.try_get("message_id").map_err(map_sqlx_err)?;
                let old_status: String = existing.try_get("status").map_err(map_sqlx_err)?;
                let old_json: String = existing.try_get("payload_json").map_err(map_sqlx_err)?;
                let old_deleted: Option<i64> = existing
                    .try_get("deleted_remotely_at")
                    .map_err(map_sqlx_err)?;
                let old_edits: i32 = existing.try_get("edit_count").map_err(map_sqlx_err)?;
                let old_decrypted: Option<String> =
                    existing.try_get("decrypted_text").map_err(map_sqlx_err)?;
                let old_search_text: String =
                    existing.try_get("search_text").map_err(map_sqlx_err)?;
                existing_fts_key = Some((old_chat_id, old_message_id, old_search_text));

                final_deleted_at = final_deleted_at.or(old_deleted);
                final_decrypted = final_decrypted.or(old_decrypted);
                final_edit_count = final_edit_count.max(old_edits);

                if let Ok(old_msg) = serde_json::from_str::<Message>(&old_json) {
                    let old_ut = old_msg.update_time.unwrap_or(0);
                    let new_ut = final_msg.update_time.unwrap_or(0);

                    let anti_delete_protected = final_deleted_at.is_some()
                        && !old_msg.text.is_empty()
                        && (final_msg.is_removed()
                            || (final_msg.text.is_empty() && new_ut <= old_ut));
                    let stale_update = old_ut > 0 && new_ut < old_ut;

                    if anti_delete_protected || stale_update {
                        let incoming_reaction = final_msg.reaction_info;
                        let incoming_cid = final_msg.cid;
                        final_msg = old_msg;
                        if final_msg.reaction_info.is_none() {
                            final_msg.reaction_info = incoming_reaction;
                        }
                        if final_msg.cid.is_none() {
                            final_msg.cid = incoming_cid;
                        }
                        final_status = old_status;
                    } else {
                        if final_msg.reaction_info.is_none() {
                            final_msg.reaction_info = old_msg.reaction_info;
                        }
                        if final_msg.cid.is_none() {
                            final_msg.cid = old_msg.cid;
                        }
                        if final_msg.attaches.is_empty()
                            && !old_msg.attaches.is_empty()
                            && !final_msg.is_removed()
                        {
                            final_msg.attaches = old_msg.attaches;
                        }
                        if final_msg.link.is_none()
                            && old_msg.link.is_some()
                            && !final_msg.is_removed()
                        {
                            final_msg.link = old_msg.link;
                        }
                        if old_msg.text != final_msg.text
                            && !old_msg.text.is_empty()
                            && !final_msg.is_removed()
                        {
                            let last_hist = sqlx::query(
                                "SELECT old_text, new_text FROM message_edit_history
                                 WHERE chat_id = ? AND message_id = ?
                                 ORDER BY id DESC LIMIT 1",
                            )
                            .bind(chat_id)
                            .bind(final_msg.id)
                            .fetch_optional(&mut *tx)
                            .await
                            .map_err(map_sqlx_err)?;
                            let duplicate = last_hist
                                .and_then(|r| {
                                    let ot: String = r.try_get("old_text").ok()?;
                                    let nt: String = r.try_get("new_text").ok()?;
                                    Some(ot == old_msg.text && nt == final_msg.text)
                                })
                                .unwrap_or(false);
                            if !duplicate {
                                let edited_at = final_msg
                                    .update_time
                                    .unwrap_or_else(|| SystemClock.now_millis());
                                sqlx::query(
                                    "INSERT INTO message_edit_history (chat_id, message_id, old_text, new_text, edited_at)
                                     VALUES (?, ?, ?, ?, ?)",
                                )
                                .bind(chat_id)
                                .bind(final_msg.id)
                                .bind(&old_msg.text)
                                .bind(&final_msg.text)
                                .bind(edited_at)
                                .execute(&mut *tx)
                                .await
                                .map_err(map_sqlx_err)?;
                                final_edit_count = old_edits.max(cm.edit_count) + 1;
                            }
                        }
                    }
                }
            }
        }

        let payload_json =
            serde_json::to_string(&final_msg).map_err(|e| StoreError::Serde(e.to_string()))?;
        let search_text = final_decrypted
            .as_deref()
            .unwrap_or(&final_msg.text)
            .to_owned();

        let fts_unchanged = existing_fts_key.as_ref().is_some_and(|(oc, om, os)| {
            *oc == chat_id && *om == final_msg.id && os == &search_text
        });

        if fts_unchanged {
            // Omit `search_text` from SET so SQLite skips `AFTER UPDATE OF search_text` (FTSPERF-03).
            sqlx::query(
                "UPDATE messages SET
                    message_id = ?,
                    cid = ?,
                    seq = ?,
                    time = ?,
                    sender = ?,
                    status = ?,
                    payload_json = ?,
                    deleted_remotely_at = COALESCE(?, deleted_remotely_at),
                    edit_count = ?,
                    decrypted_text = COALESCE(?, decrypted_text)
                 WHERE local_key = ?",
            )
            .bind(final_msg.id)
            .bind(final_msg.cid)
            .bind(seq)
            .bind(final_msg.time)
            .bind(final_msg.sender)
            .bind(final_status)
            .bind(payload_json)
            .bind(final_deleted_at)
            .bind(final_edit_count)
            .bind(final_decrypted)
            .bind(local_key)
            .execute(&mut *tx)
            .await
            .map_err(map_sqlx_err)?;
        } else {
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
            .bind(final_msg.id)
            .bind(final_msg.cid)
            .bind(seq)
            .bind(final_msg.time)
            .bind(final_msg.sender)
            .bind(final_status)
            .bind(payload_json)
            .bind(final_deleted_at)
            .bind(final_edit_count)
            .bind(final_decrypted)
            .bind(search_text)
            .execute(&mut *tx)
            .await
            .map_err(map_sqlx_err)?;
        }

        Ok(())
    }

    pub async fn delete_message_range(
        &self,
        chat_id: i64,
        post_id: i64,
        start_time: i64,
        end_time: i64,
        preserve: bool,
        deleted_at_ms: i64,
    ) -> Result<(), StoreError> {
        if end_time < start_time || end_time == 0 {
            return Ok(());
        }
        let mut tx = self.pool.begin().await.map_err(map_sqlx_err)?;
        sqlx::query(
            "INSERT OR REPLACE INTO deleted_message_ranges
                (chat_id, post_id, start_time, end_time, deleted_at, preserve)
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(chat_id)
        .bind(post_id)
        .bind(start_time)
        .bind(end_time)
        .bind(deleted_at_ms)
        .bind(if preserve { 1i64 } else { 0i64 })
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx_err)?;

        if post_id == 0 {
            if preserve {
                sqlx::query(
                    "UPDATE messages
                     SET deleted_remotely_at = COALESCE(deleted_remotely_at, ?)
                     WHERE chat_id = ? AND time >= ? AND time <= ?",
                )
                .bind(deleted_at_ms)
                .bind(chat_id)
                .bind(start_time)
                .bind(end_time)
                .execute(&mut *tx)
                .await
                .map_err(map_sqlx_err)?;
            } else {
                let rows = sqlx::query(
                    "SELECT message_id FROM messages
                     WHERE chat_id = ? AND time >= ? AND time <= ? AND message_id != 0",
                )
                .bind(chat_id)
                .bind(start_time)
                .bind(end_time)
                .fetch_all(&mut *tx)
                .await
                .map_err(map_sqlx_err)?;
                let mut removed_ids = Vec::with_capacity(rows.len());
                for row in rows {
                    let mid: i64 = row.try_get("message_id").map_err(map_sqlx_err)?;
                    removed_ids.push(mid);
                    sqlx::query(
                        "INSERT OR REPLACE INTO deleted_messages (chat_id, message_id, deleted_at)
                         VALUES (?, ?, ?)",
                    )
                    .bind(chat_id)
                    .bind(mid)
                    .bind(deleted_at_ms)
                    .execute(&mut *tx)
                    .await
                    .map_err(map_sqlx_err)?;
                }
                sqlx::query("DELETE FROM messages WHERE chat_id = ? AND time >= ? AND time <= ?")
                    .bind(chat_id)
                    .bind(start_time)
                    .bind(end_time)
                    .execute(&mut *tx)
                    .await
                    .map_err(map_sqlx_err)?;

                if let Some(chat_row) =
                    sqlx::query("SELECT payload_json FROM chats WHERE chat_id = ?")
                        .bind(chat_id)
                        .fetch_optional(&mut *tx)
                        .await
                        .map_err(map_sqlx_err)?
                {
                    let raw: String = chat_row.try_get("payload_json").map_err(map_sqlx_err)?;
                    let mut chat: Chat =
                        serde_json::from_str(&raw).map_err(|e| StoreError::Serde(e.to_string()))?;
                    let deleted_last = chat.last_message.as_ref().is_some_and(|m| {
                        (m.time >= start_time && m.time <= end_time) || removed_ids.contains(&m.id)
                    });
                    let deleted_pinned = chat.pinned_message.as_ref().is_some_and(|m| {
                        (m.time >= start_time && m.time <= end_time) || removed_ids.contains(&m.id)
                    });
                    if deleted_last {
                        let next_row = sqlx::query(
                            "SELECT payload_json FROM messages
                             WHERE chat_id = ?
                             ORDER BY time DESC, seq DESC, message_id DESC
                             LIMIT 1",
                        )
                        .bind(chat_id)
                        .fetch_optional(&mut *tx)
                        .await
                        .map_err(map_sqlx_err)?;
                        chat.last_message = match next_row {
                            Some(r) => {
                                let mraw: String =
                                    r.try_get("payload_json").map_err(map_sqlx_err)?;
                                Some(
                                    serde_json::from_str(&mraw)
                                        .map_err(|e| StoreError::Serde(e.to_string()))?,
                                )
                            }
                            None => None,
                        };
                    }
                    if deleted_pinned {
                        chat.pinned_message = None;
                    }
                    if deleted_last || deleted_pinned {
                        let updated_json = serde_json::to_string(&chat)
                            .map_err(|e| StoreError::Serde(e.to_string()))?;
                        sqlx::query("UPDATE chats SET payload_json = ? WHERE chat_id = ?")
                            .bind(updated_json)
                            .bind(chat_id)
                            .execute(&mut *tx)
                            .await
                            .map_err(map_sqlx_err)?;
                    }
                }
            }
        }
        tx.commit().await.map_err(map_sqlx_err)?;
        Ok(())
    }

    pub async fn upsert_pinned_state(
        &self,
        state: &max_proto::payload::PinnedMessagesState,
    ) -> Result<(), StoreError> {
        let json = serde_json::to_string(state).map_err(|e| StoreError::Serde(e.to_string()))?;
        sqlx::query(
            "INSERT OR REPLACE INTO pinned_message_states (chat_id, payload_json, updated_at)
             VALUES (?, ?, ?)",
        )
        .bind(state.chat_id)
        .bind(json)
        .bind(state.last_pinned_update_time)
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;
        Ok(())
    }

    pub async fn delete_messages(
        &self,
        chat_id: i64,
        message_ids: &[i64],
    ) -> Result<(), StoreError> {
        if message_ids.is_empty() {
            return Ok(());
        }
        let now = SystemClock.now_millis();
        let mut tx = self.pool.begin().await.map_err(map_sqlx_err)?;
        for &msg_id in message_ids {
            sqlx::query("DELETE FROM messages WHERE chat_id = ? AND message_id = ?")
                .bind(chat_id)
                .bind(msg_id)
                .execute(&mut *tx)
                .await
                .map_err(map_sqlx_err)?;
            if msg_id != 0 {
                sqlx::query(
                    "INSERT OR REPLACE INTO deleted_messages (chat_id, message_id, deleted_at)
                     VALUES (?, ?, ?)",
                )
                .bind(chat_id)
                .bind(msg_id)
                .bind(now)
                .execute(&mut *tx)
                .await
                .map_err(map_sqlx_err)?;
            }
        }
        if let Some(chat_row) = sqlx::query("SELECT payload_json FROM chats WHERE chat_id = ?")
            .bind(chat_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_sqlx_err)?
        {
            let raw: String = chat_row.try_get("payload_json").map_err(map_sqlx_err)?;
            let mut chat: Chat =
                serde_json::from_str(&raw).map_err(|e| StoreError::Serde(e.to_string()))?;
            let deleted_last = chat
                .last_message
                .as_ref()
                .is_some_and(|m| message_ids.contains(&m.id));
            let deleted_pinned = chat
                .pinned_message
                .as_ref()
                .is_some_and(|m| message_ids.contains(&m.id));
            if deleted_last {
                let next_row = sqlx::query(
                    "SELECT payload_json FROM messages
                     WHERE chat_id = ?
                     ORDER BY time DESC, seq DESC, message_id DESC
                     LIMIT 1",
                )
                .bind(chat_id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(map_sqlx_err)?;
                chat.last_message = match next_row {
                    Some(r) => {
                        let mraw: String = r.try_get("payload_json").map_err(map_sqlx_err)?;
                        Some(
                            serde_json::from_str(&mraw)
                                .map_err(|e| StoreError::Serde(e.to_string()))?,
                        )
                    }
                    None => None,
                };
            }
            if deleted_pinned {
                chat.pinned_message = None;
            }
            if deleted_last || deleted_pinned {
                let updated_json =
                    serde_json::to_string(&chat).map_err(|e| StoreError::Serde(e.to_string()))?;
                sqlx::query("UPDATE chats SET payload_json = ? WHERE chat_id = ?")
                    .bind(updated_json)
                    .bind(chat_id)
                    .execute(&mut *tx)
                    .await
                    .map_err(map_sqlx_err)?;
            }
        }
        tx.commit().await.map_err(map_sqlx_err)?;
        Ok(())
    }

    pub(crate) async fn remove_chat(&self, chat_id: i64) -> Result<(), StoreError> {
        let mut tx = self.pool.begin().await.map_err(map_sqlx_err)?;
        sqlx::query("DELETE FROM chats WHERE chat_id = ?")
            .bind(chat_id)
            .execute(&mut *tx)
            .await
            .map_err(map_sqlx_err)?;
        sqlx::query("INSERT OR REPLACE INTO sync_markers (key, value) VALUES (?, '1')")
            .bind(format!("left_chat:{chat_id}"))
            .execute(&mut *tx)
            .await
            .map_err(map_sqlx_err)?;
        tx.commit().await.map_err(map_sqlx_err)?;
        Ok(())
    }

    pub(crate) async fn clear_chat_left(&self, chat_id: i64) -> Result<(), StoreError> {
        sqlx::query("DELETE FROM sync_markers WHERE key = ?")
            .bind(format!("left_chat:{chat_id}"))
            .execute(&self.pool)
            .await
            .map_err(map_sqlx_err)?;
        Ok(())
    }

    pub(crate) async fn clear_chat_history(
        &self,
        chat_id: i64,
        last_event_time: i64,
    ) -> Result<(), StoreError> {
        let now = SystemClock.now_millis();
        let mut tx = self.pool.begin().await.map_err(map_sqlx_err)?;
        Self::clear_messages_tx(&mut tx, chat_id, last_event_time, now).await?;
        tx.commit().await.map_err(map_sqlx_err)?;
        Ok(())
    }

    pub(crate) async fn delete_chat(
        &self,
        chat_id: i64,
        last_event_time: i64,
    ) -> Result<(), StoreError> {
        let now = SystemClock.now_millis();
        let mut tx = self.pool.begin().await.map_err(map_sqlx_err)?;
        Self::clear_messages_tx(&mut tx, chat_id, last_event_time, now).await?;
        sqlx::query("DELETE FROM chats WHERE chat_id = ?")
            .bind(chat_id)
            .execute(&mut *tx)
            .await
            .map_err(map_sqlx_err)?;
        sqlx::query("INSERT OR REPLACE INTO sync_markers (key, value) VALUES (?, '1')")
            .bind(format!("left_chat:{chat_id}"))
            .execute(&mut *tx)
            .await
            .map_err(map_sqlx_err)?;
        tx.commit().await.map_err(map_sqlx_err)?;
        Ok(())
    }

    async fn clear_messages_tx(
        tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
        chat_id: i64,
        last_event_time: i64,
        now_ms: i64,
    ) -> Result<(), StoreError> {
        let rows = sqlx::query(
            "SELECT message_id FROM messages WHERE chat_id = ? AND time <= ? AND message_id != 0",
        )
        .bind(chat_id)
        .bind(last_event_time)
        .fetch_all(&mut **tx)
        .await
        .map_err(map_sqlx_err)?;
        let mut removed_ids = Vec::with_capacity(rows.len());
        for row in rows {
            let mid: i64 = row.try_get("message_id").map_err(map_sqlx_err)?;
            removed_ids.push(mid);
            sqlx::query(
                "INSERT OR REPLACE INTO deleted_messages (chat_id, message_id, deleted_at)
                 VALUES (?, ?, ?)",
            )
            .bind(chat_id)
            .bind(mid)
            .bind(now_ms)
            .execute(&mut **tx)
            .await
            .map_err(map_sqlx_err)?;
        }
        sqlx::query("DELETE FROM messages WHERE chat_id = ? AND time <= ?")
            .bind(chat_id)
            .bind(last_event_time)
            .execute(&mut **tx)
            .await
            .map_err(map_sqlx_err)?;

        if let Some(chat_row) = sqlx::query("SELECT payload_json FROM chats WHERE chat_id = ?")
            .bind(chat_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(map_sqlx_err)?
        {
            let raw: String = chat_row.try_get("payload_json").map_err(map_sqlx_err)?;
            let mut chat: Chat =
                serde_json::from_str(&raw).map_err(|e| StoreError::Serde(e.to_string()))?;
            let last_cleared = chat
                .last_message
                .as_ref()
                .is_some_and(|m| m.time <= last_event_time || removed_ids.contains(&m.id));
            let pinned_cleared = chat
                .pinned_message
                .as_ref()
                .is_some_and(|m| m.time <= last_event_time || removed_ids.contains(&m.id));
            if last_cleared {
                let next_row = sqlx::query(
                    "SELECT payload_json FROM messages
                     WHERE chat_id = ?
                     ORDER BY time DESC, seq DESC, message_id DESC
                     LIMIT 1",
                )
                .bind(chat_id)
                .fetch_optional(&mut **tx)
                .await
                .map_err(map_sqlx_err)?;
                chat.last_message = match next_row {
                    Some(r) => {
                        let mraw: String = r.try_get("payload_json").map_err(map_sqlx_err)?;
                        Some(
                            serde_json::from_str(&mraw)
                                .map_err(|e| StoreError::Serde(e.to_string()))?,
                        )
                    }
                    None => None,
                };
            }
            if pinned_cleared {
                chat.pinned_message = None;
            }
            if last_cleared || pinned_cleared {
                let updated_json =
                    serde_json::to_string(&chat).map_err(|e| StoreError::Serde(e.to_string()))?;
                sqlx::query("UPDATE chats SET payload_json = ? WHERE chat_id = ?")
                    .bind(updated_json)
                    .bind(chat_id)
                    .execute(&mut **tx)
                    .await
                    .map_err(map_sqlx_err)?;
            }
        }
        Ok(())
    }

    pub async fn is_message_deleted_tombstone(
        &self,
        chat_id: i64,
        message_id: i64,
    ) -> Result<bool, StoreError> {
        let row = sqlx::query(
            "SELECT 1 FROM deleted_messages WHERE chat_id = ? AND message_id = ? LIMIT 1",
        )
        .bind(chat_id)
        .bind(message_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx_err)?;
        Ok(row.is_some())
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

    /// Search only messages already indexed on this device. An empty result
    /// does not establish that the server history is empty. In preservation
    /// mode check `deleted_remotely_at` on each hit before displaying it.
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
                 ORDER BY m.time DESC, m.seq DESC, m.message_id DESC, m.chat_id DESC, m.local_key DESC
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
                 ORDER BY m.time DESC, m.seq DESC, m.message_id DESC, m.chat_id DESC, m.local_key DESC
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
                deleted_remotely_at: row.try_get("deleted_remotely_at").map_err(map_sqlx_err)?,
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
        let sig_hash: [u8; 32] = sig_vec.try_into().map_err(|_| {
            StoreError::Serde("invalid sig_hash length in integrity_baselines".into())
        })?;
        let dex_meta: [u8; 32] = dex_vec.try_into().map_err(|_| {
            StoreError::Serde("invalid dex_meta length in integrity_baselines".into())
        })?;
        let so_meta: [u8; 32] = so_vec.try_into().map_err(|_| {
            StoreError::Serde("invalid so_meta length in integrity_baselines".into())
        })?;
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
        let cursor = before_time.map(|t| MessageCursor {
            time: t,
            seq: i64::MIN,
            message_id: i64::MIN,
            cid: Some(i64::MIN),
        });
        self.list_messages_before_cursor(chat_id, cursor, limit)
            .await
    }

    /// Keyset cursor pagination strictly before `(time, seq, message_id, cid)` (or latest if `None`),
    /// returned in chronological order `(time ASC, seq ASC, message_id ASC, cid ASC)`.
    /// Preserves messages sharing identical millisecond timestamps across page boundaries.
    pub async fn list_messages_before_cursor(
        &self,
        chat_id: i64,
        cursor: Option<MessageCursor>,
        limit: i64,
    ) -> Result<Vec<CachedMessage>, StoreError> {
        let rows = match cursor {
            Some(c) => {
                let cid_val = c.cid.unwrap_or(0);
                sqlx::query(
                    "SELECT status, payload_json, deleted_remotely_at, edit_count, decrypted_text FROM messages
                     WHERE chat_id = ?
                       AND (
                           time < ?
                           OR (time = ? AND (
                               seq < ?
                               OR (seq = ? AND (
                                   message_id < ?
                                   OR (message_id = ? AND COALESCE(cid, 0) < ?)
                               ))
                           ))
                       )
                     ORDER BY time DESC, seq DESC, message_id DESC, COALESCE(cid, 0) DESC
                     LIMIT ?",
                )
                .bind(chat_id)
                .bind(c.time)
                .bind(c.time)
                .bind(c.seq)
                .bind(c.seq)
                .bind(c.message_id)
                .bind(c.message_id)
                .bind(cid_val)
                .bind(limit)
                .fetch_all(&self.pool)
                .await
                .map_err(map_sqlx_err)?
            }
            None => sqlx::query(
                "SELECT status, payload_json, deleted_remotely_at, edit_count, decrypted_text FROM messages
                 WHERE chat_id = ?
                 ORDER BY time DESC, seq DESC, message_id DESC, COALESCE(cid, 0) DESC
                 LIMIT ?",
            )
            .bind(chat_id)
            .bind(limit)
            .fetch_all(&self.pool)
            .await
            .map_err(map_sqlx_err)?,
        };

        decode_message_rows(rows.into_iter().rev())
    }

    /// Fetch up to `limit` messages for `chat_id` strictly after `after_time`,
    /// returned in chronological order.
    pub async fn list_messages_after(
        &self,
        chat_id: i64,
        after_time: i64,
        limit: i64,
    ) -> Result<Vec<CachedMessage>, StoreError> {
        let cursor = MessageCursor {
            time: after_time,
            seq: i64::MAX,
            message_id: i64::MAX,
            cid: Some(i64::MAX),
        };
        self.list_messages_after_cursor(chat_id, cursor, limit)
            .await
    }

    /// Keyset cursor pagination strictly after `(time, seq, message_id, cid)`,
    /// returned in chronological order without losing messages sharing equal timestamps.
    pub async fn list_messages_after_cursor(
        &self,
        chat_id: i64,
        cursor: MessageCursor,
        limit: i64,
    ) -> Result<Vec<CachedMessage>, StoreError> {
        let cid_val = cursor.cid.unwrap_or(0);
        let rows = sqlx::query(
            "SELECT status, payload_json, deleted_remotely_at, edit_count, decrypted_text FROM messages
             WHERE chat_id = ?
               AND (
                   time > ?
                   OR (time = ? AND (
                       seq > ?
                       OR (seq = ? AND (
                           message_id > ?
                           OR (message_id = ? AND COALESCE(cid, 0) > ?)
                       ))
                   ))
               )
             ORDER BY time ASC, seq ASC, message_id ASC, COALESCE(cid, 0) ASC
             LIMIT ?",
        )
        .bind(chat_id)
        .bind(cursor.time)
        .bind(cursor.time)
        .bind(cursor.seq)
        .bind(cursor.seq)
        .bind(cursor.message_id)
        .bind(cursor.message_id)
        .bind(cid_val)
        .bind(limit)
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        decode_message_rows(rows.into_iter())
    }

    pub async fn list_messages_in_time_range(
        &self,
        chat_id: i64,
        start_time_ms: i64,
        end_time_ms: i64,
    ) -> Result<Vec<CachedMessage>, StoreError> {
        let rows = sqlx::query(
            "SELECT status, payload_json, deleted_remotely_at, edit_count, decrypted_text FROM messages
             WHERE chat_id = ? AND time >= ? AND time <= ?
             ORDER BY time ASC, seq ASC, message_id ASC",
        )
        .bind(chat_id)
        .bind(start_time_ms)
        .bind(end_time_ms)
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_err)?;
        decode_message_rows(rows.into_iter())
    }

    pub async fn save_message_ranges(
        &self,
        chat_id: i64,
        ranges: &[(i64, i64)],
    ) -> Result<(), StoreError> {
        sqlx::query("DELETE FROM message_ranges WHERE chat_id = ?")
            .bind(chat_id)
            .execute(&self.pool)
            .await
            .map_err(map_sqlx_err)?;
        for &(start_time, end_time) in ranges {
            sqlx::query(
                "INSERT OR REPLACE INTO message_ranges (chat_id, start_time, end_time) VALUES (?, ?, ?)",
            )
            .bind(chat_id)
            .bind(start_time)
            .bind(end_time)
            .execute(&self.pool)
            .await
            .map_err(map_sqlx_err)?;
        }
        Ok(())
    }

    pub async fn load_message_ranges(&self, chat_id: i64) -> Result<Vec<(i64, i64)>, StoreError> {
        let rows = sqlx::query(
            "SELECT start_time, end_time FROM message_ranges WHERE chat_id = ? ORDER BY start_time ASC",
        )
        .bind(chat_id)
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_err)?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            out.push((
                row.try_get("start_time").map_err(map_sqlx_err)?,
                row.try_get("end_time").map_err(map_sqlx_err)?,
            ));
        }
        Ok(out)
    }

    pub async fn update_chat_read_mark(
        &self,
        chat_id: i64,
        user_id: i64,
        mark_ms: i64,
        unread: i32,
    ) -> Result<(), StoreError> {
        let my_id = self
            .get_sync_marker("my_id")
            .await?
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(0);
        self.update_chat_read_mark_for_account(chat_id, my_id, user_id, mark_ms, unread)
            .await
    }

    pub(crate) async fn update_chat_read_mark_for_account(
        &self,
        chat_id: i64,
        my_id: i64,
        user_id: i64,
        mark_ms: i64,
        unread: i32,
    ) -> Result<(), StoreError> {
        let mut tx = self.pool.begin().await.map_err(map_sqlx_err)?;
        let Some(row) = sqlx::query("SELECT payload_json FROM chats WHERE chat_id = ?")
            .bind(chat_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_sqlx_err)?
        else {
            tx.commit().await.map_err(map_sqlx_err)?;
            return Ok(());
        };
        let payload_json: String = row.try_get("payload_json").map_err(map_sqlx_err)?;
        let mut chat: Chat =
            serde_json::from_str(&payload_json).map_err(|e| StoreError::Serde(e.to_string()))?;
        let existing = if user_id != 0 {
            chat.participants.get(&user_id).copied().unwrap_or(0)
        } else {
            0
        };
        if user_id != 0 && mark_ms < existing {
            tx.commit().await.map_err(map_sqlx_err)?;
            return Ok(());
        }
        if user_id != 0 {
            chat.participants.insert(user_id, mark_ms);
        }
        if my_id != 0 && user_id == my_id {
            chat.new_messages = unread.max(0);
        }
        let updated_json =
            serde_json::to_string(&chat).map_err(|e| StoreError::Serde(e.to_string()))?;
        sqlx::query("UPDATE chats SET payload_json = ? WHERE chat_id = ?")
            .bind(updated_json)
            .bind(chat_id)
            .execute(&mut *tx)
            .await
            .map_err(map_sqlx_err)?;
        tx.commit().await.map_err(map_sqlx_err)?;
        Ok(())
    }

    pub async fn update_message_reaction_info(
        &self,
        chat_id: i64,
        message_id: i64,
        info: Option<&MessageReactionInfo>,
    ) -> Result<(), StoreError> {
        let Some(row) =
            sqlx::query("SELECT payload_json FROM messages WHERE chat_id = ? AND message_id = ?")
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
        let Some(row) =
            sqlx::query("SELECT payload_json FROM messages WHERE chat_id = ? AND message_id = ?")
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
        let mut tx = self.pool.begin().await.map_err(map_sqlx_err)?;
        sqlx::query("DELETE FROM folders")
            .execute(&mut *tx)
            .await
            .map_err(map_sqlx_err)?;

        for (idx, folder) in folders.iter().enumerate() {
            let json =
                serde_json::to_string(folder).map_err(|e| StoreError::Serde(e.to_string()))?;
            sqlx::query("INSERT INTO folders (folder_id, position, payload_json) VALUES (?, ?, ?)")
                .bind(&folder.id)
                .bind(idx as i64)
                .bind(json)
                .execute(&mut *tx)
                .await
                .map_err(map_sqlx_err)?;
        }

        sqlx::query(
            "INSERT INTO sync_markers (key, value) VALUES ('folder_sync', ?)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        )
        .bind(folder_sync.to_string())
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx_err)?;
        let order_json =
            serde_json::to_string(order).map_err(|e| StoreError::Serde(e.to_string()))?;
        sqlx::query(
            "INSERT INTO sync_markers (key, value) VALUES ('folders_order', ?)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        )
        .bind(order_json)
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx_err)?;
        tx.commit().await.map_err(map_sqlx_err)?;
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
        let left_rows = sqlx::query("SELECT key FROM sync_markers WHERE key LIKE 'left_chat:%'")
            .fetch_all(&self.pool)
            .await
            .map_err(map_sqlx_err)?;
        for row in left_rows {
            let key: String = row.try_get("key").map_err(map_sqlx_err)?;
            if let Some(id_str) = key.strip_prefix("left_chat:") {
                if let Ok(cid) = id_str.parse::<i64>() {
                    cache.left_chats.insert(cid);
                }
            }
        }

        let chat_rows = sqlx::query("SELECT payload_json FROM chats")
            .fetch_all(&self.pool)
            .await
            .map_err(map_sqlx_err)?;
        let mut chat_ids = Vec::with_capacity(chat_rows.len());
        for row in chat_rows {
            let raw: String = row.try_get("payload_json").map_err(map_sqlx_err)?;
            let chat: Chat =
                serde_json::from_str(&raw).map_err(|e| StoreError::Serde(e.to_string()))?;
            let chat_id = chat.id;
            cache.upsert_chat(chat);
            if per_chat_messages > 0 {
                chat_ids.push(chat_id);
            }
        }
        if per_chat_messages > 0 && !chat_ids.is_empty() {
            const HYDRATE_CHAT_CHUNK: usize = 64;
            for chunk in chat_ids.chunks(HYDRATE_CHAT_CHUNK) {
                let mut qb = sqlx::QueryBuilder::new(
                    "SELECT chat_id, status, payload_json, deleted_remotely_at, edit_count, decrypted_text
                     FROM (
                         SELECT chat_id, status, payload_json, deleted_remotely_at, edit_count, decrypted_text,
                                time, seq, message_id, COALESCE(cid, 0) AS cid_ord,
                                ROW_NUMBER() OVER (
                                    PARTITION BY chat_id
                                    ORDER BY time DESC, seq DESC, message_id DESC, COALESCE(cid, 0) DESC
                                ) AS rn
                         FROM messages
                         WHERE chat_id IN (",
                );
                let mut separated = qb.separated(", ");
                for &cid in chunk {
                    separated.push_bind(cid);
                }
                separated.push_unseparated(
                    ")
                     )
                     WHERE rn <= ",
                );
                qb.push_bind(per_chat_messages);
                qb.push(" ORDER BY chat_id ASC, time ASC, seq ASC, message_id ASC, cid_ord ASC");
                let rows = qb
                    .build()
                    .fetch_all(&self.pool)
                    .await
                    .map_err(map_sqlx_err)?;
                for row in rows {
                    let cid: i64 = row.try_get("chat_id").map_err(map_sqlx_err)?;
                    let cm = decode_message_row(&row)?;
                    cache.messages.entry(cid).or_default().push(cm);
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

        let folder_rows = sqlx::query("SELECT payload_json FROM folders ORDER BY position ASC")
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

        let tomb_rows = sqlx::query("SELECT chat_id, message_id FROM deleted_messages")
            .fetch_all(&self.pool)
            .await
            .map_err(map_sqlx_err)?;
        for row in tomb_rows {
            let cid: i64 = row.try_get("chat_id").map_err(map_sqlx_err)?;
            let mid: i64 = row.try_get("message_id").map_err(map_sqlx_err)?;
            cache.deleted_tombstones.entry(cid).or_default().insert(mid);
        }

        let range_rows = sqlx::query(
            "SELECT chat_id, start_time, end_time FROM deleted_message_ranges
             WHERE post_id = 0 AND preserve = 0",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_err)?;
        for row in range_rows {
            let cid: i64 = row.try_get("chat_id").map_err(map_sqlx_err)?;
            let start: i64 = row.try_get("start_time").map_err(map_sqlx_err)?;
            let end: i64 = row.try_get("end_time").map_err(map_sqlx_err)?;
            cache.record_deleted_range(cid, start, end);
        }

        let pin_rows = sqlx::query("SELECT payload_json FROM pinned_message_states")
            .fetch_all(&self.pool)
            .await
            .map_err(map_sqlx_err)?;
        for row in pin_rows {
            let raw: String = row.try_get("payload_json").map_err(map_sqlx_err)?;
            if let Ok(state) = serde_json::from_str::<max_proto::payload::PinnedMessagesState>(&raw)
            {
                cache.apply_pinned_state(&state);
            }
        }

        let tombstoned_chats: Vec<i64> = cache
            .chats
            .iter()
            .filter_map(|(&chat_id, chat)| {
                let last = chat.last_message.as_ref()?;
                let by_id = last.id != 0
                    && cache
                        .deleted_tombstones
                        .get(&chat_id)
                        .is_some_and(|s| s.contains(&last.id));
                let by_range = cache.is_in_deleted_range(chat_id, last.time);
                (by_id || by_range).then_some(chat_id)
            })
            .collect();
        for chat_id in tombstoned_chats {
            let fallback = self.latest_message_in_db(chat_id).await?;
            if let Some(chat) = cache.chats.get_mut(&chat_id) {
                chat.last_message = fallback;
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
            self.upsert_messages_batch(chat_id, list, Self::DEFAULT_WRITE_BATCH_SIZE)
                .await?;
        }
        if !cache.folders.is_empty() || cache.folder_sync != 0 {
            self.save_folders(cache.folder_sync, &cache.folders, &cache.folders_order)
                .await?;
        }
        Ok(())
    }

    pub async fn find_message_by_cid(
        &self,
        chat_id: i64,
        cid: i64,
    ) -> Result<Option<CachedMessage>, StoreError> {
        let row = sqlx::query(
            "SELECT status, payload_json, deleted_remotely_at, edit_count, decrypted_text
             FROM messages
             WHERE chat_id = ? AND cid = ?
             ORDER BY message_id DESC
             LIMIT 1",
        )
        .bind(chat_id)
        .bind(cid)
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        match row {
            Some(ref r) => Ok(Some(decode_message_row(r)?)),
            None => Ok(None),
        }
    }

    pub async fn update_message_send_status_by_cid(
        &self,
        chat_id: i64,
        cid: i64,
        status: &SendStatus,
    ) -> Result<(), StoreError> {
        let encoded = encode_send_status(status);
        sqlx::query("UPDATE messages SET status = ? WHERE chat_id = ? AND cid = ?")
            .bind(encoded)
            .bind(chat_id)
            .bind(cid)
            .execute(&self.pool)
            .await
            .map_err(map_sqlx_err)?;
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
        self.enqueue_outbox_with_meta(chat_id, cid, request, now_ms, OutboxStatus::Pending, 0, 0)
            .await
    }

    // Preserved public signature for v0.3.x compatibility; refactor to a params struct in an API-approved PR.
    #[allow(clippy::too_many_arguments)]
    pub async fn enqueue_outbox_with_meta(
        &self,
        chat_id: i64,
        cid: i64,
        request: &MsgSendRequest,
        now_ms: i64,
        status: OutboxStatus,
        account_id: i64,
        session_epoch: u64,
    ) -> Result<i64, StoreError> {
        let json = serde_json::to_string(request).map_err(|e| StoreError::Serde(e.to_string()))?;
        if let Some(existing) =
            sqlx::query("SELECT id FROM outbox_queue WHERE chat_id = ? AND cid = ? LIMIT 1")
                .bind(chat_id)
                .bind(cid)
                .fetch_optional(&self.pool)
                .await
                .map_err(map_sqlx_err)?
        {
            let existing_id: i64 = existing.try_get("id").map_err(map_sqlx_err)?;
            sqlx::query(
                "UPDATE outbox_queue
                 SET payload_json = ?, status = ?, account_id = ?, session_epoch = ?, next_retry_at = ?
                 WHERE id = ?",
            )
            .bind(json)
            .bind(status.as_str())
            .bind(account_id)
            .bind(session_epoch as i64)
            .bind(now_ms)
            .bind(existing_id)
            .execute(&self.pool)
            .await
            .map_err(map_sqlx_err)?;
            return Ok(existing_id);
        }

        let res = sqlx::query(
            "INSERT INTO outbox_queue (chat_id, cid, payload_json, status, account_id, session_epoch, attempts, next_retry_at, created_at)
             VALUES (?, ?, ?, ?, ?, ?, 0, ?, ?)",
        )
        .bind(chat_id)
        .bind(cid)
        .bind(json)
        .bind(status.as_str())
        .bind(account_id)
        .bind(session_epoch as i64)
        .bind(now_ms)
        .bind(now_ms)
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;
        Ok(res.last_insert_rowid())
    }

    pub async fn due_outbox(&self, now_ms: i64, limit: i64) -> Result<Vec<OutboxItem>, StoreError> {
        let rows = sqlx::query(
            "SELECT id, chat_id, cid, payload_json, status, account_id, session_epoch, attempts, next_retry_at, last_error, created_at
             FROM outbox_queue
             WHERE status IN ('pending', 'uncertain') AND next_retry_at <= ?
             ORDER BY next_retry_at ASC, id ASC
             LIMIT ?",
        )
        .bind(now_ms)
        .bind(limit)
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        rows.iter().map(decode_outbox_row).collect()
    }

    pub async fn list_outbox_for_chat(&self, chat_id: i64) -> Result<Vec<OutboxItem>, StoreError> {
        let rows = sqlx::query(
            "SELECT id, chat_id, cid, payload_json, status, account_id, session_epoch, attempts, next_retry_at, last_error, created_at
             FROM outbox_queue
             WHERE chat_id = ?
             ORDER BY created_at ASC, id ASC",
        )
        .bind(chat_id)
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_err)?;

        rows.iter().map(decode_outbox_row).collect()
    }

    pub async fn mark_outbox_sent(&self, id: i64) -> Result<(), StoreError> {
        sqlx::query("DELETE FROM outbox_queue WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await
            .map_err(map_sqlx_err)?;
        Ok(())
    }

    pub async fn mark_outbox_sent_by_cid(&self, chat_id: i64, cid: i64) -> Result<(), StoreError> {
        sqlx::query("DELETE FROM outbox_queue WHERE chat_id = ? AND cid = ?")
            .bind(chat_id)
            .bind(cid)
            .execute(&self.pool)
            .await
            .map_err(map_sqlx_err)?;
        Ok(())
    }

    pub async fn mark_outbox_status(
        &self,
        id: i64,
        status: OutboxStatus,
        last_error: Option<&str>,
    ) -> Result<(), StoreError> {
        sqlx::query(
            "UPDATE outbox_queue SET status = ?, last_error = COALESCE(?, last_error) WHERE id = ?",
        )
        .bind(status.as_str())
        .bind(last_error)
        .bind(id)
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;
        Ok(())
    }

    pub async fn mark_outbox_failed(&self, id: i64, reason: &str) -> Result<(), StoreError> {
        sqlx::query("UPDATE outbox_queue SET status = 'failed', last_error = ? WHERE id = ?")
            .bind(reason)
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
        self.mark_outbox_retry_with_status(
            id,
            OutboxStatus::Pending,
            attempts,
            next_retry_at,
            last_error,
        )
        .await
    }

    pub async fn mark_outbox_retry_with_status(
        &self,
        id: i64,
        status: OutboxStatus,
        attempts: i32,
        next_retry_at: i64,
        last_error: &str,
    ) -> Result<(), StoreError> {
        sqlx::query(
            "UPDATE outbox_queue SET status = ?, attempts = ?, next_retry_at = ?, last_error = ? WHERE id = ?",
        )
        .bind(status.as_str())
        .bind(attempts)
        .bind(next_retry_at)
        .bind(last_error)
        .bind(id)
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;
        Ok(())
    }

    pub async fn requeue_outbox_item(
        &self,
        chat_id: i64,
        cid: i64,
        now_ms: i64,
    ) -> Result<bool, StoreError> {
        let res = sqlx::query(
            "UPDATE outbox_queue
             SET status = CASE WHEN status = 'uncertain' THEN 'uncertain' ELSE 'pending' END,
                 next_retry_at = ?,
                 last_error = NULL
             WHERE chat_id = ? AND cid = ?",
        )
        .bind(now_ms)
        .bind(chat_id)
        .bind(cid)
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;
        Ok(res.rows_affected() > 0)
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
        match Handle::try_current() {
            Ok(handle) => match handle.runtime_flavor() {
                RuntimeFlavor::MultiThread => {
                    tokio::task::block_in_place(|| handle.block_on(self.save_session_async(record)))
                }
                _ => {
                    let Some(path) = self.db_path.clone() else {
                        return Err(StoreError::Io(
                            "synchronous SessionStore::save on in-memory store inside CurrentThread runtime is unsupported; use save_session_async or a file-backed store"
                                .into(),
                        ));
                    };
                    let rec = record.clone();
                    let json = serde_json::to_string(&rec)
                        .map_err(|e| StoreError::Serde(e.to_string()))?;
                    let now = SystemClock.now_millis();
                    std::thread::scope(|s| {
                        s.spawn(move || -> Result<(), StoreError> {
                            let rt = tokio::runtime::Builder::new_current_thread()
                                .enable_all()
                                .build()
                                .map_err(|e| StoreError::Io(e.to_string()))?;
                            rt.block_on(async move {
                                let opts = SqliteConnectOptions::new()
                                    .filename(&path)
                                    .create_if_missing(false)
                                    .busy_timeout(Duration::from_secs(5));
                                let mut conn = SqliteConnection::connect_with(&opts)
                                    .await
                                    .map_err(map_sqlx_err)?;
                                sqlx::query(
                                    "INSERT INTO session_state (id, record_json, updated_at) VALUES (1, ?, ?)
                                     ON CONFLICT(id) DO UPDATE SET record_json = excluded.record_json, updated_at = excluded.updated_at",
                                )
                                .bind(json)
                                .bind(now)
                                .execute(&mut conn)
                                .await
                                .map_err(map_sqlx_err)?;
                                conn.close().await.map_err(map_sqlx_err)?;
                                Ok(())
                            })
                        })
                        .join()
                        .map_err(|_| StoreError::Io("session save thread panicked".into()))?
                    })?;
                    *self.cached_session.write().unwrap() = Some(rec);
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

fn encode_send_status(status: &SendStatus) -> String {
    match status {
        SendStatus::Pending => "pending".to_owned(),
        SendStatus::Sending => "sending".to_owned(),
        SendStatus::Uncertain(reason) => format!("uncertain:{reason}"),
        SendStatus::Sent => "sent".to_owned(),
        SendStatus::Failed(reason) => format!("failed:{reason}"),
    }
}

fn decode_outbox_row(row: &sqlx::sqlite::SqliteRow) -> Result<OutboxItem, StoreError> {
    let payload_json: String = row.try_get("payload_json").map_err(map_sqlx_err)?;
    let request: MsgSendRequest =
        serde_json::from_str(&payload_json).map_err(|e| StoreError::Serde(e.to_string()))?;
    let status_str: String = row.try_get("status").map_err(map_sqlx_err)?;
    let epoch_raw: i64 = row.try_get("session_epoch").map_err(map_sqlx_err)?;
    Ok(OutboxItem {
        id: row.try_get("id").map_err(map_sqlx_err)?,
        chat_id: row.try_get("chat_id").map_err(map_sqlx_err)?,
        cid: row.try_get("cid").map_err(map_sqlx_err)?,
        request,
        status: OutboxStatus::from_db(&status_str),
        account_id: row.try_get("account_id").map_err(map_sqlx_err)?,
        session_epoch: epoch_raw.max(0) as u64,
        attempts: row.try_get("attempts").map_err(map_sqlx_err)?,
        next_retry_at: row.try_get("next_retry_at").map_err(map_sqlx_err)?,
        last_error: row.try_get("last_error").map_err(map_sqlx_err)?,
        created_at: row.try_get("created_at").map_err(map_sqlx_err)?,
    })
}

fn decode_message_rows(
    rows: impl Iterator<Item = sqlx::sqlite::SqliteRow>,
) -> Result<Vec<CachedMessage>, StoreError> {
    let mut out = Vec::new();
    for row in rows {
        out.push(decode_message_row(&row)?);
    }
    Ok(out)
}

fn decode_message_row(row: &sqlx::sqlite::SqliteRow) -> Result<CachedMessage, StoreError> {
    let status_str: String = row.try_get("status").map_err(map_sqlx_err)?;
    let payload_json: String = row.try_get("payload_json").map_err(map_sqlx_err)?;
    let deleted_remotely_at: Option<i64> =
        row.try_get("deleted_remotely_at").map_err(map_sqlx_err)?;
    let edit_count: i32 = row.try_get("edit_count").map_err(map_sqlx_err)?;
    let decrypted_text: Option<String> = row.try_get("decrypted_text").map_err(map_sqlx_err)?;
    let msg = serde_json::from_str(&payload_json).map_err(|e| StoreError::Serde(e.to_string()))?;
    let status = if status_str == "pending" {
        SendStatus::Pending
    } else if status_str == "sending" {
        SendStatus::Sending
    } else if let Some(reason) = status_str.strip_prefix("uncertain:") {
        SendStatus::Uncertain(reason.to_owned())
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
        let path = std::env::temp_dir().join(format!(
            "max-reopen-{}-{}.sqlite",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let store = SqliteStore::open(&path).await.unwrap();
        let req = MsgSendRequest::text(500, None, 777, "offline".into(), None);
        let id = store.enqueue_outbox(500, 777, &req, 100).await.unwrap();
        store
            .mark_outbox_retry(id, 1, 200, "offline")
            .await
            .unwrap();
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

        let page2 = store
            .list_messages_paginated(500, Some(4000), 2)
            .await
            .unwrap();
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
        assert_eq!(
            cache.chats.get(&500).unwrap().title.as_deref(),
            Some("Тест")
        );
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

    #[tokio::test]
    async fn c02_sqlite_delete_updates_preview_and_blocks_resurrection_after_reopen() {
        let dir = std::env::temp_dir().join(format!(
            "max_rust_c02_{}_{}",
            std::process::id(),
            SystemClock.now_millis()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("c02.db");

        {
            let store = SqliteStore::open(&db_path).await.unwrap();
            let msg41 = Message {
                id: 41,
                time: 1_041,
                sender: 20,
                text: "earlier".to_owned(),
                ..Default::default()
            };
            let msg42 = Message {
                id: 42,
                time: 1_042,
                sender: 21,
                text: "latest".to_owned(),
                ..Default::default()
            };
            store
                .upsert_chat(&Chat {
                    id: 77,
                    chat_type: "CHAT".to_owned(),
                    last_message: Some(msg42.clone()),
                    last_event_time: 1_042,
                    ..Default::default()
                })
                .await
                .unwrap();
            store
                .upsert_message(77, &CachedMessage::sent(msg41))
                .await
                .unwrap();
            store
                .upsert_message(77, &CachedMessage::sent(msg42.clone()))
                .await
                .unwrap();

            store.delete_messages(77, &[42]).await.unwrap();
            // Attempting to re-insert deleted #42 or stale chat snapshot must not resurrect it.
            store
                .upsert_message(77, &CachedMessage::sent(msg42.clone()))
                .await
                .unwrap();
            store
                .upsert_chat(&Chat {
                    id: 77,
                    chat_type: "CHAT".to_owned(),
                    last_message: Some(msg42),
                    last_event_time: 1_042,
                    ..Default::default()
                })
                .await
                .unwrap();
        }

        // Reopen from disk and hydrate cache
        {
            let store = SqliteStore::open(&db_path).await.unwrap();
            let mut cache = ClientCache::new();
            store.hydrate_cache(&mut cache, 50).await.unwrap();
            assert_eq!(cache.messages[&77].len(), 1);
            assert_eq!(cache.messages[&77][0].msg.id, 41);
            assert_eq!(
                cache.chats[&77]
                    .last_message
                    .as_ref()
                    .map(|m| (m.id, m.sender, m.time)),
                Some((41, 20, 1_041))
            );
            assert!(cache.deleted_tombstones[&77].contains(&42));
            store.delete_messages(77, &[41]).await.unwrap();
        }

        {
            let store = SqliteStore::open(&db_path).await.unwrap();
            let mut cache = ClientCache::new();
            store.hydrate_cache(&mut cache, 50).await.unwrap();
            assert!(cache.chats[&77].last_message.is_none());
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn c06_folders_reorder_and_sync_survive_reopen_atomically() {
        let dir = std::env::temp_dir().join(format!(
            "max_rust_c06_{}_{}",
            std::process::id(),
            SystemClock.now_millis()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("c06.db");

        let folders = vec![
            Folder {
                id: "a".to_owned(),
                title: "A".to_owned(),
                ..Default::default()
            },
            Folder {
                id: "b".to_owned(),
                title: "B".to_owned(),
                ..Default::default()
            },
        ];
        {
            let store = SqliteStore::open(&db_path).await.unwrap();
            store
                .save_folders(5, &folders, &["b".to_owned(), "a".to_owned()])
                .await
                .unwrap();
            // Repeated save replaces atomically without duplicating rows.
            store
                .save_folders(6, &folders, &["a".to_owned(), "b".to_owned()])
                .await
                .unwrap();
        }
        {
            let store = SqliteStore::open(&db_path).await.unwrap();
            let mut cache = ClientCache::new();
            store.hydrate_cache(&mut cache, 10).await.unwrap();
            assert_eq!(cache.folder_sync, 6);
            assert_eq!(cache.folders.len(), 2);
            assert_eq!(cache.folders_order, vec!["a", "b"]);
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn m03_sqlite_out_of_order_edits_and_reactions_outside_cache_survive_reopen() {
        use max_proto::payload::{Reaction, ReactionCounter};
        let dir = std::env::temp_dir().join(format!(
            "max_rust_m03_{}_{}",
            std::process::id(),
            SystemClock.now_millis()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("m03.db");

        {
            let store = SqliteStore::open(&db_path).await.unwrap();
            let base = Message {
                id: 101,
                time: 1_000,
                sender: 20,
                text: "orig".to_owned(),
                ..Default::default()
            };
            store
                .upsert_message(55, &CachedMessage::sent(base))
                .await
                .unwrap();
            store
                .upsert_message(
                    55,
                    &CachedMessage::sent(Message {
                        id: 101,
                        time: 1_000,
                        update_time: Some(1_100),
                        sender: 20,
                        text: "edit1".to_owned(),
                        status: Some("EDITED".to_owned()),
                        ..Default::default()
                    }),
                )
                .await
                .unwrap();
            store
                .upsert_message(
                    55,
                    &CachedMessage::sent(Message {
                        id: 101,
                        time: 1_000,
                        update_time: Some(1_200),
                        sender: 20,
                        text: "edit2".to_owned(),
                        status: Some("EDITED".to_owned()),
                        ..Default::default()
                    }),
                )
                .await
                .unwrap();
            // Late stale edit must be rejected.
            store
                .upsert_message(
                    55,
                    &CachedMessage::sent(Message {
                        id: 101,
                        time: 1_000,
                        update_time: Some(1_150),
                        sender: 20,
                        text: "stale".to_owned(),
                        status: Some("EDITED".to_owned()),
                        ..Default::default()
                    }),
                )
                .await
                .unwrap();

            // Apply reaction and update, then cancel.
            store
                .update_message_reaction_info(
                    55,
                    101,
                    Some(&MessageReactionInfo {
                        counters: vec![ReactionCounter {
                            reaction: Reaction::emoji("👍"),
                            count: 1,
                        }],
                        total_count: 1,
                        your_reaction: Some(Reaction::emoji("👍")),
                    }),
                )
                .await
                .unwrap();
            store
                .apply_reactions_changed(&NotifMsgReactionsChanged {
                    chat_id: 55,
                    post_id: None,
                    message_id: 101,
                    total_count: 2,
                    counters: vec![ReactionCounter {
                        reaction: Reaction::emoji("👍"),
                        count: 2,
                    }],
                })
                .await
                .unwrap();
            // Cancel own reaction
            store
                .update_message_reaction_info(
                    55,
                    101,
                    Some(&MessageReactionInfo {
                        counters: vec![ReactionCounter {
                            reaction: Reaction::emoji("👍"),
                            count: 1,
                        }],
                        total_count: 1,
                        your_reaction: None,
                    }),
                )
                .await
                .unwrap();
        }

        // Reopen from disk and check state + edit history.
        {
            let store = SqliteStore::open(&db_path).await.unwrap();
            let rows = store.list_messages_paginated(55, None, 10).await.unwrap();
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].msg.text, "edit2");
            assert_eq!(rows[0].msg.sender, 20);
            let rx = rows[0].msg.reaction_info.as_ref().unwrap();
            assert_eq!(rx.total_count, 1);
            assert!(rx.your_reaction.is_none());

            let history = store.get_edit_history(55, 101).await.unwrap();
            assert_eq!(history.len(), 2);
            assert_eq!(history[0].new_text, "edit1");
            assert_eq!(history[1].new_text, "edit2");
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn rel530_batched_writes_match_sequential_and_are_idempotent() {
        let dir = std::env::temp_dir().join(format!(
            "max_rust_rel530_{}_{}",
            std::process::id(),
            SystemClock.now_millis()
        ));
        std::fs::create_dir_all(&dir).unwrap();

        let chat_id = 91;
        let mut batch_msgs = Vec::new();
        // Pending message later confirmed by cid, plus edits, equal timestamps, and tombstoned row.
        batch_msgs.push(CachedMessage::sent(Message {
            id: 0,
            cid: Some(7001),
            time: 1000,
            sender: 1,
            text: "pending-cid".into(),
            ..Default::default()
        }));
        for i in 1..=140i64 {
            batch_msgs.push(CachedMessage::sent(Message {
                id: i,
                cid: if i == 10 { Some(7001) } else { None },
                time: 1000 + (i / 5) * 10,
                sender: (i % 3) + 1,
                text: format!("batch-msg-{i}"),
                ..Default::default()
            }));
        }
        // Edit id=20 inside the same batch.
        batch_msgs.push(CachedMessage::sent(Message {
            id: 20,
            time: 1040,
            sender: 3,
            text: "batch-msg-20-edited".into(),
            update_time: Some(5000),
            ..Default::default()
        }));
        // Tombstoned id=50 should be ignored in both sequential and batched paths.
        let seq_db = dir.join("seq.db");
        let seq_store = SqliteStore::open(&seq_db).await.unwrap();
        seq_store.delete_messages(chat_id, &[50]).await.unwrap();
        for cm in &batch_msgs {
            seq_store.upsert_message(chat_id, cm).await.unwrap();
        }
        let seq_rows = seq_store
            .list_messages_paginated(chat_id, None, 300)
            .await
            .unwrap();

        for batch_size in [16usize, 64, 128] {
            let db_path = dir.join(format!("batch_{batch_size}.db"));
            let store = SqliteStore::open(&db_path).await.unwrap();
            store.delete_messages(chat_id, &[50]).await.unwrap();
            store
                .upsert_messages_batch(chat_id, &batch_msgs, batch_size)
                .await
                .unwrap();
            // Retry entire batch to verify idempotency (zero duplicates/losses).
            store
                .upsert_messages_batch(chat_id, &batch_msgs, batch_size)
                .await
                .unwrap();
            let got = store
                .list_messages_paginated(chat_id, None, 300)
                .await
                .unwrap();
            assert_eq!(got.len(), seq_rows.len(), "batch_size={batch_size}");
            for (g, s) in got.iter().zip(seq_rows.iter()) {
                assert_eq!(g.msg.id, s.msg.id);
                assert_eq!(g.msg.text, s.msg.text);
                assert_eq!(g.msg.cid, s.msg.cid);
                assert_eq!(g.edit_count, s.edit_count);
            }
            let hits = store
                .search_messages_fts("edited", Some(chat_id), 10)
                .await
                .unwrap();
            assert_eq!(hits.len(), 1);
            assert_eq!(hits[0].message_id, 20);
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn rel540_hydrate_cache_batched_matches_per_chat_pagination() {
        let dir = std::env::temp_dir().join(format!(
            "max_rust_rel540_{}_{}",
            std::process::id(),
            SystemClock.now_millis()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("hydrate.db");
        let store = SqliteStore::open(&db_path).await.unwrap();

        // 70 chats spans >1 chunk (64 + 6) with empty, partial, and >100 capped chats + equal timestamps.
        for chat_id in 1..=70i64 {
            store
                .upsert_chat(&Chat {
                    id: chat_id,
                    title: Some(format!("chat-{chat_id}")),
                    ..Default::default()
                })
                .await
                .unwrap();
            let count = match chat_id % 3 {
                0 => 0i64,
                1 => 20i64,
                _ => 120i64,
            };
            let msgs: Vec<CachedMessage> = (1..=count)
                .map(|i| {
                    CachedMessage::sent(Message {
                        id: chat_id * 10_000 + i,
                        cid: Some(i),
                        time: 1000 + (i / 4) * 10, // intentional equal timestamps
                        sender: 1,
                        text: format!("c{chat_id}-m{i}"),
                        ..Default::default()
                    })
                })
                .collect();
            store
                .upsert_messages_batch(chat_id, &msgs, SqliteStore::DEFAULT_WRITE_BATCH_SIZE)
                .await
                .unwrap();
        }

        let mut cache = ClientCache::new();
        store.hydrate_cache(&mut cache, 100).await.unwrap();

        for chat_id in 1..=70i64 {
            let expected = store
                .list_messages_paginated(chat_id, None, 100)
                .await
                .unwrap();
            let got = cache.messages.get(&chat_id).cloned().unwrap_or_default();
            assert_eq!(got.len(), expected.len(), "chat_id={chat_id}");
            for (g, e) in got.iter().zip(expected.iter()) {
                assert_eq!(g.msg.id, e.msg.id);
                assert_eq!(g.msg.time, e.msg.time);
                assert_eq!(g.msg.cid, e.msg.cid);
                assert_eq!(g.msg.text, e.msg.text);
            }
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn rel550_fts_trigger_skipped_when_search_text_unchanged() {
        let dir = std::env::temp_dir().join(format!(
            "max_rust_rel550_{}_{}",
            std::process::id(),
            SystemClock.now_millis()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("fts_skip.db");
        let store = SqliteStore::open(&db_path).await.unwrap();

        // Install a test-only audit counter fired strictly on `UPDATE OF search_text`.
        sqlx::query("CREATE TABLE _fts_audit (hits INTEGER NOT NULL)")
            .execute(&store.pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO _fts_audit (hits) VALUES (0)")
            .execute(&store.pool)
            .await
            .unwrap();
        sqlx::query(
            "CREATE TRIGGER _fts_audit_tr AFTER UPDATE OF search_text ON messages BEGIN
                UPDATE _fts_audit SET hits = hits + 1;
            END",
        )
        .execute(&store.pool)
        .await
        .unwrap();

        let chat_id = 33;
        store
            .upsert_message(
                chat_id,
                &CachedMessage::sent(Message {
                    id: 1,
                    cid: None,
                    time: 1000,
                    sender: 7,
                    text: "Привет мир alpha".into(),
                    ..Default::default()
                }),
            )
            .await
            .unwrap();

        // Upsert with identical search_text but updated cid and status: trigger MUST NOT fire.
        let mut updated_meta = CachedMessage::sent(Message {
            id: 1,
            cid: Some(9001),
            time: 1000,
            sender: 7,
            text: "Привет мир alpha".into(),
            ..Default::default()
        });
        updated_meta.status = crate::cache::SendStatus::Sent;
        store.upsert_message(chat_id, &updated_meta).await.unwrap();

        let hits_before_edit: i64 = sqlx::query_scalar("SELECT hits FROM _fts_audit")
            .fetch_one(&store.pool)
            .await
            .unwrap();
        assert_eq!(
            hits_before_edit, 0,
            "AFTER UPDATE OF search_text must not fire when search_text is unchanged"
        );
        // Verify metadata update still persisted.
        let rows = store
            .list_messages_paginated(chat_id, None, 10)
            .await
            .unwrap();
        assert_eq!(rows[0].msg.cid, Some(9001));

        // Now change text: trigger MUST fire once and FTS index must reflect new term.
        store
            .upsert_message(
                chat_id,
                &CachedMessage::sent(Message {
                    id: 1,
                    cid: Some(9001),
                    time: 1000,
                    sender: 7,
                    text: "Привет мир beta".into(),
                    update_time: Some(2000),
                    ..Default::default()
                }),
            )
            .await
            .unwrap();
        let hits_after_edit: i64 = sqlx::query_scalar("SELECT hits FROM _fts_audit")
            .fetch_one(&store.pool)
            .await
            .unwrap();
        assert_eq!(hits_after_edit, 1);

        assert!(store
            .search_messages_fts("alpha", Some(chat_id), 10)
            .await
            .unwrap()
            .is_empty());
        let beta = store
            .search_messages_fts("beta", Some(chat_id), 10)
            .await
            .unwrap();
        assert_eq!(beta.len(), 1);
        assert_eq!(beta[0].message_id, 1);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
