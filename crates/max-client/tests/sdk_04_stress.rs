#![cfg(feature = "sqlite")]

use std::collections::{BTreeMap, BTreeSet};

use max_client::{CachedMessage, ClientCache, SqliteStore};
use max_proto::payload::{
    Chat, Contact, ContactName, Message, MessageReactionInfo, NotifMsgDelete,
    NotifMsgReactionsChanged, Reaction, ReactionCounter,
};

struct DeterministicRng(u64);

impl DeterministicRng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn range(&mut self, max: usize) -> usize {
        (self.next() as usize) % max
    }
}

#[derive(Clone)]
struct OracleMessage {
    text: String,
    update_time: i64,
    edit_count: i32,
    deleted_remotely_at: Option<i64>,
    decrypted_text: Option<String>,
    reaction_count: i32,
    deleted_tombstone: bool,
}

#[tokio::test]
async fn sdk_04_deterministic_10000_events_stress_matches_oracle() {
    let tmp_path =
        std::env::temp_dir().join(format!("max_rust_sdk04_stress_{}.db", std::process::id()));
    let _ = std::fs::remove_file(&tmp_path);

    let store = SqliteStore::open(&tmp_path)
        .await
        .expect("open temp sqlite");
    let mut cache = ClientCache::new();
    cache.my_id = 100;
    cache.contacts.insert(
        100,
        Contact {
            id: 100,
            names: vec![ContactName {
                first_name: Some("Tester".to_owned()),
                ..Default::default()
            }],
            base_url: Some("https://cdn.example.test/me.jpg".to_owned()),
            ..Default::default()
        },
    );
    store
        .set_sync_marker("my_id", "100")
        .await
        .expect("save my_id");
    store
        .upsert_contact(&cache.contacts[&100])
        .await
        .expect("save profile contact");

    let chat_ids = [10i64, 20i64, 30i64, 40i64];
    for &cid in &chat_ids {
        let chat = Chat {
            id: cid,
            chat_type: "CHAT".to_owned(),
            title: Some(format!("Chat {cid}")),
            base_icon_url: Some(format!("https://cdn.example.test/chat_{cid}.jpg")),
            ..Default::default()
        };
        cache.upsert_chat(chat.clone());
        store.upsert_chat(&chat).await.expect("upsert chat");
    }

    let mut rng = DeterministicRng(0x5EED_0260_0300_u64);
    let mut oracle: BTreeMap<(i64, i64), OracleMessage> = BTreeMap::new();
    let mut tombstones: BTreeSet<(i64, i64)> = BTreeSet::new();
    let mut next_msg_id = 1_i64;
    let base_time = 1_735_000_000_000_i64;

    for step in 0..10_000_usize {
        let chat_id = chat_ids[rng.range(chat_ids.len())];
        let op = rng.range(100);

        if op < 35 || oracle.is_empty() {
            // Insert new message (frequent equal timestamps to exercise tie-breaking)
            let msg_id = next_msg_id;
            next_msg_id += 1;
            let time = base_time + ((step / 5) as i64) * 1000;
            let text = format!("msg-{msg_id}-v0");
            let decrypted = if msg_id % 7 == 0 {
                Some(format!("plain-{msg_id}"))
            } else {
                None
            };
            let msg = Message {
                id: msg_id,
                time,
                update_time: Some(time),
                sender: 100 + (rng.range(3) as i64),
                cid: Some(90_000 + msg_id),
                text: text.clone(),
                ..Default::default()
            };
            let cm = CachedMessage {
                msg,
                status: max_client::SendStatus::Sent,
                deleted_remotely_at: None,
                edit_count: 0,
                decrypted_text: decrypted.clone(),
            };
            cache.upsert_message(chat_id, cm.clone());
            store
                .upsert_message(chat_id, &cm)
                .await
                .expect("insert msg");
            oracle.insert(
                (chat_id, msg_id),
                OracleMessage {
                    text,
                    update_time: time,
                    edit_count: 0,
                    deleted_remotely_at: None,
                    decrypted_text: decrypted,
                    reaction_count: 0,
                    deleted_tombstone: false,
                },
            );
        } else {
            let max_id = (next_msg_id - 1).max(1);
            let target_id = 1 + (rng.range(max_id as usize) as i64);
            let Some((&target_chat, _)) = oracle
                .keys()
                .find(|(_, mid)| *mid == target_id)
                .map(|k| (k, ()))
            else {
                continue;
            };
            let (c_id, m_id) = target_chat;
            let entry = oracle.get_mut(&(c_id, m_id)).unwrap();

            match op {
                35..=55 => {
                    // Valid forward edit (with occasional duplicate replay)
                    let duplicate = rng.range(4) == 0;
                    let new_ut = if duplicate {
                        entry.update_time
                    } else {
                        entry.update_time + 1000
                    };
                    let new_text = if duplicate {
                        entry.text.clone()
                    } else {
                        format!("msg-{m_id}-edit-{step}")
                    };
                    let msg = Message {
                        id: m_id,
                        time: base_time,
                        update_time: Some(new_ut),
                        sender: 100,
                        text: new_text.clone(),
                        status: Some("EDITED".to_owned()),
                        ..Default::default()
                    };
                    let cm = CachedMessage::sent(msg);
                    cache.upsert_message(c_id, cm.clone());
                    store.upsert_message(c_id, &cm).await.expect("edit msg");
                    if !entry.deleted_tombstone && !duplicate && new_text != entry.text {
                        entry.text = new_text;
                        entry.update_time = new_ut;
                        entry.edit_count += 1;
                    }
                }
                56..=68 => {
                    // Out-of-order stale edit (must NOT overwrite newer text!)
                    let stale_ut = (entry.update_time - 5000).max(1);
                    let msg = Message {
                        id: m_id,
                        time: base_time,
                        update_time: Some(stale_ut),
                        sender: 100,
                        text: format!("STALE-{step}"),
                        ..Default::default()
                    };
                    let cm = CachedMessage::sent(msg);
                    cache.upsert_message(c_id, cm.clone());
                    store.upsert_message(c_id, &cm).await.expect("stale edit");
                }
                69..=82 => {
                    // Reaction update (must survive subsequent edits!)
                    let count = 1 + rng.range(5) as i32;
                    let notif = NotifMsgReactionsChanged {
                        chat_id: c_id,
                        post_id: None,
                        message_id: m_id,
                        total_count: count,
                        counters: vec![ReactionCounter {
                            reaction: Reaction::emoji("🔥"),
                            count,
                        }],
                    };
                    cache.apply_reactions_changed(&notif);
                    store
                        .apply_reactions_changed(&notif)
                        .await
                        .expect("apply reactions");
                    if !entry.deleted_tombstone {
                        entry.reaction_count = count;
                    }
                }
                83..=91 => {
                    // Remote delete with anti-delete preservation + subsequent REMOVED stub replay
                    let del_at = base_time + (step as i64) * 10;
                    let notif = NotifMsgDelete {
                        chat_id: c_id,
                        post_id: None,
                        message_ids: vec![m_id],
                        ttl: None,
                    };
                    cache.apply_notif_delete_preserving(&notif, del_at);
                    store
                        .mark_messages_deleted_remotely(c_id, &[m_id], del_at)
                        .await
                        .expect("preserve delete");
                    if !entry.deleted_tombstone {
                        entry.deleted_remotely_at.get_or_insert(del_at);
                    }
                    // Replay REMOVED stub (must NOT wipe preserved text!)
                    let stub = CachedMessage::sent(Message {
                        id: m_id,
                        time: base_time,
                        update_time: Some(entry.update_time + 500),
                        status: Some("REMOVED".to_owned()),
                        text: String::new(),
                        ..Default::default()
                    });
                    cache.upsert_message(c_id, stub.clone());
                    store
                        .upsert_message(c_id, &stub)
                        .await
                        .expect("removed stub");
                }
                _ => {
                    // Explicit local delete with tombstone + replay attempt (must NOT resurrect!)
                    cache.apply_messages_deleted(c_id, &[m_id]);
                    store
                        .delete_messages(c_id, &[m_id])
                        .await
                        .expect("delete tombstone");
                    entry.deleted_tombstone = true;
                    tombstones.insert((c_id, m_id));

                    let replay = CachedMessage::sent(Message {
                        id: m_id,
                        time: base_time,
                        update_time: Some(entry.update_time + 9999),
                        text: format!("ZOMBIE-{m_id}"),
                        ..Default::default()
                    });
                    cache.upsert_message(c_id, replay.clone());
                    store
                        .upsert_message(c_id, &replay)
                        .await
                        .expect("replay after tombstone");
                }
            }
        }
    }

    // Reopen SQLite and hydrate fresh ClientCache (simulating full app restart)
    drop(store);
    let reopened = SqliteStore::open(&tmp_path).await.expect("reopen sqlite");
    let mut fresh_cache = ClientCache::new();
    reopened
        .hydrate_cache(&mut fresh_cache, 10_000)
        .await
        .expect("hydrate fresh cache");

    // Verify profile contact & chat icon URLs survived restart
    assert_eq!(fresh_cache.my_id, 100);
    assert_eq!(fresh_cache.my_name, "Tester");
    assert_eq!(
        fresh_cache.my_avatar_url().as_deref(),
        Some("https://cdn.example.test/me.jpg")
    );
    for &cid in &chat_ids {
        assert_eq!(
            fresh_cache.chats[&cid].icon_url(),
            Some(format!("https://cdn.example.test/chat_{cid}.jpg").as_str())
        );
    }

    // Verify every single oracle invariant against persisted SQLite + hydrated cache
    let mut verified_alive = 0usize;
    let mut verified_tombstoned = 0usize;
    for ((chat_id, msg_id), expected) in &oracle {
        let found = fresh_cache
            .messages
            .get(chat_id)
            .and_then(|list| list.iter().find(|m| m.msg.id == *msg_id));
        if expected.deleted_tombstone {
            assert!(
                found.is_none(),
                "tombstoned message ({chat_id}, {msg_id}) resurrected!"
            );
            assert!(reopened
                .is_message_deleted_tombstone(*chat_id, *msg_id)
                .await
                .unwrap());
            verified_tombstoned += 1;
        } else {
            let cm = found.unwrap_or_else(|| {
                panic!("alive message ({chat_id}, {msg_id}) missing after restart!")
            });
            assert_eq!(
                cm.msg.text, expected.text,
                "text mismatch for ({chat_id}, {msg_id})"
            );
            assert_eq!(
                cm.deleted_remotely_at, expected.deleted_remotely_at,
                "anti-delete flag mismatch for ({chat_id}, {msg_id})"
            );
            assert_eq!(
                cm.decrypted_text, expected.decrypted_text,
                "decrypted_text mismatch for ({chat_id}, {msg_id})"
            );
            assert!(
                cm.edit_count >= expected.edit_count,
                "edit_count regressed for ({chat_id}, {msg_id}): {} < {}",
                cm.edit_count,
                expected.edit_count
            );
            if expected.reaction_count > 0 {
                let info: &MessageReactionInfo = cm
                    .msg
                    .reaction_info
                    .as_ref()
                    .unwrap_or_else(|| panic!("reactions lost for ({chat_id}, {msg_id})"));
                assert_eq!(info.total_count, expected.reaction_count);
            }
            verified_alive += 1;
        }
    }

    assert!(verified_alive > 1000);
    assert!(verified_tombstoned > 50);
    assert_eq!(verified_tombstoned, tombstones.len());

    drop(reopened);
    let _ = std::fs::remove_file(&tmp_path);
}
