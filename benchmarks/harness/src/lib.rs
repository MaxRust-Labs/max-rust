//! Deterministic synthetic datasets and shared benchmark helpers for MaxRust (`BM-01`).
//!
//! All data is generated strictly from a fixed PRNG seed (`DATASET_SEED`) with SHA-256
//! checksums so `base` and `head` always process byte-identical inputs. No real user
//! sessions or databases are ever touched.

use std::collections::BTreeMap;

use max_client::cache::{CachedMessage, ClientCache};
use max_proto::frame::{Packet, PacketCmd};
use max_proto::opcode::Opcode;
use max_proto::payload::{
    Chat, Contact, ContactName, Message, MsgSendRequest, NotifMessage, OutgoingMessage,
};
use sha2::{Digest, Sha256};

pub const HARNESS_VERSION: &str = "1.0.0";
pub const DATASET_SEED: u64 = 0x4D41_585F_424D_3031; // "MAX_BM01"
pub const BASE_TIME_MS: i64 = 1_760_000_000_000;

/// Minimal deterministic PRNG (SplitMix64) so datasets never depend on `rand` crate changes.
#[derive(Debug, Clone)]
pub struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    pub fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub fn next_usize(&mut self, upper: usize) -> usize {
        if upper == 0 {
            return 0;
        }
        (self.next_u64() as usize) % upper
    }
}

pub fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0F) as usize] as char);
    }
    out
}

pub fn synthetic_text(rng: &mut SplitMix64, idx: usize, long: bool) -> String {
    const WORDS: &[&str] = &[
        "привет", "сообщение", "синхронизация", "проект", "benchmark", "queue", "status",
        "проверка", "обновление", "текст", "rocket🚀", "delta", "окно", "кэш",
    ];
    let count = if long { 48 } else { 5 };
    let mut s = format!("m{idx}");
    for _ in 0..count {
        s.push(' ');
        s.push_str(WORDS[rng.next_usize(WORDS.len())]);
    }
    s
}

/// B01 dataset: encoded wire packets containing `NotifMessage` payloads
/// (short text, long text, Unicode, unknown fields) plus one corrupted packet.
pub struct B01Dataset {
    pub notif_frames: Vec<Vec<u8>>,
    pub expected_texts: Vec<String>,
    pub corrupted_frame: Vec<u8>,
    pub total_wire_bytes: usize,
    pub checksum: String,
}

pub fn build_b01_dataset(count: usize) -> B01Dataset {
    let mut rng = SplitMix64::new(DATASET_SEED ^ 0xB01);
    let mut hasher = Sha256::new();
    let mut notif_frames = Vec::with_capacity(count);
    let mut expected_texts = Vec::with_capacity(count);
    let mut total_wire_bytes = 0usize;

    for i in 0..count {
        let long = (i % 10) == 0;
        let text = synthetic_text(&mut rng, i, long);
        let msg = Message {
            id: 1_000 + i as i64,
            time: BASE_TIME_MS + (i as i64) * 100,
            sender: 10 + (i % 32) as i64,
            text: text.clone(),
            cid: Some(50_000 + i as i64),
            ..Default::default()
        };
        let notif = NotifMessage {
            chat_id: 100 + (i % 20) as i64,
            message: msg,
            unread: Some((i % 5) as i32),
            ..Default::default()
        };
        let mut payload = rmp_serde::to_vec_named(&notif).expect("serialize NotifMessage");
        // Occasionally inject an unknown top-level key via map rebuild to test forward compatibility.
        if i % 7 == 0 {
            let mut val: rmpv::Value = rmp_serde::from_slice(&payload).expect("decode rmpv");
            if let rmpv::Value::Map(ref mut entries) = val {
                entries.push((
                    rmpv::Value::String("x_future_field".into()),
                    rmpv::Value::Integer((i as i64).into()),
                ));
                payload = rmp_serde::to_vec(&val).expect("re-encode rmpv");
            }
        }
        let pkt = Packet::new(
            PacketCmd::RequestOrNotif,
            (i % 65_535) as u16,
            Opcode::NotifMessage,
            payload,
        );
        let wire = pkt.encode().expect("encode packet");
        total_wire_bytes += wire.len();
        hasher.update((wire.len() as u64).to_le_bytes());
        hasher.update(&wire);
        notif_frames.push(wire);
        expected_texts.push(text);
    }

    // Corrupted payload with truncated MessagePack body.
    let bad_pkt = Packet::new(
        PacketCmd::RequestOrNotif,
        42,
        Opcode::NotifMessage,
        vec![0x82, 0xA4, b't', b'e', b'x'],
    );
    let corrupted_frame = bad_pkt.encode().expect("encode bad packet");
    hasher.update(&corrupted_frame);

    B01Dataset {
        notif_frames,
        expected_texts,
        corrupted_frame,
        total_wire_bytes,
        checksum: hex_encode(&hasher.finalize()),
    }
}

/// B03/B04/B05 synthetic chats, contacts, messages, and notifications.
pub struct MessagingDataset {
    pub chats: Vec<Chat>,
    pub contacts: Vec<Contact>,
    pub messages: Vec<Message>,
    pub incoming_with_dups: Vec<NotifMessage>,
    pub unique_expected_count: usize,
    pub send_requests: Vec<MsgSendRequest>,
    pub checksum: String,
}

pub fn build_messaging_dataset(
    chat_count: usize,
    contact_count: usize,
    message_count: usize,
) -> MessagingDataset {
    let mut rng = SplitMix64::new(DATASET_SEED ^ 0xB05);
    let mut hasher = Sha256::new();

    let mut contacts = Vec::with_capacity(contact_count);
    for i in 0..contact_count {
        let id = 1 + i as i64;
        contacts.push(Contact {
            id,
            names: vec![ContactName {
                name: Some(format!("User {id}")),
                first_name: Some(format!("First{id}")),
                last_name: Some(format!("Last{id}")),
                name_type: Some("CUSTOM".to_owned()),
            }],
            ..Default::default()
        });
        hasher.update(id.to_le_bytes());
    }

    let mut chats = Vec::with_capacity(chat_count);
    for i in 0..chat_count {
        let id = 100 + i as i64;
        let mut participants = BTreeMap::new();
        participants.insert(1, BASE_TIME_MS);
        participants.insert(2 + (i % contact_count.max(1)) as i64, BASE_TIME_MS);
        chats.push(Chat {
            id,
            chat_type: if i % 3 == 0 {
                "DIALOG".to_owned()
            } else {
                "CHAT".to_owned()
            },
            title: Some(format!("Synthetic Chat {i}")),
            participants,
            last_event_time: BASE_TIME_MS + (i as i64) * 10,
            ..Default::default()
        });
        hasher.update(id.to_le_bytes());
    }

    let mut messages = Vec::with_capacity(message_count);
    let mut incoming_with_dups = Vec::with_capacity(message_count + message_count / 4);
    for i in 0..message_count {
        let chat_id = 100 + (i % chat_count.max(1)) as i64;
        let id = 10_000 + i as i64;
        let text = synthetic_text(&mut rng, i, i % 15 == 0);
        let msg = Message {
            id,
            time: BASE_TIME_MS + (i as i64) * 1000,
            sender: 1 + (i % contact_count.max(1)) as i64,
            text,
            cid: Some(1_000_000 + i as i64),
            ..Default::default()
        };
        hasher.update(chat_id.to_le_bytes());
        hasher.update(id.to_le_bytes());
        hasher.update(msg.text.as_bytes());
        incoming_with_dups.push(NotifMessage {
            chat_id,
            message: msg.clone(),
            unread: Some(1),
            ..Default::default()
        });
        // Every 4th message emits a duplicate notification (tests C01/B05 dedup behavior).
        if i % 4 == 0 {
            incoming_with_dups.push(NotifMessage {
                chat_id,
                message: msg.clone(),
                unread: Some(1),
                ..Default::default()
            });
        }
        messages.push(msg);
    }

    let mut send_requests = Vec::with_capacity(100);
    for i in 0..100 {
        let chat_id = 100 + (i % chat_count.max(1)) as i64;
        send_requests.push(MsgSendRequest {
            chat_id: Some(chat_id),
            post_id: None,
            user_id: None,
            message: OutgoingMessage {
                cid: 9_000_000 + i as i64,
                text: Some(format!("outbox payload #{i} проверка")),
                detect_share: false,
                is_live: false,
                link: None,
                attaches: Vec::new(),
                elements: Vec::new(),
                delayed_attributes: None,
                msg_type: None,
            },
            notify: Some(true),
            sender_id: None,
            msg_type: None,
            silent: None,
        });
        hasher.update((9_000_000 + i as i64).to_le_bytes());
    }

    MessagingDataset {
        chats,
        contacts,
        messages,
        incoming_with_dups,
        unique_expected_count: message_count,
        send_requests,
        checksum: hex_encode(&hasher.finalize()),
    }
}

/// Populate a `ClientCache` with chats, contacts, and windowed messages.
pub fn build_seeded_cache(ds: &MessagingDataset, message_limit: Option<usize>) -> ClientCache {
    let mut cache = ClientCache::new();
    cache.my_id = 1;
    cache.message_limit = message_limit;
    for c in &ds.chats {
        cache.upsert_chat(c.clone());
    }
    cache.apply_contacts(ds.contacts.clone());
    for (i, msg) in ds.messages.iter().enumerate() {
        let chat_id = 100 + (i % ds.chats.len().max(1)) as i64;
        cache.upsert_message(chat_id, CachedMessage::sent(msg.clone()));
    }
    cache
}
