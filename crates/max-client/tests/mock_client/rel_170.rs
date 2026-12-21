use super::*;
use max_proto::payload::{
    AssetsAddRequest, AssetsListModifyRequest, AssetsModifyResponse, AssetsMoveRequest,
    AssetsRemoveRequest, AssetsSyncRequest, AssetsSyncResponse, NotifAssetsUpdate,
    StoriesEditRequest, StoriesGetDetailedStatsRequest, StoriesGetDetailedStatsResponse,
    StoriesGetStatsRequest, StoriesGetStatsResponse, StoriesHistoryRequest, StoriesListResponse,
    StoryStats,
};

#[tokio::test]
async fn rel_170_stories_stats_settings_history_and_assets_sync() {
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
                            token: Some("tok_170".into()),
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
                    Opcode::StoriesGetStats => {
                        let req: StoriesGetStatsRequest = pkt.decode_msgpack().unwrap();
                        if req.story_ids == [999] {
                            let err = TamError {
                                error: "story.denied".into(),
                                message: Some("forbidden".into()),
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
                            let mut stats = std::collections::BTreeMap::new();
                            stats.insert(
                                "10".into(),
                                StoryStats {
                                    views: 42,
                                    reactions: 3,
                                    ..Default::default()
                                },
                            );
                            let resp = StoriesGetStatsResponse { stats };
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
                    Opcode::StoriesGetDetailedStats => {
                        let req: StoriesGetDetailedStatsRequest = pkt.decode_msgpack().unwrap();
                        assert_eq!(req.filter, 1);
                        let resp = StoriesGetDetailedStatsResponse {
                            stats: Some(StoryStats {
                                views: 42,
                                ..Default::default()
                            }),
                            marker: Some(500),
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
                    Opcode::StoriesHistoryGetByOwnerId => {
                        let req: StoriesHistoryRequest = pkt.decode_msgpack().unwrap();
                        assert_eq!(req.count, 30);
                        let resp = StoriesListResponse::default();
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
                    Opcode::StoriesEdit => {
                        let req: StoriesEditRequest = pkt.decode_msgpack().unwrap();
                        assert_eq!(req.blacklist_ids, Some(vec![]));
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
                    Opcode::AssetsSync => {
                        let _req: AssetsSyncRequest = pkt.decode_msgpack().unwrap();
                        if trigger_rx.lock().await.try_recv().is_ok() {
                            let notif = NotifAssetsUpdate {
                                id: 55,
                                ids: vec![55, 56],
                                asset_type: Some("STICKER_SET".into()),
                                update_type: Some("ADD".into()),
                                sync: 900,
                                ..Default::default()
                            };
                            writer
                                .send_packet(
                                    &Packet::from_msgpack(
                                        PacketCmd::RequestOrNotif,
                                        0,
                                        Opcode::NotifAssetsUpdate,
                                        &notif,
                                    )
                                    .unwrap(),
                                )
                                .await
                                .unwrap();
                        }
                        let resp = AssetsSyncResponse {
                            sync: 900,
                            ids: vec![55, 56],
                            assets: None,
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
                    Opcode::AssetsAdd => {
                        let _req: AssetsAddRequest = pkt.decode_msgpack().unwrap();
                        let resp = AssetsModifyResponse {
                            success: true,
                            sync: 901,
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
                    Opcode::AssetsRemove => {
                        let _req: AssetsRemoveRequest = pkt.decode_msgpack().unwrap();
                        let resp = AssetsModifyResponse {
                            success: true,
                            sync: 902,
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
                    Opcode::AssetsMove => {
                        let _req: AssetsMoveRequest = pkt.decode_msgpack().unwrap();
                        let resp = AssetsModifyResponse {
                            success: true,
                            sync: 903,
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
                    Opcode::AssetsListModify => {
                        let _req: AssetsListModifyRequest = pkt.decode_msgpack().unwrap();
                        let resp = AssetsModifyResponse {
                            success: true,
                            sync: 904,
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

    let mut rec = SessionRecord::new_random(1_700_000_000_170);
    rec.login_token = Some("tok_170".into());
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

    // ST01: summary & detailed stats + access denied
    let summary = client.stories().get_stats(vec![10]).await.unwrap();
    assert_eq!(summary.stats["10"].views, 42);
    assert!(matches!(
        client.stories().get_stats(vec![999]).await,
        Err(ClientError::Api(_))
    ));
    let detailed = client
        .stories()
        .get_detailed_stats(10, 1, None)
        .await
        .unwrap();
    assert_eq!(detailed.marker, Some(500));

    // ST02: publishing history defaults count to 30
    let hist = client.stories().history(0, None).await.unwrap();
    assert!(hist.stories.is_empty());

    // ST03: edit settings distinguishes Some(vec![]) from None
    client
        .stories()
        .edit_settings(10, 2, Some(vec![]))
        .await
        .unwrap();

    // SET01: sync + NOTIF_ASSETS_UPDATE
    assert!(matches!(
        client.stickers().sync(vec![]).await,
        Err(ClientError::InvalidArgument(_))
    ));
    let synced = client.stickers().sync(vec![0]).await.unwrap();
    assert_eq!(synced.sync, 900);
    let mut got_assets_notif = false;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    while tokio::time::Instant::now() < deadline && !got_assets_notif {
        if let Ok(Ok(Update::AssetsUpdated(n))) =
            tokio::time::timeout(Duration::from_millis(400), updates.recv()).await
        {
            if n.sync == 900 && n.ids == vec![55, 56] {
                got_assets_notif = true;
            }
        }
    }
    assert!(got_assets_notif);

    // SET02: add, remove, move, list modify
    assert_eq!(
        client
            .stickers()
            .add_asset("STICKER_SET", 55)
            .await
            .unwrap()
            .sync,
        901
    );
    assert_eq!(
        client
            .stickers()
            .remove_assets("STICKER_SET", vec![55])
            .await
            .unwrap()
            .sync,
        902
    );
    assert!(matches!(
        client
            .stickers()
            .move_asset("STICKER_SET", 55, None, None)
            .await,
        Err(ClientError::InvalidArgument(_))
    ));
    assert_eq!(
        client
            .stickers()
            .move_asset("STICKER_SET", 55, None, Some(0))
            .await
            .unwrap()
            .sync,
        903
    );
    assert_eq!(
        client
            .stickers()
            .modify_asset_list("STICKER_SET", vec![56, 55], Some(903))
            .await
            .unwrap()
            .sync,
        904
    );

    client.shutdown().await;
}
