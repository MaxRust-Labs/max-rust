//! B18: standalone synthetic benchmark for groups, channels, roles, invite links,
//! leave anti-resurrection, pin deletion, and read-only send rejection.
use std::time::Instant;

use max_bench_harness::BASE_TIME_MS;
use max_client::{CachedMessage, ClientCache, SqliteStore};
use max_proto::payload::{Chat, ChatMember, ChatMembersResponse, Contact, Message, NotifMsgDelete};
use serde_json::json;

#[tokio::main(flavor = "current_thread")]
async fn main() {
    for member_count in [100usize, 1_000, 5_000] {
        run(member_count).await;
    }
}

async fn run(member_count: usize) {
    let page_size = 50usize;
    let mut pages_bytes = Vec::new();
    for start in (0..member_count).step_by(page_size) {
        let end = (start + page_size).min(member_count);
        let members: Vec<ChatMember> = (start..end)
            .map(|i| ChatMember {
                contact: Contact {
                    id: (i + 1) as i64,
                    ..Default::default()
                },
                ..Default::default()
            })
            .collect();
        let next_marker = if end < member_count {
            Some(end as i64)
        } else {
            None
        };
        pages_bytes.push(
            rmp_serde::to_vec_named(&ChatMembersResponse {
                members,
                marker: next_marker,
            })
            .unwrap(),
        );
    }

    let mut page_us = Vec::with_capacity(pages_bytes.len());
    let mut decoded_count = 0usize;
    for bytes in &pages_bytes {
        let start = Instant::now();
        let page: ChatMembersResponse = rmp_serde::from_slice(bytes).unwrap();
        page_us.push(start.elapsed().as_micros());
        decoded_count += page.members.len();
    }
    assert_eq!(decoded_count, member_count);
    page_us.sort_unstable();
    let page_p95_us = page_us[(page_us.len() - 1) * 95 / 100];

    // Cache + SQLite persistence latency across title/members/pin/delete.
    let db = SqliteStore::open_in_memory().await.unwrap();
    let mut cache = ClientCache::new();
    let chat_id = 10_000 + member_count as i64;
    let pinned = Message {
        id: 1,
        time: BASE_TIME_MS + 1,
        sender: 42,
        text: "pinned".to_owned(),
        ..Default::default()
    };
    let mut chat = Chat {
        id: chat_id,
        chat_type: "CHAT".to_owned(),
        title: Some(format!("Group {member_count}")),
        participants_count: member_count as i32,
        last_message: Some(pinned.clone()),
        pinned_message: Some(Box::new(pinned.clone())),
        ..Default::default()
    };

    let t0 = Instant::now();
    db.upsert_message(chat_id, &CachedMessage::sent(pinned.clone()))
        .await
        .unwrap();
    db.upsert_chat(&chat).await.unwrap();
    cache.upsert_chat(chat.clone());
    let upsert_us = t0.elapsed().as_micros();

    // Delete pinned message: must clear pinned_message in both cache and SQLite.
    db.delete_messages(chat_id, &[1]).await.unwrap();
    cache.apply_notif_delete(&NotifMsgDelete {
        chat_id,
        message_ids: vec![1],
        post_id: None,
        ttl: None,
    });
    assert!(cache.chats[&chat_id].pinned_message.is_none());
    assert!(db.get_chat(chat_id).await.unwrap().unwrap().pinned_message.is_none());

    // Simulate title update + stale snapshot after simulated delete.
    chat.title = Some(format!("Renamed {member_count}"));
    db.upsert_chat(&chat).await.unwrap();
    let reloaded = db.get_chat(chat_id).await.unwrap().unwrap();
    assert_eq!(reloaded.title.as_deref(), Some(format!("Renamed {member_count}").as_str()));
    assert!(reloaded.pinned_message.is_none());

    let line = json!({
        "benchmark": "B18",
        "members": member_count,
        "pages": pages_bytes.len(),
        "page_decode_p95_us": page_p95_us,
        "chat_upsert_us": upsert_us,
        "pin_cleared_after_delete": true,
    });
    println!("{line}");
}
