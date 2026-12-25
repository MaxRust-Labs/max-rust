use super::*;
use max_proto::payload::MsgDeleteRangeResponse;

#[tokio::test]
async fn rel_350_blocks_push_only_rpc_and_exposes_probe_and_cascade_guard() {
    let connector = MockConnector::new(|_attempt, stream| async move {
        let (mut r, mut w) = split_server(stream);
        perform_mock_handshake(&mut r, &mut w).await;

        while let Ok(pkt) = r.recv_packet().await {
            match pkt.opcode_enum() {
                Opcode::Ping => {
                    w.send_packet(&Packet::empty(PacketCmd::ResponseOk, pkt.seq, Opcode::Ping))
                        .await
                        .unwrap();
                }
                Opcode::MsgDeleteRange => {
                    w.send_packet(
                        &Packet::from_msgpack(
                            PacketCmd::ResponseOk,
                            pkt.seq,
                            Opcode::MsgDeleteRange,
                            &MsgDeleteRangeResponse::default(),
                        )
                        .unwrap(),
                    )
                    .await
                    .unwrap();
                }
                Opcode::MsgDelete => {
                    w.send_packet(
                        &Packet::from_msgpack(
                            PacketCmd::ResponseOk,
                            pkt.seq,
                            Opcode::MsgDelete,
                            &max_proto::payload::MsgDeleteResponse {
                                chat_id: 77,
                                message_ids: vec![10],
                                post_id: None,
                            },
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

    // SEC-05: transport generation starts at >= 1 and probe_liveness succeeds.
    assert!(client.transport_generation() >= 1);
    let seq = client
        .probe_liveness(Duration::from_millis(500))
        .await
        .unwrap();
    assert!(seq > 0);

    // SEC-03: push-only opcodes (128..=159 except 144/145/158) rejected client-side.
    assert!(Opcode::NotifMessage.is_push_only());
    assert!(Opcode::NotifTyping.is_push_only());
    assert!(!Opcode::ChatBotCommands.is_push_only());
    assert!(!Opcode::BotInfo.is_push_only());
    assert!(!Opcode::OkToken.is_push_only());
    let err = client
        .raw_rpc::<serde_json::Value, serde_json::Value>(
            Opcode::NotifMessage,
            &serde_json::json!({}),
        )
        .await;
    assert!(err.is_err());

    // SEC-04: delete_checked blocks for_me=false after MSG_DELETE_RANGE (92) on same chat.
    assert!(!client.messages().is_cascade_delete_risky(77, false));
    client
        .messages()
        .delete_range(77, 1_000, 2_000, "ALL")
        .await
        .unwrap();
    assert!(client.messages().is_cascade_delete_risky(77, false));
    assert!(!client.messages().is_cascade_delete_risky(77, true));

    let blocked = client
        .messages()
        .delete_checked(77, vec![10], false, false)
        .await;
    assert!(matches!(blocked, Err(ClientError::InvalidArgument(_))));

    // for_me=true remains permitted.
    assert!(client
        .messages()
        .delete_checked(77, vec![10], true, false)
        .await
        .is_ok());

    client.shutdown().await;
}
