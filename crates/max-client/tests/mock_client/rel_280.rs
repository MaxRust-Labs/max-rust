use super::*;
use max_proto::payload::{AccountSettingsPatch, ConfigUpdateRequest, NotifConfig};
use std::collections::BTreeMap;

#[tokio::test]
async fn rel_280_config_push_routing_isolation_and_secret_canary() {
    let config_writes = Arc::new(AtomicUsize::new(0));
    let cw_srv = Arc::clone(&config_writes);
    let ready = Arc::new(tokio::sync::Notify::new());
    let ready_srv = Arc::clone(&ready);

    let connector = MockConnector::new(move |_attempt, stream| {
        let cw = Arc::clone(&cw_srv);
        let ready = Arc::clone(&ready_srv);
        async move {
            let (mut reader, mut writer) = split_server(stream);
            perform_mock_handshake(&mut reader, &mut writer).await;
            ready.notified().await;

            let mut user = BTreeMap::new();
            user.insert("SAFE_MODE".into(), rmpv::Value::Boolean(false));
            user.insert(
                "SECRET_CANARY".into(),
                rmpv::Value::String("TOKEN_999".into()),
            );
            writer
                .send_packet(
                    &Packet::from_msgpack(
                        PacketCmd::RequestOrNotif,
                        0,
                        Opcode::NotifConfig,
                        &NotifConfig {
                            config: Some(AccountSettingsPatch {
                                hash: Some("HASH_CANARY".into()),
                                user: Some(user),
                                chats: None,
                            }),
                        },
                    )
                    .unwrap(),
                )
                .await
                .unwrap();

            while let Ok(pkt) = reader.recv_packet().await {
                if pkt.opcode_enum() == Opcode::Config {
                    cw.fetch_add(1, Ordering::SeqCst);
                    let _req: ConfigUpdateRequest = pkt.decode_msgpack().unwrap();
                    writer
                        .send_packet(
                            &Packet::from_msgpack(
                                PacketCmd::ResponseOk,
                                pkt.seq,
                                Opcode::Config,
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

    // Normal connect must NOT issue any unsolicited CONFIG (22) write.
    assert_eq!(config_writes.load(Ordering::SeqCst), 0);

    let mut rx = client.subscribe();
    ready.notify_one();

    let notif = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            match rx.recv().await.unwrap() {
                Update::ConfigUpdated(cfg) => return cfg,
                _ => continue,
            }
        }
    })
    .await
    .expect("expected Update::ConfigUpdated");

    // Canary check: Debug output must NOT leak secret values or hashes.
    let dbg = format!("{notif:?}");
    assert!(!dbg.contains("TOKEN_999"));
    assert!(!dbg.contains("HASH_CANARY"));

    // Partial merge preserves omitted fields while applying explicit false.
    let mut local = BTreeMap::new();
    local.insert("VIBR".into(), rmpv::Value::Boolean(true));
    local.insert("SAFE_MODE".into(), rmpv::Value::Boolean(true));
    notif.config.as_ref().unwrap().merge_into(&mut local);
    assert_eq!(local.get("VIBR"), Some(&rmpv::Value::Boolean(true)));
    assert_eq!(local.get("SAFE_MODE"), Some(&rmpv::Value::Boolean(false)));

    client.shutdown().await;
}
