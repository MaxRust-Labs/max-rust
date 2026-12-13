use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

pub use max_client::{CachedMessage, ClientCache, ConnectionState, SendStatus};

const NOTICE_TTL: Duration = Duration::from_secs(5);

/// Thin TUI state wrapper around `max_client::ClientCache` + transient status notices.
#[derive(Debug)]
pub struct AppState {
    pub host: String,
    pub connection: ConnectionState,
    pub cache: Arc<RwLock<ClientCache>>,
    pub status_notice: Option<(String, Instant)>,
}

impl AppState {
    pub fn new(host: String, cache: Arc<RwLock<ClientCache>>, connection: ConnectionState) -> Self {
        Self {
            host,
            connection,
            cache,
            status_notice: None,
        }
    }

    pub fn set_notice(&mut self, text: impl Into<String>, now: Instant) {
        self.status_notice = Some((text.into(), now + NOTICE_TTL));
    }

    pub fn prune_expired(&mut self, now: Instant) {
        self.cache.write().unwrap().prune_expired(now);
        if let Some((_, expires)) = &self.status_notice {
            if *expires <= now {
                self.status_notice = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use max_proto::payload::{Chat, Contact, ContactName, LoginResponse, Message, MsgSendResponse, Profile};
    use std::collections::BTreeMap;

    #[test]
    fn chats_sort_newest_first_and_filter_cyrillic() {
        let mut cache = ClientCache::new();
        let resp = LoginResponse {
            profile: Some(Profile {
                contact: Contact {
                    id: 10,
                    names: vec![ContactName {
                        first_name: Some("Степан".into()),
                        ..Default::default()
                    }],
                    ..Default::default()
                },
                ..Default::default()
            }),
            contacts: vec![Contact {
                id: 20,
                names: vec![ContactName {
                    first_name: Some("Алексей".into()),
                    ..Default::default()
                }],
                ..Default::default()
            }],
            chats: vec![
                Chat {
                    id: 1,
                    chat_type: "CHAT".into(),
                    title: Some("Старый чат".into()),
                    last_event_time: 1000,
                    ..Default::default()
                },
                Chat {
                    id: 2,
                    chat_type: "DIALOG".into(),
                    participants: BTreeMap::from([(10, 0), (20, 0)]),
                    last_event_time: 3000,
                    ..Default::default()
                },
                Chat {
                    id: 0,
                    chat_type: "DIALOG".into(),
                    last_event_time: 2000,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };

        cache.apply_login(&resp);
        assert!(cache.drain_unknown_contact_batches().is_empty());
        assert_eq!(cache.sorted_chat_ids(""), vec![2, 0, 1]);
        assert_eq!(cache.chat_title(2), "Алексей");
        assert_eq!(cache.chat_title(0), "Избранное");

        assert_eq!(cache.sorted_chat_ids("алекс"), vec![2]);
        assert_eq!(cache.sorted_chat_ids("ИЗБР"), vec![0]);
    }

    #[test]
    fn optimistic_message_reconciles_by_cid_on_msg_send_response() {
        let mut cache = ClientCache::new();
        cache.my_id = 10;
        cache.chats.insert(
            500,
            Chat {
                id: 500,
                chat_type: "DIALOG".into(),
                participants: BTreeMap::from([(10, 100), (20, 200)]),
                ..Default::default()
            },
        );

        let cid = cache.next_cid(5000);
        cache.add_optimistic_message(500, cid, "Тест!".into(), 5000, None);
        assert_eq!(cache.messages[&500].len(), 1);
        assert_eq!(cache.messages[&500][0].status, SendStatus::Pending);
        assert_eq!(cache.messages[&500][0].msg.id, 0);

        let resp = MsgSendResponse {
            chat_id: 500,
            message: Some(Message {
                id: 99999,
                time: 5050,
                sender: 10,
                cid: Some(cid),
                text: "Тест!".into(),
                ..Default::default()
            }),
            chat: None,
            unread: 0,
            mark: 5050,
        };
        cache.apply_message_sent(500, resp.chat_id, cid, resp.chat, resp.message, resp.mark);

        assert_eq!(cache.messages[&500].len(), 1);
        assert_eq!(cache.messages[&500][0].status, SendStatus::Sent);
        assert_eq!(cache.messages[&500][0].msg.id, 99999);
    }

    #[test]
    fn unknown_contacts_are_batched_into_chunks_of_50() {
        let mut cache = ClientCache::new();
        let chats = (1..=65)
            .map(|i| Chat {
                id: i * 10,
                chat_type: "DIALOG".into(),
                participants: BTreeMap::from([(1000, 0), (i, 0)]),
                ..Default::default()
            })
            .collect();
        let resp = LoginResponse {
            profile: Some(Profile {
                contact: Contact {
                    id: 1000,
                    ..Default::default()
                },
                ..Default::default()
            }),
            chats,
            ..Default::default()
        };

        cache.apply_login(&resp);
        let batches = cache.drain_unknown_contact_batches();
        assert_eq!(batches.len(), 2);
        assert_eq!(batches[0].len(), 50);
        assert_eq!(batches[1].len(), 15);
    }

    #[test]
    fn infers_my_id_from_saved_messages_when_login_omits_profile() {
        let mut cache = ClientCache::new();
        let resp = LoginResponse {
            profile: None,
            chats: vec![
                Chat {
                    id: 0,
                    chat_type: "DIALOG".into(),
                    owner: Some(100),
                    participants: BTreeMap::from([(100, 1000)]),
                    ..Default::default()
                },
                Chat {
                    id: 50,
                    chat_type: "DIALOG".into(),
                    participants: BTreeMap::from([(100, 1000), (200, 2000)]),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };

        cache.apply_login(&resp);
        assert_eq!(cache.my_id, 100);
        let batches = cache.drain_unknown_contact_batches();
        assert_eq!(batches.len(), 1);
        assert!(batches[0].contains(&100));
        assert!(batches[0].contains(&200));

        cache.apply_contacts(vec![
            Contact {
                id: 100,
                names: vec![ContactName {
                    first_name: Some("Я".into()),
                    ..Default::default()
                }],
                ..Default::default()
            },
            Contact {
                id: 200,
                names: vec![ContactName {
                    first_name: Some("Друг".into()),
                    ..Default::default()
                }],
                ..Default::default()
            },
        ]);
        assert_eq!(cache.my_name, "Я");
        assert_eq!(cache.chat_title(50), "Друг");
        assert_eq!(cache.chat_title(0), "Избранное");
    }
}
