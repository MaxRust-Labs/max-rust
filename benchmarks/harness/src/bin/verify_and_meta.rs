//! Correctness-first verification and separate allocation measurement pass (`BM-01` / `BM-02`).
//!
//! Runs OUTSIDE Criterion's timing window so allocation counting never perturbs wall-time
//! measurements. Emits canonical JSON to stdout (or `--output <path>`).

use std::alloc::{GlobalAlloc, Layout, System};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use max_bench_harness::{
    build_b01_dataset, build_messaging_dataset, build_seeded_cache, BASE_TIME_MS, DATASET_SEED,
    HARNESS_VERSION,
};
use max_client::cache::CachedMessage;
use max_client::store::SqliteStore;
use max_proto::frame::Packet;
use max_proto::payload::{MsgSendRequest, NotifMessage};
use serde::Serialize;

struct CountingAlloc;

static ALLOC_COUNT: AtomicU64 = AtomicU64::new(0);
static ALLOC_BYTES: AtomicU64 = AtomicU64::new(0);
static DEALLOC_COUNT: AtomicU64 = AtomicU64::new(0);
static LIVE_BYTES: AtomicU64 = AtomicU64::new(0);
static PEAK_LIVE_BYTES: AtomicU64 = AtomicU64::new(0);

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = System.alloc(layout);
        if !ptr.is_null() {
            let size = layout.size() as u64;
            ALLOC_COUNT.fetch_add(1, Ordering::Relaxed);
            ALLOC_BYTES.fetch_add(size, Ordering::Relaxed);
            let live = LIVE_BYTES.fetch_add(size, Ordering::Relaxed) + size;
            let mut peak = PEAK_LIVE_BYTES.load(Ordering::Relaxed);
            while live > peak {
                match PEAK_LIVE_BYTES.compare_exchange_weak(
                    peak,
                    live,
                    Ordering::Relaxed,
                    Ordering::Relaxed,
                ) {
                    Ok(_) => break,
                    Err(cur) => peak = cur,
                }
            }
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        System.dealloc(ptr, layout);
        DEALLOC_COUNT.fetch_add(1, Ordering::Relaxed);
        LIVE_BYTES.fetch_sub(layout.size() as u64, Ordering::Relaxed);
    }
}

#[derive(Debug, Clone, Serialize)]
struct AllocDelta {
    alloc_count: u64,
    alloc_bytes: u64,
    dealloc_count: u64,
    peak_live_bytes: u64,
}

fn measure_allocs<T, F: FnOnce() -> T>(f: F) -> (T, AllocDelta) {
    let before_count = ALLOC_COUNT.load(Ordering::Relaxed);
    let before_bytes = ALLOC_BYTES.load(Ordering::Relaxed);
    let before_dealloc = DEALLOC_COUNT.load(Ordering::Relaxed);
    let live_now = LIVE_BYTES.load(Ordering::Relaxed);
    PEAK_LIVE_BYTES.store(live_now, Ordering::Relaxed);

    let out = f();

    let alloc_count = ALLOC_COUNT.load(Ordering::Relaxed).saturating_sub(before_count);
    let alloc_bytes = ALLOC_BYTES.load(Ordering::Relaxed).saturating_sub(before_bytes);
    let dealloc_count = DEALLOC_COUNT.load(Ordering::Relaxed).saturating_sub(before_dealloc);
    let peak_live_bytes = PEAK_LIVE_BYTES
        .load(Ordering::Relaxed)
        .saturating_sub(live_now);

    (
        out,
        AllocDelta {
            alloc_count,
            alloc_bytes,
            dealloc_count,
            peak_live_bytes,
        },
    )
}

#[derive(Debug, Serialize)]
struct ScenarioCheck {
    ok: bool,
    details: String,
    work_units: u64,
    allocs: AllocDelta,
    extra: BTreeMap<String, u64>,
}

#[derive(Debug, Serialize)]
struct MetaReport {
    harness_version: String,
    seed: String,
    all_correct: bool,
    datasets: BTreeMap<String, String>,
    scenarios: BTreeMap<String, ScenarioCheck>,
}

fn file_len(path: &std::path::Path) -> u64 {
    std::fs::metadata(path).map(|m| m.len()).unwrap_or(0)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut output_path: Option<PathBuf> = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--output" {
            output_path = args.next().map(PathBuf::from);
        }
    }

    let b01 = build_b01_dataset(100);
    let msg_ds = build_messaging_dataset(100, 500, 1_000);

    let mut datasets = BTreeMap::new();
    datasets.insert("b01_100".to_owned(), b01.checksum.clone());
    datasets.insert("messaging_100_500_1000".to_owned(), msg_ds.checksum.clone());

    let mut scenarios = BTreeMap::new();

    // B01: Protocol encode/decode + corrupted frame explicit error check.
    let (b01_res, b01_allocs) = measure_allocs(|| {
        let mut decoded_ok = 0u64;
        let mut text_matches = true;
        for (wire, expected) in b01.notif_frames.iter().zip(b01.expected_texts.iter()) {
            let pkt = match Packet::decode(wire) {
                Ok(p) => p,
                Err(_) => return (false, decoded_ok, false, "packet decode failed".to_owned()),
            };
            let notif: NotifMessage = match pkt.decode_msgpack() {
                Ok(n) => n,
                Err(_) => return (false, decoded_ok, false, "notif decode failed".to_owned()),
            };
            if notif.message.text != *expected {
                text_matches = false;
            }
            decoded_ok += 1;
        }
        let corrupt_rejected = Packet::decode(&b01.corrupted_frame)
            .and_then(|p| p.decode_msgpack::<NotifMessage>())
            .is_err();
        let ok = decoded_ok == b01.notif_frames.len() as u64 && text_matches && corrupt_rejected;
        (
            ok,
            decoded_ok,
            corrupt_rejected,
            format!("decoded={decoded_ok}, text_matches={text_matches}, corrupt_rejected={corrupt_rejected}"),
        )
    });
    let mut b01_extra = BTreeMap::new();
    b01_extra.insert("wire_bytes".to_owned(), b01.total_wire_bytes as u64);
    b01_extra.insert("decoded_ok".to_owned(), b01_res.1);
    scenarios.insert(
        "B01_protocol".to_owned(),
        ScenarioCheck {
            ok: b01_res.0,
            details: b01_res.3,
            work_units: b01.notif_frames.len() as u64,
            allocs: b01_allocs,
            extra: b01_extra,
        },
    );

    // B05: Cache ingest with 25% duplicates, dedup invariant, sorted_chat_ids, snapshot.
    let (b05_res, b05_allocs) = measure_allocs(|| {
        let cache = build_seeded_cache(&msg_ds, Some(512));
        let mut ingest_cache = max_client::cache::ClientCache::new();
        ingest_cache.my_id = 1;
        ingest_cache.message_limit = Some(512);
        for c in &msg_ds.chats {
            ingest_cache.upsert_chat(c.clone());
        }
        for notif in &msg_ds.incoming_with_dups {
            ingest_cache.apply_incoming_message(notif);
        }
        let total_stored: usize = ingest_cache.messages.values().map(|v| v.len()).sum();
        let sorted_ids = cache.sorted_chat_ids("");
        let snap = cache.snapshot();
        let ok = total_stored == msg_ds.unique_expected_count
            && sorted_ids.len() == msg_ds.chats.len()
            && snap.chats.len() == msg_ds.chats.len();
        (
            ok,
            total_stored as u64,
            snap.chats.len() as u64,
            format!(
                "unique_stored={total_stored}/expected={}, sorted_chats={}, snapshot_chats={}",
                msg_ds.unique_expected_count,
                sorted_ids.len(),
                snap.chats.len()
            ),
        )
    });
    let mut b05_extra = BTreeMap::new();
    b05_extra.insert("unique_stored".to_owned(), b05_res.1);
    b05_extra.insert("snapshot_chats".to_owned(), b05_res.2);
    scenarios.insert(
        "B05_cache".to_owned(),
        ScenarioCheck {
            ok: b05_res.0,
            details: b05_res.3,
            work_units: msg_ds.incoming_with_dups.len() as u64,
            allocs: b05_allocs,
            extra: b05_extra,
        },
    );

    // B07: Semantics — MsgSendRequest MessagePack round-trip preserving Unicode and cid.
    let (b07_res, b07_allocs) = measure_allocs(|| {
        let mut total_bytes = 0u64;
        let mut ok = true;
        for req in &msg_ds.send_requests {
            let bytes = match rmp_serde::to_vec_named(req) {
                Ok(b) => b,
                Err(_) => return (false, 0u64, "encode failed".to_owned()),
            };
            total_bytes += bytes.len() as u64;
            let decoded: MsgSendRequest = match rmp_serde::from_slice(&bytes) {
                Ok(d) => d,
                Err(_) => return (false, total_bytes, "decode failed".to_owned()),
            };
            if decoded.message.cid != req.message.cid || decoded.message.text != req.message.text {
                ok = false;
            }
        }
        (
            ok,
            total_bytes,
            format!("roundtrip={}, total_bytes={total_bytes}", msg_ds.send_requests.len()),
        )
    });
    let mut b07_extra = BTreeMap::new();
    b07_extra.insert("encoded_bytes".to_owned(), b07_res.1);
    scenarios.insert(
        "B07_semantics".to_owned(),
        ScenarioCheck {
            ok: b07_res.0,
            details: b07_res.2,
            work_units: msg_ds.send_requests.len() as u64,
            allocs: b07_allocs,
            extra: b07_extra,
        },
    );

    // B03 & B04: SQLite storage + Outbox cycle (requires `tokio` runtime).
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;

    let tmp_dir = tempfile::tempdir()?;
    let db_path = tmp_dir.path().join("b03_b04_verify.db");
    let wal_path = tmp_dir.path().join("b03_b04_verify.db-wal");

    let (b03_res, b03_allocs) = measure_allocs(|| {
        rt.block_on(async {
            let store = match SqliteStore::open(&db_path).await {
                Ok(s) => s,
                Err(e) => return (false, 0u64, 0u64, format!("open failed: {e}")),
            };
            if let Err(e) = store.upsert_chats(&msg_ds.chats).await {
                return (false, 0, 0, format!("upsert_chats failed: {e}"));
            }
            let mut expected_fts_ids = std::collections::HashSet::new();
            let mut chat_100_count = 0usize;
            for (i, msg) in msg_ds.messages.iter().take(200).enumerate() {
                let chat_id = 100 + (i % msg_ds.chats.len()) as i64;
                if chat_id == 100 {
                    chat_100_count += 1;
                }
                if msg.text.split_whitespace().any(|w| w == "привет") {
                    expected_fts_ids.insert(msg.id);
                }
                if let Err(e) = store.upsert_message(chat_id, &CachedMessage::sent(msg.clone())).await {
                    return (false, 0, 0, format!("upsert_message failed: {e}"));
                }
            }
            let page = match store.list_messages_paginated(100, None, 50).await {
                Ok(p) => p,
                Err(e) => return (false, 0, 0, format!("list_messages_paginated failed: {e}")),
            };
            let fts = match store.search_messages_fts("привет", None, 50).await {
                Ok(h) => h,
                Err(e) => return (false, 0, 0, format!("fts failed: {e}")),
            };
            let expected_page_len = chat_100_count.min(50);
            let expected_fts_len = expected_fts_ids.len().min(50);
            let fts_ids_valid = fts.iter().all(|h| expected_fts_ids.contains(&h.message_id));
            let db_bytes = file_len(&db_path);
            let wal_bytes = file_len(&wal_path);
            let ok = page.len() == expected_page_len
                && fts.len() == expected_fts_len
                && expected_fts_len > 0
                && fts_ids_valid;
            (
                ok,
                db_bytes,
                wal_bytes,
                format!(
                    "page_len={}/{expected_page_len}, fts_hits={}/{expected_fts_len}, fts_ids_valid={fts_ids_valid}, db_bytes={db_bytes}, wal_bytes={wal_bytes}",
                    page.len(),
                    fts.len()
                ),
            )
        })
    });
    let mut b03_extra = BTreeMap::new();
    b03_extra.insert("db_bytes".to_owned(), b03_res.1);
    b03_extra.insert("wal_bytes".to_owned(), b03_res.2);
    scenarios.insert(
        "B03_sqlite".to_owned(),
        ScenarioCheck {
            ok: b03_res.0,
            details: b03_res.3,
            work_units: 200,
            allocs: b03_allocs,
            extra: b03_extra,
        },
    );

    let (b04_res, b04_allocs) = measure_allocs(|| {
        rt.block_on(async {
            let store = match SqliteStore::open(&db_path).await {
                Ok(s) => s,
                Err(e) => return (false, 0u64, format!("reopen failed: {e}")),
            };
            for (i, req) in msg_ds.send_requests.iter().enumerate() {
                let chat_id = req.chat_id.unwrap_or(100);
                let cid = req.message.cid;
                if let Err(e) = store.enqueue_outbox(chat_id, cid, req, BASE_TIME_MS + i as i64).await {
                    return (false, 0, format!("enqueue failed: {e}"));
                }
            }
            let due = match store.due_outbox(BASE_TIME_MS + 10_000, 200).await {
                Ok(d) => d,
                Err(e) => return (false, 0, format!("due_outbox failed: {e}")),
            };
            let due_count = due.len() as u64;
            for item in &due {
                if let Err(e) = store.mark_outbox_sent(item.id).await {
                    return (false, due_count, format!("mark_outbox_sent failed: {e}"));
                }
            }
            let remaining = match store.due_outbox(BASE_TIME_MS + 10_000, 200).await {
                Ok(d) => d.len(),
                Err(e) => return (false, due_count, format!("re-check failed: {e}")),
            };
            let ok = due_count == msg_ds.send_requests.len() as u64 && remaining == 0;
            (
                ok,
                due_count,
                format!("enqueued={}, due={due_count}, remaining={remaining}", msg_ds.send_requests.len()),
            )
        })
    });
    let mut b04_extra = BTreeMap::new();
    b04_extra.insert("due_processed".to_owned(), b04_res.1);
    scenarios.insert(
        "B04_outbox".to_owned(),
        ScenarioCheck {
            ok: b04_res.0,
            details: b04_res.2,
            work_units: msg_ds.send_requests.len() as u64,
            allocs: b04_allocs,
            extra: b04_extra,
        },
    );

    let all_correct = scenarios.values().all(|s| s.ok);
    let report = MetaReport {
        harness_version: HARNESS_VERSION.to_owned(),
        seed: format!("0x{DATASET_SEED:016X}"),
        all_correct,
        datasets,
        scenarios,
    };

    let json = serde_json::to_string_pretty(&report)?;
    if let Some(path) = output_path {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&path, format!("{json}\n"))?;
    } else {
        println!("{json}");
    }

    if !all_correct {
        std::process::exit(1);
    }
    Ok(())
}
