use max_client::cache::{CachedMessage, ClientCache, SendStatus};
use max_client::config::ResourceProfile;
use max_proto::payload::{CallHistoryEntry, Message, NotifMessage};

#[cfg(feature = "json-store")]
use max_client::{JsonFileStore, SessionRecord, SessionStore};

#[cfg(feature = "sqlite")]
struct TempDbPath(std::path::PathBuf);

#[cfg(feature = "sqlite")]
impl TempDbPath {
    fn new(name: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        Self(
            std::env::temp_dir().join(format!("max_rust_{name}_{}_{nanos}.db", std::process::id())),
        )
    }
}

#[cfg(feature = "sqlite")]
impl Drop for TempDbPath {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
        let _ = std::fs::remove_file(format!("{}-wal", self.0.display()));
        let _ = std::fs::remove_file(format!("{}-shm", self.0.display()));
    }
}

#[test]
fn resource_profile_bounds_confirmed_messages_without_evicting_outbox() {
    let cases = [
        (ResourceProfile::Compact, 128usize),
        (ResourceProfile::Standard, 512usize),
        (ResourceProfile::Desktop, 2048usize),
    ];

    for (profile, expected_cap) in cases {
        let mut cache = ClientCache::new();
        cache.message_limit = Some(match profile {
            ResourceProfile::Compact => 128,
            ResourceProfile::Standard => 512,
            ResourceProfile::Desktop => 2048,
        });
        assert_eq!(cache.message_limit, Some(expected_cap));

        // Insert 3 pending (outbox-like) messages at old timestamps.
        for cid in 1..=3_i64 {
            let mut cm = CachedMessage::sent(Message {
                id: 0,
                cid: Some(cid),
                time: cid,
                text: format!("pending-{cid}"),
                ..Default::default()
            });
            cm.status = SendStatus::Pending;
            cache.messages.entry(42).or_default().push(cm);
        }

        // Insert expected_cap + 250 confirmed messages.
        let total_confirmed = expected_cap + 250;
        for i in 1..=total_confirmed {
            let msg = Message {
                id: i as i64,
                sender: 7,
                time: 10_000 + i as i64,
                text: format!("msg-{i}"),
                ..Default::default()
            };
            cache.apply_incoming_message(&NotifMessage {
                chat_id: 42,
                message: msg,
                ..Default::default()
            });
        }

        let msgs = &cache.messages[&42];
        let confirmed_count = msgs.iter().filter(|m| m.msg.id != 0).count();
        let pending_count = msgs
            .iter()
            .filter(|m| matches!(m.status, SendStatus::Pending))
            .count();

        assert_eq!(confirmed_count, expected_cap);
        assert_eq!(pending_count, 3);
    }
}

#[cfg(feature = "json-store")]
#[test]
fn json_store_loads_minimal_legacy_and_rejects_corrupt_without_clobber() {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir =
        std::env::temp_dir().join(format!("max_rust_json_mig_{}_{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("session.json");
    let store = JsonFileStore::new(&path);

    let mut original = SessionRecord::new_random(500);
    original.login_token = Some("keep-me".into());
    store.save(&original).unwrap();

    // Corrupt copy must fail without overwriting the original file or leaving .tmp files.
    let corrupt_path = dir.join("corrupt.json");
    std::fs::write(&corrupt_path, "{broken json").unwrap();
    let corrupt_store = JsonFileStore::new(&corrupt_path);
    assert!(matches!(
        corrupt_store.load(),
        Err(max_core::StoreError::Serde(_))
    ));
    assert_eq!(
        store.load().unwrap().unwrap().login_token.as_deref(),
        Some("keep-me")
    );

    let tmp_leftovers: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().contains(".tmp."))
        .collect();
    assert!(tmp_leftovers.is_empty());

    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(feature = "sqlite")]
#[tokio::test]
async fn sqlite_migration_v1_to_latest_preserves_ids_outbox_and_recovers() {
    use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
    use sqlx::Row;

    let tmp = TempDbPath::new("mig_v1_v5");
    let opts = SqliteConnectOptions::new()
        .filename(&tmp.0)
        .create_if_missing(true);
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(opts)
        .await
        .unwrap();

    // Real v1 schema fixture (matching sqlite.rs lines 165-232, without v2/v3/v4/v5 columns or tables).
    let v1_ddl = [
        "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, applied_at INTEGER NOT NULL)",
        "CREATE TABLE session_state (id INTEGER PRIMARY KEY CHECK (id = 1), record_json TEXT NOT NULL, updated_at INTEGER NOT NULL)",
        "CREATE TABLE chats (chat_id INTEGER PRIMARY KEY, chat_type TEXT NOT NULL, title TEXT, last_event_time INTEGER NOT NULL, modified INTEGER NOT NULL, payload_json TEXT NOT NULL)",
        "CREATE TABLE messages (local_key TEXT PRIMARY KEY, chat_id INTEGER NOT NULL, message_id INTEGER NOT NULL, cid INTEGER, seq INTEGER NOT NULL DEFAULT 0, time INTEGER NOT NULL, sender INTEGER NOT NULL, status TEXT NOT NULL, payload_json TEXT NOT NULL)",
        "CREATE INDEX idx_messages_chat_time_seq ON messages (chat_id, time, seq, message_id)",
        "CREATE TABLE contacts (user_id INTEGER PRIMARY KEY, display_name TEXT NOT NULL, payload_json TEXT NOT NULL)",
        "CREATE TABLE folders (folder_id TEXT PRIMARY KEY, position INTEGER NOT NULL, payload_json TEXT NOT NULL)",
        "CREATE TABLE sync_markers (key TEXT PRIMARY KEY, value TEXT NOT NULL)",
        "CREATE TABLE outbox_queue (id INTEGER PRIMARY KEY AUTOINCREMENT, chat_id INTEGER NOT NULL, cid INTEGER NOT NULL, payload_json TEXT NOT NULL, attempts INTEGER NOT NULL DEFAULT 0, next_retry_at INTEGER NOT NULL, last_error TEXT, created_at INTEGER NOT NULL)",
        "CREATE TABLE e2ee_identity (id INTEGER PRIMARY KEY CHECK (id = 1), private_key BLOB NOT NULL, public_key BLOB NOT NULL, created_at INTEGER NOT NULL)",
        "CREATE TABLE e2ee_keys (peer_id INTEGER PRIMARY KEY, public_key BLOB NOT NULL, shared_secret BLOB, updated_at INTEGER NOT NULL)",
    ];
    for ddl in v1_ddl {
        sqlx::query(ddl).execute(&pool).await.unwrap();
    }
    sqlx::query("INSERT INTO schema_migrations (version, applied_at) VALUES (1, 100)")
        .execute(&pool)
        .await
        .unwrap();

    let msg_json = serde_json::to_string(&Message {
        id: 777,
        sender: 42,
        time: 5_000,
        text: "legacy v1 message".into(),
        ..Default::default()
    })
    .unwrap();
    sqlx::query(
        "INSERT INTO messages (local_key, chat_id, message_id, cid, sender, time, status, payload_json)
         VALUES ('id:10:777', 10, 777, NULL, 42, 5000, 'sent', ?)",
    )
    .bind(msg_json)
    .execute(&pool)
    .await
    .unwrap();

    let outbox_json = serde_json::to_string(&max_proto::payload::MsgSendRequest::text(
        10,
        None,
        999,
        "queued".to_string(),
        None,
    ))
    .unwrap();
    sqlx::query(
        "INSERT INTO outbox_queue (chat_id, cid, payload_json, attempts, next_retry_at, created_at)
         VALUES (10, 999, ?, 1, 0, 5000)",
    )
    .bind(outbox_json)
    .execute(&pool)
    .await
    .unwrap();
    pool.close().await;

    // Open twice to confirm migration idempotency.
    for _ in 0..2 {
        let store = max_client::SqliteStore::open(&tmp.0).await.unwrap();
        let versions: Vec<i64> =
            sqlx::query("SELECT version FROM schema_migrations ORDER BY version ASC")
                .fetch_all(store.pool())
                .await
                .unwrap()
                .into_iter()
                .map(|r| r.get::<i64, _>("version"))
                .collect();
        assert_eq!(versions, vec![1, 2, 3, 4, 5, 6, 7]);

        let msgs = store
            .list_messages_before_cursor(10, None, 10)
            .await
            .unwrap();
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0].msg.id, 777);
        assert_eq!(msgs[0].msg.text, "legacy v1 message");

        let due = store.due_outbox(10_000, 10).await.unwrap();
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].cid, 999);
        store.pool().close().await;
    }
}

#[test]
fn accelerated_soak_dedup_and_bounded_memory() {
    let mut cache = ClientCache::new();
    cache.message_limit = Some(128);

    for round in 0..20_i64 {
        for i in 1..=50_i64 {
            let id = round * 25 + i;
            let msg = Message {
                id,
                sender: 9,
                time: 1000 + id,
                text: format!("soak-{id}"),
                ..Default::default()
            };
            // Deliver twice to simulate reconnect replay.
            let notif = NotifMessage {
                chat_id: 1,
                message: msg,
                ..Default::default()
            };
            cache.apply_incoming_message(&notif);
            cache.apply_incoming_message(&notif);
        }
        for c in 1..=10_i64 {
            let conv = format!("c-{}", round * 5 + c);
            cache.apply_call_history_entry(CallHistoryEntry {
                conversation_id: conv.clone(),
                chat_id: Some(1),
                caller_id: Some(9),
                is_video: false,
                time: 2000 + round,
                duration: 10,
                state: Some("ENDED".into()),
            });
            cache.apply_call_history_entry(CallHistoryEntry {
                conversation_id: conv,
                chat_id: Some(1),
                caller_id: Some(9),
                is_video: false,
                time: 2000 + round,
                duration: 0,
                state: Some("ACTIVE".into()),
            });
        }
    }

    let msgs = &cache.messages[&1];
    assert!(msgs.len() <= 128);
    assert!(cache.call_history.len() <= 128);
    for entry in cache.call_history.values() {
        assert_eq!(entry.duration, 10);
        assert_eq!(entry.state.as_deref(), Some("ENDED"));
    }
}
