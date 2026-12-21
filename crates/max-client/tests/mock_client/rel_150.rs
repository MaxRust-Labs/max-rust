use super::*;
use max_proto::payload::{
    ChatIdRef, CommentInfoUpdate, CommentsInfo, GetCommentsUpdatesRequest,
    GetCommentsUpdatesResponse, GetPinnedMessageStatesRequest, GetPinnedMessageStatesResponse,
    Message, PinnedAction, PinnedMessageUpdateV2Request, PinnedMessagesGetRequest,
    PinnedMessagesGetResponse, PinnedMessagesState, PinnedMessagesStateEnvelope,
};

#[tokio::test]
async fn rel_150_pins_lifecycle_threads_and_logout_isolation() {
    let (trigger_tx, trigger_rx) = mpsc::channel::<()>(1);
    let trigger_rx = Arc::new(tokio::sync::Mutex::new(trigger_rx));

    let connector = MockConnector::new(move |_attempt, stream| {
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
                            token: Some("tok_150".into()),
                            profile: Some(Profile {
                                contact: Contact {
                                    id: 1,
                                    ..Default::default()
                                },
                                ..Default::default()
                            }),
                            chats: vec![Chat {
                                id: 10,
                                chat_type: "CHAT".into(),
                                new_messages: 4,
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
                    Opcode::GetPinnedMessageStates => {
                        let req: GetPinnedMessageStatesRequest = pkt.decode_msgpack().unwrap();
                        assert_eq!(req.chat_ids.len(), 2);
                        let resp = GetPinnedMessageStatesResponse {
                            pinned_messages_states: vec![
                                PinnedMessagesState {
                                    chat_id: 10,
                                    last_pinned_update_time: 100,
                                    prev_pinned_update_time: 0,
                                    total_pinned_messages_count: Some(2),
                                    last_pinned_message_id: 50,
                                    ..Default::default()
                                },
                                PinnedMessagesState {
                                    chat_id: 20,
                                    last_pinned_update_time: 200,
                                    prev_pinned_update_time: 0,
                                    total_pinned_messages_count: Some(1),
                                    last_pinned_message_id: 60,
                                    ..Default::default()
                                },
                            ],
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

                        if trigger_rx.lock().await.try_recv().is_ok() {
                            // Duplicate update (same time=100) must NOT alter counter;
                            // gap update (prev=150 != 100) must flag needs_resync = true.
                            for state in [
                                PinnedMessagesState {
                                    chat_id: 10,
                                    last_pinned_update_time: 100,
                                    prev_pinned_update_time: 0,
                                    total_pinned_messages_count: Some(99),
                                    ..Default::default()
                                },
                                PinnedMessagesState {
                                    chat_id: 10,
                                    last_pinned_update_time: 300,
                                    prev_pinned_update_time: 150,
                                    total_pinned_messages_count: Some(3),
                                    last_pinned_message_id: 70,
                                    ..Default::default()
                                },
                            ] {
                                let env = PinnedMessagesStateEnvelope {
                                    pinned_messages_state: Some(state),
                                };
                                writer
                                    .send_packet(
                                        &Packet::from_msgpack(
                                            PacketCmd::RequestOrNotif,
                                            0,
                                            Opcode::NotifChatMessagePinned,
                                            &env,
                                        )
                                        .unwrap(),
                                    )
                                    .await
                                    .unwrap();
                            }
                        }
                    }
                    Opcode::PinnedMessagesGet => {
                        let _req: PinnedMessagesGetRequest = pkt.decode_msgpack().unwrap();
                        let resp = PinnedMessagesGetResponse {
                            pinned_messages: vec![Message {
                                id: 50,
                                time: 1_000,
                                text: "pinned".into(),
                                ..Default::default()
                            }],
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
                    Opcode::PinnedMessageUpdate => {
                        let req: PinnedMessageUpdateV2Request = pkt.decode_msgpack().unwrap();
                        if req.action == PinnedAction::UnpinnedAll as i16
                            && req.chat_id.primary_id == 999
                        {
                            let err = TamError {
                                error: "chat.denied".into(),
                                message: Some("no rights".into()),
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
                            let env = PinnedMessagesStateEnvelope {
                                pinned_messages_state: Some(PinnedMessagesState {
                                    chat_id: req.chat_id.primary_id,
                                    last_pinned_update_time: 400,
                                    prev_pinned_update_time: 300,
                                    total_pinned_messages_count: Some(0),
                                    last_action: Some(req.action),
                                    ..Default::default()
                                }),
                            };
                            writer
                                .send_packet(
                                    &Packet::from_msgpack(
                                        PacketCmd::ResponseOk,
                                        pkt.seq,
                                        opcode,
                                        &env,
                                    )
                                    .unwrap(),
                                )
                                .await
                                .unwrap();
                        }
                    }
                    Opcode::GetCommentsUpdates => {
                        let req: GetCommentsUpdatesRequest = pkt.decode_msgpack().unwrap();
                        assert_eq!(req.post_ids.len(), 2);
                        let resp = GetCommentsUpdatesResponse {
                            comments_info_updates: vec![
                                CommentInfoUpdate {
                                    post_id: req.post_ids[0],
                                    comments_info: Some(CommentsInfo { total_count: 7 }),
                                },
                                CommentInfoUpdate {
                                    post_id: req.post_ids[1],
                                    comments_info: Some(CommentsInfo { total_count: 12 }),
                                },
                            ],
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

    let mut rec = SessionRecord::new_random(1_700_000_000_150);
    rec.login_token = Some("tok_150".into());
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

    let states = client
        .chats()
        .get_pinned_states(vec![ChatIdRef::chat(10), ChatIdRef::chat(20)])
        .await
        .unwrap();
    assert_eq!(states.pinned_messages_states.len(), 2);

    let mut saw_gap_resync = false;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    while tokio::time::Instant::now() < deadline && !saw_gap_resync {
        if let Ok(Ok(Update::PinnedMessagesUpdated {
            state,
            needs_resync,
        })) = tokio::time::timeout(Duration::from_millis(400), updates.recv()).await
        {
            if state.chat_id == 10 && state.last_pinned_update_time == 300 && needs_resync {
                saw_gap_resync = true;
            }
        }
    }
    assert!(saw_gap_resync, "expected gap resync flag on chain break");
    assert_eq!(
        client.cache().read().unwrap().pinned_states[&10].total_pinned_messages_count,
        Some(3)
    );

    let page = client
        .chats()
        .get_pinned_messages(&PinnedMessagesGetRequest {
            chat_id: ChatIdRef::chat(10),
            from: 0,
            forward: Some(10),
            forward_time: None,
            backward: None,
            backward_time: None,
        })
        .await
        .unwrap();
    assert_eq!(page.pinned_messages.len(), 1);

    // Permission error keeps previous state intact.
    let err = client
        .chats()
        .update_pinned_messages(
            ChatIdRef::chat(999),
            PinnedAction::UnpinnedAll,
            vec![],
            None,
            None,
        )
        .await
        .unwrap_err();
    assert!(matches!(err, ClientError::Api(_)));
    assert_eq!(
        client.cache().read().unwrap().pinned_states[&10].total_pinned_messages_count,
        Some(3)
    );

    // Unpin all on chat 10 succeeds and updates state.
    client
        .chats()
        .update_pinned_messages(
            ChatIdRef::chat(10),
            PinnedAction::UnpinnedAll,
            vec![],
            Some(true),
            Some(false),
        )
        .await
        .unwrap();
    assert_eq!(
        client.cache().read().unwrap().pinned_states[&10].total_pinned_messages_count,
        Some(0)
    );

    // Pin visibility (86)
    client.chats().set_pin_visibility(10, false).await.unwrap();

    // THREAD01: chat & post subscriptions isolated and restored on reconnect.
    client.chats().subscribe(10, None, true).await.unwrap();
    client.chats().subscribe(10, Some(777), true).await.unwrap();
    assert_eq!(client.cache().read().unwrap().active_subscriptions.len(), 2);
    assert_eq!(
        client.chats().restore_active_subscriptions().await.unwrap(),
        2
    );

    // THREAD02: empty post_ids rejected; non-empty updates comment counts without touching chat unread.
    let empty_err = client
        .chats()
        .get_comments_updates(10, vec![])
        .await
        .unwrap_err();
    assert!(matches!(empty_err, ClientError::InvalidArgument(_)));
    client
        .chats()
        .get_comments_updates(10, vec![777, 888])
        .await
        .unwrap();
    {
        let cache = client.cache().read().unwrap();
        assert_eq!(cache.comment_counts.get(&(10, 777)), Some(&7));
        assert_eq!(cache.comment_counts.get(&(10, 888)), Some(&12));
        assert_eq!(cache.chats[&10].new_messages, 4);
    }

    // Logout clears account subscriptions, pinned states, and comment counts.
    client.sessions().logout().await.unwrap();
    {
        let cache = client.cache().read().unwrap();
        assert!(cache.active_subscriptions.is_empty());
        assert!(cache.pinned_states.is_empty());
        assert!(cache.comment_counts.is_empty());
    }

    client.shutdown().await;
}

#[cfg(feature = "sqlite")]
#[tokio::test]
async fn rel_150_pinned_state_persists_across_sqlite_reopen() {
    use max_client::cache::ClientCache;
    use max_client::SqliteStore;

    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir().join(format!("max_rel150_{}_{nanos}.db", std::process::id()));
    let store = SqliteStore::open(&path).await.unwrap();
    store
        .upsert_pinned_state(&PinnedMessagesState {
            chat_id: 10,
            last_pinned_update_time: 555,
            prev_pinned_update_time: 400,
            total_pinned_messages_count: Some(4),
            last_pinned_message_id: 99,
            ..Default::default()
        })
        .await
        .unwrap();
    store.pool().close().await;

    let reopened = SqliteStore::open(&path).await.unwrap();
    let mut cache = ClientCache::new();
    reopened.hydrate_cache(&mut cache, 20).await.unwrap();
    assert_eq!(
        cache
            .pinned_states
            .get(&10)
            .and_then(|s| s.total_pinned_messages_count),
        Some(4)
    );
    assert_eq!(cache.pinned_states[&10].last_pinned_update_time, 555);
    reopened.pool().close().await;

    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(format!("{}-wal", path.display()));
    let _ = std::fs::remove_file(format!("{}-shm", path.display()));
}
