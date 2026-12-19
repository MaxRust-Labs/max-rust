//! B19: standalone synthetic benchmark for connection/background invariants:
//! out-of-order read marks, typing burst TTL pruning, and broadcast lag detection.
use std::time::{Duration, Instant};

use max_client::ClientCache;
use max_proto::payload::{Chat, NotifMark, NotifTyping};
use serde_json::json;
use tokio::sync::broadcast;

fn main() {
    for count in [100usize, 1_000] {
        let mut cache = ClientCache::new();
        cache.my_id = 10;
        let mut chat = Chat {
            id: 77,
            chat_type: "DIALOG".to_owned(),
            new_messages: 5,
            ..Default::default()
        };
        chat.participants.insert(10, 0);
        chat.participants.insert(20, 0);
        cache.upsert_chat(chat);

        // Apply descending out-of-order NotifMark events: position must remain monotonic.
        let t0 = Instant::now();
        for i in (1..=count as i64).rev() {
            cache.apply_read_mark(&NotifMark {
                chat_id: 77,
                user_id: 10,
                mark: i * 10,
                unread: (i % 7) as i32,
            });
        }
        let read_mark_us = t0.elapsed().as_micros();
        assert_eq!(cache.chats[&77].participants[&10], count as i64 * 10);

        // Foreign read mark must not alter own unread count.
        let unread_before = cache.chats[&77].new_messages;
        cache.apply_read_mark(&NotifMark {
            chat_id: 77,
            user_id: 20,
            mark: count as i64 * 100,
            unread: 0,
        });
        assert_eq!(cache.chats[&77].new_messages, unread_before);

        // Burst typing + TTL expiry pruning.
        let now = Instant::now();
        let t1 = Instant::now();
        for i in 1..=count as i64 {
            cache.apply_typing(
                &NotifTyping {
                    chat_id: 77,
                    user_id: 100 + i,
                    typing_type: None,
                },
                now,
            );
        }
        cache.prune_expired(now + Duration::from_secs(7));
        let typing_us = t1.elapsed().as_micros();
        assert!(cache.typing_label(77, now + Duration::from_secs(7)).is_none());

        // Broadcast lag check at Compact capacity (128).
        let (tx, mut slow_rx) = broadcast::channel::<usize>(128);
        let mut fast_rx = tx.subscribe();
        let mut fast_count = 0usize;
        for i in 0..256 {
            let _ = tx.send(i);
            if fast_rx.try_recv().is_ok() {
                fast_count += 1;
            }
        }
        assert_eq!(fast_count, 256);
        assert!(matches!(
            slow_rx.try_recv(),
            Err(broadcast::error::TryRecvError::Lagged(_))
        ));

        let line = json!({
            "benchmark": "B19",
            "events": count,
            "read_mark_us": read_mark_us,
            "typing_burst_and_prune_us": typing_us,
            "monotonic_mark": true,
            "foreign_unread_isolated": true,
            "lag_detected_at_128": true,
        });
        println!("{line}");
    }
}
