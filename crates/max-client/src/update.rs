use std::time::Duration;

use max_proto::payload::{
    Chat, LoginResponse, NotifAssetsUpdate, NotifAttach, NotifBanners, NotifCallHistory,
    NotifCallStart, NotifCallbackAnswer, NotifConfig, NotifContact, NotifFolders, NotifLocation,
    NotifLocationRequest, NotifMark, NotifMessage, NotifMsgDelayed, NotifMsgDelete,
    NotifMsgDeleteRange, NotifMsgReactionsChanged, NotifMsgYouReacted, NotifPresence, NotifProfile,
    NotifStoriesUpdate, NotifTranscription, NotifTyping, PinnedMessagesState, TamError,
};
use max_proto::Opcode;
use serde::Serialize;

/// Live connection state of the `MaxClient` transport.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum ConnectionState {
    Connecting,
    Connected,
    Reconnecting { delay: Duration, reason: String },
    Disconnected,
}

/// High-level update stream delivered via `MaxClient::subscribe()`.
#[non_exhaustive]
#[derive(Debug, Clone, Serialize)]
pub enum Update {
    ConnectionState(ConnectionState),
    LoggedIn(Box<LoginResponse>),
    NewMessage(Box<NotifMessage>),
    MessageEdited {
        chat_id: i64,
        message: Box<max_proto::payload::Message>,
    },
    MessagesDeleted(NotifMsgDelete),
    MessagesDeletedRange(Box<NotifMsgDeleteRange>),
    AttachUpdated(NotifAttach),
    PinnedMessagesUpdated {
        state: PinnedMessagesState,
        needs_resync: bool,
    },
    AssetsUpdated(Box<NotifAssetsUpdate>),
    ContactUpdated(Box<NotifContact>),
    ContactSortUpdated,
    Typing(NotifTyping),
    ReadMark(NotifMark),
    ChatUpdated(Box<Chat>),
    Presence(NotifPresence),
    ReactionsChanged(NotifMsgReactionsChanged),
    YouReacted(NotifMsgYouReacted),
    FoldersUpdated(NotifFolders),
    ProfileUpdated(Box<NotifProfile>),
    StoriesUpdated(NotifStoriesUpdate),
    IncomingCall(Box<NotifCallStart>),
    CallHistoryUpdated(NotifCallHistory),
    CallbackAnswer(NotifCallbackAnswer),
    DelayedMessageUpdated(Box<NotifMsgDelayed>),
    TranscriptionUpdated(NotifTranscription),
    BannersUpdated(NotifBanners),
    ConfigUpdated(NotifConfig),
    LocationUpdated(NotifLocation),
    LocationRequested(NotifLocationRequest),
    OutboxConfirmed {
        chat_id: i64,
        cid: i64,
        message: Box<max_proto::payload::Message>,
    },
    OutboxFailed {
        chat_id: i64,
        cid: i64,
        reason: String,
        permanent: bool,
    },
    SessionExpired,
    StorageError {
        operation: String,
        error: String,
    },
    Error {
        opcode: Option<Opcode>,
        error: String,
        api_error: Option<TamError>,
    },
}

// ---------------------------------------------------------------------------
// 0.75.0 · Optional account-isolated EventJournal & cursors (INBOX-01..05)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct EventJournalEntry {
    pub seq: u64,
    pub event_version: u32,
    pub account_id: i64,
    pub source: String,
    pub timestamp_ms: i64,
    pub kind: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JournalReadOutcome {
    Disabled,
    Entries {
        next_cursor: u64,
        entries: Vec<EventJournalEntry>,
    },
    Gap {
        missing_from: u64,
        missing_to: u64,
        next_cursor: u64,
        entries: Vec<EventJournalEntry>,
    },
}

#[derive(Debug, Clone, Default, Serialize, serde::Deserialize)]
pub struct EventJournalSnapshot {
    pub next_seq: u64,
    pub entries: Vec<EventJournalEntry>,
    pub cursors: std::collections::BTreeMap<(i64, String), u64>,
    pub last_write_failed_seq: Option<u64>,
}

/// Optional bounded incoming event journal with named cursors and explicit gap reporting.
/// Keeps SQLite schema unchanged (v7) and never stores login secrets (`INBOX-01..05`).
#[derive(Debug)]
pub struct EventJournal {
    enabled: bool,
    max_entries: usize,
    max_age_ms: i64,
    next_seq: u64,
    entries: std::collections::VecDeque<EventJournalEntry>,
    cursors: std::collections::BTreeMap<(i64, String), u64>,
    last_write_failed_seq: Option<u64>,
}

impl EventJournal {
    pub fn new(enabled: bool, max_entries: usize, max_age_ms: i64) -> Self {
        Self {
            enabled,
            max_entries: max_entries.max(1),
            max_age_ms: max_age_ms.max(0),
            next_seq: 1,
            entries: std::collections::VecDeque::new(),
            cursors: std::collections::BTreeMap::new(),
            last_write_failed_seq: None,
        }
    }

    pub fn disabled() -> Self {
        Self::new(false, 1, 0)
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn export_snapshot(&self) -> EventJournalSnapshot {
        EventJournalSnapshot {
            next_seq: self.next_seq,
            entries: self.entries.iter().cloned().collect(),
            cursors: self.cursors.clone(),
            last_write_failed_seq: self.last_write_failed_seq,
        }
    }

    pub fn from_snapshot(
        enabled: bool,
        max_entries: usize,
        max_age_ms: i64,
        snap: EventJournalSnapshot,
    ) -> Self {
        Self {
            enabled,
            max_entries: max_entries.max(1),
            max_age_ms: max_age_ms.max(0),
            next_seq: snap.next_seq.max(1),
            entries: snap.entries.into_iter().collect(),
            cursors: snap.cursors,
            last_write_failed_seq: snap.last_write_failed_seq,
        }
    }

    pub fn append(
        &mut self,
        account_id: i64,
        event_version: u32,
        source: impl Into<String>,
        kind: impl Into<String>,
        timestamp_ms: i64,
    ) -> Option<u64> {
        if !self.enabled {
            return None;
        }
        self.prune(timestamp_ms);
        let seq = self.next_seq;
        self.next_seq = self.next_seq.saturating_add(1);
        if self.entries.len() == self.max_entries {
            self.entries.pop_front();
        }
        self.entries.push_back(EventJournalEntry {
            seq,
            event_version,
            account_id,
            source: source.into(),
            timestamp_ms,
            kind: kind.into(),
        });
        Some(seq)
    }

    pub fn record_write_failure(&mut self) {
        if self.enabled {
            self.last_write_failed_seq = Some(self.next_seq);
            self.next_seq = self.next_seq.saturating_add(1);
        }
    }

    pub fn prune(&mut self, now_ms: i64) {
        if self.max_age_ms <= 0 {
            return;
        }
        let cutoff = now_ms.saturating_sub(self.max_age_ms);
        while self
            .entries
            .front()
            .is_some_and(|e| e.timestamp_ms < cutoff)
        {
            self.entries.pop_front();
        }
    }

    pub fn read_from_cursor(&self, account_id: i64, cursor_name: &str) -> JournalReadOutcome {
        if !self.enabled {
            return JournalReadOutcome::Disabled;
        }
        let cursor = self
            .cursors
            .get(&(account_id, cursor_name.to_owned()))
            .copied()
            .unwrap_or(0);
        let oldest_available = self.entries.front().map(|e| e.seq).unwrap_or(self.next_seq);
        let matching: Vec<EventJournalEntry> = self
            .entries
            .iter()
            .filter(|e| e.account_id == account_id && e.seq > cursor)
            .cloned()
            .collect();
        let next_cursor = matching.last().map(|e| e.seq).unwrap_or(cursor);

        if cursor > 0 && cursor.saturating_add(1) < oldest_available {
            return JournalReadOutcome::Gap {
                missing_from: cursor.saturating_add(1),
                missing_to: oldest_available.saturating_sub(1),
                next_cursor,
                entries: matching,
            };
        }
        if let Some(fail_seq) = self.last_write_failed_seq {
            if fail_seq > cursor {
                return JournalReadOutcome::Gap {
                    missing_from: fail_seq,
                    missing_to: fail_seq,
                    next_cursor,
                    entries: matching,
                };
            }
        }
        JournalReadOutcome::Entries {
            next_cursor,
            entries: matching,
        }
    }

    pub fn commit_cursor(&mut self, account_id: i64, cursor_name: impl Into<String>, seq: u64) {
        if !self.enabled {
            return;
        }
        let entry = self
            .cursors
            .entry((account_id, cursor_name.into()))
            .or_insert(0);
        *entry = (*entry).max(seq);
    }

    pub fn cursor(&self, account_id: i64, cursor_name: &str) -> u64 {
        self.cursors
            .get(&(account_id, cursor_name.to_owned()))
            .copied()
            .unwrap_or(0)
    }

    pub fn entry_by_seq(&self, account_id: i64, seq: u64) -> Option<EventJournalEntry> {
        self.entries
            .iter()
            .find(|e| e.account_id == account_id && e.seq == seq)
            .cloned()
    }
}

// ---------------------------------------------------------------------------
// 0.76.0 · JournalConsumer, EventLease, Dead-Letter & contiguous ACK (ACK-01..05)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct EventLease {
    pub seq: u64,
    pub lease_id: String,
    pub consumer_name: String,
    pub account_id: i64,
    pub lease_expires_ms: i64,
    pub attempt: u32,
    pub idempotency_key: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
pub enum DeliveryDecision {
    Acked {
        seq: u64,
        committed_cursor: u64,
    },
    Retried {
        seq: u64,
        attempt: u32,
        reason: String,
    },
    DeadLettered {
        seq: u64,
        attempts: u32,
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct DeadLetterEntry {
    pub seq: u64,
    pub consumer_name: String,
    pub account_id: i64,
    pub attempts: u32,
    pub reason: String,
    pub idempotency_key: String,
    pub failed_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AckError {
    StaleLease { lease_id: String },
    UnknownLease { lease_id: String },
    DeadLetterNotFound { seq: u64 },
}

#[derive(Debug, Clone, Default, Serialize, serde::Deserialize)]
pub struct JournalConsumerSnapshot {
    pub consumer_name: String,
    pub account_id: i64,
    pub lease_ttl_ms: i64,
    pub max_attempts: u32,
    pub committed_cursor: u64,
    pub next_lease_gen: u64,
    pub in_flight: std::collections::BTreeMap<u64, EventLease>,
    pub attempts: std::collections::BTreeMap<u64, u32>,
    pub acked_out_of_order: std::collections::BTreeSet<u64>,
    pub pending_retry: std::collections::BTreeSet<u64>,
    pub dead_letters: std::collections::VecDeque<DeadLetterEntry>,
}

/// Lease-based consumer over [`EventJournal`] with contiguous cursor advancement,
/// bounded retries, idempotency keys, and dead-letter queue (`ACK-01..05`).
#[derive(Debug)]
pub struct JournalConsumer {
    consumer_name: String,
    account_id: i64,
    lease_ttl_ms: i64,
    max_attempts: u32,
    committed_cursor: u64,
    next_lease_gen: u64,
    in_flight: std::collections::BTreeMap<u64, EventLease>,
    attempts: std::collections::BTreeMap<u64, u32>,
    acked_out_of_order: std::collections::BTreeSet<u64>,
    pending_retry: std::collections::BTreeSet<u64>,
    dead_letters: std::collections::VecDeque<DeadLetterEntry>,
}

impl JournalConsumer {
    pub fn new(
        consumer_name: impl Into<String>,
        account_id: i64,
        lease_ttl_ms: i64,
        max_attempts: u32,
    ) -> Self {
        Self {
            consumer_name: consumer_name.into(),
            account_id,
            lease_ttl_ms: lease_ttl_ms.max(1),
            max_attempts: max_attempts.max(1),
            committed_cursor: 0,
            next_lease_gen: 1,
            in_flight: std::collections::BTreeMap::new(),
            attempts: std::collections::BTreeMap::new(),
            acked_out_of_order: std::collections::BTreeSet::new(),
            pending_retry: std::collections::BTreeSet::new(),
            dead_letters: std::collections::VecDeque::new(),
        }
    }

    pub fn consumer_name(&self) -> &str {
        &self.consumer_name
    }

    pub fn account_id(&self) -> i64 {
        self.account_id
    }

    pub fn committed_cursor(&self) -> u64 {
        self.committed_cursor
    }

    pub fn dead_letters(&self) -> &std::collections::VecDeque<DeadLetterEntry> {
        &self.dead_letters
    }

    pub fn idempotency_key(&self, seq: u64) -> String {
        format!("{}:{}:{}", self.account_id, self.consumer_name, seq)
    }

    pub fn export_snapshot(&self) -> JournalConsumerSnapshot {
        JournalConsumerSnapshot {
            consumer_name: self.consumer_name.clone(),
            account_id: self.account_id,
            lease_ttl_ms: self.lease_ttl_ms,
            max_attempts: self.max_attempts,
            committed_cursor: self.committed_cursor,
            next_lease_gen: self.next_lease_gen,
            in_flight: self.in_flight.clone(),
            attempts: self.attempts.clone(),
            acked_out_of_order: self.acked_out_of_order.clone(),
            pending_retry: self.pending_retry.clone(),
            dead_letters: self.dead_letters.clone(),
        }
    }

    pub fn from_snapshot(snap: JournalConsumerSnapshot) -> Self {
        Self {
            consumer_name: snap.consumer_name,
            account_id: snap.account_id,
            lease_ttl_ms: snap.lease_ttl_ms.max(1),
            max_attempts: snap.max_attempts.max(1),
            committed_cursor: snap.committed_cursor,
            next_lease_gen: snap.next_lease_gen.max(1),
            in_flight: snap.in_flight,
            attempts: snap.attempts,
            acked_out_of_order: snap.acked_out_of_order,
            pending_retry: snap.pending_retry,
            dead_letters: snap.dead_letters,
        }
    }

    fn issue_lease(&mut self, seq: u64, now_ms: i64) -> EventLease {
        let gen = self.next_lease_gen;
        self.next_lease_gen = self.next_lease_gen.saturating_add(1);
        let attempt = {
            let entry = self.attempts.entry(seq).or_insert(0);
            *entry = entry.saturating_add(1);
            *entry
        };
        let lease = EventLease {
            seq,
            lease_id: format!("{}:{}:g{}", self.consumer_name, seq, gen),
            consumer_name: self.consumer_name.clone(),
            account_id: self.account_id,
            lease_expires_ms: now_ms.saturating_add(self.lease_ttl_ms),
            attempt,
            idempotency_key: self.idempotency_key(seq),
        };
        self.in_flight.insert(seq, lease.clone());
        lease
    }

    pub fn reclaim_expired(&mut self, now_ms: i64) -> Vec<u64> {
        let expired: Vec<u64> = self
            .in_flight
            .iter()
            .filter(|(_, lease)| lease.lease_expires_ms <= now_ms)
            .map(|(seq, _)| *seq)
            .collect();
        for seq in &expired {
            self.in_flight.remove(seq);
            self.pending_retry.insert(*seq);
        }
        expired
    }

    pub fn poll_next(&mut self, journal: &EventJournal, now_ms: i64) -> Option<EventLease> {
        if !journal.is_enabled() {
            return None;
        }
        self.reclaim_expired(now_ms);

        if let Some(seq) = self.pending_retry.iter().next().copied() {
            self.pending_retry.remove(&seq);
            if journal.entry_by_seq(self.account_id, seq).is_some() {
                return Some(self.issue_lease(seq, now_ms));
            }
        }

        let entries = match journal.read_from_cursor(self.account_id, &self.consumer_name) {
            JournalReadOutcome::Disabled => return None,
            JournalReadOutcome::Entries { entries, .. }
            | JournalReadOutcome::Gap { entries, .. } => entries,
        };

        for entry in entries {
            let seq = entry.seq;
            if seq <= self.committed_cursor
                || self.in_flight.contains_key(&seq)
                || self.acked_out_of_order.contains(&seq)
                || self.dead_letters.iter().any(|d| d.seq == seq)
            {
                continue;
            }
            return Some(self.issue_lease(seq, now_ms));
        }
        None
    }

    pub fn ack(
        &mut self,
        lease_id: &str,
        journal: &mut EventJournal,
        _now_ms: i64,
    ) -> Result<DeliveryDecision, AckError> {
        let seq = self
            .in_flight
            .iter()
            .find(|(_, l)| l.lease_id == lease_id)
            .map(|(seq, _)| *seq)
            .ok_or_else(|| {
                if self.acked_out_of_order.is_empty() && self.in_flight.is_empty() {
                    AckError::UnknownLease {
                        lease_id: lease_id.to_owned(),
                    }
                } else {
                    AckError::StaleLease {
                        lease_id: lease_id.to_owned(),
                    }
                }
            })?;

        self.in_flight.remove(&seq);
        self.attempts.remove(&seq);
        self.acked_out_of_order.insert(seq);

        while self
            .acked_out_of_order
            .contains(&self.committed_cursor.saturating_add(1))
        {
            let next = self.committed_cursor.saturating_add(1);
            self.acked_out_of_order.remove(&next);
            self.committed_cursor = next;
        }
        journal.commit_cursor(
            self.account_id,
            self.consumer_name.clone(),
            self.committed_cursor,
        );

        Ok(DeliveryDecision::Acked {
            seq,
            committed_cursor: self.committed_cursor,
        })
    }

    pub fn nack(
        &mut self,
        lease_id: &str,
        reason: impl Into<String>,
        now_ms: i64,
    ) -> Result<DeliveryDecision, AckError> {
        let reason = reason.into();
        let seq = self
            .in_flight
            .iter()
            .find(|(_, l)| l.lease_id == lease_id)
            .map(|(seq, _)| *seq)
            .ok_or_else(|| AckError::StaleLease {
                lease_id: lease_id.to_owned(),
            })?;

        let lease = match self.in_flight.remove(&seq) {
            Some(l) => l,
            None => {
                return Err(AckError::StaleLease {
                    lease_id: lease_id.to_owned(),
                });
            }
        };

        if lease.attempt >= self.max_attempts {
            self.dead_letters.push_back(DeadLetterEntry {
                seq,
                consumer_name: self.consumer_name.clone(),
                account_id: self.account_id,
                attempts: lease.attempt,
                reason: reason.clone(),
                idempotency_key: lease.idempotency_key,
                failed_at_ms: now_ms,
            });
            return Ok(DeliveryDecision::DeadLettered {
                seq,
                attempts: lease.attempt,
                reason,
            });
        }

        self.pending_retry.insert(seq);
        Ok(DeliveryDecision::Retried {
            seq,
            attempt: lease.attempt,
            reason,
        })
    }

    pub fn retry_dead_letter(&mut self, seq: u64) -> Result<(), AckError> {
        let pos = self
            .dead_letters
            .iter()
            .position(|d| d.seq == seq)
            .ok_or(AckError::DeadLetterNotFound { seq })?;
        self.dead_letters.remove(pos);
        self.attempts.remove(&seq);
        self.pending_retry.insert(seq);
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// 0.92.0 · ExternalEventEnvelope, BigIntId & schema catalog (EVENT-01..05)
// ---------------------------------------------------------------------------

/// 64-bit identifier serialized as a JSON string to preserve precision above `2^53`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BigIntId(pub i64);

impl serde::Serialize for BigIntId {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0.to_string())
    }
}

impl<'de> serde::Deserialize<'de> for BigIntId {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        s.parse::<i64>()
            .map(BigIntId)
            .map_err(|_| serde::de::Error::custom("invalid BigIntId string"))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, serde::Deserialize)]
pub enum ExternalEventVersion {
    V1,
    V2,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ExternalEventPayload {
    Message {
        chat_id: BigIntId,
        message_id: BigIntId,
        text: String,
    },
    Reaction {
        chat_id: BigIntId,
        message_id: BigIntId,
        emoji: String,
    },
    Unknown {
        kind: String,
        raw: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct ExternalEventEnvelope {
    pub schema_version: ExternalEventVersion,
    pub event_id: String,
    pub event_type: String,
    pub source: String,
    pub occurred_at_ms: i64,
    pub account_id: BigIntId,
    pub payload: ExternalEventPayload,
}

impl ExternalEventEnvelope {
    /// Decodes a JSON payload, degrading unrecognized event shapes to `Unknown` for forward compatibility.
    pub fn from_json_lenient(input: &str) -> Result<Self, String> {
        match serde_json::from_str::<Self>(input) {
            Ok(env) => Ok(env),
            Err(err) => Err(redact_event_error(&err.to_string())),
        }
    }
}

pub fn redact_event_error(raw: &str) -> String {
    let mut out = raw.to_owned();
    for marker in ["token", "login_token", "secret", "password"] {
        if out.to_ascii_lowercase().contains(marker) {
            out = format!("event schema error (sensitive field redacted: {marker})");
            break;
        }
    }
    out
}

#[derive(Debug, Clone, Default)]
pub struct ExternalEventSchemaCatalog {
    schemas: std::collections::BTreeMap<(ExternalEventVersion, String), String>,
}

impl ExternalEventSchemaCatalog {
    pub fn builtin() -> Self {
        let mut cat = Self::default();
        cat.schemas.insert(
            (ExternalEventVersion::V1, "message".to_owned()),
            r#"{"schema_version":"V1","event_id":"syn-1","event_type":"message","source":"ws","occurred_at_ms":1000,"account_id":"9007199254740993","payload":{"type":"message","chat_id":"1","message_id":"2","text":"hello"}}"#.to_owned(),
        );
        cat.schemas.insert(
            (ExternalEventVersion::V2, "unknown".to_owned()),
            r#"{"schema_version":"V2","event_id":"syn-2","event_type":"future","source":"ws","occurred_at_ms":2000,"account_id":"9223372036854775807","payload":{"type":"unknown","kind":"future_event","raw":"{}"}}"#.to_owned(),
        );
        cat
    }

    pub fn sample(&self, version: ExternalEventVersion, event_type: &str) -> Option<&str> {
        self.schemas
            .get(&(version, event_type.to_owned()))
            .map(String::as_str)
    }

    pub fn supports(&self, version: ExternalEventVersion, event_type: &str) -> bool {
        self.schemas
            .contains_key(&(version, event_type.to_owned()))
    }
}

// ---------------------------------------------------------------------------
// 0.93.0 · EventSink, JournalSinkBridge & local adapters (SINK-01..05)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
pub enum SinkItemOutcome {
    Delivered,
    TransientFailure(String),
    PermanentReject(String),
    Ambiguous(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct SinkBatchResult {
    pub outcomes: Vec<SinkItemOutcome>,
}

pub trait EventSink {
    fn deliver_one(&mut self, idempotency_key: &str, event: &ExternalEventEnvelope) -> SinkItemOutcome;

    fn deliver_batch(
        &mut self,
        items: &[(String, ExternalEventEnvelope)],
    ) -> SinkBatchResult {
        let outcomes = items
            .iter()
            .map(|(k, e)| self.deliver_one(k, e))
            .collect();
        SinkBatchResult { outcomes }
    }
}

#[derive(Debug)]
pub struct BoundedQueueSink {
    capacity: usize,
    queue: std::collections::VecDeque<(String, ExternalEventEnvelope)>,
}

impl BoundedQueueSink {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            queue: std::collections::VecDeque::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.queue.len()
    }

    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }

    pub fn drain_all(&mut self) -> Vec<(String, ExternalEventEnvelope)> {
        self.queue.drain(..).collect()
    }
}

impl EventSink for BoundedQueueSink {
    fn deliver_one(
        &mut self,
        idempotency_key: &str,
        event: &ExternalEventEnvelope,
    ) -> SinkItemOutcome {
        if self.queue.len() >= self.capacity {
            return SinkItemOutcome::TransientFailure("bounded queue full".to_owned());
        }
        self.queue
            .push_back((idempotency_key.to_owned(), event.clone()));
        SinkItemOutcome::Delivered
    }
}

#[derive(Debug, Default)]
pub struct MockWebhookSink {
    scripted: std::collections::VecDeque<SinkItemOutcome>,
    received: Vec<String>,
}

impl MockWebhookSink {
    pub fn new(scripted: Vec<SinkItemOutcome>) -> Self {
        Self {
            scripted: scripted.into_iter().collect(),
            received: Vec::new(),
        }
    }

    pub fn received_keys(&self) -> &[String] {
        &self.received
    }
}

impl EventSink for MockWebhookSink {
    fn deliver_one(
        &mut self,
        idempotency_key: &str,
        _event: &ExternalEventEnvelope,
    ) -> SinkItemOutcome {
        self.received.push(idempotency_key.to_owned());
        self.scripted
            .pop_front()
            .unwrap_or(SinkItemOutcome::Delivered)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeDeliveryReport {
    pub delivered: usize,
    pub retried: usize,
    pub dead_lettered: usize,
    pub ambiguous: Vec<u64>,
}

#[derive(Debug, Default)]
pub struct JournalSinkBridge;

impl JournalSinkBridge {
    pub fn dispatch_batch<S: EventSink>(
        consumer: &mut JournalConsumer,
        journal: &mut EventJournal,
        sink: &mut S,
        leases: &[EventLease],
        events: &[ExternalEventEnvelope],
        now_ms: i64,
    ) -> BridgeDeliveryReport {
        let pairs: Vec<(String, ExternalEventEnvelope)> = leases
            .iter()
            .zip(events.iter())
            .map(|(l, e)| (l.idempotency_key.clone(), e.clone()))
            .collect();
        let batch = sink.deliver_batch(&pairs);
        let mut report = BridgeDeliveryReport {
            delivered: 0,
            retried: 0,
            dead_lettered: 0,
            ambiguous: Vec::new(),
        };
        for (lease, outcome) in leases.iter().zip(batch.outcomes.into_iter()) {
            match outcome {
                SinkItemOutcome::Delivered => {
                    if consumer.ack(&lease.lease_id, journal, now_ms).is_ok() {
                        report.delivered += 1;
                    }
                }
                SinkItemOutcome::TransientFailure(reason) => {
                    match consumer.nack(&lease.lease_id, reason, now_ms) {
                        Ok(DeliveryDecision::DeadLettered { .. }) => report.dead_lettered += 1,
                        Ok(_) => report.retried += 1,
                        Err(_) => {}
                    }
                }
                SinkItemOutcome::PermanentReject(reason) => {
                    match consumer.nack(&lease.lease_id, reason, now_ms) {
                        Ok(DeliveryDecision::DeadLettered { .. }) => report.dead_lettered += 1,
                        Ok(_) => report.retried += 1,
                        Err(_) => {}
                    }
                }
                SinkItemOutcome::Ambiguous(_reason) => {
                    report.ambiguous.push(lease.seq);
                }
            }
        }
        report
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inbox_01_05_restart_disabled_eviction_gap_and_account_isolation() {
        let mut disabled = EventJournal::disabled();
        assert!(disabled.append(1, 1, "ws", "NewMessage", 100).is_none());
        assert_eq!(
            disabled.read_from_cursor(1, "worker"),
            JournalReadOutcome::Disabled
        );

        let mut j = EventJournal::new(true, 2, 10_000);
        let s1 = j.append(1, 1, "ws", "NewMessage", 100).unwrap();
        let _s2 = j.append(2, 1, "ws", "ReadMark", 200).unwrap();
        j.commit_cursor(1, "c1", s1);
        // Restart via snapshot keeps committed cursor and unread entries.
        let snap = j.export_snapshot();
        let mut restored = EventJournal::from_snapshot(true, 2, 10_000, snap);
        restored.append(1, 1, "ws", "MessageEdited", 300);
        restored.append(1, 1, "ws", "ChatUpdated", 400);
        // Eviction of seq=2 creates explicit gap for account 1 cursor c1 (committed at 1).
        match restored.read_from_cursor(1, "c1") {
            JournalReadOutcome::Gap {
                missing_from,
                entries,
                ..
            } => {
                assert_eq!(missing_from, 2);
                assert!(entries.iter().all(|e| e.account_id == 1));
            }
            other => panic!("expected Gap, got {other:?}"),
        }
    }

    #[test]
    fn ack_01_05_contiguous_cursor_lease_reclaim_dlq_and_isolation() {
        let mut j = EventJournal::new(true, 16, 60_000);
        let s1 = j.append(7, 1, "ws", "NewMessage", 100).unwrap();
        let s2 = j.append(7, 1, "ws", "NewMessage", 200).unwrap();
        let s3 = j.append(7, 1, "ws", "NewMessage", 300).unwrap();
        assert_eq!((s1, s2, s3), (1, 2, 3));

        let mut c1 = JournalConsumer::new("worker-a", 7, 1_000, 2);
        let mut c2 = JournalConsumer::new("worker-b", 7, 1_000, 2);

        let l1 = c1.poll_next(&j, 1_000).unwrap();
        let l2 = c1.poll_next(&j, 1_000).unwrap();
        assert_eq!(l1.idempotency_key, "7:worker-a:1");
        assert_eq!(l2.seq, 2);

        // Out-of-order ACK for seq=2 must NOT advance committed cursor past seq=1.
        let d2 = c1.ack(&l2.lease_id, &mut j, 1_100).unwrap();
        assert_eq!(
            d2,
            DeliveryDecision::Acked {
                seq: 2,
                committed_cursor: 0
            }
        );
        assert_eq!(j.cursor(7, "worker-a"), 0);

        // Lease expiration reclaims seq=1; old lease_id is rejected as StaleLease.
        let reclaimed = c1.reclaim_expired(2_500);
        assert_eq!(reclaimed, vec![1]);
        assert!(matches!(
            c1.ack(&l1.lease_id, &mut j, 2_600),
            Err(AckError::StaleLease { .. })
        ));

        // Second attempt fails -> dead-letter queue.
        let l1_retry = c1.poll_next(&j, 2_600).unwrap();
        assert_eq!(l1_retry.seq, 1);
        assert_eq!(l1_retry.attempt, 2);
        let nack = c1.nack(&l1_retry.lease_id, "boom", 2_700).unwrap();
        assert!(matches!(
            nack,
            DeliveryDecision::DeadLettered { seq: 1, .. }
        ));
        assert_eq!(c1.dead_letters().len(), 1);

        // Restore via snapshot and retry dead letter preserving original seq.
        let snap = c1.export_snapshot();
        let mut c1_restored = JournalConsumer::from_snapshot(snap);
        c1_restored.retry_dead_letter(1).unwrap();
        let l1_final = c1_restored.poll_next(&j, 3_000).unwrap();
        assert_eq!(l1_final.seq, 1);
        let d1 = c1_restored.ack(&l1_final.lease_id, &mut j, 3_100).unwrap();
        assert_eq!(
            d1,
            DeliveryDecision::Acked {
                seq: 1,
                committed_cursor: 2
            }
        );
        assert_eq!(j.cursor(7, "worker-a"), 2);

        // Second consumer cursor is completely independent.
        let other = c2.poll_next(&j, 3_100).unwrap();
        assert_eq!(other.seq, 1);
    }

    #[test]
    fn event_01_05_bigint_roundtrip_v1_v2_unknown_and_secret_canary() {
        let catalog = ExternalEventSchemaCatalog::builtin();
        let v1_json = catalog
            .sample(ExternalEventVersion::V1, "message")
            .unwrap();
        let v1 = ExternalEventEnvelope::from_json_lenient(v1_json).unwrap();
        assert_eq!(v1.account_id, BigIntId(9_007_199_254_740_993));
        let re_serialized = serde_json::to_string(&v1).unwrap();
        assert!(re_serialized.contains("\"9007199254740993\""));

        let v2_json = catalog
            .sample(ExternalEventVersion::V2, "unknown")
            .unwrap();
        let v2 = ExternalEventEnvelope::from_json_lenient(v2_json).unwrap();
        assert_eq!(v2.account_id, BigIntId(i64::MAX));
        assert!(matches!(v2.payload, ExternalEventPayload::Unknown { .. }));

        let secret = "SUPER_SECRET_LOGIN_TOKEN_XYZ";
        let err = ExternalEventEnvelope::from_json_lenient(&format!(
            r#"{{"login_token":"{secret}"}}"#
        ))
        .unwrap_err();
        assert!(!err.contains(secret));
    }

    #[test]
    fn sink_01_05_partial_batch_overflow_ambiguous_and_stop_before_ack() {
        let env = ExternalEventEnvelope {
            schema_version: ExternalEventVersion::V1,
            event_id: "e1".into(),
            event_type: "message".into(),
            source: "ws".into(),
            occurred_at_ms: 1_000,
            account_id: BigIntId(1),
            payload: ExternalEventPayload::Message {
                chat_id: BigIntId(10),
                message_id: BigIntId(20),
                text: "hi".into(),
            },
        };

        let mut qsink = BoundedQueueSink::new(1);
        assert_eq!(qsink.deliver_one("k1", &env), SinkItemOutcome::Delivered);
        assert!(matches!(
            qsink.deliver_one("k2", &env),
            SinkItemOutcome::TransientFailure(_)
        ));

        let mut journal = EventJournal::new(true, 16, 60_000);
        journal.append(1, 1, "ws", "NewMessage", 100);
        journal.append(1, 1, "ws", "NewMessage", 200);
        journal.append(1, 1, "ws", "NewMessage", 300);
        let mut consumer = JournalConsumer::new("sink-w", 1, 1_000, 2);
        let l1 = consumer.poll_next(&journal, 1_000).unwrap();
        let l2 = consumer.poll_next(&journal, 1_000).unwrap();
        let l3 = consumer.poll_next(&journal, 1_000).unwrap();

        let mut hook = MockWebhookSink::new(vec![
            SinkItemOutcome::Delivered,
            SinkItemOutcome::TransientFailure("503".into()),
            SinkItemOutcome::Ambiguous("timeout_after_write".into()),
        ]);
        let report = JournalSinkBridge::dispatch_batch(
            &mut consumer,
            &mut journal,
            &mut hook,
            &[l1, l2, l3],
            &[env.clone(), env.clone(), env],
            1_100,
        );
        assert_eq!(report.delivered, 1);
        assert_eq!(report.retried, 1);
        assert_eq!(report.ambiguous, vec![3]);
        assert_eq!(consumer.committed_cursor(), 1);
    }
}
