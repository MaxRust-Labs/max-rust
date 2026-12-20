use super::*;
use max_client::{CallLifecycleState, CallMediaEngine};
use max_proto::payload::*;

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

struct MockMediaEngine {
    close_calls: Arc<AtomicUsize>,
    offer: String,
    fail_set_answer: bool,
}

impl CallMediaEngine for MockMediaEngine {
    fn create_offer(
        &self,
    ) -> Pin<Box<dyn Future<Output = Result<String, ClientError>> + Send + '_>> {
        let offer = self.offer.clone();
        Box::pin(async move { Ok(offer) })
    }

    fn accept_offer(
        &self,
        _offer_sdp: String,
    ) -> Pin<Box<dyn Future<Output = Result<String, ClientError>> + Send + '_>> {
        Box::pin(async move { Ok("v=0\r\nanswer".into()) })
    }

    fn set_answer(
        &self,
        _answer_sdp: String,
    ) -> Pin<Box<dyn Future<Output = Result<(), ClientError>> + Send + '_>> {
        let fail = self.fail_set_answer;
        Box::pin(async move {
            if fail {
                Err(ClientError::InvalidArgument("bad remote answer".into()))
            } else {
                Ok(())
            }
        })
    }

    fn add_ice_candidate(
        &self,
        _candidate_json: String,
    ) -> Pin<Box<dyn Future<Output = Result<(), ClientError>> + Send + '_>> {
        Box::pin(async move { Ok(()) })
    }

    fn drain_ice_candidates(&self) -> Vec<String> {
        Vec::new()
    }

    fn close(&self) -> Pin<Box<dyn Future<Output = Result<(), ClientError>> + Send + '_>> {
        let counter = Arc::clone(&self.close_calls);
        Box::pin(async move {
            counter.fetch_add(1, Ordering::SeqCst);
            Ok(())
        })
    }
}

#[cfg(feature = "sqlite")]
#[tokio::test]
async fn call_history_deduplicates_repeated_events_and_persists_duration() {
    let tmp = TempDbPath::new("call_history_dedup");
    let store = max_client::SqliteStore::open(&tmp.0).await.unwrap();
    let mut rec = SessionRecord::new_random(100);
    rec.login_token = Some("tok".into());
    store.save_session_async(&rec).await.unwrap();

    let (trigger_tx, trigger_rx) = mpsc::channel::<()>(1);
    let trigger_rx = Arc::new(tokio::sync::Mutex::new(trigger_rx));

    let connector = MockConnector::new(move |_, stream| {
        let trigger_rx = Arc::clone(&trigger_rx);
        async move {
            let (mut r, mut w) = split_server(stream);
            perform_mock_handshake(&mut r, &mut w).await;
            let mut rx = trigger_rx.lock().await;
            if rx.recv().await.is_some() {
                let events = vec![
                    CallHistoryEntry {
                        conversation_id: "conv-42".into(),
                        chat_id: Some(77),
                        caller_id: Some(10),
                        is_video: false,
                        time: 1_000,
                        duration: 0,
                        state: Some("ACTIVE".into()),
                    },
                    CallHistoryEntry {
                        conversation_id: "conv-42".into(),
                        chat_id: Some(77),
                        caller_id: Some(10),
                        is_video: true,
                        time: 1_000,
                        duration: 185,
                        state: Some("ENDED".into()),
                    },
                    // Late duplicate with shorter duration and non-terminal state must not win.
                    CallHistoryEntry {
                        conversation_id: "conv-42".into(),
                        chat_id: Some(77),
                        caller_id: Some(10),
                        is_video: false,
                        time: 1_500,
                        duration: 12,
                        state: Some("ACTIVE".into()),
                    },
                ];
                for entry in events {
                    let pkt = Packet::from_msgpack(
                        PacketCmd::RequestOrNotif,
                        0,
                        Opcode::NotifCallHistory,
                        &NotifCallHistory { calls: vec![entry] },
                    )
                    .unwrap();
                    w.send_packet(&pkt).await.unwrap();
                }
            }
            while r.recv_packet().await.is_ok() {}
        }
    });

    let client = MaxClient::builder()
        .sqlite_store(store)
        .connector(connector)
        .auto_reconnect(false)
        .connect()
        .await
        .unwrap();

    let mut updates = client.subscribe();
    trigger_tx.send(()).await.unwrap();
    let mut seen = 0usize;
    while seen < 3 {
        if let Ok(Update::CallHistoryUpdated(_)) =
            tokio::time::timeout(Duration::from_secs(2), updates.recv())
                .await
                .unwrap()
        {
            seen += 1;
        }
    }

    {
        let cache = client.cache().read().unwrap();
        let list = cache.call_history_sorted();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].conversation_id, "conv-42");
        assert_eq!(list[0].duration, 185);
        assert_eq!(list[0].time, 1_000);
        assert!(list[0].is_video);
        assert_eq!(list[0].state.as_deref(), Some("ENDED"));
    }

    client.shutdown().await;

    let reopened = max_client::SqliteStore::open(&tmp.0).await.unwrap();
    let rows = reopened.list_call_history(Some(77), 10).await.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].conversation_id, "conv-42");
    assert_eq!(rows[0].duration, 185);
    assert_eq!(rows[0].time, 1_000);
    assert!(rows[0].is_video);
    assert_eq!(rows[0].state.as_deref(), Some("ENDED"));
    reopened.pool().close().await;
}

#[tokio::test]
async fn call_signaling_incoming_reject_and_simultaneous_hangup_single_terminal_state() {
    let store = Arc::new(MemoryStore::default());
    let mut rec = SessionRecord::new_random(101);
    rec.login_token = Some("tok".into());
    store.save(&rec).unwrap();

    let (tx_start, rx_start) = mpsc::channel::<()>(2);
    let rx_start = Arc::new(tokio::sync::Mutex::new(rx_start));

    let connector = MockConnector::new(move |_, stream| {
        let rx_start = Arc::clone(&rx_start);
        async move {
            let (mut r, mut w) = split_server(stream);
            perform_mock_handshake(&mut r, &mut w).await;
            let mut rx = rx_start.lock().await;
            let _ = rx.recv().await;
            let start_pkt = Packet::from_msgpack(
                PacketCmd::RequestOrNotif,
                0,
                Opcode::NotifCallStart,
                &NotifCallStart {
                    conversation_id: "conv-race".into(),
                    caller_id: 55,
                    chat_id: Some(99),
                    is_video: false,
                    join_link: None,
                    internal_params: None,
                },
            )
            .unwrap();
            w.send_packet(&start_pkt).await.unwrap();

            while let Ok(req) = r.recv_packet().await {
                if req.opcode_enum() == Opcode::VideoChatHangup {
                    w.send_packet(&ok(&req, EmptyRequest::default()))
                        .await
                        .unwrap();
                    // Replay late incoming notification after hangup.
                    w.send_packet(&start_pkt).await.unwrap();
                }
            }
        }
    });

    let client = MaxClient::builder()
        .store_arc(store)
        .connector(connector)
        .auto_reconnect(false)
        .connect()
        .await
        .unwrap();

    let mut updates = client.subscribe();
    tx_start.send(()).await.unwrap();
    loop {
        if let Ok(Update::IncomingCall(call)) =
            tokio::time::timeout(Duration::from_secs(2), updates.recv())
                .await
                .unwrap()
        {
            assert_eq!(call.conversation_id, "conv-race");
            break;
        }
    }

    assert_eq!(
        client.cache().read().unwrap().call_state("conv-race"),
        Some(&CallLifecycleState::Ringing)
    );

    // Empty conversation_id must be rejected locally.
    assert!(matches!(
        client.calls().hangup("   ", None).await,
        Err(ClientError::InvalidArgument(_))
    ));

    // Simultaneous hangup calls must settle on a single terminal status.
    let calls = client.calls();
    let (r1, r2) = tokio::join!(
        calls.hangup("conv-race", Some("REJECTED".into())),
        calls.hangup("conv-race", Some("HANGUP".into())),
    );
    assert!(r1.is_ok());
    assert!(r2.is_ok());

    let state = client
        .cache()
        .read()
        .unwrap()
        .call_state("conv-race")
        .cloned();
    assert!(matches!(state, Some(CallLifecycleState::Ended { .. })));

    client.shutdown().await;
}

#[tokio::test]
async fn call_engine_closes_resources_on_rpc_error_then_next_call_succeeds() {
    let store = Arc::new(MemoryStore::default());
    let mut rec = SessionRecord::new_random(102);
    rec.login_token = Some("tok".into());
    store.save(&rec).unwrap();

    let start_calls = Arc::new(AtomicUsize::new(0));
    let start_calls_srv = Arc::clone(&start_calls);

    let connector = MockConnector::new(move |_, stream| {
        let start_calls_srv = Arc::clone(&start_calls_srv);
        async move {
            let (mut r, mut w) = split_server(stream);
            perform_mock_handshake(&mut r, &mut w).await;
            while let Ok(req) = r.recv_packet().await {
                if req.opcode_enum() == Opcode::VideoChatStart {
                    let n = start_calls_srv.fetch_add(1, Ordering::SeqCst);
                    if n == 0 {
                        w.send_packet(&err_pkt(&req, "network.dropped", "simulated drop"))
                            .await
                            .unwrap();
                    } else {
                        w.send_packet(&ok(
                            &req,
                            VideoChatStartResponse {
                                conversation_id: "conv-ok".into(),
                                sdp_answer: Some("v=0\r\nremote".into()),
                                ..Default::default()
                            },
                        ))
                        .await
                        .unwrap();
                    }
                }
            }
        }
    });

    let client = MaxClient::builder()
        .store_arc(store)
        .connector(connector)
        .auto_reconnect(false)
        .connect()
        .await
        .unwrap();

    let closes_first = Arc::new(AtomicUsize::new(0));
    let eng1 = MockMediaEngine {
        close_calls: Arc::clone(&closes_first),
        offer: "v=0\r\noffer1".into(),
        fail_set_answer: false,
    };
    let err = client
        .calls()
        .start_with_engine(vec![10], Some(20), false, &eng1)
        .await
        .unwrap_err();
    assert!(matches!(err, ClientError::Api(_)));
    assert_eq!(closes_first.load(Ordering::SeqCst), 1);

    let closes_bad_answer = Arc::new(AtomicUsize::new(0));
    let eng2 = MockMediaEngine {
        close_calls: Arc::clone(&closes_bad_answer),
        offer: "v=0\r\noffer2".into(),
        fail_set_answer: true,
    };
    let err = client
        .calls()
        .start_with_engine(vec![10], Some(20), false, &eng2)
        .await
        .unwrap_err();
    assert!(matches!(err, ClientError::InvalidArgument(_)));
    assert_eq!(closes_bad_answer.load(Ordering::SeqCst), 1);

    let closes_ok = Arc::new(AtomicUsize::new(0));
    let eng3 = MockMediaEngine {
        close_calls: Arc::clone(&closes_ok),
        offer: "v=0\r\noffer3".into(),
        fail_set_answer: false,
    };
    let resp = client
        .calls()
        .start_with_engine(vec![10], Some(20), false, &eng3)
        .await
        .unwrap();
    assert_eq!(resp.conversation_id, "conv-ok");
    assert_eq!(closes_ok.load(Ordering::SeqCst), 0);
    assert_eq!(
        client.cache().read().unwrap().call_state("conv-ok"),
        Some(&CallLifecycleState::Active)
    );

    client.shutdown().await;
}

#[tokio::test]
async fn stories_view_react_unreact_and_delete_independent_of_calls() {
    let store = Arc::new(MemoryStore::default());
    let mut rec = SessionRecord::new_random(103);
    rec.login_token = Some("tok".into());
    store.save(&rec).unwrap();

    let reacted_values = Arc::new(tokio::sync::Mutex::new(Vec::<bool>::new()));
    let reacted_srv = Arc::clone(&reacted_values);
    let viewed = Arc::new(AtomicUsize::new(0));
    let viewed_srv = Arc::clone(&viewed);
    let deleted = Arc::new(AtomicUsize::new(0));
    let deleted_srv = Arc::clone(&deleted);

    let connector = MockConnector::new(move |_, stream| {
        let reacted_srv = Arc::clone(&reacted_srv);
        let viewed_srv = Arc::clone(&viewed_srv);
        let deleted_srv = Arc::clone(&deleted_srv);
        async move {
            let (mut r, mut w) = split_server(stream);
            perform_mock_handshake(&mut r, &mut w).await;
            while let Ok(req) = r.recv_packet().await {
                match req.opcode_enum() {
                    Opcode::VideoChatStart | Opcode::VideoChatHistory => {
                        w.send_packet(&err_pkt(&req, "calls.disabled", "calls unavailable"))
                            .await
                            .unwrap();
                    }
                    Opcode::StoriesList => {
                        w.send_packet(&ok(
                            &req,
                            StoriesListResponse {
                                stories: vec![Story {
                                    id: 501,
                                    owner_id: 7,
                                    created_at: 1000,
                                    ..Default::default()
                                }],
                                ..Default::default()
                            },
                        ))
                        .await
                        .unwrap();
                    }
                    Opcode::StoriesMark => {
                        viewed_srv.fetch_add(1, Ordering::SeqCst);
                        w.send_packet(&ok(&req, EmptyRequest::default()))
                            .await
                            .unwrap();
                    }
                    Opcode::StoriesReact => {
                        let map: rmpv::Value = req.decode_msgpack().unwrap();
                        let has_reaction = map
                            .as_map()
                            .map(|pairs| pairs.iter().any(|(k, _)| k.as_str() == Some("reaction")))
                            .unwrap_or(false);
                        reacted_srv.lock().await.push(has_reaction);
                        w.send_packet(&ok(&req, EmptyRequest::default()))
                            .await
                            .unwrap();
                    }
                    Opcode::StoriesDelete => {
                        deleted_srv.fetch_add(1, Ordering::SeqCst);
                        w.send_packet(&ok(&req, EmptyRequest::default()))
                            .await
                            .unwrap();
                    }
                    _ => {}
                }
            }
        }
    });

    let client = MaxClient::builder()
        .store_arc(store)
        .connector(connector)
        .auto_reconnect(false)
        .connect()
        .await
        .unwrap();

    // Calls fail independently.
    assert!(client.calls().history(None, None, None).await.is_err());

    let owner = StoryOwner {
        owner_id: 7,
        kind: StoryOwnerKind::USER,
    };
    let listed = client.stories().list(None, Some(10)).await.unwrap();
    assert_eq!(listed.stories.len(), 1);
    assert_eq!(listed.stories[0].id, 501);

    client
        .stories()
        .mark_viewed_for_owner(owner, 501)
        .await
        .unwrap();
    client
        .stories()
        .react_for_owner(owner, 501, Some(StoryReaction::emoji("🔥")))
        .await
        .unwrap();
    client
        .stories()
        .react_for_owner(owner, 501, None)
        .await
        .unwrap();
    client.stories().delete(501).await.unwrap();

    assert_eq!(viewed.load(Ordering::SeqCst), 1);
    assert_eq!(*reacted_values.lock().await, vec![true, false]);
    assert_eq!(deleted.load(Ordering::SeqCst), 1);

    client.shutdown().await;
}
