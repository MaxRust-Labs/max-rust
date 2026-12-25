use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use max_proto::payload::{
    CallHistoryEntry, Chat, Contact, Folder, LoginResponse, Message, MessageLink,
    MessageReactionInfo, NotifFolders, NotifMark, NotifMessage, NotifMsgDelete,
    NotifMsgDeleteRange, NotifMsgReactionsChanged, NotifMsgYouReacted, NotifPresence, NotifProfile,
    NotifTyping, PinnedMessagesState, Presence,
};
use serde::Serialize;

const CONTACT_BATCH_SIZE: usize = 50;
const TYPING_TTL: Duration = Duration::from_secs(6);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MessageUpsertOutcome {
    IgnoredTombstone,
    Inserted,
    UpdatedExisting,
    ReconciledPending,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum SendStatus {
    Pending,
    Sending,
    Uncertain(String),
    Sent,
    Failed(String),
}

#[derive(Debug, Clone, Serialize)]
pub struct CachedMessage {
    pub msg: Message,
    pub status: SendStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deleted_remotely_at: Option<i64>,
    #[serde(default)]
    pub edit_count: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decrypted_text: Option<String>,
}

impl CachedMessage {
    pub fn sent(msg: Message) -> Self {
        Self {
            msg,
            status: SendStatus::Sent,
            deleted_remotely_at: None,
            edit_count: 0,
            decrypted_text: None,
        }
    }

    pub fn is_outgoing(&self, my_id: i64) -> bool {
        my_id != 0 && self.msg.sender == my_id
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum CallLifecycleState {
    Ringing,
    Active,
    Ended { reason: Option<String> },
}

impl CallLifecycleState {
    pub fn is_terminal(&self) -> bool {
        matches!(self, Self::Ended { .. })
    }
}

/// Returns true when a server call history/signaling state represents a terminal outcome.
pub fn is_terminal_call_state(state: Option<&str>) -> bool {
    let Some(raw) = state else {
        return false;
    };
    matches!(
        raw.trim().to_ascii_uppercase().as_str(),
        "ENDED"
            | "FINISHED"
            | "REJECTED"
            | "DECLINED"
            | "MISSED"
            | "CANCELLED"
            | "CANCELED"
            | "FAILED"
            | "BUSY"
            | "HANGUP"
            | "NO_ANSWER"
    )
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TranscriptionEntry {
    pub text: Option<String>,
    pub status: Option<i32>,
}

#[derive(Debug, Clone)]
pub struct TypingEntry {
    pub user_id: i64,
    pub expires_at: Instant,
}

/// Serializable point-in-time snapshot of `ClientCache`.
#[derive(Debug, Clone, Serialize)]
pub struct ClientCacheSnapshot {
    pub my_id: i64,
    pub my_name: String,
    pub chats: HashMap<i64, Chat>,
    pub contacts: HashMap<i64, Contact>,
    pub messages: HashMap<i64, Vec<CachedMessage>>,
    pub presence: HashMap<i64, Presence>,
    pub folders: Vec<Folder>,
    pub folders_order: Vec<String>,
    pub folder_sync: i64,
    pub last_cid: i64,
}

/// In-memory client state cache (chats, contacts, messages, presence, folders, typing).
#[derive(Debug, Default, Serialize)]
pub struct ClientCache {
    pub my_id: i64,
    pub my_name: String,
    pub chats: HashMap<i64, Chat>,
    pub contacts: HashMap<i64, Contact>,
    pub requested_contacts: HashSet<i64>,
    pub pending_contact_ids: Vec<i64>,
    pub messages: HashMap<i64, Vec<CachedMessage>>,
    pub presence: HashMap<i64, Presence>,
    pub folders: Vec<Folder>,
    pub folders_order: Vec<String>,
    pub folder_sync: i64,
    /// Maximum confirmed messages retained per chat. Pending sends are kept separately.
    #[serde(skip)]
    pub message_limit: Option<usize>,
    pub history_loaded: HashSet<i64>,
    pub history_loading: HashSet<i64>,
    pub history_exhausted: HashSet<i64>,
    #[serde(skip)]
    pub typing: HashMap<i64, Vec<TypingEntry>>,
    #[serde(skip)]
    pub deleted_tombstones: HashMap<i64, HashSet<i64>>,
    #[serde(skip)]
    pub deleted_ranges: HashMap<i64, Vec<(i64, i64)>>,
    #[serde(skip)]
    pub pinned_states: HashMap<i64, PinnedMessagesState>,
    #[serde(skip)]
    pub active_subscriptions: HashSet<(i64, i64)>,
    #[serde(skip)]
    pub comment_counts: HashMap<(i64, i64), i32>,
    #[serde(skip)]
    pub(crate) left_chats: HashSet<i64>,
    #[serde(skip)]
    pub transcriptions: HashMap<(i64, i64, i64), TranscriptionEntry>,
    #[serde(skip)]
    pub call_history: HashMap<String, CallHistoryEntry>,
    #[serde(skip)]
    pub call_states: HashMap<String, CallLifecycleState>,
    pub last_cid: i64,
}

impl ClientCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// Create a cloneable, serializable snapshot of the cached state.
    pub fn snapshot(&self) -> ClientCacheSnapshot {
        ClientCacheSnapshot {
            my_id: self.my_id,
            my_name: self.my_name.clone(),
            chats: self.chats.clone(),
            contacts: self.contacts.clone(),
            messages: self.messages.clone(),
            presence: self.presence.clone(),
            folders: self.folders.clone(),
            folders_order: self.folders_order.clone(),
            folder_sync: self.folder_sync,
            last_cid: self.last_cid,
        }
    }

    /// Generate a monotonically increasing client message ID (`cid`).
    pub fn next_cid(&mut self, now_ms: i64) -> i64 {
        let cid = now_ms.max(self.last_cid + 1);
        self.last_cid = cid;
        cid
    }

    pub fn prune_expired(&mut self, now: Instant) {
        self.typing.retain(|_, entries| {
            entries.retain(|e| e.expires_at > now);
            !entries.is_empty()
        });
    }

    pub fn apply_login(&mut self, resp: &LoginResponse) {
        if let Some(profile) = &resp.profile {
            self.my_id = profile.contact.id;
            self.my_name = profile.contact.display_name();
            self.contacts
                .insert(profile.contact.id, profile.contact.clone());
        }
        for contact in &resp.contacts {
            self.contacts.insert(contact.id, contact.clone());
        }
        for chat in &resp.chats {
            let chat_id = chat.id;
            if let Some(last_msg) = chat.last_message.clone() {
                self.upsert_message(chat_id, CachedMessage::sent(last_msg));
            }
            self.upsert_chat(chat.clone());
        }
        for (&chat_id, msgs) in &resp.messages {
            for msg in msgs {
                self.upsert_message(chat_id, CachedMessage::sent(msg.clone()));
            }
        }
        if self.my_id == 0 {
            self.my_id = self.infer_my_id();
        }
        if self.my_id != 0 {
            if let Some(me) = self.contacts.get(&self.my_id) {
                self.my_name = me.display_name();
            } else if !self.requested_contacts.contains(&self.my_id) {
                self.requested_contacts.insert(self.my_id);
                self.pending_contact_ids.push(self.my_id);
            }
        }
        self.collect_all_unknown_contacts();
    }

    pub fn apply_contacts(&mut self, contacts: Vec<Contact>) {
        for contact in contacts {
            if contact.id == self.my_id && self.my_id != 0 {
                self.my_name = contact.display_name();
            }
            self.contacts.insert(contact.id, contact);
        }
    }

    pub fn apply_chat_history(&mut self, chat_id: i64, chat: Option<Chat>, messages: Vec<Message>) {
        self.history_loading.remove(&chat_id);
        self.history_loaded.insert(chat_id);
        if messages.is_empty() {
            self.history_exhausted.insert(chat_id);
        }
        if let Some(c) = chat {
            self.upsert_chat(c);
        }
        if messages.len() <= 1 {
            for msg in messages {
                self.collect_message_senders(&msg);
                self.upsert_message(chat_id, CachedMessage::sent(msg));
            }
            return;
        }

        // Pre-collect senders and filter tombstones/deleted ranges before taking the list borrow.
        let mut eligible = Vec::with_capacity(messages.len());
        for msg in messages {
            self.collect_message_senders(&msg);
            if msg.id != 0
                && (self.is_tombstoned(chat_id, msg.id)
                    || self.is_in_deleted_range(chat_id, msg.time))
            {
                continue;
            }
            eligible.push(CachedMessage::sent(msg));
        }
        if eligible.is_empty() {
            return;
        }

        let limit = self.message_limit;
        let list = self.messages.entry(chat_id).or_default();

        // Build a page-scoped index only for the duration of merging this batch.
        let mut id_index: HashMap<i64, usize> = HashMap::with_capacity(list.len() + eligible.len());
        let mut pending_cid_index: Option<HashMap<i64, usize>> = None;
        for (idx, existing) in list.iter().enumerate() {
            if existing.msg.id != 0 {
                id_index.insert(existing.msg.id, idx);
            } else if let Some(cid) = existing.msg.cid {
                pending_cid_index
                    .get_or_insert_with(HashMap::new)
                    .insert(cid, idx);
            }
        }

        let mut needs_sort = false;
        let mut prev_tail_key = list.last().map(msg_sort_key);
        let mut added_or_confirmed = false;

        for entry in eligible {
            if entry.msg.id != 0 {
                if let Some(&pos) = id_index.get(&entry.msg.id) {
                    let old_key = msg_sort_key(&list[pos]);
                    let merged = merge_cached_message(&list[pos], entry);
                    let new_key = msg_sort_key(&merged);
                    list[pos] = merged;
                    if new_key != old_key {
                        needs_sort = true;
                    }
                    continue;
                }
            }
            if let Some(cid) = entry.msg.cid {
                if let Some(pos) = pending_cid_index.as_mut().and_then(|map| map.remove(&cid)) {
                    let old_key = msg_sort_key(&list[pos]);
                    let mut reconciled = entry;
                    let old = &list[pos];
                    if reconciled.deleted_remotely_at.is_none() {
                        reconciled.deleted_remotely_at = old.deleted_remotely_at;
                    }
                    if reconciled.decrypted_text.is_none() {
                        reconciled.decrypted_text = old.decrypted_text.clone();
                    }
                    reconciled.edit_count = reconciled.edit_count.max(old.edit_count);
                    if reconciled.msg.reaction_info.is_none() {
                        reconciled.msg.reaction_info = old.msg.reaction_info.clone();
                    }
                    let new_key = msg_sort_key(&reconciled);
                    let new_id = reconciled.msg.id;
                    list[pos] = reconciled;
                    if new_id != 0 {
                        id_index.insert(new_id, pos);
                        added_or_confirmed = true;
                    } else if let Some(map) = pending_cid_index.as_mut() {
                        map.insert(cid, pos);
                    }
                    if new_key != old_key {
                        needs_sort = true;
                    }
                    continue;
                }
            }
            let new_key = msg_sort_key(&entry);
            let new_id = entry.msg.id;
            let new_cid = entry.msg.cid;
            let pos = list.len();
            if let Some(tail) = prev_tail_key {
                if new_key < tail {
                    needs_sort = true;
                } else {
                    prev_tail_key = Some(new_key);
                }
            } else {
                prev_tail_key = Some(new_key);
            }
            list.push(entry);
            if new_id != 0 {
                id_index.insert(new_id, pos);
                added_or_confirmed = true;
            } else if let Some(cid) = new_cid {
                pending_cid_index
                    .get_or_insert_with(HashMap::new)
                    .insert(cid, pos);
            }
        }

        if needs_sort {
            sort_messages(list);
        }
        if added_or_confirmed {
            trim_confirmed(list, limit);
        }
    }

    pub fn apply_message_sent(
        &mut self,
        origin_chat_id: i64,
        target_chat_id: i64,
        cid: i64,
        chat: Option<Chat>,
        confirmed: Option<Message>,
        mark: i64,
    ) {
        let resolved_chat = if target_chat_id != 0 {
            target_chat_id
        } else {
            origin_chat_id
        };
        if let Some(c) = chat {
            self.upsert_chat(c);
        }
        if let Some(confirmed) = confirmed {
            self.reconcile_sent_message(origin_chat_id, resolved_chat, cid, confirmed.clone());
            if let Some(c) = self.chats.get_mut(&resolved_chat) {
                if c.last_message
                    .as_ref()
                    .map(|m| confirmed.time >= m.time)
                    .unwrap_or(true)
                {
                    c.last_message = Some(confirmed.clone());
                }
                if confirmed.time > c.last_event_time {
                    c.last_event_time = confirmed.time;
                }
                if mark > 0 && self.my_id != 0 {
                    c.participants.insert(self.my_id, mark);
                }
            }
        }
    }

    pub fn apply_message_send_failed(&mut self, chat_id: i64, cid: i64, reason: String) {
        self.set_message_send_status(chat_id, cid, SendStatus::Failed(reason));
    }

    pub fn find_message_by_cid(&self, chat_id: i64, cid: i64) -> Option<&CachedMessage> {
        self.messages
            .get(&chat_id)
            .and_then(|list| list.iter().find(|m| m.msg.cid == Some(cid)))
    }

    pub fn set_message_send_status(&mut self, chat_id: i64, cid: i64, status: SendStatus) {
        if let Some(list) = self.messages.get_mut(&chat_id) {
            if let Some(entry) = list.iter_mut().find(|m| m.msg.cid == Some(cid)) {
                entry.status = status;
            }
        }
    }

    pub fn apply_message_edited(&mut self, chat_id: i64, edited: Message) {
        let edited_id = edited.id;
        self.upsert_message(chat_id, CachedMessage::sent(edited.clone()));
        let canonical = self
            .messages
            .get(&chat_id)
            .and_then(|list| list.iter().find(|m| m.msg.id == edited_id))
            .map(|m| m.msg.clone());
        if let Some(chat) = self.chats.get_mut(&chat_id) {
            if chat.last_message.as_ref().map(|m| m.id) == Some(edited_id) {
                let current_ut = chat
                    .last_message
                    .as_ref()
                    .and_then(|m| m.update_time)
                    .unwrap_or(0);
                let next = canonical.unwrap_or(edited);
                let next_ut = next.update_time.unwrap_or(0);
                if !(current_ut > 0 && next_ut < current_ut) {
                    chat.last_message = Some(next);
                }
            }
        }
    }

    pub fn apply_messages_deleted(&mut self, chat_id: i64, message_ids: &[i64]) {
        self.remove_messages(chat_id, message_ids);
    }

    pub fn apply_chat_marked_read(&mut self, chat_id: i64, mark: i64, unread: i32) {
        if let Some(chat) = self.chats.get_mut(&chat_id) {
            let existing = if self.my_id != 0 {
                chat.participants.get(&self.my_id).copied().unwrap_or(0)
            } else {
                0
            };
            if self.my_id != 0 && mark > 0 && mark < existing {
                return;
            }
            chat.new_messages = unread.max(0);
            if self.my_id != 0 && mark > 0 {
                chat.participants.insert(self.my_id, mark);
            }
        }
    }

    pub fn apply_incoming_message(&mut self, notif: &NotifMessage) {
        let chat_id = notif.chat_id;
        if let Some(chat) = &notif.chat {
            self.upsert_chat(chat.clone());
        }
        let msg = notif.message.clone();
        let sender = msg.sender;
        let is_edit = msg.is_edited();
        self.collect_message_senders(&msg);

        if let Some(entries) = self.typing.get_mut(&chat_id) {
            entries.retain(|e| e.user_id != sender);
        }

        let outcome = if let Some(cid) = msg.cid {
            self.reconcile_sent_message(chat_id, chat_id, cid, msg.clone())
        } else {
            self.upsert_message_outcome(chat_id, CachedMessage::sent(msg.clone()))
        };

        if matches!(outcome, MessageUpsertOutcome::IgnoredTombstone) {
            return;
        }

        let should_increment_unread =
            sender != self.my_id && !is_edit && matches!(outcome, MessageUpsertOutcome::Inserted);

        if let Some(chat) = self.chats.get_mut(&chat_id) {
            if chat
                .last_message
                .as_ref()
                .map(|m| msg.time >= m.time || m.id == msg.id)
                .unwrap_or(true)
            {
                chat.last_message = Some(msg);
            }
            if let Some(last) = &chat.last_message {
                if last.time > chat.last_event_time {
                    chat.last_event_time = last.time;
                }
            }
            if let Some(unread) = notif.unread {
                chat.new_messages = unread.max(0);
            } else if should_increment_unread {
                chat.new_messages = chat.new_messages.saturating_add(1);
            }
            if let Some(mark) = notif.mark {
                if self.my_id != 0 && mark > 0 {
                    chat.participants.insert(self.my_id, mark);
                }
            }
        } else {
            let mut new_chat = Chat {
                id: chat_id,
                chat_type: "DIALOG".to_owned(),
                last_event_time: msg.time,
                new_messages: notif
                    .unread
                    .map(|u| u.max(0))
                    .unwrap_or(if should_increment_unread { 1 } else { 0 }),
                last_message: Some(msg),
                ..Default::default()
            };
            if sender != 0 {
                new_chat.participants.insert(sender, 0);
            }
            self.chats.insert(chat_id, new_chat);
        }
    }

    pub fn apply_typing(&mut self, notif: &NotifTyping, now: Instant) {
        if notif.user_id != 0 && notif.user_id != self.my_id {
            self.queue_contact_if_unknown(notif.user_id);
            let entries = self.typing.entry(notif.chat_id).or_default();
            let expires_at = now + TYPING_TTL;
            if let Some(existing) = entries.iter_mut().find(|e| e.user_id == notif.user_id) {
                existing.expires_at = expires_at;
            } else {
                entries.push(TypingEntry {
                    user_id: notif.user_id,
                    expires_at,
                });
            }
        }
    }

    pub fn apply_read_mark(&mut self, notif: &NotifMark) {
        if let Some(chat) = self.chats.get_mut(&notif.chat_id) {
            let existing = if notif.user_id != 0 {
                chat.participants.get(&notif.user_id).copied().unwrap_or(0)
            } else {
                0
            };
            let is_stale = notif.user_id != 0 && notif.mark < existing;
            if is_stale {
                return;
            }
            if notif.user_id != 0 {
                chat.participants.insert(notif.user_id, notif.mark);
            }
            if notif.user_id == self.my_id && self.my_id != 0 {
                chat.new_messages = notif.unread.max(0);
            }
        }
    }

    pub fn apply_chat_updated(&mut self, chat: Chat) {
        if let Some(partner) = chat.dialog_partner_id(self.my_id) {
            self.queue_contact_if_unknown(partner);
        }
        if let Some(last) = &chat.last_message {
            self.collect_message_senders(last);
        }
        self.upsert_chat(chat);
    }

    pub fn apply_presence(&mut self, notif: &NotifPresence) {
        self.apply_presence_map([(notif.user_id, notif.presence.clone())]);
    }

    pub fn apply_presence_map<I>(&mut self, entries: I)
    where
        I: IntoIterator<Item = (i64, Presence)>,
    {
        for (uid, pres) in entries {
            if uid == 0 {
                continue;
            }
            // Only positive timestamps are comparable. An absent/hidden
            // timestamp must be able to clear a previously online state.
            let seen = pres.seen_ms();
            if seen > 0
                && self
                    .presence
                    .get(&uid)
                    .is_some_and(|old| old.seen_ms() > seen)
            {
                continue;
            }
            self.presence.insert(uid, pres);
        }
    }

    pub fn apply_reactions_changed(&mut self, notif: &NotifMsgReactionsChanged) {
        if let Some(list) = self.messages.get_mut(&notif.chat_id) {
            if let Some(entry) = list.iter_mut().find(|m| m.msg.id == notif.message_id) {
                let your_reaction = entry
                    .msg
                    .reaction_info
                    .as_ref()
                    .and_then(|r| r.your_reaction.clone());
                entry.msg.reaction_info = Some(MessageReactionInfo {
                    counters: notif.counters.clone(),
                    total_count: notif.total_count,
                    your_reaction,
                });
            }
        }
    }

    pub fn apply_you_reacted(&mut self, notif: &NotifMsgYouReacted) {
        if let Some(info) = &notif.reaction_info {
            self.apply_message_reaction_info(notif.chat_id, notif.message_id, info.clone());
        }
    }

    pub fn apply_message_reaction_info(
        &mut self,
        chat_id: i64,
        message_id: i64,
        info: MessageReactionInfo,
    ) {
        if let Some(list) = self.messages.get_mut(&chat_id) {
            if let Some(entry) = list.iter_mut().find(|m| m.msg.id == message_id) {
                entry.msg.reaction_info = Some(info);
            }
        }
    }

    pub fn apply_folders(&mut self, notif: NotifFolders) {
        if notif.folders.is_empty()
            && !self.folders.is_empty()
            && notif.folder_sync == self.folder_sync
        {
            return;
        }
        self.folder_sync = notif.folder_sync;
        self.folders = notif.folders;
        if !notif.folders_order.is_empty() || self.folders.is_empty() {
            self.folders_order = dedup_folder_order(&notif.folders_order);
        }
    }

    pub fn apply_profile(&mut self, notif: &NotifProfile) {
        self.my_id = notif.profile.contact.id;
        self.my_name = notif.profile.contact.display_name();
        self.contacts
            .insert(notif.profile.contact.id, notif.profile.contact.clone());
    }

    /// Store a transcription result keyed strictly by `(chat_id, message_id, media_id)` (`V06`).
    /// Never lets a late `Processing`, `MediaNotReady`, or `Failed` response overwrite a settled `Success`.
    pub fn apply_transcription(
        &mut self,
        chat_id: i64,
        message_id: i64,
        media_id: i64,
        text: Option<String>,
        status: Option<i32>,
    ) {
        use max_proto::payload::TranscriptionStatus;
        let key = (chat_id, message_id, media_id);
        let incoming_status = status.and_then(TranscriptionStatus::from_i32);
        if let Some(existing) = self.transcriptions.get(&key) {
            let existing_is_success = existing.status.and_then(TranscriptionStatus::from_i32)
                == Some(TranscriptionStatus::Success)
                && existing.text.is_some();
            if existing_is_success && incoming_status != Some(TranscriptionStatus::Success) {
                return;
            }
            if existing_is_success && text.is_none() {
                return;
            }
        }
        self.transcriptions
            .insert(key, TranscriptionEntry { text, status });
    }

    /// Retrieve the latest transcription entry for `(chat_id, message_id, media_id)`.
    pub fn transcription(
        &self,
        chat_id: i64,
        message_id: i64,
        media_id: i64,
    ) -> Option<&TranscriptionEntry> {
        self.transcriptions.get(&(chat_id, message_id, media_id))
    }

    pub fn apply_notif_delete(&mut self, notif: &NotifMsgDelete) {
        self.remove_messages(notif.chat_id, &notif.message_ids);
    }

    pub fn apply_notif_delete_preserving(&mut self, notif: &NotifMsgDelete, deleted_at_ms: i64) {
        if notif.message_ids.is_empty() {
            return;
        }
        let id_set: HashSet<i64> = notif.message_ids.iter().copied().collect();
        if let Some(list) = self.messages.get_mut(&notif.chat_id) {
            for cm in list.iter_mut() {
                if id_set.contains(&cm.msg.id) {
                    cm.deleted_remotely_at.get_or_insert(deleted_at_ms);
                }
            }
        }
    }

    pub fn record_deleted_range(&mut self, chat_id: i64, start_time: i64, end_time: i64) {
        if end_time < start_time || end_time == 0 {
            return;
        }
        let ranges = self.deleted_ranges.entry(chat_id).or_default();
        if !ranges.contains(&(start_time, end_time)) {
            ranges.push((start_time, end_time));
        }
    }

    pub fn is_in_deleted_range(&self, chat_id: i64, time: i64) -> bool {
        self.deleted_ranges.get(&chat_id).is_some_and(|ranges| {
            ranges
                .iter()
                .any(|&(start, end)| time >= start && time <= end)
        })
    }

    /// Apply a `PinnedMessagesState` update (`240`, `242`, `243`).
    ///
    /// Duplicate or older updates (`incoming.last_pinned_update_time <= existing`) are ignored
    /// without altering the counter. Returns `true` when a chain gap is detected and the caller
    /// should resynchronize via `GET_PINNED_MESSAGE_STATES (240)`.
    pub fn apply_pinned_state(&mut self, incoming: &PinnedMessagesState) -> bool {
        if incoming.chat_id == 0 {
            return false;
        }
        let mut needs_resync = false;
        if let Some(existing) = self.pinned_states.get(&incoming.chat_id) {
            if incoming.last_pinned_update_time != 0
                && existing.last_pinned_update_time != 0
                && incoming.last_pinned_update_time <= existing.last_pinned_update_time
            {
                return false;
            }
            if incoming.prev_pinned_update_time != 0
                && existing.last_pinned_update_time != 0
                && incoming.prev_pinned_update_time != existing.last_pinned_update_time
            {
                needs_resync = true;
            }
        }
        self.pinned_states
            .insert(incoming.chat_id, incoming.clone());
        needs_resync
    }

    pub fn set_subscription(&mut self, chat_id: i64, post_id: i64, subscribe: bool) {
        if chat_id == 0 {
            return;
        }
        if subscribe {
            self.active_subscriptions.insert((chat_id, post_id));
        } else {
            self.active_subscriptions.remove(&(chat_id, post_id));
        }
    }

    pub fn clear_account_subscriptions(&mut self) {
        self.active_subscriptions.clear();
        self.pinned_states.clear();
        self.comment_counts.clear();
    }

    pub fn set_comment_count(&mut self, chat_id: i64, post_id: i64, total_count: i32) {
        if chat_id != 0 && post_id != 0 {
            self.comment_counts
                .insert((chat_id, post_id), total_count.max(0));
        }
    }

    /// Apply `NOTIF_MSG_DELETE_RANGE (140)` in standard delete mode.
    ///
    /// Comment-thread events (`post_id != 0`) are ignored here so they cannot mutate
    /// main-chat history or previews.
    pub fn apply_notif_delete_range(&mut self, notif: &NotifMsgDeleteRange) {
        let Some(chat_snapshot) = notif.chat.as_ref() else {
            return;
        };
        if notif.is_comment_thread() || notif.end_time < notif.start_time || notif.end_time == 0 {
            return;
        }
        let chat_id = chat_snapshot.id;
        let start = notif.start_time;
        let end = notif.end_time;
        self.record_deleted_range(chat_id, start, end);

        let removed_ids: Vec<i64> = if let Some(list) = self.messages.get_mut(&chat_id) {
            let mut ids = Vec::new();
            for cm in list.iter() {
                if cm.msg.time >= start && cm.msg.time <= end && cm.msg.id != 0 {
                    ids.push(cm.msg.id);
                }
            }
            list.retain(|cm| !(cm.msg.time >= start && cm.msg.time <= end));
            ids
        } else {
            Vec::new()
        };
        if !removed_ids.is_empty() {
            let tombstones = self.deleted_tombstones.entry(chat_id).or_default();
            tombstones.extend(removed_ids.iter().copied());
        }

        // Update chat snapshot metadata without resurrecting deleted messages.
        self.upsert_chat(chat_snapshot.clone());

        let new_last = self.latest_non_tombstoned_message(chat_id);
        let id_set: HashSet<i64> = removed_ids.into_iter().collect();
        if let Some(chat) = self.chats.get_mut(&chat_id) {
            let last_removed = chat
                .last_message
                .as_ref()
                .is_some_and(|m| (m.time >= start && m.time <= end) || id_set.contains(&m.id));
            if last_removed {
                chat.last_message = new_last;
            }
            let pinned_removed = chat
                .pinned_message
                .as_ref()
                .is_some_and(|m| (m.time >= start && m.time <= end) || id_set.contains(&m.id));
            if pinned_removed {
                chat.pinned_message = None;
            }
        }
    }

    /// Apply `NOTIF_MSG_DELETE_RANGE (140)` in anti-delete mode (`preserve_deleted_messages = true`).
    pub fn apply_notif_delete_range_preserving(
        &mut self,
        notif: &NotifMsgDeleteRange,
        deleted_at_ms: i64,
    ) {
        let Some(chat_snapshot) = notif.chat.as_ref() else {
            return;
        };
        if notif.is_comment_thread() || notif.end_time < notif.start_time || notif.end_time == 0 {
            return;
        }
        let chat_id = chat_snapshot.id;
        let start = notif.start_time;
        let end = notif.end_time;
        if let Some(list) = self.messages.get_mut(&chat_id) {
            for cm in list.iter_mut() {
                if cm.msg.time >= start && cm.msg.time <= end {
                    cm.deleted_remotely_at.get_or_insert(deleted_at_ms);
                }
            }
        }
        self.upsert_chat(chat_snapshot.clone());
    }

    /// Insert an optimistic outgoing message immediately when the user initiates send.
    pub fn add_optimistic_message(
        &mut self,
        chat_id: i64,
        cid: i64,
        text: String,
        now_ms: i64,
        reply_to: Option<Message>,
    ) {
        self.add_optimistic_message_with_status(
            chat_id,
            cid,
            text,
            now_ms,
            reply_to,
            SendStatus::Pending,
        );
    }

    pub fn add_optimistic_message_with_status(
        &mut self,
        chat_id: i64,
        cid: i64,
        text: String,
        now_ms: i64,
        reply_to: Option<Message>,
        status: SendStatus,
    ) {
        let link = reply_to.map(|target| MessageLink {
            link_type: "REPLY".to_owned(),
            chat_id: if chat_id != 0 { Some(chat_id) } else { None },
            message_id: Some(target.id),
            message: Some(Box::new(target)),
        });
        let msg = Message {
            id: 0,
            time: now_ms,
            update_time: None,
            sender: self.my_id,
            cid: Some(cid),
            text,
            msg_type: Some("USER".to_owned()),
            status: None,
            attaches: Vec::new(),
            link,
            elements: Vec::new(),
            options: None,
            reaction_info: None,
            delayed_attributes: None,
        };
        let entry = CachedMessage {
            msg: msg.clone(),
            status,
            deleted_remotely_at: None,
            edit_count: 0,
            decrypted_text: None,
        };
        self.upsert_message(chat_id, entry);
        if let Some(chat) = self.chats.get_mut(&chat_id) {
            chat.last_message = Some(msg);
            if now_ms > chat.last_event_time {
                chat.last_event_time = now_ms;
            }
        }
    }

    /// Drain newly discovered unknown contact IDs split into batches of 50 for `CONTACT_INFO (32)`.
    pub fn drain_unknown_contact_batches(&mut self) -> Vec<Vec<i64>> {
        if self.pending_contact_ids.is_empty() {
            return Vec::new();
        }
        let ids = std::mem::take(&mut self.pending_contact_ids);
        ids.chunks(CONTACT_BATCH_SIZE).map(|c| c.to_vec()).collect()
    }

    /// Collect all unknown contact IDs from current chats and messages into `pending_contact_ids`.
    pub fn collect_all_unknown_contacts(&mut self) {
        let mut candidate_ids = Vec::new();
        for chat in self.chats.values() {
            if let Some(partner) = chat.dialog_partner_id(self.my_id) {
                candidate_ids.push(partner);
            }
            if let Some(last) = &chat.last_message {
                if last.sender != 0 {
                    candidate_ids.push(last.sender);
                }
            }
        }
        for msgs in self.messages.values() {
            for cm in msgs {
                if cm.msg.sender != 0 {
                    candidate_ids.push(cm.msg.sender);
                }
                if let Some(linked) = cm.msg.link.as_ref().and_then(|l| l.message.as_ref()) {
                    if linked.sender != 0 {
                        candidate_ids.push(linked.sender);
                    }
                }
            }
        }
        for uid in candidate_ids {
            self.queue_contact_if_unknown(uid);
        }
    }

    fn collect_message_senders(&mut self, msg: &Message) {
        if msg.sender != 0 {
            self.queue_contact_if_unknown(msg.sender);
        }
        if let Some(linked) = msg.link.as_ref().and_then(|l| l.message.as_ref()) {
            if linked.sender != 0 {
                self.queue_contact_if_unknown(linked.sender);
            }
        }
    }

    fn queue_contact_if_unknown(&mut self, user_id: i64) {
        if user_id <= 0 || user_id == self.my_id {
            return;
        }
        if self.contacts.contains_key(&user_id) || self.requested_contacts.contains(&user_id) {
            return;
        }
        self.requested_contacts.insert(user_id);
        self.pending_contact_ids.push(user_id);
    }

    pub fn upsert_chat(&mut self, mut incoming: Chat) {
        incoming.new_messages = incoming.new_messages.max(0);
        let chat_id = incoming.id;
        if self.left_chats.contains(&chat_id) {
            return;
        }
        if let Some(existing) = self.chats.get(&chat_id) {
            if incoming.participants.is_empty() && !existing.participants.is_empty() {
                incoming.participants = existing.participants.clone();
            }
            if incoming.title.is_none() && existing.title.is_some() {
                incoming.title = existing.title.clone();
            }
            if incoming.base_icon_url.is_none() && existing.base_icon_url.is_some() {
                incoming.base_icon_url = existing.base_icon_url.clone();
            }
            if incoming.base_raw_icon_url.is_none() && existing.base_raw_icon_url.is_some() {
                incoming.base_raw_icon_url = existing.base_raw_icon_url.clone();
            }
            if incoming.icon.is_none() && existing.icon.is_some() {
                incoming.icon = existing.icon.clone();
            }
            if incoming.last_message.is_none() && existing.last_message.is_some() {
                incoming.last_message = existing.last_message.clone();
            }
            if incoming.last_mention_message_id == 0 && existing.last_mention_message_id != 0 {
                incoming.last_mention_message_id = existing.last_mention_message_id;
            }
            if incoming.participants_count == 0 && existing.participants_count > 0 {
                incoming.participants_count = existing.participants_count;
            }
        }
        if incoming.last_message.as_ref().is_some_and(|m| {
            (m.id != 0 && self.is_tombstoned(chat_id, m.id))
                || self.is_in_deleted_range(chat_id, m.time)
        }) {
            incoming.last_message = self.latest_non_tombstoned_message(chat_id);
        }
        if incoming.pinned_message.as_ref().is_some_and(|m| {
            (m.id != 0 && self.is_tombstoned(chat_id, m.id))
                || self.is_in_deleted_range(chat_id, m.time)
        }) {
            incoming.pinned_message = None;
        }
        self.chats.insert(chat_id, incoming);
    }

    /// Merge a brief `Chat` representation (such as from `commonChats` / opcode `198`)
    /// without overwriting populated fields of an existing full local `Chat` model.
    pub fn merge_chat_summary(&mut self, mut incoming: Chat) {
        incoming.new_messages = incoming.new_messages.max(0);
        let chat_id = incoming.id;
        if self.left_chats.contains(&chat_id) {
            return;
        }
        let Some(existing) = self.chats.get_mut(&chat_id) else {
            self.upsert_chat(incoming);
            return;
        };
        if existing.chat_type.is_empty() && !incoming.chat_type.is_empty() {
            existing.chat_type = incoming.chat_type;
        }
        if existing.status.is_none() {
            existing.status = incoming.status;
        }
        if existing.owner.is_none() {
            existing.owner = incoming.owner;
        }
        if existing.title.is_none() {
            existing.title = incoming.title;
        }
        if existing.participants.is_empty() && !incoming.participants.is_empty() {
            existing.participants = incoming.participants;
        }
        if existing.participants_count == 0 && incoming.participants_count > 0 {
            existing.participants_count = incoming.participants_count;
        }
        if existing.last_mention_message_id == 0 && incoming.last_mention_message_id != 0 {
            existing.last_mention_message_id = incoming.last_mention_message_id;
        }
        if existing.last_event_time == 0 && incoming.last_event_time != 0 {
            existing.last_event_time = incoming.last_event_time;
        }
        if existing.modified == 0 && incoming.modified != 0 {
            existing.modified = incoming.modified;
        }
        if existing.prev_message_id.is_none() {
            existing.prev_message_id = incoming.prev_message_id;
        }
        if existing.cid.is_none() {
            existing.cid = incoming.cid;
        }
        if existing.description.is_none() {
            existing.description = incoming.description;
        }
        if existing.base_icon_url.is_none() {
            existing.base_icon_url = incoming.base_icon_url;
        }
        if existing.base_raw_icon_url.is_none() {
            existing.base_raw_icon_url = incoming.base_raw_icon_url;
        }
        if existing.icon.is_none() {
            existing.icon = incoming.icon;
        }
        if existing.options.is_empty() && !incoming.options.is_empty() {
            existing.options = incoming.options;
        }
    }

    pub(crate) fn mark_chat_left(&mut self, chat_id: i64) {
        self.left_chats.insert(chat_id);
        self.chats.remove(&chat_id);
    }

    pub(crate) fn clear_chat_left(&mut self, chat_id: i64) {
        self.left_chats.remove(&chat_id);
    }

    pub(crate) fn clear_chat_messages_up_to(&mut self, chat_id: i64, last_event_time: i64) {
        let mut removed_ids = Vec::new();
        let new_last = if let Some(list) = self.messages.get_mut(&chat_id) {
            for cm in list.iter() {
                if cm.msg.time <= last_event_time && cm.msg.id != 0 {
                    removed_ids.push(cm.msg.id);
                }
            }
            list.retain(|cm| cm.msg.time > last_event_time);
            list.last().map(|cm| cm.msg.clone())
        } else {
            None
        };
        if !removed_ids.is_empty() {
            let tombstones = self.deleted_tombstones.entry(chat_id).or_default();
            tombstones.extend(removed_ids.iter().copied());
        }
        let id_set: HashSet<i64> = removed_ids.into_iter().collect();
        if let Some(chat) = self.chats.get_mut(&chat_id) {
            let last_removed = chat
                .last_message
                .as_ref()
                .is_some_and(|m| m.time <= last_event_time || id_set.contains(&m.id));
            if last_removed {
                chat.last_message = new_last;
            }
            let pinned_removed = chat
                .pinned_message
                .as_ref()
                .is_some_and(|m| m.time <= last_event_time || id_set.contains(&m.id));
            if pinned_removed {
                chat.pinned_message = None;
            }
        }
    }

    fn is_tombstoned(&self, chat_id: i64, message_id: i64) -> bool {
        message_id != 0
            && self
                .deleted_tombstones
                .get(&chat_id)
                .is_some_and(|set| set.contains(&message_id))
    }

    fn latest_non_tombstoned_message(&self, chat_id: i64) -> Option<Message> {
        self.messages.get(&chat_id).and_then(|list| {
            list.iter()
                .rev()
                .find(|m| {
                    !self.is_tombstoned(chat_id, m.msg.id)
                        && !self.is_in_deleted_range(chat_id, m.msg.time)
                })
                .map(|m| m.msg.clone())
        })
    }

    pub fn upsert_message(&mut self, chat_id: i64, entry: CachedMessage) {
        self.upsert_message_outcome(chat_id, entry);
    }

    fn upsert_message_outcome(
        &mut self,
        chat_id: i64,
        mut entry: CachedMessage,
    ) -> MessageUpsertOutcome {
        if entry.msg.id != 0
            && (self.is_tombstoned(chat_id, entry.msg.id)
                || self.is_in_deleted_range(chat_id, entry.msg.time))
        {
            return MessageUpsertOutcome::IgnoredTombstone;
        }
        let list = self.messages.entry(chat_id).or_default();
        if entry.msg.id != 0 {
            if let Some(pos) = list.iter().position(|m| m.msg.id == entry.msg.id) {
                let old_key = msg_sort_key(&list[pos]);
                let merged = merge_cached_message(&list[pos], entry);
                let new_key = msg_sort_key(&merged);
                list[pos] = merged;
                if new_key != old_key {
                    sort_messages(list);
                }
                return MessageUpsertOutcome::UpdatedExisting;
            }
        }
        if let Some(cid) = entry.msg.cid {
            if let Some(pos) = list
                .iter()
                .position(|m| m.msg.id == 0 && m.msg.cid == Some(cid))
            {
                let old_key = msg_sort_key(&list[pos]);
                let old = &list[pos];
                if entry.deleted_remotely_at.is_none() {
                    entry.deleted_remotely_at = old.deleted_remotely_at;
                }
                if entry.decrypted_text.is_none() {
                    entry.decrypted_text = old.decrypted_text.clone();
                }
                entry.edit_count = entry.edit_count.max(old.edit_count);
                if entry.msg.reaction_info.is_none() {
                    entry.msg.reaction_info = old.msg.reaction_info.clone();
                }
                let became_confirmed = entry.msg.id != 0;
                let new_key = msg_sort_key(&entry);
                list[pos] = entry;
                if new_key != old_key {
                    sort_messages(list);
                }
                if became_confirmed {
                    trim_confirmed(list, self.message_limit);
                }
                return MessageUpsertOutcome::ReconciledPending;
            }
        }
        let became_confirmed = entry.msg.id != 0;
        insert_sorted(list, entry);
        if became_confirmed {
            trim_confirmed(list, self.message_limit);
        }
        MessageUpsertOutcome::Inserted
    }

    fn reconcile_sent_message(
        &mut self,
        origin_chat_id: i64,
        target_chat_id: i64,
        cid: i64,
        mut confirmed: Message,
    ) -> MessageUpsertOutcome {
        if confirmed.cid.is_none() {
            confirmed.cid = Some(cid);
        }
        if confirmed.id != 0
            && self
                .deleted_tombstones
                .get(&target_chat_id)
                .is_some_and(|set| set.contains(&confirmed.id))
        {
            if let Some(origin_list) = self.messages.get_mut(&origin_chat_id) {
                origin_list.retain(|m| m.msg.cid != Some(cid));
            }
            return MessageUpsertOutcome::IgnoredTombstone;
        }
        let mut carried_entry = if origin_chat_id != target_chat_id {
            self.messages
                .get_mut(&origin_chat_id)
                .and_then(|origin_list| {
                    origin_list
                        .iter()
                        .position(|m| m.msg.cid == Some(cid))
                        .map(|idx| origin_list.remove(idx))
                })
        } else {
            None
        };
        let list = self.messages.entry(target_chat_id).or_default();
        let outcome = if let Some(pos) = list
            .iter()
            .position(|m| (confirmed.id != 0 && m.msg.id == confirmed.id) || m.msg.cid == Some(cid))
        {
            let existing = list[pos].clone();
            let is_pending = existing.msg.id == 0;
            let base = if let Some(carried) = carried_entry.take() {
                merge_cached_message(&carried, existing)
            } else {
                existing
            };
            list[pos] = merge_cached_message(&base, CachedMessage::sent(confirmed));
            if is_pending {
                MessageUpsertOutcome::ReconciledPending
            } else {
                MessageUpsertOutcome::UpdatedExisting
            }
        } else if let Some(carried) = carried_entry {
            list.push(merge_cached_message(
                &carried,
                CachedMessage::sent(confirmed),
            ));
            MessageUpsertOutcome::ReconciledPending
        } else {
            list.push(CachedMessage::sent(confirmed));
            MessageUpsertOutcome::Inserted
        };
        sort_messages(list);
        trim_confirmed(list, self.message_limit);
        outcome
    }

    fn remove_messages(&mut self, chat_id: i64, ids: &[i64]) {
        if ids.is_empty() {
            return;
        }
        let tombstones = self.deleted_tombstones.entry(chat_id).or_default();
        for &id in ids {
            if id != 0 {
                tombstones.insert(id);
            }
        }
        let id_set: HashSet<i64> = ids.iter().copied().collect();
        let new_last = if let Some(list) = self.messages.get_mut(&chat_id) {
            list.retain(|m| !id_set.contains(&m.msg.id));
            list.last().map(|m| m.msg.clone())
        } else {
            None
        };
        if let Some(chat) = self.chats.get_mut(&chat_id) {
            if chat
                .last_message
                .as_ref()
                .map(|m| id_set.contains(&m.id))
                .unwrap_or(false)
            {
                chat.last_message = new_last;
            }
            if chat
                .pinned_message
                .as_ref()
                .map(|m| id_set.contains(&m.id))
                .unwrap_or(false)
            {
                chat.pinned_message = None;
            }
        }
    }

    /// Infer own user ID from loaded chats when `LOGIN (19)` omits `profile`.
    pub fn infer_my_id(&self) -> i64 {
        if let Some(saved) = self.chats.get(&0) {
            if let Some(owner) = saved.owner.filter(|&id| id > 0) {
                return owner;
            }
            if let Some((&uid, _)) = saved.participants.iter().next() {
                if uid > 0 {
                    return uid;
                }
            }
        }
        for chat in self.chats.values() {
            if chat.chat_type == "DIALOG" && chat.participants.len() == 1 {
                if let Some((&uid, _)) = chat.participants.iter().next() {
                    if uid > 0 {
                        return uid;
                    }
                }
            }
        }
        let mut counts: HashMap<i64, usize> = HashMap::new();
        for chat in self.chats.values() {
            if chat.chat_type == "DIALOG" {
                for &uid in chat.participants.keys() {
                    if uid > 0 {
                        *counts.entry(uid).or_default() += 1;
                    }
                }
            }
        }
        counts
            .into_iter()
            .filter(|(_, count)| *count >= 2)
            .max_by_key(|(_, count)| *count)
            .map(|(uid, _)| uid)
            .unwrap_or(0)
    }

    /// Resolve `0` to the actual Saved Messages chat ID if present in `chats`.
    pub fn resolve_chat_id(&self, requested: i64) -> i64 {
        if requested != 0 {
            return requested;
        }
        if self.chats.contains_key(&0) {
            return 0;
        }
        self.chats
            .values()
            .find(|c| c.is_saved_messages(self.my_id))
            .map(|c| c.id)
            .unwrap_or(0)
    }

    /// Chat IDs sorted newest-first (`sort_timestamp DESC`), optionally filtered case-insensitively.
    pub fn sorted_chat_ids(&self, filter: &str) -> Vec<i64> {
        let query = filter.trim().to_lowercase();
        let mut ids: Vec<i64> = self
            .chats
            .values()
            .filter(|c| c.status.as_deref() != Some("REMOVED"))
            .filter(|c| {
                if query.is_empty() {
                    return true;
                }
                let title = self.chat_title(c.id).to_lowercase();
                if title.contains(&query) {
                    return true;
                }
                c.last_message
                    .as_ref()
                    .map(|m| m.preview().to_lowercase().contains(&query))
                    .unwrap_or(false)
            })
            .map(|c| c.id)
            .collect();

        ids.sort_by(|a, b| {
            let ta = self.chats.get(a).map(Chat::sort_timestamp).unwrap_or(0);
            let tb = self.chats.get(b).map(Chat::sort_timestamp).unwrap_or(0);
            tb.cmp(&ta).then_with(|| a.cmp(b))
        });
        ids
    }

    /// Human-readable title for a chat (resolving dialog partner names via `contacts`).
    pub fn chat_title(&self, chat_id: i64) -> String {
        let Some(chat) = self.chats.get(&chat_id) else {
            return if chat_id == 0 {
                "Избранное".to_owned()
            } else {
                format!("Чат {chat_id}")
            };
        };
        if chat.is_saved_messages(self.my_id) {
            return "Избранное".to_owned();
        }
        if let Some(title) = chat
            .title
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return title.to_owned();
        }
        if let Some(partner_id) = chat.dialog_partner_id(self.my_id) {
            return self.contact_name(partner_id);
        }
        format!("Чат {chat_id}")
    }

    /// Human-readable name for a contact ID.
    pub fn contact_name(&self, user_id: i64) -> String {
        if let Some(contact) = self.contacts.get(&user_id) {
            return contact.display_name();
        }
        if user_id == self.my_id && !self.my_name.is_empty() {
            return self.my_name.clone();
        }
        format!("User {user_id}")
    }

    /// Current user's avatar URL, if their contact profile is cached.
    pub fn my_avatar_url(&self) -> Option<String> {
        if self.my_id == 0 {
            return None;
        }
        self.contacts
            .get(&self.my_id)
            .and_then(|c| c.base_url.as_deref().or(c.base_raw_url.as_deref()))
            .filter(|s| !s.trim().is_empty())
            .map(ToOwned::to_owned)
    }

    /// Display label for a message sender ("Вы" for own messages).
    pub fn sender_label(&self, user_id: i64) -> String {
        if user_id != 0 && user_id == self.my_id {
            "Вы".to_owned()
        } else {
            self.contact_name(user_id)
        }
    }

    /// Return presence of the dialog partner, if this chat is a 1-on-1 dialog.
    pub fn partner_presence(&self, chat_id: i64) -> Option<&Presence> {
        let chat = self.chats.get(&chat_id)?;
        let partner_id = chat.dialog_partner_id(self.my_id)?;
        self.presence.get(&partner_id)
    }

    /// Subtitle shown in chat header (participant count, dialog/channel kind, etc.).
    pub fn chat_subtitle(&self, chat_id: i64) -> String {
        let Some(chat) = self.chats.get(&chat_id) else {
            return String::new();
        };
        if chat.is_saved_messages(self.my_id) {
            return "Сохранённые сообщения".to_owned();
        }
        match chat.chat_type.as_str() {
            "CHANNEL" => {
                let count = chat.participants_count.max(chat.participants.len() as i32);
                if count > 0 {
                    format!("канал · {count} подп.")
                } else {
                    "канал".to_owned()
                }
            }
            "CHAT" => {
                let count = chat.participants_count.max(chat.participants.len() as i32);
                if count > 0 {
                    format!("{count} уч.")
                } else {
                    "группа".to_owned()
                }
            }
            "DIALOG" => {
                if chat.is_service_chat() {
                    "служебный".to_owned()
                } else if let Some(pid) = chat.dialog_partner_id(self.my_id) {
                    if self
                        .contacts
                        .get(&pid)
                        .map(Contact::is_bot)
                        .unwrap_or(false)
                    {
                        "бот".to_owned()
                    } else {
                        "диалог".to_owned()
                    }
                } else {
                    "диалог".to_owned()
                }
            }
            _ => String::new(),
        }
    }

    /// Format active typing indicator string for a chat, if anyone is typing.
    pub fn typing_label(&self, chat_id: i64, now: Instant) -> Option<String> {
        let entries = self.typing.get(&chat_id)?;
        let names: Vec<String> = entries
            .iter()
            .filter(|e| e.expires_at > now)
            .map(|e| self.contact_name(e.user_id))
            .collect();
        match names.len() {
            0 => None,
            1 => Some(format!("печатает {}...", names[0])),
            2 => Some(format!("печатают {} и {}...", names[0], names[1])),
            n => Some(format!("печатают {} и ещё {}...", names[0], n - 1)),
        }
    }

    /// True if an outgoing message has been read by the dialog partner.
    pub fn is_message_read(&self, chat_id: i64, cm: &CachedMessage) -> bool {
        if cm.status != SendStatus::Sent || !cm.is_outgoing(self.my_id) {
            return false;
        }
        let Some(chat) = self.chats.get(&chat_id) else {
            return false;
        };
        if chat.is_saved_messages(self.my_id) {
            return true;
        }
        if let Some(partner_id) = chat.dialog_partner_id(self.my_id) {
            return chat
                .participants
                .get(&partner_id)
                .map(|&mark| mark >= cm.msg.time)
                .unwrap_or(false);
        }
        chat.participants
            .iter()
            .any(|(&uid, &mark)| uid != self.my_id && mark >= cm.msg.time)
    }

    /// Oldest confirmed message timestamp in a chat (for loading older history).
    pub fn oldest_message_time(&self, chat_id: i64) -> Option<i64> {
        self.messages
            .get(&chat_id)?
            .iter()
            .filter(|m| m.msg.id != 0 && m.msg.time > 0)
            .map(|m| m.msg.time)
            .min()
    }

    /// Latest confirmed message in a chat (for manual `CHAT_MARK`).
    pub fn latest_confirmed_message(&self, chat_id: i64) -> Option<&Message> {
        if let Some(msg) = self
            .messages
            .get(&chat_id)
            .and_then(|list| list.iter().rev().find(|m| m.msg.id != 0))
            .map(|m| &m.msg)
        {
            return Some(msg);
        }
        self.chats
            .get(&chat_id)
            .and_then(|c| c.last_message.as_ref())
    }

    /// Resolve `userId` to pass when sending to `chat_id` (needed for Saved Messages when `chat_id == 0`).
    pub fn send_target_user_id(&self, chat_id: i64) -> Option<i64> {
        if chat_id == 0 && self.my_id != 0 {
            Some(self.my_id)
        } else {
            None
        }
    }

    /// Idempotently record a call history entry keyed by `conversation_id`.
    /// Never rolls back a known positive duration or overwrites a terminal state with a non-terminal one.
    /// Returns `true` when the cached record changed.
    pub fn apply_call_history_entry(&mut self, entry: CallHistoryEntry) -> bool {
        if entry.conversation_id.trim().is_empty() {
            return false;
        }
        let conv_id = entry.conversation_id.clone();
        let changed = match self.call_history.get_mut(&conv_id) {
            Some(existing) => {
                let merged_chat = entry.chat_id.or(existing.chat_id);
                let merged_caller = entry.caller_id.or(existing.caller_id);
                let merged_video = existing.is_video || entry.is_video;
                let merged_time = match (existing.time > 0, entry.time > 0) {
                    (true, true) => existing.time.min(entry.time),
                    (false, true) => entry.time,
                    _ => existing.time,
                };
                let merged_duration = existing.duration.max(entry.duration);
                let existing_terminal = is_terminal_call_state(existing.state.as_deref());
                let entry_terminal = is_terminal_call_state(entry.state.as_deref());
                let merged_state = if existing_terminal && !entry_terminal {
                    existing.state.clone()
                } else {
                    entry.state.clone().or_else(|| existing.state.clone())
                };
                let updated = CallHistoryEntry {
                    conversation_id: existing.conversation_id.clone(),
                    chat_id: merged_chat,
                    caller_id: merged_caller,
                    is_video: merged_video,
                    time: merged_time,
                    duration: merged_duration,
                    state: merged_state,
                };
                if *existing == updated {
                    false
                } else {
                    *existing = updated;
                    true
                }
            }
            None => {
                self.call_history.insert(conv_id.clone(), entry);
                true
            }
        };

        if let Some(stored) = self.call_history.get(&conv_id) {
            if is_terminal_call_state(stored.state.as_deref()) {
                let reason = stored.state.clone();
                self.apply_call_signal(&conv_id, CallLifecycleState::Ended { reason });
            }
        }

        if let Some(limit) = self.message_limit {
            while self.call_history.len() > limit {
                let oldest = self
                    .call_history
                    .iter()
                    .min_by_key(|(id, e)| (e.time, id.as_str()))
                    .map(|(id, _)| id.clone());
                if let Some(oldest_id) = oldest {
                    self.call_history.remove(&oldest_id);
                } else {
                    break;
                }
            }
        }

        changed
    }

    /// Record a call signaling lifecycle transition.
    /// Once a `conversation_id` reaches a terminal `Ended` state, it is never overwritten.
    /// Returns `true` when the state changed.
    pub fn apply_call_signal(
        &mut self,
        conversation_id: &str,
        new_state: CallLifecycleState,
    ) -> bool {
        if conversation_id.trim().is_empty() {
            return false;
        }
        if let Some(current) = self.call_states.get(conversation_id) {
            if current.is_terminal() {
                return false;
            }
            if *current == new_state {
                return false;
            }
            if matches!(current, CallLifecycleState::Active)
                && matches!(new_state, CallLifecycleState::Ringing)
            {
                return false;
            }
        }
        self.call_states
            .insert(conversation_id.to_owned(), new_state);
        if let Some(limit) = self.message_limit {
            while self.call_states.len() > limit {
                if let Some(key) = self
                    .call_states
                    .iter()
                    .find(|(_, s)| s.is_terminal())
                    .map(|(k, _)| k.clone())
                {
                    self.call_states.remove(&key);
                } else {
                    break;
                }
            }
        }
        true
    }

    /// Return cached call lifecycle state for a conversation ID.
    pub fn call_state(&self, conversation_id: &str) -> Option<&CallLifecycleState> {
        self.call_states.get(conversation_id)
    }

    /// Return cached call history sorted newest-first by `(time DESC, conversation_id ASC)`.
    pub fn call_history_sorted(&self) -> Vec<CallHistoryEntry> {
        let mut items: Vec<CallHistoryEntry> = self.call_history.values().cloned().collect();
        items.sort_by(|a, b| {
            b.time
                .cmp(&a.time)
                .then_with(|| a.conversation_id.cmp(&b.conversation_id))
        });
        items
    }
}

fn merge_cached_message(old: &CachedMessage, mut incoming: CachedMessage) -> CachedMessage {
    let deleted_remotely_at = incoming.deleted_remotely_at.or(old.deleted_remotely_at);
    let decrypted_text = incoming
        .decrypted_text
        .clone()
        .or_else(|| old.decrypted_text.clone());

    let old_ut = old.msg.update_time.unwrap_or(0);
    let new_ut = incoming.msg.update_time.unwrap_or(0);

    // Protect anti-delete: never let a REMOVED stub or stale/empty payload overwrite a preserved message.
    if deleted_remotely_at.is_some()
        && !old.msg.text.is_empty()
        && (incoming.msg.is_removed() || (incoming.msg.text.is_empty() && new_ut <= old_ut))
    {
        let mut kept = old.clone();
        kept.deleted_remotely_at = deleted_remotely_at;
        kept.decrypted_text = decrypted_text;
        kept.edit_count = kept.edit_count.max(incoming.edit_count);
        if kept.msg.reaction_info.is_none() {
            kept.msg.reaction_info = incoming.msg.reaction_info;
        }
        if kept.msg.cid.is_none() {
            kept.msg.cid = incoming.msg.cid;
        }
        return kept;
    }

    // Enforce update_time monotonicity when both versions carry update_time (or old is strictly newer).
    if old.msg.id != 0 && old_ut > 0 && new_ut < old_ut {
        let mut kept = old.clone();
        kept.deleted_remotely_at = deleted_remotely_at;
        kept.decrypted_text = decrypted_text;
        kept.edit_count = kept.edit_count.max(incoming.edit_count);
        if kept.msg.reaction_info.is_none() {
            kept.msg.reaction_info = incoming.msg.reaction_info;
        }
        return kept;
    }

    let text_changed =
        old.msg.text != incoming.msg.text && !old.msg.text.is_empty() && !incoming.msg.is_removed();
    incoming.deleted_remotely_at = deleted_remotely_at;
    incoming.decrypted_text = decrypted_text;
    incoming.edit_count = if text_changed {
        old.edit_count.max(incoming.edit_count) + 1
    } else {
        old.edit_count.max(incoming.edit_count)
    };
    if incoming.msg.reaction_info.is_none() {
        incoming.msg.reaction_info = old.msg.reaction_info.clone();
    }
    if incoming.msg.cid.is_none() {
        incoming.msg.cid = old.msg.cid;
    }
    if incoming.msg.attaches.is_empty()
        && !old.msg.attaches.is_empty()
        && !incoming.msg.is_removed()
    {
        incoming.msg.attaches = old.msg.attaches.clone();
    }
    if incoming.msg.link.is_none() && old.msg.link.is_some() && !incoming.msg.is_removed() {
        incoming.msg.link = old.msg.link.clone();
    }
    incoming
}

fn msg_sort_key(m: &CachedMessage) -> (i64, i64, Option<i64>) {
    (m.msg.time, m.msg.id, m.msg.cid)
}

fn insert_sorted(list: &mut Vec<CachedMessage>, entry: CachedMessage) {
    let key = msg_sort_key(&entry);
    if list.last().is_none_or(|last| msg_sort_key(last) <= key) {
        list.push(entry);
        return;
    }
    let idx = list.partition_point(|m| msg_sort_key(m) <= key);
    list.insert(idx, entry);
}

fn sort_messages(list: &mut [CachedMessage]) {
    list.sort_by_key(msg_sort_key);
}

pub(crate) fn dedup_folder_order(order: &[String]) -> Vec<String> {
    let mut seen = HashSet::with_capacity(order.len());
    let mut out = Vec::with_capacity(order.len());
    for id in order {
        if seen.insert(id.as_str()) {
            out.push(id.clone());
        }
    }
    out
}

fn trim_confirmed(list: &mut Vec<CachedMessage>, limit: Option<usize>) {
    let Some(limit) = limit else { return };
    if list.len() <= limit {
        return;
    }
    let mut excess = list
        .iter()
        .filter(|m| m.msg.id != 0)
        .count()
        .saturating_sub(limit);
    list.retain(|m| {
        if excess > 0 && m.msg.id != 0 {
            excess -= 1;
            false
        } else {
            true
        }
    });
}

#[test]
fn bounded_history_preserves_pending_and_newest_confirmations() {
    let mut cache = ClientCache {
        message_limit: Some(128),
        ..Default::default()
    };
    for id in 0..10_000 {
        let msg = Message {
            id,
            time: id,
            ..Default::default()
        };
        cache.upsert_message(5, CachedMessage::sent(msg));
    }
    let rows = &cache.messages[&5];
    assert_eq!(rows.len(), 129);
    assert_eq!(rows[0].msg.id, 0);
    assert_eq!(rows[1].msg.id, 9872);
    assert_eq!(rows.last().unwrap().msg.id, 9999);
}

#[test]
fn c01_unread_distinguishes_insert_dup_edit_self_and_clamps_read_mark() {
    let mut cache = ClientCache {
        my_id: 10,
        ..Default::default()
    };
    let chat = Chat {
        id: 77,
        chat_type: "DIALOG".to_owned(),
        new_messages: 0,
        ..Default::default()
    };
    cache.upsert_chat(chat);

    let incoming = |id: i64, sender: i64, text: &str, status: Option<&str>, unread: Option<i32>| {
        NotifMessage {
            chat_id: 77,
            message: Message {
                id,
                time: 1_000 + id,
                sender,
                text: text.to_owned(),
                status: status.map(ToOwned::to_owned),
                ..Default::default()
            },
            unread,
            ..Default::default()
        }
    };

    // New incoming message without explicit unread -> +1
    cache.apply_incoming_message(&incoming(42, 20, "hello", None, None));
    assert_eq!(cache.chats[&77].new_messages, 1);

    // Duplicate delivery of #42 without explicit unread -> stays 1
    cache.apply_incoming_message(&incoming(42, 20, "hello", None, None));
    assert_eq!(cache.chats[&77].new_messages, 1);
    assert_eq!(cache.messages[&77].len(), 1);

    // Edit of existing #42 without explicit unread -> stays 1
    cache.apply_incoming_message(&incoming(42, 20, "hello edited", Some("EDITED"), None));
    assert_eq!(cache.chats[&77].new_messages, 1);
    assert_eq!(cache.messages[&77][0].msg.text, "hello edited");

    // Edit of unknown message (evicted from window) without explicit unread -> stays 1
    cache.apply_incoming_message(&incoming(5, 20, "old edited", Some("EDITED"), None));
    assert_eq!(cache.chats[&77].new_messages, 1);

    // Own outgoing notification without explicit unread -> stays 1
    cache.apply_incoming_message(&incoming(43, 10, "my reply", None, None));
    assert_eq!(cache.chats[&77].new_messages, 1);

    // Explicit absolute unread count overrides (even on duplicate)
    cache.apply_incoming_message(&incoming(42, 20, "hello edited", Some("EDITED"), Some(3)));
    assert_eq!(cache.chats[&77].new_messages, 3);

    // Repeated / negative read marks never go below 0
    cache.apply_chat_marked_read(77, 1_050, 0);
    assert_eq!(cache.chats[&77].new_messages, 0);
    cache.apply_chat_marked_read(77, 1_050, -2);
    assert_eq!(cache.chats[&77].new_messages, 0);
    cache.apply_read_mark(&NotifMark {
        chat_id: 77,
        user_id: 10,
        mark: 1_050,
        unread: -5,
    });
    assert_eq!(cache.chats[&77].new_messages, 0);

    // Fresh snapshot with authoritative unread matches
    cache.upsert_chat(Chat {
        id: 77,
        chat_type: "DIALOG".to_owned(),
        new_messages: 2,
        ..Default::default()
    });
    assert_eq!(cache.chats[&77].new_messages, 2);
}

#[test]
fn c02_deleted_message_does_not_resurrect_in_history_or_preview() {
    let mut cache = ClientCache {
        my_id: 10,
        ..Default::default()
    };
    let msg41 = Message {
        id: 41,
        time: 1_041,
        sender: 20,
        text: "earlier".to_owned(),
        ..Default::default()
    };
    let msg42 = Message {
        id: 42,
        time: 1_042,
        sender: 21,
        text: "latest".to_owned(),
        ..Default::default()
    };
    cache.upsert_chat(Chat {
        id: 77,
        chat_type: "CHAT".to_owned(),
        last_message: Some(msg42.clone()),
        last_event_time: 1_042,
        ..Default::default()
    });
    cache.upsert_message(77, CachedMessage::sent(msg41.clone()));
    cache.upsert_message(77, CachedMessage::sent(msg42.clone()));

    // Standard delete of #42 rolls preview back to #41
    cache.apply_notif_delete(&NotifMsgDelete {
        chat_id: 77,
        message_ids: vec![42],
        ..Default::default()
    });
    assert_eq!(
        cache.chats[&77]
            .last_message
            .as_ref()
            .map(|m| (m.id, m.sender, m.time)),
        Some((41, 20, 1_041))
    );

    // Replaying #42 via NOTIF_MESSAGE must NOT resurrect history, preview, or unread
    cache.apply_incoming_message(&NotifMessage {
        chat_id: 77,
        message: msg42.clone(),
        ..Default::default()
    });
    assert_eq!(cache.messages[&77].len(), 1);
    assert_eq!(cache.messages[&77][0].msg.id, 41);
    assert_eq!(
        cache.chats[&77].last_message.as_ref().map(|m| m.id),
        Some(41)
    );
    assert_eq!(cache.chats[&77].new_messages, 0);

    // Replaying #42 via Chat snapshot must NOT resurrect preview
    cache.upsert_chat(Chat {
        id: 77,
        chat_type: "CHAT".to_owned(),
        last_message: Some(msg42.clone()),
        last_event_time: 1_042,
        ..Default::default()
    });
    assert_eq!(
        cache.chats[&77].last_message.as_ref().map(|m| m.id),
        Some(41)
    );

    // Delete #41 too -> preview becomes None
    cache.apply_notif_delete(&NotifMsgDelete {
        chat_id: 77,
        message_ids: vec![41],
        ..Default::default()
    });
    assert!(cache.chats[&77].last_message.is_none());

    // Anti-delete mode (preserve_deleted_messages = true) preserves text & ignores REMOVED stub
    let msg99 = Message {
        id: 99,
        time: 2_000,
        sender: 20,
        text: "keep me".to_owned(),
        ..Default::default()
    };
    cache.apply_incoming_message(&NotifMessage {
        chat_id: 88,
        message: msg99.clone(),
        ..Default::default()
    });
    cache.apply_notif_delete_preserving(
        &NotifMsgDelete {
            chat_id: 88,
            message_ids: vec![99],
            ..Default::default()
        },
        2_100,
    );
    cache.apply_incoming_message(&NotifMessage {
        chat_id: 88,
        message: Message {
            id: 99,
            time: 2_000,
            sender: 20,
            text: String::new(),
            status: Some("REMOVED".to_owned()),
            ..Default::default()
        },
        ..Default::default()
    });
    let preserved = &cache.messages[&88][0];
    assert_eq!(preserved.msg.text, "keep me");
    assert_eq!(preserved.deleted_remotely_at, Some(2_100));
}

#[test]
fn c03_login_reconnect_snapshot_dedups_counters_and_ties_deterministically() {
    use crate::api::chats::SearchLimits;

    let mut cache = ClientCache::new();
    let base_login = LoginResponse {
        profile: Some(max_proto::payload::Profile {
            contact: Contact {
                id: 10,
                ..Default::default()
            },
            ..Default::default()
        }),
        chats: vec![
            Chat {
                id: 30,
                chat_type: "CHAT".to_owned(),
                title: Some("Alpha".to_owned()),
                last_event_time: 5_000,
                new_messages: 2,
                ..Default::default()
            },
            Chat {
                id: 20,
                chat_type: "CHAT".to_owned(),
                title: Some("Beta".to_owned()),
                last_event_time: 5_000,
                new_messages: 0,
                ..Default::default()
            },
            // Duplicate ID in the same snapshot must still yield one chat per ID.
            Chat {
                id: 30,
                chat_type: "CHAT".to_owned(),
                title: Some("Alpha".to_owned()),
                last_event_time: 5_000,
                new_messages: 3,
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    cache.apply_login(&base_login);
    assert_eq!(cache.chats.len(), 2);
    assert_eq!(cache.chats[&30].new_messages, 3);
    assert_eq!(cache.sorted_chat_ids(""), vec![20, 30]);

    // Reconnect snapshot updates counters and moves 30 ahead when its timestamp advances.
    let reconnect_login = LoginResponse {
        chats: vec![
            Chat {
                id: 20,
                chat_type: "CHAT".to_owned(),
                last_event_time: 5_000,
                new_messages: 1,
                ..Default::default()
            },
            Chat {
                id: 30,
                chat_type: "CHAT".to_owned(),
                last_event_time: 6_000,
                new_messages: 0,
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    cache.apply_login(&reconnect_login);
    assert_eq!(cache.chats.len(), 2);
    assert_eq!(cache.chats[&20].new_messages, 1);
    assert_eq!(cache.chats[&30].new_messages, 0);
    assert_eq!(cache.chats[&30].title.as_deref(), Some("Alpha"));
    assert_eq!(cache.sorted_chat_ids(""), vec![30, 20]);

    // Verify SearchLimits::global_count boundaries
    let limits = SearchLimits {
        local_collapsed_limit: 3,
        global_collapsed_limit: 0,
        global_expanded_limit: 3,
    };
    assert_eq!(limits.global_count(false), 1);
    assert_eq!(limits.global_count(true), 5);
    let defaults = SearchLimits::default();
    assert_eq!(defaults.global_count(false), 5);
    assert_eq!(defaults.global_count(true), 20);
}

#[test]
fn c06_folders_ignore_empty_same_sync_and_dedup_order() {
    let mut cache = ClientCache::new();
    cache.apply_folders(NotifFolders {
        folder_sync: 10,
        folders: vec![
            Folder {
                id: "work".to_owned(),
                title: "Work".to_owned(),
                ..Default::default()
            },
            Folder {
                id: "news".to_owned(),
                title: "News".to_owned(),
                ..Default::default()
            },
        ],
        folders_order: vec!["news".to_owned(), "work".to_owned(), "news".to_owned()],
    });
    assert_eq!(cache.folder_sync, 10);
    assert_eq!(cache.folders.len(), 2);
    assert_eq!(cache.folders_order, vec!["news", "work"]);

    // Empty response with the same folder_sync MUST NOT wipe existing folders or order.
    cache.apply_folders(NotifFolders {
        folder_sync: 10,
        folders: Vec::new(),
        folders_order: Vec::new(),
    });
    assert_eq!(cache.folders.len(), 2);
    assert_eq!(cache.folders_order, vec!["news", "work"]);
}

#[cfg(test)]
mod semantic_tests {
    use super::*;

    #[test]
    fn m01_reply_link_survives_deleted_or_missing_source_without_invented_text() {
        let mut cache = ClientCache {
            my_id: 10,
            ..Default::default()
        };
        let reply = Message {
            id: 500,
            time: 2_000,
            sender: 10,
            text: "Replying to missing".to_owned(),
            link: Some(MessageLink {
                link_type: "REPLY".to_owned(),
                chat_id: Some(77),
                message_id: Some(42),
                message: None,
            }),
            ..Default::default()
        };
        cache.upsert_message(77, CachedMessage::sent(reply));

        // Subsequent update without link field must preserve the REPLY link and keep message: None.
        cache.upsert_message(
            77,
            CachedMessage::sent(Message {
                id: 500,
                time: 2_000,
                update_time: Some(2_010),
                sender: 10,
                text: "Replying to missing (edited)".to_owned(),
                link: None,
                ..Default::default()
            }),
        );
        let stored = &cache.messages[&77][0].msg;
        let link = stored.link.as_ref().unwrap();
        assert_eq!(link.link_type, "REPLY");
        assert_eq!(link.message_id, Some(42));
        assert!(link.message.is_none());
    }

    #[test]
    fn m03_out_of_order_edit_keeps_latest_message_and_preview() {
        let mut cache = ClientCache {
            my_id: 10,
            ..Default::default()
        };
        let v0 = Message {
            id: 50,
            time: 1_000,
            sender: 20,
            text: "v0".to_owned(),
            ..Default::default()
        };
        cache.upsert_chat(Chat {
            id: 7,
            chat_type: "DIALOG".to_owned(),
            last_message: Some(v0.clone()),
            last_event_time: 1_000,
            ..Default::default()
        });
        cache.upsert_message(7, CachedMessage::sent(v0));

        // Two forward edits
        cache.apply_message_edited(
            7,
            Message {
                id: 50,
                time: 1_000,
                update_time: Some(1_100),
                sender: 20,
                text: "v1".to_owned(),
                status: Some("EDITED".to_owned()),
                ..Default::default()
            },
        );
        cache.apply_message_edited(
            7,
            Message {
                id: 50,
                time: 1_000,
                update_time: Some(1_200),
                sender: 20,
                text: "v2".to_owned(),
                status: Some("EDITED".to_owned()),
                ..Default::default()
            },
        );
        // Late stale edit (update_time 1_150 < 1_200)
        cache.apply_message_edited(
            7,
            Message {
                id: 50,
                time: 1_000,
                update_time: Some(1_150),
                sender: 20,
                text: "stale".to_owned(),
                status: Some("EDITED".to_owned()),
                ..Default::default()
            },
        );
        // Late edit without update_time
        cache.apply_message_edited(
            7,
            Message {
                id: 50,
                time: 1_000,
                update_time: None,
                sender: 20,
                text: "stale-none".to_owned(),
                status: Some("EDITED".to_owned()),
                ..Default::default()
            },
        );

        assert_eq!(cache.messages[&7][0].msg.text, "v2");
        assert_eq!(cache.messages[&7][0].msg.sender, 20);
        assert_eq!(
            cache.chats[&7]
                .last_message
                .as_ref()
                .map(|m| m.text.as_str()),
            Some("v2")
        );
    }

    #[test]
    fn v06_transcription_isolates_ids_and_ignores_late_non_success() {
        let mut cache = ClientCache::new();
        // Processing -> Success -> late Processing/Failed -> keeps Success.
        cache.apply_transcription(10, 100, 1, None, Some(0));
        assert_eq!(cache.transcription(10, 100, 1).unwrap().status, Some(0));

        cache.apply_transcription(10, 100, 1, Some("hello world".to_owned()), Some(1));
        cache.apply_transcription(10, 100, 1, None, Some(0));
        cache.apply_transcription(10, 100, 1, None, Some(2));
        cache.apply_transcription(10, 100, 1, None, Some(3));
        cache.apply_transcription(10, 100, 1, None, Some(1));
        let settled = cache.transcription(10, 100, 1).unwrap();
        assert_eq!(settled.status, Some(1));
        assert_eq!(settled.text.as_deref(), Some("hello world"));

        // Distinct message_id / media_id never cross-contaminate.
        cache.apply_transcription(10, 101, 1, Some("other msg".to_owned()), Some(1));
        cache.apply_transcription(10, 100, 2, None, Some(2));
        assert_eq!(
            cache.transcription(10, 100, 1).unwrap().text.as_deref(),
            Some("hello world")
        );
        assert_eq!(
            cache.transcription(10, 101, 1).unwrap().text.as_deref(),
            Some("other msg")
        );
        assert_eq!(cache.transcription(10, 100, 2).unwrap().status, Some(2));
        assert!(cache.transcription(10, 100, 2).unwrap().text.is_none());
    }

    #[test]
    fn rel520_batch_history_matches_sequential_prefixes_and_edge_cases() {
        let chat_id = 42;
        let base_events = [
            // Out-of-order equal timestamps, duplicates, edits, no-id pending, and cid confirm
            Message {
                id: 0,
                cid: Some(1001),
                time: 1000,
                sender: 1,
                text: "pending-1".into(),
                ..Default::default()
            },
            Message {
                id: 10,
                cid: Some(1001),
                time: 1000,
                sender: 1,
                text: "confirmed-1".into(),
                ..Default::default()
            },
            Message {
                id: 20,
                cid: None,
                time: 1000,
                sender: 2,
                text: "eq-ts-a".into(),
                ..Default::default()
            },
            Message {
                id: 15,
                cid: None,
                time: 1000,
                sender: 2,
                text: "eq-ts-b".into(),
                ..Default::default()
            },
            Message {
                id: 20,
                cid: None,
                time: 1000,
                sender: 2,
                text: "eq-ts-a-edited".into(),
                update_time: Some(1050),
                ..Default::default()
            },
            Message {
                id: 20,
                cid: None,
                time: 1000,
                sender: 2,
                text: "stale-edit".into(),
                update_time: Some(1010),
                ..Default::default()
            },
            Message {
                id: 5,
                cid: None,
                time: 900,
                sender: 3,
                text: "older".into(),
                ..Default::default()
            },
            Message {
                id: 99,
                cid: None,
                time: 1200,
                sender: 3,
                text: "tombstoned".into(),
                ..Default::default()
            },
        ];

        for prefix_len in 0..=base_events.len() {
            let prefix = base_events[..prefix_len].to_vec();
            for limit in [None, Some(3), Some(128)] {
                let mut seq = ClientCache::new();
                seq.message_limit = limit;
                seq.apply_messages_deleted(chat_id, &[99]);
                for m in &prefix {
                    seq.collect_message_senders(m);
                    seq.upsert_message(chat_id, CachedMessage::sent(m.clone()));
                }

                let mut batch = ClientCache::new();
                batch.message_limit = limit;
                batch.apply_messages_deleted(chat_id, &[99]);
                batch.apply_chat_history(chat_id, None, prefix.clone());

                let seq_ids: Vec<(i64, i64, Option<i64>, String, i32)> = seq
                    .messages
                    .get(&chat_id)
                    .map(|v| {
                        v.iter()
                            .map(|m| {
                                (
                                    m.msg.time,
                                    m.msg.id,
                                    m.msg.cid,
                                    m.msg.text.clone(),
                                    m.edit_count,
                                )
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let batch_ids: Vec<(i64, i64, Option<i64>, String, i32)> = batch
                    .messages
                    .get(&chat_id)
                    .map(|v| {
                        v.iter()
                            .map(|m| {
                                (
                                    m.msg.time,
                                    m.msg.id,
                                    m.msg.cid,
                                    m.msg.text.clone(),
                                    m.edit_count,
                                )
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                assert_eq!(
                    batch_ids, seq_ids,
                    "mismatch for prefix_len={prefix_len}, limit={limit:?}"
                );
            }
        }
    }

    #[test]
    fn rel520_batch_history_preserves_deleted_and_re_read_idempotency() {
        let chat_id = 77;
        let mut cache = ClientCache::new();
        cache.message_limit = Some(512);
        let original = vec![
            Message {
                id: 1,
                time: 100,
                sender: 1,
                text: "keep-me".into(),
                ..Default::default()
            },
            Message {
                id: 2,
                time: 200,
                sender: 1,
                text: "normal".into(),
                ..Default::default()
            },
        ];
        cache.apply_chat_history(chat_id, None, original.clone());
        // Simulate anti-delete preservation marking id=1 as deleted remotely.
        if let Some(m) = cache
            .messages
            .get_mut(&chat_id)
            .and_then(|l| l.iter_mut().find(|m| m.msg.id == 1))
        {
            m.deleted_remotely_at = Some(500);
        }
        // Re-read page carrying a REMOVED stub for id=1 and duplicate for id=2.
        cache.apply_chat_history(
            chat_id,
            None,
            vec![
                Message {
                    id: 1,
                    time: 100,
                    sender: 1,
                    text: String::new(),
                    status: Some("REMOVED".into()),
                    ..Default::default()
                },
                original[1].clone(),
            ],
        );
        let msgs = &cache.messages[&chat_id];
        assert_eq!(msgs.len(), 2);
        assert_eq!(msgs[0].msg.text, "keep-me");
        assert_eq!(msgs[0].deleted_remotely_at, Some(500));
        assert_eq!(msgs[1].msg.text, "normal");
    }

    #[test]
    fn tl_01_05_promotes_cid_without_dup_and_diffs_match_snapshot() {
        let mut tl = TimelineModel::new(4);
        let (r0, snap0) = tl.snapshot();
        assert_eq!(r0, 0);
        assert!(snap0.is_empty());

        let local = TimelineItem {
            unique_id: "local-10".into(),
            cid: Some(10),
            server_id: None,
            text: "hello".into(),
            edited: false,
            reactions_count: 0,
            read_by_peer: false,
            send_status: SendStatus::Sending,
            album_id: None,
            is_date_separator: false,
        };
        let b1 = tl.push_item(local);
        assert_eq!(b1.revision, 1);

        // ACK promotes cid=10 -> server_id=500 keeping same unique_id and single row.
        let b2 = tl.promote_cid_to_server_id(10, 500).unwrap();
        assert_eq!(tl.len(), 1);
        assert_eq!(tl.snapshot().1[0].unique_id, "local-10");
        assert_eq!(tl.snapshot().1[0].server_id, Some(500));

        // Applying diffs in order matches fresh snapshot.
        let mut replica = snap0;
        for batch in [b1, b2] {
            apply_timeline_diff(&mut replica, &batch);
        }
        assert_eq!(replica, tl.snapshot().1);

        // Lagged subscriber exceeding buffer capacity gets explicit Reset.
        for i in 1..=6 {
            let _ = tl.push_item(TimelineItem {
                unique_id: format!("srv-{i}"),
                cid: None,
                server_id: Some(1000 + i),
                text: "msg".into(),
                edited: false,
                reactions_count: 0,
                read_by_peer: false,
                send_status: SendStatus::Sent,
                album_id: None,
                is_date_separator: false,
            });
        }
        let catchup = tl.catch_up_from(r0);
        assert!(matches!(
            catchup.ops.as_slice(),
            [TimelineDiffOp::Reset { .. }]
        ));
    }
}

// ---------------------------------------------------------------------------
// 0.71.0 · Observable message timeline with revisioned diffs (TL-01..05)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimelineItem {
    pub unique_id: String,
    pub cid: Option<i64>,
    pub server_id: Option<i64>,
    pub text: String,
    pub edited: bool,
    pub reactions_count: u32,
    pub read_by_peer: bool,
    pub send_status: SendStatus,
    pub album_id: Option<i64>,
    pub is_date_separator: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TimelineDiffOp {
    Insert { index: usize, item: TimelineItem },
    Update { index: usize, item: TimelineItem },
    Move { from: usize, to: usize },
    Remove { index: usize },
    Reset { items: Vec<TimelineItem> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimelineDiffBatch {
    pub revision: u64,
    pub ops: Vec<TimelineDiffOp>,
}

/// Apply a diff batch to a replicated snapshot vector (`TL-03/05`).
pub fn apply_timeline_diff(items: &mut Vec<TimelineItem>, batch: &TimelineDiffBatch) {
    for op in &batch.ops {
        match op {
            TimelineDiffOp::Insert { index, item } => {
                let idx = (*index).min(items.len());
                items.insert(idx, item.clone());
            }
            TimelineDiffOp::Update { index, item } => {
                if let Some(slot) = items.get_mut(*index) {
                    *slot = item.clone();
                }
            }
            TimelineDiffOp::Move { from, to } => {
                if *from < items.len() && *to < items.len() && from != to {
                    let elem = items.remove(*from);
                    items.insert(*to, elem);
                }
            }
            TimelineDiffOp::Remove { index } => {
                if *index < items.len() {
                    items.remove(*index);
                }
            }
            TimelineDiffOp::Reset { items: next } => {
                *items = next.clone();
            }
        }
    }
}

/// Revisioned timeline with stable local->server identity promotion and bounded history.
#[derive(Debug)]
pub struct TimelineModel {
    revision: u64,
    items: Vec<TimelineItem>,
    max_buffered_batches: usize,
    history: std::collections::VecDeque<TimelineDiffBatch>,
}

impl TimelineModel {
    pub fn new(max_buffered_batches: usize) -> Self {
        Self {
            revision: 0,
            items: Vec::new(),
            max_buffered_batches: max_buffered_batches.max(1),
            history: std::collections::VecDeque::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn snapshot(&self) -> (u64, Vec<TimelineItem>) {
        (self.revision, self.items.clone())
    }

    fn record(&mut self, ops: Vec<TimelineDiffOp>) -> TimelineDiffBatch {
        self.revision = self.revision.saturating_add(1);
        let batch = TimelineDiffBatch {
            revision: self.revision,
            ops,
        };
        if self.history.len() == self.max_buffered_batches {
            self.history.pop_front();
        }
        self.history.push_back(batch.clone());
        batch
    }

    pub fn push_item(&mut self, item: TimelineItem) -> TimelineDiffBatch {
        let index = self.items.len();
        self.items.push(item.clone());
        self.record(vec![TimelineDiffOp::Insert { index, item }])
    }

    /// Promote a local `cid` item to `server_id` without changing `unique_id` or duplicating.
    pub fn promote_cid_to_server_id(
        &mut self,
        cid: i64,
        server_id: i64,
    ) -> Option<TimelineDiffBatch> {
        let idx = self
            .items
            .iter()
            .position(|it| it.cid == Some(cid) && it.server_id.is_none())?;
        self.items[idx].server_id = Some(server_id);
        self.items[idx].send_status = SendStatus::Sent;
        let updated = self.items[idx].clone();
        Some(self.record(vec![TimelineDiffOp::Update {
            index: idx,
            item: updated,
        }]))
    }

    pub fn remove_by_server_id(&mut self, server_id: i64) -> Option<TimelineDiffBatch> {
        let idx = self
            .items
            .iter()
            .position(|it| it.server_id == Some(server_id))?;
        self.items.remove(idx);
        Some(self.record(vec![TimelineDiffOp::Remove { index: idx }]))
    }

    /// Return missing diff or explicit `Reset` if subscriber lagged beyond buffer.
    pub fn catch_up_from(&self, from_revision: u64) -> TimelineDiffBatch {
        if from_revision >= self.revision {
            return TimelineDiffBatch {
                revision: self.revision,
                ops: Vec::new(),
            };
        }
        let oldest = self
            .history
            .front()
            .map(|b| b.revision.saturating_sub(1))
            .unwrap_or(self.revision);
        if from_revision < oldest {
            return TimelineDiffBatch {
                revision: self.revision,
                ops: vec![TimelineDiffOp::Reset {
                    items: self.items.clone(),
                }],
            };
        }
        let mut ops = Vec::new();
        for b in &self.history {
            if b.revision > from_revision {
                ops.extend(b.ops.clone());
            }
        }
        TimelineDiffBatch {
            revision: self.revision,
            ops,
        }
    }
}
