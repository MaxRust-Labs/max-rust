use super::*;
use max_proto::payload::{
    ChatCheckLinkRequest, ChatCheckLinkType, ChatMediaRequest, ChatMediaResponse, ChatsListRequest,
    ChatsListResponse, Message, NotifAttach, NotifMsgDeleteRange,
};

#[tokio::test]
async fn rel_140_chats_list_media_check_link_and_notifications() {
    let list_calls = Arc::new(AtomicUsize::new(0));
    let list_calls_srv = list_calls.clone();
    let (trigger_tx, trigger_rx) = mpsc::channel::<()>(1);
    let trigger_rx = Arc::new(tokio::sync::Mutex::new(trigger_rx));

    let connector = MockConnector::new(move |_attempt, stream| {
        let list_calls_srv = list_calls_srv.clone();
        let trigger_rx = trigger_rx.clone();
        async move {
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
                                &Packet::from_msgpack(
                                    PacketCmd::ResponseOk,
                                    pkt.seq,
                                    opcode,
                                    &resp,
                                )
                                .unwrap(),
                            )
                            .await
                            .unwrap();
                    }
                    Opcode::Login | Opcode::Login2 => {
                        let resp = LoginResponse {
                            token: Some("tok_140".into()),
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
                                title: Some("Main".into()),
                                new_messages: 2,
                                last_event_time: 1_050,
                                last_message: Some(Message {
                                    id: 20,
                                    time: 1_050,
                                    sender: 2,
                                    text: "inside_end".into(),
                                    ..Default::default()
                                }),
                                ..Default::default()
                            }],
                            ..Default::default()
                        };
                        writer
                            .send_packet(
                                &Packet::from_msgpack(
                                    PacketCmd::ResponseOk,
                                    pkt.seq,
                                    opcode,
                                    &resp,
                                )
                                .unwrap(),
                            )
                            .await
                            .unwrap();
                    }
                    Opcode::ChatsList => {
                        if trigger_rx.lock().await.try_recv().is_ok() {
                            for notif in [
                                NotifAttach {
                                    audio_id: 101,
                                    video_id: 0,
                                    file_id: 0,
                                    error: None,
                                },
                                NotifAttach {
                                    audio_id: 0,
                                    video_id: 202,
                                    file_id: 0,
                                    error: Some("video.encode_failed".into()),
                                },
                                NotifAttach {
                                    audio_id: 101,
                                    video_id: 0,
                                    file_id: 0,
                                    error: None,
                                },
                            ] {
                                writer
                                    .send_packet(
                                        &Packet::from_msgpack(
                                            PacketCmd::RequestOrNotif,
                                            0,
                                            Opcode::NotifAttach,
                                            &notif,
                                        )
                                        .unwrap(),
                                    )
                                    .await
                                    .unwrap();
                            }
                            let comment_range = NotifMsgDeleteRange {
                                start_time: 1_000,
                                end_time: 1_100,
                                post_id: 999,
                                chat: Some(Chat {
                                    id: 77,
                                    chat_type: "CHAT".into(),
                                    new_messages: 2,
                                    ..Default::default()
                                }),
                            };
                            writer
                                .send_packet(
                                    &Packet::from_msgpack(
                                        PacketCmd::RequestOrNotif,
                                        0,
                                        Opcode::NotifMsgDeleteRange,
                                        &comment_range,
                                    )
                                    .unwrap(),
                                )
                                .await
                                .unwrap();
                        }
                        let req: ChatsListRequest = pkt.decode_msgpack().unwrap();
                        let idx = list_calls_srv.fetch_add(1, Ordering::SeqCst);
                        let resp = if idx == 0 {
                            assert_eq!(req.marker, 0);
                            ChatsListResponse {
                                marker: 500,
                                chats: vec![
                                    Chat {
                                        id: 10,
                                        chat_type: "CHAT".into(),
                                        title: Some("Ten".into()),
                                        ..Default::default()
                                    },
                                    Chat {
                                        id: 11,
                                        chat_type: "CHAT".into(),
                                        title: Some("Eleven".into()),
                                        ..Default::default()
                                    },
                                ],
                            }
                        } else if idx == 1 {
                            assert_eq!(req.marker, 500);
                            // Overlapping chat #11 and repeated marker 500 must terminate loop.
                            ChatsListResponse {
                                marker: 500,
                                chats: vec![
                                    Chat {
                                        id: 11,
                                        chat_type: "CHAT".into(),
                                        title: Some("Eleven".into()),
                                        ..Default::default()
                                    },
                                    Chat {
                                        id: 12,
                                        chat_type: "CHAT".into(),
                                        title: Some("Twelve".into()),
                                        ..Default::default()
                                    },
                                ],
                            }
                        } else {
                            ChatsListResponse {
                                marker: 0,
                                chats: vec![],
                            }
                        };
                        writer
                            .send_packet(
                                &Packet::from_msgpack(
                                    PacketCmd::ResponseOk,
                                    pkt.seq,
                                    opcode,
                                    &resp,
                                )
                                .unwrap(),
                            )
                            .await
                            .unwrap();
                    }
                    Opcode::ChatMedia => {
                        let req: ChatMediaRequest = pkt.decode_msgpack().unwrap();
                        assert_eq!(req.chat_id, 77);
                        assert_eq!(req.post_id, Some(42));
                        let resp = if req.attach_types.iter().any(|t| t == "UNKNOWN_FUTURE_TYPE") {
                            ChatMediaResponse::default()
                        } else {
                            ChatMediaResponse {
                                messages: vec![Message {
                                    id: 700,
                                    time: 2_000,
                                    sender: 2,
                                    text: "media_item".into(),
                                    ..Default::default()
                                }],
                                pos: 1,
                                total: 1,
                                forward: 0,
                                backward: 0,
                            }
                        };
                        writer
                            .send_packet(
                                &Packet::from_msgpack(
                                    PacketCmd::ResponseOk,
                                    pkt.seq,
                                    opcode,
                                    &resp,
                                )
                                .unwrap(),
                            )
                            .await
                            .unwrap();
                    }
                    Opcode::ChatCheckLink => {
                        let req: ChatCheckLinkRequest = pkt.decode_msgpack().unwrap();
                        if req.link == "expired_link" {
                            let err = TamError {
                                error: "link.expired".into(),
                                message: Some("expired".into()),
                                localized_message: None,
                                title: None,
                                description: None,
                            };
                            writer
                                .send_packet(
                                    &Packet::from_msgpack(
                                        PacketCmd::ResponseErr,
                                        pkt.seq,
                                        opcode,
                                        &err,
                                    )
                                    .unwrap(),
                                )
                                .await
                                .unwrap();
                        } else {
                            assert_eq!(req.link_type, ChatCheckLinkType::Channel);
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
        }
    });

    let mut rec = SessionRecord::new_random(1_700_000_000_000);
    rec.login_token = Some("tok_140".into());
    let store = MemoryStore::default();
    store.save(&rec).unwrap();
    let client = MaxClient::builder()
        .store(store)
        .connector(connector)
        .connect()
        .await
        .unwrap();
    let mut updates = client.subscribe();
    trigger_tx.send(()).await.unwrap();

    // CHAT01: overlapping page + repeated marker stops cleanly with deduped IDs.
    let chats = client.chats().list_all_deduped(20).await.unwrap();
    let ids: Vec<i64> = chats.iter().map(|c| c.id).collect();
    assert_eq!(ids, vec![10, 11, 12]);
    assert_eq!(list_calls.load(Ordering::SeqCst), 2);

    let mut got_audio = 0;
    let mut got_video_err = 0;
    let mut got_comment_range = false;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    while tokio::time::Instant::now() < deadline
        && !(got_audio >= 2 && got_video_err >= 1 && got_comment_range)
    {
        if let Ok(Ok(ev)) = tokio::time::timeout(Duration::from_millis(500), updates.recv()).await {
            match ev {
                Update::AttachUpdated(a) => {
                    if a.audio_id == 101 && !a.is_error() {
                        got_audio += 1;
                    }
                    if a.video_id == 202 && a.is_error() {
                        got_video_err += 1;
                    }
                }
                Update::MessagesDeletedRange(r) if r.is_comment_thread() => {
                    got_comment_range = true;
                }
                _ => {}
            }
        }
    }
    assert!(got_audio >= 2, "expected repeated audio attach event");
    assert_eq!(got_video_err, 1);
    assert!(got_comment_range);

    // Comment-thread delete range must NOT have cleared main chat preview.
    {
        let cache = client.cache().read().unwrap();
        assert_eq!(
            cache
                .chats
                .get(&77)
                .and_then(|c| c.last_message.as_ref())
                .map(|m| m.id),
            Some(20)
        );
    }

    // MEDIA01: valid attach types + unknown future type empty response without mutating chat history.
    let media = client
        .chats()
        .get_media(&ChatMediaRequest {
            chat_id: 77,
            post_id: Some(42),
            message_id: Some(100),
            attach_types: vec!["PHOTO".into()],
            forward: Some(5),
            backward: Some(5),
        })
        .await
        .unwrap();
    assert_eq!(media.messages.len(), 1);
    assert_eq!(media.total, 1);

    let unknown_media = client
        .chats()
        .get_media(&ChatMediaRequest {
            chat_id: 77,
            post_id: Some(42),
            message_id: Some(100),
            attach_types: vec!["UNKNOWN_FUTURE_TYPE".into()],
            forward: Some(5),
            backward: Some(5),
        })
        .await
        .unwrap();
    assert!(unknown_media.messages.is_empty());
    assert!(client
        .cache()
        .read()
        .unwrap()
        .messages
        .get(&77)
        .is_none_or(|v| !v.iter().any(|m| m.msg.id == 700)));

    // CHAT02: valid link succeeds, expired link returns Api error without joining.
    client
        .chats()
        .check_link("valid_channel", ChatCheckLinkType::Channel)
        .await
        .unwrap();
    let err = client
        .chats()
        .check_link("expired_link", ChatCheckLinkType::Channel)
        .await
        .unwrap_err();
    assert!(matches!(err, ClientError::Api(_)));

    client.shutdown().await;
}

#[test]
fn rel_140_delete_range_cache_both_modes_and_replay_isolation() {
    use max_client::cache::{CachedMessage, ClientCache};

    let mut cache = ClientCache::new();
    for (id, time, text) in [
        (1, 900, "before"),
        (2, 1_000, "start_boundary"),
        (3, 1_500, "middle"),
        (4, 2_000, "end_boundary"),
        (5, 2_100, "after"),
    ] {
        cache.upsert_message(
            77,
            CachedMessage::sent(Message {
                id,
                time,
                sender: 2,
                text: text.into(),
                ..Default::default()
            }),
        );
    }

    let notif = NotifMsgDeleteRange {
        start_time: 1_000,
        end_time: 2_000,
        post_id: 0,
        chat: Some(Chat {
            id: 77,
            chat_type: "CHAT".into(),
            last_message: Some(Message {
                id: 3,
                time: 1_500,
                sender: 2,
                text: "middle".into(),
                ..Default::default()
            }),
            new_messages: 1,
            ..Default::default()
        }),
    };
    cache.apply_notif_delete_range(&notif);
    cache.apply_notif_delete_range(&notif);

    let remaining_ids: Vec<i64> = cache.messages[&77].iter().map(|m| m.msg.id).collect();
    assert_eq!(remaining_ids, vec![1, 5]);
    assert_eq!(
        cache.chats[&77].last_message.as_ref().map(|m| m.id),
        Some(5)
    );
    assert_eq!(cache.chats[&77].new_messages, 1);

    cache.upsert_message(
        77,
        CachedMessage::sent(Message {
            id: 3,
            time: 1_500,
            sender: 2,
            text: "resurrected?".into(),
            ..Default::default()
        }),
    );
    assert_eq!(
        cache.messages[&77]
            .iter()
            .map(|m| m.msg.id)
            .collect::<Vec<_>>(),
        vec![1, 5]
    );

    let mut keep_cache = ClientCache::new();
    keep_cache.upsert_message(
        88,
        CachedMessage::sent(Message {
            id: 10,
            time: 1_200,
            sender: 2,
            text: "keep_me".into(),
            ..Default::default()
        }),
    );
    let keep_notif = NotifMsgDeleteRange {
        start_time: 1_000,
        end_time: 1_500,
        post_id: 0,
        chat: Some(Chat {
            id: 88,
            chat_type: "CHAT".into(),
            ..Default::default()
        }),
    };
    keep_cache.apply_notif_delete_range_preserving(&keep_notif, 9_999);
    assert_eq!(keep_cache.messages[&88][0].msg.text, "keep_me");
    assert_eq!(keep_cache.messages[&88][0].deleted_remotely_at, Some(9_999));
}

#[cfg(feature = "sqlite")]
#[tokio::test]
async fn rel_140_delete_range_sqlite_fts_and_reopen() {
    use max_client::cache::{CachedMessage, ClientCache};
    use max_client::SqliteStore;

    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir().join(format!("max_rel140_{}_{nanos}.db", std::process::id()));
    let store = SqliteStore::open(&path).await.unwrap();
    store
        .upsert_chat(&Chat {
            id: 77,
            chat_type: "CHAT".into(),
            last_message: Some(Message {
                id: 3,
                time: 1_500,
                sender: 2,
                text: "alpha_range_secret".into(),
                ..Default::default()
            }),
            ..Default::default()
        })
        .await
        .unwrap();
    for (id, time, text) in [
        (1, 900, "alpha_before"),
        (2, 1_000, "alpha_range_start"),
        (3, 1_500, "alpha_range_secret"),
        (4, 2_100, "alpha_after"),
    ] {
        store
            .upsert_message(
                77,
                &CachedMessage::sent(Message {
                    id,
                    time,
                    sender: 2,
                    text: text.into(),
                    ..Default::default()
                }),
            )
            .await
            .unwrap();
    }

    store
        .delete_message_range(77, 0, 1_000, 2_000, false, 5_000)
        .await
        .unwrap();
    store
        .upsert_message(
            77,
            &CachedMessage::sent(Message {
                id: 99,
                time: 1_400,
                sender: 2,
                text: "alpha_range_replay".into(),
                ..Default::default()
            }),
        )
        .await
        .unwrap();

    let hits = store
        .search_messages_fts("alpha_range_secret", Some(77), 10)
        .await
        .unwrap();
    assert!(hits.is_empty(), "FTS5 must drop deleted range rows");
    store.pool().close().await;

    let reopened = SqliteStore::open(&path).await.unwrap();
    let mut cache = ClientCache::new();
    reopened.hydrate_cache(&mut cache, 50).await.unwrap();
    assert!(cache.is_in_deleted_range(77, 1_500));
    assert_eq!(
        cache.chats[&77].last_message.as_ref().map(|m| m.id),
        Some(4)
    );
    reopened.pool().close().await;

    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(format!("{}-wal", path.display()));
    let _ = std::fs::remove_file(format!("{}-shm", path.display()));
}
