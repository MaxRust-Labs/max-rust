use super::*;
use max_proto::payload::{
    ChatAdminPermission, ChatHistoryResponse, ChatMembersResponse, ChatMembersUpdateResponse,
    ChatUpdateResponse, ComplaintReasonsResponse,
};

#[tokio::test]
async fn rel_360_groups_admins_join_requests_complaints_and_isolated_comments() {
    let connector = MockConnector::new(|_attempt, stream| async move {
        let (mut r, mut w) = split_server(stream);
        perform_mock_handshake(&mut r, &mut w).await;

        while let Ok(pkt) = r.recv_packet().await {
            match pkt.opcode_enum() {
                Opcode::MsgSend => {
                    let v = pkt.decode_value().unwrap();
                    let map = v.as_map().unwrap();
                    let post_id = map
                        .iter()
                        .find(|(k, _)| k.as_str() == Some("postId"))
                        .and_then(|(_, v)| v.as_i64())
                        .unwrap_or(0);
                    let resp = MsgSendResponse {
                        chat_id: 500,
                        message: Some(Message {
                            id: if post_id > 0 { post_id + 1 } else { 100 },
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
                Opcode::ChatUpdate => {
                    let v = pkt.decode_value().unwrap();
                    let is_admin_deny = v
                        .as_map()
                        .map(|m| {
                            m.iter()
                                .any(|(k, _)| k.as_str() == Some("adminParticipants"))
                        })
                        .unwrap_or(false);
                    if is_admin_deny {
                        w.send_packet(
                            &Packet::from_msgpack(
                                PacketCmd::ResponseErr,
                                pkt.seq,
                                Opcode::ChatUpdate,
                                &TamError {
                                    error: "chat.denied".into(),
                                    message: Some("no admin rights".into()),
                                    ..Default::default()
                                },
                            )
                            .unwrap(),
                        )
                        .await
                        .unwrap();
                    } else {
                        w.send_packet(
                            &Packet::from_msgpack(
                                PacketCmd::ResponseOk,
                                pkt.seq,
                                Opcode::ChatUpdate,
                                &ChatUpdateResponse::default(),
                            )
                            .unwrap(),
                        )
                        .await
                        .unwrap();
                    }
                }
                Opcode::ChatMembers => {
                    w.send_packet(
                        &Packet::from_msgpack(
                            PacketCmd::ResponseOk,
                            pkt.seq,
                            Opcode::ChatMembers,
                            &ChatMembersResponse::default(),
                        )
                        .unwrap(),
                    )
                    .await
                    .unwrap();
                }
                Opcode::ChatMembersUpdate => {
                    w.send_packet(
                        &Packet::from_msgpack(
                            PacketCmd::ResponseOk,
                            pkt.seq,
                            Opcode::ChatMembersUpdate,
                            &ChatMembersUpdateResponse::default(),
                        )
                        .unwrap(),
                    )
                    .await
                    .unwrap();
                }
                Opcode::ChatHistory => {
                    let v = pkt.decode_value().unwrap();
                    let post_id = v
                        .as_map()
                        .and_then(|m| {
                            m.iter()
                                .find(|(k, _)| k.as_str() == Some("postId"))
                                .and_then(|(_, val)| val.as_i64())
                        })
                        .unwrap_or(0);
                    let resp = ChatHistoryResponse {
                        messages: vec![Message {
                            id: post_id * 10,
                            text: format!("comment-on-{post_id}"),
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
                Opcode::ComplainReasonsGet => {
                    w.send_packet(
                        &Packet::from_msgpack(
                            PacketCmd::ResponseOk,
                            pkt.seq,
                            Opcode::ComplainReasonsGet,
                            &ComplaintReasonsResponse::default(),
                        )
                        .unwrap(),
                    )
                    .await
                    .unwrap();
                }
                Opcode::Complain | Opcode::ChatComplain | Opcode::Config => {
                    w.send_packet(&Packet::empty(
                        PacketCmd::ResponseOk,
                        pkt.seq,
                        pkt.opcode_enum(),
                    ))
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

    // Seed local chat preview/unread and verify admin denial does NOT corrupt it.
    client.cache().write().unwrap().upsert_chat(Chat {
        id: 500,
        title: Some("Original Title".into()),
        new_messages: 3,
        ..Default::default()
    });

    let created = client
        .chats()
        .create_channel("Release Channel", vec![10, 20], true)
        .await
        .unwrap();
    assert_eq!(created.chat_id, 500);

    // Denied admin assignment returns error and leaves cache intact.
    let denied = client
        .chats()
        .assign_admin(500, 42, vec![ChatAdminPermission::PinMessage], None)
        .await;
    assert!(denied.is_err());
    assert_eq!(
        client
            .cache()
            .read()
            .unwrap()
            .chats
            .get(&500)
            .unwrap()
            .title
            .as_deref(),
        Some("Original Title")
    );

    // Join requests, channel options, mute, complaints.
    client
        .chats()
        .get_join_requests(500, None, Some(50))
        .await
        .unwrap();
    client
        .chats()
        .confirm_join_requests(500, vec![11], true)
        .await
        .unwrap();
    client
        .chats()
        .decline_join_requests(500, vec![12])
        .await
        .unwrap();
    client
        .chats()
        .set_channel_comments(500, true)
        .await
        .unwrap();
    client.chats().set_chat_mute(500, 999_999).await.unwrap();
    client.chats().get_complaint_reasons(0).await.unwrap();
    client
        .chats()
        .chat_complain(500, Some("spam".into()))
        .await
        .unwrap();

    // Two distinct comment threads do not collide and never alter main chat unread count.
    let h1 = client
        .chats()
        .get_comment_thread_history(500, 1001, 0, 20)
        .await
        .unwrap();
    let h2 = client
        .chats()
        .get_comment_thread_history(500, 2002, 0, 20)
        .await
        .unwrap();
    assert_eq!(h1.messages[0].text, "comment-on-1001");
    assert_eq!(h2.messages[0].text, "comment-on-2002");

    let r1 = client
        .chats()
        .reply_comment(500, 1001, "hi 1")
        .await
        .unwrap();
    assert_eq!(r1.message.unwrap().id, 1002);
    assert_eq!(
        client
            .cache()
            .read()
            .unwrap()
            .chats
            .get(&500)
            .unwrap()
            .new_messages,
        3
    );

    client.shutdown().await;
}
