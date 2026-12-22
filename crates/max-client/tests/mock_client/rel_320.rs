use super::*;
use max_proto::payload::{
    AuthCheckEmailRequest, AuthCheckEmailResponse, AuthCheckPasswordRequest,
    AuthCheckPasswordResponse, AuthCreateTrackResponse, AuthSetTwoFaRequest,
    AuthTwoFaDetailsResponse, AuthTwoFaPasswordInfo, AuthValidateHintRequest,
    AuthValidatePasswordRequest, AuthVerifyEmailRequest, AuthVerifyEmailResponse,
};
use std::fmt;
use std::sync::atomic::AtomicBool;

const CANARY_TRACK: &str = "canary_2fa_track_x9k2";
const CANARY_OLD_PASS: &str = "canary_old_pass_v3m8";
const CANARY_NEW_PASS: &str = "canary_new_pass_p7q4";
const CANARY_EMAIL: &str = "canary.recovery@example.invalid";
const CANARY_CODE: &str = "canary_email_code_482910";

#[derive(Default)]
struct CapturingVisitor {
    out: String,
}

impl tracing::field::Visit for CapturingVisitor {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn fmt::Debug) {
        use fmt::Write as _;
        let _ = write!(&mut self.out, "{}={value:?} ", field.name());
    }

    fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
        use fmt::Write as _;
        let _ = write!(&mut self.out, "{}={value} ", field.name());
    }
}

struct CapturingSubscriber {
    events: Arc<std::sync::Mutex<Vec<String>>>,
}

impl tracing::Subscriber for CapturingSubscriber {
    fn enabled(&self, _metadata: &tracing::Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, _span: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }

    fn record(&self, _span: &tracing::span::Id, _values: &tracing::span::Record<'_>) {}

    fn record_follows_from(&self, _span: &tracing::span::Id, _follows: &tracing::span::Id) {}

    fn event(&self, event: &tracing::Event<'_>) {
        let mut visitor = CapturingVisitor::default();
        event.record(&mut visitor);
        self.events.lock().unwrap().push(visitor.out);
    }

    fn enter(&self, _span: &tracing::span::Id) {}
    fn exit(&self, _span: &tracing::span::Id) {}
}

#[tokio::test]
async fn rel_320_two_fa_flows_capabilities_and_canary_redaction() {
    let seen = Arc::new(tokio::sync::Mutex::new(Vec::<(
        Opcode,
        Vec<u8>,
        Option<bool>,
    )>::new()));
    let seen_srv = Arc::clone(&seen);
    let fail_check_pwd = Arc::new(AtomicBool::new(false));
    let fail_cp_srv = Arc::clone(&fail_check_pwd);
    let expire_track = Arc::new(AtomicBool::new(false));
    let expire_srv = Arc::clone(&expire_track);
    let enabled_state = Arc::new(AtomicBool::new(false));
    let enabled_srv = Arc::clone(&enabled_state);

    let connector = MockConnector::new(move |_attempt, stream| {
        let seen = Arc::clone(&seen_srv);
        let fail_cp = Arc::clone(&fail_cp_srv);
        let expire = Arc::clone(&expire_srv);
        let enabled = Arc::clone(&enabled_srv);
        async move {
            let (mut reader, mut writer) = split_server(stream);
            perform_mock_handshake(&mut reader, &mut writer).await;
            while let Ok(pkt) = reader.recv_packet().await {
                let op = pkt.opcode_enum();
                match op {
                    Opcode::AuthCreateTrack => {
                        seen.lock().await.push((op, vec![], None));
                        let resp = AuthCreateTrackResponse {
                            track_id: CANARY_TRACK.into(),
                        };
                        writer
                            .send_packet(
                                &Packet::from_msgpack(PacketCmd::ResponseOk, pkt.seq, op, &resp)
                                    .unwrap(),
                            )
                            .await
                            .unwrap();
                    }
                    Opcode::AuthTwoFaDetails => {
                        seen.lock().await.push((op, vec![], None));
                        let resp = AuthTwoFaDetailsResponse {
                            password: Some(AuthTwoFaPasswordInfo {
                                enabled: enabled.load(Ordering::SeqCst),
                                hint: Some("pet".into()),
                                email: Some("c***@example.invalid".into()),
                            }),
                        };
                        writer
                            .send_packet(
                                &Packet::from_msgpack(PacketCmd::ResponseOk, pkt.seq, op, &resp)
                                    .unwrap(),
                            )
                            .await
                            .unwrap();
                    }
                    Opcode::AuthValidatePassword => {
                        let _req: AuthValidatePasswordRequest = pkt.decode_msgpack().unwrap();
                        seen.lock().await.push((op, vec![], None));
                        if expire.load(Ordering::SeqCst) {
                            let err = TamError {
                                error: "track.not.found".into(),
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
                                        op,
                                        &err,
                                    )
                                    .unwrap(),
                                )
                                .await
                                .unwrap();
                        } else {
                            writer
                                .send_packet(
                                    &Packet::from_msgpack(
                                        PacketCmd::ResponseOk,
                                        pkt.seq,
                                        op,
                                        &rmpv::Value::Map(vec![]),
                                    )
                                    .unwrap(),
                                )
                                .await
                                .unwrap();
                        }
                    }
                    Opcode::AuthValidateHint => {
                        let _req: AuthValidateHintRequest = pkt.decode_msgpack().unwrap();
                        seen.lock().await.push((op, vec![], None));
                        writer
                            .send_packet(
                                &Packet::from_msgpack(
                                    PacketCmd::ResponseOk,
                                    pkt.seq,
                                    op,
                                    &rmpv::Value::Map(vec![]),
                                )
                                .unwrap(),
                            )
                            .await
                            .unwrap();
                    }
                    Opcode::AuthVerifyEmail => {
                        let req: AuthVerifyEmailRequest = pkt.decode_msgpack().unwrap();
                        assert_eq!(req.email, CANARY_EMAIL);
                        seen.lock().await.push((op, vec![], None));
                        let resp = AuthVerifyEmailResponse {
                            track_id: CANARY_TRACK.into(),
                            code_length: 6,
                            blocking_duration: 60,
                        };
                        writer
                            .send_packet(
                                &Packet::from_msgpack(PacketCmd::ResponseOk, pkt.seq, op, &resp)
                                    .unwrap(),
                            )
                            .await
                            .unwrap();
                    }
                    Opcode::AuthCheckEmail => {
                        let req: AuthCheckEmailRequest = pkt.decode_msgpack().unwrap();
                        assert_eq!(req.verify_code, CANARY_CODE);
                        seen.lock().await.push((op, vec![], None));
                        let resp = AuthCheckEmailResponse {
                            track_id: CANARY_TRACK.into(),
                            email: CANARY_EMAIL.into(),
                        };
                        writer
                            .send_packet(
                                &Packet::from_msgpack(PacketCmd::ResponseOk, pkt.seq, op, &resp)
                                    .unwrap(),
                            )
                            .await
                            .unwrap();
                    }
                    Opcode::AuthCheckPassword => {
                        let _req: AuthCheckPasswordRequest = pkt.decode_msgpack().unwrap();
                        seen.lock().await.push((op, vec![], None));
                        if fail_cp.load(Ordering::SeqCst) {
                            let err = TamError {
                                error: "password.invalid".into(),
                                message: Some("wrong password".into()),
                                localized_message: None,
                                title: None,
                                description: None,
                            };
                            writer
                                .send_packet(
                                    &Packet::from_msgpack(
                                        PacketCmd::ResponseErr,
                                        pkt.seq,
                                        op,
                                        &err,
                                    )
                                    .unwrap(),
                                )
                                .await
                                .unwrap();
                        } else {
                            let resp = AuthCheckPasswordResponse {
                                track_id: CANARY_TRACK.into(),
                            };
                            writer
                                .send_packet(
                                    &Packet::from_msgpack(
                                        PacketCmd::ResponseOk,
                                        pkt.seq,
                                        op,
                                        &resp,
                                    )
                                    .unwrap(),
                                )
                                .await
                                .unwrap();
                        }
                    }
                    Opcode::AuthSetTwoFa => {
                        let req: AuthSetTwoFaRequest = pkt.decode_msgpack().unwrap();
                        enabled.store(req.remove_2fa != Some(true), Ordering::SeqCst);
                        seen.lock()
                            .await
                            .push((op, req.expected_capabilities, req.remove_2fa));
                        writer
                            .send_packet(
                                &Packet::from_msgpack(
                                    PacketCmd::ResponseOk,
                                    pkt.seq,
                                    op,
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

    let events = Arc::new(std::sync::Mutex::new(Vec::new()));
    let subscriber = CapturingSubscriber {
        events: Arc::clone(&events),
    };
    let _guard = tracing::subscriber::set_default(subscriber);

    let client = MaxClient::builder()
        .store(logged_in_store())
        .connector(connector)
        .connect()
        .await
        .unwrap();

    // 1. Recovery email verify (109) + check (110) with canary redaction.
    let (track, initial) = client.auth().fetch_two_fa_status().await.unwrap();
    assert!(!initial.password.unwrap().enabled);
    assert!(!format!("{track:?}").contains(CANARY_TRACK));

    let email_resp = client
        .auth()
        .verify_two_fa_email(&track.track_id, CANARY_EMAIL)
        .await
        .unwrap();
    assert_eq!(email_resp.code_length, 6);
    assert!(!format!("{email_resp:?}").contains(CANARY_TRACK));

    let checked_email = client
        .auth()
        .check_two_fa_email(&track.track_id, CANARY_CODE)
        .await
        .unwrap();
    assert!(!format!("{checked_email:?}").contains(CANARY_TRACK));
    assert!(!format!("{checked_email:?}").contains(CANARY_EMAIL));

    // 2. setup_two_fa with hint + verified email -> expectedCapabilities [0, 3, 4] + re-read 104.
    seen.lock().await.clear();
    let after_setup = client
        .auth()
        .setup_two_fa(
            CANARY_NEW_PASS,
            Some("pet".into()),
            true,
            Some(track.track_id.clone()),
        )
        .await
        .unwrap();
    assert!(after_setup.password.unwrap().enabled);
    let trace = seen.lock().await.clone();
    assert_eq!(
        trace,
        vec![
            (Opcode::AuthValidatePassword, vec![], None),
            (Opcode::AuthValidateHint, vec![], None),
            (Opcode::AuthSetTwoFa, vec![0, 3, 4], None),
            (Opcode::AuthTwoFaDetails, vec![], None),
        ]
    );

    // 3. Wrong current password on 113 MUST block 111 completely (`2FA-06`).
    seen.lock().await.clear();
    fail_check_pwd.store(true, Ordering::SeqCst);
    let wrong_err = client
        .auth()
        .change_two_fa(CANARY_OLD_PASS, CANARY_NEW_PASS, None)
        .await
        .unwrap_err();
    assert!(matches!(wrong_err, ClientError::Api(_)));
    assert!(!seen
        .lock()
        .await
        .iter()
        .any(|(op, _, _)| *op == Opcode::AuthSetTwoFa));
    fail_check_pwd.store(false, Ordering::SeqCst);

    // 4. change_two_fa succeeds with [1, 3] and re-reads 104.
    seen.lock().await.clear();
    let after_change = client
        .auth()
        .change_two_fa(CANARY_OLD_PASS, CANARY_NEW_PASS, Some("pet2".into()))
        .await
        .unwrap();
    assert!(after_change.password.unwrap().enabled);
    let trace = seen.lock().await.clone();
    assert_eq!(
        trace,
        vec![
            (Opcode::AuthCreateTrack, vec![], None),
            (Opcode::AuthCheckPassword, vec![], None),
            (Opcode::AuthValidatePassword, vec![], None),
            (Opcode::AuthValidateHint, vec![], None),
            (Opcode::AuthSetTwoFa, vec![1, 3], None),
            (Opcode::AuthTwoFaDetails, vec![], None),
        ]
    );

    // 5. disable_two_fa succeeds with [5] + remove2fa=true and re-reads 104.
    seen.lock().await.clear();
    let after_disable = client.auth().disable_two_fa(CANARY_NEW_PASS).await.unwrap();
    assert!(!after_disable.password.unwrap().enabled);
    let trace = seen.lock().await.clone();
    assert_eq!(
        trace,
        vec![
            (Opcode::AuthCreateTrack, vec![], None),
            (Opcode::AuthCheckPassword, vec![], None),
            (Opcode::AuthSetTwoFa, vec![5], Some(true)),
            (Opcode::AuthTwoFaDetails, vec![], None),
        ]
    );

    // 6. Expired track returns explicit Api error without breaking the session.
    expire_track.store(true, Ordering::SeqCst);
    let exp_err = client
        .auth()
        .validate_two_fa_password(&track.track_id, CANARY_NEW_PASS)
        .await
        .unwrap_err();
    assert!(matches!(exp_err, ClientError::Api(_)));
    for s in [
        format!("{exp_err}"),
        format!("{exp_err:?}"),
        format!("{wrong_err}"),
    ] {
        assert!(!s.contains(CANARY_TRACK));
        assert!(!s.contains(CANARY_OLD_PASS));
        assert!(!s.contains(CANARY_NEW_PASS));
        assert!(!s.contains(CANARY_EMAIL));
        assert!(!s.contains(CANARY_CODE));
    }
    // Session remains healthy after errors.
    let _ = client.auth().two_fa_details(None).await.unwrap();

    // 7. Tracing subscriber never saw any 2FA secret canary.
    let captured = events.lock().unwrap().clone();
    for ev in &captured {
        assert!(!ev.contains(CANARY_TRACK), "tracing leaked track: {ev}");
        assert!(
            !ev.contains(CANARY_OLD_PASS),
            "tracing leaked old pass: {ev}"
        );
        assert!(
            !ev.contains(CANARY_NEW_PASS),
            "tracing leaked new pass: {ev}"
        );
        assert!(!ev.contains(CANARY_EMAIL), "tracing leaked email: {ev}");
        assert!(!ev.contains(CANARY_CODE), "tracing leaked code: {ev}");
    }

    client.shutdown().await;
}

#[tokio::test]
async fn rel_320_set_two_fa_never_blind_retries_on_timeout() {
    let set_attempts = Arc::new(AtomicUsize::new(0));
    let attempts_srv = Arc::clone(&set_attempts);

    let connector = MockConnector::new(move |_attempt, stream| {
        let attempts = Arc::clone(&attempts_srv);
        async move {
            let (mut reader, mut writer) = split_server(stream);
            perform_mock_handshake(&mut reader, &mut writer).await;
            while let Ok(pkt) = reader.recv_packet().await {
                if pkt.opcode_enum() == Opcode::AuthSetTwoFa {
                    attempts.fetch_add(1, Ordering::SeqCst);
                    // Simulate lost response after server receives 111.
                }
            }
        }
    });

    let client = MaxClient::builder()
        .store(logged_in_store())
        .connector(connector)
        .request_timeout(Duration::from_millis(80))
        .connect()
        .await
        .unwrap();

    let err = client
        .auth()
        .set_two_fa(AuthSetTwoFaRequest::set_password(
            CANARY_TRACK,
            CANARY_NEW_PASS,
            None,
        ))
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        ClientError::Timeout {
            opcode: Opcode::AuthSetTwoFa,
            ..
        }
    ));
    assert_eq!(set_attempts.load(Ordering::SeqCst), 1);

    client.shutdown().await;
}
