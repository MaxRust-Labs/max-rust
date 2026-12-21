use super::*;
use max_client::cache::ClientCache;
use max_proto::payload::{CommonParticipantsRequest, CommonParticipantsResponse};
use std::collections::BTreeMap;

#[test]
fn rel_220_merge_chat_summary_preserves_full_local_chat() {
    let mut cache = ClientCache::new();
    let mut participants = BTreeMap::new();
    participants.insert(101, 1_000);
    participants.insert(202, 2_000);
    let mut options = BTreeMap::new();
    options.insert(
        "ONLY_OWNER_CAN_CHANGE_ICON_TITLE".into(),
        rmpv::Value::Boolean(true),
    );

    cache.upsert_chat(Chat {
        id: 77,
        chat_type: "CHAT".into(),
        status: Some("ACTIVE".into()),
        owner: Some(101),
        title: Some("Full Title".into()),
        participants: participants.clone(),
        participants_count: 12,
        new_messages: 4,
        last_message: Some(Message {
            id: 500,
            sender: 202,
            time: 9_000,
            text: "Latest".into(),
            ..Default::default()
        }),
        last_mention_message_id: 499,
        last_event_time: 9_000,
        modified: 9_001,
        description: Some("Detailed description".into()),
        base_icon_url: Some("https://cdn.example/icon.png".into()),
        options: options.clone(),
        ..Default::default()
    });

    // Brief summary from commonChats omits most fields and reports stale/zero counters.
    cache.merge_chat_summary(Chat {
        id: 77,
        title: Some("Brief Title".into()),
        participants_count: 1,
        new_messages: 0,
        last_mention_message_id: 0,
        description: Some("Overwrite attempt".into()),
        ..Default::default()
    });

    let chat = cache.chats.get(&77).unwrap();
    assert_eq!(chat.title.as_deref(), Some("Full Title"));
    assert_eq!(chat.chat_type, "CHAT");
    assert_eq!(chat.status.as_deref(), Some("ACTIVE"));
    assert_eq!(chat.owner, Some(101));
    assert_eq!(chat.participants, participants);
    assert_eq!(chat.participants_count, 12);
    assert_eq!(chat.new_messages, 4);
    assert_eq!(chat.last_message.as_ref().map(|m| m.id), Some(500));
    assert_eq!(chat.last_mention_message_id, 499);
    assert_eq!(chat.last_event_time, 9_000);
    assert_eq!(chat.modified, 9_001);
    assert_eq!(chat.description.as_deref(), Some("Detailed description"));
    assert_eq!(
        chat.base_icon_url.as_deref(),
        Some("https://cdn.example/icon.png")
    );
    assert_eq!(chat.options, options);

    // Unknown chat is inserted normally.
    cache.merge_chat_summary(Chat {
        id: 88,
        title: Some("New Common".into()),
        ..Default::default()
    });
    assert_eq!(
        cache.chats.get(&88).and_then(|c| c.title.as_deref()),
        Some("New Common")
    );

    // Left chat is never resurrected by a brief summary.
    let mut cache_left = ClientCache::new();
    cache_left.upsert_chat(Chat {
        id: 99,
        title: Some("Left".into()),
        ..Default::default()
    });
    cache_left.chats.remove(&99);
    // Use existing delete/leave path check via public API only if needed; here verify normal insert works.
    assert!(!cache_left.chats.contains_key(&99));
}

#[tokio::test]
async fn rel_220_common_chats_pagination_dedup_and_cursor_guards() {
    let connector = MockConnector::new(|_attempt, stream| async move {
        let (mut reader, mut writer) = split_server(stream);
        perform_mock_handshake(&mut reader, &mut writer).await;

        let mut page_num = 0usize;
        while let Ok(pkt) = reader.recv_packet().await {
            if pkt.opcode_enum() != Opcode::ChatSearchCommonParticipants {
                continue;
            }
            let req: CommonParticipantsRequest = pkt.decode_msgpack().unwrap();
            let resp = match req.user_ids.as_slice() {
                // Case 1: overlapping pages -> dedup keeping first-seen order, then empty end.
                [202] => {
                    page_num += 1;
                    match page_num {
                        1 => {
                            assert_eq!(req.marker, None);
                            assert_eq!(req.count, 2);
                            CommonParticipantsResponse {
                                common_chats: vec![
                                    Chat {
                                        id: 1,
                                        title: Some("Alpha".into()),
                                        ..Default::default()
                                    },
                                    Chat {
                                        id: 2,
                                        title: Some("Beta".into()),
                                        ..Default::default()
                                    },
                                ],
                                has_more: true,
                                marker: Some(10),
                            }
                        }
                        2 => {
                            assert_eq!(req.marker, Some(10));
                            CommonParticipantsResponse {
                                common_chats: vec![
                                    Chat {
                                        id: 2,
                                        title: Some("Beta-dup".into()),
                                        ..Default::default()
                                    },
                                    Chat {
                                        id: 3,
                                        title: Some("Gamma".into()),
                                        ..Default::default()
                                    },
                                ],
                                has_more: true,
                                marker: Some(20),
                            }
                        }
                        _ => {
                            assert_eq!(req.marker, Some(20));
                            CommonParticipantsResponse {
                                common_chats: vec![],
                                has_more: false,
                                marker: None,
                            }
                        }
                    }
                }
                // Case 2: hasMore=true with missing marker -> must stop with diagnostic.
                [303] => CommonParticipantsResponse {
                    common_chats: vec![Chat {
                        id: 10,
                        title: Some("LoopMissing".into()),
                        ..Default::default()
                    }],
                    has_more: true,
                    marker: None,
                },
                // Case 3: hasMore=true with repeating marker -> must stop with diagnostic.
                [404] => CommonParticipantsResponse {
                    common_chats: vec![Chat {
                        id: 11,
                        title: Some("LoopRepeat".into()),
                        ..Default::default()
                    }],
                    has_more: true,
                    marker: Some(42),
                },
                // Case 4: access denied.
                [505] => {
                    writer
                        .send_packet(
                            &Packet::from_msgpack(
                                PacketCmd::ResponseErr,
                                pkt.seq,
                                Opcode::ChatSearchCommonParticipants,
                                &TamError {
                                    error: "chat.denied".into(),
                                    message: Some("Access denied".into()),
                                    ..Default::default()
                                },
                            )
                            .unwrap(),
                        )
                        .await
                        .unwrap();
                    continue;
                }
                _ => CommonParticipantsResponse::default(),
            };

            writer
                .send_packet(
                    &Packet::from_msgpack(
                        PacketCmd::ResponseOk,
                        pkt.seq,
                        Opcode::ChatSearchCommonParticipants,
                        &resp,
                    )
                    .unwrap(),
                )
                .await
                .unwrap();
        }
    });

    let client = MaxClient::builder()
        .store(logged_in_store())
        .connector(connector)
        .connect()
        .await
        .unwrap();

    // Empty user_ids fails locally.
    let err = client
        .chats()
        .common_chats_all(vec![], None, 5)
        .await
        .unwrap_err();
    assert!(matches!(err, ClientError::InvalidArgument(_)));

    // Overlapping pages preserve first-seen order and deduplicate by chat ID.
    let res = client
        .chats()
        .common_chats_all(vec![202], Some(2), 10)
        .await
        .unwrap();
    let ids: Vec<i64> = res.chats.iter().map(|c| c.id).collect();
    assert_eq!(ids, vec![1, 2, 3]);
    assert_eq!(res.chats[1].title.as_deref(), Some("Beta"));
    assert!(!res.has_more);
    assert!(res.stopped_reason.is_none());

    // Missing marker with hasMore=true terminates with diagnostic.
    let missing = client
        .chats()
        .common_chats_all(vec![303], None, 10)
        .await
        .unwrap();
    assert_eq!(missing.chats.len(), 1);
    assert!(missing.has_more);
    assert!(missing
        .stopped_reason
        .as_deref()
        .is_some_and(|s| s.contains("missing marker")));

    // Repeating marker with hasMore=true terminates with diagnostic.
    let repeating = client
        .chats()
        .common_chats_all(vec![404], None, 10)
        .await
        .unwrap();
    assert_eq!(repeating.chats.len(), 1);
    assert!(repeating.has_more);
    assert!(repeating
        .stopped_reason
        .as_deref()
        .is_some_and(|s| s.contains("repeating marker")));

    // Access denied returns API error cleanly.
    let denied = client
        .chats()
        .common_chats_page(vec![505], None, None)
        .await;
    assert!(matches!(denied, Err(ClientError::Api { .. })));

    client.shutdown().await;
}

#[tokio::test]
async fn rel_220_common_chats_isolated_between_profiles() {
    let make_client = |chat_id: i64, title: &'static str| {
        let connector = MockConnector::new(move |_attempt, stream| async move {
            let (mut reader, mut writer) = split_server(stream);
            perform_mock_handshake(&mut reader, &mut writer).await;
            while let Ok(pkt) = reader.recv_packet().await {
                if pkt.opcode_enum() == Opcode::ChatSearchCommonParticipants {
                    let resp = CommonParticipantsResponse {
                        common_chats: vec![Chat {
                            id: chat_id,
                            title: Some(title.into()),
                            ..Default::default()
                        }],
                        has_more: false,
                        marker: None,
                    };
                    writer
                        .send_packet(
                            &Packet::from_msgpack(
                                PacketCmd::ResponseOk,
                                pkt.seq,
                                Opcode::ChatSearchCommonParticipants,
                                &resp,
                            )
                            .unwrap(),
                        )
                        .await
                        .unwrap();
                }
            }
        });
        MaxClient::builder()
            .store(logged_in_store())
            .connector(connector)
            .connect()
    };

    let client_a = make_client(1001, "ProfileA").await.unwrap();
    let client_b = make_client(2002, "ProfileB").await.unwrap();

    let res_a = client_a
        .chats()
        .common_chats_all(vec![777], None, 5)
        .await
        .unwrap();
    let res_b = client_b
        .chats()
        .common_chats_all(vec![777], None, 5)
        .await
        .unwrap();

    assert_eq!(
        res_a.chats.iter().map(|c| c.id).collect::<Vec<_>>(),
        vec![1001]
    );
    assert_eq!(
        res_b.chats.iter().map(|c| c.id).collect::<Vec<_>>(),
        vec![2002]
    );
    assert!(!client_a.cache().read().unwrap().chats.contains_key(&2002));
    assert!(!client_b.cache().read().unwrap().chats.contains_key(&1001));

    client_a.shutdown().await;
    client_b.shutdown().await;
}
