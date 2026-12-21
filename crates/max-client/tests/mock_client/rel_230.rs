use super::*;
use max_proto::payload::{MessageStatCounters, MsgGetStatRequest, MsgGetStatResponse};
use std::collections::BTreeMap;

#[tokio::test]
async fn rel_230_msg_get_stat_distinguishes_zeros_missing_and_denied() {
    let connector = MockConnector::new(|_attempt, stream| async move {
        let (mut reader, mut writer) = split_server(stream);
        perform_mock_handshake(&mut reader, &mut writer).await;

        let mut pending_first: Option<(u16, MsgGetStatResponse)> = None;
        while let Ok(pkt) = reader.recv_packet().await {
            if pkt.opcode_enum() != Opcode::MsgGetStat {
                continue;
            }
            let req: MsgGetStatRequest = pkt.decode_msgpack().unwrap();
            match req.chat_id {
                // Out-of-order test: delay chat 10 response until chat 20 arrives.
                10 => {
                    let mut stats = BTreeMap::new();
                    stats.insert(
                        1,
                        Some(MessageStatCounters {
                            views: 0,
                            forwards: 0,
                        }),
                    );
                    stats.insert(2, None);
                    stats.insert(
                        3,
                        Some(MessageStatCounters {
                            views: 15,
                            forwards: 4,
                        }),
                    );
                    pending_first = Some((pkt.seq, MsgGetStatResponse { stats }));
                }
                20 => {
                    let mut stats = BTreeMap::new();
                    // Same message ID (1) in a different chat must carry independent values.
                    stats.insert(
                        1,
                        Some(MessageStatCounters {
                            views: 99,
                            forwards: 12,
                        }),
                    );
                    writer
                        .send_packet(
                            &Packet::from_msgpack(
                                PacketCmd::ResponseOk,
                                pkt.seq,
                                Opcode::MsgGetStat,
                                &MsgGetStatResponse { stats },
                            )
                            .unwrap(),
                        )
                        .await
                        .unwrap();
                    if let Some((seq, resp)) = pending_first.take() {
                        writer
                            .send_packet(
                                &Packet::from_msgpack(
                                    PacketCmd::ResponseOk,
                                    seq,
                                    Opcode::MsgGetStat,
                                    &resp,
                                )
                                .unwrap(),
                            )
                            .await
                            .unwrap();
                    }
                }
                // Access denied
                99 => {
                    writer
                        .send_packet(
                            &Packet::from_msgpack(
                                PacketCmd::ResponseErr,
                                pkt.seq,
                                Opcode::MsgGetStat,
                                &TamError {
                                    error: "chat.denied".into(),
                                    message: Some("Forbidden".into()),
                                    ..Default::default()
                                },
                            )
                            .unwrap(),
                        )
                        .await
                        .unwrap();
                }
                _ => {
                    writer
                        .send_packet(
                            &Packet::from_msgpack(
                                PacketCmd::ResponseOk,
                                pkt.seq,
                                Opcode::MsgGetStat,
                                &MsgGetStatResponse::default(),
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

    // Empty message_ids rejected locally.
    assert!(matches!(
        client.messages().get_stats(10, vec![]).await,
        Err(ClientError::InvalidArgument(_))
    ));

    // Concurrent out-of-order requests for the same message ID in different chats.
    let c1 = client.clone();
    let c2 = client.clone();
    let (r1, r2) = tokio::join!(
        async move { c1.messages().get_stats(10, vec![1, 2, 3, 4]).await },
        async move { c2.messages().get_stats(20, vec![1]).await },
    );
    let r1 = r1.unwrap();
    let r2 = r2.unwrap();

    // Chat 10: explicit zeros vs empty/null vs present vs absent key.
    assert_eq!(
        r1.stats.get(&1),
        Some(&Some(MessageStatCounters {
            views: 0,
            forwards: 0
        }))
    );
    assert_eq!(r1.stats.get(&2), Some(&None));
    assert_eq!(
        r1.stats.get(&3),
        Some(&Some(MessageStatCounters {
            views: 15,
            forwards: 4
        }))
    );
    assert_eq!(r1.stats.get(&4), None);

    // Chat 20: independent counters for same message ID 1.
    assert_eq!(
        r2.stats.get(&1),
        Some(&Some(MessageStatCounters {
            views: 99,
            forwards: 12
        }))
    );

    // Access denied surfaces cleanly.
    assert!(matches!(
        client.messages().get_stats(99, vec![1]).await,
        Err(ClientError::Api { .. })
    ));

    client.shutdown().await;
}
