//! B17: standalone synthetic correctness and latency probe. No network or user files.
use std::time::Instant;

use max_bench_harness::{
    build_messaging_dataset, hex_encode, synthetic_text, SplitMix64, BASE_TIME_MS, DATASET_SEED,
};
use max_client::{CachedMessage, ClientCache, SqliteStore};
use max_proto::payload::{ContactInfoResponse, ContactListResponse, Message, Presence};
use serde_json::json;
use sha2::{Digest, Sha256};

#[tokio::main(flavor = "current_thread")]
async fn main() {
    for size in [10_000, 100_000] {
        run(size).await;
    }
}

async fn run(size: usize) {
    let mut rng = SplitMix64::new(DATASET_SEED ^ 0xb17);
    let mut digest = Sha256::new();
    let rows: Vec<_> = (1..=size)
        .map(|i| {
            let chat = 1 + (i % 7) as i64;
            let mut text = synthetic_text(&mut rng, i, false);
            if i % 13 == 0 {
                text.push_str(" маяк! 🚀 https://example.invalid/");
            }
            let message = Message {
                id: i as i64,
                time: BASE_TIME_MS + i as i64,
                sender: 42,
                text,
                ..Default::default()
            };
            digest.update(rmp_serde::to_vec_named(&(chat, &message)).unwrap());
            (chat, CachedMessage::sent(message))
        })
        .collect();
    let contacts = build_messaging_dataset(0, size / 10, 0).contacts;
    let pages: Vec<_> = contacts
        .chunks(50)
        .map(|c| {
            let page = rmp_serde::to_vec_named(&ContactInfoResponse {
                contacts: c.to_vec(),
            })
            .unwrap();
            digest.update(&page);
            page
        })
        .collect();
    let blocked = &contacts[..size / 100];
    let mut cache = ClientCache::new();
    let mut sync_us = Vec::new();
    for _ in 0..2 {
        let start = Instant::now();
        for page in &pages {
            let frame: ContactInfoResponse = rmp_serde::from_slice(page).unwrap();
            cache.apply_contacts(frame.contacts);
        }
        sync_us.push(start.elapsed().as_micros());
        assert_eq!(cache.contacts.len(), contacts.len());
        assert!(contacts
            .iter()
            .all(|c| cache.contacts.get(&c.id) == Some(c)));
    }
    let mut ids = Vec::new();
    for page in blocked.chunks(100) {
        let bytes = rmp_serde::to_vec_named(&ContactListResponse {
            contacts: page.to_vec(),
        })
        .unwrap();
        let reply: ContactListResponse = rmp_serde::from_slice(&bytes).unwrap();
        ids.extend(reply.contacts.into_iter().map(|c| c.id));
    }
    assert_eq!(ids, blocked.iter().map(|c| c.id).collect::<Vec<_>>());

    let db = SqliteStore::open_in_memory().await.unwrap();
    let start = Instant::now();
    for (chat, msg) in &rows {
        db.upsert_message(*chat, msg).await.unwrap();
    }
    let insert_ms = start.elapsed().as_millis();
    let mut queries = Vec::new();
    for scope in [None, Some(2)] {
        let expected: Vec<_> = rows
            .iter()
            .rev()
            .filter(|(chat, msg)| {
                scope.is_none_or(|id| id == *chat) && msg.msg.text.contains("маяк")
            })
            .take(50)
            .map(|(chat, msg)| (*chat, msg.msg.id))
            .collect();
        assert_eq!(expected.len(), 50);
        let mut samples = Vec::new();
        for iteration in 0..=50 {
            let start = Instant::now();
            let hits = db.search_messages_fts("Маяк*", scope, 50).await.unwrap();
            let us = start.elapsed().as_micros();
            assert_eq!(
                hits.iter()
                    .map(|r| (r.chat_id, r.message_id))
                    .collect::<Vec<_>>(),
                expected
            );
            if iteration > 0 {
                samples.push(us);
            }
        }
        samples.sort_unstable();
        queries.push(
            json!({"chat":scope,"p50_us":samples[24],"p95_us":samples[47],"samples":samples.len(),
            "result_sha256":hex_encode(&Sha256::digest(rmp_serde::to_vec(&expected).unwrap()))}),
        );
    }
    let last = (size / 13 * 13) as i64;
    let start = Instant::now();
    db.delete_messages(1 + last % 7, &[last]).await.unwrap();
    let delete_us = start.elapsed().as_micros();
    assert_eq!(
        db.search_messages_fts("маяк", None, 1).await.unwrap()[0].message_id,
        last - 13
    );
    for c in &contacts {
        cache.apply_presence_map([(
            c.id,
            Presence {
                seen: BASE_TIME_MS,
                status: None,
            },
        )]);
        cache.apply_presence_map([(
            c.id,
            Presence {
                seen: BASE_TIME_MS - 1,
                status: None,
            },
        )]);
        assert_eq!(cache.presence[&c.id].seen, BASE_TIME_MS);
        cache.apply_presence_map([(c.id, Presence::default())]);
        assert!(!cache.presence[&c.id].is_online(BASE_TIME_MS));
    }
    println!(
        "{}",
        json!({"scenario":"B17","seed":DATASET_SEED,"input_sha256":hex_encode(&digest.finalize()),
        "messages":size,"contacts":contacts.len(),"blocked":ids.len(),"contact_decode_apply_us":sync_us,
        "insert_ms":insert_ms,"delete_us":delete_us,"queries":queries})
    );
}
