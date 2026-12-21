use super::*;
use max_proto::payload::{
    BotCommand, BotInfoRequest, BotInfoResponse, ChatBotCommandsRequest, ChatBotCommandsResponse,
    ChatHideRequest, ChatPersonalConfigRequest, ChatSuggestRequest, ChatSuggestResponse, Message,
    NotifContact, SyncAddressBookRequest, SyncAddressBookResponse,
};

#[tokio::test]
async fn rel_180_contacts_prefs_suggest_and_bots() {
    let (trigger_tx, trigger_rx) = mpsc::channel::<()>(1);
    let trigger_rx = Arc::new(tokio::sync::Mutex::new(trigger_rx));

    let connector = MockConnector::new(move |_attempt, stream| {
        let trigger_rx = trigger_rx.clone();
        async move {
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
                    Opcode::Login | Opcode::Login2 => {
                        let resp = LoginResponse {
                            token: Some("tok_180".into()),
                            profile: Some(Profile {
                                contact: Contact {
                                    id: 1,
                                    ..Default::default()
                                },
                                ..Default::default()
                            }),
                            chats: vec![Chat {
                                id: 33,
                                chat_type: "CHAT".into(),
                                last_message: Some(Message {
                                    id: 1,
                                    time: 100,
                                    text: "keep_history".into(),
                                    ..Default::default()
                                }),
                                ..Default::default()
                            }],
                            ..Default::default()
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
                    Opcode::Sync => {
                        let req: SyncAddressBookRequest = pkt.decode_msgpack().unwrap();
                        assert!(
                            req.reset_contacts.is_none(),
                            "must never reset contacts by default"
                        );
                        if trigger_rx.lock().await.try_recv().is_ok() {
                            writer
                                .send_packet(
                                    &Packet::from_msgpack(
                                        PacketCmd::RequestOrNotif,
                                        0,
                                        Opcode::NotifContact,
                                        &NotifContact {
                                            contact: Some(Contact {
                                                id: 77,
                                                ..Default::default()
                                            }),
                                        },
                                    )
                                    .unwrap(),
                                )
                                .await
                                .unwrap();
                            writer
                                .send_packet(&Packet::new(
                                    PacketCmd::RequestOrNotif,
                                    0,
                                    Opcode::NotifContactSort,
                                    rmp_serde::to_vec_named(&serde_json::json!({})).unwrap(),
                                ))
                                .await
                                .unwrap();
                        }
                        let resp = SyncAddressBookResponse {
                            contacts: vec![Contact {
                                id: 78,
                                ..Default::default()
                            }],
                            contacts_sync: 123,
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
                    Opcode::ChatPersonalConfig => {
                        let req: ChatPersonalConfigRequest = pkt.decode_msgpack().unwrap();
                        assert!(req.hide_non_contact_bar);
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
                    Opcode::ChatHide => {
                        let _req: ChatHideRequest = pkt.decode_msgpack().unwrap();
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
                    Opcode::ChatSuggest => {
                        let req: ChatSuggestRequest = pkt.decode_msgpack().unwrap();
                        assert_eq!(req.user_chat_ids, vec![10]);
                        let resp = ChatSuggestResponse {
                            chats: vec![Chat {
                                id: 200,
                                chat_type: "CHAT".into(),
                                ..Default::default()
                            }],
                            raw: None,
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
                    Opcode::ChatBotCommands => {
                        let _req: ChatBotCommandsRequest = pkt.decode_msgpack().unwrap();
                        let resp = ChatBotCommandsResponse {
                            commands: vec![BotCommand {
                                name: "start".into(),
                                description: Some("Start bot".into()),
                            }],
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
                    Opcode::BotInfo => {
                        let _req: BotInfoRequest = pkt.decode_msgpack().unwrap();
                        let resp = BotInfoResponse {
                            commands: None,
                            description: Some("Synthetic bot".into()),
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
        }
    });

    let mut rec = SessionRecord::new_random(1_700_000_000_180);
    rec.login_token = Some("tok_180".into());
    let store = MemoryStore::default();
    store.save(&rec).unwrap();
    let client = MaxClient::builder()
        .store(store)
        .connector(connector)
        .connect()
        .await
        .unwrap();
    let mut updates = client.subscribe();
    trigger_tx.send(()).await.unwrap();

    // CONTACT02 + CONTACT01
    let mut book = std::collections::BTreeMap::new();
    book.insert("+70000000001".into(), vec!["Alice".into()]);
    let sync_resp = client
        .contacts()
        .sync_address_book(book, false)
        .await
        .unwrap();
    assert_eq!(sync_resp.contacts_sync, 123);

    let mut got_contact = false;
    let mut got_sort = false;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    while tokio::time::Instant::now() < deadline && !(got_contact && got_sort) {
        if let Ok(Ok(ev)) = tokio::time::timeout(Duration::from_millis(400), updates.recv()).await {
            match ev {
                Update::ContactUpdated(c) if c.contact.as_ref().is_some_and(|x| x.id == 77) => {
                    got_contact = true;
                }
                Update::ContactSortUpdated => got_sort = true,
                _ => {}
            }
        }
    }
    assert!(got_contact && got_sort);
    assert!(client.cache().read().unwrap().contacts.contains_key(&77));
    assert!(client.cache().read().unwrap().contacts.contains_key(&78));

    // PREF01: hide_non_contact_bar and hide chat without deleting history.
    client.chats().set_personal_config(33, true).await.unwrap();
    client.chats().hide(33).await.unwrap();
    assert_eq!(
        client
            .cache()
            .read()
            .unwrap()
            .chats
            .get(&33)
            .and_then(|c| c.last_message.as_ref())
            .map(|m| m.id),
        Some(1)
    );

    // SUG01
    let suggested = client
        .chats()
        .suggest(Some(33), Some("work".into()), vec![10])
        .await
        .unwrap();
    assert_eq!(suggested.chats.len(), 1);

    // BOT01: reading commands never sends a callback
    let cmds = client.chats().bot_commands(33).await.unwrap();
    assert_eq!(cmds.commands[0].name, "start");
    let info = client.chats().bot_info(555).await.unwrap();
    assert_eq!(info.description.as_deref(), Some("Synthetic bot"));

    client.shutdown().await;
}
