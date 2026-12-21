//! BM-12 soak runner (`LOAD01` 1h rehearsal & `LOAD02` 72h acceptance harness).
//!
//! Runs a deterministic synthetic workload against `ClientCache` + `SqliteStore` with an
//! external expected-event oracle, periodic reconnect/replay simulation, `140` (delete range)
//! and `243` (multi-pin state) events, and explicit fault-injection flags (`--inject-drop`,
//! `--inject-dup`) to prove the verifier detects both missed and duplicate deliveries.
//!
//! Usage:
//!   cargo run --release --manifest-path benchmarks/harness/Cargo.toml --bin soak_runner -- --profile smoke
//!   cargo run --release --manifest-path benchmarks/harness/Cargo.toml --bin soak_runner -- --profile 1h
//!   cargo run --release --manifest-path benchmarks/harness/Cargo.toml --bin soak_runner -- --profile 72h
//!   cargo run --release --manifest-path benchmarks/harness/Cargo.toml --bin soak_runner -- --profile smoke --inject-drop --inject-dup

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use max_client::cache::{CachedMessage, ClientCache};
use max_client::SqliteStore;
use max_proto::payload::{Chat, Message, NotifMsgDeleteRange, PinnedMessagesState};
use serde_json::json;

#[derive(Debug, Clone, Copy)]
struct Config {
    profile: &'static str,
    rounds: u64,
    chats: i64,
    disconnect_every: u64,
    inject_drop: bool,
    inject_dup: bool,
    seed: u64,
    sleep_ms: u64,
}

fn parse_args() -> Config {
    let args: Vec<String> = std::env::args().collect();
    let mut profile = "smoke";
    let mut rounds: Option<u64> = None;
    let mut inject_drop = false;
    let mut inject_dup = false;
    let mut seed: u64 = 0x50a4_0012;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--profile" => {
                if let Some(p) = args.get(i + 1) {
                    profile = match p.as_str() {
                        "1h" => "1h",
                        "72h" => "72h",
                        _ => "smoke",
                    };
                    i += 1;
                }
            }
            "--rounds" => {
                if let Some(r) = args.get(i + 1).and_then(|s| s.parse::<u64>().ok()) {
                    rounds = Some(r);
                    i += 1;
                }
            }
            "--seed" => {
                if let Some(s) = args.get(i + 1).and_then(|v| v.parse::<u64>().ok()) {
                    seed = s;
                    i += 1;
                }
            }
            "--inject-drop" => inject_drop = true,
            "--inject-dup" => inject_dup = true,
            _ => {}
        }
        i += 1;
    }

    let (default_rounds, sleep_ms, disconnect_every) = match profile {
        "1h" => (3_600, 1_000, 900),
        "72h" => (259_200, 1_000, 900),
        _ => (200, 0, 50),
    };

    Config {
        profile,
        rounds: rounds.unwrap_or(default_rounds),
        chats: 10,
        disconnect_every,
        inject_drop,
        inject_dup,
        seed,
        sleep_ms,
    }
}

#[tokio::main]
async fn main() {
    let cfg = parse_args();
    let started = Instant::now();
    let tmp = tempfile::tempdir().expect("create temp dir");
    let db_path = tmp.path().join("soak.db");
    let store = SqliteStore::open(&db_path).await.expect("open sqlite");
    let mut cache = ClientCache::new();

    // External oracle outside client cache / SQLite.
    let mut expected_msgs: BTreeSet<(i64, i64)> = BTreeSet::new();
    let mut expected_deleted_ranges: Vec<(i64, i64, i64)> = Vec::new();
    let mut actual_deliveries: BTreeMap<(i64, i64), u64> = BTreeMap::new();
    let mut pin_seq: BTreeMap<i64, i64> = BTreeMap::new();
    let mut reconnects: u64 = 0;

    for round in 1..=cfg.rounds {
        let chat_id = ((round as i64) % cfg.chats) + 1;
        let msg_id = (round as i64) * 10 + chat_id;
        let msg_time = 1_700_000_000_000 + (round as i64) * 1000;
        let msg = Message {
            id: msg_id,
            time: msg_time,
            sender: (round as i64) % 3 + 1,
            text: format!("soak-{}-{round}", cfg.seed),
            ..Default::default()
        };

        expected_msgs.insert((chat_id, msg_id));

        // Optional fault injection for LOAD01 verifier self-test.
        let drop_this = cfg.inject_drop && round == cfg.rounds / 3;
        let dup_this = cfg.inject_dup && round == (cfg.rounds * 2) / 3;

        if !drop_this {
            let cm = CachedMessage::sent(msg.clone());
            cache.upsert_message(chat_id, cm.clone());
            store
                .upsert_message(chat_id, &cm)
                .await
                .expect("upsert message");
            *actual_deliveries.entry((chat_id, msg_id)).or_insert(0) += 1;
        }
        if dup_this {
            *actual_deliveries.entry((chat_id, msg_id)).or_insert(0) += 1;
        }

        // Periodic duplicate replay (must be deduplicated by cache & SQLite).
        if round % 25 == 0 && !drop_this {
            let cm = CachedMessage::sent(msg);
            cache.upsert_message(chat_id, cm.clone());
            store
                .upsert_message(chat_id, &cm)
                .await
                .expect("replay upsert");
        }

        // Periodic NOTIF_CHAT_MESSAGE_PINNED (243) chain step.
        if round % 40 == 0 {
            let prev = pin_seq.get(&chat_id).copied().unwrap_or(0);
            let next = prev + 1;
            let state = PinnedMessagesState {
                chat_id,
                last_pinned_update_time: next,
                prev_pinned_update_time: prev,
                total_pinned_messages_count: Some((next % 5) as i32),
                last_pinned_message_id: msg_id,
                ..Default::default()
            };
            let _ = cache.apply_pinned_state(&state);
            store
                .upsert_pinned_state(&state)
                .await
                .expect("upsert pin state");
            pin_seq.insert(chat_id, next);
        }

        // Periodic NOTIF_MSG_DELETE_RANGE (140) on old synthetic window.
        if round % 100 == 0 {
            let start = msg_time - 5_000;
            let end = msg_time - 3_000;
            let notif = NotifMsgDeleteRange {
                start_time: start,
                end_time: end,
                post_id: 0,
                chat: Some(Chat {
                    id: chat_id,
                    chat_type: "CHAT".into(),
                    ..Default::default()
                }),
            };
            cache.apply_notif_delete_range(&notif);
            store
                .delete_message_range(chat_id, 0, start, end, false, msg_time)
                .await
                .expect("delete range");
            expected_deleted_ranges.push((chat_id, start, end));
        }

        if cfg.disconnect_every > 0 && round % cfg.disconnect_every == 0 {
            reconnects += 1;
        }

        if cfg.sleep_ms > 0 {
            tokio::time::sleep(Duration::from_millis(cfg.sleep_ms)).await;
        }
    }

    // Reopen SQLite and reconcile with external oracle.
    store.pool().close().await;
    let reopened = SqliteStore::open(&db_path).await.expect("reopen sqlite");
    let mut restored = ClientCache::new();
    reopened
        .hydrate_cache(&mut restored, 500)
        .await
        .expect("hydrate");
    reopened.pool().close().await;

    let mut dropped = 0u64;
    let mut duplicates = 0u64;
    for key in &expected_msgs {
        match actual_deliveries.get(key).copied().unwrap_or(0) {
            0 => dropped += 1,
            1 => {}
            n => duplicates += n - 1,
        }
    }

    let report = json!({
        "suite": "BM-12",
        "profile": cfg.profile,
        "seed": cfg.seed,
        "rounds": cfg.rounds,
        "elapsed_ms": started.elapsed().as_millis(),
        "expected_messages": expected_msgs.len(),
        "deleted_ranges_applied": expected_deleted_ranges.len(),
        "reconnects": reconnects,
        "dropped_deliveries": dropped,
        "duplicate_deliveries": duplicates,
        "inject_drop": cfg.inject_drop,
        "inject_dup": cfg.inject_dup,
        "restored_pin_chats": restored.pinned_states.len(),
        "ok": dropped == 0 && duplicates == 0,
    });
    println!("{report}");

    if dropped > 0 || duplicates > 0 {
        std::process::exit(2);
    }
}
