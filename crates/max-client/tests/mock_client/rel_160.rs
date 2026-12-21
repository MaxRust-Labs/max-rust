use super::*;
use max_proto::payload::{
    ChatReactionsSettings, ChatReactionsSettingsSetRequest, ChatReactionsSettingsSetResponse,
    ComplainRequest, ComplainType, Message, MsgDeleteRangeRequest, MsgDeleteRangeResponse,
    MsgDeleteUserRequest, MsgSharePreviewRequest, MsgSharePreviewResponse, PollVoter,
    VotersListByAnswerRequest, VotersListByAnswerResponse,
};

#[tokio::test]
async fn rel_160_polls_voters_link_preview_reactions_and_moderation() {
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
                        token: Some("tok_160".into()),
                        profile: Some(Profile {
                            contact: Contact {
                                id: 1,
                                ..Default::default()
                            },
                            ..Default::default()
                        }),
                        chats: vec![Chat {
                            id: 55,
                            chat_type: "CHAT".into(),
                            last_message: Some(Message {
                                id: 100,
                                time: 1_500,
                                text: "in_range".into(),
                                ..Default::default()
                            }),
                            ..Default::default()
                        }],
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
                Opcode::VotersListByAnswer => {
                    let req: VotersListByAnswerRequest = pkt.decode_msgpack().unwrap();
                    if req.poll_id == 999 {
                        let err = TamError {
                            error: "poll.voters.hidden".into(),
                            message: Some("hidden".into()),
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
                        let resp = VotersListByAnswerResponse {
                            voters: vec![PollVoter {
                                user_id: 42,
                                timestamp: 1_700_000,
                            }],
                            marker: 123,
                        };
                        writer
                            .send_packet(
                                &Packet::from_msgpack(
                                    PacketCmd::ResponseOk,
                                    pkt.seq,
                                    opcode,
                                    &resp,
                                )
                                .unwrap(),
                            )
                            .await
                            .unwrap();
                    }
                }
                Opcode::MsgSharePreview => {
                    let _req: MsgSharePreviewRequest = pkt.decode_msgpack().unwrap();
                    let resp = MsgSharePreviewResponse {
                        attachments: vec![],
                    };
                    writer
                        .send_packet(
                            &Packet::from_msgpack(PacketCmd::ResponseOk, pkt.seq, opcode, &resp)
                                .unwrap(),
                        )
                        .await
                        .unwrap();
                }
                Opcode::ChatReactionsSettingsSet => {
                    let req: ChatReactionsSettingsSetRequest = pkt.decode_msgpack().unwrap();
                    if req.chat_id == 999 {
                        let err = TamError {
                            error: "chat.denied".into(),
                            message: Some("no rights".into()),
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
                        let resp = ChatReactionsSettingsSetResponse {
                            chat_reactions_settings: Some(ChatReactionsSettings {
                                chat_id: req.chat_id,
                                is_active: req.value,
                                update_time: 777,
                                count: req.count,
                                included: req.included,
                                reaction_ids: req.reaction_ids,
                            }),
                        };
                        writer
                            .send_packet(
                                &Packet::from_msgpack(
                                    PacketCmd::ResponseOk,
                                    pkt.seq,
                                    opcode,
                                    &resp,
                                )
                                .unwrap(),
                            )
                            .await
                            .unwrap();
                    }
                }
                Opcode::MsgDeleteRange => {
                    let req: MsgDeleteRangeRequest = pkt.decode_msgpack().unwrap();
                    if req.chat_id == 999 {
                        let err = TamError {
                            error: "chat.denied".into(),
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
                        let resp = MsgDeleteRangeResponse {
                            chat: Some(Chat {
                                id: req.chat_id,
                                chat_type: "CHAT".into(),
                                ..Default::default()
                            }),
                        };
                        writer
                            .send_packet(
                                &Packet::from_msgpack(
                                    PacketCmd::ResponseOk,
                                    pkt.seq,
                                    opcode,
                                    &resp,
                                )
                                .unwrap(),
                            )
                            .await
                            .unwrap();
                    }
                }
                Opcode::MsgDeleteUser => {
                    let _req: MsgDeleteUserRequest = pkt.decode_msgpack().unwrap();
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

    let mut rec = SessionRecord::new_random(1_700_000_000_160);
    rec.login_token = Some("tok_160".into());
    let store = MemoryStore::default();
    store.save(&rec).unwrap();
    let client = MaxClient::builder()
        .store(store)
        .connector(connector)
        .connect()
        .await
        .unwrap();

    // POLL01: voters list succeeds and hidden list returns Api error.
    let voters = client
        .polls()
        .voters_by_answer(55, 10, 20, 1, None)
        .await
        .unwrap();
    assert_eq!(voters.voters.len(), 1);
    assert_eq!(voters.marker, 123);
    assert!(matches!(
        client
            .polls()
            .voters_by_answer(55, 999, 20, 1, Some(5))
            .await,
        Err(ClientError::Api(_))
    ));

    // LINK01: empty preview does not mutate cache/messages.
    let preview = client
        .messages()
        .share_preview("https://example.com no_preview")
        .await
        .unwrap();
    assert!(preview.attachments.is_empty());

    // REACT01: set succeeds, denied returns error.
    let rx = client
        .chats()
        .set_reactions_settings(&ChatReactionsSettingsSetRequest {
            chat_id: 55,
            value: true,
            count: 5,
            included: true,
            reaction_ids: vec!["👍".into()],
            reset: false,
        })
        .await
        .unwrap();
    assert_eq!(rx.chat_reactions_settings.unwrap().count, 5);
    assert!(matches!(
        client
            .chats()
            .set_reactions_settings(&ChatReactionsSettingsSetRequest {
                chat_id: 999,
                value: false,
                count: 0,
                included: false,
                reaction_ids: vec![],
                reset: true,
            })
            .await,
        Err(ClientError::Api(_))
    ));

    // MOD01: denied delete_range keeps local message; accepted delete_range removes it.
    client.cache().write().unwrap().upsert_message(
        55,
        max_client::cache::CachedMessage::sent(Message {
            id: 100,
            time: 1_500,
            text: "in_range".into(),
            ..Default::default()
        }),
    );
    assert!(matches!(
        client
            .messages()
            .delete_range(999, 1_000, 2_000, "REGULAR")
            .await,
        Err(ClientError::Api(_))
    ));
    assert_eq!(client.cache().read().unwrap().messages[&55].len(), 1);
    client
        .messages()
        .delete_range(55, 1_000, 2_000, "REGULAR")
        .await
        .unwrap();
    assert!(client.cache().read().unwrap().messages[&55].is_empty());
    client
        .messages()
        .delete_user_messages(55, 7, 1, 100)
        .await
        .unwrap();

    // MOD02: model serialization check only (no auto-retry RPC until reason source confirmed).
    let complain = ComplainRequest {
        type_id: ComplainType::MsgChat as u8,
        reason_id: 1,
        ids: vec![100],
        parent_id: Some(55),
        post_id: None,
        details: Some("synthetic".into()),
    };
    let pkt =
        Packet::from_msgpack(PacketCmd::RequestOrNotif, 1, Opcode::Complain, &complain).unwrap();
    assert_eq!(pkt.decode_msgpack::<ComplainRequest>().unwrap(), complain);

    client.shutdown().await;
}
