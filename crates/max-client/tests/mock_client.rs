use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use max_client::{
    BoxedTransport, ClientError, JsonFileStore, MaxClient, MemoryStore, SendMessageBuilder,
    SessionRecord, SessionStore, TransportConnector, Update,
};
use max_proto::payload::{
    Chat, Contact, Folder, FoldersGetResponse, LoginResponse, Message, MsgSendRequest,
    MsgSendResponse, NotifMessage, Profile, SessionInitResponse, SessionInfo,
    SessionsInfoResponse, TamError,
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
                &Packet::from_msgpack(
                    PacketCmd::RequestOrNotif,
                    42,
                    Opcode::NotifMessage,
                    &notif,
                )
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
    use max_proto::payload::{
        ChatLink, ChatLinkCreateRequest, ChatLinkCreateResponse, ChatLinksListResponse,
        FoldersUpdateRequest, FoldersUpdateResponse, LinkInfoResponse, MsgGetResponse,
        MsgSendCallbackResponse, NotifCallStart, NotifStoriesUpdate, StickerInfo,
        StickerSuggestResponse, StoriesGetByStoryIdResponse, StoriesListResponse, StoriesSendRequest,
        StoriesSendResponse, Story, VideoChatStartResponse,
    };
    use max_proto::payload::OutgoingAttach;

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
        let has_sdp = params
            .as_map()
            .unwrap()
            .iter()
            .any(|(k, v)| k.as_str() == Some("sdpOffer") && v.as_str().unwrap_or("").contains("v=0"));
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
        w.send_packet(&Packet::empty(PacketCmd::ResponseOk, set_pkt.seq, Opcode::AuthSetTwoFa))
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
                .contact(Some(77), Some("BEGIN:VCARD\nFN:Bob\nEND:VCARD".into()), None),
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
        w.send_packet(&Packet::new(PacketCmd::RequestOrNotif, 42, Opcode::Unknown(65000), vec![0x80])).await.unwrap();
        w.send_packet(&Packet::from_msgpack(PacketCmd::ResponseOk, req.seq, req.opcode_enum(), &"synthetic-private-value").unwrap()).await.unwrap();
        let req = r.recv_packet().await.unwrap();
        let reply = serde_json::json!({"sessions": [], "futureField": 123});
        w.send_packet(&Packet::from_msgpack(PacketCmd::ResponseOk, req.seq, req.opcode_enum(), &reply).unwrap()).await.unwrap();
    });
    let client = MaxClient::builder().store(logged_in_store()).connector(connector)
        .auto_reconnect(false).connect().await.unwrap();
    let err = client.sessions().list().await.unwrap_err();
    assert!(matches!(err, ClientError::MalformedResponse { opcode: Opcode::SessionsInfo }));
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
    let result = MaxClient::builder().connector(connector)
        .connect_timeout(Duration::from_millis(100))
        .request_timeout(Duration::from_millis(100))
        .connect_for_auth().await;
    assert!(matches!(result, Err(ClientError::Timeout { .. })));
    assert_eq!(tokio::time::timeout(Duration::from_secs(2), rx.recv()).await.unwrap(), Some(true));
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
    let client = MaxClient::builder().store(logged_in_store()).connector_arc(connector.clone())
        .max_reconnect_attempts(2).reconnect_backoff(vec![Duration::from_millis(5)])
        .connect().await.unwrap();
    assert!(client.sessions().list().await.is_err());
    tokio::time::timeout(Duration::from_secs(3), async {
        while !matches!(client.connection_state(), max_client::ConnectionState::Disconnected) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }).await.unwrap();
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
    assert_eq!(tokio::time::timeout(Duration::from_secs(3), rx.recv()).await.unwrap(), Some(true));
    connecting.abort();
    assert_eq!(tokio::time::timeout(Duration::from_secs(3), rx.recv()).await.unwrap(), Some(true));
}
