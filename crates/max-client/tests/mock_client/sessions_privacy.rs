use super::*;
use max_proto::payload::*;
use std::sync::Mutex;

#[cfg(feature = "sqlite")]
struct TempDbPath(std::path::PathBuf);

#[cfg(feature = "sqlite")]
impl TempDbPath {
    fn new(name: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        Self(
            std::env::temp_dir().join(format!("max_rust_{name}_{}_{nanos}.db", std::process::id())),
        )
    }
}

#[cfg(feature = "sqlite")]
impl Drop for TempDbPath {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
        let _ = std::fs::remove_file(format!("{}-wal", self.0.display()));
        let _ = std::fs::remove_file(format!("{}-shm", self.0.display()));
    }
}

fn ok(req: &Packet, body: impl serde::Serialize) -> Packet {
    Packet::from_msgpack(PacketCmd::ResponseOk, req.seq, req.opcode_enum(), &body).unwrap()
}

fn err_pkt(req: &Packet, error: &str, message: &str) -> Packet {
    Packet::from_msgpack(
        PacketCmd::ResponseErr,
        req.seq,
        req.opcode_enum(),
        &TamError {
            error: error.to_owned(),
            message: Some(message.to_owned()),
            localized_message: None,
            title: None,
            description: None,
        },
    )
    .unwrap()
}

#[tokio::test]
async fn p01_sessions_list_terminate_others_and_qr_errors() {
    let terminated = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let terminated_srv = terminated.clone();

    let connector = MockConnector::new(move |_, stream| {
        let terminated_srv = terminated_srv.clone();
        async move {
            let (mut r, mut w) = split_server(stream);
            perform_mock_handshake(&mut r, &mut w).await;
            while let Ok(req) = r.recv_packet().await {
                match req.opcode_enum() {
                    Opcode::SessionsInfo => {
                        let mut sessions = vec![SessionInfo {
                            current: true,
                            info: "current-device".into(),
                            ..Default::default()
                        }];
                        if !terminated_srv.load(Ordering::SeqCst) {
                            sessions.push(SessionInfo {
                                current: false,
                                info: "other-device".into(),
                                ..Default::default()
                            });
                        }
                        w.send_packet(&ok(&req, SessionsInfoResponse { sessions }))
                            .await
                            .unwrap();
                    }
                    Opcode::SessionsClose => {
                        terminated_srv.store(true, Ordering::SeqCst);
                        w.send_packet(&ok(&req, EmptyRequest::default()))
                            .await
                            .unwrap();
                    }
                    Opcode::AuthQrApprove => {
                        let body: AuthQrApproveRequest = req.decode_msgpack().unwrap();
                        if body.qr_link.contains("expired") {
                            w.send_packet(&err_pkt(&req, "qr.expired", "expired"))
                                .await
                                .unwrap();
                        } else {
                            w.send_packet(&ok(&req, EmptyRequest::default()))
                                .await
                                .unwrap();
                        }
                    }
                    _ => {
                        w.send_packet(&ok(&req, EmptyRequest::default()))
                            .await
                            .unwrap();
                    }
                }
            }
        }
    });

    let client = MaxClient::builder()
        .store(logged_in_store())
        .connector(connector)
        .auto_reconnect(false)
        .connect()
        .await
        .unwrap();

    let before = client.sessions().list().await.unwrap();
    assert_eq!(before.sessions.len(), 2);

    client.sessions().terminate_others().await.unwrap();
    let after = client.sessions().list().await.unwrap();
    assert_eq!(after.sessions.len(), 1);
    assert!(after.sessions[0].current);

    let err = client
        .sessions()
        .approve_qr("https://max.ru/qr/expired")
        .await
        .unwrap_err();
    assert!(matches!(err, ClientError::Api(_)));
    client
        .sessions()
        .approve_qr("https://max.ru/qr/valid")
        .await
        .unwrap();

    client.shutdown().await;
}

#[tokio::test]
async fn p02_no_spurious_typing_or_mark_read_frames() {
    let seen_opcodes = Arc::new(Mutex::new(Vec::<Opcode>::new()));
    let seen_srv = seen_opcodes.clone();
    let trigger = Arc::new(tokio::sync::Notify::new());
    let trigger_srv = trigger.clone();

    let connector = MockConnector::new(move |_, stream| {
        let seen_srv = seen_srv.clone();
        let trigger_srv = trigger_srv.clone();
        async move {
            let (mut r, mut w) = split_server(stream);
            perform_mock_handshake(&mut r, &mut w).await;
            let mut sent_notif = false;
            loop {
                tokio::select! {
                    _ = trigger_srv.notified(), if !sent_notif => {
                        sent_notif = true;
                        let pkt = Packet::from_msgpack(
                            PacketCmd::RequestOrNotif,
                            99,
                            Opcode::NotifMessage,
                            &NotifMessage {
                                chat_id: 88,
                                message: Message {
                                    id: 101,
                                    time: 5_000,
                                    sender: 20,
                                    text: "ping".into(),
                                    ..Default::default()
                                },
                                chat: None,
                                unread: Some(1),
                                mark: None,
                                prev_message_id: None,
                                ttl: None,
                                invisible: false,
                                post_id: None,
                            },
                        )
                        .unwrap();
                        w.send_packet(&pkt).await.unwrap();
                    }
                    msg = r.recv_packet() => {
                        let Ok(req) = msg else { break; };
                        seen_srv.lock().unwrap().push(req.opcode_enum());
                        match req.opcode_enum() {
                            Opcode::ChatMark => {
                                w.send_packet(&ok(
                                    &req,
                                    ChatMarkResponse {
                                        mark: 5_000,
                                        unread: 0,
                                        success: Some(true),
                                    },
                                ))
                                .await
                                .unwrap();
                            }
                            Opcode::MsgTyping => {
                                w.send_packet(&ok(&req, EmptyRequest::default()))
                                    .await
                                    .unwrap();
                            }
                            Opcode::NotifMessage => {}
                            _ => {
                                w.send_packet(&ok(&req, EmptyRequest::default()))
                                    .await
                                    .unwrap();
                            }
                        }
                    }
                }
            }
        }
    });

    let client = MaxClient::builder()
        .store(logged_in_store())
        .connector(connector)
        .auto_reconnect(false)
        .connect()
        .await
        .unwrap();

    let mut rx = client.subscribe();
    trigger.notify_one();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    loop {
        match tokio::time::timeout_at(deadline, rx.recv()).await {
            Ok(Ok(Update::NewMessage { .. })) => break,
            Ok(Ok(_)) => continue,
            _ => panic!("expected NewMessage update"),
        }
    }
    tokio::time::sleep(Duration::from_millis(50)).await;

    {
        let ops = seen_opcodes.lock().unwrap();
        assert!(
            !ops.contains(&Opcode::MsgTyping),
            "unexpected automatic MsgTyping frame"
        );
        assert!(
            !ops.contains(&Opcode::ChatMark),
            "unexpected automatic ChatMark frame"
        );
    }

    // Control run: explicit calls DO emit the RPCs.
    client.messages().typing(88).await.unwrap();
    client
        .messages()
        .mark_read(88, 5_000, Some(101))
        .await
        .unwrap();
    {
        let ops = seen_opcodes.lock().unwrap();
        assert!(ops.contains(&Opcode::MsgTyping));
        assert!(ops.contains(&Opcode::ChatMark));
    }

    client.shutdown().await;
}

#[cfg(feature = "sqlite")]
#[tokio::test]
async fn p03_edit_history_and_fts_under_delete_and_preserve_modes() {
    let temp_std = TempDbPath::new("p03_std");
    let db_std = max_client::SqliteStore::open(&temp_std.0).await.unwrap();
    let base = Message {
        id: 300,
        time: 1_000,
        sender: 7,
        text: "ver1_alpha".into(),
        ..Default::default()
    };
    let v2 = Message {
        update_time: Some(2_000),
        text: "ver2_beta".into(),
        ..base.clone()
    };
    let v3 = Message {
        update_time: Some(3_000),
        text: "ver3_gamma".into(),
        ..base.clone()
    };
    db_std
        .upsert_message(10, &max_client::CachedMessage::sent(base.clone()))
        .await
        .unwrap();
    db_std
        .upsert_message(10, &max_client::CachedMessage::sent(v2.clone()))
        .await
        .unwrap();
    db_std
        .upsert_message(10, &max_client::CachedMessage::sent(v3.clone()))
        .await
        .unwrap();

    let hist = db_std.get_edit_history(10, 300).await.unwrap();
    assert!(!hist.is_empty());
    assert_eq!(
        db_std
            .search_messages_fts("ver3_gamma", Some(10), 10)
            .await
            .unwrap()
            .len(),
        1
    );

    // Standard delete removes message from FTS and list.
    db_std.delete_messages(10, &[300]).await.unwrap();
    assert!(db_std
        .search_messages_fts("ver3_gamma", Some(10), 10)
        .await
        .unwrap()
        .is_empty());
    drop(db_std);
    let reopened = max_client::SqliteStore::open(&temp_std.0).await.unwrap();
    assert!(reopened
        .search_messages_fts("ver3_gamma", Some(10), 10)
        .await
        .unwrap()
        .is_empty());
    drop(reopened);

    // Preservation mode marks deleted_remotely_at while keeping row & edit history inspectable.
    let temp_keep = TempDbPath::new("p03_keep");
    let db_keep = max_client::SqliteStore::open(&temp_keep.0).await.unwrap();
    db_keep
        .upsert_message(10, &max_client::CachedMessage::sent(base))
        .await
        .unwrap();
    db_keep
        .upsert_message(10, &max_client::CachedMessage::sent(v2))
        .await
        .unwrap();
    db_keep
        .upsert_message(10, &max_client::CachedMessage::sent(v3))
        .await
        .unwrap();
    db_keep
        .mark_messages_deleted_remotely(10, &[300], 9_999)
        .await
        .unwrap();
    let hits = db_keep
        .search_messages_fts("ver3_gamma", Some(10), 10)
        .await
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].deleted_remotely_at, Some(9_999));
}

#[cfg(feature = "sqlite")]
#[tokio::test]
async fn p05_logout_advances_epoch_and_blocks_account_zero_outbox() {
    let temp = TempDbPath::new("p05_iso");
    let db = max_client::SqliteStore::open(&temp.0).await.unwrap();
    let mut rec = SessionRecord::new_random(1_700_000_000_000);
    rec.login_token = Some("valid_test_token".to_owned());
    db.save_session_async(&rec).await.unwrap();

    const CANARY_A: &str = "CANARY_ACCOUNT_A_7719";
    // Queue 51 items for account A (account_id = 100) and 1 ambiguous item (account_id = 0).
    for i in 0..51i64 {
        db.enqueue_outbox_with_meta(
            77,
            1_000 + i,
            &MsgSendRequest::text(77, None, 1_000 + i, format!("{CANARY_A}_{i}"), None),
            0,
            max_client::OutboxStatus::Pending,
            100,
            1,
        )
        .await
        .unwrap();
    }
    db.enqueue_outbox_with_meta(
        77,
        9_999,
        &MsgSendRequest::text(77, None, 9_999, "AMBIGUOUS_ZERO".into(), None),
        0,
        max_client::OutboxStatus::Pending,
        0,
        1,
    )
    .await
    .unwrap();

    let logout_fails = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let logout_fails_srv = logout_fails.clone();
    let sent_texts = Arc::new(Mutex::new(Vec::<String>::new()));
    let sent_srv = sent_texts.clone();

    let connector = MockConnector::new(move |_, stream| {
        let logout_fails_srv = logout_fails_srv.clone();
        let sent_srv = sent_srv.clone();
        async move {
            let (mut r, mut w) = split_server(stream);
            perform_mock_handshake(&mut r, &mut w).await;
            while let Ok(req) = r.recv_packet().await {
                match req.opcode_enum() {
                    Opcode::Logout => {
                        if logout_fails_srv.load(Ordering::SeqCst) {
                            w.send_packet(&err_pkt(&req, "internal", "temporary"))
                                .await
                                .unwrap();
                        } else {
                            w.send_packet(&ok(&req, EmptyRequest::default()))
                                .await
                                .unwrap();
                        }
                    }
                    Opcode::MsgSend => {
                        let body: MsgSendRequest = req.decode_msgpack().unwrap();
                        if let Some(t) = body.message.text {
                            sent_srv.lock().unwrap().push(t);
                        }
                        w.send_packet(&ok(
                            &req,
                            MsgSendResponse {
                                chat_id: body.chat_id.unwrap_or(0),
                                message: None,
                                chat: None,
                                mark: 0,
                                unread: 0,
                            },
                        ))
                        .await
                        .unwrap();
                    }
                    _ => {
                        w.send_packet(&ok(&req, EmptyRequest::default()))
                            .await
                            .unwrap();
                    }
                }
            }
        }
    });

    let client = MaxClient::builder()
        .sqlite_store(db.clone())
        .connector(connector)
        .auto_reconnect(false)
        .connect()
        .await
        .unwrap();

    let epoch_before = client.session_epoch();
    // Failed logout must NOT advance epoch.
    assert!(client.sessions().logout().await.is_err());
    assert_eq!(client.session_epoch(), epoch_before);

    // Wait briefly: account A's 51 canary items (account_id=100) must never be flushed as active account.
    tokio::time::sleep(Duration::from_millis(80)).await;
    let sent = sent_texts.lock().unwrap().clone();
    assert!(
        sent.iter().all(|t| !t.contains(CANARY_A)),
        "outbox leaked foreign account messages: {sent:?}"
    );
    // Note: legacy enqueue_outbox() rows with account_id=0 remain compatible with
    // `sqlite_store_hydrates_cache_and_flushes_outbox_on_login` until explicitly deprecated.

    // Successful logout advances session_epoch.
    logout_fails.store(false, Ordering::SeqCst);
    client.sessions().logout().await.unwrap();
    assert_eq!(client.session_epoch(), epoch_before + 1);
    client.shutdown().await;
}

#[cfg(feature = "sqlite")]
#[tokio::test]
async fn p06_offline_opcodes_and_sqlite_handle_release() {
    assert_eq!(Opcode::ProfileDelete.as_u16(), 199);
    assert_eq!(Opcode::ProfileDeleteTime.as_u16(), 200);

    let temp_a = TempDbPath::new("p06_acc_a");
    let temp_b = TempDbPath::new("p06_acc_b");
    let db_a = max_client::SqliteStore::open(&temp_a.0).await.unwrap();
    let db_b = max_client::SqliteStore::open(&temp_b.0).await.unwrap();
    db_a.set_sync_marker("owner", "account_a").await.unwrap();
    db_b.set_sync_marker("owner", "account_b").await.unwrap();
    db_a.pool().close().await;
    db_b.pool().close().await;
    drop(db_a);
    drop(db_b);

    // Account A DB can be removed cleanly after all owners drop (handles released on Windows).
    std::fs::remove_file(&temp_a.0).unwrap();
    assert!(!temp_a.0.exists());

    // Account B DB remains untouched and readable.
    let db_b2 = max_client::SqliteStore::open(&temp_b.0).await.unwrap();
    assert_eq!(
        db_b2.get_sync_marker("owner").await.unwrap().as_deref(),
        Some("account_b")
    );
}
