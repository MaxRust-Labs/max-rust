use super::*;
use max_proto::payload::{
    CallHistoryClearRequest, CallHistoryEntry, CallHistorySyncRequest, CallHistorySyncResponse,
};

#[tokio::test]
async fn rel_190_call_history_sync_and_selective_clear() {
    let connector = MockConnector::new(move |_attempt, stream| async move {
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
                            &Packet::from_msgpack(PacketCmd::ResponseOk, pkt.seq, opcode, &resp)
                                .unwrap(),
                        )
                        .await
                        .unwrap();
                }
                Opcode::Login | Opcode::Login2 => {
                    let resp = LoginResponse {
                        token: Some("tok_190".into()),
                        profile: Some(Profile {
                            contact: Contact {
                                id: 1,
                                ..Default::default()
                            },
                            ..Default::default()
                        }),
                        ..Default::default()
                    };
                    writer
                        .send_packet(
                            &Packet::from_msgpack(PacketCmd::ResponseOk, pkt.seq, opcode, &resp)
                                .unwrap(),
                        )
                        .await
                        .unwrap();
                }
                Opcode::CallHistory => {
                    let req: CallHistorySyncRequest = pkt.decode_msgpack().unwrap();
                    let resp = CallHistorySyncResponse {
                        calls: vec![CallHistoryEntry {
                            conversation_id: "conv-sync-1".into(),
                            chat_id: Some(77),
                            caller_id: Some(2),
                            is_video: false,
                            time: 2_000,
                            duration: 45,
                            state: Some("ENDED".into()),
                        }],
                        call_history_sync: req.call_history_sync + 100,
                    };
                    writer
                        .send_packet(
                            &Packet::from_msgpack(PacketCmd::ResponseOk, pkt.seq, opcode, &resp)
                                .unwrap(),
                        )
                        .await
                        .unwrap();
                }
                Opcode::CallHistoryClear => {
                    let req: CallHistoryClearRequest = pkt.decode_msgpack().unwrap();
                    if req.history_ids == [999] {
                        let err = TamError {
                            error: "calls.denied".into(),
                            message: Some("denied".into()),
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
    });

    let mut rec = SessionRecord::new_random(1_700_000_000_190);
    rec.login_token = Some("tok_190".into());
    let store = MemoryStore::default();
    store.save(&rec).unwrap();
    let client = MaxClient::builder()
        .store(store)
        .connector(connector)
        .connect()
        .await
        .unwrap();

    // CALL04: CALL_HISTORY (163) advances its own cursor and stores entry in cache.
    let synced = client.calls().sync_history(500).await.unwrap();
    assert_eq!(synced.call_history_sync, 600);
    assert_eq!(synced.calls.len(), 1);
    assert!(client
        .cache()
        .read()
        .unwrap()
        .call_history
        .contains_key("conv-sync-1"));

    // CALL05: empty list is explicitly rejected before network send.
    assert!(matches!(
        client.calls().clear_history(vec![]).await,
        Err(ClientError::InvalidArgument(_))
    ));
    // Denial preserves existing records.
    assert!(matches!(
        client.calls().clear_history(vec![999]).await,
        Err(ClientError::Api(_))
    ));
    assert!(client
        .cache()
        .read()
        .unwrap()
        .call_history
        .contains_key("conv-sync-1"));
    // Valid selective clear succeeds.
    client.calls().clear_history(vec![101, 102]).await.unwrap();

    client.shutdown().await;
}
