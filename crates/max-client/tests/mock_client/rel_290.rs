use super::*;
use max_proto::payload::{LocationPoint, NotifLocation, NotifLocationRequest};

#[tokio::test]
async fn rel_290_location_events_route_without_auto_reply_and_redact_coords() {
    let outbound_location_packets = Arc::new(AtomicUsize::new(0));
    let out_srv = Arc::clone(&outbound_location_packets);
    let ready = Arc::new(tokio::sync::Notify::new());
    let ready_srv = Arc::clone(&ready);

    let connector = MockConnector::new(move |_attempt, stream| {
        let out = Arc::clone(&out_srv);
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
                        Opcode::NotifLocation,
                        &NotifLocation {
                            user_id: 77,
                            device_id: Some("dev-42".into()),
                            location: Some(LocationPoint {
                                lat: 59.9343,
                                lng: 30.3351,
                                time: 1_700_000_000_000,
                                alt: Some(12.0),
                                epu: Some(4.0),
                                hdn: Some(180.0),
                                spd: Some(0.0),
                            }),
                        },
                    )
                    .unwrap(),
                )
                .await
                .unwrap();

            writer
                .send_packet(
                    &Packet::from_msgpack(
                        PacketCmd::RequestOrNotif,
                        0,
                        Opcode::NotifLocationRequest,
                        &NotifLocationRequest::default(),
                    )
                    .unwrap(),
                )
                .await
                .unwrap();

            while let Ok(pkt) = reader.recv_packet().await {
                if matches!(
                    pkt.opcode_enum(),
                    Opcode::LocationSend | Opcode::LocationRequest | Opcode::LocationStop
                ) {
                    out.fetch_add(1, Ordering::SeqCst);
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

    let mut got_loc = false;
    let mut got_req = false;
    tokio::time::timeout(Duration::from_secs(3), async {
        while !(got_loc && got_req) {
            match rx.recv().await.unwrap() {
                Update::LocationUpdated(loc) => {
                    assert_eq!(loc.user_id, 77);
                    assert!(loc.location.as_ref().unwrap().is_valid());
                    let dbg = format!("{loc:?}");
                    assert!(!dbg.contains("59.9343"));
                    assert!(!dbg.contains("30.3351"));
                    got_loc = true;
                }
                Update::LocationRequested(_) => {
                    got_req = true;
                }
                _ => {}
            }
        }
    })
    .await
    .expect("expected LocationUpdated and LocationRequested");

    // Receiving NOTIF_LOCATION_REQUEST (148) must NEVER send coordinates automatically.
    assert_eq!(outbound_location_packets.load(Ordering::SeqCst), 0);

    client.shutdown().await;
}
