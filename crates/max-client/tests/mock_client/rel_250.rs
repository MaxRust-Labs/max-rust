use super::*;
use max_proto::payload::{
    EntityOrgInfoRequest, EntityOrgInfoResponse, OrgInfoRequest, OrgInfoResponse, OrganizationId,
    OrganizationInfo,
};

#[tokio::test]
async fn rel_250_org_info_dedups_distinguishes_absent_vs_denied_and_isolates_accounts() {
    let make_client = |org_name: &'static str| {
        let connector = MockConnector::new(move |_attempt, stream| async move {
            let (mut reader, mut writer) = split_server(stream);
            perform_mock_handshake(&mut reader, &mut writer).await;
            while let Ok(pkt) = reader.recv_packet().await {
                match pkt.opcode_enum() {
                    Opcode::OrgInfo => {
                        let req: OrgInfoRequest = pkt.decode_msgpack().unwrap();
                        assert_eq!(
                            req.organization_ids,
                            vec![OrganizationId(10), OrganizationId(20)]
                        );
                        let resp = OrgInfoResponse {
                            organizations: vec![OrganizationInfo {
                                id: 10,
                                name: Some(org_name.into()),
                                ..Default::default()
                            }],
                        };
                        writer
                            .send_packet(
                                &Packet::from_msgpack(
                                    PacketCmd::ResponseOk,
                                    pkt.seq,
                                    Opcode::OrgInfo,
                                    &resp,
                                )
                                .unwrap(),
                            )
                            .await
                            .unwrap();
                    }
                    Opcode::EntityOrgInfo => {
                        let req: EntityOrgInfoRequest = pkt.decode_msgpack().unwrap();
                        assert_eq!(req.entity_id.chat_id.entity_type, 2);
                        match req.entity_id.chat_id.primary_id {
                            // Linked chat
                            100 => {
                                let resp = EntityOrgInfoResponse {
                                    organization_id: Some(10),
                                    organization: Some(OrganizationInfo {
                                        id: 10,
                                        name: Some(org_name.into()),
                                        ..Default::default()
                                    }),
                                    ..Default::default()
                                };
                                writer
                                    .send_packet(
                                        &Packet::from_msgpack(
                                            PacketCmd::ResponseOk,
                                            pkt.seq,
                                            Opcode::EntityOrgInfo,
                                            &resp,
                                        )
                                        .unwrap(),
                                    )
                                    .await
                                    .unwrap();
                            }
                            // No link
                            200 => {
                                writer
                                    .send_packet(
                                        &Packet::from_msgpack(
                                            PacketCmd::ResponseOk,
                                            pkt.seq,
                                            Opcode::EntityOrgInfo,
                                            &EntityOrgInfoResponse::default(),
                                        )
                                        .unwrap(),
                                    )
                                    .await
                                    .unwrap();
                            }
                            // Access denied
                            _ => {
                                writer
                                    .send_packet(
                                        &Packet::from_msgpack(
                                            PacketCmd::ResponseErr,
                                            pkt.seq,
                                            Opcode::EntityOrgInfo,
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
                        }
                    }
                    _ => {}
                }
            }
        });
        MaxClient::builder()
            .store(logged_in_store())
            .connector(connector)
            .connect()
    };

    let client_a = make_client("OrgA").await.unwrap();
    let client_b = make_client("OrgB").await.unwrap();

    // Empty input skips network cleanly.
    assert!(client_a
        .chats()
        .org_info(vec![])
        .await
        .unwrap()
        .organizations
        .is_empty());

    // Dedup + partial response + strict isolation across accounts A and B with same IDs.
    let res_a = client_a
        .chats()
        .org_info(vec![
            OrganizationId(20),
            OrganizationId(10),
            OrganizationId(10),
        ])
        .await
        .unwrap();
    let res_b = client_b
        .chats()
        .org_info(vec![
            OrganizationId(20),
            OrganizationId(10),
            OrganizationId(10),
        ])
        .await
        .unwrap();
    assert_eq!(res_a.organizations[0].name.as_deref(), Some("OrgA"));
    assert_eq!(res_b.organizations[0].name.as_deref(), Some("OrgB"));

    // Linked vs absent link vs access denied.
    let linked = client_a.chats().entity_org_info(100).await.unwrap();
    assert_eq!(linked.organization_id, Some(10));
    let absent = client_a.chats().entity_org_info(200).await.unwrap();
    assert!(absent.organization.is_none());
    assert_eq!(absent.organization_id, None);
    let denied = client_a.chats().entity_org_info(300).await;
    assert!(matches!(denied, Err(ClientError::Api { .. })));

    client_a.shutdown().await;
    client_b.shutdown().await;
}
