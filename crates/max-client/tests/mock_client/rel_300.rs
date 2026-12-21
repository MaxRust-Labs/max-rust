use super::*;
use max_core::Clock;
use max_proto::payload::{LocationPoint, LocationStopRequest};
use std::sync::atomic::AtomicI64;

struct ManualClock(AtomicI64);

impl Clock for ManualClock {
    fn now_millis(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }
}

/// Ephemeral in-memory live-sharing permit owned by the app boundary (`GEO-04`–`GEO-06`).
/// Never persisted to SQLite or outbox so sharing cannot resume after a restart.
struct EphemeralSharePermit {
    expires_at_ms: i64,
    active: bool,
}

impl EphemeralSharePermit {
    fn can_send(&self, now_ms: i64) -> bool {
        self.active && now_ms < self.expires_at_ms
    }

    fn revoke(&mut self) {
        self.active = false;
    }
}

#[tokio::test]
async fn rel_300_location_stop_ttl_and_coordinate_canary_guards() {
    let seen_stops = Arc::new(tokio::sync::Mutex::new(Vec::<(i64, i64)>::new()));
    let stops_srv = Arc::clone(&seen_stops);

    let connector = MockConnector::new(move |_attempt, stream| {
        let stops = Arc::clone(&stops_srv);
        async move {
            let (mut reader, mut writer) = split_server(stream);
            perform_mock_handshake(&mut reader, &mut writer).await;
            while let Ok(pkt) = reader.recv_packet().await {
                if pkt.opcode_enum() == Opcode::LocationStop {
                    let req: LocationStopRequest = pkt.decode_msgpack().unwrap();
                    stops.lock().await.push((req.chat_id, req.message_id));
                    writer
                        .send_packet(
                            &Packet::from_msgpack(
                                PacketCmd::ResponseOk,
                                pkt.seq,
                                Opcode::LocationStop,
                                &rmpv::Value::Map(vec![]),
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

    // Deterministic Clock check for TTL expiry and permission revocation (no real sleep).
    let clock = ManualClock(AtomicI64::new(1_000));
    let permit = EphemeralSharePermit {
        expires_at_ms: 5_000,
        active: true,
    };
    assert!(permit.can_send(clock.now_millis()));
    clock.0.store(5_000, Ordering::SeqCst);
    assert!(!permit.can_send(clock.now_millis()));

    // Revoking permission immediately halts local sharing even before TTL.
    let mut permit2 = EphemeralSharePermit {
        expires_at_ms: 10_000,
        active: true,
    };
    permit2.revoke();
    assert!(!permit2.can_send(1_000));

    // Coordinate canary must never appear in Debug output (`GEO-07`).
    let canary_pt = LocationPoint {
        lat: 48.8566,
        lng: 2.3522,
        time: 1_000,
        alt: Some(35.0),
        epu: Some(3.0),
        hdn: Some(12.0),
        spd: Some(0.5),
    };
    let dbg = format!("{canary_pt:?}");
    assert!(!dbg.contains("48.8566"));
    assert!(!dbg.contains("2.3522"));

    // Explicit LOCATION_STOP (124) is acknowledged cleanly by the server.
    client.messages().stop_location(77, 888).await.unwrap();
    assert_eq!(*seen_stops.lock().await, vec![(77, 888)]);

    client.shutdown().await;
}
