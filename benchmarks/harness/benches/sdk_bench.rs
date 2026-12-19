//! Criterion benchmark suite (`BM-01`, core PR scenarios `B01`, `B03`, `B04`, `B05`, `B07`).
//!
//! Setup (dataset generation, DB pre-seeding, cache hydration) happens strictly outside
//! the timed measurement closures. Correctness verification and allocation counting run
//! in the separate `verify_and_meta` binary so they never perturb wall-time numbers.

use std::time::Duration;

use criterion::{black_box, criterion_group, criterion_main, BatchSize, Criterion, Throughput};
use max_bench_harness::{
    build_b01_dataset, build_messaging_dataset, build_seeded_cache, BASE_TIME_MS,
};
use max_client::cache::{CachedMessage, ClientCache};
use max_client::store::SqliteStore;
use max_proto::frame::Packet;
use max_proto::payload::{MsgSendRequest, NotifMessage};

fn bench_b01_protocol(c: &mut Criterion) {
    let ds_100 = build_b01_dataset(100);
    let mut group = c.benchmark_group("B01_protocol");
    group.sample_size(40);
    group.measurement_time(Duration::from_secs(3));
    group.throughput(Throughput::Elements(ds_100.notif_frames.len() as u64));

    group.bench_function("decode_100_notifs", |b| {
        b.iter(|| {
            let mut sum = 0usize;
            for wire in &ds_100.notif_frames {
                let pkt = Packet::decode(black_box(wire)).expect("decode packet");
                let notif: NotifMessage = pkt.decode_msgpack().expect("decode notif");
                sum += notif.message.text.len();
            }
            black_box(sum)
        });
    });

    group.bench_function("decode_corrupted_frame", |b| {
        b.iter(|| {
            let res = Packet::decode(black_box(&ds_100.corrupted_frame))
                .and_then(|p| p.decode_msgpack::<NotifMessage>());
            black_box(res.is_err())
        });
    });

    let roundtrip_notif = Packet::decode(&ds_100.notif_frames[0])
        .expect("decode sample")
        .decode_msgpack::<NotifMessage>()
        .expect("decode notif");
    let raw_payload = rmp_serde::to_vec_named(&roundtrip_notif).expect("serialize sample");
    group.throughput(Throughput::Bytes(raw_payload.len() as u64));
    group.bench_function("encode_packet_single", |b| {
        b.iter(|| {
            let pkt = Packet::new(
                max_proto::frame::PacketCmd::RequestOrNotif,
                1,
                max_proto::opcode::Opcode::NotifMessage,
                black_box(raw_payload.clone()),
            );
            black_box(pkt.encode().expect("encode packet"))
        });
    });

    group.finish();
}

fn bench_b05_cache(c: &mut Criterion) {
    let msg_ds = build_messaging_dataset(100, 500, 1_000);
    let seeded_cache = build_seeded_cache(&msg_ds, Some(512));

    let mut group = c.benchmark_group("B05_cache");
    group.sample_size(30);
    group.measurement_time(Duration::from_secs(3));
    group.throughput(Throughput::Elements(msg_ds.incoming_with_dups.len() as u64));

    group.bench_function("ingest_1250_with_dups", |b| {
        b.iter_batched(
            || {
                let mut cache = ClientCache::new();
                cache.my_id = 1;
                cache.message_limit = Some(512);
                for ch in &msg_ds.chats {
                    cache.upsert_chat(ch.clone());
                }
                cache
            },
            |mut cache| {
                for notif in &msg_ds.incoming_with_dups {
                    cache.apply_incoming_message(black_box(notif));
                }
                black_box(cache.messages.len())
            },
            BatchSize::LargeInput,
        );
    });

    group.throughput(Throughput::Elements(msg_ds.chats.len() as u64));
    group.bench_function("sorted_chat_ids_100", |b| {
        b.iter(|| black_box(seeded_cache.sorted_chat_ids(black_box(""))));
    });

    group.bench_function("snapshot_100_chats_1000_msgs", |b| {
        b.iter(|| black_box(seeded_cache.snapshot()));
    });

    group.finish();
}

fn bench_b07_semantics(c: &mut Criterion) {
    let msg_ds = build_messaging_dataset(100, 500, 200);
    let encoded: Vec<Vec<u8>> = msg_ds
        .send_requests
        .iter()
        .map(|r| rmp_serde::to_vec_named(r).expect("encode send req"))
        .collect();

    let mut group = c.benchmark_group("B07_semantics");
    group.sample_size(40);
    group.measurement_time(Duration::from_secs(3));
    group.throughput(Throughput::Elements(msg_ds.send_requests.len() as u64));

    group.bench_function("msg_send_roundtrip_100", |b| {
        b.iter(|| {
            let mut total = 0usize;
            for bytes in &encoded {
                let req: MsgSendRequest = rmp_serde::from_slice(black_box(bytes)).expect("decode");
                let out = rmp_serde::to_vec_named(black_box(&req)).expect("encode");
                total += out.len();
            }
            black_box(total)
        });
    });

    group.finish();
}

fn bench_b03_sqlite(c: &mut Criterion) {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("tokio runtime");

    let msg_ds = build_messaging_dataset(50, 200, 1_000);
    let tmp_dir = tempfile::tempdir().expect("tempdir");
    let read_db_path = tmp_dir.path().join("b03_read.db");

    // Pre-seed read database strictly outside the timed loop.
    // Put all 1,000 messages in chat 100 so `list_messages_paginated(100, None, 50)`
    // actually returns a full 50-row page over a 1,000-message conversation.
    let read_store = rt.block_on(async {
        let store = SqliteStore::open(&read_db_path).await.expect("open read db");
        store.upsert_chats(&msg_ds.chats).await.expect("upsert chats");
        for msg in &msg_ds.messages {
            store
                .upsert_message(100, &CachedMessage::sent(msg.clone()))
                .await
                .expect("seed msg");
        }
        store
    });

    let mut group = c.benchmark_group("B03_sqlite");
    group.sample_size(20);
    group.measurement_time(Duration::from_secs(3));

    group.bench_function("open_cold_migrate", |b| {
        b.iter_batched(
            || tempfile::tempdir().expect("tmp"),
            |dir| {
                let path = dir.path().join("cold.db");
                let store = rt.block_on(SqliteStore::open(&path)).expect("open cold");
                black_box(store);
            },
            BatchSize::SmallInput,
        );
    });

    group.bench_function("list_paginated_50_of_1000", |b| {
        b.iter(|| {
            let rows = rt
                .block_on(read_store.list_messages_paginated(100, None, 50))
                .expect("paginate");
            black_box(rows.len())
        });
    });

    group.bench_function("fts_search_1000", |b| {
        b.iter(|| {
            let hits = rt
                .block_on(read_store.search_messages_fts(black_box("привет"), None, 50))
                .expect("fts");
            black_box(hits.len())
        });
    });

    group.finish();
}

fn bench_b04_outbox(c: &mut Criterion) {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("tokio runtime");

    let msg_ds = build_messaging_dataset(20, 100, 100);
    let mut group = c.benchmark_group("B04_outbox");
    group.sample_size(20);
    group.measurement_time(Duration::from_secs(3));
    group.throughput(Throughput::Elements(20));

    group.bench_function("enqueue_due_ack_20", |b| {
        b.iter_batched(
            || {
                let dir = tempfile::tempdir().expect("tmp");
                let path = dir.path().join("outbox.db");
                let store = rt.block_on(SqliteStore::open(&path)).expect("open");
                (dir, store)
            },
            |(_dir, store)| {
                rt.block_on(async {
                    for (i, req) in msg_ds.send_requests.iter().take(20).enumerate() {
                        store
                            .enqueue_outbox(
                                req.chat_id.unwrap_or(100),
                                req.message.cid,
                                req,
                                BASE_TIME_MS + i as i64,
                            )
                            .await
                            .expect("enqueue");
                    }
                    let due = store
                        .due_outbox(BASE_TIME_MS + 10_000, 100)
                        .await
                        .expect("due");
                    for item in &due {
                        store.mark_outbox_sent(item.id).await.expect("ack");
                    }
                    black_box(due.len())
                })
            },
            BatchSize::SmallInput,
        );
    });

    group.finish();
}

criterion_group!(
    benches,
    bench_b01_protocol,
    bench_b05_cache,
    bench_b07_semantics,
    bench_b03_sqlite,
    bench_b04_outbox
);
criterion_main!(benches);
