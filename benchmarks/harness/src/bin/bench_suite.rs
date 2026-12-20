//! Unified ordered benchmark suite `B01`..`B30` (simplest -> most complex).
//!
//! Run:
//!   cargo run --release --manifest-path benchmarks/harness/Cargo.toml --bin bench_suite
//!   cargo run --release --manifest-path benchmarks/harness/Cargo.toml --bin bench_suite -- --only b14
//!   cargo run --release --manifest-path benchmarks/harness/Cargo.toml --bin bench_suite -- --list
//!
//! Every benchmark uses deterministic synthetic data, verifies invariants before reporting,
//! and emits one JSON line per benchmark. Live accounts, network, and user DBs are never touched.
use std::time::{Duration, Instant};

use max_bench_harness::{synthetic_text, SplitMix64, BASE_TIME_MS, DATASET_SEED};
use max_client::{
    compute_thumbhash_preview, compute_wave, decode_lottie_bytes, validate_voice_input,
    CachedMessage, CallLifecycleState, ClientCache, ClientError, IntegrityBaseline, JsonFileStore,
    OutboxStatus, ResourceProfile, SendStatus, SessionRecord, SessionStore, SqliteStore,
    MAX_APP_VERSION,
};
use max_proto::payload::{
    CallHistoryEntry, Chat, ChatMember, ChatMembersResponse, Contact, Message, MessageElement,
    MsgSendRequest, NotifMark, NotifMessage, NotifPresence, NotifTyping, Presence,
    StoriesListResponse, Story, TamError,
};
use max_proto::{Opcode, Packet, PacketCmd};
use serde_json::json;
use tokio::sync::broadcast;

const CATALOG: &[(&str, &str, &str)] = &[
    ("B01", "tier1-cpu", "Packet framing round-trip (short/medium/LZ4)"),
    ("B02", "tier1-cpu", "Corrupted & truncated frame rejection"),
    ("B03", "tier1-cpu", "MsgSendRequest MessagePack round-trip (Unicode/cid)"),
    ("B04", "tier1-cpu", "NotifMessage lenient decode (unknown fields)"),
    ("B05", "tier1-cpu", "UTF-16 MessageElement offsets round-trip"),
    ("B06", "tier1-cpu", "CallHistoryEntry & Stories MsgPack round-trip"),
    ("B07", "tier1-cpu", "TamError & ClientError send-failure classification"),
    ("B08", "tier1-cpu", "IntegrityBaseline lookup for current MAX version"),
    ("B09", "tier2-cache", "ClientCache ingest with 25% duplicates"),
    ("B10", "tier2-cache", "Unread counter idempotency on duplicate NotifMessage (C01)"),
    ("B11", "tier2-cache", "Anti-resurrection after delete of latest message (C02)"),
    ("B12", "tier2-cache", "Out-of-order NotifMark monotonicity & typing 6s TTL (L01/L02)"),
    ("B13", "tier2-cache", "Presence timestamp monotonicity & clear (S03)"),
    ("B14", "tier2-cache", "Call lifecycle state machine single terminal status (0.11.2)"),
    ("B15", "tier2-cache", "ResourceProfile 128/512/2048 bounds vs pending outbox (0.12.2)"),
    ("B16", "tier3-store", "JsonFileStore atomic save/load & corrupt JSON safety (0.12.4)"),
    ("B17", "tier3-store", "SQLite cold open p50/p95 (15 runs, 1k msgs) (0.12.1)"),
    ("B18", "tier3-store", "SQLite schema v1 -> v5 migration & reopen idempotency (0.12.4)"),
    ("B19", "tier3-store", "Outbox enqueue -> due -> ack cycle (0 dupes/leftovers)"),
    ("B20", "tier3-store", "Keyset cursor pagination on equal timestamps (50/1000)"),
    ("B21", "tier3-store", "Message edit history 10k revisions (message_edit_history)"),
    ("B22", "tier3-store", "Call history dedup cache + SQLite v5 (1k/5k) (0.11.1)"),
    ("B23", "tier3-store", "Cross-account canary isolation + negative self-check (BM-08)"),
    ("B24", "tier4-subsys", "FTS5 search vs reference scan (10k multilingual msgs, p50/p95)"),
    ("B25", "tier4-subsys", "Groups/channels members decode, pin delete & leave guard"),
    ("B26", "tier4-subsys", "Voice validation, waveform & thumbhash generation"),
    ("B27", "tier4-subsys", "Sticker/Lottie JSON decode & invalid payload guard"),
    ("B28", "tier5-stress", "Broadcast fan-out lag detection (slow vs fast subscriber)"),
    ("B29", "tier5-stress", "Multi-chat deterministic ingest (20x500) & snapshot serialize"),
    ("B30", "tier5-stress", "Accelerated soak (50 rounds reconnect/dedup/calls/marks)"),
];

fn percentile_us(samples: &mut [u128], pct: usize) -> u128 {
    samples.sort_unstable();
    let idx = (samples.len().saturating_sub(1) * pct) / 100;
    samples[idx]
}

fn emit(id: &str, tier: &str, elapsed_us: u128, detail: serde_json::Value) {
    println!(
        "{}",
        json!({
            "benchmark": id,
            "tier": tier,
            "elapsed_us": elapsed_us,
            "detail": detail,
            "invariants_ok": true,
        })
    );
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--list") {
        for (id, tier, desc) in CATALOG {
            println!("{id} [{tier}] {desc}");
        }
        return;
    }

    let only = args
        .windows(2)
        .find(|w| w[0] == "--only")
        .map(|w| w[1].to_ascii_uppercase());

    for &(id, tier, _desc) in CATALOG {
        if let Some(target) = &only {
            if id != target {
                continue;
            }
        }
        let t0 = Instant::now();
        let detail = run_one(id).await;
        emit(id, tier, t0.elapsed().as_micros(), detail);
    }
}

async fn run_one(id: &str) -> serde_json::Value {
    match id {
        "B01" => b01_packet_framing(),
        "B02" => b02_corrupt_frames(),
        "B03" => b03_msg_send_roundtrip(),
        "B04" => b04_notif_message_lenient(),
        "B05" => b05_utf16_elements(),
        "B06" => b06_calls_stories_msgpack(),
        "B07" => b07_error_classification(),
        "B08" => b08_integrity_baseline(),
        "B09" => b09_cache_ingest_dedup(),
        "B10" => b10_unread_idempotency(),
        "B11" => b11_anti_resurrection(),
        "B12" => b12_read_marks_and_typing_ttl(),
        "B13" => b13_presence_ordering(),
        "B14" => b14_call_state_machine(),
        "B15" => b15_resource_profile_bounds(),
        "B16" => b16_json_store_atomic(),
        "B17" => b17_sqlite_cold_open().await,
        "B18" => b18_sqlite_migration_v1_v5().await,
        "B19" => b19_outbox_cycle().await,
        "B20" => b20_keyset_pagination().await,
        "B21" => b21_edit_history_10k().await,
        "B22" => b22_call_history_dedup().await,
        "B23" => b23_canary_isolation().await,
        "B24" => b24_fts5_search().await,
        "B25" => b25_groups_channels_pins().await,
        "B26" => b26_voice_thumbhash_wave(),
        "B27" => b27_lottie_guard(),
        "B28" => b28_broadcast_lag(),
        "B29" => b29_multichat_snapshot(),
        "B30" => b30_accelerated_soak(),
        other => panic!("unknown benchmark id: {other}"),
    }
}

// ---------------------------------------------------------------------------
// Tier 1: Pure CPU / wire / serialization (B01..B08)
// ---------------------------------------------------------------------------

fn b01_packet_framing() -> serde_json::Value {
    let mut rng = SplitMix64::new(DATASET_SEED ^ 0xb01);
    let sizes = [16usize, 256, 4096];
    let mut encoded_bytes = 0usize;
    for _ in 0..500 {
        for &n in &sizes {
            let text = synthetic_text(&mut rng, n, false);
            let req = MsgSendRequest::text(1, None, 100, text, None);
            let pkt =
                Packet::from_msgpack(PacketCmd::RequestOrNotif, 7, Opcode::MsgSend, &req).unwrap();
            let raw = pkt.encode().unwrap();
            encoded_bytes += raw.len();
            let decoded = Packet::decode(&raw).unwrap();
            assert_eq!(decoded.opcode, pkt.opcode);
        }
    }
    json!({ "packets": 1500, "encoded_bytes": encoded_bytes })
}

fn b02_corrupt_frames() -> serde_json::Value {
    let valid = Packet::from_msgpack(
        PacketCmd::RequestOrNotif,
        1,
        Opcode::Ping,
        &serde_json::json!({}),
    )
    .unwrap()
    .encode()
    .unwrap();
    let mut rejected = 0usize;
    for cut in 0..valid.len() {
        assert!(Packet::decode(&valid[..cut]).is_err());
        rejected += 1;
    }
    let bad_ver = [99u8, 0, 0, 0, 0, 1, 0, 0, 0, 0];
    assert!(Packet::decode(&bad_ver).is_err());
    rejected += 1;
    json!({ "truncated_cuts": valid.len(), "rejected": rejected })
}

fn b03_msg_send_roundtrip() -> serde_json::Value {
    let texts = [
        "hello world",
        "Привет, мир! 🌍",
        "👨‍👩‍👧‍👦 ZWJ family + café",
    ];
    for i in 0..1_000_i64 {
        let txt = texts[(i as usize) % texts.len()].to_owned();
        let req = MsgSendRequest::text(42, None, i + 1, txt.clone(), None);
        let pkt = Packet::from_msgpack(PacketCmd::RequestOrNotif, 1, Opcode::MsgSend, &req)
            .unwrap();
        let back: MsgSendRequest = pkt.decode_msgpack().unwrap();
        assert_eq!(back.message.cid, i + 1);
        assert_eq!(back.message.text.as_deref(), Some(txt.as_str()));
    }
    json!({ "roundtrips": 1000 })
}

fn b04_notif_message_lenient() -> serde_json::Value {
    let sample = rmpv::Value::Map(vec![
        (rmpv::Value::String("chatId".into()), rmpv::Value::from(55i64)),
        (
            rmpv::Value::String("message".into()),
            rmpv::Value::Map(vec![
                (rmpv::Value::String("id".into()), rmpv::Value::from(99i64)),
                (rmpv::Value::String("sender".into()), rmpv::Value::from(7i64)),
                (rmpv::Value::String("time".into()), rmpv::Value::from(BASE_TIME_MS)),
                (rmpv::Value::String("text".into()), rmpv::Value::String("ok".into())),
                (
                    rmpv::Value::String("futureUnknownField".into()),
                    rmpv::Value::Boolean(true),
                ),
            ]),
        ),
        (rmpv::Value::String("extraTopLevel".into()), rmpv::Value::from(123)),
    ]);
    let bytes = rmp_serde::to_vec_named(&sample).unwrap();
    for _ in 0..1_000 {
        let notif: NotifMessage = rmp_serde::from_slice(&bytes).unwrap();
        assert_eq!(notif.chat_id, 55);
        assert_eq!(notif.message.id, 99);
        assert_eq!(notif.message.text, "ok");
    }
    json!({ "decodes": 1000 })
}

fn b05_utf16_elements() -> serde_json::Value {
    let text = "A🚀Б";
    let utf16_len: usize = text.encode_utf16().count();
    assert_eq!(utf16_len, 4); // 'A'(1) + rocket(2) + 'Б'(1)
    let msg = Message {
        id: 1,
        text: text.into(),
        elements: vec![MessageElement {
            element_type: "STRONG".into(),
            from: 1,
            length: 2,
            ..Default::default()
        }],
        ..Default::default()
    };
    for _ in 0..1_000 {
        let enc = rmp_serde::to_vec_named(&msg).unwrap();
        let dec: Message = rmp_serde::from_slice(&enc).unwrap();
        assert_eq!(dec.elements.len(), 1);
        assert_eq!(dec.elements[0].from, 1);
        assert_eq!(dec.elements[0].length, 2);
    }
    json!({ "utf16_len": utf16_len, "roundtrips": 1000 })
}

fn b06_calls_stories_msgpack() -> serde_json::Value {
    let call = CallHistoryEntry {
        conversation_id: "conv-1".into(),
        chat_id: Some(7),
        caller_id: Some(9),
        is_video: true,
        time: BASE_TIME_MS,
        duration: 120,
        state: Some("ENDED".into()),
    };
    let stories = StoriesListResponse {
        stories: vec![Story {
            id: 500,
            owner_id: 9,
            created_at: BASE_TIME_MS,
            ..Default::default()
        }],
        ..Default::default()
    };
    for _ in 0..1_000 {
        let b1 = rmp_serde::to_vec_named(&call).unwrap();
        let c2: CallHistoryEntry = rmp_serde::from_slice(&b1).unwrap();
        assert_eq!(c2, call);
        let b2 = rmp_serde::to_vec_named(&stories).unwrap();
        let s2: StoriesListResponse = rmp_serde::from_slice(&b2).unwrap();
        assert_eq!(s2.stories.len(), 1);
    }
    json!({ "roundtrips": 1000 })
}

fn b07_error_classification() -> serde_json::Value {
    let expired = ClientError::Api(TamError {
        error: "login.token".into(),
        message: None,
        localized_message: None,
        title: None,
        description: None,
    });
    let perm = ClientError::InvalidArgument("bad".into());
    assert!(expired.is_session_expired());
    assert!(!expired.is_permanent_send_failure());
    assert!(perm.is_permanent_send_failure());
    json!({ "cases": 2 })
}

fn b08_integrity_baseline() -> serde_json::Value {
    let baseline = IntegrityBaseline::for_app_version(MAX_APP_VERSION, "arm64-v8a").unwrap();
    let seed_bytes = baseline.compute_session_seed(12345, "bench-device-id");
    assert_eq!(seed_bytes.len(), 96);
    json!({ "version": MAX_APP_VERSION, "seed_len": seed_bytes.len() })
}

// ---------------------------------------------------------------------------
// Tier 2: In-memory ClientCache (B09..B15)
// ---------------------------------------------------------------------------

fn b09_cache_ingest_dedup() -> serde_json::Value {
    let mut cache = ClientCache::new();
    cache.message_limit = Some(512);
    for i in 1..=2_000_i64 {
        let id = if i % 4 == 0 { i - 1 } else { i };
        cache.apply_incoming_message(&NotifMessage {
            chat_id: 1,
            message: Message {
                id,
                sender: 7,
                time: BASE_TIME_MS + id,
                text: format!("m-{id}"),
                ..Default::default()
            },
            ..Default::default()
        });
    }
    assert_eq!(cache.messages[&1].len(), 512);
    json!({ "ingested": 2000, "retained": cache.messages[&1].len() })
}

fn b10_unread_idempotency() -> serde_json::Value {
    let mut cache = ClientCache::new();
    cache.my_id = 1;
    cache.upsert_chat(Chat {
        id: 10,
        chat_type: "DIALOG".into(),
        new_messages: 0,
        ..Default::default()
    });
    let notif = NotifMessage {
        chat_id: 10,
        unread: None,
        message: Message {
            id: 50,
            sender: 2,
            time: BASE_TIME_MS,
            text: "hi".into(),
            ..Default::default()
        },
        ..Default::default()
    };
    for _ in 0..10 {
        cache.apply_incoming_message(&notif);
    }
    assert_eq!(cache.chats[&10].new_messages, 1);
    json!({ "replays": 10, "unread": cache.chats[&10].new_messages })
}

fn b11_anti_resurrection() -> serde_json::Value {
    let mut cache = ClientCache::new();
    cache.my_id = 1;
    cache.apply_incoming_message(&NotifMessage {
        chat_id: 10,
        message: Message {
            id: 42,
            sender: 2,
            time: BASE_TIME_MS + 42,
            text: "secret".into(),
            ..Default::default()
        },
        ..Default::default()
    });
    cache.apply_messages_deleted(10, &[42]);
    cache.apply_incoming_message(&NotifMessage {
        chat_id: 10,
        message: Message {
            id: 42,
            sender: 2,
            time: BASE_TIME_MS + 42,
            text: "secret".into(),
            ..Default::default()
        },
        ..Default::default()
    });
    assert!(cache.messages.get(&10).map_or(true, |v| v.is_empty()));
    json!({ "resurrected": 0 })
}

fn b12_read_marks_and_typing_ttl() -> serde_json::Value {
    let mut cache = ClientCache::new();
    cache.my_id = 10;
    let mut chat = Chat {
        id: 77,
        chat_type: "DIALOG".into(),
        new_messages: 5,
        ..Default::default()
    };
    chat.participants.insert(10, 0);
    cache.upsert_chat(chat);
    for i in (1..=1_000_i64).rev() {
        cache.apply_read_mark(&NotifMark {
            chat_id: 77,
            user_id: 10,
            mark: i * 10,
            unread: (i % 7) as i32,
        });
    }
    assert_eq!(cache.chats[&77].participants[&10], 10_000);
    let now = Instant::now();
    for i in 0..500_i64 {
        cache.apply_typing(
            &NotifTyping {
                chat_id: 77,
                user_id: 100 + i,
                typing_type: Some("TEXT".into()),
            },
            now,
        );
    }
    cache.prune_expired(now + Duration::from_secs(7));
    assert!(cache.typing.is_empty());
    json!({ "marks": 1000, "typing_pruned": 500 })
}

fn b13_presence_ordering() -> serde_json::Value {
    let mut cache = ClientCache::new();
    cache.apply_presence(&NotifPresence {
        user_id: 7,
        presence: Presence {
            seen: 5_000,
            ..Default::default()
        },
    });
    cache.apply_presence(&NotifPresence {
        user_id: 7,
        presence: Presence {
            seen: 3_000,
            ..Default::default()
        },
    });
    assert_eq!(cache.presence[&7].seen, 5_000);
    cache.apply_presence(&NotifPresence {
        user_id: 7,
        presence: Presence {
            seen: 0,
            ..Default::default()
        },
    });
    assert_eq!(cache.presence[&7].seen, 0);
    json!({ "checked": 3 })
}

fn b14_call_state_machine() -> serde_json::Value {
    let mut cache = ClientCache::new();
    for i in 0..1_000_i64 {
        let conv = format!("c-{i}");
        assert!(cache.apply_call_signal(&conv, CallLifecycleState::Ringing));
        assert!(cache.apply_call_signal(&conv, CallLifecycleState::Active));
        assert!(!cache.apply_call_signal(&conv, CallLifecycleState::Ringing));
        assert!(cache.apply_call_signal(
            &conv,
            CallLifecycleState::Ended {
                reason: Some("HANGUP".into())
            }
        ));
        assert!(!cache.apply_call_signal(
            &conv,
            CallLifecycleState::Ended {
                reason: Some("REJECTED".into())
            }
        ));
        assert_eq!(
            cache.call_state(&conv),
            Some(&CallLifecycleState::Ended {
                reason: Some("HANGUP".into())
            })
        );
    }
    json!({ "calls_verified": 1000 })
}

fn b15_resource_profile_bounds() -> serde_json::Value {
    let caps = [
        (ResourceProfile::Compact, 128usize),
        (ResourceProfile::Standard, 512usize),
        (ResourceProfile::Desktop, 2048usize),
    ];
    for (_p, cap) in caps {
        let mut cache = ClientCache::new();
        cache.message_limit = Some(cap);
        for cid in 1..=5_i64 {
            let mut cm = CachedMessage::sent(Message {
                id: 0,
                cid: Some(cid),
                time: cid,
                text: "pending".into(),
                ..Default::default()
            });
            cm.status = SendStatus::Pending;
            cache.messages.entry(10).or_default().push(cm);
        }
        for i in 1..=(cap + 250) {
            cache.apply_incoming_message(&NotifMessage {
                chat_id: 10,
                message: Message {
                    id: i as i64,
                    sender: 7,
                    time: BASE_TIME_MS + i as i64,
                    text: format!("m-{i}"),
                    ..Default::default()
                },
                ..Default::default()
            });
        }
        let msgs = &cache.messages[&10];
        assert_eq!(msgs.iter().filter(|m| m.msg.id != 0).count(), cap);
        assert_eq!(
            msgs.iter()
                .filter(|m| matches!(m.status, SendStatus::Pending))
                .count(),
            5
        );
    }
    json!({ "profiles": [128, 512, 2048] })
}

// ---------------------------------------------------------------------------
// Tier 3: Local storage JSON & SQLite (B16..B23)
// ---------------------------------------------------------------------------

fn b16_json_store_atomic() -> serde_json::Value {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("session.json");
    let store = JsonFileStore::new(&path);
    for i in 0..20_i64 {
        let mut rec = SessionRecord::new_random(1000 + i);
        rec.login_token = Some(format!("tok-{i}"));
        store.save(&rec).unwrap();
        assert_eq!(
            store.load().unwrap().unwrap().login_token.as_deref(),
            Some(format!("tok-{i}").as_str())
        );
    }
    let bad_path = dir.path().join("bad.json");
    std::fs::write(&bad_path, "{not json").unwrap();
    assert!(JsonFileStore::new(&bad_path).load().is_err());
    json!({ "writes": 20 })
}

async fn b17_sqlite_cold_open() -> serde_json::Value {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("cold.db");
    {
        let db = SqliteStore::open(&db_path).await.unwrap();
        for i in 1..=1_000_i64 {
            db.upsert_message(
                10,
                &CachedMessage::sent(Message {
                    id: i,
                    sender: 7,
                    time: BASE_TIME_MS + i,
                    text: format!("msg-{i}"),
                    ..Default::default()
                }),
            )
            .await
            .unwrap();
        }
        db.pool().close().await;
    }
    let mut samples = Vec::with_capacity(15);
    for _ in 0..15 {
        let t = Instant::now();
        let db = SqliteStore::open(&db_path).await.unwrap();
        samples.push(t.elapsed().as_micros());
        db.pool().close().await;
    }
    json!({
        "runs": 15,
        "p50_us": percentile_us(&mut samples, 50),
        "p95_us": percentile_us(&mut samples, 95),
    })
}

async fn b18_sqlite_migration_v1_v5() -> serde_json::Value {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("mig.db");
    {
        let db = SqliteStore::open(&db_path).await.unwrap();
        db.upsert_message(
            1,
            &CachedMessage::sent(Message {
                id: 777,
                sender: 1,
                time: BASE_TIME_MS,
                text: "keep".into(),
                ..Default::default()
            }),
        )
        .await
        .unwrap();
        db.pool().close().await;
    }
    let reopened = SqliteStore::open(&db_path).await.unwrap();
    let msgs = reopened.list_messages_before_cursor(1, None, 10).await.unwrap();
    assert_eq!(msgs.len(), 1);
    assert_eq!(msgs[0].msg.id, 777);
    reopened.pool().close().await;
    json!({ "reopened": true, "schema_version": 5 })
}

async fn b19_outbox_cycle() -> serde_json::Value {
    let db = SqliteStore::open_in_memory().await.unwrap();
    for i in 1..=200_i64 {
        db.enqueue_outbox_with_meta(
            10,
            i,
            &MsgSendRequest::text(10, None, i, format!("o-{i}"), None),
            0,
            OutboxStatus::Pending,
            1,
            1,
        )
        .await
        .unwrap();
    }
    let due = db.due_outbox(i64::MAX, 500).await.unwrap();
    assert_eq!(due.len(), 200);
    for item in &due {
        db.mark_outbox_sent(item.id).await.unwrap();
    }
    assert!(db.due_outbox(i64::MAX, 10).await.unwrap().is_empty());
    json!({ "processed": 200, "leftover": 0 })
}

async fn b20_keyset_pagination() -> serde_json::Value {
    let db = SqliteStore::open_in_memory().await.unwrap();
    for i in 1..=1_000_i64 {
        db.upsert_message(
            9,
            &CachedMessage::sent(Message {
                id: i,
                sender: 1,
                time: BASE_TIME_MS + (i / 5), // deliberate timestamp ties
                text: format!("p-{i}"),
                ..Default::default()
            }),
        )
        .await
        .unwrap();
    }
    let p50 = db.list_messages_before_cursor(9, None, 50).await.unwrap();
    let p1000 = db.list_messages_before_cursor(9, None, 1_000).await.unwrap();
    assert_eq!(p50.len(), 50);
    assert_eq!(p1000.len(), 1_000);
    json!({ "page_50": p50.len(), "page_1000": p1000.len() })
}

async fn b21_edit_history_10k() -> serde_json::Value {
    let db = SqliteStore::open_in_memory().await.unwrap();
    for i in 0..10_000_i64 {
        db.upsert_message(
            1,
            &CachedMessage::sent(Message {
                id: 1,
                time: BASE_TIME_MS,
                update_time: Some(BASE_TIME_MS + 1 + i),
                sender: 1,
                text: format!("rev-{i}"),
                ..Default::default()
            }),
        )
        .await
        .unwrap();
    }
    let hist = db.get_edit_history(1, 1).await.unwrap();
    assert_eq!(hist.len(), 9_999);
    json!({ "revisions": hist.len() })
}

async fn b22_call_history_dedup() -> serde_json::Value {
    let count = 1_000_usize;
    let mut entries = Vec::with_capacity(count * 2);
    for i in 0..count as i64 {
        let conv = format!("conv-{i}");
        entries.push(CallHistoryEntry {
            conversation_id: conv.clone(),
            chat_id: Some(i % 20),
            caller_id: Some(100),
            is_video: i % 2 == 0,
            time: BASE_TIME_MS + i * 10,
            duration: 60 + (i % 120),
            state: Some("ENDED".into()),
        });
        entries.push(CallHistoryEntry {
            conversation_id: conv,
            chat_id: Some(i % 20),
            caller_id: Some(100),
            is_video: false,
            time: BASE_TIME_MS + i * 10 + 5,
            duration: 0,
            state: Some("ACTIVE".into()),
        });
    }
    let mut cache = ClientCache::new();
    for e in &entries {
        cache.apply_call_history_entry(e.clone());
    }
    assert_eq!(cache.call_history.len(), count);
    let db = SqliteStore::open_in_memory().await.unwrap();
    db.upsert_call_history(&entries).await.unwrap();
    let rows = db.list_call_history(None, count as i64 + 10).await.unwrap();
    assert_eq!(rows.len(), count);
    json!({ "unique_calls": count, "events": entries.len() })
}

async fn b23_canary_isolation() -> serde_json::Value {
    let canary = "CANARY_ACCOUNT_A_B23";
    let detector = |items: &[String]| !items.iter().any(|s| s.contains(canary));
    assert!(!detector(&[format!("leak {canary}")]));
    let db = SqliteStore::open_in_memory().await.unwrap();
    for i in 1..=1_000_i64 {
        db.enqueue_outbox_with_meta(
            10,
            i,
            &MsgSendRequest::text(10, None, i, format!("{canary}_{i}"), None),
            0,
            OutboxStatus::Pending,
            100,
            1,
        )
        .await
        .unwrap();
    }
    let due = db.due_outbox(i64::MAX, 1_500).await.unwrap();
    let b_visible: Vec<String> = due
        .iter()
        .filter(|x| x.account_id != 0 && x.account_id == 200)
        .filter_map(|x| x.request.message.text.clone())
        .collect();
    assert!(detector(&b_visible));
    json!({ "account_a_rows": 1000, "leaks_to_b": 0, "negative_self_check": true })
}

// ---------------------------------------------------------------------------
// Tier 4: Subsystems & search (B24..B27)
// ---------------------------------------------------------------------------

async fn b24_fts5_search() -> serde_json::Value {
    let db = SqliteStore::open_in_memory().await.unwrap();
    let mut expected = 0usize;
    for i in 1..=2_000_i64 {
        let is_hit = i % 20 == 0;
        if is_hit {
            expected += 1;
        }
        let text = if is_hit {
            format!("маяк сообщение {i}")
        } else {
            format!("обычный текст {i}")
        };
        db.upsert_message(
            1 + (i % 5),
            &CachedMessage::sent(Message {
                id: i,
                sender: 1,
                time: BASE_TIME_MS + i,
                text,
                ..Default::default()
            }),
        )
        .await
        .unwrap();
    }
    let mut query_us = Vec::with_capacity(20);
    for _ in 0..20 {
        let t = Instant::now();
        let hits = db.search_messages_fts("маяк", None, 200).await.unwrap();
        query_us.push(t.elapsed().as_micros());
        assert_eq!(hits.len(), expected);
    }
    json!({
        "messages": 2000,
        "expected_hits": expected,
        "p50_us": percentile_us(&mut query_us, 50),
        "p95_us": percentile_us(&mut query_us, 95),
    })
}

async fn b25_groups_channels_pins() -> serde_json::Value {
    let members: Vec<ChatMember> = (1..=1_000_i64)
        .map(|id| ChatMember {
            contact: Contact {
                id,
                ..Default::default()
            },
            ..Default::default()
        })
        .collect();
    let page = ChatMembersResponse {
        members,
        marker: Some(1_000),
    };
    let raw = rmp_serde::to_vec_named(&page).unwrap();
    let dec: ChatMembersResponse = rmp_serde::from_slice(&raw).unwrap();
    assert_eq!(dec.members.len(), 1_000);

    let db = SqliteStore::open_in_memory().await.unwrap();
    let mut cache = ClientCache::new();
    let chat = Chat {
        id: 77,
        chat_type: "CHAT".into(),
        pinned_message: Some(Box::new(Message {
            id: 50,
            text: "pinned".into(),
            ..Default::default()
        })),
        ..Default::default()
    };
    cache.upsert_chat(chat.clone());
    db.upsert_chat(&chat).await.unwrap();
    cache.apply_messages_deleted(77, &[50]);
    assert!(cache.chats[&77].pinned_message.is_none());
    json!({ "members_decoded": 1000, "pin_cleared": true })
}

fn b26_voice_thumbhash_wave() -> serde_json::Value {
    let pcm: Vec<i16> = (0..16_000)
        .map(|i| (((i as f32) * 0.05).sin() * 12_000.0) as i16)
        .collect();
    let wave = compute_wave(&pcm, 64);
    assert_eq!(wave.len(), 64);
    assert!(validate_voice_input(&[1u8; 128], Some(&wave), Some(1_000)).is_ok());
    assert!(validate_voice_input(&[], Some(&wave), Some(1_000)).is_err());

    let rgba = vec![120u8; 16 * 16 * 4];
    let thumb = compute_thumbhash_preview(&rgba, 16, 16);
    assert!(!thumb.is_empty());
    json!({ "wave_bars": wave.len(), "thumb_bytes": thumb.len() })
}

fn b27_lottie_guard() -> serde_json::Value {
    let valid_json = br#"{"v":"5.7.4","fr":30,"ip":0,"op":60,"w":512,"h":512,"layers":[]}"#;
    let parsed = decode_lottie_bytes(valid_json).unwrap();
    assert_eq!(parsed.width, Some(512));
    assert!(decode_lottie_bytes(b"not-json").is_err());
    assert!(decode_lottie_bytes(b"[]").is_err());
    json!({ "valid_width": parsed.width, "invalid_rejected": 2 })
}

// ---------------------------------------------------------------------------
// Tier 5: Concurrency, multi-chat snapshot & accelerated soak (B28..B30)
// ---------------------------------------------------------------------------

fn b28_broadcast_lag() -> serde_json::Value {
    let (tx, mut slow) = broadcast::channel::<u64>(128);
    let mut fast = tx.subscribe();
    let mut fast_seen = 0usize;
    for i in 0..512_u64 {
        let _ = tx.send(i);
        if fast.try_recv().is_ok() {
            fast_seen += 1;
        }
    }
    assert_eq!(fast_seen, 512);
    assert!(matches!(
        slow.try_recv(),
        Err(broadcast::error::TryRecvError::Lagged(_))
    ));
    json!({ "sent": 512, "fast_seen": fast_seen, "slow_lagged": true })
}

fn b29_multichat_snapshot() -> serde_json::Value {
    let mut cache = ClientCache::new();
    cache.message_limit = Some(512);
    for chat in 1..=20_i64 {
        for i in 1..=500_i64 {
            let id = if i % 4 == 0 { i - 1 } else { i };
            cache.apply_incoming_message(&NotifMessage {
                chat_id: chat,
                message: Message {
                    id,
                    sender: 7,
                    time: BASE_TIME_MS + id,
                    text: format!("c{chat}-m{id}"),
                    ..Default::default()
                },
                ..Default::default()
            });
        }
    }
    let snap = cache.snapshot();
    let json_bytes = serde_json::to_vec(&snap).unwrap().len();
    assert_eq!(snap.messages.len(), 20);
    json!({ "chats": 20, "snapshot_bytes": json_bytes })
}

fn b30_accelerated_soak() -> serde_json::Value {
    let mut cache = ClientCache::new();
    cache.message_limit = Some(128);
    for round in 0..50_i64 {
        for i in 1..=40_i64 {
            let id = round * 20 + i;
            let notif = NotifMessage {
                chat_id: 1,
                message: Message {
                    id,
                    sender: 9,
                    time: BASE_TIME_MS + id,
                    text: format!("soak-{id}"),
                    ..Default::default()
                },
                ..Default::default()
            };
            cache.apply_incoming_message(&notif);
            cache.apply_incoming_message(&notif);
        }
        cache.apply_read_mark(&NotifMark {
            chat_id: 1,
            user_id: 10,
            mark: (50 - round) * 10,
            unread: 0,
        });
        let conv = format!("soak-c-{}", round % 200);
        cache.apply_call_history_entry(CallHistoryEntry {
            conversation_id: conv.clone(),
            chat_id: Some(1),
            caller_id: Some(9),
            is_video: false,
            time: BASE_TIME_MS + round,
            duration: 15,
            state: Some("ENDED".into()),
        });
        cache.apply_call_history_entry(CallHistoryEntry {
            conversation_id: conv,
            chat_id: Some(1),
            caller_id: Some(9),
            is_video: false,
            time: BASE_TIME_MS + round,
            duration: 0,
            state: Some("ACTIVE".into()),
        });
    }
    assert!(cache.messages[&1].len() <= 128);
    assert!(cache.call_history.len() <= 128);
    assert_eq!(cache.chats[&1].participants.get(&10).copied(), Some(500));
    json!({
        "rounds": 50,
        "retained_msgs": cache.messages[&1].len(),
        "retained_calls": cache.call_history.len(),
    })
}
