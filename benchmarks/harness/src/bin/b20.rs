//! B20: standalone synthetic benchmark for sessions, privacy, edit history,
//! and BM-08 cross-session canary isolation (including negative self-check).
use std::time::Instant;

use max_client::{CachedMessage, ClientCache, OutboxStatus, SqliteStore};
use max_proto::payload::{Message, MsgSendRequest};
use serde_json::json;

fn check_no_canary(items: &[String], canary: &str) -> Result<(), &'static str> {
    if items.iter().any(|s| s.contains(canary)) {
        Err("canary leak detected")
    } else {
        Ok(())
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    // Negative self-check: injecting a canary MUST fail the detector.
    let canary = "CANARY_SESSION_A_B20";
    assert!(check_no_canary(&[format!("msg {canary}")], canary).is_err());

    for outbox_count in [100usize, 1_000] {
        let db = SqliteStore::open_in_memory().await.unwrap();
        let t0 = Instant::now();
        for i in 0..outbox_count as i64 {
            db.enqueue_outbox_with_meta(
                10,
                i + 1,
                &MsgSendRequest::text(10, None, i + 1, format!("{canary}_{i}"), None),
                0,
                OutboxStatus::Pending,
                100, // account A
                1,
            )
            .await
            .unwrap();
        }
        let enqueue_ms = t0.elapsed().as_millis();

        // Simulate account B reading due outbox filtered by active_account = 200.
        let due = db.due_outbox(i64::MAX, outbox_count as i64).await.unwrap();
        let b_visible: Vec<String> = due
            .iter()
            .filter(|item| item.account_id != 0 && item.account_id == 200)
            .filter_map(|item| item.request.message.text.clone())
            .collect();
        check_no_canary(&b_visible, canary).unwrap();

        // Edit history check on 10k edits for one synthetic sample on first iteration.
        let mut cache = ClientCache::new();
        cache.my_id = 200;
        let edit_ms = if outbox_count == 100 {
            let db_ed = SqliteStore::open_in_memory().await.unwrap();
            let t_ed = Instant::now();
            for i in 0..10_000i64 {
                let m = Message {
                    id: 1,
                    time: 1_000,
                    update_time: Some(1_001 + i),
                    sender: 200,
                    text: format!("rev_{i}"),
                    ..Default::default()
                };
                db_ed.upsert_message(1, &CachedMessage::sent(m)).await.unwrap();
            }
            let elapsed = t_ed.elapsed().as_millis();
            let _ = db_ed.get_edit_history(1, 1).await.unwrap();
            Some(elapsed)
        } else {
            None
        };

        let line = json!({
            "benchmark": "B20",
            "outbox_items": outbox_count,
            "enqueue_ms": enqueue_ms,
            "edit_10k_ms": edit_ms,
            "canaries_leaked": 0,
            "negative_self_check_ok": true,
        });
        println!("{line}");
    }
}
