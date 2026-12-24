use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

#[cfg(feature = "json-store")]
use max_client::JsonFileStore;
use max_client::{
    BoxedTransport, ClientError, MaxClient, MemoryStore, SendMessageBuilder, SessionRecord,
    SessionStore, TransportConnector, Update,
};
use max_proto::payload::{
    Chat, Contact, Folder, FoldersGetResponse, LoginResponse, Message, MsgSendRequest,
    MsgSendResponse, NotifMessage, Profile, SessionInfo, SessionInitResponse, SessionsInfoResponse,
    TamError,
};
use max_proto::{Opcode, Packet, PacketCmd};
use max_transport_native::{GenericPacketReader, GenericPacketWriter, TransportError};
use tokio::io::{duplex, DuplexStream};
use tokio::sync::mpsc;

type ServerHandler =
    Arc<dyn Fn(usize, DuplexStream) -> Pin<Box<dyn Future<Output = ()> + Send>> + Send + Sync>;

struct MockConnector {
    attempt: AtomicUsize,
    handler: ServerHandler,
}

impl MockConnector {
    fn new<F, Fut>(f: F) -> Self
    where
        F: Fn(usize, DuplexStream) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        Self {
            attempt: AtomicUsize::new(0),
            handler: Arc::new(move |idx, stream| Box::pin(f(idx, stream))),
        }
    }
}

impl TransportConnector for MockConnector {
    fn connect(
        &self,
    ) -> Pin<Box<dyn Future<Output = Result<BoxedTransport, TransportError>> + Send + '_>> {
        let idx = self.attempt.fetch_add(1, Ordering::SeqCst);
        let handler = Arc::clone(&self.handler);
        Box::pin(async move {
            let (client_io, server_io) = duplex(64 * 1024);
            tokio::spawn(handler(idx, server_io));
            Ok(BoxedTransport::from_io(client_io))
        })
    }
}

fn split_server(
    stream: DuplexStream,
) -> (
    GenericPacketReader<tokio::io::ReadHalf<DuplexStream>>,
    GenericPacketWriter<tokio::io::WriteHalf<DuplexStream>>,
) {
    let (r, w) = tokio::io::split(stream);
    (GenericPacketReader::new(r), GenericPacketWriter::new(w))
}

fn logged_in_store() -> MemoryStore {
    let store = MemoryStore::default();
    let mut rec = SessionRecord::new_random(1_700_000_000_000);
    rec.login_token = Some("valid_test_token".to_owned());
    store.save(&rec).unwrap();
    store
}

async fn perform_mock_handshake(
    reader: &mut GenericPacketReader<tokio::io::ReadHalf<DuplexStream>>,
    writer: &mut GenericPacketWriter<tokio::io::WriteHalf<DuplexStream>>,
) {
    let init = reader.recv_packet().await.unwrap();
    assert_eq!(init.opcode_enum(), Opcode::SessionInit);
    writer
        .send_packet(
            &Packet::from_msgpack(
                PacketCmd::ResponseOk,
                init.seq,
                Opcode::SessionInit,
                &SessionInitResponse {
                    calls_seed: Some(777),
                    ..Default::default()
                },
            )
            .unwrap(),
        )
        .await
        .unwrap();

    let login = reader.recv_packet().await.unwrap();
    assert_eq!(login.opcode_enum(), Opcode::Login);
    let login_resp = LoginResponse {
        profile: Some(Profile {
            contact: Contact {
                id: 10,
                ..Default::default()
            },
            ..Default::default()
        }),
        chats: vec![Chat {
            id: 0,
            chat_type: "DIALOG".into(),
            owner: Some(10),
            ..Default::default()
        }],
        time: 1_710_000_000_000,
        ..Default::default()
    };
    writer
        .send_packet(
            &Packet::from_msgpack(PacketCmd::ResponseOk, login.seq, Opcode::Login, &login_resp)
                .unwrap(),
        )
        .await
        .unwrap();
}

#[tokio::test]
async fn session_init_login_and_out_of_order_concurrent_rpcs() {
    let connector = MockConnector::new(|_, stream| async move {
        let (mut r, mut w) = split_server(stream);
        perform_mock_handshake(&mut r, &mut w).await;

        let req1 = r.recv_packet().await.unwrap();
        let req2 = r.recv_packet().await.unwrap();

        // Respond in reverse order to verify seq -> oneshot correlation!
        let reply_for = |pkt: Packet| match pkt.opcode_enum() {
            Opcode::FoldersGet => Packet::from_msgpack(
                PacketCmd::ResponseOk,
                pkt.seq,
                Opcode::FoldersGet,
                &FoldersGetResponse {
                    folder_sync: 99,
                    folders: vec![Folder {
                        id: "work".into(),
                        title: "Работа".into(),
                        ..Default::default()
                    }],
                    folders_order: vec!["work".into()],
                },
            )
            .unwrap(),
            Opcode::SessionsInfo => Packet::from_msgpack(
                PacketCmd::ResponseOk,
                pkt.seq,
                Opcode::SessionsInfo,
                &SessionsInfoResponse {
                    sessions: vec![SessionInfo {
                        client: "MAX Rust".into(),
                        current: true,
                        ..Default::default()
                    }],
                },
            )
            .unwrap(),
            other => panic!("unexpected opcode {other}"),
        };

        w.send_packet(&reply_for(req2)).await.unwrap();
        w.send_packet(&reply_for(req1)).await.unwrap();
    });

    let client = MaxClient::builder()
        .store(logged_in_store())
        .connector(connector)
        .auto_reconnect(false)
        .connect()
        .await
        .unwrap();

    let folders_api = client.folders();
    let sessions_api = client.sessions();
    let (folders_res, sessions_res) = tokio::join!(folders_api.list(0), sessions_api.list());
    let folders = folders_res.unwrap();
    let sessions = sessions_res.unwrap();
    assert_eq!(folders.folder_sync, 99);
    assert_eq!(folders.folders[0].title, "Работа");
    assert_eq!(sessions.sessions[0].client, "MAX Rust");

    client.shutdown().await;
}

#[tokio::test]
async fn oneshot_request_times_out_and_cleans_up() {
    let connector = MockConnector::new(|_, stream| async move {
        let (mut r, mut w) = split_server(stream);
        perform_mock_handshake(&mut r, &mut w).await;
        // Read request and intentionally never reply
        let _req = r.recv_packet().await;
        tokio::time::sleep(Duration::from_secs(2)).await;
    });

    let client = MaxClient::builder()
        .store(logged_in_store())
        .connector(connector)
        .request_timeout(Duration::from_millis(120))
        .auto_reconnect(false)
        .connect()
        .await
        .unwrap();

    let err = client.folders().list(0).await.unwrap_err();
    assert!(
        matches!(
            err,
            ClientError::Timeout {
                opcode: Opcode::FoldersGet,
                ..
            }
        ),
        "expected Timeout, got {err:?}"
    );
    client.shutdown().await;
}

#[tokio::test]
async fn socket_drop_fails_inflight_immediately_and_auto_reconnects() {
    let connector = MockConnector::new(|attempt, stream| async move {
        let (mut r, mut w) = split_server(stream);
        perform_mock_handshake(&mut r, &mut w).await;

        if attempt == 0 {
            // Wait for first RPC, then drop socket immediately
            let _req = r.recv_packet().await.unwrap();
            drop(r);
            drop(w);
        } else {
            // On second connection, serve the RPC cleanly
            let req = r.recv_packet().await.unwrap();
            assert_eq!(req.opcode_enum(), Opcode::SessionsInfo);
            w.send_packet(
                &Packet::from_msgpack(
                    PacketCmd::ResponseOk,
                    req.seq,
                    Opcode::SessionsInfo,
                    &SessionsInfoResponse {
                        sessions: vec![SessionInfo {
                            client: "Reconnected".into(),
                            ..Default::default()
                        }],
                    },
                )
                .unwrap(),
            )
            .await
            .unwrap();
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    });

    let client = MaxClient::builder()
        .store(logged_in_store())
        .connector(connector)
        .auto_reconnect(true)
        .reconnect_backoff(vec![Duration::from_millis(30)])
        .connect()
        .await
        .unwrap();

    let mut updates = client.subscribe();

    let first_err = client.sessions().list().await.unwrap_err();
    assert!(
        matches!(first_err, ClientError::Disconnected),
        "expected immediate Disconnected, got {first_err:?}"
    );

    // Wait for LoggedIn update from the automatic reconnect
    let reconnected = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            if let Ok(Update::LoggedIn(_)) = updates.recv().await {
                break;
            }
        }
    })
    .await;
    assert!(reconnected.is_ok(), "client did not reconnect in time");

    let sess = client.sessions().list().await.unwrap();
    assert_eq!(sess.sessions[0].client, "Reconnected");
    client.shutdown().await;
}

#[tokio::test]
async fn incoming_notif_message_sends_ack_and_broadcasts_update() {
    let (ack_tx, mut ack_rx) = mpsc::unbounded_channel::<Packet>();
    let ready_for_push = Arc::new(tokio::sync::Notify::new());
    let ready_server = Arc::clone(&ready_for_push);
    let connector = MockConnector::new(move |_, stream| {
        let ack_tx = ack_tx.clone();
        let ready_server = Arc::clone(&ready_server);
        async move {
            let (mut r, mut w) = split_server(stream);
            perform_mock_handshake(&mut r, &mut w).await;

            ready_server.notified().await;

            let notif = NotifMessage {
                chat_id: 500,
                message: Message {
                    id: 9001,
                    sender: 20,
                    time: 1_710_000_005_000,
                    text: "Привет!".into(),
                    ..Default::default()
                },
                unread: Some(1),
                ..Default::default()
            };
            w.send_packet(
                &Packet::from_msgpack(PacketCmd::RequestOrNotif, 42, Opcode::NotifMessage, &notif)
                    .unwrap(),
            )
            .await
            .unwrap();

            // Capture the mandatory ACK sent back by MobileSession
            let ack = r.recv_packet().await.unwrap();
            let _ = ack_tx.send(ack);
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    });

    let client = MaxClient::builder()
        .store(logged_in_store())
        .connector(connector)
        .auto_reconnect(false)
        .connect()
        .await
        .unwrap();

    let mut updates = client.subscribe();
    ready_for_push.notify_one();
    let ack = tokio::time::timeout(Duration::from_secs(2), ack_rx.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(ack.cmd, PacketCmd::ResponseOk);
    assert_eq!(ack.seq, 42);
    assert_eq!(ack.opcode_enum(), Opcode::NotifMessage);

    let got_update = tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if let Ok(Update::NewMessage(m)) = updates.recv().await {
                return m;
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(got_update.message.text, "Привет!");
    assert!(client.cache().read().unwrap().messages.contains_key(&500));

    client.shutdown().await;
}

#[tokio::test]
async fn send_retries_once_on_not_ready_and_fail_login_token_emits_session_expired() {
    let connector = MockConnector::new(|_, stream| async move {
        let (mut r, mut w) = split_server(stream);
        perform_mock_handshake(&mut r, &mut w).await;

        // 1st MSG_SEND -> not.ready
        let first = r.recv_packet().await.unwrap();
        assert_eq!(first.opcode_enum(), Opcode::MsgSend);
        let decoded_req: MsgSendRequest = first.decode_msgpack().unwrap();
        assert_eq!(decoded_req.user_id, Some(10));
        w.send_packet(
            &Packet::from_msgpack(
                PacketCmd::ResponseErr,
                first.seq,
                Opcode::MsgSend,
                &TamError {
                    error: "not.ready".into(),
                    ..Default::default()
                },
            )
            .unwrap(),
        )
        .await
        .unwrap();

        // 2nd MSG_SEND (auto-retry) -> OK
        let second = r.recv_packet().await.unwrap();
        assert_eq!(second.opcode_enum(), Opcode::MsgSend);
        w.send_packet(
            &Packet::from_msgpack(
                PacketCmd::ResponseOk,
                second.seq,
                Opcode::MsgSend,
                &MsgSendResponse {
                    chat_id: 0,
                    message: Some(Message {
                        id: 123,
                        sender: 10,
                        time: 1_710_000_010_000,
                        text: "retried".into(),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
            )
            .unwrap(),
        )
        .await
        .unwrap();

        // 3rd request -> FAIL_LOGIN_TOKEN
        let third = r.recv_packet().await.unwrap();
        w.send_packet(
            &Packet::from_msgpack(
                PacketCmd::ResponseErr,
                third.seq,
                third.opcode_enum(),
                &TamError {
                    error: "FAIL_LOGIN_TOKEN".into(),
                    ..Default::default()
                },
            )
            .unwrap(),
        )
        .await
        .unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
    });

    let client = MaxClient::builder()
        .store(logged_in_store())
        .connector(connector)
        .auto_reconnect(true)
        .connect()
        .await
        .unwrap();

    let mut updates = client.subscribe();

    let sent = client
        .messages()
        .send(SendMessageBuilder::new(0).text("retried"))
        .await
        .unwrap();
    assert_eq!(sent.message.unwrap().id, 123);

    let expired_err = client.folders().list(0).await.unwrap_err();
    assert!(expired_err.is_session_expired());

    let got_expired_update = tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if let Ok(Update::SessionExpired) = updates.recv().await {
                break;
            }
        }
    })
    .await;
    assert!(got_expired_update.is_ok());

    client.shutdown().await;
}

#[cfg(feature = "json-store")]
#[test]
fn json_file_store_writes_atomically_without_tmp_leftovers() {
    let dir = std::env::temp_dir().join(format!("max_client_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("session.json");

    let store = JsonFileStore::new(&path);
    assert!(store.load().unwrap().is_none());

    let mut rec = SessionRecord::new_random(1_700_000_000_000);
    rec.login_token = Some("atomic_tok".into());
    store.save(&rec).unwrap();

    let loaded = store.load().unwrap().unwrap();
    assert_eq!(loaded, rec);

    let entries: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(entries, vec!["session.json".to_owned()]);

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn v11_crud_stickers_stories_calls_and_notifs_work_over_mock_server() {
    use max_proto::payload::OutgoingAttach;
    use max_proto::payload::{
        ChatLink, ChatLinkCreateRequest, ChatLinkCreateResponse, ChatLinksListResponse,
        FoldersUpdateRequest, FoldersUpdateResponse, LinkInfoResponse, MsgGetResponse,
        MsgSendCallbackResponse, NotifCallStart, NotifStoriesUpdate, StickerInfo,
        StickerSuggestResponse, StoriesGetByStoryIdResponse, StoriesListResponse,
        StoriesSendRequest, StoriesSendResponse, Story, VideoChatStartResponse,
    };

    let ready_push = Arc::new(tokio::sync::Notify::new());
    let ready_srv = Arc::clone(&ready_push);
    let connector = MockConnector::new(move |_, stream| {
        let ready_srv = Arc::clone(&ready_srv);
        async move {
            let (mut r, mut w) = split_server(stream);
            perform_mock_handshake(&mut r, &mut w).await;

            // Handle RPCs sequentially
            for _ in 0..10 {
                let req = match r.recv_packet().await {
                    Ok(p) => p,
                    Err(_) => break,
                };
                let resp = match req.opcode_enum() {
                    Opcode::FoldersUpdate => Packet::from_msgpack(
                        PacketCmd::ResponseOk,
                        req.seq,
                        Opcode::FoldersUpdate,
                        &FoldersUpdateResponse {
                            folder_sync: 10,
                            folders: vec![Folder {
                                id: "f_new".into(),
                                title: "Проект".into(),
                                ..Default::default()
                            }],
                            folders_order: vec!["f_new".into()],
                            folder: None,
                        },
                    )
                    .unwrap(),
                    Opcode::ChatLinkCreate => Packet::from_msgpack(
                        PacketCmd::ResponseOk,
                        req.seq,
                        Opcode::ChatLinkCreate,
                        &ChatLinkCreateResponse {
                            link: Some("https://max.ru/join/xyz".into()),
                            chat_link: Some(ChatLink {
                                link: "https://max.ru/join/xyz".into(),
                                chat_id: Some(500),
                                ..Default::default()
                            }),
                            chat: None,
                        },
                    )
                    .unwrap(),
                    Opcode::ChatLinksList => Packet::from_msgpack(
                        PacketCmd::ResponseOk,
                        req.seq,
                        Opcode::ChatLinksList,
                        &ChatLinksListResponse {
                            links: vec![ChatLink {
                                link: "https://max.ru/join/xyz".into(),
                                ..Default::default()
                            }],
                            marker: None,
                        },
                    )
                    .unwrap(),
                    Opcode::LinkInfo => Packet::from_msgpack(
                        PacketCmd::ResponseOk,
                        req.seq,
                        Opcode::LinkInfo,
                        &LinkInfoResponse {
                            chat_id: Some(500),
                            ..Default::default()
                        },
                    )
                    .unwrap(),
                    Opcode::MsgGet => Packet::from_msgpack(
                        PacketCmd::ResponseOk,
                        req.seq,
                        Opcode::MsgGet,
                        &MsgGetResponse {
                            messages: vec![Message {
                                id: 777,
                                text: "fetched by id".into(),
                                ..Default::default()
                            }],
                        },
                    )
                    .unwrap(),
                    Opcode::MsgSendCallback => Packet::from_msgpack(
                        PacketCmd::ResponseOk,
                        req.seq,
                        Opcode::MsgSendCallback,
                        &MsgSendCallbackResponse {
                            callback_answer: Some("Готово!".into()),
                            ..Default::default()
                        },
                    )
                    .unwrap(),
                    Opcode::MsgSend => {
                        let sent_req: MsgSendRequest = req.decode_msgpack().unwrap();
                        assert_eq!(sent_req.message.attaches.len(), 1);
                        Packet::from_msgpack(
                            PacketCmd::ResponseOk,
                            req.seq,
                            Opcode::MsgSend,
                            &MsgSendResponse {
                                chat_id: 500,
                                message: Some(Message {
                                    id: 888,
                                    cid: Some(sent_req.message.cid),
                                    ..Default::default()
                                }),
                                ..Default::default()
                            },
                        )
                        .unwrap()
                    }
                    Opcode::StickerSuggest => Packet::from_msgpack(
                        PacketCmd::ResponseOk,
                        req.seq,
                        Opcode::StickerSuggest,
                        &StickerSuggestResponse {
                            stickers: vec![StickerInfo {
                                id: 321,
                                width: 512,
                                height: 512,
                                ..Default::default()
                            }],
                            sticker_ids: vec![321],
                        },
                    )
                    .unwrap(),
                    Opcode::StoriesList => Packet::from_msgpack(
                        PacketCmd::ResponseOk,
                        req.seq,
                        Opcode::StoriesList,
                        &StoriesListResponse {
                            stories: vec![Story {
                                id: 901,
                                owner_id: 20,
                                ..Default::default()
                            }],
                            ..Default::default()
                        },
                    )
                    .unwrap(),
                    Opcode::StoriesSend => Packet::from_msgpack(
                        PacketCmd::ResponseOk,
                        req.seq,
                        Opcode::StoriesSend,
                        &StoriesSendResponse {
                            story: Some(Story {
                                id: 902,
                                owner_id: 10,
                                ..Default::default()
                            }),
                        },
                    )
                    .unwrap(),
                    Opcode::StoriesGetByStoryId => Packet::from_msgpack(
                        PacketCmd::ResponseOk,
                        req.seq,
                        Opcode::StoriesGetByStoryId,
                        &StoriesGetByStoryIdResponse {
                            stories: vec![Story {
                                id: 902,
                                owner_id: 10,
                                ..Default::default()
                            }],
                            story: None,
                        },
                    )
                    .unwrap(),
                    Opcode::VideoChatStart => Packet::from_msgpack(
                        PacketCmd::ResponseOk,
                        req.seq,
                        Opcode::VideoChatStart,
                        &VideoChatStartResponse {
                            conversation_id: "conv_test".into(),
                            join_link: Some("https://max.ru/call/1".into()),
                            ..Default::default()
                        },
                    )
                    .unwrap(),
                    other => panic!("unexpected opcode {other}"),
                };
                w.send_packet(&resp).await.unwrap();
            }

            ready_srv.notified().await;
            // Push NOTIF_STORIES_UPDATE (216) and NOTIF_CALL_START (137)
            w.send_packet(
                &Packet::from_msgpack(
                    PacketCmd::RequestOrNotif,
                    1,
                    Opcode::NotifStoriesUpdate,
                    &NotifStoriesUpdate {
                        owner_id: Some(20),
                        stories: vec![Story {
                            id: 905,
                            owner_id: 20,
                            ..Default::default()
                        }],
                        deleted_ids: Vec::new(),
                    },
                )
                .unwrap(),
            )
            .await
            .unwrap();
            w.send_packet(
                &Packet::from_msgpack(
                    PacketCmd::RequestOrNotif,
                    2,
                    Opcode::NotifCallStart,
                    &NotifCallStart {
                        conversation_id: "incoming_conv".into(),
                        caller_id: 20,
                        chat_id: Some(500),
                        is_video: true,
                        join_link: None,
                        internal_params: None,
                    },
                )
                .unwrap(),
            )
            .await
            .unwrap();
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    });

    let client = MaxClient::builder()
        .store(logged_in_store())
        .connector(connector)
        .auto_reconnect(false)
        .connect()
        .await
        .unwrap();

    let mut updates = client.subscribe();

    let f_resp = client
        .folders()
        .update(FoldersUpdateRequest {
            id: "f_new".into(),
            title: "Проект".into(),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(f_resp.folder_sync, 10);
    assert_eq!(client.cache().read().unwrap().folders[0].title, "Проект");

    let link_resp = client
        .chats()
        .create_link(ChatLinkCreateRequest {
            chat_id: 500,
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(link_resp.link.as_deref(), Some("https://max.ru/join/xyz"));

    let links = client.chats().list_links(500, None, None).await.unwrap();
    assert_eq!(links.links.len(), 1);

    let info = client
        .chats()
        .link_info("https://max.ru/join/xyz")
        .await
        .unwrap();
    assert_eq!(info.chat_id, Some(500));

    let fetched = client.messages().get_by_ids(500, vec![777]).await.unwrap();
    assert_eq!(fetched.messages[0].text, "fetched by id");

    let cb = client
        .messages()
        .send_callback(500, 777, "cb_1", Some("ok".into()), None)
        .await
        .unwrap();
    assert_eq!(cb.callback_answer.as_deref(), Some("Готово!"));

    let sent = client
        .messages()
        .send(SendMessageBuilder::new(500).attach(OutgoingAttach::sticker(321)))
        .await
        .unwrap();
    assert_eq!(sent.message.unwrap().id, 888);

    let stickers = client.stickers().suggest("привет", Some(5)).await.unwrap();
    assert_eq!(stickers.stickers[0].id, 321);

    let stories = client.stories().list(None, None).await.unwrap();
    assert_eq!(stories.stories[0].id, 901);

    let sent_story = client
        .stories()
        .send(StoriesSendRequest {
            cid: 123,
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(sent_story.story.unwrap().id, 902);

    // 11th request wouldn't fit loop 0..10 above; check story notification + call notification:
    ready_push.notify_one();
    let mut got_story = false;
    let mut got_call = false;
    let _ = tokio::time::timeout(Duration::from_secs(2), async {
        while !(got_story && got_call) {
            match updates.recv().await {
                Ok(Update::StoriesUpdated(s)) => {
                    assert_eq!(s.stories[0].id, 905);
                    got_story = true;
                }
                Ok(Update::IncomingCall(c)) => {
                    assert_eq!(c.conversation_id, "incoming_conv");
                    assert!(c.is_video);
                    got_call = true;
                }
                _ => {}
            }
        }
    })
    .await;
    assert!(got_story && got_call);
    client.shutdown().await;
}

#[tokio::test]
async fn native_tls_connector_fails_over_to_fallback_endpoint() {
    use max_client::NativeTlsConnector;
    use max_transport_native::{Endpoint, TrustConfig};
    use tokio::net::TcpListener;

    // Dead port: connect immediately fails/refused
    let dead_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let dead_port = dead_listener.local_addr().unwrap().port();
    drop(dead_listener);

    // Second port accepts TCP and immediately closes (causing TLS EOF, proving failover reached it!)
    let fallback_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let fallback_port = fallback_listener.local_addr().unwrap().port();
    let accept_task = tokio::spawn(async move {
        let (_sock, _) = fallback_listener.accept().await.unwrap();
        true
    });

    let connector = NativeTlsConnector::new(
        Endpoint {
            host: "127.0.0.1".into(),
            port: dead_port,
            connect_timeout: Duration::from_secs(2),
        },
        TrustConfig::default(),
    )
    .with_fallback_endpoints(vec![Endpoint {
        host: "127.0.0.1".into(),
        port: fallback_port,
        connect_timeout: Duration::from_secs(2),
    }]);

    let res = connector.connect().await;
    assert!(res.is_err());
    assert!(
        tokio::time::timeout(Duration::from_secs(2), accept_task)
            .await
            .unwrap()
            .unwrap(),
        "connector should have tried fallback endpoint"
    );
}

#[cfg(feature = "sqlite")]
#[tokio::test]
async fn sqlite_store_hydrates_cache_and_flushes_outbox_on_login() {
    use max_client::SqliteStore;

    let sqlite = SqliteStore::open_in_memory().await.unwrap();
    let mut rec = SessionRecord::new_random(1_700_000_000_000);
    rec.login_token = Some("sqlite_tok".into());
    sqlite.save_session_async(&rec).await.unwrap();

    // Seed an outbox message before connecting
    let queued_req = MsgSendRequest::text(500, None, 445566, "from outbox".into(), None);
    let outbox_id = sqlite
        .enqueue_outbox(500, 445566, &queued_req, 1_000)
        .await
        .unwrap();

    let flushed = Arc::new(tokio::sync::Notify::new());
    let flushed_srv = Arc::clone(&flushed);
    let connector = MockConnector::new(move |_, stream| {
        let flushed_srv = Arc::clone(&flushed_srv);
        async move {
            let (mut r, mut w) = split_server(stream);
            perform_mock_handshake(&mut r, &mut w).await;

            let req = r.recv_packet().await.unwrap();
            assert_eq!(req.opcode_enum(), Opcode::MsgSend);
            let sent: MsgSendRequest = req.decode_msgpack().unwrap();
            assert_eq!(sent.message.cid, 445566);
            w.send_packet(
                &Packet::from_msgpack(
                    PacketCmd::ResponseOk,
                    req.seq,
                    Opcode::MsgSend,
                    &MsgSendResponse {
                        chat_id: 500,
                        message: Some(Message {
                            id: 7771,
                            cid: Some(445566),
                            text: "from outbox".into(),
                            ..Default::default()
                        }),
                        ..Default::default()
                    },
                )
                .unwrap(),
            )
            .await
            .unwrap();
            flushed_srv.notify_one();
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
    });

    let client = MaxClient::builder()
        .sqlite_store(sqlite.clone())
        .connector(connector)
        .auto_reconnect(false)
        .connect()
        .await
        .unwrap();

    tokio::time::timeout(Duration::from_secs(2), flushed.notified())
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;

    // Outbox item must be removed once flushed
    assert!(sqlite.due_outbox(i64::MAX, 10).await.unwrap().is_empty());
    let _ = outbox_id;

    // Cache should contain the chat from handshake and flushed message
    assert!(client.cache().read().unwrap().chats.contains_key(&0));
    client.shutdown().await;
}

#[cfg(feature = "webrtc")]
#[tokio::test]
async fn calls_api_start_with_webrtc_engine_sends_sdp_offer() {
    use max_client::WebRtcCallSession;
    use max_proto::payload::{VideoChatStartRequest, VideoChatStartResponse};

    let connector = MockConnector::new(|_, stream| async move {
        let (mut r, mut w) = split_server(stream);
        perform_mock_handshake(&mut r, &mut w).await;

        let req = r.recv_packet().await.unwrap();
        assert_eq!(req.opcode_enum(), Opcode::VideoChatStart);
        let decoded: VideoChatStartRequest = req.decode_msgpack().unwrap();
        let params = decoded.internal_params.unwrap();
        let has_sdp = params.as_map().unwrap().iter().any(|(k, v)| {
            k.as_str() == Some("sdpOffer") && v.as_str().unwrap_or("").contains("v=0")
        });
        assert!(has_sdp);

        w.send_packet(
            &Packet::from_msgpack(
                PacketCmd::ResponseOk,
                req.seq,
                Opcode::VideoChatStart,
                &VideoChatStartResponse {
                    conversation_id: "rtc_conv_1".into(),
                    join_link: Some("https://max.ru/call/rtc_conv_1".into()),
                    ..Default::default()
                },
            )
            .unwrap(),
        )
        .await
        .unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
    });

    let client = MaxClient::builder()
        .store(logged_in_store())
        .connector(connector)
        .auto_reconnect(false)
        .connect()
        .await
        .unwrap();

    let rtc = WebRtcCallSession::new(Vec::new()).await.unwrap();
    let resp = client
        .calls()
        .start_with_engine(vec![20], None, true, &rtc)
        .await
        .unwrap();
    assert_eq!(resp.conversation_id, "rtc_conv_1");
    client.shutdown().await;
}

#[tokio::test]
async fn max_26_44_0_scheduled_contact_twofa_and_transcription_flows() {
    use max_proto::payload::{
        AuthCreateTrackResponse, AuthSetTwoFaRequest, AuthTwoFaDetailsResponse,
        AuthTwoFaPasswordInfo, DelayedAttributes, NotifMsgDelayed, NotifTranscription,
        TranscribeMediaRequest, TranscribeMediaResponse, TranscriptionStatus,
    };

    let connector = MockConnector::new(|_, stream| async move {
        let (mut r, mut w) = split_server(stream);
        perform_mock_handshake(&mut r, &mut w).await;

        // 1. Scheduled + silent + contact send
        let send_pkt = r.recv_packet().await.unwrap();
        assert_eq!(send_pkt.opcode_enum(), Opcode::MsgSend);
        let send_req: MsgSendRequest = send_pkt.decode_msgpack().unwrap();
        assert_eq!(send_req.silent, Some(true));
        assert_eq!(
            send_req.message.delayed_attributes,
            Some(DelayedAttributes {
                time_to_fire: 1_900_000_000_000,
                notify_sender: true
            })
        );
        assert_eq!(send_req.message.attaches.len(), 1);
        w.send_packet(
            &Packet::from_msgpack(
                PacketCmd::ResponseOk,
                send_pkt.seq,
                Opcode::MsgSend,
                &MsgSendResponse {
                    chat_id: 500,
                    message: Some(Message {
                        id: 800,
                        text: "scheduled".into(),
                        delayed_attributes: send_req.message.delayed_attributes,
                        ..Default::default()
                    }),
                    ..Default::default()
                },
            )
            .unwrap(),
        )
        .await
        .unwrap();

        // 2. TRANSCRIBE_MEDIA (202)
        let tr_pkt = r.recv_packet().await.unwrap();
        assert_eq!(tr_pkt.opcode_enum(), Opcode::TranscribeMedia);
        let tr_req: TranscribeMediaRequest = tr_pkt.decode_msgpack().unwrap();
        assert_eq!(tr_req.media_id, 42);
        w.send_packet(
            &Packet::from_msgpack(
                PacketCmd::ResponseOk,
                tr_pkt.seq,
                Opcode::TranscribeMedia,
                &TranscribeMediaResponse {
                    transcription: Some("Привет".into()),
                    transcription_status: Some(1),
                },
            )
            .unwrap(),
        )
        .await
        .unwrap();

        // 3. AUTH_2FA_DETAILS (104) + AUTH_CREATE_TRACK (112) + AUTH_SET_2FA (111)
        let det_pkt = r.recv_packet().await.unwrap();
        assert_eq!(det_pkt.opcode_enum(), Opcode::AuthTwoFaDetails);
        w.send_packet(
            &Packet::from_msgpack(
                PacketCmd::ResponseOk,
                det_pkt.seq,
                Opcode::AuthTwoFaDetails,
                &AuthTwoFaDetailsResponse {
                    password: Some(AuthTwoFaPasswordInfo {
                        enabled: false,
                        hint: None,
                        email: None,
                    }),
                },
            )
            .unwrap(),
        )
        .await
        .unwrap();

        let trk_pkt = r.recv_packet().await.unwrap();
        assert_eq!(trk_pkt.opcode_enum(), Opcode::AuthCreateTrack);
        w.send_packet(
            &Packet::from_msgpack(
                PacketCmd::ResponseOk,
                trk_pkt.seq,
                Opcode::AuthCreateTrack,
                &AuthCreateTrackResponse {
                    track_id: "trk_1".into(),
                },
            )
            .unwrap(),
        )
        .await
        .unwrap();

        let set_pkt = r.recv_packet().await.unwrap();
        assert_eq!(set_pkt.opcode_enum(), Opcode::AuthSetTwoFa);
        let set_req: AuthSetTwoFaRequest = set_pkt.decode_msgpack().unwrap();
        assert_eq!(set_req.track_id, "trk_1");
        w.send_packet(&Packet::empty(
            PacketCmd::ResponseOk,
            set_pkt.seq,
            Opcode::AuthSetTwoFa,
        ))
        .await
        .unwrap();

        // 4. Push NOTIF_MSG_DELAYED (154) and NOTIF_TRANSCRIPTION (293)
        w.send_packet(
            &Packet::from_msgpack(
                PacketCmd::RequestOrNotif,
                0,
                Opcode::NotifMsgDelayed,
                &NotifMsgDelayed {
                    chat_id: 500,
                    user_id: 10,
                    update_type_id: Some(1),
                    message_ids: vec![800],
                    ..Default::default()
                },
            )
            .unwrap(),
        )
        .await
        .unwrap();

        w.send_packet(
            &Packet::from_msgpack(
                PacketCmd::RequestOrNotif,
                0,
                Opcode::NotifTranscription,
                &NotifTranscription {
                    chat_id: 500,
                    message_id: 801,
                    media_id: 42,
                    transcription: Some("Расшифровка".into()),
                    transcription_status: Some(1),
                },
            )
            .unwrap(),
        )
        .await
        .unwrap();

        tokio::time::sleep(Duration::from_millis(100)).await;
    });

    let client = MaxClient::builder()
        .store(logged_in_store())
        .connector(connector)
        .auto_reconnect(false)
        .connect()
        .await
        .unwrap();
    let mut rx = client.subscribe();

    let send_resp = client
        .messages()
        .send(
            SendMessageBuilder::new(500)
                .text("scheduled")
                .silent(true)
                .schedule_at(1_900_000_000_000, true)
                .contact(
                    Some(77),
                    Some("BEGIN:VCARD\nFN:Bob\nEND:VCARD".into()),
                    None,
                ),
        )
        .await
        .unwrap();
    assert_eq!(send_resp.chat_id, 500);
    // Scheduled messages must not pollute the delivered messages feed
    assert!(!client.cache().read().unwrap().messages.contains_key(&500));

    let tr = client.messages().transcribe(500, 801, 42).await.unwrap();
    assert_eq!(tr.status(), Some(TranscriptionStatus::Success));
    assert_eq!(tr.transcription.as_deref(), Some("Привет"));

    let details = client.auth().two_fa_details(None).await.unwrap();
    assert!(!details.password.unwrap().enabled);

    let track = client.auth().create_two_fa_track().await.unwrap();
    client
        .auth()
        .set_two_fa(AuthSetTwoFaRequest::set_password(
            track.track_id,
            "my_pass",
            Some("hint".into()),
        ))
        .await
        .unwrap();

    let mut saw_delayed = false;
    let mut saw_tr = false;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    while tokio::time::Instant::now() < deadline && (!saw_delayed || !saw_tr) {
        if let Ok(Ok(ev)) = tokio::time::timeout(Duration::from_millis(200), rx.recv()).await {
            match ev {
                Update::DelayedMessageUpdated(n) if n.chat_id == 500 => saw_delayed = true,
                Update::TranscriptionUpdated(t)
                    if t.transcription.as_deref() == Some("Расшифровка") =>
                {
                    saw_tr = true;
                }
                _ => {}
            }
        }
    }
    assert!(saw_delayed, "expected Update::DelayedMessageUpdated");
    assert!(saw_tr, "expected Update::TranscriptionUpdated");
    client.shutdown().await;
}

#[cfg(feature = "sqlite")]
#[tokio::test]
async fn preserve_deleted_messages_and_edit_history_over_mock_server() {
    use max_client::SqliteStore;
    use max_proto::payload::NotifMsgDelete;

    let sqlite = SqliteStore::open_in_memory().await.unwrap();
    let mut rec = SessionRecord::new_random(1_700_000_000_000);
    rec.login_token = Some("valid_test_token".to_owned());
    sqlite.save_session_async(&rec).await.unwrap();

    let ready_push = Arc::new(tokio::sync::Notify::new());
    let ready_srv = Arc::clone(&ready_push);
    let connector = MockConnector::new(move |_, stream| {
        let ready_srv = Arc::clone(&ready_srv);
        async move {
            let (mut r, mut w) = split_server(stream);
            perform_mock_handshake(&mut r, &mut w).await;
            ready_srv.notified().await;

            // 1. Push initial incoming message
            w.send_packet(
                &Packet::from_msgpack(
                    PacketCmd::RequestOrNotif,
                    1,
                    Opcode::NotifMessage,
                    &NotifMessage {
                        chat_id: 500,
                        message: Message {
                            id: 901,
                            time: 100_000,
                            sender: 20,
                            text: "первая версия".into(),
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                )
                .unwrap(),
            )
            .await
            .unwrap();
            let _ack1 = r.recv_packet().await.unwrap();

            // 2. Push edited version of the same message
            w.send_packet(
                &Packet::from_msgpack(
                    PacketCmd::RequestOrNotif,
                    2,
                    Opcode::NotifMessage,
                    &NotifMessage {
                        chat_id: 500,
                        message: Message {
                            id: 901,
                            time: 100_000,
                            update_time: Some(105_000),
                            sender: 20,
                            text: "вторая версия".into(),
                            status: Some("EDITED".into()),
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                )
                .unwrap(),
            )
            .await
            .unwrap();
            let _ack2 = r.recv_packet().await.unwrap();

            // 3. Push remote delete notification
            w.send_packet(
                &Packet::from_msgpack(
                    PacketCmd::RequestOrNotif,
                    3,
                    Opcode::NotifMsgDelete,
                    &NotifMsgDelete {
                        chat_id: 500,
                        post_id: None,
                        message_ids: vec![901],
                        ttl: None,
                    },
                )
                .unwrap(),
            )
            .await
            .unwrap();

            tokio::time::sleep(Duration::from_millis(300)).await;
        }
    });

    let client = MaxClient::builder()
        .sqlite_store(sqlite.clone())
        .connector(connector)
        .auto_reconnect(false)
        .preserve_deleted_messages(true)
        .connect()
        .await
        .unwrap();

    let mut rx = client.subscribe();
    ready_push.notify_one();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    let mut saw_delete = false;
    while tokio::time::Instant::now() < deadline && !saw_delete {
        if let Ok(Ok(Update::MessagesDeleted(del))) =
            tokio::time::timeout(Duration::from_millis(200), rx.recv()).await
        {
            if del.chat_id == 500 && del.message_ids == vec![901] {
                saw_delete = true;
            }
        }
    }
    assert!(saw_delete, "expected Update::MessagesDeleted");
    // Give spawned SQLite writes a brief moment to complete
    tokio::time::sleep(Duration::from_millis(100)).await;

    // Cache still preserves the deleted message with edit_count == 1 and deleted_remotely_at.is_some()
    {
        let cache = client.cache().read().unwrap();
        let msgs = cache.messages.get(&500).unwrap();
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0].msg.text, "вторая версия");
        assert_eq!(msgs[0].edit_count, 1);
        assert!(msgs[0].deleted_remotely_at.is_some());
    }

    // SQLite persisted edit history + preserved deleted marker + FTS5 hit
    let history = sqlite.get_edit_history(500, 901).await.unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].old_text, "первая версия");
    assert_eq!(history[0].new_text, "вторая версия");

    let persisted = sqlite.list_messages_paginated(500, None, 10).await.unwrap();
    assert_eq!(persisted.len(), 1);
    assert!(persisted[0].deleted_remotely_at.is_some());

    let fts = sqlite
        .search_messages_fts("вторая", Some(500), 10)
        .await
        .unwrap();
    assert_eq!(fts.len(), 1);
    assert_eq!(fts[0].message_id, 901);

    client.shutdown().await;
}

#[tokio::test]
async fn unknown_notifications_and_invalid_payloads_do_not_break_later_requests() {
    let connector = MockConnector::new(|_, stream| async move {
        let (mut r, mut w) = split_server(stream);
        perform_mock_handshake(&mut r, &mut w).await;
        let req = r.recv_packet().await.unwrap();
        w.send_packet(&Packet::new(
            PacketCmd::RequestOrNotif,
            42,
            Opcode::Unknown(65000),
            vec![0x80],
        ))
        .await
        .unwrap();
        w.send_packet(
            &Packet::from_msgpack(
                PacketCmd::ResponseOk,
                req.seq,
                req.opcode_enum(),
                &"synthetic-private-value",
            )
            .unwrap(),
        )
        .await
        .unwrap();
        let req = r.recv_packet().await.unwrap();
        let reply = serde_json::json!({"sessions": [], "futureField": 123});
        w.send_packet(
            &Packet::from_msgpack(PacketCmd::ResponseOk, req.seq, req.opcode_enum(), &reply)
                .unwrap(),
        )
        .await
        .unwrap();
    });
    let client = MaxClient::builder()
        .store(logged_in_store())
        .connector(connector)
        .auto_reconnect(false)
        .connect()
        .await
        .unwrap();
    let err = client.sessions().list().await.unwrap_err();
    assert!(matches!(
        err,
        ClientError::MalformedResponse {
            opcode: Opcode::SessionsInfo
        }
    ));
    assert!(!format!("{err:?}").contains("synthetic-private-value"));
    assert!(client.sessions().list().await.unwrap().sessions.is_empty());
    client.shutdown().await;
}

#[tokio::test]
async fn stalled_handshake_expires_and_closes_transport() {
    let (tx, mut rx) = mpsc::channel(1);
    let connector = MockConnector::new(move |_, stream| {
        let tx = tx.clone();
        async move {
            let (mut r, _w) = split_server(stream);
            r.recv_packet().await.unwrap();
            tx.send(r.recv_packet().await.is_err()).await.unwrap();
        }
    });
    let result = MaxClient::builder()
        .connector(connector)
        .connect_timeout(Duration::from_millis(100))
        .request_timeout(Duration::from_millis(100))
        .connect_for_auth()
        .await;
    assert!(matches!(result, Err(ClientError::Timeout { .. })));
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(2), rx.recv())
            .await
            .unwrap(),
        Some(true)
    );
}

#[tokio::test]
async fn reconnect_budget_stops_after_two_failed_retries() {
    let connector = Arc::new(MockConnector::new(|attempt, stream| async move {
        if attempt == 0 {
            let (mut r, mut w) = split_server(stream);
            perform_mock_handshake(&mut r, &mut w).await;
            let _ = r.recv_packet().await;
        }
    }));
    let client = MaxClient::builder()
        .store(logged_in_store())
        .connector_arc(connector.clone())
        .max_reconnect_attempts(2)
        .reconnect_backoff(vec![Duration::from_millis(5)])
        .connect()
        .await
        .unwrap();
    assert!(client.sessions().list().await.is_err());
    tokio::time::timeout(Duration::from_secs(3), async {
        while !matches!(
            client.connection_state(),
            max_client::ConnectionState::Disconnected
        ) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(connector.attempt.load(Ordering::SeqCst), 3);
    client.shutdown().await;
}

#[tokio::test]
async fn cancelled_connect_releases_unready_actor() {
    let (tx, mut rx) = mpsc::channel(2);
    let connector = MockConnector::new(move |_, stream| {
        let tx = tx.clone();
        async move {
            let (mut r, _w) = split_server(stream);
            r.recv_packet().await.unwrap();
            tx.send(true).await.unwrap();
            tx.send(r.recv_packet().await.is_err()).await.unwrap();
        }
    });
    let connecting = tokio::spawn(MaxClient::builder().connector(connector).connect_for_auth());
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(3), rx.recv())
            .await
            .unwrap(),
        Some(true)
    );
    connecting.abort();
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(3), rx.recv())
            .await
            .unwrap(),
        Some(true)
    );
}

#[cfg(feature = "sqlite")]
#[tokio::test]
async fn sdk_05_ack_loss_marks_uncertain_and_reconciles_cid_without_duplicate_send() {
    use max_client::{OutboxStatus, SendStatus, SqliteStore};
    use max_proto::payload::ChatHistoryResponse;

    let sqlite = SqliteStore::open_in_memory().await.unwrap();
    let mut rec = SessionRecord::new_random(1_700_000_000_000);
    rec.login_token = Some("valid_test_token".to_owned());
    sqlite.save_session_async(&rec).await.unwrap();

    let send_count = Arc::new(AtomicUsize::new(0));
    let send_count_srv = Arc::clone(&send_count);
    let history_checked = Arc::new(AtomicUsize::new(0));
    let history_checked_srv = Arc::clone(&history_checked);

    let connector = Arc::new(MockConnector::new(move |attempt, stream| {
        let send_count_srv = Arc::clone(&send_count_srv);
        let history_checked_srv = Arc::clone(&history_checked_srv);
        async move {
            let (mut r, mut w) = split_server(stream);
            perform_mock_handshake(&mut r, &mut w).await;

            while let Ok(pkt) = r.recv_packet().await {
                match pkt.opcode_enum() {
                    Opcode::MsgSend => {
                        send_count_srv.fetch_add(1, Ordering::SeqCst);
                        if attempt == 0 {
                            // Simulate ACK loss: server persisted the message, but dropped connection.
                            break;
                        }
                    }
                    Opcode::ChatHistory => {
                        history_checked_srv.fetch_add(1, Ordering::SeqCst);
                        let resp = ChatHistoryResponse {
                            chat: None,
                            messages: vec![Message {
                                id: 9001,
                                time: 1_710_000_005_000,
                                sender: 10,
                                cid: Some(7001),
                                text: "ack lost once".into(),
                                ..Default::default()
                            }],
                            ..Default::default()
                        };
                        w.send_packet(
                            &Packet::from_msgpack(
                                PacketCmd::ResponseOk,
                                pkt.seq,
                                Opcode::ChatHistory,
                                &resp,
                            )
                            .unwrap(),
                        )
                        .await
                        .unwrap();
                    }
                    _ => {}
                }
            }
        }
    }));

    let client = MaxClient::builder()
        .sqlite_store(sqlite.clone())
        .connector_arc(connector)
        .reconnect_backoff(vec![Duration::from_millis(20)])
        .connect()
        .await
        .unwrap();

    let mut rx = client.subscribe();
    let err = client
        .messages()
        .send(SendMessageBuilder::new(500).cid(7001).text("ack lost once"))
        .await
        .unwrap_err();
    assert!(matches!(err, ClientError::Disconnected));

    // Marked Uncertain locally & in outbox_queue.
    {
        let cache = client.cache().read().unwrap();
        let cm = cache.find_message_by_cid(500, 7001).unwrap();
        assert!(matches!(cm.status, SendStatus::Uncertain(_)));
    }
    let outbox = sqlite.list_outbox_for_chat(500).await.unwrap();
    assert_eq!(outbox.len(), 1);
    assert_eq!(outbox[0].status, OutboxStatus::Uncertain);

    // Wait for reconnect + automatic outbox reconcile (requeues to now_ms on next_retry_at or periodic tick).
    sqlite.requeue_outbox_item(500, 7001, 0).await.unwrap();
    // Wait until OutboxConfirmed arrives from reconnect flush (max 8s for 5s periodic interval if needed).
    let confirmed = tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            match rx.recv().await {
                Ok(Update::OutboxConfirmed {
                    chat_id: 500,
                    cid: 7001,
                    message,
                }) => break message,
                Ok(_) => continue,
                Err(_) => panic!("update channel closed"),
            }
        }
    })
    .await
    .unwrap();

    assert_eq!(confirmed.id, 9001);
    assert_eq!(send_count.load(Ordering::SeqCst), 1);
    assert!(history_checked.load(Ordering::SeqCst) >= 1);
    assert!(sqlite.list_outbox_for_chat(500).await.unwrap().is_empty());

    client.shutdown().await;
}

#[cfg(feature = "sqlite")]
#[tokio::test]
async fn sdk_05_permanent_tam_error_marks_failed_and_skips_auto_retry() {
    use max_client::{OutboxStatus, SendStatus, SqliteStore};

    let sqlite = SqliteStore::open_in_memory().await.unwrap();
    let mut rec = SessionRecord::new_random(1_700_000_000_000);
    rec.login_token = Some("valid_test_token".to_owned());
    sqlite.save_session_async(&rec).await.unwrap();

    let connector = MockConnector::new(|_, stream| async move {
        let (mut r, mut w) = split_server(stream);
        perform_mock_handshake(&mut r, &mut w).await;
        while let Ok(pkt) = r.recv_packet().await {
            if pkt.opcode_enum() == Opcode::MsgSend {
                let err = TamError {
                    error: "chat.denied".into(),
                    localized_message: Some("Нет доступа к чату".into()),
                    ..Default::default()
                };
                w.send_packet(
                    &Packet::from_msgpack(PacketCmd::ResponseErr, pkt.seq, Opcode::MsgSend, &err)
                        .unwrap(),
                )
                .await
                .unwrap();
            }
        }
    });

    let client = MaxClient::builder()
        .sqlite_store(sqlite.clone())
        .connector(connector)
        .connect()
        .await
        .unwrap();

    let mut rx = client.subscribe();
    let err = client
        .messages()
        .send(SendMessageBuilder::new(600).cid(7002).text("blocked"))
        .await
        .unwrap_err();
    assert!(err.is_permanent_send_failure());

    let permanent = tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if let Ok(Update::OutboxFailed {
                chat_id: 600,
                cid: 7002,
                permanent,
                ..
            }) = rx.recv().await
            {
                break permanent;
            }
        }
    })
    .await
    .unwrap();
    assert!(permanent);

    {
        let cache = client.cache().read().unwrap();
        let cm = cache.find_message_by_cid(600, 7002).unwrap();
        assert!(matches!(cm.status, SendStatus::Failed(_)));
    }
    let outbox = sqlite.list_outbox_for_chat(600).await.unwrap();
    assert_eq!(outbox.len(), 1);
    assert_eq!(outbox[0].status, OutboxStatus::Failed);
    assert!(sqlite.due_outbox(i64::MAX, 50).await.unwrap().is_empty());

    client.shutdown().await;
}

#[cfg(feature = "sqlite")]
#[tokio::test]
async fn sdk_05_session_switch_isolates_previous_account_outbox() {
    use max_client::{OutboxStatus, SqliteStore};

    let sqlite = SqliteStore::open_in_memory().await.unwrap();
    let mut rec = SessionRecord::new_random(1_700_000_000_000);
    rec.login_token = Some("account_b_token".to_owned());
    sqlite.save_session_async(&rec).await.unwrap();

    // Seed pending outbox message belonging to Account A (account_id = 10).
    let req_a = MsgSendRequest::text(777, None, 888, "from account A".into(), None);
    sqlite
        .enqueue_outbox_with_meta(777, 888, &req_a, 0, OutboxStatus::Pending, 10, 1)
        .await
        .unwrap();

    let sent_by_b = Arc::new(AtomicUsize::new(0));
    let sent_by_b_srv = Arc::clone(&sent_by_b);

    // Connect as Account B (my_id = 20).
    let connector = MockConnector::new(move |_, stream| {
        let sent_by_b_srv = Arc::clone(&sent_by_b_srv);
        async move {
            let (mut r, mut w) = split_server(stream);
            let init = r.recv_packet().await.unwrap();
            w.send_packet(
                &Packet::from_msgpack(
                    PacketCmd::ResponseOk,
                    init.seq,
                    Opcode::SessionInit,
                    &SessionInitResponse::default(),
                )
                .unwrap(),
            )
            .await
            .unwrap();
            let login = r.recv_packet().await.unwrap();
            let login_resp = LoginResponse {
                profile: Some(Profile {
                    contact: Contact {
                        id: 20,
                        ..Default::default()
                    },
                    ..Default::default()
                }),
                time: 1_710_000_000_000,
                ..Default::default()
            };
            w.send_packet(
                &Packet::from_msgpack(PacketCmd::ResponseOk, login.seq, Opcode::Login, &login_resp)
                    .unwrap(),
            )
            .await
            .unwrap();
            while let Ok(pkt) = r.recv_packet().await {
                if pkt.opcode_enum() == Opcode::MsgSend {
                    sent_by_b_srv.fetch_add(1, Ordering::SeqCst);
                }
            }
        }
    });

    let client = MaxClient::builder()
        .sqlite_store(sqlite.clone())
        .connector(connector)
        .connect()
        .await
        .unwrap();

    tokio::time::sleep(Duration::from_millis(250)).await;
    assert_eq!(sent_by_b.load(Ordering::SeqCst), 0);
    assert_eq!(sqlite.list_outbox_for_chat(777).await.unwrap().len(), 1);

    client.shutdown().await;
}

#[cfg(feature = "sqlite")]
#[tokio::test]
async fn sdk_01_equal_timestamp_cursor_pagination_both_directions() {
    use max_client::{CachedMessage, MessageCursor, SqliteStore};

    let sqlite = SqliteStore::open_in_memory().await.unwrap();
    let chat_id = 9100_i64;
    let shared_time = 1_750_000_000_000_i64;
    let total = 501_i64;

    for id in 1..=total {
        let msg = Message {
            id,
            sender: 42,
            time: shared_time,
            text: format!("equal-ts-{id}"),
            ..Default::default()
        };
        sqlite
            .upsert_message(chat_id, &CachedMessage::sent(msg))
            .await
            .unwrap();
    }

    // Backward pagination in pages of 50 using composite MessageCursor.
    let mut backward_ids = Vec::new();
    let mut cursor: Option<MessageCursor> = None;
    loop {
        let page = sqlite
            .list_messages_before_cursor(chat_id, cursor, 50)
            .await
            .unwrap();
        if page.is_empty() {
            break;
        }
        let first = &page.first().unwrap().msg;
        cursor = Some(MessageCursor::from_message(first));
        let page_ids: Vec<i64> = page.iter().map(|cm| cm.msg.id).collect();
        backward_ids.splice(0..0, page_ids);
    }
    let expected: Vec<i64> = (1..=total).collect();
    assert_eq!(backward_ids, expected);

    // Forward pagination in pages of 50 starting before id=1.
    let mut forward_ids = Vec::new();
    let mut fwd_cursor = MessageCursor {
        time: shared_time,
        seq: 0,
        message_id: 0,
        cid: None,
    };
    loop {
        let page = sqlite
            .list_messages_after_cursor(chat_id, fwd_cursor, 50)
            .await
            .unwrap();
        if page.is_empty() {
            break;
        }
        fwd_cursor = MessageCursor::from_message(&page.last().unwrap().msg);
        forward_ids.extend(page.iter().map(|cm| cm.msg.id));
    }
    assert_eq!(forward_ids, expected);
}

#[cfg(feature = "sqlite")]
#[tokio::test]
async fn sdk_02_lag_reconcile_restores_snapshot_with_settle_window() {
    use max_client::{CachedMessage, SqliteStore};
    use max_core::Clock;
    use max_proto::payload::{ChatHistoryResponse, ChatInfoResponse};

    let sqlite = SqliteStore::open_in_memory().await.unwrap();
    let mut rec = SessionRecord::new_random(1_700_000_000_000);
    rec.login_token = Some("valid_test_token".to_owned());
    sqlite.save_session_async(&rec).await.unwrap();

    let now_ms = max_core::SystemClock.now_millis();
    let settled_deleted_time = now_ms - 180_000; // 3 minutes ago (outside 2m settle window)
    let unsettled_recent_time = now_ms - 30_000; // 30s ago (inside 2m settle window)

    // Pre-populate SQLite with 3 messages: #1 (kept), #2 (settled deleted on server), #3 (recent unsettled).
    for (id, time, text) in [
        (101, settled_deleted_time - 10_000, "kept old"),
        (102, settled_deleted_time, "deleted remotely during lag"),
        (103, unsettled_recent_time, "recent unsettled"),
    ] {
        sqlite
            .upsert_message(
                808,
                &CachedMessage::sent(Message {
                    id,
                    sender: 10,
                    time,
                    text: text.into(),
                    ..Default::default()
                }),
            )
            .await
            .unwrap();
    }

    let connector = MockConnector::new(move |_, stream| async move {
        let (mut r, mut w) = split_server(stream);
        perform_mock_handshake(&mut r, &mut w).await;
        while let Ok(pkt) = r.recv_packet().await {
            match pkt.opcode_enum() {
                Opcode::FoldersGet => {
                    let resp = FoldersGetResponse::default();
                    w.send_packet(
                        &Packet::from_msgpack(
                            PacketCmd::ResponseOk,
                            pkt.seq,
                            Opcode::FoldersGet,
                            &resp,
                        )
                        .unwrap(),
                    )
                    .await
                    .unwrap();
                }
                Opcode::ChatInfo => {
                    let resp = ChatInfoResponse {
                        chats: vec![Chat {
                            id: 808,
                            title: Some("Reconciled Title".into()),
                            new_messages: 4,
                            ..Default::default()
                        }],
                    };
                    w.send_packet(
                        &Packet::from_msgpack(
                            PacketCmd::ResponseOk,
                            pkt.seq,
                            Opcode::ChatInfo,
                            &resp,
                        )
                        .unwrap(),
                    )
                    .await
                    .unwrap();
                }
                Opcode::ChatHistory => {
                    // Server returns #101 and a new #104, omitting #102 (deleted) and #103 (recent).
                    let resp = ChatHistoryResponse {
                        messages: vec![
                            Message {
                                id: 101,
                                sender: 10,
                                time: settled_deleted_time - 10_000,
                                text: "kept old".into(),
                                ..Default::default()
                            },
                            Message {
                                id: 104,
                                sender: 10,
                                time: now_ms - 5_000,
                                text: "missed during lag".into(),
                                ..Default::default()
                            },
                        ],
                        ..Default::default()
                    };
                    w.send_packet(
                        &Packet::from_msgpack(
                            PacketCmd::ResponseOk,
                            pkt.seq,
                            Opcode::ChatHistory,
                            &resp,
                        )
                        .unwrap(),
                    )
                    .await
                    .unwrap();
                }
                _ => {}
            }
        }
    });

    let client = MaxClient::builder()
        .sqlite_store(sqlite.clone())
        .connector(connector)
        .preserve_deleted_messages(true)
        .connect()
        .await
        .unwrap();

    client.cache().write().unwrap().upsert_chat(Chat {
        id: 808,
        title: Some("Stale Title".into()),
        ..Default::default()
    });
    client.reconcile_after_lag(Some(808)).await.unwrap();

    let rows = sqlite.list_messages_paginated(808, None, 20).await.unwrap();
    let by_id: std::collections::HashMap<i64, _> =
        rows.into_iter().map(|m| (m.msg.id, m)).collect();
    assert!(by_id.contains_key(&101));
    assert!(by_id.get(&102).unwrap().deleted_remotely_at.is_some());
    assert!(by_id.get(&103).unwrap().deleted_remotely_at.is_none()); // Protected by 2m settle window
    assert!(by_id.contains_key(&104));
    assert_eq!(
        client
            .cache()
            .read()
            .unwrap()
            .chats
            .get(&808)
            .unwrap()
            .title
            .as_deref(),
        Some("Reconciled Title")
    );

    client.shutdown().await;
}

#[cfg(feature = "sqlite")]
#[tokio::test]
async fn sdk_03_sqlite_save_reports_error_on_current_thread_runtime() {
    use max_client::SqliteStore;
    use max_core::SessionStore;

    let temp_dir = std::env::temp_dir().join(format!(
        "max_sdk_03_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let db_path = temp_dir.join("session.db");

    // Default #[tokio::test] uses CurrentThread runtime.
    let sqlite = SqliteStore::open(&db_path).await.unwrap();
    let mut rec = SessionRecord::new_random(1_700_000_000_000);
    rec.login_token = Some("initial_token".to_owned());
    sqlite.save(&rec).unwrap();

    // Verify CurrentThread save actually persisted to SQLite synchronously.
    let loaded = sqlite.load_session_async().await.unwrap().unwrap();
    assert_eq!(loaded.login_token.as_deref(), Some("initial_token"));

    // Force SQLite write failures across all connections.
    sqlx::query(
        "CREATE TRIGGER block_session_update BEFORE UPDATE ON session_state
         BEGIN SELECT RAISE(ABORT, 'disk read-only'); END;",
    )
    .execute(sqlite.pool())
    .await
    .unwrap();

    let mut rec2 = rec.clone();
    rec2.login_token = Some("should_not_stick".to_owned());
    let err = sqlite.save(&rec2).unwrap_err();
    assert!(err.to_string().contains("disk read-only"), "got: {err}");
    // In-memory cached session must stay consistent with SQLite when save fails.
    assert_eq!(
        sqlite.load().unwrap().unwrap().login_token.as_deref(),
        Some("initial_token")
    );

    drop(sqlite);
    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[cfg(feature = "sqlite")]
#[tokio::test]
async fn sdk_03_storage_write_failure_surfaces_update_and_client_error() {
    use max_client::{ClientError, SqliteStore, Update};
    use max_proto::payload::{ChatHistoryResponse, NotifMessage};

    let sqlite = SqliteStore::open_in_memory().await.unwrap();
    let mut rec = SessionRecord::new_random(1_700_000_000_000);
    rec.login_token = Some("valid_test_token".to_owned());
    sqlite.save_session_async(&rec).await.unwrap();

    let (push_tx, push_rx) = tokio::sync::mpsc::channel::<Packet>(4);
    let shared_rx = std::sync::Arc::new(tokio::sync::Mutex::new(Some(push_rx)));
    let connector = MockConnector::new(move |_, stream| {
        let rx_slot = std::sync::Arc::clone(&shared_rx);
        async move {
            let (mut r, mut w) = split_server(stream);
            perform_mock_handshake(&mut r, &mut w).await;
            let mut extra_rx = rx_slot.lock().await.take().unwrap();
            loop {
                tokio::select! {
                    pkt = r.recv_packet() => {
                        let Ok(pkt) = pkt else { break };
                        if pkt.opcode_enum() == Opcode::ChatHistory {
                            let resp = ChatHistoryResponse {
                                messages: vec![Message {
                                    id: 702,
                                    sender: 10,
                                    time: 1_710_000_002_000,
                                    text: "history item".into(),
                                    ..Default::default()
                                }],
                                ..Default::default()
                            };
                            w.send_packet(
                                &Packet::from_msgpack(PacketCmd::ResponseOk, pkt.seq, Opcode::ChatHistory, &resp).unwrap()
                            ).await.unwrap();
                        }
                    }
                    Some(srv_pkt) = extra_rx.recv() => {
                        w.send_packet(&srv_pkt).await.unwrap();
                    }
                }
            }
        }
    });

    let client = MaxClient::builder()
        .sqlite_store(sqlite.clone())
        .connector(connector)
        .connect()
        .await
        .unwrap();
    let mut updates = client.subscribe();

    // Simulate SQLite becoming un-writable on messages table.
    sqlx::query(
        "CREATE TRIGGER block_msg_insert BEFORE INSERT ON messages
         BEGIN SELECT RAISE(ABORT, 'database disk image is full'); END;",
    )
    .execute(sqlite.pool())
    .await
    .unwrap();

    // 1. Async db_writer path via incoming NotifMessage emits Update::StorageError.
    let notif = NotifMessage {
        chat_id: 99,
        message: Message {
            id: 701,
            sender: 20,
            time: 1_710_000_001_000,
            text: "incoming".into(),
            ..Default::default()
        },
        ..Default::default()
    };
    push_tx
        .send(
            Packet::from_msgpack(PacketCmd::RequestOrNotif, 99, Opcode::NotifMessage, &notif)
                .unwrap(),
        )
        .await
        .unwrap();

    let storage_err_event = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            match updates.recv().await {
                Ok(Update::StorageError { operation, error }) => break Some((operation, error)),
                Ok(_) => continue,
                Err(_) => break None,
            }
        }
    })
    .await
    .expect("timed out waiting for Update::StorageError")
    .expect("updates channel closed");
    assert_eq!(storage_err_event.0, "upsert_message");
    assert!(storage_err_event.1.contains("database disk image is full"));

    // 2. Synchronous MessagesApi::history path returns ClientError::Store and emits Update::StorageError.
    let hist_err = client
        .messages()
        .history(99, 1_710_000_010_000, 10, 0)
        .await
        .unwrap_err();
    assert!(
        matches!(hist_err, ClientError::Store(_)),
        "expected ClientError::Store, got {hist_err:?}"
    );

    client.shutdown().await;
}

#[test]
fn sdk_08_broken_attach_does_not_fail_notif_history_or_login() {
    use max_proto::payload::{ChatHistoryResponse, LoginResponse, NotifMessage};

    let broken_msg = rmpv::Value::Map(vec![
        (
            rmpv::Value::String("id".into()),
            rmpv::Value::Integer(55.into()),
        ),
        (
            rmpv::Value::String("sender".into()),
            rmpv::Value::Integer(7.into()),
        ),
        (
            rmpv::Value::String("time".into()),
            rmpv::Value::Integer(1_710_000_000_000i64.into()),
        ),
        (
            rmpv::Value::String("text".into()),
            rmpv::Value::String("Readable text".into()),
        ),
        (
            rmpv::Value::String("attaches".into()),
            rmpv::Value::Array(vec![rmpv::Value::Map(vec![
                (
                    rmpv::Value::String("_type".into()),
                    rmpv::Value::String("WIDGET_V2".into()),
                ),
                (
                    rmpv::Value::String("width".into()),
                    rmpv::Value::String("NaN".into()),
                ),
            ])]),
        ),
    ]);

    let notif_raw = rmpv::Value::Map(vec![
        (
            rmpv::Value::String("chatId".into()),
            rmpv::Value::Integer(10.into()),
        ),
        (rmpv::Value::String("message".into()), broken_msg.clone()),
    ]);
    let notif: NotifMessage = rmpv::ext::from_value(notif_raw).unwrap();
    assert_eq!(notif.message.text, "Readable text");
    assert!(notif.message.attaches[0].malformed);

    let hist_raw = rmpv::Value::Map(vec![(
        rmpv::Value::String("messages".into()),
        rmpv::Value::Array(vec![broken_msg.clone()]),
    )]);
    let hist: ChatHistoryResponse = rmpv::ext::from_value(hist_raw).unwrap();
    assert_eq!(hist.messages[0].text, "Readable text");
    assert!(hist.messages[0].attaches[0].malformed);

    let login_raw = rmpv::Value::Map(vec![(
        rmpv::Value::String("messages".into()),
        rmpv::Value::Map(vec![(
            rmpv::Value::Integer(10.into()),
            rmpv::Value::Array(vec![broken_msg]),
        )]),
    )]);
    let login: LoginResponse = rmpv::ext::from_value(login_raw).unwrap();
    assert_eq!(login.messages[&10][0].text, "Readable text");
    assert!(login.messages[&10][0].attaches[0].malformed);
}

#[tokio::test]
async fn c04_reconcile_after_lag_reports_partial_and_total_failures_and_retries() {
    use max_proto::payload::ChatInfoResponse;
    use std::sync::atomic::AtomicU32;

    let folder_attempts = Arc::new(AtomicU32::new(0));
    let info_attempts = Arc::new(AtomicU32::new(0));
    let fa = Arc::clone(&folder_attempts);
    let ia = Arc::clone(&info_attempts);

    let connector = MockConnector::new(move |_idx, stream| {
        let fa = Arc::clone(&fa);
        let ia = Arc::clone(&ia);
        async move {
            let (mut r, mut w) = split_server(stream);
            perform_mock_handshake(&mut r, &mut w).await;

            while let Ok(pkt) = r.recv_packet().await {
                match pkt.opcode_enum() {
                    Opcode::FoldersGet => {
                        let n = fa.fetch_add(1, Ordering::SeqCst);
                        // Attempt 0: permanent fail; Attempt 1: retryable fail; Attempt 2: succeed
                        if n == 0 {
                            let err = TamError {
                                error: "folders.denied".to_owned(),
                                message: Some("denied".to_owned()),
                                ..Default::default()
                            };
                            w.send_packet(
                                &Packet::from_msgpack(
                                    PacketCmd::ResponseErr,
                                    pkt.seq,
                                    Opcode::FoldersGet,
                                    &err,
                                )
                                .unwrap(),
                            )
                            .await
                            .unwrap();
                        } else if n == 1 {
                            let err = TamError {
                                error: "not.ready".to_owned(),
                                message: Some("retry".to_owned()),
                                ..Default::default()
                            };
                            w.send_packet(
                                &Packet::from_msgpack(
                                    PacketCmd::ResponseErr,
                                    pkt.seq,
                                    Opcode::FoldersGet,
                                    &err,
                                )
                                .unwrap(),
                            )
                            .await
                            .unwrap();
                        } else {
                            let resp = FoldersGetResponse {
                                folder_sync: 7,
                                ..Default::default()
                            };
                            w.send_packet(
                                &Packet::from_msgpack(
                                    PacketCmd::ResponseOk,
                                    pkt.seq,
                                    Opcode::FoldersGet,
                                    &resp,
                                )
                                .unwrap(),
                            )
                            .await
                            .unwrap();
                        }
                    }
                    Opcode::ChatInfo => {
                        let n = ia.fetch_add(1, Ordering::SeqCst);
                        if n == 0 {
                            // First reconcile: total failure
                            let err = TamError {
                                error: "chat.denied".to_owned(),
                                message: Some("denied".to_owned()),
                                ..Default::default()
                            };
                            w.send_packet(
                                &Packet::from_msgpack(
                                    PacketCmd::ResponseErr,
                                    pkt.seq,
                                    Opcode::ChatInfo,
                                    &err,
                                )
                                .unwrap(),
                            )
                            .await
                            .unwrap();
                        } else {
                            let resp = ChatInfoResponse {
                                chats: vec![Chat {
                                    id: 0,
                                    chat_type: "DIALOG".to_owned(),
                                    title: Some("Updated".to_owned()),
                                    ..Default::default()
                                }],
                            };
                            w.send_packet(
                                &Packet::from_msgpack(
                                    PacketCmd::ResponseOk,
                                    pkt.seq,
                                    Opcode::ChatInfo,
                                    &resp,
                                )
                                .unwrap(),
                            )
                            .await
                            .unwrap();
                        }
                    }
                    _ => {}
                }
            }
        }
    });

    let client = MaxClient::builder()
        .store(logged_in_store())
        .connector(connector)
        .connect()
        .await
        .unwrap();

    // 1. Both folders and chat info fail without active chat -> MUST return Err (no false Ok)
    let err = client.reconcile_after_lag(None).await;
    assert!(err.is_err(), "total failure must return Err, got {err:?}");

    // 2. Retryable folders error recovers on retry and chat info succeeds -> Ok(())
    let ok = client.reconcile_after_lag(None).await;
    assert!(ok.is_ok(), "retry should recover, got {ok:?}");
    assert_eq!(folder_attempts.load(Ordering::SeqCst), 3);
    assert_eq!(
        client.cache().read().unwrap().chats[&0].title.as_deref(),
        Some("Updated")
    );

    client.shutdown().await;
}

#[tokio::test]
async fn c06_folder_reorder_preserves_order_on_failure_and_dedups_on_success() {
    use max_proto::payload::FoldersUpdateResponse;
    use std::sync::atomic::AtomicU32;

    let reorder_attempts = Arc::new(AtomicU32::new(0));
    let ra = Arc::clone(&reorder_attempts);

    let connector = MockConnector::new(move |_idx, stream| {
        let ra = Arc::clone(&ra);
        async move {
            let (mut r, mut w) = split_server(stream);
            perform_mock_handshake(&mut r, &mut w).await;

            while let Ok(pkt) = r.recv_packet().await {
                match pkt.opcode_enum() {
                    Opcode::FoldersGet => {
                        let resp = FoldersGetResponse {
                            folder_sync: 4,
                            folders: vec![
                                Folder {
                                    id: "f1".to_owned(),
                                    title: "F1".to_owned(),
                                    ..Default::default()
                                },
                                Folder {
                                    id: "f2".to_owned(),
                                    title: "F2".to_owned(),
                                    ..Default::default()
                                },
                            ],
                            folders_order: vec!["f1".to_owned(), "f2".to_owned()],
                        };
                        w.send_packet(
                            &Packet::from_msgpack(
                                PacketCmd::ResponseOk,
                                pkt.seq,
                                Opcode::FoldersGet,
                                &resp,
                            )
                            .unwrap(),
                        )
                        .await
                        .unwrap();
                    }
                    Opcode::FoldersReorder => {
                        let n = ra.fetch_add(1, Ordering::SeqCst);
                        if n == 0 {
                            let err = TamError {
                                error: "chat.denied".to_owned(),
                                ..Default::default()
                            };
                            w.send_packet(
                                &Packet::from_msgpack(
                                    PacketCmd::ResponseErr,
                                    pkt.seq,
                                    Opcode::FoldersReorder,
                                    &err,
                                )
                                .unwrap(),
                            )
                            .await
                            .unwrap();
                        } else {
                            let resp = FoldersUpdateResponse {
                                folder_sync: 5,
                                folders: Vec::new(),
                                folders_order: vec![
                                    "f2".to_owned(),
                                    "f1".to_owned(),
                                    "f2".to_owned(),
                                ],
                                ..Default::default()
                            };
                            w.send_packet(
                                &Packet::from_msgpack(
                                    PacketCmd::ResponseOk,
                                    pkt.seq,
                                    Opcode::FoldersReorder,
                                    &resp,
                                )
                                .unwrap(),
                            )
                            .await
                            .unwrap();
                        }
                    }
                    _ => {}
                }
            }
        }
    });

    let client = MaxClient::builder()
        .store(logged_in_store())
        .connector(connector)
        .connect()
        .await
        .unwrap();

    client.folders().list(0).await.unwrap();
    assert_eq!(
        client.cache().read().unwrap().folders_order,
        vec!["f1", "f2"]
    );

    // Failed reorder must keep original order.
    assert!(client
        .folders()
        .reorder(vec!["f2".to_owned(), "f1".to_owned()], Some(4))
        .await
        .is_err());
    assert_eq!(
        client.cache().read().unwrap().folders_order,
        vec!["f1", "f2"]
    );

    // Successful retry with duplicate IDs deduplicates and keeps existing folder entries.
    client
        .folders()
        .reorder(vec!["f2".to_owned(), "f1".to_owned()], Some(4))
        .await
        .unwrap();
    {
        let cache = client.cache().read().unwrap();
        assert_eq!(cache.folders_order, vec!["f2", "f1"]);
        assert_eq!(cache.folders.len(), 2);
        assert_eq!(cache.folder_sync, 5);
    }

    client.shutdown().await;
}

#[tokio::test]
async fn c07_pin_message_updates_cache_and_preserves_state_on_rejection() {
    use max_proto::payload::{ChatUpdateRequest, ChatUpdateResponse};

    let pin_calls = Arc::new(AtomicUsize::new(0));
    let pc = Arc::clone(&pin_calls);

    let connector = MockConnector::new(move |_idx, stream| {
        let pc = Arc::clone(&pc);
        async move {
            let (mut r, mut w) = split_server(stream);
            perform_mock_handshake(&mut r, &mut w).await;

            while let Ok(pkt) = r.recv_packet().await {
                if pkt.opcode_enum() == Opcode::ChatUpdate {
                    let req: ChatUpdateRequest = pkt.decode_msgpack().unwrap();
                    assert_eq!(req.chat_id, 0);
                    assert_eq!(req.pin_message_id, Some(42));
                    assert_eq!(req.notify_pin, Some(true));
                    let n = pc.fetch_add(1, Ordering::SeqCst);
                    if n == 0 {
                        let resp = ChatUpdateResponse {
                            chat: Some(Chat {
                                id: 0,
                                chat_type: "DIALOG".to_owned(),
                                pinned_message: Some(Box::new(Message {
                                    id: 42,
                                    text: "Pinned note".to_owned(),
                                    ..Default::default()
                                })),
                                ..Default::default()
                            }),
                        };
                        w.send_packet(
                            &Packet::from_msgpack(
                                PacketCmd::ResponseOk,
                                pkt.seq,
                                Opcode::ChatUpdate,
                                &resp,
                            )
                            .unwrap(),
                        )
                        .await
                        .unwrap();
                    } else {
                        let err = TamError {
                            error: "chat.denied".to_owned(),
                            ..Default::default()
                        };
                        w.send_packet(
                            &Packet::from_msgpack(
                                PacketCmd::ResponseErr,
                                pkt.seq,
                                Opcode::ChatUpdate,
                                &err,
                            )
                            .unwrap(),
                        )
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
        .connect()
        .await
        .unwrap();

    let resp = client.chats().pin_message(0, 42, true).await.unwrap();
    assert_eq!(
        resp.chat.and_then(|c| c.pinned_message).map(|m| m.id),
        Some(42)
    );
    assert_eq!(
        client.cache().read().unwrap().chats[&0]
            .pinned_message
            .as_ref()
            .map(|m| m.id),
        Some(42)
    );

    // Server rejection must not clear the confirmed pinned message.
    assert!(client.chats().pin_message(0, 42, true).await.is_err());
    assert_eq!(
        client.cache().read().unwrap().chats[&0]
            .pinned_message
            .as_ref()
            .map(|m| m.id),
        Some(42)
    );

    client.shutdown().await;
}

#[cfg(feature = "sqlite")]
#[tokio::test]
async fn c08_mark_read_persists_to_sqlite_and_flushes_on_shutdown() {
    use max_client::SqliteStore;
    use max_proto::payload::ChatMarkResponse;

    let sqlite = SqliteStore::open_in_memory().await.unwrap();
    let rec = {
        let mut r = SessionRecord::new_random(1_700_000_000_000);
        r.login_token = Some("valid_test_token".to_owned());
        r
    };
    sqlite.save_session_async(&rec).await.unwrap();
    sqlite
        .upsert_chat(&Chat {
            id: 0,
            chat_type: "DIALOG".to_owned(),
            owner: Some(10),
            new_messages: 4,
            ..Default::default()
        })
        .await
        .unwrap();

    let connector = MockConnector::new(|_idx, stream| async move {
        let (mut r, mut w) = split_server(stream);
        perform_mock_handshake(&mut r, &mut w).await;

        while let Ok(pkt) = r.recv_packet().await {
            if pkt.opcode_enum() == Opcode::ChatMark {
                let resp = ChatMarkResponse {
                    mark: 1_710_000_005_000,
                    unread: 0,
                    success: Some(true),
                };
                w.send_packet(
                    &Packet::from_msgpack(PacketCmd::ResponseOk, pkt.seq, Opcode::ChatMark, &resp)
                        .unwrap(),
                )
                .await
                .unwrap();
            }
        }
    });

    let client = MaxClient::builder()
        .sqlite_store(sqlite.clone())
        .connector(connector)
        .connect()
        .await
        .unwrap();

    client
        .messages()
        .mark_read(0, 1_710_000_005_000, Some(100))
        .await
        .unwrap();
    client.shutdown().await;

    let persisted = sqlite.get_chat(0).await.unwrap().unwrap();
    assert_eq!(persisted.new_messages, 0);
    assert_eq!(persisted.participants.get(&10), Some(&1_710_000_005_000));
}

#[tokio::test]
async fn m02_forward_between_chats_preserves_link_and_attachment_order() {
    use max_proto::payload::{ChatHistoryResponse, MessageAttach, MessageLink};

    let fwd_msg = Message {
        id: 700,
        time: 1_710_000_010_000,
        sender: 10,
        cid: Some(9001),
        text: "fwd caption".to_owned(),
        link: Some(MessageLink {
            link_type: "FORWARD".to_owned(),
            chat_id: Some(100),
            message_id: Some(55),
            message: Some(Box::new(Message {
                id: 55,
                sender: 20,
                text: "orig".to_owned(),
                attaches: vec![
                    MessageAttach {
                        attach_type: "PHOTO".to_owned(),
                        ..Default::default()
                    },
                    MessageAttach {
                        attach_type: "FILE".to_owned(),
                        ..Default::default()
                    },
                ],
                ..Default::default()
            })),
        }),
        ..Default::default()
    };
    let fwd_resp_msg = fwd_msg.clone();

    let connector = MockConnector::new(move |_idx, stream| {
        let fwd_resp_msg = fwd_resp_msg.clone();
        async move {
            let (mut r, mut w) = split_server(stream);
            perform_mock_handshake(&mut r, &mut w).await;

            while let Ok(pkt) = r.recv_packet().await {
                match pkt.opcode_enum() {
                    Opcode::MsgSend => {
                        let req: MsgSendRequest = pkt.decode_msgpack().unwrap();
                        assert_eq!(req.chat_id, Some(200));
                        let link = req.message.link.as_ref().unwrap();
                        assert_eq!(link.link_type, "FORWARD");
                        assert_eq!(link.chat_id, Some(100));
                        assert_eq!(link.message_id, 55);
                        let resp = MsgSendResponse {
                            chat_id: 200,
                            message: Some(fwd_resp_msg.clone()),
                            ..Default::default()
                        };
                        w.send_packet(
                            &Packet::from_msgpack(
                                PacketCmd::ResponseOk,
                                pkt.seq,
                                Opcode::MsgSend,
                                &resp,
                            )
                            .unwrap(),
                        )
                        .await
                        .unwrap();
                    }
                    Opcode::ChatHistory => {
                        let resp = ChatHistoryResponse {
                            messages: vec![fwd_resp_msg.clone()],
                            ..Default::default()
                        };
                        w.send_packet(
                            &Packet::from_msgpack(
                                PacketCmd::ResponseOk,
                                pkt.seq,
                                Opcode::ChatHistory,
                                &resp,
                            )
                            .unwrap(),
                        )
                        .await
                        .unwrap();
                    }
                    _ => {}
                }
            }
        }
    });

    let client = MaxClient::builder()
        .store(logged_in_store())
        .connector(connector)
        .connect()
        .await
        .unwrap();

    client
        .messages()
        .send(
            SendMessageBuilder::new(200)
                .cid(9001)
                .forward(100, 55)
                .text("fwd caption"),
        )
        .await
        .unwrap();

    let hist = client
        .messages()
        .history(200, 1_710_000_020_000, 10, 0)
        .await
        .unwrap();
    let link = hist.messages[0].link.as_ref().unwrap();
    assert_eq!(link.link_type, "FORWARD");
    assert_eq!(link.chat_id, Some(100));
    assert_eq!(link.message_id, Some(55));
    let kinds: Vec<&str> = link
        .message
        .as_ref()
        .unwrap()
        .attaches
        .iter()
        .map(|a| a.attach_type.as_str())
        .collect();
    assert_eq!(kinds, vec!["PHOTO", "FILE"]);

    client.shutdown().await;
}

#[tokio::test]
async fn m05_silent_and_scheduled_ack_loss_do_not_duplicate_or_pollute_history() {
    let send_count = Arc::new(AtomicUsize::new(0));
    let sc = Arc::clone(&send_count);

    let connector = MockConnector::new(move |_idx, stream| {
        let sc = Arc::clone(&sc);
        async move {
            let (mut r, mut w) = split_server(stream);
            perform_mock_handshake(&mut r, &mut w).await;

            while let Ok(pkt) = r.recv_packet().await {
                if pkt.opcode_enum() == Opcode::MsgSend {
                    let req: MsgSendRequest = pkt.decode_msgpack().unwrap();
                    let n = sc.fetch_add(1, Ordering::SeqCst);
                    if n == 0 {
                        // Silent message succeeds.
                        assert_eq!(req.silent, Some(true));
                        assert_eq!(req.notify, Some(false));
                        let resp = MsgSendResponse {
                            chat_id: 0,
                            message: Some(Message {
                                id: 801,
                                time: 1_710_000_001_000,
                                sender: 10,
                                cid: Some(req.message.cid),
                                text: "shh".to_owned(),
                                ..Default::default()
                            }),
                            ..Default::default()
                        };
                        w.send_packet(
                            &Packet::from_msgpack(
                                PacketCmd::ResponseOk,
                                pkt.seq,
                                Opcode::MsgSend,
                                &resp,
                            )
                            .unwrap(),
                        )
                        .await
                        .unwrap();
                    } else {
                        // Scheduled message loses ACK (client times out) -> must NOT retry blindly.
                        assert_eq!(
                            req.message.delayed_attributes.map(|d| d.time_to_fire),
                            Some(1_900_000_000_000)
                        );
                    }
                }
            }
        }
    });

    let client = MaxClient::builder()
        .store(logged_in_store())
        .connector(connector)
        .request_timeout(Duration::from_millis(200))
        .connect()
        .await
        .unwrap();

    client
        .messages()
        .send(SendMessageBuilder::new(0).text("shh").silent(true))
        .await
        .unwrap();

    let sched_err = client
        .messages()
        .send(
            SendMessageBuilder::new(0)
                .text("later")
                .schedule_at(1_900_000_000_000, true),
        )
        .await
        .unwrap_err();
    assert!(matches!(sched_err, ClientError::Timeout { .. }));
    assert_eq!(send_count.load(Ordering::SeqCst), 2);
    // Scheduled message must NOT appear in cached chat history.
    let cached = client
        .cache()
        .read()
        .unwrap()
        .messages
        .get(&0)
        .cloned()
        .unwrap_or_default();
    assert!(!cached.iter().any(|m| m.msg.text == "later"));

    client.shutdown().await;
}

#[tokio::test]
async fn m06_optimistic_message_preserves_elements_and_attaches_before_ack() {
    use max_proto::payload::{MessageElement, OutgoingAttach};

    let (seen_tx, seen_rx) = tokio::sync::oneshot::channel();
    let seen_tx = Arc::new(tokio::sync::Mutex::new(Some(seen_tx)));
    let (release_tx, release_rx) = tokio::sync::oneshot::channel();
    let release_rx = Arc::new(tokio::sync::Mutex::new(Some(release_rx)));

    let stx = Arc::clone(&seen_tx);
    let rrx = Arc::clone(&release_rx);
    let connector = MockConnector::new(move |_idx, stream| {
        let stx = Arc::clone(&stx);
        let rrx = Arc::clone(&rrx);
        async move {
            let (mut r, mut w) = split_server(stream);
            perform_mock_handshake(&mut r, &mut w).await;

            while let Ok(pkt) = r.recv_packet().await {
                if pkt.opcode_enum() == Opcode::MsgSend {
                    let req: MsgSendRequest = pkt.decode_msgpack().unwrap();
                    if let Some(tx) = stx.lock().await.take() {
                        let _ = tx.send(());
                    }
                    if let Some(rx) = rrx.lock().await.take() {
                        let _ = rx.await;
                    }
                    let resp = MsgSendResponse {
                        chat_id: 0,
                        message: Some(Message {
                            id: 909,
                            time: 1_710_000_009_000,
                            sender: 10,
                            cid: Some(req.message.cid),
                            text: "bold photo".to_owned(),
                            elements: req.message.elements.clone(),
                            ..Default::default()
                        }),
                        ..Default::default()
                    };
                    w.send_packet(
                        &Packet::from_msgpack(
                            PacketCmd::ResponseOk,
                            pkt.seq,
                            Opcode::MsgSend,
                            &resp,
                        )
                        .unwrap(),
                    )
                    .await
                    .unwrap();
                }
            }
        }
    });

    let client = MaxClient::builder()
        .store(logged_in_store())
        .connector(connector)
        .connect()
        .await
        .unwrap();

    let send_client = client.clone();
    let send_task = tokio::spawn(async move {
        send_client
            .messages()
            .send(
                SendMessageBuilder::new(0)
                    .cid(5555)
                    .text("bold photo")
                    .elements(vec![MessageElement {
                        element_type: "STRONG".to_owned(),
                        from: 0,
                        length: 4,
                        ..Default::default()
                    }])
                    .attach(OutgoingAttach::photo("tok_1".to_owned())),
            )
            .await
    });

    seen_rx.await.unwrap();
    {
        let cache = client.cache().read().unwrap();
        let pending = cache.find_message_by_cid(0, 5555).unwrap();
        assert_eq!(pending.msg.elements.len(), 1);
        assert_eq!(pending.msg.elements[0].element_type, "STRONG");
        assert_eq!(pending.msg.attaches.len(), 1);
        assert_eq!(pending.msg.attaches[0].attach_type, "PHOTO");
    }

    release_tx.send(()).unwrap();
    send_task.await.unwrap().unwrap();
    client.shutdown().await;
}

#[cfg(feature = "media")]
#[tokio::test]
async fn f02_upload_and_send_photo_atomicity_and_caption() {
    use max_proto::payload::{ChatHistoryResponse, MessageAttach, PhotoUploadResponse};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let http_server = tokio::spawn(async move {
        // Request 0: HTTP 500 error; Request 1: valid JSON missing token; Request 2: valid token
        let responses = [
            ("500 Internal Server Error", "boom"),
            ("200 OK", r#"{"photos":{}}"#),
            ("200 OK", r#"{"token":"photo_tok_f02"}"#),
        ];
        for (status, body) in responses {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 4096];
            let _ = sock.read(&mut buf).await;
            let reply = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = sock.write_all(reply.as_bytes()).await;
        }
    });

    let msg_send_calls = Arc::new(AtomicUsize::new(0));
    let msc = Arc::clone(&msg_send_calls);
    let upload_url = format!("http://{addr}/upload");
    let connector = MockConnector::new(move |_idx, stream| {
        let msc = Arc::clone(&msc);
        let upload_url = upload_url.clone();
        async move {
            let (mut r, mut w) = split_server(stream);
            perform_mock_handshake(&mut r, &mut w).await;
            while let Ok(pkt) = r.recv_packet().await {
                match pkt.opcode_enum() {
                    Opcode::PhotoUpload => {
                        let resp = PhotoUploadResponse {
                            url: upload_url.clone(),
                        };
                        w.send_packet(
                            &Packet::from_msgpack(
                                PacketCmd::ResponseOk,
                                pkt.seq,
                                Opcode::PhotoUpload,
                                &resp,
                            )
                            .unwrap(),
                        )
                        .await
                        .unwrap();
                    }
                    Opcode::MsgSend => {
                        msc.fetch_add(1, Ordering::SeqCst);
                        let req: MsgSendRequest = pkt.decode_msgpack().unwrap();
                        assert_eq!(req.message.text.as_deref(), Some("Sunset"));
                        let resp = MsgSendResponse {
                            chat_id: 0,
                            message: Some(Message {
                                id: 321,
                                time: 1_710_000_030_000,
                                sender: 10,
                                cid: Some(req.message.cid),
                                text: "Sunset".to_owned(),
                                attaches: vec![MessageAttach {
                                    attach_type: "PHOTO".to_owned(),
                                    ..Default::default()
                                }],
                                ..Default::default()
                            }),
                            ..Default::default()
                        };
                        w.send_packet(
                            &Packet::from_msgpack(
                                PacketCmd::ResponseOk,
                                pkt.seq,
                                Opcode::MsgSend,
                                &resp,
                            )
                            .unwrap(),
                        )
                        .await
                        .unwrap();
                    }
                    Opcode::ChatHistory => {
                        let resp = ChatHistoryResponse {
                            messages: vec![Message {
                                id: 321,
                                time: 1_710_000_030_000,
                                sender: 10,
                                text: "Sunset".to_owned(),
                                attaches: vec![MessageAttach {
                                    attach_type: "PHOTO".to_owned(),
                                    ..Default::default()
                                }],
                                ..Default::default()
                            }],
                            ..Default::default()
                        };
                        w.send_packet(
                            &Packet::from_msgpack(
                                PacketCmd::ResponseOk,
                                pkt.seq,
                                Opcode::ChatHistory,
                                &resp,
                            )
                            .unwrap(),
                        )
                        .await
                        .unwrap();
                    }
                    _ => {}
                }
            }
        }
    });

    let client = MaxClient::builder()
        .store(logged_in_store())
        .connector(connector)
        .connect()
        .await
        .unwrap();

    // Empty bytes rejected before RPC/HTTP
    assert!(client
        .media()
        .upload_and_send_photo(0, "p.jpg", Vec::new(), Some("empty".to_owned()))
        .await
        .is_err());
    // HTTP 500 -> no MSG_SEND
    assert!(client
        .media()
        .upload_and_send_photo(0, "p.jpg", vec![1, 2, 3], Some("fail".to_owned()))
        .await
        .is_err());
    // Missing token -> no MSG_SEND
    assert!(client
        .media()
        .upload_and_send_photo(0, "p.jpg", vec![1, 2, 3], Some("notok".to_owned()))
        .await
        .is_err());
    assert_eq!(msg_send_calls.load(Ordering::SeqCst), 0);
    assert!(!client.cache().read().unwrap().messages.contains_key(&0));

    // Valid upload + caption succeeds and matches reloaded history
    client
        .media()
        .upload_and_send_photo(0, "p.jpg", vec![1, 2, 3, 4], Some("Sunset".to_owned()))
        .await
        .unwrap();
    assert_eq!(msg_send_calls.load(Ordering::SeqCst), 1);

    let hist = client
        .messages()
        .history(0, 1_710_000_040_000, 10, 0)
        .await
        .unwrap();
    assert_eq!(hist.messages[0].id, 321);
    assert_eq!(hist.messages[0].text, "Sunset");
    assert_eq!(hist.messages[0].attaches[0].attach_type, "PHOTO");

    http_server.await.unwrap();
    client.shutdown().await;
}

#[cfg(feature = "media")]
#[tokio::test]
async fn f03_download_video_refreshes_expired_url_at_most_once() {
    use max_client::TransferLimits;
    use max_proto::payload::VideoPlayResponse;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let http_server = tokio::spawn(async move {
        // 1st run: 403 expired -> 200 fresh; 2nd run: 403 -> 403 (must stop!)
        let responses = [
            ("403 Forbidden", "expired"),
            ("200 OK", "video-bytes"),
            ("403 Forbidden", "expired"),
            ("403 Forbidden", "still-expired"),
        ];
        for (status, body) in responses {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 2048];
            let _ = sock.read(&mut buf).await;
            let reply = format!(
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = sock.write_all(reply.as_bytes()).await;
        }
    });

    let play_calls = Arc::new(AtomicUsize::new(0));
    let pc = Arc::clone(&play_calls);
    let url = format!("http://{addr}/v.mp4");
    let connector = MockConnector::new(move |_idx, stream| {
        let pc = Arc::clone(&pc);
        let url = url.clone();
        async move {
            let (mut r, mut w) = split_server(stream);
            perform_mock_handshake(&mut r, &mut w).await;
            while let Ok(pkt) = r.recv_packet().await {
                if pkt.opcode_enum() == Opcode::VideoPlay {
                    pc.fetch_add(1, Ordering::SeqCst);
                    let mut urls = std::collections::BTreeMap::new();
                    urls.insert("MP4_720".to_owned(), url.clone());
                    let resp = VideoPlayResponse {
                        urls,
                        live: false,
                        start_time: 0,
                        failover_hosts: Vec::new(),
                    };
                    w.send_packet(
                        &Packet::from_msgpack(
                            PacketCmd::ResponseOk,
                            pkt.seq,
                            Opcode::VideoPlay,
                            &resp,
                        )
                        .unwrap(),
                    )
                    .await
                    .unwrap();
                }
            }
        }
    });

    let client = MaxClient::builder()
        .store(logged_in_store())
        .connector(connector)
        .connect()
        .await
        .unwrap();

    let target = max_client::VideoDownloadTarget {
        video_id: 1,
        preferred_quality: Some("MP4_720".to_owned()),
        ..Default::default()
    };
    let mut out = Vec::new();
    let (quality, n) = client
        .media()
        .download_video_to_writer(target.clone(), &mut out, TransferLimits::default())
        .await
        .unwrap();
    assert_eq!(quality, "MP4_720");
    assert_eq!(n, b"video-bytes".len() as u64);
    assert_eq!(out, b"video-bytes");
    assert_eq!(play_calls.load(Ordering::SeqCst), 2);

    // Persistent 403 stops after exactly 1 refresh (total 4 VideoPlay calls across both tests).
    let mut out2 = Vec::new();
    assert!(client
        .media()
        .download_video_to_writer(target, &mut out2, TransferLimits::default())
        .await
        .is_err());
    assert_eq!(play_calls.load(Ordering::SeqCst), 4);

    http_server.await.unwrap();
    client.shutdown().await;
}

#[cfg(feature = "media")]
#[tokio::test]
async fn f04_download_cancel_at_10_50_90_percent_and_monotonic_progress() {
    use max_client::{TransferLimits, TransferProgress};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let chunk_size = 16 * 1024usize;
    let total_chunks = 20usize; // 320 KiB
    let total_size = chunk_size * total_chunks;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    let server = tokio::spawn(async move {
        for _ in 0..3 {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut req_buf = [0u8; 1024];
            let _ = sock.read(&mut req_buf).await;
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {total_size}\r\nConnection: close\r\n\r\n"
            );
            if sock.write_all(header.as_bytes()).await.is_err() {
                continue;
            }
            let payload = vec![0x5Au8; chunk_size];
            for _ in 0..total_chunks {
                if sock.write_all(&payload).await.is_err() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }
    });

    let connector = MockConnector::new(|_idx, stream| async move {
        let (mut r, mut w) = split_server(stream);
        perform_mock_handshake(&mut r, &mut w).await;
        while r.recv_packet().await.is_ok() {}
    });

    let client = MaxClient::builder()
        .store(logged_in_store())
        .connector(connector)
        .connect()
        .await
        .unwrap();

    let url = format!("http://{addr}/stream.bin");
    for pct in [10u64, 50u64, 90u64] {
        let threshold = (total_size as u64 * pct) / 100;
        let (cancel_tx, mut cancel_rx) = tokio::sync::watch::channel(false);
        let mut progress_log: Vec<u64> = Vec::new();
        let mut on_progress = |p: TransferProgress| {
            progress_log.push(p.transferred);
            if p.transferred >= threshold {
                let _ = cancel_tx.send(true);
            }
        };
        let mut sink = tokio::io::sink();
        let err = client
            .media()
            .download_url_to_writer_with_controls(
                &url,
                &mut sink,
                TransferLimits::default(),
                Some(&mut cancel_rx),
                Some(&mut on_progress),
            )
            .await
            .unwrap_err();
        assert!(err.to_string().contains("cancelled"), "got {err:?}");
        assert!(!progress_log.is_empty());
        assert!(progress_log.windows(2).all(|w| w[0] <= w[1]));
        assert!(*progress_log.last().unwrap() < total_size as u64);
    }

    assert!(!client.cache().read().unwrap().messages.contains_key(&0));
    server.await.unwrap();
    client.shutdown().await;
}

#[cfg(feature = "media")]
#[tokio::test]
async fn f05_album_partial_failure_resumes_without_reupload_or_duplicates() {
    use max_client::{AlbumDraft, AlbumPhotoItem};
    use max_proto::payload::PhotoUploadResponse;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let http_server = tokio::spawn(async move {
        // Attempt 1: item 0 OK, item 1 HTTP 500; Attempt 2 (retry): item 1 OK (item 0 NOT re-uploaded!)
        let responses = [
            ("200 OK", r#"{"token":"tok_a"}"#),
            ("500 Internal Server Error", "transient"),
            ("200 OK", r#"{"token":"tok_b"}"#),
        ];
        for (status, body) in responses {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 4096];
            let _ = sock.read(&mut buf).await;
            let reply = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = sock.write_all(reply.as_bytes()).await;
        }
    });

    let upload_url = format!("http://{addr}/upload");
    let send_calls = Arc::new(AtomicUsize::new(0));
    let sc = Arc::clone(&send_calls);
    let connector = MockConnector::new(move |_idx, stream| {
        let upload_url = upload_url.clone();
        let sc = Arc::clone(&sc);
        async move {
            let (mut r, mut w) = split_server(stream);
            perform_mock_handshake(&mut r, &mut w).await;
            while let Ok(pkt) = r.recv_packet().await {
                match pkt.opcode_enum() {
                    Opcode::PhotoUpload => {
                        let resp = PhotoUploadResponse {
                            url: upload_url.clone(),
                        };
                        w.send_packet(
                            &Packet::from_msgpack(
                                PacketCmd::ResponseOk,
                                pkt.seq,
                                Opcode::PhotoUpload,
                                &resp,
                            )
                            .unwrap(),
                        )
                        .await
                        .unwrap();
                    }
                    Opcode::MsgSend => {
                        sc.fetch_add(1, Ordering::SeqCst);
                        let req: MsgSendRequest = pkt.decode_msgpack().unwrap();
                        assert_eq!(req.message.cid, 7777);
                        assert_eq!(req.message.text.as_deref(), Some("Trip"));
                        assert_eq!(req.message.attaches.len(), 2);
                        let resp = MsgSendResponse {
                            chat_id: 0,
                            message: Some(Message {
                                id: 601,
                                time: 1_710_000_050_000,
                                sender: 10,
                                cid: Some(7777),
                                text: "Trip".to_owned(),
                                ..Default::default()
                            }),
                            ..Default::default()
                        };
                        w.send_packet(
                            &Packet::from_msgpack(
                                PacketCmd::ResponseOk,
                                pkt.seq,
                                Opcode::MsgSend,
                                &resp,
                            )
                            .unwrap(),
                        )
                        .await
                        .unwrap();
                    }
                    _ => {}
                }
            }
        }
    });

    let client = MaxClient::builder()
        .store(logged_in_store())
        .connector(connector)
        .connect()
        .await
        .unwrap();

    let mut draft = AlbumDraft {
        cid: Some(7777),
        items: vec![
            AlbumPhotoItem {
                filename: "a.jpg".to_owned(),
                bytes: vec![1, 2],
                uploaded_token: None,
            },
            AlbumPhotoItem {
                filename: "b.jpg".to_owned(),
                bytes: vec![3, 4],
                uploaded_token: None,
            },
        ],
    };

    // First attempt fails on second item -> MSG_SEND NOT called, tok_a cached.
    assert!(client
        .media()
        .upload_and_send_album(0, &mut draft, Some("Trip".to_owned()))
        .await
        .is_err());
    assert_eq!(send_calls.load(Ordering::SeqCst), 0);
    assert_eq!(draft.items[0].uploaded_token.as_deref(), Some("tok_a"));
    assert!(draft.items[1].uploaded_token.is_none());

    // Retry uploads ONLY item 1 and publishes exactly once with preserved order & caption.
    client
        .media()
        .upload_and_send_album(0, &mut draft, Some("Trip".to_owned()))
        .await
        .unwrap();
    assert_eq!(send_calls.load(Ordering::SeqCst), 1);
    assert_eq!(draft.items[1].uploaded_token.as_deref(), Some("tok_b"));

    http_server.await.unwrap();
    client.shutdown().await;
}

#[tokio::test]
async fn v05_poll_vote_and_updates_handle_out_of_order_and_rejection() {
    use max_proto::payload::{GetPollUpdatesResponse, PollQuery, SendVoteResponse};

    let vote_calls = Arc::new(AtomicUsize::new(0));
    let vc = Arc::clone(&vote_calls);
    let connector = MockConnector::new(move |_idx, stream| {
        let vc = Arc::clone(&vc);
        async move {
            let (mut r, mut w) = split_server(stream);
            perform_mock_handshake(&mut r, &mut w).await;
            while let Ok(pkt) = r.recv_packet().await {
                match pkt.opcode_enum() {
                    Opcode::GetPollUpdates => {
                        let resp = GetPollUpdatesResponse {
                            messages: vec![Message {
                                id: 400,
                                time: 1_000,
                                update_time: Some(2_000),
                                text: "votes=5".to_owned(),
                                ..Default::default()
                            }],
                            polls: Vec::new(),
                        };
                        w.send_packet(
                            &Packet::from_msgpack(
                                PacketCmd::ResponseOk,
                                pkt.seq,
                                Opcode::GetPollUpdates,
                                &resp,
                            )
                            .unwrap(),
                        )
                        .await
                        .unwrap();
                    }
                    Opcode::SendVote => {
                        let n = vc.fetch_add(1, Ordering::SeqCst);
                        if n == 0 {
                            // Stale vote response (update_time 1_500 < 2_000) must not roll back.
                            let resp = SendVoteResponse {
                                message: Some(Message {
                                    id: 400,
                                    time: 1_000,
                                    update_time: Some(1_500),
                                    text: "votes=3".to_owned(),
                                    ..Default::default()
                                }),
                            };
                            w.send_packet(
                                &Packet::from_msgpack(
                                    PacketCmd::ResponseOk,
                                    pkt.seq,
                                    Opcode::SendVote,
                                    &resp,
                                )
                                .unwrap(),
                            )
                            .await
                            .unwrap();
                        } else {
                            let err = TamError {
                                error: "chat.denied".to_owned(),
                                ..Default::default()
                            };
                            w.send_packet(
                                &Packet::from_msgpack(
                                    PacketCmd::ResponseErr,
                                    pkt.seq,
                                    Opcode::SendVote,
                                    &err,
                                )
                                .unwrap(),
                            )
                            .await
                            .unwrap();
                        }
                    }
                    _ => {}
                }
            }
        }
    });

    let client = MaxClient::builder()
        .store(logged_in_store())
        .connector(connector)
        .connect()
        .await
        .unwrap();

    client
        .polls()
        .updates(
            0,
            vec![PollQuery {
                message_id: 400,
                poll_id: 1,
            }],
        )
        .await
        .unwrap();
    // Stale vote response must NOT revert votes=5 to votes=3.
    client.polls().vote(0, 1, 400, vec![2]).await.unwrap();
    // Rejected retry surfaces error without altering cache.
    assert!(client.polls().vote(0, 1, 400, vec![2]).await.is_err());

    let msgs = client.cache().read().unwrap().messages[&0].clone();
    assert_eq!(msgs.len(), 1);
    assert_eq!(msgs[0].msg.text, "votes=5");

    client.shutdown().await;
}

#[path = "mock_client/search_contacts.rs"]
mod search_contacts;

#[path = "mock_client/groups_channels.rs"]
mod groups_channels;

#[path = "mock_client/connection_background.rs"]
mod connection_background;

#[path = "mock_client/sessions_privacy.rs"]
mod sessions_privacy;

#[path = "mock_client/calls_stories.rs"]
mod calls_stories;

#[path = "mock_client/stabilization.rs"]
mod stabilization;

#[path = "mock_client/rel_140.rs"]
mod rel_140;

#[path = "mock_client/rel_150.rs"]
mod rel_150;

#[path = "mock_client/rel_160.rs"]
mod rel_160;

#[path = "mock_client/rel_170.rs"]
mod rel_170;

#[path = "mock_client/rel_180.rs"]
mod rel_180;

#[path = "mock_client/rel_190.rs"]
mod rel_190;

#[path = "mock_client/rel_210.rs"]
mod rel_210;

#[path = "mock_client/rel_220.rs"]
mod rel_220;

#[path = "mock_client/rel_230.rs"]
mod rel_230;

#[path = "mock_client/rel_240.rs"]
mod rel_240;

#[path = "mock_client/rel_250.rs"]
mod rel_250;

#[path = "mock_client/rel_260.rs"]
mod rel_260;

#[path = "mock_client/rel_270.rs"]
mod rel_270;

#[path = "mock_client/rel_280.rs"]
mod rel_280;

#[path = "mock_client/rel_290.rs"]
mod rel_290;

#[path = "mock_client/rel_300.rs"]
mod rel_300;

#[path = "mock_client/rel_310.rs"]
mod rel_310;

#[path = "mock_client/rel_320.rs"]
mod rel_320;

#[path = "mock_client/rel_350.rs"]
mod rel_350;

#[path = "mock_client/rel_360.rs"]
mod rel_360;

#[path = "mock_client/rel_370.rs"]
mod rel_370;

#[path = "mock_client/rel_380_400.rs"]
mod rel_380_400;
