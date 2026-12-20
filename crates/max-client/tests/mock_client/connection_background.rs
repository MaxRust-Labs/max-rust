use super::*;
use max_client::ResourceProfile;
use max_proto::payload::*;
use std::time::Instant;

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

#[test]
fn l01_incoming_events_dedup_silent_and_typing_ttl() {
    let mut cache = max_client::ClientCache::new();
    cache.my_id = 10;

    let msg = Message {
        id: 50,
        time: 1_000,
        sender: 20,
        text: "silent hello".to_owned(),
        ..Default::default()
    };
    let notif = NotifMessage {
        chat_id: 77,
        message: msg.clone(),
        chat: None,
        unread: None,
        mark: None,
        prev_message_id: None,
        ttl: None,
        invisible: false,
        post_id: None,
    };

    cache.apply_incoming_message(&notif);
    assert_eq!(cache.chats[&77].new_messages, 1);
    // Exact duplicate without explicit unread must NOT double-increment.
    cache.apply_incoming_message(&notif);
    assert_eq!(cache.chats[&77].new_messages, 1);

    // Typing TTL is 6s.
    let t0 = Instant::now();
    cache.apply_typing(
        &NotifTyping {
            chat_id: 77,
            user_id: 20,
            typing_type: None,
        },
        t0,
    );
    assert!(cache
        .typing_label(77, t0 + Duration::from_secs(5))
        .is_some());
    cache.prune_expired(t0 + Duration::from_secs(7));
    assert!(cache
        .typing_label(77, t0 + Duration::from_secs(7))
        .is_none());
}

#[cfg(feature = "sqlite")]
#[tokio::test]
async fn l02_read_mark_monotonic_and_ignores_other_user_unread() {
    let temp = TempDbPath::new("l02_read_mark");
    let db = max_client::SqliteStore::open(&temp.0).await.unwrap();
    db.set_sync_marker("my_id", "10").await.unwrap();

    let mut chat = Chat {
        id: 700,
        chat_type: "DIALOG".to_owned(),
        new_messages: 5,
        ..Default::default()
    };
    chat.participants.insert(10, 0);
    chat.participants.insert(20, 0);
    db.upsert_chat(&chat).await.unwrap();

    let mut cache = max_client::ClientCache::new();
    cache.my_id = 10;
    cache.upsert_chat(chat);

    // 1. Own position 200, unread 2 -> stale 100, unread 7 must stay 200 and 2.
    cache.apply_chat_marked_read(700, 200, 2);
    cache.apply_chat_marked_read(700, 100, 7);
    cache.apply_read_mark(&NotifMark {
        chat_id: 700,
        user_id: 10,
        mark: 100,
        unread: 7,
    });
    assert_eq!(cache.chats[&700].participants[&10], 200);
    assert_eq!(cache.chats[&700].new_messages, 2);

    db.update_chat_read_mark(700, 10, 200, 2).await.unwrap();
    db.update_chat_read_mark(700, 10, 100, 7).await.unwrap();

    // 2. Other user position 300, unread 0 must NOT alter own unread count.
    cache.apply_read_mark(&NotifMark {
        chat_id: 700,
        user_id: 20,
        mark: 300,
        unread: 0,
    });
    assert_eq!(cache.chats[&700].participants[&20], 300);
    assert_eq!(cache.chats[&700].new_messages, 2);

    db.update_chat_read_mark(700, 20, 300, 0).await.unwrap();
    let mid = db.get_chat(700).await.unwrap().unwrap();
    assert_eq!(mid.participants[&10], 200);
    assert_eq!(mid.participants[&20], 300);
    assert_eq!(mid.new_messages, 2);

    // 3. Equal mark with new unread updates unread without moving mark back.
    cache.apply_read_mark(&NotifMark {
        chat_id: 700,
        user_id: 10,
        mark: 200,
        unread: 3,
    });
    assert_eq!(cache.chats[&700].participants[&10], 200);
    assert_eq!(cache.chats[&700].new_messages, 3);

    // 4. Own position 400, unread -1 -> clamped to 0, duplicate is idempotent.
    cache.apply_read_mark(&NotifMark {
        chat_id: 700,
        user_id: 10,
        mark: 400,
        unread: -1,
    });
    cache.apply_read_mark(&NotifMark {
        chat_id: 700,
        user_id: 10,
        mark: 400,
        unread: -1,
    });
    assert_eq!(cache.chats[&700].participants[&10], 400);
    assert_eq!(cache.chats[&700].new_messages, 0);

    db.update_chat_read_mark(700, 10, 400, -1).await.unwrap();
    db.update_chat_read_mark(700, 10, 400, -1).await.unwrap();
    drop(db);

    let reopened = max_client::SqliteStore::open(&temp.0).await.unwrap();
    let loaded = reopened.get_chat(700).await.unwrap().unwrap();
    assert_eq!(loaded.participants[&10], 400);
    assert_eq!(loaded.participants[&20], 300);
    assert_eq!(loaded.new_messages, 0);
}

#[tokio::test]
async fn l03_reconnect_now_and_shutdown_race_with_empty_backoff() {
    let accepted = Arc::new(AtomicUsize::new(0));
    let accepted_srv = accepted.clone();
    let connector = MockConnector::new(move |idx, stream| {
        accepted_srv.fetch_add(1, Ordering::SeqCst);
        async move {
            let (mut r, mut w) = split_server(stream);
            perform_mock_handshake(&mut r, &mut w).await;
            while let Ok(req) = r.recv_packet().await {
                if req.opcode_enum() == Opcode::Ping {
                    w.send_packet(&ok(&req, EmptyRequest::default()))
                        .await
                        .unwrap();
                } else if idx > 10 {
                    break;
                }
            }
        }
    });

    let client = MaxClient::builder()
        .store(logged_in_store())
        .connector(connector)
        .auto_reconnect(true)
        .reconnect_backoff(vec![]) // must NOT panic on empty backoff
        .max_reconnect_attempts(3)
        .connect()
        .await
        .unwrap();

    assert_eq!(accepted.load(Ordering::SeqCst), 1);
    client.reconnect_now();
    // Wait briefly until the second connection completes handshake.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    while accepted.load(Ordering::SeqCst) < 2 && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    assert!(accepted.load(Ordering::SeqCst) >= 2);
    // Race reconnect_now with shutdown: shutdown must win cleanly without hanging.
    client.reconnect_now();
    client.shutdown().await;
    assert!(matches!(
        client.connection_state(),
        max_client::ConnectionState::Disconnected
    ));
}

#[tokio::test]
async fn l06_slow_subscriber_lags_while_fast_receives_all() {
    let trigger = Arc::new(tokio::sync::Notify::new());
    let trigger_srv = trigger.clone();
    let connector = MockConnector::new(move |_, stream| {
        let trigger_srv = trigger_srv.clone();
        async move {
            let (mut r, mut w) = split_server(stream);
            perform_mock_handshake(&mut r, &mut w).await;
            let mut spawned_burst = false;
            loop {
                tokio::select! {
                    _ = trigger_srv.notified(), if !spawned_burst => {
                        spawned_burst = true;
                        for i in 0..256i64 {
                            let pkt = Packet::from_msgpack(
                                PacketCmd::RequestOrNotif,
                                (i + 10) as u16,
                                Opcode::NotifTyping,
                                &NotifTyping {
                                    chat_id: 77,
                                    user_id: 20 + (i % 5),
                                    typing_type: None,
                                },
                            )
                            .unwrap();
                            w.send_packet(&pkt).await.unwrap();
                        }
                    }
                    msg = r.recv_packet() => {
                        let Ok(req) = msg else { break; };
                        match req.opcode_enum() {
                            Opcode::FoldersGet => w
                                .send_packet(&ok(
                                    &req,
                                    FoldersGetResponse {
                                        folders: vec![],
                                        folders_order: vec![],
                                        folder_sync: 1,
                                    },
                                ))
                                .await
                                .unwrap(),
                            Opcode::ChatInfo => w
                                .send_packet(&ok(&req, ChatInfoResponse { chats: vec![] }))
                                .await
                                .unwrap(),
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
        .resource_profile(ResourceProfile::Compact) // capacity = 128
        .auto_reconnect(false)
        .connect()
        .await
        .unwrap();

    let mut slow_rx = client.subscribe();
    let mut fast_rx = client.subscribe();

    let fast_task = tokio::spawn(async move {
        let mut received = 0usize;
        while received < 256 {
            match tokio::time::timeout(Duration::from_secs(5), fast_rx.recv()).await {
                Ok(Ok(Update::Typing(_))) => received += 1,
                Ok(Ok(_)) => {}
                Ok(Err(tokio::sync::broadcast::error::RecvError::Lagged(n))) => {
                    panic!("fast subscriber unexpectedly lagged by {n}");
                }
                _ => break,
            }
        }
        received
    });

    trigger.notify_one();
    assert_eq!(fast_task.await.unwrap(), 256);

    // Slow subscriber paused during 256 updates at capacity 128 must detect Lagged.
    let mut saw_lagged = false;
    loop {
        match slow_rx.try_recv() {
            Err(tokio::sync::broadcast::error::TryRecvError::Lagged(n)) => {
                assert!(n > 0);
                saw_lagged = true;
                break;
            }
            Ok(_) => continue,
            Err(_) => break,
        }
    }
    assert!(saw_lagged, "expected slow subscriber to report Lagged");

    // Reconcile restores consistent state after lag.
    client.reconcile_after_lag(None).await.unwrap();
    client.shutdown().await;
}
