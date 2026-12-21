use super::*;
use max_proto::payload::{
    ChatLivestreamInfoRequest, ChatLivestreamInfoResponse, LiveStreamInfo,
    LIVESTREAM_INFO_BATCH_SIZE,
};
use std::collections::BTreeMap;

#[tokio::test]
async fn rel_260_livestream_info_batches_empty_skips_and_monotonic_merge() {
    let seen_chunks = Arc::new(tokio::sync::Mutex::new(Vec::<usize>::new()));
    let seen_srv = Arc::clone(&seen_chunks);

    let connector = MockConnector::new(move |_attempt, stream| {
        let seen = Arc::clone(&seen_srv);
        async move {
            let (mut reader, mut writer) = split_server(stream);
            perform_mock_handshake(&mut reader, &mut writer).await;
            while let Ok(pkt) = reader.recv_packet().await {
                if pkt.opcode_enum() != Opcode::ChatLivestreamInfo {
                    continue;
                }
                let req: ChatLivestreamInfoRequest = pkt.decode_msgpack().unwrap();
                seen.lock().await.push(req.chat_ids.len());
                let live_streams = req
                    .chat_ids
                    .into_iter()
                    .map(|chat_id| LiveStreamInfo {
                        chat_id,
                        update_time: 1_000 + chat_id,
                        ..Default::default()
                    })
                    .collect();
                writer
                    .send_packet(
                        &Packet::from_msgpack(
                            PacketCmd::ResponseOk,
                            pkt.seq,
                            Opcode::ChatLivestreamInfo,
                            &ChatLivestreamInfoResponse { live_streams },
                        )
                        .unwrap(),
                    )
                    .await
                    .unwrap();
            }
        }
    });

    let client = MaxClient::builder()
        .store(logged_in_store())
        .connector(connector)
        .connect()
        .await
        .unwrap();

    // Empty input does not hit the network.
    assert!(client
        .chats()
        .livestream_info(vec![])
        .await
        .unwrap()
        .live_streams
        .is_empty());
    assert!(seen_chunks.lock().await.is_empty());

    // 45 unique IDs split cleanly into [40, 5].
    let mut ids: Vec<i64> = (1..=45).collect();
    ids.push(1);
    ids.push(45);
    let resp = client.chats().livestream_info(ids).await.unwrap();
    assert_eq!(resp.live_streams.len(), 45);
    let chunks = seen_chunks.lock().await.clone();
    assert_eq!(chunks, vec![LIVESTREAM_INFO_BATCH_SIZE, 5]);

    // Monotonic merge ignores older updateTime after newer response.
    let mut state = BTreeMap::new();
    resp.merge_monotonic(&mut state);
    assert_eq!(state.get(&10).unwrap().update_time, 1_010);
    ChatLivestreamInfoResponse {
        live_streams: vec![LiveStreamInfo {
            chat_id: 10,
            update_time: 900,
            ..Default::default()
        }],
    }
    .merge_monotonic(&mut state);
    assert_eq!(state.get(&10).unwrap().update_time, 1_010);

    // Restart / newer update advances monotonically.
    ChatLivestreamInfoResponse {
        live_streams: vec![LiveStreamInfo {
            chat_id: 10,
            update_time: 2_000,
            ..Default::default()
        }],
    }
    .merge_monotonic(&mut state);
    assert_eq!(state.get(&10).unwrap().update_time, 2_000);

    client.shutdown().await;
}
