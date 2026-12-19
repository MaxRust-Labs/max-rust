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

fn denied(p: &Packet) -> Packet {
    Packet::from_msgpack(
        PacketCmd::ResponseErr,
        p.seq,
        p.opcode_enum(),
        &TamError {
            error: "contact.denied".into(),
            ..Default::default()
        },
    )
    .unwrap()
}

fn contact(id: i64, name: &str) -> Contact {
    Contact {
        id,
        names: vec![ContactName {
            first_name: Some(name.into()),
            ..Default::default()
        }],
        ..Default::default()
    }
}

#[tokio::test]
async fn s02_batch_boundaries_and_retry_after_second_batch_fails() {
    let calls = Arc::new(AtomicUsize::new(0));
    let observed = calls.clone();
    let client = connect(server(move |p| {
        let q: ContactInfoRequest = p.decode_msgpack().unwrap();
        assert!((1..=50).contains(&q.contact_ids.len()));
        observed.fetch_add(1, Ordering::SeqCst);
        if q.contact_ids[0] == 1050 && observed.load(Ordering::SeqCst) == 2 {
            return denied(p);
        }
        ok(
            p,
            ContactInfoResponse {
                contacts: q
                    .contact_ids
                    .into_iter()
                    .map(|id| contact(id, "Batch"))
                    .collect(),
            },
        )
    }))
    .await;
    for (n, expected) in [(0, 0), (49, 1), (50, 1), (51, 2), (101, 3)] {
        let ids: Vec<_> = (100..100 + n).collect();
        let got = client.contacts().get(&ids).await.unwrap();
        assert_eq!(got.iter().map(|c| c.id).collect::<Vec<_>>(), ids);
        assert_eq!(calls.swap(0, Ordering::SeqCst), expected);
    }
    {
        let mut cache = client.cache().write().unwrap();
        cache.pending_contact_ids = (1000..1101).collect();
        cache.requested_contacts.extend(1000..1101);
    }
    assert!(client
        .contacts()
        .resolve_missing_from_cache()
        .await
        .is_err());
    let resolved = client
        .contacts()
        .resolve_missing_from_cache()
        .await
        .unwrap();
    assert_eq!(
        resolved.iter().map(|c| c.id).collect::<Vec<_>>(),
        (1050..1101).collect::<Vec<_>>()
    );
    assert_eq!(calls.load(Ordering::SeqCst), 4);
    assert!(client
        .contacts()
        .resolve_missing_from_cache()
        .await
        .unwrap()
        .is_empty());
    client.shutdown().await;
}

fn mutations(p: &Packet) -> Packet {
    match p.opcode_enum() {
        Opcode::Login2 => ok(
            p,
            ContactsSyncResponse {
                contacts: vec![contact(42, "Sync")],
                ..Default::default()
            },
        ),
        Opcode::ContactInfoByPhone => ok(
            p,
            ContactInfoByPhoneResponse {
                contact: Some(contact(42, "Phone")),
            },
        ),
        Opcode::ContactUpdate => {
            let req: ContactUpdateRequest = p.decode_msgpack().unwrap();
            match req.contact_id {
                43 => denied(p),
                44 => ok(p, ContactUpdateResponse::default()),
                id => ok(
                    p,
                    ContactUpdateResponse {
                        contact: Some(contact(id, &req.action)),
                    },
                ),
            }
        }
        _ => panic!("unexpected opcode"),
    }
}

#[tokio::test]
async fn s02_remove_uses_server_contact_without_losing_dialog() {
    let client = connect(server(mutations)).await;
    let api = client.contacts();
    client.cache().write().unwrap().upsert_chat(Chat {
        id: 700,
        chat_type: "DIALOG".into(),
        participants: [(10, 0), (42, 0)].into(),
        ..Default::default()
    });
    for _ in 0..2 {
        api.sync(0).await.unwrap();
    }
    assert_eq!(
        client.cache().read().unwrap().contacts[&42],
        contact(42, "Sync")
    );
    assert_eq!(
        api.find_by_phone("synthetic").await.unwrap(),
        Some(contact(42, "Phone"))
    );
    api.add(42, None, None).await.unwrap();
    assert_eq!(
        client.cache().read().unwrap().contacts[&42],
        contact(42, "ADD")
    );
    api.remove(42).await.unwrap();
    assert_eq!(
        client.cache().read().unwrap().contacts[&42],
        contact(42, "REMOVE")
    );
    assert!(api.remove(43).await.is_err());
    assert!(api.remove(44).await.unwrap().contact.is_none());
    assert_eq!(
        client.cache().read().unwrap().chats[&700].dialog_partner_id(10),
        Some(42)
    );
    client.shutdown().await;
}

#[test]
fn s03_presence_orders_both_sources_and_accepts_hidden_state() {
    let now = 1_700_000_000_000;
    let fresh = Presence {
        seen: now / 1000,
        status: None,
    };
    let old = Presence {
        seen: now - 600_000,
        status: None,
    };
    assert!(fresh.is_online(now + 300_000));
    assert!(!fresh.is_online(now + 300_001));
    let mut cache = max_client::ClientCache::new();
    for (user_id, a, b) in [
        (42, fresh.clone(), old.clone()),
        (43, old.clone(), fresh.clone()),
    ] {
        cache.apply_presence_map([(user_id, a)]);
        cache.apply_presence(&NotifPresence {
            user_id,
            presence: b,
        });
        cache.apply_presence_map([(user_id, old.clone())]);
        assert_eq!(cache.presence[&user_id], fresh);
        cache.apply_presence(&NotifPresence {
            user_id,
            presence: Presence::default(),
        });
        assert!(!cache.presence[&user_id].is_online(now));
    }
    cache.apply_presence_map([(0, fresh)]);
    assert!(!cache.presence.contains_key(&0));
    cache.apply_chat_history(7, None, vec![hit(11).message]);
    assert!(cache.pending_contact_ids.contains(&23));
    assert!(!cache.presence.contains_key(&23));
}

#[cfg(feature = "sqlite")]
async fn disk_client(
    connector: MockConnector,
    name: &str,
) -> (MaxClient, max_client::SqliteStore, std::path::PathBuf) {
    let path = std::env::temp_dir().join(format!(
        "rel80-{name}-{}-{}.sqlite",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let db = max_client::SqliteStore::open(&path).await.unwrap();
    let mut rec = SessionRecord::new_random(1_700_000_000_000);
    rec.login_token = Some("valid_test_token".into());
    db.save_session_async(&rec).await.unwrap();
    let client = MaxClient::builder()
        .sqlite_store(db.clone())
        .connector(connector)
        .auto_reconnect(false)
        .connect()
        .await
        .unwrap();
    (client, db, path)
}

#[cfg(feature = "sqlite")]
async fn reopen(
    client: MaxClient,
    db: max_client::SqliteStore,
    path: std::path::PathBuf,
) -> max_client::ClientCache {
    client.shutdown().await;
    drop(client);
    db.pool().close().await;
    let reopened = max_client::SqliteStore::open(&path).await.unwrap();
    let mut cache = max_client::ClientCache::new();
    reopened.hydrate_cache(&mut cache, 50).await.unwrap();
    reopened.pool().close().await;
    // SQLx can signal pool closure just before its worker releases the
    // Windows file handle. Retry only sharing violations, with a deadline.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    loop {
        match std::fs::remove_file(&path) {
            Ok(()) => break,
            Err(e)
                if cfg!(windows)
                    && e.raw_os_error() == Some(32)
                    && tokio::time::Instant::now() < deadline =>
            {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            Err(e) => panic!("temporary database cleanup failed: {e}"),
        }
    }
    cache
}

#[cfg(feature = "sqlite")]
#[tokio::test]
async fn s04_profile_persists_only_confirmed_contact() {
    let (client, db, path) = disk_client(
        server(|p| {
            let q: ProfileUpdateRequest = p.decode_msgpack().unwrap();
            match q.first_name.as_deref() {
                None => ok(p, ProfileUpdateResponse::default()),
                Some("Denied") => denied(p),
                Some(name) => {
                    assert_eq!(q.photo_token.as_deref(), Some("mock-photo"));
                    let mut c = contact(10, name);
                    c.description = q.description;
                    c.link = q.link;
                    ok(
                        p,
                        ProfileUpdateResponse {
                            profile: Some(Profile {
                                contact: c,
                                ..Default::default()
                            }),
                        },
                    )
                }
            }
        }),
        "profile",
    )
    .await;
    let api = client.sessions();
    let updated = api
        .update_profile(ProfileUpdateRequest {
            first_name: Some("New".into()),
            description: Some("bio".into()),
            link: Some("alias".into()),
            photo_token: Some("mock-photo".into()),
            ..Default::default()
        })
        .await
        .unwrap()
        .profile
        .unwrap()
        .contact;
    assert_eq!(updated.description.as_deref(), Some("bio"));
    assert_eq!(updated.link.as_deref(), Some("alias"));
    assert!(api
        .update_profile(Default::default())
        .await
        .unwrap()
        .profile
        .is_none());
    assert!(api
        .update_profile(ProfileUpdateRequest {
            first_name: Some("Denied".into()),
            ..Default::default()
        })
        .await
        .is_err());
    assert_eq!(client.cache().read().unwrap().my_name, "New");
    let cache = reopen(client, db, path).await;
    assert_eq!(cache.contacts.get(&10), Some(&updated));
}

#[cfg(feature = "sqlite")]
#[tokio::test]
async fn s05_block_unblock_and_remove_survive_reopen() {
    let (client, db, path) = disk_client(
        server(|p| {
            if p.opcode_enum() == Opcode::ContactList {
                let req: ContactListRequest = p.decode_msgpack().unwrap();
                assert_eq!(req.status, "BLOCKED");
                assert_eq!(req.count, 1);
                let contacts = match req.from {
                    None => vec![contact(42, "BLOCK")],
                    Some(1) => vec![],
                    _ => panic!("bad offset"),
                };
                return ok(p, ContactListResponse { contacts });
            }
            mutations(p)
        }),
        "block",
    )
    .await;
    let api = client.contacts();
    api.add(45, None, None).await.unwrap();
    api.remove(45).await.unwrap();
    api.block(42).await.unwrap();
    assert_eq!(
        client.cache().read().unwrap().contacts.get(&42),
        Some(&contact(42, "BLOCK"))
    );
    assert_eq!(
        api.blocked_list(None, 1).await.unwrap().contacts,
        [contact(42, "BLOCK")]
    );
    assert!(api
        .blocked_list(Some(1), 1)
        .await
        .unwrap()
        .contacts
        .is_empty());
    assert!(api.block(43).await.is_err());
    assert!(api.block(44).await.unwrap().contact.is_none());
    assert!(api.unblock(44).await.unwrap().contact.is_none());
    api.unblock(42).await.unwrap();
    assert_eq!(
        client.cache().read().unwrap().contacts[&42],
        contact(42, "UNBLOCK")
    );
    let cache = reopen(client, db, path).await;
    assert_eq!(cache.contacts[&42], contact(42, "UNBLOCK"));
    assert_eq!(cache.contacts[&45], contact(45, "REMOVE"));
    assert!(!cache.contacts.contains_key(&44));
}

#[test]
fn s06_unknown_fields_preserve_known_values_and_truncation_fails() {
    fn check<T>(opcode: Opcode, value: T)
    where
        T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug,
    {
        let encode = |body: &serde_json::Value| {
            Packet::from_msgpack(PacketCmd::ResponseOk, 1, opcode, body).unwrap()
        };
        let mut body = serde_json::to_value(&value).unwrap();
        assert_eq!(encode(&body).decode_msgpack::<T>().unwrap(), value);
        body["futureField"] = serde_json::json!({"nested":[1,2,3]});
        let mut packet = encode(&body);
        assert_eq!(packet.decode_msgpack::<T>().unwrap(), value);
        packet.payload.pop();
        assert!(packet.decode_msgpack::<T>().is_err());
    }
    check(Opcode::ContactInfo, contact(42, "Name"));
    check(
        Opcode::ContactPresence,
        Presence {
            seen: 1_700_000_000,
            status: Some(1),
        },
    );
    check(
        Opcode::MsgSearch,
        MsgSearchResponse {
            result: vec![hit(11)],
            total: 1,
            marker: Some(33),
        },
    );
}

#[tokio::test]
async fn s02_cancelled_lookup_requeues_pending_ids() {
    let (tx, mut rx) = mpsc::channel(1);
    let client = connect(MockConnector::new(move |_, stream| {
        let tx = tx.clone();
        async move {
            let (mut r, mut w) = split_server(stream);
            perform_mock_handshake(&mut r, &mut w).await;
            let p = r.recv_packet().await.unwrap();
            assert_eq!(p.opcode_enum(), Opcode::ContactInfo);
            tx.send(()).await.unwrap();
            while r.recv_packet().await.is_ok() {}
        }
    }))
    .await;
    client.cache().write().unwrap().pending_contact_ids = vec![42, 43];
    let other = client.clone();
    let task = tokio::spawn(async move { other.contacts().resolve_missing_from_cache().await });
    tokio::time::timeout(Duration::from_secs(3), rx.recv())
        .await
        .unwrap()
        .unwrap();
    client.cache().write().unwrap().pending_contact_ids.push(44);
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    assert_eq!(
        client.cache().read().unwrap().pending_contact_ids,
        [44, 42, 43]
    );
    client.shutdown().await;
}

#[cfg(feature = "sqlite")]
#[tokio::test]
async fn s04_storage_failure_is_reported_without_replaying_profile_rpc() {
    let calls = Arc::new(AtomicUsize::new(0));
    let observed = calls.clone();
    let (client, db, path) = disk_client(
        server(move |p| {
            observed.fetch_add(1, Ordering::SeqCst);
            ok(
                p,
                ProfileUpdateResponse {
                    profile: Some(Profile {
                        contact: contact(10, "Confirmed"),
                        ..Default::default()
                    }),
                },
            )
        }),
        "storage",
    )
    .await;
    let mut updates = client.subscribe();
    sqlx::query("CREATE TRIGGER reject_contact BEFORE INSERT ON contacts BEGIN SELECT RAISE(FAIL, 'test rejection'); END")
        .execute(db.pool()).await.unwrap();
    client
        .sessions()
        .update_profile(ProfileUpdateRequest {
            first_name: Some("Confirmed".into()),
            ..Default::default()
        })
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            if let Update::StorageError { operation, .. } = updates.recv().await.unwrap() {
                if operation == "upsert_contact" {
                    break;
                }
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(client.cache().read().unwrap().my_name, "Confirmed");
    let cache = reopen(client, db, path).await;
    assert_ne!(cache.contacts.get(&10), Some(&contact(10, "Confirmed")));
}

#[tokio::test]
async fn s05_blocked_list_is_read_again_after_login() {
    let blocked = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let login = || {
        let state = blocked.clone();
        connect(server(move |p| {
            if p.opcode_enum() == Opcode::ContactList {
                let contacts = if state.load(Ordering::SeqCst) {
                    vec![contact(42, "BLOCK")]
                } else {
                    Vec::new()
                };
                return ok(p, ContactListResponse { contacts });
            }
            let req: ContactUpdateRequest = p.decode_msgpack().unwrap();
            state.store(req.action == "BLOCK", Ordering::SeqCst);
            mutations(p)
        }))
    };
    let first = login().await;
    first.contacts().block(42).await.unwrap();
    first.shutdown().await;
    let second = login().await;
    assert_eq!(
        second
            .contacts()
            .blocked_list(None, 50)
            .await
            .unwrap()
            .contacts,
        [contact(42, "BLOCK")]
    );
    second.contacts().unblock(42).await.unwrap();
    second.shutdown().await;
    let third = login().await;
    assert!(third
        .contacts()
        .blocked_list(None, 50)
        .await
        .unwrap()
        .contacts
        .is_empty());
    third.shutdown().await;
}
