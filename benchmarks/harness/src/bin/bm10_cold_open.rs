//! BM-10 cold-open & migration recovery benchmark (`STORE01`).
//!
//! Creates two golden SQLite fixtures with the same 1,000 synthetic messages:
//! - legacy v1 schema (`schema_migrations = [1]`)
//! - current v7 schema (including deleted-range `140` and pinned-state `243` rows)
//!
//! Runs `pairs` alternating pairs (default: 15), copying each template to a fresh
//! file before every attempt, measuring first-open (with migration for v1) and
//! subsequent reopen separately, reconciling all message IDs and outbox rows, and
//! verifying interrupted-migration recovery plus two-account DB isolation.
//!
//! Usage:
//!   cargo run --manifest-path benchmarks/harness/Cargo.toml --bin bm10_cold_open -- --pairs 2
//!   cargo run --release --manifest-path benchmarks/harness/Cargo.toml --bin bm10_cold_open -- --pairs 15

use std::collections::BTreeSet;
use std::path::Path;
use std::time::Instant;

use max_client::cache::CachedMessage;
use max_client::SqliteStore;
use max_proto::payload::{Message, MsgSendRequest, PinnedMessagesState};
use serde_json::json;
use sqlx::sqlite::SqliteConnectOptions;
use sqlx::sqlite::SqlitePoolOptions;
use sqlx::Row;

const MESSAGE_COUNT: i64 = 1_000;
const BASE_TIME_MS: i64 = 1_700_000_000_000;
const CHAT_ID: i64 = 10;
const OUTBOX_CID: i64 = 999;

fn parse_pairs() -> usize {
    let args: Vec<String> = std::env::args().collect();
    let mut i = 1;
    while i < args.len() {
        if args[i] == "--pairs" {
            if let Some(n) = args.get(i + 1).and_then(|s| s.parse::<usize>().ok()) {
                return n.max(1);
            }
        }
        i += 1;
    }
    15
}

fn percentile_us(samples: &mut [u128], p: usize) -> u128 {
    if samples.is_empty() {
        return 0;
    }
    samples.sort_unstable();
    let idx = (samples.len() * p).saturating_sub(1) / 100;
    samples[idx.min(samples.len() - 1)]
}

async fn build_legacy_v1_template(path: &Path) {
    let opts = SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(true);
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(opts)
        .await
        .expect("create v1 template");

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
        sqlx::query(ddl).execute(&pool).await.expect("v1 ddl");
    }
    sqlx::query("INSERT INTO schema_migrations (version, applied_at) VALUES (1, 100)")
        .execute(&pool)
        .await
        .expect("v1 migration row");

    let mut tx = pool.begin().await.expect("begin v1 tx");
    for i in 1..=MESSAGE_COUNT {
        let msg_json = serde_json::to_string(&Message {
            id: i,
            sender: 42,
            time: BASE_TIME_MS + i,
            text: format!("bm10-msg-{i}"),
            ..Default::default()
        })
        .expect("serialize msg");
        sqlx::query(
            "INSERT INTO messages (local_key, chat_id, message_id, cid, sender, time, status, payload_json)
             VALUES (?, ?, ?, NULL, 42, ?, 'sent', ?)",
        )
        .bind(format!("id:{CHAT_ID}:{i}"))
        .bind(CHAT_ID)
        .bind(i)
        .bind(BASE_TIME_MS + i)
        .bind(msg_json)
        .execute(&mut *tx)
        .await
        .expect("insert v1 msg");
    }
    let outbox_json = serde_json::to_string(&MsgSendRequest::text(
        CHAT_ID,
        None,
        OUTBOX_CID,
        "bm10-queued".to_string(),
        None,
    ))
    .expect("serialize outbox");
    sqlx::query(
        "INSERT INTO outbox_queue (chat_id, cid, payload_json, attempts, next_retry_at, created_at)
         VALUES (?, ?, ?, 1, 0, ?)",
    )
    .bind(CHAT_ID)
    .bind(OUTBOX_CID)
    .bind(outbox_json)
    .bind(BASE_TIME_MS)
    .execute(&mut *tx)
    .await
    .expect("insert v1 outbox");
    tx.commit().await.expect("commit v1 tx");
    pool.close().await;
}

async fn build_current_v7_template(path: &Path) {
    let store = SqliteStore::open(path).await.expect("create v7 template");
    for i in 1..=MESSAGE_COUNT {
        store
            .upsert_message(
                CHAT_ID,
                &CachedMessage::sent(Message {
                    id: i,
                    sender: 42,
                    time: BASE_TIME_MS + i,
                    text: format!("bm10-msg-{i}"),
                    ..Default::default()
                }),
            )
            .await
            .expect("insert v7 msg");
    }
    store
        .enqueue_outbox_with_meta(
            CHAT_ID,
            OUTBOX_CID,
            &MsgSendRequest::text(CHAT_ID, None, OUTBOX_CID, "bm10-queued".to_string(), None),
            0,
            max_client::OutboxStatus::Pending,
            1,
            1,
        )
        .await
        .expect("insert v7 outbox");
    store
        .delete_message_range(CHAT_ID, 0, BASE_TIME_MS - 5_000, BASE_TIME_MS - 1_000, false, BASE_TIME_MS)
        .await
        .expect("insert v7 deleted range");
    store
        .upsert_pinned_state(&PinnedMessagesState {
            chat_id: CHAT_ID,
            last_pinned_update_time: 10,
            prev_pinned_update_time: 9,
            total_pinned_messages_count: Some(2),
            last_pinned_message_id: MESSAGE_COUNT,
            ..Default::default()
        })
        .await
        .expect("insert v7 pin state");
    store.pool().close().await;
}

async fn measure_copy(template: &Path, dst: &Path, check_v7_extras: bool) -> (u128, u128, bool) {
    std::fs::copy(template, dst).expect("copy db template");

    let t1 = Instant::now();
    let store = SqliteStore::open(dst).await.expect("first open");
    let first_open_us = t1.elapsed().as_micros();
    store.pool().close().await;

    let t2 = Instant::now();
    let store = SqliteStore::open(dst).await.expect("reopen");
    let reopen_us = t2.elapsed().as_micros();

    let versions: Vec<i64> =
        sqlx::query("SELECT version FROM schema_migrations ORDER BY version ASC")
            .fetch_all(store.pool())
            .await
            .expect("read schema_migrations")
            .into_iter()
            .map(|r| r.get::<i64, _>("version"))
            .collect();
    let msgs = store
        .list_messages_before_cursor(CHAT_ID, None, MESSAGE_COUNT + 10)
        .await
        .expect("read messages");
    let ids: BTreeSet<i64> = msgs.into_iter().map(|m| m.msg.id).collect();
    let due = store.due_outbox(i64::MAX, 10).await.expect("read outbox");

    let mut ok = versions == vec![1, 2, 3, 4, 5, 6, 7]
        && ids.len() == MESSAGE_COUNT as usize
        && ids.contains(&1)
        && ids.contains(&MESSAGE_COUNT)
        && due.len() == 1
        && due[0].cid == OUTBOX_CID;

    if check_v7_extras {
        let mut cache = max_client::cache::ClientCache::new();
        store
            .hydrate_cache(&mut cache, 20)
            .await
            .expect("hydrate v7");
        ok = ok
            && cache.deleted_ranges.contains_key(&CHAT_ID)
            && cache.pinned_states.contains_key(&CHAT_ID);
    }

    store.pool().close().await;
    let _ = std::fs::remove_file(dst);
    let _ = std::fs::remove_file(format!("{}-wal", dst.display()));
    let _ = std::fs::remove_file(format!("{}-shm", dst.display()));
    (first_open_us, reopen_us, ok)
}

async fn verify_interrupted_migration_recovery(template_v1: &Path, dir: &Path) -> bool {
    let db = dir.join("interrupted.db");
    std::fs::copy(template_v1, &db).expect("copy interrupted fixture");

    // Simulate a partial migration that added one v2 column before crashing
    // without inserting version = 2 into schema_migrations.
    {
        let opts = SqliteConnectOptions::new().filename(&db);
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(opts)
            .await
            .expect("open partial");
        let _ = sqlx::query("ALTER TABLE outbox_queue ADD COLUMN status TEXT NOT NULL DEFAULT 'pending'")
            .execute(&pool)
            .await;
        pool.close().await;
    }

    let store = SqliteStore::open(&db).await.expect("recover interrupted");
    let versions: Vec<i64> =
        sqlx::query("SELECT version FROM schema_migrations ORDER BY version ASC")
            .fetch_all(store.pool())
            .await
            .expect("read recovered versions")
            .into_iter()
            .map(|r| r.get::<i64, _>("version"))
            .collect();
    let count: i64 = sqlx::query("SELECT COUNT(*) AS cnt FROM messages")
        .fetch_one(store.pool())
        .await
        .expect("count recovered messages")
        .get("cnt");
    let due = store.due_outbox(i64::MAX, 10).await.expect("recovered outbox");
    store.pool().close().await;

    versions == vec![1, 2, 3, 4, 5, 6, 7]
        && count == MESSAGE_COUNT
        && due.len() == 1
        && due[0].cid == OUTBOX_CID
}

async fn verify_two_account_isolation(dir: &Path) -> bool {
    let db_a = dir.join("account_a.db");
    let db_b = dir.join("account_b.db");

    let store_a = SqliteStore::open(&db_a).await.expect("open account a");
    let store_b = SqliteStore::open(&db_b).await.expect("open account b");

    store_a
        .upsert_message(
            CHAT_ID,
            &CachedMessage::sent(Message {
                id: 1,
                sender: 100,
                time: BASE_TIME_MS,
                text: "secret-account-a".into(),
                ..Default::default()
            }),
        )
        .await
        .expect("insert a");
    store_b
        .upsert_message(
            CHAT_ID,
            &CachedMessage::sent(Message {
                id: 1,
                sender: 200,
                time: BASE_TIME_MS,
                text: "secret-account-b".into(),
                ..Default::default()
            }),
        )
        .await
        .expect("insert b");

    let msgs_a = store_a
        .list_messages_before_cursor(CHAT_ID, None, 10)
        .await
        .expect("list a");
    let msgs_b = store_b
        .list_messages_before_cursor(CHAT_ID, None, 10)
        .await
        .expect("list b");
    store_a.pool().close().await;
    store_b.pool().close().await;

    msgs_a.len() == 1
        && msgs_b.len() == 1
        && msgs_a[0].msg.text == "secret-account-a"
        && msgs_b[0].msg.text == "secret-account-b"
}

#[tokio::main]
async fn main() {
    let pairs = parse_pairs();
    let tmp = tempfile::tempdir().expect("tempdir");
    let template_v1 = tmp.path().join("template_v1.db");
    let template_v7 = tmp.path().join("template_v7.db");

    build_legacy_v1_template(&template_v1).await;
    build_current_v7_template(&template_v7).await;

    let mut v1_first = Vec::with_capacity(pairs);
    let mut v1_reopen = Vec::with_capacity(pairs);
    let mut v7_first = Vec::with_capacity(pairs);
    let mut v7_reopen = Vec::with_capacity(pairs);
    let mut reconciliation_ok = true;

    for pair in 0..pairs {
        let v1_copy = tmp.path().join(format!("v1_copy_{pair}.db"));
        let v7_copy = tmp.path().join(format!("v7_copy_{pair}.db"));
        if pair % 2 == 0 {
            let (f1, r1, ok1) = measure_copy(&template_v1, &v1_copy, false).await;
            let (f7, r7, ok7) = measure_copy(&template_v7, &v7_copy, true).await;
            v1_first.push(f1);
            v1_reopen.push(r1);
            v7_first.push(f7);
            v7_reopen.push(r7);
            reconciliation_ok &= ok1 && ok7;
        } else {
            let (f7, r7, ok7) = measure_copy(&template_v7, &v7_copy, true).await;
            let (f1, r1, ok1) = measure_copy(&template_v1, &v1_copy, false).await;
            v7_first.push(f7);
            v7_reopen.push(r7);
            v1_first.push(f1);
            v1_reopen.push(r1);
            reconciliation_ok &= ok1 && ok7;
        }
    }

    let interrupted_recovery_ok = verify_interrupted_migration_recovery(&template_v1, tmp.path()).await;
    let account_isolation_ok = verify_two_account_isolation(tmp.path()).await;

    let ok = reconciliation_ok && interrupted_recovery_ok && account_isolation_ok;
    let report = json!({
        "suite": "BM-10",
        "pairs": pairs,
        "messages_per_fixture": MESSAGE_COUNT,
        "os_page_cache": "warm_copy_not_dropped",
        "v1_migrate_first_open_us": {
            "raw": v1_first,
            "p50": percentile_us(&mut v1_first.clone(), 50),
            "p95": percentile_us(&mut v1_first.clone(), 95),
        },
        "v1_reopen_us": {
            "raw": v1_reopen,
            "p50": percentile_us(&mut v1_reopen.clone(), 50),
            "p95": percentile_us(&mut v1_reopen.clone(), 95),
        },
        "v7_first_open_us": {
            "raw": v7_first,
            "p50": percentile_us(&mut v7_first.clone(), 50),
            "p95": percentile_us(&mut v7_first.clone(), 95),
        },
        "v7_reopen_us": {
            "raw": v7_reopen,
            "p50": percentile_us(&mut v7_reopen.clone(), 50),
            "p95": percentile_us(&mut v7_reopen.clone(), 95),
        },
        "reconciliation_ok": reconciliation_ok,
        "interrupted_recovery_ok": interrupted_recovery_ok,
        "account_isolation_ok": account_isolation_ok,
        "ok": ok,
    });
    println!("{report}");
    if !ok {
        std::process::exit(2);
    }
}
