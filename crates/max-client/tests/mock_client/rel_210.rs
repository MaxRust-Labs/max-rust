use super::*;
use max_client::cache::ClientCache;
use max_proto::payload::{GetLastMentionsResponse, MsgGetResponse, NotifMsgDeleteRange};
use std::collections::BTreeSet;

#[test]
fn rel_210_chat_last_mention_preservation_and_edge_cases() {
    // Legacy serialized Chat without lastMentionMessageId decodes cleanly to 0.
    let legacy: Chat = rmpv::ext::from_value(rmpv::Value::Map(vec![
        (
            rmpv::Value::String("id".into()),
            rmpv::Value::Integer(42.into()),
        ),
        (
            rmpv::Value::String("type".into()),
            rmpv::Value::String("CHAT".into()),
        ),
    ]))
    .unwrap();
    assert_eq!(legacy.last_mention_message_id, 0);

    // Explicit null also decodes to 0.
    let null_id: Chat = rmpv::ext::from_value(rmpv::Value::Map(vec![
        (
            rmpv::Value::String("id".into()),
            rmpv::Value::Integer(42.into()),
        ),
        (
            rmpv::Value::String("lastMentionMessageId".into()),
            rmpv::Value::Nil,
        ),
    ]))
    .unwrap();
    assert_eq!(null_id.last_mention_message_id, 0);

    // Partial upsert_chat (0 / omitted) must preserve saved non-zero last_mention_message_id
    // and never mutate unread counters on its own.
    let mut cache = ClientCache::new();
    cache.upsert_chat(Chat {
        id: 42,
        chat_type: "CHAT".into(),
        new_messages: 5,
        last_mention_message_id: 9001,
        ..Default::default()
    });
    cache.upsert_chat(Chat {
        id: 42,
        chat_type: "CHAT".into(),
        title: Some("Renamed".into()),
        new_messages: 5,
        last_mention_message_id: 0,
        ..Default::default()
    });
    let chat = cache.chats.get(&42).unwrap();
    assert_eq!(chat.last_mention_message_id, 9001);
    assert_eq!(chat.title.as_deref(), Some("Renamed"));
    assert_eq!(chat.new_messages, 5);

    // Newer non-zero last_mention_message_id updates cleanly.
    cache.upsert_chat(Chat {
        id: 42,
        chat_type: "CHAT".into(),
        new_messages: 6,
        last_mention_message_id: 9050,
        ..Default::default()
    });
    assert_eq!(cache.chats.get(&42).unwrap().last_mention_message_id, 9050);

    // Duplicate mentions deduped by ID; deleted range (140) filters stale target.
    let raw = rmpv::Value::Map(vec![(
        rmpv::Value::String("mentions".into()),
        rmpv::Value::Array(vec![
            rmpv::Value::Map(vec![
                (
                    rmpv::Value::String("id".into()),
                    rmpv::Value::Integer(10.into()),
                ),
                (
                    rmpv::Value::String("time".into()),
                    rmpv::Value::Integer(1_000.into()),
                ),
                (
                    rmpv::Value::String("text".into()),
                    rmpv::Value::String("@me old".into()),
                ),
            ]),
            rmpv::Value::Map(vec![
                (
                    rmpv::Value::String("id".into()),
                    rmpv::Value::Integer(20.into()),
                ),
                (
                    rmpv::Value::String("time".into()),
                    rmpv::Value::Integer(5_000.into()),
                ),
                (
                    rmpv::Value::String("text".into()),
                    rmpv::Value::String("@me live".into()),
                ),
            ]),
            rmpv::Value::Map(vec![
                (
                    rmpv::Value::String("id".into()),
                    rmpv::Value::Integer(20.into()),
                ),
                (
                    rmpv::Value::String("time".into()),
                    rmpv::Value::Integer(5_000.into()),
                ),
                (
                    rmpv::Value::String("text".into()),
                    rmpv::Value::String("@me live".into()),
                ),
            ]),
        ]),
    )]);
    let decoded: GetLastMentionsResponse = rmpv::ext::from_value(raw).unwrap();
    cache.apply_notif_delete_range(&NotifMsgDeleteRange {
        start_time: 500,
        end_time: 2_000,
        post_id: 0,
        chat: Some(Chat {
            id: 42,
            chat_type: "CHAT".into(),
            ..Default::default()
        }),
    });

    let mut seen = BTreeSet::new();
    let visible_ids: Vec<i64> = decoded
        .mentions
        .iter()
        .filter(|m| !cache.is_in_deleted_range(42, m.time))
        .filter(|m| seen.insert(m.id))
        .map(|m| m.id)
        .collect();
    assert_eq!(visible_ids, vec![20]);
}

#[tokio::test]
async fn rel_210_fetch_missing_mention_by_id_keeps_unread_counter() {
    let connector = MockConnector::new(move |_attempt, stream| async move {
        let (mut reader, mut writer) = split_server(stream);
        while let Ok(pkt) = reader.recv_packet().await {
            let opcode = pkt.opcode_enum();
            match opcode {
                Opcode::SessionInit => {
                    let resp = SessionInitResponse {
                        location: Some("RU".into()),
                        ..Default::default()
                    };
                    writer
                        .send_packet(
                            &Packet::from_msgpack(PacketCmd::ResponseOk, pkt.seq, opcode, &resp)
                                .unwrap(),
                        )
                        .await
                        .unwrap();
                }
                Opcode::Login | Opcode::Login2 => {
                    let resp = LoginResponse {
                        token: Some("tok_210".into()),
                        profile: Some(Profile {
                            contact: Contact {
                                id: 1,
                                ..Default::default()
                            },
                            ..Default::default()
                        }),
                        chats: vec![Chat {
                            id: 77,
                            chat_type: "CHAT".into(),
                            new_messages: 3,
                            last_mention_message_id: 9001,
                            ..Default::default()
                        }],
                        ..Default::default()
                    };
                    writer
                        .send_packet(
                            &Packet::from_msgpack(PacketCmd::ResponseOk, pkt.seq, opcode, &resp)
                                .unwrap(),
                        )
                        .await
                        .unwrap();
                }
                Opcode::MsgGet => {
                    let resp = MsgGetResponse {
                        messages: vec![Message {
                            id: 9001,
                            sender: 2,
                            time: 10_000,
                            text: "@me evicted from cache".into(),
                            ..Default::default()
                        }],
                    };
                    writer
                        .send_packet(
                            &Packet::from_msgpack(PacketCmd::ResponseOk, pkt.seq, opcode, &resp)
                                .unwrap(),
                        )
                        .await
                        .unwrap();
                }
                Opcode::ChatMark => {
                    panic!("fetching mention target must never trigger implicit mark_read");
                }
                _ => {
                    writer
                        .send_packet(&Packet::new(
                            PacketCmd::ResponseOk,
                            pkt.seq,
                            opcode,
                            rmp_serde::to_vec_named(&serde_json::json!({})).unwrap(),
                        ))
                        .await
                        .unwrap();
                }
            }
        }
    });

    let mut rec = SessionRecord::new_random(1_700_000_000_210);
    rec.login_token = Some("tok_210".into());
    let store = MemoryStore::default();
    store.save(&rec).unwrap();
    let client = MaxClient::builder()
        .store(store)
        .connector(connector)
        .auto_reconnect(false)
        .connect()
        .await
        .unwrap();

    let mention_id = client
        .cache()
        .read()
        .unwrap()
        .chats
        .get(&77)
        .unwrap()
        .last_mention_message_id;
    assert_eq!(mention_id, 9001);

    let fetched = client
        .messages()
        .get_by_ids(77, vec![mention_id])
        .await
        .unwrap();
    assert_eq!(fetched.messages.len(), 1);
    assert_eq!(fetched.messages[0].text, "@me evicted from cache");

    // Unread counter stays intact after reading the mention target.
    assert_eq!(
        client
            .cache()
            .read()
            .unwrap()
            .chats
            .get(&77)
            .unwrap()
            .new_messages,
        3
    );

    // Left / unavailable chat ignores subsequent partial updates with last_mention_message_id.
    client.chats().leave(77).await.unwrap();
    client.cache().write().unwrap().upsert_chat(Chat {
        id: 77,
        chat_type: "CHAT".into(),
        last_mention_message_id: 9999,
        ..Default::default()
    });
    assert!(!client.cache().read().unwrap().chats.contains_key(&77));

    client.shutdown().await;
}
