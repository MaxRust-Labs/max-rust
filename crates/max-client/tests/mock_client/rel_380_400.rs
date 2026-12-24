use super::*;
use max_client::{InboundCallsResponse, OkTokenResponse};
use max_proto::payload::{
    opcode_audit_status, ContactPhotosResponse, ContactUpdateResponse, OpcodeSupportStatus,
    VersionCatalog, VersionCatalogEntry,
};

#[tokio::test]
async fn rel_380_390_400_contacts_bots_and_calls_signaling_offline() {
    let connector = MockConnector::new(|_attempt, stream| async move {
        let (mut r, mut w) = split_server(stream);
        perform_mock_handshake(&mut r, &mut w).await;

        while let Ok(pkt) = r.recv_packet().await {
            match pkt.opcode_enum() {
                Opcode::ContactUpdate => {
                    // Simulate server denial to verify local contact name is preserved.
                    w.send_packet(
                        &Packet::from_msgpack(
                            PacketCmd::ResponseErr,
                            pkt.seq,
                            Opcode::ContactUpdate,
                            &TamError {
                                error: "contact.denied".into(),
                                ..Default::default()
                            },
                        )
                        .unwrap(),
                    )
                    .await
                    .unwrap();
                }
                Opcode::ContactPhotos => {
                    w.send_packet(
                        &Packet::from_msgpack(
                            PacketCmd::ResponseOk,
                            pkt.seq,
                            Opcode::ContactPhotos,
                            &ContactPhotosResponse::default(),
                        )
                        .unwrap(),
                    )
                    .await
                    .unwrap();
                }
                Opcode::RemoveContactPhoto | Opcode::SuspendBot => {
                    w.send_packet(&Packet::empty(
                        PacketCmd::ResponseOk,
                        pkt.seq,
                        pkt.opcode_enum(),
                    ))
                    .await
                    .unwrap();
                }
                Opcode::MsgSend => {
                    w.send_packet(
                        &Packet::from_msgpack(
                            PacketCmd::ResponseOk,
                            pkt.seq,
                            Opcode::MsgSend,
                            &MsgSendResponse {
                                chat_id: 900,
                                ..Default::default()
                            },
                        )
                        .unwrap(),
                    )
                    .await
                    .unwrap();
                }
                Opcode::OkToken => {
                    w.send_packet(
                        &Packet::from_msgpack(
                            PacketCmd::ResponseOk,
                            pkt.seq,
                            Opcode::OkToken,
                            &OkTokenResponse {
                                token: "CANARY_OK_TOK_400".into(),
                                ..Default::default()
                            },
                        )
                        .unwrap(),
                    )
                    .await
                    .unwrap();
                }
                Opcode::GetInboundCalls => {
                    w.send_packet(
                        &Packet::from_msgpack(
                            PacketCmd::ResponseOk,
                            pkt.seq,
                            Opcode::GetInboundCalls,
                            &InboundCallsResponse::default(),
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
        .store(logged_in_store())
        .connector(connector)
        .request_timeout(Duration::from_secs(2))
        .connect()
        .await
        .unwrap();

    // 0.38.0: contact rename failure keeps cached name intact.
    client
        .cache()
        .write()
        .unwrap()
        .apply_contacts(vec![Contact {
            id: 77,
            names: vec![max_proto::payload::ContactName {
                name: Some("Alice Original".into()),
                first_name: Some("Alice".into()),
                last_name: Some("Original".into()),
                name_type: Some("CUSTOM".into()),
            }],
            ..Default::default()
        }]);
    let rename_err = client.contacts().rename(77, "Bob", None).await;
    assert!(rename_err.is_err());
    assert_eq!(
        client
            .cache()
            .read()
            .unwrap()
            .contacts
            .get(&77)
            .unwrap()
            .display_name(),
        "Alice Original"
    );
    client.contacts().photos(77, 0, 20).await.unwrap();
    client.contacts().remove_photo(123).await.unwrap();

    let catalog = VersionCatalog {
        entries: vec![VersionCatalogEntry {
            app_version: "26.46.0".into(),
            build_number: 7000,
            arch: "arm64-v8a".into(),
            os_version: "Android 15".into(),
        }],
    };
    let ua = VersionCatalog::apply_to_user_agent(
        catalog.latest().unwrap(),
        max_proto::payload::UserAgent::default(),
    );
    assert_eq!(ua.app_version, "26.46.0");
    assert_eq!(ua.build_number, 7000);
    assert_eq!(
        opcode_audit_status(Opcode::OkToken),
        OpcodeSupportStatus::Implemented
    );
    assert_eq!(
        opcode_audit_status(Opcode::PhotoUrlRefresh),
        OpcodeSupportStatus::DecoderOnly
    );
    assert_eq!(
        opcode_audit_status(Opcode::ChatCheckEsia),
        OpcodeSupportStatus::OutOfScope
    );

    // 0.39.0: bot start rejects >128 chars locally without network traffic.
    assert!(matches!(
        client
            .bots()
            .send_bot_start(900, Some("x".repeat(129)))
            .await,
        Err(ClientError::InvalidArgument(_))
    ));
    let started = client
        .bots()
        .send_bot_start(900, Some("ref_ok".into()))
        .await
        .unwrap();
    assert_eq!(started.chat_id, 900);
    client.bots().suspend_bot(42, true).await.unwrap();

    // 0.40.0: OK_TOKEN (158) redacted in Debug & GET_INBOUND_CALLS (103).
    let tok = client.calls().ok_token().await.unwrap();
    assert!(!format!("{tok:?}").contains("CANARY_OK_TOK_400"));
    client.calls().get_inbound_calls().await.unwrap();

    // Suppress unused import warning on ContactUpdateResponse.
    let _ = ContactUpdateResponse::default();
    client.shutdown().await;
}
