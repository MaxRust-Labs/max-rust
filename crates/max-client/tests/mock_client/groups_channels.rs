use super::*;
use max_proto::payload::*;

#[cfg(feature = "sqlite")]
struct TempDbPath(std::path::PathBuf);

#[cfg(feature = "sqlite")]
impl TempDbPath {
    fn new(name: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        Self(
            std::env::temp_dir().join(format!("max_rust_{name}_{}_{nanos}.db", std::process::id())),
        )
    }
}

#[cfg(feature = "sqlite")]
impl Drop for TempDbPath {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
        let _ = std::fs::remove_file(format!("{}-wal", self.0.display()));
        let _ = std::fs::remove_file(format!("{}-shm", self.0.display()));
    }
}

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

fn err_pkt(req: &Packet, error: &str, message: &str) -> Packet {
    Packet::from_msgpack(
        PacketCmd::ResponseErr,
        req.seq,
        req.opcode_enum(),
        &TamError {
            error: error.to_owned(),
            message: Some(message.to_owned()),
            localized_message: None,
            title: None,
            description: None,
        },
    )
    .unwrap()
}

fn sample_chat(id: i64, title: &str) -> Chat {
    Chat {
        id,
        chat_type: "CHAT".to_owned(),
        title: Some(title.to_owned()),
        participants_count: 3,
        ..Default::default()
    }
}

#[cfg(feature = "sqlite")]
fn sample_msg(id: i64, time: i64, sender: i64, text: &str) -> Message {
    Message {
        id,
        time,
        sender,
        text: text.to_owned(),
        ..Default::default()
    }
}

#[cfg(feature = "sqlite")]
async fn open_logged_in_db(name: &str) -> (TempDbPath, max_client::SqliteStore) {
    let temp = TempDbPath::new(name);
    let db = max_client::SqliteStore::open(&temp.0).await.unwrap();
    let mut rec = SessionRecord::new_random(1_700_000_000_000);
    rec.login_token = Some("valid_test_token".to_owned());
    db.save_session_async(&rec).await.unwrap();
    (temp, db)
}

#[cfg(feature = "sqlite")]
#[tokio::test]
async fn g01_pin_message_persists_and_clears_on_delete() {
    let (temp, db) = open_logged_in_db("g01_pin").await;
    let msg_keep = sample_msg(10, 1_000, 7, "keep");
    let msg_pin = sample_msg(11, 2_000, 7, "pinned text");

    let mut chat_with_pin = sample_chat(100, "Group G01");
    chat_with_pin.last_message = Some(msg_pin.clone());
    chat_with_pin.pinned_message = Some(Box::new(msg_pin.clone()));

    let chat_for_srv = chat_with_pin.clone();
    let connector = server(move |req| match req.opcode_enum() {
        Opcode::ChatUpdate => ok(
            req,
            ChatUpdateResponse {
                chat: Some(chat_for_srv.clone()),
            },
        ),
        _ => ok(req, EmptyRequest::default()),
    });

    let client = MaxClient::builder()
        .store(logged_in_store())
        .sqlite_store(db.clone())
        .connector(connector)
        .auto_reconnect(false)
        .connect()
        .await
        .unwrap();

    db.upsert_message(100, &max_client::CachedMessage::sent(msg_keep.clone()))
        .await
        .unwrap();
    db.upsert_message(100, &max_client::CachedMessage::sent(msg_pin.clone()))
        .await
        .unwrap();
    client.chats().pin_message(100, 11, false).await.unwrap();
    client.shutdown().await;
    drop(client);
    drop(db);

    // Reopen without network: pinned_message must survive.
    let reopened = max_client::SqliteStore::open(&temp.0).await.unwrap();
    let loaded = reopened.get_chat(100).await.unwrap().unwrap();
    assert_eq!(loaded.pinned_message.as_ref().map(|m| m.id), Some(11));

    // Delete pinned message: both pinned_message and last_message must be updated.
    reopened.delete_messages(100, &[11]).await.unwrap();
    let after_del = reopened.get_chat(100).await.unwrap().unwrap();
    assert!(after_del.pinned_message.is_none());
    assert_eq!(after_del.last_message.as_ref().map(|m| m.id), Some(10));

    // Stale snapshot carrying the deleted pinned message must NOT resurrect it.
    reopened.upsert_chat(&chat_with_pin).await.unwrap();
    let after_stale = reopened.get_chat(100).await.unwrap().unwrap();
    assert!(after_stale.pinned_message.is_none());
    assert_eq!(after_stale.last_message.as_ref().map(|m| m.id), Some(10));

    // Cache-level anti-resurrection check too.
    let mut cache = max_client::ClientCache::new();
    cache.upsert_chat(chat_with_pin.clone());
    cache.apply_notif_delete(&NotifMsgDelete {
        chat_id: 100,
        message_ids: vec![11],
        post_id: None,
        ttl: None,
    });
    assert!(cache.chats[&100].pinned_message.is_none());
    cache.upsert_chat(chat_with_pin);
    assert!(cache.chats[&100].pinned_message.is_none());
}

#[tokio::test]
async fn g02_members_pagination_and_permission_denied_preserves_cache() {
    let calls = Arc::new(AtomicUsize::new(0));
    let calls_srv = calls.clone();
    let connector = server(move |req| match req.opcode_enum() {
        Opcode::ChatMembers => {
            let m: ChatMembersRequest = req.decode_msgpack().unwrap();
            let idx = calls_srv.fetch_add(1, Ordering::SeqCst);
            if idx == 0 {
                assert_eq!(m.marker, None);
                assert_eq!(m.count, Some(2));
                assert_eq!(m.member_type.as_deref(), Some("ADMIN"));
                ok(
                    req,
                    ChatMembersResponse {
                        members: vec![ChatMember {
                            contact: Contact {
                                id: 1,
                                ..Default::default()
                            },
                            ..Default::default()
                        }],
                        marker: Some(42),
                    },
                )
            } else if idx == 1 {
                assert_eq!(m.marker, Some(42));
                assert_eq!(m.query.as_deref(), Some("al"));
                ok(
                    req,
                    ChatMembersResponse {
                        members: vec![ChatMember {
                            contact: Contact {
                                id: 2,
                                ..Default::default()
                            },
                            ..Default::default()
                        }],
                        marker: None,
                    },
                )
            } else {
                err_pkt(req, "access.denied", "not allowed")
            }
        }
        _ => ok(req, EmptyRequest::default()),
    });

    let client = MaxClient::builder()
        .store(logged_in_store())
        .connector(connector)
        .auto_reconnect(false)
        .connect()
        .await
        .unwrap();

    client
        .cache()
        .write()
        .unwrap()
        .upsert_chat(sample_chat(200, "Members Test"));

    let p1 = client
        .chats()
        .members(200, Some("ADMIN".into()), None, Some(2), None)
        .await
        .unwrap();
    assert_eq!(p1.members.len(), 1);
    assert_eq!(p1.marker, Some(42));

    let p2 = client
        .chats()
        .members(
            200,
            Some("ADMIN".into()),
            p1.marker,
            Some(2),
            Some("al".into()),
        )
        .await
        .unwrap();
    assert_eq!(p2.members.len(), 1);
    assert_eq!(p2.marker, None);

    // Permission denied must surface Err and preserve existing cached chat.
    let err = client
        .chats()
        .members(200, Some("MEMBER".into()), None, Some(10), None)
        .await
        .unwrap_err();
    assert!(matches!(err, ClientError::Api(_)));
    let cached = client.cache().read().unwrap().chats[&200].clone();
    assert_eq!(cached.title.as_deref(), Some("Members Test"));
    assert_eq!(cached.participants_count, 3);
    client.shutdown().await;
}

#[cfg(feature = "sqlite")]
#[tokio::test]
async fn g03_invite_links_lifecycle_and_leave_no_resurrection() {
    let (temp, db) = open_logged_in_db("g03_leave").await;
    let base_chat = sample_chat(300, "Invite Group");
    let chat_for_srv = base_chat.clone();

    let connector = server(move |req| match req.opcode_enum() {
        Opcode::LinkInfo => {
            let r: LinkInfoRequest = req.decode_msgpack().unwrap();
            if r.link == "https://max.ru/join/revoked" {
                err_pkt(req, "link.revoked", "expired")
            } else {
                ok(
                    req,
                    LinkInfoResponse {
                        link: Some(r.link),
                        chat: Some(chat_for_srv.clone()),
                        ..Default::default()
                    },
                )
            }
        }
        Opcode::ChatLinksList => ok(
            req,
            ChatLinksListResponse {
                links: vec![],
                marker: None,
            },
        ),
        Opcode::ChatLinkCreate => ok(
            req,
            ChatLinkCreateResponse {
                link: Some("https://max.ru/join/ok".into()),
                chat_link: None,
                chat: Some(chat_for_srv.clone()),
            },
        ),
        Opcode::ChatLinkDelete => ok(req, EmptyRequest::default()),
        Opcode::ChatJoin => ok(
            req,
            ChatJoinResponse {
                chat: Some(chat_for_srv.clone()),
            },
        ),
        Opcode::ChatLeave => ok(req, EmptyRequest::default()),
        _ => ok(req, EmptyRequest::default()),
    });

    let client = MaxClient::builder()
        .store(logged_in_store())
        .sqlite_store(db.clone())
        .connector(connector)
        .auto_reconnect(false)
        .connect()
        .await
        .unwrap();

    // Seed message history to verify leave keeps history separate from membership.
    db.upsert_message(
        300,
        &max_client::CachedMessage::sent(sample_msg(1, 500, 7, "hi")),
    )
    .await
    .unwrap();

    assert!(client
        .chats()
        .link_info("https://max.ru/join/revoked")
        .await
        .is_err());
    let info = client
        .chats()
        .link_info("https://max.ru/join/ok")
        .await
        .unwrap();
    assert_eq!(info.chat.as_ref().map(|c| c.id), Some(300));

    let _ = client
        .chats()
        .list_links(300, None, Some(10))
        .await
        .unwrap();
    let created = client
        .chats()
        .create_link(ChatLinkCreateRequest {
            chat_id: 300,
            title: Some("invite".into()),
            expire_time: None,
            usage_limit: None,
            revoke_previous: None,
        })
        .await
        .unwrap();
    assert_eq!(created.link.as_deref(), Some("https://max.ru/join/ok"));

    // Join persists chat.
    client
        .chats()
        .join_by_link("https://max.ru/join/ok")
        .await
        .unwrap();
    assert!(client.cache().read().unwrap().chats.contains_key(&300));
    assert!(db.get_chat(300).await.unwrap().is_some());

    // Delete link succeeds.
    client
        .chats()
        .delete_link(300, "https://max.ru/join/ok")
        .await
        .unwrap();

    // Leave removes chat from cache and SQLite, and stale snapshots cannot resurrect it.
    client.chats().leave(300).await.unwrap();
    assert!(!client.cache().read().unwrap().chats.contains_key(&300));
    assert!(db.get_chat(300).await.unwrap().is_none());

    client
        .cache()
        .write()
        .unwrap()
        .upsert_chat(base_chat.clone());
    assert!(!client.cache().read().unwrap().chats.contains_key(&300));
    db.upsert_chat(&base_chat).await.unwrap();
    assert!(db.get_chat(300).await.unwrap().is_none());

    // Message history remains intact separately from membership.
    let hist = db.list_messages_paginated(300, None, 10).await.unwrap();
    assert_eq!(hist.len(), 1);

    // Reopen without network: left_chats prevents stale snapshot resurrection.
    let reopened = max_client::SqliteStore::open(&temp.0).await.unwrap();
    let mut fresh_cache = max_client::ClientCache::new();
    reopened.hydrate_cache(&mut fresh_cache, 10).await.unwrap();
    assert!(!fresh_cache.chats.contains_key(&300));
    fresh_cache.upsert_chat(base_chat.clone());
    assert!(!fresh_cache.chats.contains_key(&300));

    // Explicit rejoin restores membership once.
    client
        .chats()
        .join_by_link("https://max.ru/join/ok")
        .await
        .unwrap();
    assert!(client.cache().read().unwrap().chats.contains_key(&300));
    assert!(db.get_chat(300).await.unwrap().is_some());
    client.shutdown().await;
}

#[cfg(feature = "sqlite")]
#[tokio::test]
async fn g04_mutations_persist_title_and_members_together() {
    let (temp, db) = open_logged_in_db("g04_persist").await;
    let denied = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let denied_srv = denied.clone();

    let connector = server(move |req| match req.opcode_enum() {
        Opcode::ChatUpdate => {
            if denied_srv.load(Ordering::SeqCst) {
                return err_pkt(req, "access.denied", "cannot rename");
            }
            let mut c = sample_chat(400, "Renamed Group");
            c.participants_count = 5;
            ok(req, ChatUpdateResponse { chat: Some(c) })
        }
        Opcode::ChatMembersUpdate => {
            let mut c = sample_chat(400, "Renamed Group");
            c.participants_count = 5;
            ok(
                req,
                ChatMembersUpdateResponse {
                    chat: Some(c),
                    not_added_contact_ids: vec![],
                },
            )
        }
        Opcode::ChatJoin => ok(req, ChatJoinResponse { chat: None }),
        Opcode::ChatInfo => {
            let mut c = sample_chat(400, "Server Truth");
            c.participants_count = 4;
            ok(req, ChatInfoResponse { chats: vec![c] })
        }
        _ => ok(req, EmptyRequest::default()),
    });

    let client = MaxClient::builder()
        .store(logged_in_store())
        .sqlite_store(db.clone())
        .connector(connector)
        .auto_reconnect(false)
        .connect()
        .await
        .unwrap();

    client
        .chats()
        .set_title(400, "Renamed Group")
        .await
        .unwrap();
    client
        .chats()
        .add_members(400, vec![10, 11], true)
        .await
        .unwrap();
    // Response without chat must NOT create an empty snapshot.
    let chats_before = client.cache().read().unwrap().chats.len();
    client
        .chats()
        .join_by_link("https://max.ru/join/empty")
        .await
        .unwrap();
    assert_eq!(client.cache().read().unwrap().chats.len(), chats_before);

    client.shutdown().await;
    drop(db);

    let reopened = max_client::SqliteStore::open(&temp.0).await.unwrap();
    let loaded = reopened.get_chat(400).await.unwrap().unwrap();
    assert_eq!(loaded.title.as_deref(), Some("Renamed Group"));
    assert_eq!(loaded.participants_count, 5);

    // Permission denied keeps local state until explicit info refresh.
    denied.store(true, Ordering::SeqCst);
    let client2 = MaxClient::builder()
        .store(logged_in_store())
        .sqlite_store(reopened.clone())
        .connector(server(move |req| match req.opcode_enum() {
            Opcode::ChatUpdate => err_pkt(req, "access.denied", "cannot rename"),
            Opcode::ChatInfo => {
                let mut c = sample_chat(400, "Server Truth");
                c.participants_count = 4;
                ok(req, ChatInfoResponse { chats: vec![c] })
            }
            _ => ok(req, EmptyRequest::default()),
        }))
        .auto_reconnect(false)
        .connect()
        .await
        .unwrap();
    assert!(client2.chats().set_title(400, "Bad").await.is_err());
    assert_eq!(
        reopened
            .get_chat(400)
            .await
            .unwrap()
            .unwrap()
            .title
            .as_deref(),
        Some("Renamed Group")
    );
    let refreshed = client2.chats().info(vec![400]).await.unwrap();
    assert_eq!(refreshed.chats[0].title.as_deref(), Some("Server Truth"));
    assert_eq!(
        reopened
            .get_chat(400)
            .await
            .unwrap()
            .unwrap()
            .title
            .as_deref(),
        Some("Server Truth")
    );
    client2.shutdown().await;
}

#[cfg(feature = "sqlite")]
#[tokio::test]
async fn g05_readonly_channel_send_rejection_marks_failed() {
    let (_temp, db) = open_logged_in_db("g05_channel").await;
    let send_attempts = Arc::new(AtomicUsize::new(0));
    let attempts_srv = send_attempts.clone();

    let connector = server(move |req| match req.opcode_enum() {
        Opcode::ChatHistory => ok(
            req,
            ChatHistoryResponse {
                messages: vec![sample_msg(1, 100, 99, "announcement @me")],
                ..Default::default()
            },
        ),
        Opcode::MsgSend => {
            attempts_srv.fetch_add(1, Ordering::SeqCst);
            err_pkt(req, "access.denied", "read-only channel")
        }
        _ => ok(req, EmptyRequest::default()),
    });

    let client = MaxClient::builder()
        .store(logged_in_store())
        .sqlite_store(db.clone())
        .connector(connector)
        .auto_reconnect(false)
        .connect()
        .await
        .unwrap();

    let hist = client.messages().history(500, 1_000, 10, 0).await.unwrap();
    assert_eq!(hist.messages.len(), 1);
    assert!(hist.messages[0].text.contains("@me"));

    let err = client
        .messages()
        .send(SendMessageBuilder::new(500).cid(9001).text("nope"))
        .await
        .unwrap_err();
    assert!(err.is_permanent_send_failure());
    assert_eq!(send_attempts.load(Ordering::SeqCst), 1);

    let outbox = db.list_outbox_for_chat(500).await.unwrap();
    if let Some(item) = outbox.first() {
        assert_eq!(item.status, max_client::OutboxStatus::Failed);
    }
    client.shutdown().await;
}

#[cfg(feature = "sqlite")]
#[tokio::test]
async fn g06_clear_and_delete_respect_boundary_fts_and_other_chat() {
    let (_temp, db) = open_logged_in_db("g06_clear").await;

    let connector = server(|req| match req.opcode_enum() {
        Opcode::ChatClear | Opcode::ChatDelete => ok(req, EmptyRequest::default()),
        _ => ok(req, EmptyRequest::default()),
    });

    let client = MaxClient::builder()
        .store(logged_in_store())
        .sqlite_store(db.clone())
        .connector(connector)
        .auto_reconnect(false)
        .connect()
        .await
        .unwrap();

    let mut target = sample_chat(600, "Target");
    target.last_message = Some(sample_msg(3, 300, 7, "after boundary"));
    target.pinned_message = Some(Box::new(sample_msg(2, 200, 7, "at boundary")));
    let other = sample_chat(601, "Other");

    db.upsert_chat(&target).await.unwrap();
    db.upsert_chat(&other).await.unwrap();
    {
        let mut cache = client.cache().write().unwrap();
        cache.upsert_chat(target);
        cache.upsert_chat(other);
        for (id, t, txt) in [
            (1, 100, "alpha before"),
            (2, 200, "alpha boundary"),
            (3, 300, "alpha after"),
        ] {
            let m = sample_msg(id, t, 7, txt);
            cache
                .messages
                .entry(600)
                .or_default()
                .push(max_client::CachedMessage::sent(m.clone()));
        }
        cache
            .messages
            .entry(601)
            .or_default()
            .push(max_client::CachedMessage::sent(sample_msg(
                9,
                150,
                7,
                "alpha other",
            )));
    }
    for (chat_id, id, t, txt) in [
        (600, 1, 100, "alpha before"),
        (600, 2, 200, "alpha boundary"),
        (600, 3, 300, "alpha after"),
        (601, 9, 150, "alpha other"),
    ] {
        db.upsert_message(
            chat_id,
            &max_client::CachedMessage::sent(sample_msg(id, t, 7, txt)),
        )
        .await
        .unwrap();
    }

    // Clear up to boundary 200: ids 1 and 2 must vanish; id 3 and chat 601 stay.
    client.chats().clear(600, 200, true).await.unwrap();
    assert_eq!(client.cache().read().unwrap().messages[&600].len(), 1);
    assert_eq!(client.cache().read().unwrap().messages[&600][0].msg.id, 3);
    assert!(client.cache().read().unwrap().chats[&600]
        .pinned_message
        .is_none());

    let db_msgs = db.list_messages_paginated(600, None, 10).await.unwrap();
    assert_eq!(db_msgs.len(), 1);
    assert_eq!(db_msgs[0].msg.id, 3);

    let fts_hits = db
        .search_messages_fts("alpha", Some(600), 10)
        .await
        .unwrap();
    assert_eq!(fts_hits.len(), 1);
    assert_eq!(fts_hits[0].message_id, 3);

    // Other chat is untouched.
    let other_hits = db
        .search_messages_fts("alpha", Some(601), 10)
        .await
        .unwrap();
    assert_eq!(other_hits.len(), 1);
    assert_eq!(other_hits[0].message_id, 9);

    // Replay of deleted old message must not resurrect it.
    assert!(db.is_message_deleted_tombstone(600, 1).await.unwrap());
    assert!(db.is_message_deleted_tombstone(600, 2).await.unwrap());

    // Delete removes chat row and clears up to 300.
    client.chats().delete(600, 300, false).await.unwrap();
    assert!(!client.cache().read().unwrap().chats.contains_key(&600));
    assert!(db.get_chat(600).await.unwrap().is_none());
    assert!(db
        .list_messages_paginated(600, None, 10)
        .await
        .unwrap()
        .is_empty());
    assert!(db.get_chat(601).await.unwrap().is_some());

    client.shutdown().await;
}
