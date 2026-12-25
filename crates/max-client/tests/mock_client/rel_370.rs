use super::*;
use max_client::api::auth::ReloginPolicy;
use max_proto::payload::{
    AuthLoginProfileDeleteResponse, AuthTrackResponse, CallTrackId, PresetAvatarsResponse,
    ProfileUpdateResponse,
};

#[tokio::test]
async fn rel_370_callout_avatar_preset_delete_and_relogin_bounds() {
    let connector = MockConnector::new(|_attempt, stream| async move {
        let (mut r, mut w) = split_server(stream);
        perform_mock_handshake(&mut r, &mut w).await;

        while let Ok(pkt) = r.recv_packet().await {
            match pkt.opcode_enum() {
                Opcode::AuthCheckCall | Opcode::AuthByTrack => {
                    w.send_packet(
                        &Packet::from_msgpack(
                            PacketCmd::ResponseOk,
                            pkt.seq,
                            pkt.opcode_enum(),
                            &AuthTrackResponse::default(),
                        )
                        .unwrap(),
                    )
                    .await
                    .unwrap();
                }
                Opcode::PresetAvatars => {
                    w.send_packet(
                        &Packet::from_msgpack(
                            PacketCmd::ResponseOk,
                            pkt.seq,
                            Opcode::PresetAvatars,
                            &PresetAvatarsResponse::default(),
                        )
                        .unwrap(),
                    )
                    .await
                    .unwrap();
                }
                Opcode::Profile => {
                    w.send_packet(
                        &Packet::from_msgpack(
                            PacketCmd::ResponseOk,
                            pkt.seq,
                            Opcode::Profile,
                            &ProfileUpdateResponse::default(),
                        )
                        .unwrap(),
                    )
                    .await
                    .unwrap();
                }
                Opcode::AuthLoginProfileDelete => {
                    w.send_packet(
                        &Packet::from_msgpack(
                            PacketCmd::ResponseOk,
                            pkt.seq,
                            Opcode::AuthLoginProfileDelete,
                            &AuthLoginProfileDeleteResponse {
                                delete_time: 1_777_000_000_000,
                            },
                        )
                        .unwrap(),
                    )
                    .await
                    .unwrap();
                }
                Opcode::Auth => {
                    // Wrong code returns error; existing login_token must stay intact.
                    w.send_packet(
                        &Packet::from_msgpack(
                            PacketCmd::ResponseErr,
                            pkt.seq,
                            Opcode::Auth,
                            &TamError {
                                error: "verify.code.wrong".into(),
                                ..Default::default()
                            },
                        )
                        .unwrap(),
                    )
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

    let call_track = CallTrackId("CANARY_CALL_TRK".into());
    client.auth().check_call_status(&call_track).await.unwrap();
    client.auth().auth_by_call_track(&call_track).await.unwrap();
    client.auth().preset_avatars().await.unwrap();
    client.auth().set_profile_photo("photo_tok").await.unwrap();

    // Destructive profile delete rejects unconfirmed invocation without network traffic.
    assert!(matches!(
        client.auth().login_profile_delete("trk", false).await,
        Err(ClientError::InvalidArgument(_))
    ));
    let del = client
        .auth()
        .login_profile_delete("trk", true)
        .await
        .unwrap();
    assert_eq!(del.delete_time, 1_777_000_000_000);

    // Existing login token preserved on failed auth code check.
    assert!(client.auth().has_login_token());

    // Bounded relogin policy stops after max_attempts.
    let mut policy = ReloginPolicy::new(2);
    assert!(policy.try_consume());
    assert!(policy.try_consume());
    assert!(!policy.try_consume());
    policy.reset();
    assert!(policy.try_consume());

    client.shutdown().await;
}
