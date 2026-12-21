use super::*;
use max_core::Clock;
use max_proto::payload::{BannerItem, BannersGetRequest, BannersGetResponse, NotifBanners};
use std::sync::atomic::AtomicI64;

struct ManualClock(AtomicI64);

impl Clock for ManualClock {
    fn now_millis(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }
}

#[tokio::test]
async fn rel_270_banners_notif_routes_and_show_time_uses_clock() {
    let ready = Arc::new(tokio::sync::Notify::new());
    let ready_srv = Arc::clone(&ready);
    let connector = MockConnector::new(move |_attempt, stream| {
        let ready = Arc::clone(&ready_srv);
        async move {
            let (mut reader, mut writer) = split_server(stream);
            perform_mock_handshake(&mut reader, &mut writer).await;
            ready.notified().await;

            writer
                .send_packet(
                    &Packet::from_msgpack(
                        PacketCmd::RequestOrNotif,
                        0,
                        Opcode::NotifBanners,
                        &NotifBanners {
                            show_time: 10_000,
                            update_time: 9_000,
                            banners: vec![BannerItem {
                                id: Some("banner-1".into()),
                                banner_type: Some("UNKNOWN_PROMO".into()),
                                ..Default::default()
                            }],
                        },
                    )
                    .unwrap(),
                )
                .await
                .unwrap();

            while let Ok(pkt) = reader.recv_packet().await {
                if pkt.opcode_enum() == Opcode::BannersGet {
                    let req: BannersGetRequest = pkt.decode_msgpack().unwrap();
                    assert_eq!(req.banners_sync, Some(9_000));
                    let resp = BannersGetResponse {
                        show_time: 10_000,
                        update_time: 12_000,
                        banners: vec![],
                    };
                    writer
                        .send_packet(
                            &Packet::from_msgpack(
                                PacketCmd::ResponseOk,
                                pkt.seq,
                                Opcode::BannersGet,
                                &resp,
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

    let mut rx = client.subscribe();
    ready.notify_one();
    let notif = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            match rx.recv().await.unwrap() {
                Update::BannersUpdated(b) => return b,
                _ => continue,
            }
        }
    })
    .await
    .expect("expected Update::BannersUpdated");
    assert_eq!(notif.update_time, 9_000);
    assert_eq!(notif.banners.len(), 1);
    assert_eq!(
        notif.banners[0].banner_type.as_deref(),
        Some("UNKNOWN_PROMO")
    );

    // Request next page using cursor from successfully applied notification.
    let resp: BannersGetResponse = client
        .raw_rpc(
            Opcode::BannersGet,
            &BannersGetRequest {
                banners_sync: Some(notif.update_time),
            },
        )
        .await
        .unwrap();
    assert_eq!(resp.update_time, 12_000);

    // Deterministic Clock check (no real sleep).
    let clock = ManualClock(AtomicI64::new(9_999));
    assert!(!resp.is_due(clock.now_millis()));
    clock.0.store(10_000, Ordering::SeqCst);
    assert!(resp.is_due(clock.now_millis()));

    client.shutdown().await;
}
