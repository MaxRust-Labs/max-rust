use super::*;
use max_proto::payload::{
    ExternalCallbackRequest, PhoneWebappShareRequest, PhoneWebappShareResponse,
    WebAppInitDataRequest, WebAppInitDataResponse,
};
use tokio::sync::Notify;

#[tokio::test]
async fn rel_310_webapp_launch_isolation_consent_and_validation() {
    let seen_opcodes = Arc::new(tokio::sync::Mutex::new(Vec::<Opcode>::new()));
    let ops_srv = Arc::clone(&seen_opcodes);
    let slow_gate = Arc::new(Notify::new());
    let slow_srv = Arc::clone(&slow_gate);
    let slow_started = Arc::new(Notify::new());
    let started_srv = Arc::clone(&slow_started);

    let connector = MockConnector::new(move |_attempt, stream| {
        let ops = Arc::clone(&ops_srv);
        let gate = Arc::clone(&slow_srv);
        let started = Arc::clone(&started_srv);
        async move {
            let (mut reader, mut writer) = split_server(stream);
            perform_mock_handshake(&mut reader, &mut writer).await;
            let writer = Arc::new(tokio::sync::Mutex::new(writer));
            while let Ok(pkt) = reader.recv_packet().await {
                let op = pkt.opcode_enum();
                ops.lock().await.push(op);
                match op {
                    Opcode::WebAppInitData => {
                        let req: WebAppInitDataRequest = pkt.decode_msgpack().unwrap();
                        let seq = pkt.seq;
                        let w = Arc::clone(&writer);
                        let g = Arc::clone(&gate);
                        let s = Arc::clone(&started);
                        tokio::spawn(async move {
                            let resp = match req.bot_id {
                                // Delayed bot A response to verify out-of-order isolation.
                                101 => {
                                    s.notify_waiters();
                                    g.notified().await;
                                    WebAppInitDataResponse {
                                        url: Some("https://mini.example.org/a?k=canary_a".into()),
                                        query_id: Some("canary_qid_a".into()),
                                    }
                                }
                                // Fast bot B response.
                                202 => WebAppInitDataResponse {
                                    url: Some("https://mini.example.org/b?k=canary_b".into()),
                                    query_id: Some("canary_qid_b".into()),
                                },
                                // Missing URL.
                                303 => WebAppInitDataResponse {
                                    url: None,
                                    query_id: Some("qid".into()),
                                },
                                // Unsupported scheme.
                                404 => WebAppInitDataResponse {
                                    url: Some("javascript:alert(1)".into()),
                                    query_id: Some("qid".into()),
                                },
                                // Plain HTTP (rejected).
                                505 => WebAppInitDataResponse {
                                    url: Some("http://insecure.example.org/app".into()),
                                    query_id: Some("qid".into()),
                                },
                                _ => WebAppInitDataResponse::default(),
                            };
                            let _ = w
                                .lock()
                                .await
                                .send_packet(
                                    &Packet::from_msgpack(
                                        PacketCmd::ResponseOk,
                                        seq,
                                        Opcode::WebAppInitData,
                                        &resp,
                                    )
                                    .unwrap(),
                                )
                                .await;
                        });
                    }
                    Opcode::PhoneWebappShare => {
                        let req: PhoneWebappShareRequest = pkt.decode_msgpack().unwrap();
                        assert_eq!(req.bot_id, 202);
                        let resp = PhoneWebappShareResponse {
                            phone: Some("+79995550102".into()),
                            hash: Some("canary_phone_hash".into()),
                            auth_date: 1_700_000_123,
                        };
                        writer
                            .lock()
                            .await
                            .send_packet(
                                &Packet::from_msgpack(
                                    PacketCmd::ResponseOk,
                                    pkt.seq,
                                    Opcode::PhoneWebappShare,
                                    &resp,
                                )
                                .unwrap(),
                            )
                            .await
                            .unwrap();
                    }
                    Opcode::ExternalCallback => {
                        let req: ExternalCallbackRequest = pkt.decode_msgpack().unwrap();
                        assert_eq!(req.url, "https://cb.example.org/done?ref=1");
                        writer
                            .lock()
                            .await
                            .send_packet(
                                &Packet::from_msgpack(
                                    PacketCmd::ResponseOk,
                                    pkt.seq,
                                    Opcode::ExternalCallback,
                                    &rmpv::Value::Map(vec![]),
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

    // 1. Concurrent launches return isolated results even when responses arrive out of order.
    let c_a = client.clone();
    let task_a = tokio::spawn(async move {
        c_a.chats()
            .prepare_web_app(101, Some("canary_start_a".into()), Some(10))
            .await
    });
    slow_started.notified().await;

    let res_b = client
        .chats()
        .prepare_web_app(202, Some("canary_start_b".into()), Some(20))
        .await
        .unwrap();
    assert_eq!(
        res_b.validated_url(),
        Some("https://mini.example.org/b?k=canary_b")
    );
    assert!(!format!("{res_b:?}").contains("canary_b"));
    assert!(!format!("{res_b:?}").contains("canary_qid_b"));

    slow_gate.notify_waiters();
    let res_a = task_a.await.unwrap().unwrap();
    assert_eq!(
        res_a.validated_url(),
        Some("https://mini.example.org/a?k=canary_a")
    );
    assert!(!format!("{res_a:?}").contains("canary_a"));
    assert!(!format!("{res_a:?}").contains("canary_qid_a"));

    // 2. Missing URL, javascript:, and http:// are rejected cleanly without leaking values.
    for bad_bot in [303, 404, 505] {
        let err = client
            .chats()
            .prepare_web_app(bad_bot, None, None)
            .await
            .unwrap_err();
        assert!(matches!(err, ClientError::InvalidArgument(_)));
        let msg = format!("{err}");
        assert!(!msg.contains("javascript:"));
        assert!(!msg.contains("insecure.example.org"));
    }

    // 3. Phone sharing refusal sends ZERO PHONE_WEBAPP_SHARE packets (`APP-05`).
    let err = client
        .chats()
        .share_phone_with_webapp(202, false)
        .await
        .unwrap_err();
    assert!(matches!(err, ClientError::InvalidArgument(_)));
    assert!(!seen_opcodes
        .lock()
        .await
        .contains(&Opcode::PhoneWebappShare));

    // Explicit consent dispatches 106 and redacts phone/hash in Debug.
    let shared = client
        .chats()
        .share_phone_with_webapp(202, true)
        .await
        .unwrap();
    assert_eq!(shared.auth_date, 1_700_000_123);
    let shared_dbg = format!("{shared:?}");
    assert!(!shared_dbg.contains("+79995550102"));
    assert!(!shared_dbg.contains("canary_phone_hash"));

    // 4. External callback (105) validates HTTPS and never leaks rejected URLs.
    let cb_err = client
        .chats()
        .submit_external_callback("http://bad.example.org/?secret=canary_cb")
        .await
        .unwrap_err();
    assert!(matches!(cb_err, ClientError::InvalidArgument(_)));
    assert!(!format!("{cb_err}").contains("canary_cb"));
    client
        .chats()
        .submit_external_callback("https://cb.example.org/done?ref=1")
        .await
        .unwrap();

    // 5. Headless integration handler (no WebView): prepare returns URL only for caller.
    let mut opened_url: Option<String> = None;
    let prep = client
        .chats()
        .prepare_web_app(202, None, None)
        .await
        .unwrap();
    if let Some(u) = prep.validated_url() {
        opened_url = Some(u.to_owned());
    }
    assert_eq!(
        opened_url.as_deref(),
        Some("https://mini.example.org/b?k=canary_b")
    );

    // 6. Late response across session_epoch change (logout/shutdown) is rejected (`APP-04`).
    let c_stale = client.clone();
    let stale_task =
        tokio::spawn(async move { c_stale.chats().prepare_web_app(101, None, None).await });
    slow_started.notified().await;
    client.shutdown().await;
    slow_gate.notify_waiters();
    assert!(stale_task.await.unwrap().is_err());
}

#[tokio::test]
async fn rel_310_prepare_web_app_cancellation_drops_cleanly() {
    let connector = MockConnector::new(move |_attempt, stream| async move {
        let (mut reader, mut writer) = split_server(stream);
        perform_mock_handshake(&mut reader, &mut writer).await;
        // Intentionally hold request open without replying.
        while let Ok(_pkt) = reader.recv_packet().await {
            tokio::time::sleep(Duration::from_secs(30)).await;
        }
    });

    let client = MaxClient::builder()
        .store(logged_in_store())
        .connector(connector)
        .connect()
        .await
        .unwrap();

    let cancelled = tokio::time::timeout(
        Duration::from_millis(50),
        client.chats().prepare_web_app(999, None, None),
    )
    .await;
    assert!(cancelled.is_err());

    client.shutdown().await;
}
