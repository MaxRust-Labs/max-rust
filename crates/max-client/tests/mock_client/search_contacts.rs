use super::*;
use max_proto::payload::*;

fn server(reply: impl Fn(&Packet) -> Packet + Send + Sync + 'static) -> MockConnector {
    let reply = Arc::new(reply);
    MockConnector::new(move |_, stream| {
        let reply = reply.clone();
        async move {
            let (mut r, mut w) = split_server(stream);
            perform_mock_handshake(&mut r, &mut w).await;
            while let Ok(req) = r.recv_packet().await {
                w.send_packet(&reply(&req)).await.unwrap();
            }
        }
    })
}

fn ok(req: &Packet, body: impl serde::Serialize) -> Packet {
    Packet::from_msgpack(PacketCmd::ResponseOk, req.seq, req.opcode_enum(), &body).unwrap()
}

async fn connect(connector: MockConnector) -> MaxClient {
    MaxClient::builder()
        .store(logged_in_store())
        .connector(connector)
        .auto_reconnect(false)
        .connect()
        .await
        .unwrap()
}

fn hit(id: i64) -> SearchMessageResult {
    SearchMessageResult {
        chat_id: 7,
        message: Message {
            id,
            time: 100,
            sender: 23,
            text: "Привет, мир 🌍".into(),
            ..Default::default()
        },
        ..Default::default()
    }
}

#[tokio::test]
async fn s01_search_keeps_per_endpoint_markers() {
    let client = connect(server(|p| match p.opcode_enum() {
        Opcode::MsgSearch => {
            let q: MsgSearchRequest = p.decode_msgpack().unwrap();
            assert_eq!((q.chat_id, q.query.as_str(), q.count), (7, "привет", 2));
            let (ids, marker) = match q.marker {
                None => ([12, 11], Some(99)),
                Some(99) => ([11, 10], Some(99)),
                _ => panic!("unexpected cursor"),
            };
            ok(
                p,
                MsgSearchResponse {
                    result: ids.map(hit).into(),
                    total: 3,
                    marker,
                },
            )
        }
        Opcode::ChatSearch => {
            let q: ChatSearchRequest = p.decode_msgpack().unwrap();
            assert_eq!(q.marker.as_deref(), Some("0007/x"));
            ok(
                p,
                ChatSearchResponse {
                    marker: Some("next/x".into()),
                    ..Default::default()
                },
            )
        }
        Opcode::PublicSearch => {
            let q: PublicSearchRequest = p.decode_msgpack().unwrap();
            assert_eq!(q.marker, Some(123));
            ok(p, PublicSearchResponse::default())
        }
        _ => panic!("unexpected opcode"),
    }))
    .await;
    let mut ids = std::collections::BTreeSet::new();
    let mut marker = None;
    for _ in 0..2 {
        let page = client
            .messages()
            .search(7, "привет", 2, marker)
            .await
            .unwrap();
        ids.extend(page.result.iter().map(|h| (h.chat_id, h.message.id)));
        if page.marker == marker {
            break;
        }
        marker = page.marker;
    }
    assert_eq!(
        ids.into_iter().collect::<Vec<_>>(),
        [(7, 10), (7, 11), (7, 12)]
    );
    assert_eq!(
        client
            .chats()
            .search("привет", 2, Some("0007/x".into()))
            .await
            .unwrap()
            .marker
            .as_deref(),
        Some("next/x")
    );
    assert!(client
        .chats()
        .search_public_section("привет", Default::default(), false, Some(123))
        .await
        .unwrap()
        .result
        .is_empty());
    client.shutdown().await;
}

#[cfg(feature = "sqlite")]
#[tokio::test]
async fn s01_partial_index_and_equal_time_cutoff() {
    use max_client::{CachedMessage, SqliteStore};
    let db = SqliteStore::open_in_memory().await.unwrap();
    for (chat, id) in [(7, 10), (7, 12), (8, 13)] {
        db.upsert_message(chat, &CachedMessage::sent(hit(id).message))
            .await
            .unwrap();
    }
    for (q, n) in [("()*:^-\"", 5), ("привет", 0), ("🌍", 5)] {
        assert!(db.search_messages_fts(q, None, n).await.unwrap().is_empty());
    }
    let search = |chat, n| db.search_messages_fts("Прив*", chat, n);
    let ids = |rows: Vec<max_client::FtsSearchHit>| {
        rows.into_iter().map(|r| r.message_id).collect::<Vec<_>>()
    };
    assert_eq!(ids(search(Some(7), 10).await.unwrap()), [12, 10]);
    db.upsert_message(7, &CachedMessage::sent(hit(11).message))
        .await
        .unwrap();
    assert_eq!(ids(search(Some(7), 2).await.unwrap()), [12, 11]);
    assert_eq!(ids(search(None, 4).await.unwrap()), [13, 12, 11, 10]);
    db.mark_messages_deleted_remotely(7, &[11], 123)
        .await
        .unwrap();
    assert_eq!(
        search(Some(7), 3).await.unwrap()[1].deleted_remotely_at,
        Some(123)
    );
    db.delete_messages(7, &[12]).await.unwrap();
    assert_eq!(ids(search(Some(7), 3).await.unwrap()), [11, 10]);
}
