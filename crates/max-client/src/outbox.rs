//! Outbox v2 DAG queue, terminal outcome journal, wedge/unwedge/abort control,
//! `server_packet_queue_overflow` backpressure handling, scheduled/blast queue with DLQ,
//! and sliding-window new-chat rate limiter (`0.44.0`: `OUTBOX-01..OUTBOX-05`).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::error::ClientError;

// ---------------------------------------------------------------------------
// OUTBOX-01 / OUTBOX-02 · DAG job kinds & terminal outcome journal
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum OutboxJobKind {
    Text { text: String },
    MediaUpload { local_ref: String },
    MediaSend { caption: Option<String> },
    Edit { message_id: i64, text: String },
    Delete { message_id: i64, for_me: bool },
}

/// Terminal outcome recorded persistently so disconnected writes are never silently duplicated.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TerminalOutcome {
    Sent {
        server_message_id: Option<i64>,
    },
    Failed {
        reason: String,
    },
    /// Socket dropped after bytes were written; caller MUST reconcile instead of auto-retrying.
    Unknown {
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum OutboxJobState {
    Pending,
    InFlight,
    Wedged { reason: String },
    Aborted,
    Completed(TerminalOutcome),
}

impl OutboxJobState {
    pub fn is_terminal(&self) -> bool {
        matches!(self, Self::Aborted | Self::Completed(_))
    }

    pub fn is_sent(&self) -> bool {
        matches!(self, Self::Completed(TerminalOutcome::Sent { .. }))
    }
}

/// Target account, session epoch, and chat lane for an outbox DAG node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutboxScope {
    pub account_id: i64,
    pub session_epoch: u64,
    pub chat_id: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutboxDagNode {
    pub id: u64,
    pub account_id: i64,
    pub session_epoch: u64,
    pub chat_id: i64,
    pub cid: i64,
    pub kind: OutboxJobKind,
    pub depends_on: Vec<u64>,
    pub retry_budget_remaining: u32,
    pub state: OutboxJobState,
}

/// Snapshot persisted across restarts (preserves remaining retry budgets and outcomes).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OutboxSnapshot {
    pub next_id: u64,
    pub nodes: Vec<OutboxDagNode>,
    pub wedged_chats: BTreeSet<(i64, i64)>,
}

// ---------------------------------------------------------------------------
// OUTBOX-03 · Account/epoch-isolated DAG queue with wedge/unwedge/abort
// ---------------------------------------------------------------------------

#[derive(Debug, Default)]
pub struct OutboxDagQueue {
    next_id: u64,
    nodes: BTreeMap<u64, OutboxDagNode>,
    wedged_chats: BTreeSet<(i64, i64)>,
}

impl OutboxDagQueue {
    pub fn new() -> Self {
        Self {
            next_id: 1,
            nodes: BTreeMap::new(),
            wedged_chats: BTreeSet::new(),
        }
    }

    pub fn export_snapshot(&self) -> OutboxSnapshot {
        OutboxSnapshot {
            next_id: self.next_id,
            nodes: self.nodes.values().cloned().collect(),
            wedged_chats: self.wedged_chats.clone(),
        }
    }

    pub fn from_snapshot(snap: OutboxSnapshot) -> Self {
        let mut nodes = BTreeMap::new();
        for mut n in snap.nodes {
            // On restart, any job that was InFlight after socket write becomes Unknown (never auto-resend!).
            if matches!(n.state, OutboxJobState::InFlight) {
                n.state = OutboxJobState::Completed(TerminalOutcome::Unknown {
                    reason: "process restarted while request was in-flight".to_owned(),
                });
            }
            nodes.insert(n.id, n);
        }
        Self {
            next_id: snap.next_id.max(1),
            nodes,
            wedged_chats: snap.wedged_chats,
        }
    }

    /// Enqueue a DAG node strictly scoped to `(account_id, session_epoch, chat_id)`.
    pub fn enqueue(
        &mut self,
        scope: OutboxScope,
        cid: i64,
        kind: OutboxJobKind,
        depends_on: Vec<u64>,
        retry_budget: u32,
    ) -> Result<u64, ClientError> {
        let OutboxScope {
            account_id,
            session_epoch,
            chat_id,
        } = scope;
        for &dep in &depends_on {
            let Some(parent) = self.nodes.get(&dep) else {
                return Err(ClientError::InvalidArgument(format!(
                    "outbox dependency {dep} does not exist"
                )));
            };
            if parent.account_id != account_id || parent.chat_id != chat_id {
                return Err(ClientError::InvalidArgument(
                    "outbox dependency must belong to the same (account_id, chat_id)".to_owned(),
                ));
            }
        }
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        self.nodes.insert(
            id,
            OutboxDagNode {
                id,
                account_id,
                session_epoch,
                chat_id,
                cid,
                kind,
                depends_on,
                retry_budget_remaining: retry_budget,
                state: OutboxJobState::Pending,
            },
        );
        Ok(id)
    }

    /// Return the next ready job for the active `(account_id, session_epoch)`.
    /// Never returns jobs belonging to a different account/epoch or a wedged chat.
    pub fn pop_next_ready(&mut self, account_id: i64, session_epoch: u64) -> Option<OutboxDagNode> {
        let candidate_id = self
            .nodes
            .values()
            .find(|n| {
                n.account_id == account_id
                    && n.session_epoch == session_epoch
                    && matches!(n.state, OutboxJobState::Pending)
                    && !self.wedged_chats.contains(&(n.account_id, n.chat_id))
                    && n.depends_on
                        .iter()
                        .all(|dep| self.nodes.get(dep).is_some_and(|p| p.state.is_sent()))
            })
            .map(|n| n.id)?;
        let node = self.nodes.get_mut(&candidate_id)?;
        node.state = OutboxJobState::InFlight;
        Some(node.clone())
    }

    /// Record a terminal outcome (`Sent`, `Failed`, or `Unknown`).
    pub fn record_outcome(&mut self, id: u64, outcome: TerminalOutcome) {
        if let Some(node) = self.nodes.get_mut(&id) {
            node.state = OutboxJobState::Completed(outcome);
        }
    }

    /// Handle a retryable `not.ready` or `server_packet_queue_overflow` error without wedging
    /// unrelated chats. Consumes one unit of the persisted retry budget.
    pub fn schedule_retry(&mut self, id: u64, reason: &str) -> bool {
        let Some(node) = self.nodes.get_mut(&id) else {
            return false;
        };
        if node.retry_budget_remaining == 0 {
            node.state = OutboxJobState::Wedged {
                reason: reason.to_owned(),
            };
            self.wedged_chats.insert((node.account_id, node.chat_id));
            return false;
        }
        node.retry_budget_remaining -= 1;
        node.state = OutboxJobState::Pending;
        true
    }

    /// Wedge a single `(account_id, chat_id)` lane without blocking neighboring chats.
    pub fn wedge_chat(&mut self, account_id: i64, chat_id: i64) {
        self.wedged_chats.insert((account_id, chat_id));
    }

    pub fn unwedge_chat(&mut self, account_id: i64, chat_id: i64) {
        self.wedged_chats.remove(&(account_id, chat_id));
        for node in self.nodes.values_mut() {
            if node.account_id == account_id
                && node.chat_id == chat_id
                && matches!(node.state, OutboxJobState::Wedged { .. })
            {
                node.state = OutboxJobState::Pending;
            }
        }
    }

    /// Abort a pending job (and any pending dependents) before socket write.
    /// Returns the IDs aborted; does not affect already `InFlight` or `Completed` jobs.
    pub fn abort(&mut self, id: u64) -> Vec<u64> {
        let Some(target) = self.nodes.get(&id) else {
            return Vec::new();
        };
        if !matches!(
            target.state,
            OutboxJobState::Pending | OutboxJobState::Wedged { .. }
        ) {
            return Vec::new();
        }
        let mut to_abort = vec![id];
        let mut aborted = Vec::new();
        while let Some(cur) = to_abort.pop() {
            let Some(node) = self.nodes.get_mut(&cur) else {
                continue;
            };
            if matches!(
                node.state,
                OutboxJobState::Pending | OutboxJobState::Wedged { .. }
            ) {
                node.state = OutboxJobState::Aborted;
                aborted.push(cur);
                let children: Vec<u64> = self
                    .nodes
                    .values()
                    .filter(|n| n.depends_on.contains(&cur))
                    .map(|n| n.id)
                    .collect();
                to_abort.extend(children);
            }
        }
        aborted
    }

    pub fn get(&self, id: u64) -> Option<&OutboxDagNode> {
        self.nodes.get(&id)
    }

    pub fn is_chat_wedged(&self, account_id: i64, chat_id: i64) -> bool {
        self.wedged_chats.contains(&(account_id, chat_id))
    }
}

// ---------------------------------------------------------------------------
// OUTBOX-03a · `server_packet_queue_overflow` backpressure classifier
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendBackpressureKind {
    None,
    /// MAX `26.46.0` `SessionPacketQueueOverflowException` / `server_packet_queue_overflow`.
    ServerPacketQueueOverflow,
    NotReady,
}

pub fn classify_send_backpressure(error_code: &str) -> SendBackpressureKind {
    let norm = error_code.trim().to_ascii_lowercase();
    if norm == "server_packet_queue_overflow" || norm.contains("packet_queue_overflow") {
        SendBackpressureKind::ServerPacketQueueOverflow
    } else if norm == "not.ready" {
        SendBackpressureKind::NotReady
    } else {
        SendBackpressureKind::None
    }
}

// ---------------------------------------------------------------------------
// OUTBOX-04 · Scheduled send queue & Blast/bulk queue with DLQ
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScheduledSendItem {
    pub id: u64,
    pub account_id: i64,
    pub chat_id: i64,
    pub payload_text: String,
    pub send_at_ms: i64,
}

#[derive(Debug, Default)]
pub struct ScheduledSendQueue {
    per_account: HashMap<i64, BTreeMap<(i64, u64), Vec<ScheduledSendItem>>>,
}

impl ScheduledSendQueue {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn schedule(&mut self, item: ScheduledSendItem) {
        self.per_account
            .entry(item.account_id)
            .or_default()
            .entry((item.send_at_ms, item.id))
            .or_default()
            .push(item);
    }

    pub fn drain_due(&mut self, account_id: i64, now_ms: i64) -> Vec<ScheduledSendItem> {
        let Some(bucket) = self.per_account.get_mut(&account_id) else {
            return Vec::new();
        };
        let mut due = Vec::new();
        while bucket
            .first_key_value()
            .is_some_and(|(&(send_at_ms, _), _)| send_at_ms <= now_ms)
        {
            if let Some((_, mut items)) = bucket.pop_first() {
                due.append(&mut items);
            }
        }
        if bucket.is_empty() {
            self.per_account.remove(&account_id);
        }
        due
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlastDeadLetter {
    pub recipient_chat_id: i64,
    pub reason: String,
}

#[derive(Debug, Clone)]
pub struct BlastQueue {
    pub delay_ms: u64,
    pub jitter_ms: u64,
    cancelled: bool,
    pending: Vec<i64>,
    seen: HashSet<i64>,
    pub sent_count: usize,
    pub dlq: Vec<BlastDeadLetter>,
}

impl BlastQueue {
    pub fn new(recipients: impl IntoIterator<Item = i64>, delay_ms: u64, jitter_ms: u64) -> Self {
        let mut seen = HashSet::new();
        let mut pending = Vec::new();
        for chat_id in recipients {
            if seen.insert(chat_id) {
                pending.push(chat_id);
            }
        }
        Self {
            delay_ms,
            jitter_ms,
            cancelled: false,
            pending,
            seen,
            sent_count: 0,
            dlq: Vec::new(),
        }
    }

    pub fn cancel(&mut self) {
        self.cancelled = true;
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled
    }

    pub fn next_recipient(&mut self) -> Option<i64> {
        if self.cancelled || self.pending.is_empty() {
            return None;
        }
        Some(self.pending.remove(0))
    }

    pub fn mark_sent(&mut self) {
        self.sent_count += 1;
    }

    pub fn mark_failed(&mut self, recipient_chat_id: i64, reason: impl Into<String>) {
        self.dlq.push(BlastDeadLetter {
            recipient_chat_id,
            reason: reason.into(),
        });
    }

    /// Manually requeue all dead-lettered recipients without duplicating pending items.
    pub fn requeue_dlq(&mut self) -> usize {
        let drained = std::mem::take(&mut self.dlq);
        let count = drained.len();
        for entry in drained {
            if !self.pending.contains(&entry.recipient_chat_id) {
                self.pending.push(entry.recipient_chat_id);
                self.seen.insert(entry.recipient_chat_id);
            }
        }
        self.cancelled = false;
        count
    }

    pub fn remaining(&self) -> usize {
        self.pending.len()
    }
}

// ---------------------------------------------------------------------------
// OUTBOX-05 · Sliding-window new-chat rate limiter (3h/6h/12h/24h + rollback)
// ---------------------------------------------------------------------------

const HOUR_MS: i64 = 3_600_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NewChatWindowLimits {
    pub max_3h: usize,
    pub max_6h: usize,
    pub max_12h: usize,
    pub max_24h: usize,
}

impl Default for NewChatWindowLimits {
    fn default() -> Self {
        Self {
            max_3h: 10,
            max_6h: 18,
            max_12h: 30,
            max_24h: 50,
        }
    }
}

/// Sliding-window limiter for newly initiated outgoing chats with rollback on failed send.
#[derive(Debug, Clone)]
pub struct NewChatRateLimiter {
    limits: NewChatWindowLimits,
    timestamps_ms: HashMap<i64, Vec<i64>>,
}

impl NewChatRateLimiter {
    pub fn new(limits: NewChatWindowLimits) -> Self {
        Self {
            limits,
            timestamps_ms: HashMap::new(),
        }
    }

    fn prune_and_get(&mut self, account_id: i64, now_ms: i64) -> &mut Vec<i64> {
        let cutoff = now_ms.saturating_sub(24 * HOUR_MS);
        let list = self.timestamps_ms.entry(account_id).or_default();
        list.retain(|&ts| ts >= cutoff);
        list
    }

    /// Check all four rolling windows and reserve a slot if allowed.
    pub fn try_acquire(&mut self, account_id: i64, now_ms: i64) -> bool {
        let limits = self.limits;
        let list = self.prune_and_get(account_id, now_ms);
        let count_since = |hours: i64| -> usize {
            let cut = now_ms.saturating_sub(hours * HOUR_MS);
            list.iter().filter(|&&ts| ts >= cut).count()
        };
        if count_since(3) >= limits.max_3h
            || count_since(6) >= limits.max_6h
            || count_since(12) >= limits.max_12h
            || count_since(24) >= limits.max_24h
        {
            return false;
        }
        list.push(now_ms);
        true
    }

    /// Roll back a previously reserved timestamp if the send failed.
    pub fn rollback(&mut self, account_id: i64, reserved_ts_ms: i64) -> bool {
        let Some(list) = self.timestamps_ms.get_mut(&account_id) else {
            return false;
        };
        if let Some(pos) = list.iter().rposition(|&ts| ts == reserved_ts_ms) {
            list.remove(pos);
            true
        } else {
            false
        }
    }
}

// ---------------------------------------------------------------------------
// 0.63.0 · Forward & permitted copy builder over Outbox DAG (FWD-01..05)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ForwardMode {
    Forward,
    Copy,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForwardMediaRef {
    pub ref_id: String,
    pub scope_chat_id: i64,
    pub reusable_across_chats: bool,
    pub expires_at_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForwardSourceMessage {
    pub source_chat_id: i64,
    pub message_id: i64,
    pub album_group_id: Option<i64>,
    pub text: String,
    pub has_formatting: bool,
    pub forward_allowed: bool,
    pub copy_allowed: bool,
    pub media_refs: Vec<ForwardMediaRef>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ForwardPairOutcome {
    Pending { node_id: u64 },
    Succeeded { node_id: u64 },
    Failed { node_id: u64, reason: String },
    Cancelled { node_id: u64 },
    Unknown { node_id: u64, reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForwardPlanItem {
    pub source_message_id: i64,
    pub target_chat_id: i64,
    pub mode: ForwardMode,
    pub album_group_id: Option<i64>,
    pub has_formatting: bool,
    pub reused_media_refs: Vec<String>,
    pub node_id: u64,
}

#[derive(Debug, Clone)]
pub struct ForwardExecutionReport {
    pub caption: Option<String>,
    pub items: Vec<ForwardPlanItem>,
    outcomes: BTreeMap<(i64, i64), ForwardPairOutcome>,
}

impl ForwardExecutionReport {
    pub fn outcome(
        &self,
        source_message_id: i64,
        target_chat_id: i64,
    ) -> Option<&ForwardPairOutcome> {
        self.outcomes.get(&(source_message_id, target_chat_id))
    }

    pub fn mark_succeeded(&mut self, source_message_id: i64, target_chat_id: i64) {
        if let Some(entry) = self.outcomes.get_mut(&(source_message_id, target_chat_id)) {
            let node_id = match entry {
                ForwardPairOutcome::Pending { node_id }
                | ForwardPairOutcome::Succeeded { node_id }
                | ForwardPairOutcome::Failed { node_id, .. }
                | ForwardPairOutcome::Cancelled { node_id }
                | ForwardPairOutcome::Unknown { node_id, .. } => *node_id,
            };
            *entry = ForwardPairOutcome::Succeeded { node_id };
        }
    }

    pub fn mark_failed(
        &mut self,
        source_message_id: i64,
        target_chat_id: i64,
        reason: impl Into<String>,
    ) {
        if let Some(entry) = self.outcomes.get_mut(&(source_message_id, target_chat_id)) {
            let node_id = match entry {
                ForwardPairOutcome::Pending { node_id }
                | ForwardPairOutcome::Succeeded { node_id }
                | ForwardPairOutcome::Failed { node_id, .. }
                | ForwardPairOutcome::Cancelled { node_id }
                | ForwardPairOutcome::Unknown { node_id, .. } => *node_id,
            };
            *entry = ForwardPairOutcome::Failed {
                node_id,
                reason: reason.into(),
            };
        }
    }

    pub fn mark_unknown(
        &mut self,
        source_message_id: i64,
        target_chat_id: i64,
        reason: impl Into<String>,
    ) {
        if let Some(entry) = self.outcomes.get_mut(&(source_message_id, target_chat_id)) {
            let node_id = match entry {
                ForwardPairOutcome::Pending { node_id }
                | ForwardPairOutcome::Succeeded { node_id }
                | ForwardPairOutcome::Failed { node_id, .. }
                | ForwardPairOutcome::Cancelled { node_id }
                | ForwardPairOutcome::Unknown { node_id, .. } => *node_id,
            };
            *entry = ForwardPairOutcome::Unknown {
                node_id,
                reason: reason.into(),
            };
        }
    }

    pub fn cancel_remaining(&mut self, outbox: &mut OutboxDagQueue) -> usize {
        let mut cancelled = 0usize;
        for outcome in self.outcomes.values_mut() {
            if let ForwardPairOutcome::Pending { node_id } = *outcome {
                if let Some(node) = outbox.nodes.get_mut(&node_id) {
                    if !node.state.is_terminal() {
                        node.state = OutboxJobState::Aborted;
                    }
                }
                *outcome = ForwardPairOutcome::Cancelled { node_id };
                cancelled += 1;
            }
        }
        cancelled
    }

    /// Pairs eligible for selective continuation (excludes Succeeded and Unknown outcomes).
    pub fn retryable_pairs(&self) -> Vec<(i64, i64)> {
        self.outcomes
            .iter()
            .filter_map(|(&pair, outcome)| match outcome {
                ForwardPairOutcome::Failed { .. } | ForwardPairOutcome::Cancelled { .. } => {
                    Some(pair)
                }
                ForwardPairOutcome::Pending { .. }
                | ForwardPairOutcome::Succeeded { .. }
                | ForwardPairOutcome::Unknown { .. } => None,
            })
            .collect()
    }
}

/// Builder for multi-source, multi-recipient forwards and permitted copies (`FWD-01..04`).
#[derive(Debug, Clone)]
pub struct ForwardBuilder {
    mode: ForwardMode,
    sources: Vec<ForwardSourceMessage>,
    recipients: Vec<i64>,
    caption: Option<String>,
}

impl ForwardBuilder {
    pub fn new(mode: ForwardMode) -> Self {
        Self {
            mode,
            sources: Vec::new(),
            recipients: Vec::new(),
            caption: None,
        }
    }

    pub fn source(mut self, src: ForwardSourceMessage) -> Self {
        self.sources.push(src);
        self
    }

    pub fn recipient(mut self, chat_id: i64) -> Self {
        if !self.recipients.contains(&chat_id) {
            self.recipients.push(chat_id);
        }
        self
    }

    pub fn recipients(mut self, chat_ids: impl IntoIterator<Item = i64>) -> Self {
        for id in chat_ids {
            if !self.recipients.contains(&id) {
                self.recipients.push(id);
            }
        }
        self
    }

    pub fn caption(mut self, caption: impl Into<String>) -> Self {
        self.caption = Some(caption.into());
        self
    }

    pub fn build_into_outbox(
        &self,
        outbox: &mut OutboxDagQueue,
        account_id: i64,
        session_epoch: u64,
        now_ms: i64,
        next_cid: &mut i64,
        retry_budget: u32,
    ) -> Result<ForwardExecutionReport, ClientError> {
        if self.sources.is_empty() || self.recipients.is_empty() {
            return Err(ClientError::InvalidArgument(
                "forward plan requires at least one source and one recipient".into(),
            ));
        }

        // Strict policy: never allow Copy to bypass a forward prohibition.
        for src in &self.sources {
            if !src.forward_allowed {
                return Err(ClientError::InvalidArgument(format!(
                    "forwarding is forbidden for message {}",
                    src.message_id
                )));
            }
            if matches!(self.mode, ForwardMode::Copy) && !src.copy_allowed {
                return Err(ClientError::InvalidArgument(format!(
                    "copying is forbidden for message {}",
                    src.message_id
                )));
            }
        }

        let mut items = Vec::with_capacity(self.sources.len() * self.recipients.len());
        let mut outcomes = BTreeMap::new();

        for &target_chat_id in &self.recipients {
            let mut prev_album: Option<(i64, u64)> = None;
            for src in &self.sources {
                let mut reused_media_refs = Vec::new();
                for media in &src.media_refs {
                    let expired = media.expires_at_ms.is_some_and(|exp| exp <= now_ms);
                    let permitted =
                        media.scope_chat_id == target_chat_id || media.reusable_across_chats;
                    if !expired && permitted {
                        reused_media_refs.push(media.ref_id.clone());
                    }
                }
                let deps = match (src.album_group_id, prev_album) {
                    (Some(group), Some((prev_group, prev_node))) if group == prev_group => {
                        vec![prev_node]
                    }
                    _ => Vec::new(),
                };
                let cid = *next_cid;
                *next_cid = next_cid.saturating_add(1);
                let label = match self.mode {
                    ForwardMode::Forward => {
                        format!("fwd:{}:{}", src.source_chat_id, src.message_id)
                    }
                    ForwardMode::Copy => src.text.clone(),
                };
                let node_id = outbox.enqueue(
                    OutboxScope {
                        account_id,
                        session_epoch,
                        chat_id: target_chat_id,
                    },
                    cid,
                    OutboxJobKind::Text { text: label },
                    deps,
                    retry_budget,
                )?;
                if let Some(group) = src.album_group_id {
                    prev_album = Some((group, node_id));
                } else {
                    prev_album = None;
                }
                items.push(ForwardPlanItem {
                    source_message_id: src.message_id,
                    target_chat_id,
                    mode: self.mode,
                    album_group_id: src.album_group_id,
                    has_formatting: src.has_formatting,
                    reused_media_refs,
                    node_id,
                });
                outcomes.insert(
                    (src.message_id, target_chat_id),
                    ForwardPairOutcome::Pending { node_id },
                );
            }
        }

        Ok(ForwardExecutionReport {
            caption: self.caption.clone(),
            items,
            outcomes,
        })
    }
}

// ---------------------------------------------------------------------------
// 0.79.0 · OfflineAvailabilityMatrix & OfflineReconciler (OFFLINE-01..05)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OfflineAvailability {
    LocalRead,
    DeferredWrite,
    OnlineOnly,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OfflineAvailabilityMatrix {
    entries: BTreeMap<String, (OfflineAvailability, String)>,
}

impl OfflineAvailabilityMatrix {
    pub fn with_defaults() -> Self {
        let mut m = Self::default();
        m.set(
            "read_history",
            OfflineAvailability::LocalRead,
            "served from local cache",
        );
        m.set(
            "send_message",
            OfflineAvailability::DeferredWrite,
            "queued in OutboxDagQueue",
        );
        m.set(
            "edit_message",
            OfflineAvailability::DeferredWrite,
            "queued for 3-way reconcile",
        );
        m.set(
            "start_call",
            OfflineAvailability::OnlineOnly,
            "requires live signaling transport",
        );
        m.set(
            "qr_login",
            OfflineAvailability::OnlineOnly,
            "requires interactive server challenge",
        );
        m
    }

    pub fn set(
        &mut self,
        operation: impl Into<String>,
        mode: OfflineAvailability,
        reason: impl Into<String>,
    ) {
        self.entries.insert(operation.into(), (mode, reason.into()));
    }

    pub fn check(&self, operation: &str) -> (OfflineAvailability, &str) {
        match self.entries.get(operation) {
            Some((mode, reason)) => (*mode, reason.as_str()),
            None => (OfflineAvailability::OnlineOnly, "unclassified operation"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfflineIntent {
    pub intent_id: String,
    pub account_id: i64,
    pub target_id: String,
    pub base_version: u64,
    pub base_fields: BTreeMap<String, String>,
    pub local_patch: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConflictResolution {
    KeepLocal,
    KeepServer,
    Merged(BTreeMap<String, String>),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfflineConflict {
    pub intent_id: String,
    pub target_id: String,
    pub base_version: u64,
    pub server_version: u64,
    pub conflicting_keys: Vec<String>,
    pub local_values: BTreeMap<String, String>,
    pub server_values: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThreeWayMergeOutcome {
    Merged {
        version: u64,
        fields: BTreeMap<String, String>,
    },
    Conflict(OfflineConflict),
    PermissionRevoked {
        reason: String,
    },
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OfflineReconciler {
    pending_conflicts: BTreeMap<String, OfflineConflict>,
}

impl OfflineReconciler {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn pending_conflicts(&self) -> &BTreeMap<String, OfflineConflict> {
        &self.pending_conflicts
    }

    pub fn export_snapshot(&self) -> BTreeMap<String, OfflineConflict> {
        self.pending_conflicts.clone()
    }

    pub fn from_snapshot(pending_conflicts: BTreeMap<String, OfflineConflict>) -> Self {
        Self { pending_conflicts }
    }

    pub fn reconcile(
        &mut self,
        intent: &OfflineIntent,
        server_version: u64,
        server_fields: &BTreeMap<String, String>,
        has_permission: bool,
    ) -> ThreeWayMergeOutcome {
        if !has_permission {
            return ThreeWayMergeOutcome::PermissionRevoked {
                reason: "permission revoked while offline".to_owned(),
            };
        }

        let mut merged = server_fields.clone();
        let mut conflicting_keys = Vec::new();
        let mut local_values = BTreeMap::new();
        let mut server_values = BTreeMap::new();

        for (key, local_val) in &intent.local_patch {
            let base_val = intent.base_fields.get(key);
            let server_val = server_fields.get(key);
            if server_val == base_val || server_val == Some(local_val) {
                merged.insert(key.clone(), local_val.clone());
            } else {
                conflicting_keys.push(key.clone());
                local_values.insert(key.clone(), local_val.clone());
                if let Some(sv) = server_val {
                    server_values.insert(key.clone(), sv.clone());
                }
            }
        }

        if !conflicting_keys.is_empty() {
            let conflict = OfflineConflict {
                intent_id: intent.intent_id.clone(),
                target_id: intent.target_id.clone(),
                base_version: intent.base_version,
                server_version,
                conflicting_keys,
                local_values,
                server_values,
            };
            self.pending_conflicts
                .insert(intent.intent_id.clone(), conflict.clone());
            return ThreeWayMergeOutcome::Conflict(conflict);
        }

        self.pending_conflicts.remove(&intent.intent_id);
        ThreeWayMergeOutcome::Merged {
            version: server_version.saturating_add(1),
            fields: merged,
        }
    }

    pub fn resolve_conflict(
        &mut self,
        intent_id: &str,
        resolution: ConflictResolution,
    ) -> Option<BTreeMap<String, String>> {
        let conflict = self.pending_conflicts.remove(intent_id)?;
        let resolved = match resolution {
            ConflictResolution::KeepLocal => conflict.local_values,
            ConflictResolution::KeepServer => conflict.server_values,
            ConflictResolution::Merged(fields) => fields,
        };
        Some(resolved)
    }
}

// ---------------------------------------------------------------------------
// 0.84.0 · JobDefinition, MisfirePolicy, JobCheckpoint & JobScheduler (JOB-01..05)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MisfirePolicy {
    SkipMissed,
    RunOnceCoalesced,
    CatchUpBounded(usize),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobDefinition {
    pub name: String,
    pub version: u32,
    pub interval_ms: i64,
    pub tz_offset_minutes: i32,
    pub misfire_policy: MisfirePolicy,
    pub params_json: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobCheckpoint {
    pub job_name: String,
    pub completed_steps: Vec<String>,
    pub next_run_ms: i64,
    pub active_run_id: Option<String>,
    pub paused: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduledJobRun {
    pub run_id: String,
    pub job_name: String,
    pub scheduled_ms: i64,
    pub idempotency_key: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct JobScheduler {
    definitions: BTreeMap<String, JobDefinition>,
    checkpoints: BTreeMap<String, JobCheckpoint>,
}

impl JobScheduler {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, def: JobDefinition, first_run_ms: i64) {
        let name = def.name.clone();
        self.checkpoints
            .entry(name.clone())
            .or_insert(JobCheckpoint {
                job_name: name.clone(),
                completed_steps: Vec::new(),
                next_run_ms: first_run_ms,
                active_run_id: None,
                paused: false,
            });
        self.definitions.insert(name, def);
    }

    pub fn set_paused(&mut self, job_name: &str, paused: bool) -> bool {
        if let Some(cp) = self.checkpoints.get_mut(job_name) {
            cp.paused = paused;
            return true;
        }
        false
    }

    pub fn cancel_active(&mut self, job_name: &str) -> bool {
        if let Some(cp) = self.checkpoints.get_mut(job_name) {
            if cp.active_run_id.is_some() {
                cp.active_run_id = None;
                return true;
            }
        }
        false
    }

    pub fn mark_step_completed(&mut self, job_name: &str, step: impl Into<String>) {
        if let Some(cp) = self.checkpoints.get_mut(job_name) {
            let s = step.into();
            if !cp.completed_steps.contains(&s) {
                cp.completed_steps.push(s);
            }
        }
    }

    pub fn is_step_completed(&self, job_name: &str, step: &str) -> bool {
        self.checkpoints
            .get(job_name)
            .is_some_and(|cp| cp.completed_steps.iter().any(|s| s == step))
    }

    pub fn checkpoint(&self, job_name: &str) -> Option<&JobCheckpoint> {
        self.checkpoints.get(job_name)
    }

    pub fn job_idempotency_key(job_name: &str, scheduled_ms: i64, step: &str) -> String {
        format!("job:{job_name}:{scheduled_ms}:{step}")
    }

    pub fn plan_due_runs(&mut self, now_ms: i64) -> Vec<ScheduledJobRun> {
        let mut runs = Vec::new();
        for (name, def) in &self.definitions {
            let Some(cp) = self.checkpoints.get_mut(name) else {
                continue;
            };
            if cp.paused || cp.active_run_id.is_some() || now_ms < cp.next_run_ms {
                continue;
            }
            let interval = def.interval_ms.max(1);
            let missed = ((now_ms - cp.next_run_ms) / interval) as usize + 1;
            let scheduled_times: Vec<i64> = match def.misfire_policy {
                MisfirePolicy::SkipMissed => {
                    let steps_ahead = missed as i64;
                    let target = cp.next_run_ms.saturating_add(steps_ahead * interval);
                    cp.next_run_ms = target;
                    Vec::new()
                }
                MisfirePolicy::RunOnceCoalesced => {
                    let fire_at = cp.next_run_ms;
                    cp.next_run_ms = cp
                        .next_run_ms
                        .saturating_add((missed as i64).saturating_mul(interval));
                    vec![fire_at]
                }
                MisfirePolicy::CatchUpBounded(limit) => {
                    let take = missed.min(limit.max(1));
                    let mut out = Vec::with_capacity(take);
                    for i in 0..take {
                        out.push(
                            cp.next_run_ms
                                .saturating_add((i as i64).saturating_mul(interval)),
                        );
                    }
                    cp.next_run_ms = cp
                        .next_run_ms
                        .saturating_add((missed as i64).saturating_mul(interval));
                    out
                }
            };
            if let Some(&first_ts) = scheduled_times.first() {
                cp.active_run_id = Some(format!("{name}@{first_ts}"));
            }
            for ts in scheduled_times {
                runs.push(ScheduledJobRun {
                    run_id: format!("{name}@{ts}"),
                    job_name: name.clone(),
                    scheduled_ms: ts,
                    idempotency_key: Self::job_idempotency_key(name, ts, "main"),
                });
            }
        }
        runs
    }

    pub fn complete_run(&mut self, job_name: &str, run_id: &str) -> bool {
        if let Some(cp) = self.checkpoints.get_mut(job_name) {
            if cp.active_run_id.as_deref() == Some(run_id) {
                cp.active_run_id = None;
                return true;
            }
        }
        false
    }
}

// ---------------------------------------------------------------------------
// 0.94.0 · MessageBridgeEngine & loop prevention (BRIDGE-01..05)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct BridgeScope {
    pub account_id: i64,
    pub channel_id: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgeIdPair {
    pub scope: BridgeScope,
    pub local_id: i64,
    pub external_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct BridgeOriginTag {
    pub adapter_id: String,
    pub origin_event_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingParentEntry {
    pub scope: BridgeScope,
    pub local_id: i64,
    pub external_id: String,
    pub waiting_for_external_parent: String,
    pub enqueued_at_ms: i64,
    pub expires_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum BridgeOutcome {
    Bridged { resolved_parent_local: Option<i64> },
    SkippedLoop,
    Duplicate,
    DeferredAwaitingParent,
    ParentMissing { parent_external_id: String },
    ContentSharingDenied,
    UnsupportedAttachment { kind: String },
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MessageBridgeSnapshot {
    pub local_to_external: BTreeMap<(BridgeScope, i64), String>,
    pub external_to_local: BTreeMap<(BridgeScope, String), i64>,
    pub seen_origins: Vec<BridgeOriginTag>,
    pub pending_parents: Vec<PendingParentEntry>,
}

#[derive(Debug, Clone)]
pub struct MessageBridgeEngine {
    adapter_id: String,
    max_pending_parents: usize,
    parent_ttl_ms: i64,
    local_to_external: BTreeMap<(BridgeScope, i64), String>,
    external_to_local: BTreeMap<(BridgeScope, String), i64>,
    seen_origins: std::collections::BTreeSet<BridgeOriginTag>,
    pending_parents: Vec<PendingParentEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeIncomingMessage<'a> {
    pub scope: BridgeScope,
    pub local_id: i64,
    pub external_id: String,
    pub origin: BridgeOriginTag,
    pub reply_to_external: Option<&'a str>,
    pub allow_content_sharing: bool,
    pub attachment_kind: Option<&'a str>,
    pub now_ms: i64,
}

impl MessageBridgeEngine {
    pub fn new(
        adapter_id: impl Into<String>,
        max_pending_parents: usize,
        parent_ttl_ms: i64,
    ) -> Self {
        Self {
            adapter_id: adapter_id.into(),
            max_pending_parents: max_pending_parents.max(1),
            parent_ttl_ms: parent_ttl_ms.max(1),
            local_to_external: BTreeMap::new(),
            external_to_local: BTreeMap::new(),
            seen_origins: std::collections::BTreeSet::new(),
            pending_parents: Vec::new(),
        }
    }

    pub fn export_snapshot(&self) -> MessageBridgeSnapshot {
        MessageBridgeSnapshot {
            local_to_external: self.local_to_external.clone(),
            external_to_local: self.external_to_local.clone(),
            seen_origins: self.seen_origins.iter().cloned().collect(),
            pending_parents: self.pending_parents.clone(),
        }
    }

    pub fn from_snapshot(
        adapter_id: impl Into<String>,
        max_pending_parents: usize,
        parent_ttl_ms: i64,
        snap: MessageBridgeSnapshot,
    ) -> Self {
        Self {
            adapter_id: adapter_id.into(),
            max_pending_parents: max_pending_parents.max(1),
            parent_ttl_ms: parent_ttl_ms.max(1),
            local_to_external: snap.local_to_external,
            external_to_local: snap.external_to_local,
            seen_origins: snap.seen_origins.into_iter().collect(),
            pending_parents: snap.pending_parents,
        }
    }

    pub fn lookup_local(&self, scope: &BridgeScope, external_id: &str) -> Option<i64> {
        self.external_to_local
            .get(&(scope.clone(), external_id.to_owned()))
            .copied()
    }

    pub fn lookup_external(&self, scope: &BridgeScope, local_id: i64) -> Option<&str> {
        self.local_to_external
            .get(&(scope.clone(), local_id))
            .map(String::as_str)
    }

    pub fn record_mapping(&mut self, pair: BridgeIdPair) {
        self.local_to_external.insert(
            (pair.scope.clone(), pair.local_id),
            pair.external_id.clone(),
        );
        self.external_to_local
            .insert((pair.scope, pair.external_id), pair.local_id);
    }

    pub fn ingest_external(&mut self, msg: BridgeIncomingMessage<'_>) -> BridgeOutcome {
        let BridgeIncomingMessage {
            scope,
            local_id,
            external_id,
            origin,
            reply_to_external,
            allow_content_sharing,
            attachment_kind,
            now_ms,
        } = msg;
        if origin.adapter_id == self.adapter_id {
            return BridgeOutcome::SkippedLoop;
        }
        if !allow_content_sharing {
            return BridgeOutcome::ContentSharingDenied;
        }
        if let Some(kind) = attachment_kind {
            if !matches!(kind, "photo" | "video" | "file" | "voice") {
                return BridgeOutcome::UnsupportedAttachment {
                    kind: kind.to_owned(),
                };
            }
        }
        if self
            .external_to_local
            .contains_key(&(scope.clone(), external_id.clone()))
            || !self.seen_origins.insert(origin)
        {
            return BridgeOutcome::Duplicate;
        }

        self.prune_expired_parents(now_ms);
        let mut resolved_parent = None;
        if let Some(parent_ext) = reply_to_external {
            match self.lookup_local(&scope, parent_ext) {
                Some(pid) => resolved_parent = Some(pid),
                None => {
                    if self.pending_parents.len() >= self.max_pending_parents {
                        return BridgeOutcome::ParentMissing {
                            parent_external_id: parent_ext.to_owned(),
                        };
                    }
                    self.pending_parents.push(PendingParentEntry {
                        scope,
                        local_id,
                        external_id,
                        waiting_for_external_parent: parent_ext.to_owned(),
                        enqueued_at_ms: now_ms,
                        expires_at_ms: now_ms.saturating_add(self.parent_ttl_ms),
                    });
                    return BridgeOutcome::DeferredAwaitingParent;
                }
            }
        }

        self.record_mapping(BridgeIdPair {
            scope,
            local_id,
            external_id,
        });
        BridgeOutcome::Bridged {
            resolved_parent_local: resolved_parent,
        }
    }

    pub fn flush_resolved_parents(&mut self, now_ms: i64) -> Vec<BridgeIdPair> {
        let mut resolved = Vec::new();
        let mut remaining = Vec::new();
        for entry in std::mem::take(&mut self.pending_parents) {
            if entry.expires_at_ms <= now_ms {
                continue;
            }
            if self
                .lookup_local(&entry.scope, &entry.waiting_for_external_parent)
                .is_some()
            {
                let pair = BridgeIdPair {
                    scope: entry.scope,
                    local_id: entry.local_id,
                    external_id: entry.external_id,
                };
                self.record_mapping(pair.clone());
                resolved.push(pair);
            } else {
                remaining.push(entry);
            }
        }
        self.pending_parents = remaining;
        resolved
    }

    pub fn prune_expired_parents(&mut self, now_ms: i64) -> Vec<PendingParentEntry> {
        let mut expired = Vec::new();
        let mut kept = Vec::new();
        for entry in std::mem::take(&mut self.pending_parents) {
            if entry.expires_at_ms <= now_ms {
                expired.push(entry);
            } else {
                kept.push(entry);
            }
        }
        self.pending_parents = kept;
        expired
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dag_enforces_upload_before_send_account_isolation_and_restart_unknown() {
        let mut q = OutboxDagQueue::new();
        let up = q
            .enqueue(
                OutboxScope {
                    account_id: 1,
                    session_epoch: 10,
                    chat_id: 100,
                },
                1,
                OutboxJobKind::MediaUpload {
                    local_ref: "photo.jpg".to_owned(),
                },
                vec![],
                2,
            )
            .unwrap();
        let send = q
            .enqueue(
                OutboxScope {
                    account_id: 1,
                    session_epoch: 10,
                    chat_id: 100,
                },
                2,
                OutboxJobKind::MediaSend {
                    caption: Some("hi".to_owned()),
                },
                vec![up],
                2,
            )
            .unwrap();
        let neighbor = q
            .enqueue(
                OutboxScope {
                    account_id: 1,
                    session_epoch: 10,
                    chat_id: 200,
                },
                3,
                OutboxJobKind::Text {
                    text: "neighbor".to_owned(),
                },
                vec![],
                2,
            )
            .unwrap();

        // Cross-account dependency rejected.
        assert!(q
            .enqueue(
                OutboxScope {
                    account_id: 2,
                    session_epoch: 10,
                    chat_id: 100,
                },
                4,
                OutboxJobKind::Text {
                    text: "bad".to_owned()
                },
                vec![up],
                1
            )
            .is_err());

        // Wrong session epoch never pops account 1 job.
        assert!(q.pop_next_ready(1, 99).is_none());

        // Upload pops first; send is blocked until upload is Sent.
        let first = q.pop_next_ready(1, 10).unwrap();
        assert_eq!(first.id, up);
        let second = q.pop_next_ready(1, 10).unwrap();
        assert_eq!(second.id, neighbor);

        // Simulate restart while upload and neighbor are InFlight -> both become Unknown (never auto-resend!).
        let snap = q.export_snapshot();
        let mut restored = OutboxDagQueue::from_snapshot(snap);
        assert!(matches!(
            restored.get(up).unwrap().state,
            OutboxJobState::Completed(TerminalOutcome::Unknown { .. })
        ));
        assert!(restored.pop_next_ready(1, 10).is_none());
        assert_eq!(restored.abort(send), vec![send]);
    }

    #[test]
    fn wedge_only_blocks_target_chat_and_backpressure_classifies() {
        let mut q = OutboxDagQueue::new();
        let c1 = q
            .enqueue(
                OutboxScope {
                    account_id: 1,
                    session_epoch: 1,
                    chat_id: 10,
                },
                1,
                OutboxJobKind::Text {
                    text: "a".to_owned(),
                },
                vec![],
                0,
            )
            .unwrap();
        let c2 = q
            .enqueue(
                OutboxScope {
                    account_id: 1,
                    session_epoch: 1,
                    chat_id: 20,
                },
                2,
                OutboxJobKind::Text {
                    text: "b".to_owned(),
                },
                vec![],
                1,
            )
            .unwrap();

        let j1 = q.pop_next_ready(1, 1).unwrap();
        assert_eq!(j1.id, c1);
        assert!(!q.schedule_retry(c1, "not.ready")); // budget exhausted -> wedged chat 10
        assert!(q.is_chat_wedged(1, 10));
        assert!(!q.is_chat_wedged(1, 20));

        // Neighbor chat 20 proceeds unaffected.
        let j2 = q.pop_next_ready(1, 1).unwrap();
        assert_eq!(j2.id, c2);
        q.record_outcome(
            c2,
            TerminalOutcome::Sent {
                server_message_id: Some(99),
            },
        );

        q.unwedge_chat(1, 10);
        assert!(!q.is_chat_wedged(1, 10));
        assert_eq!(
            classify_send_backpressure("server_packet_queue_overflow"),
            SendBackpressureKind::ServerPacketQueueOverflow
        );
        assert_eq!(
            classify_send_backpressure("not.ready"),
            SendBackpressureKind::NotReady
        );
    }

    #[test]
    fn blast_queue_dlq_and_new_chat_rate_limiter_rollback() {
        let mut blast = BlastQueue::new(vec![10, 20, 10, 30], 500, 100);
        assert_eq!(blast.remaining(), 3); // deduplicated
        let r1 = blast.next_recipient().unwrap();
        assert_eq!(r1, 10);
        blast.mark_sent();
        let r2 = blast.next_recipient().unwrap();
        blast.mark_failed(r2, "temp error");
        blast.cancel();
        assert!(blast.next_recipient().is_none());
        assert_eq!(blast.requeue_dlq(), 1);
        assert_eq!(blast.next_recipient(), Some(30));
        assert_eq!(blast.next_recipient(), Some(20));

        let mut lim = NewChatRateLimiter::new(NewChatWindowLimits {
            max_3h: 2,
            max_6h: 3,
            max_12h: 4,
            max_24h: 5,
        });
        assert!(lim.try_acquire(1, 1000));
        assert!(lim.try_acquire(1, 2000));
        assert!(!lim.try_acquire(1, 3000));
        assert!(lim.rollback(1, 2000));
        assert!(lim.try_acquire(1, 3000));
    }

    #[test]
    fn rel580_scheduled_queue_orders_per_account_handles_duplicates_and_frees_buckets() {
        let mut q = ScheduledSendQueue::new();
        // Reverse insert order, duplicate keys, u64::MAX boundary, and two accounts.
        for i in (0..200u64).rev() {
            q.schedule(ScheduledSendItem {
                id: i,
                account_id: 1,
                chat_id: 10,
                send_at_ms: 1000 + (i as i64 / 2) * 10,
                payload_text: format!("a1-{i}"),
            });
            q.schedule(ScheduledSendItem {
                id: i,
                account_id: 2,
                chat_id: 20,
                send_at_ms: 500 + (i as i64),
                payload_text: format!("a2-{i}"),
            });
        }
        // Duplicate (send_at_ms, id) key preserves FIFO order.
        q.schedule(ScheduledSendItem {
            id: 5,
            account_id: 1,
            chat_id: 10,
            send_at_ms: 1020,
            payload_text: "dup-second".into(),
        });
        // u64::MAX id at exact cutoff timestamp must still drain.
        q.schedule(ScheduledSendItem {
            id: u64::MAX,
            account_id: 1,
            chat_id: 10,
            send_at_ms: 1050,
            payload_text: "max-id".into(),
        });

        // 0% due leaves all items intact.
        assert!(q.drain_due(1, 999).is_empty());

        // Partial drain returns strictly ordered (send_at_ms, id) without touching account 2.
        let part = q.drain_due(1, 1050);
        assert!(part
            .windows(2)
            .all(|w| (w[0].send_at_ms, w[0].id) <= (w[1].send_at_ms, w[1].id)));
        assert!(part.iter().any(|i| i.payload_text == "max-id"));
        assert!(part.iter().any(|i| i.payload_text == "dup-second"));

        // Drain rest of account 1 -> removes empty bucket.
        let rest = q.drain_due(1, i64::MAX);
        assert_eq!(part.len() + rest.len(), 202);
        assert!(!q.per_account.contains_key(&1));
        assert!(q.per_account.contains_key(&2));

        let a2 = q.drain_due(2, i64::MAX);
        assert_eq!(a2.len(), 200);
        assert!(q.per_account.is_empty());
    }

    #[test]
    fn fwd_02_05_blocks_copy_bypass_and_supports_selective_continue() {
        let now = 1_000_i64;
        let blocked_src = ForwardSourceMessage {
            source_chat_id: 10,
            message_id: 1,
            album_group_id: None,
            text: "protected".into(),
            has_formatting: false,
            forward_allowed: false,
            copy_allowed: true,
            media_refs: Vec::new(),
        };
        let mut outbox = OutboxDagQueue::new();
        let mut cid = 100;
        let res = ForwardBuilder::new(ForwardMode::Copy)
            .source(blocked_src)
            .recipient(20)
            .build_into_outbox(&mut outbox, 7, 1, now, &mut cid, 1);
        assert!(res.is_err());

        let allowed_src = ForwardSourceMessage {
            source_chat_id: 10,
            message_id: 2,
            album_group_id: Some(99),
            text: "album".into(),
            has_formatting: true,
            forward_allowed: true,
            copy_allowed: true,
            media_refs: vec![ForwardMediaRef {
                ref_id: "m1".into(),
                scope_chat_id: 10,
                reusable_across_chats: true,
                expires_at_ms: Some(5_000),
            }],
        };
        let mut report = ForwardBuilder::new(ForwardMode::Forward)
            .source(allowed_src)
            .recipients([20, 30, 40])
            .caption("see this")
            .build_into_outbox(&mut outbox, 7, 1, now, &mut cid, 1)
            .unwrap();
        assert_eq!(report.items.len(), 3);
        report.mark_succeeded(2, 20);
        report.mark_failed(2, 30, "flood");
        let cancelled = report.cancel_remaining(&mut outbox);
        assert_eq!(cancelled, 1);
        assert!(matches!(
            report.outcome(2, 20),
            Some(ForwardPairOutcome::Succeeded { .. })
        ));
        assert!(matches!(
            report.outcome(2, 30),
            Some(ForwardPairOutcome::Failed { .. })
        ));
        assert!(matches!(
            report.outcome(2, 40),
            Some(ForwardPairOutcome::Cancelled { .. })
        ));
        // Only failed/cancelled pairs can be retried; succeeded pair (2, 20) is never resent.
        assert_eq!(report.retryable_pairs(), vec![(2, 30), (2, 40)]);
    }

    #[test]
    fn offline_01_05_three_way_merge_conflict_and_permission_revoked() {
        let matrix = OfflineAvailabilityMatrix::with_defaults();
        assert_eq!(
            matrix.check("read_history").0,
            OfflineAvailability::LocalRead
        );
        assert_eq!(
            matrix.check("send_message").0,
            OfflineAvailability::DeferredWrite
        );
        assert_eq!(
            matrix.check("start_call").0,
            OfflineAvailability::OnlineOnly
        );

        let mut rec = OfflineReconciler::new();
        let intent = OfflineIntent {
            intent_id: "i1".into(),
            account_id: 1,
            target_id: "chat:10".into(),
            base_version: 1,
            base_fields: BTreeMap::from([
                ("title".into(), "Old".into()),
                ("topic".into(), "Base".into()),
            ]),
            local_patch: BTreeMap::from([("title".into(), "LocalTitle".into())]),
        };

        // Independent field changed on server -> automatic 3-way merge.
        let server_clean = BTreeMap::from([
            ("title".into(), "Old".into()),
            ("topic".into(), "ServerTopic".into()),
        ]);
        match rec.reconcile(&intent, 2, &server_clean, true) {
            ThreeWayMergeOutcome::Merged { version, fields } => {
                assert_eq!(version, 3);
                assert_eq!(fields["title"], "LocalTitle");
                assert_eq!(fields["topic"], "ServerTopic");
            }
            other => panic!("expected Merged, got {other:?}"),
        }

        // Same field changed on both devices -> explicit conflict persisted across snapshot.
        let server_conflict = BTreeMap::from([
            ("title".into(), "ServerTitle".into()),
            ("topic".into(), "ServerTopic".into()),
        ]);
        assert!(matches!(
            rec.reconcile(&intent, 3, &server_conflict, true),
            ThreeWayMergeOutcome::Conflict(_)
        ));
        let mut restored = OfflineReconciler::from_snapshot(rec.export_snapshot());
        let resolved = restored
            .resolve_conflict("i1", ConflictResolution::KeepLocal)
            .unwrap();
        assert_eq!(resolved["title"], "LocalTitle");

        // Revoked permission returns explicit PermissionRevoked.
        assert!(matches!(
            restored.reconcile(&intent, 4, &server_conflict, false),
            ThreeWayMergeOutcome::PermissionRevoked { .. }
        ));
    }

    #[test]
    fn job_01_05_misfire_policies_single_active_instance_and_step_checkpoints() {
        let mut sched = JobScheduler::new();
        sched.register(
            JobDefinition {
                name: "digest".into(),
                version: 1,
                interval_ms: 3_600_000,
                tz_offset_minutes: 180,
                misfire_policy: MisfirePolicy::RunOnceCoalesced,
                params_json: "{}".into(),
            },
            0,
        );
        // Device slept for 24h -> coalesced into 1 run.
        let runs = sched.plan_due_runs(24 * 3_600_000);
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].idempotency_key, "job:digest:0:main");

        // Second poll while active does not spawn duplicate instance.
        assert!(sched.plan_due_runs(25 * 3_600_000).is_empty());

        sched.mark_step_completed("digest", "fetch");
        assert!(sched.is_step_completed("digest", "fetch"));
        assert!(sched.complete_run("digest", &runs[0].run_id));
    }

    #[test]
    fn bridge_01_05_loop_prevention_pending_parents_ttl_sharing_and_restart() {
        let scope = BridgeScope {
            account_id: 1,
            channel_id: 100,
        };
        let mut b = MessageBridgeEngine::new("max-adapter", 2, 5_000);

        // Echo from same adapter is skipped (loop prevention).
        assert_eq!(
            b.ingest_external(BridgeIncomingMessage {
                scope: scope.clone(),
                local_id: 1,
                external_id: "ext-1".into(),
                origin: BridgeOriginTag {
                    adapter_id: "max-adapter".into(),
                    origin_event_id: "o1".into(),
                },
                reply_to_external: None,
                allow_content_sharing: true,
                attachment_kind: None,
                now_ms: 1_000,
            }),
            BridgeOutcome::SkippedLoop
        );

        // Content sharing denied & unsupported attachment.
        assert_eq!(
            b.ingest_external(BridgeIncomingMessage {
                scope: scope.clone(),
                local_id: 2,
                external_id: "ext-2".into(),
                origin: BridgeOriginTag {
                    adapter_id: "tg-adapter".into(),
                    origin_event_id: "o2".into(),
                },
                reply_to_external: None,
                allow_content_sharing: false,
                attachment_kind: None,
                now_ms: 1_000,
            }),
            BridgeOutcome::ContentSharingDenied
        );
        assert!(matches!(
            b.ingest_external(BridgeIncomingMessage {
                scope: scope.clone(),
                local_id: 3,
                external_id: "ext-3".into(),
                origin: BridgeOriginTag {
                    adapter_id: "tg-adapter".into(),
                    origin_event_id: "o3".into(),
                },
                reply_to_external: None,
                allow_content_sharing: true,
                attachment_kind: Some("sticker_3d"),
                now_ms: 1_000,
            }),
            BridgeOutcome::UnsupportedAttachment { .. }
        ));

        // Out-of-order reply waits for parent, survives snapshot restart, then resolves.
        assert_eq!(
            b.ingest_external(BridgeIncomingMessage {
                scope: scope.clone(),
                local_id: 11,
                external_id: "ext-child".into(),
                origin: BridgeOriginTag {
                    adapter_id: "tg-adapter".into(),
                    origin_event_id: "o4".into(),
                },
                reply_to_external: Some("ext-parent"),
                allow_content_sharing: true,
                attachment_kind: None,
                now_ms: 1_000,
            }),
            BridgeOutcome::DeferredAwaitingParent
        );
        let mut restored =
            MessageBridgeEngine::from_snapshot("max-adapter", 2, 5_000, b.export_snapshot());
        assert_eq!(
            restored.ingest_external(BridgeIncomingMessage {
                scope: scope.clone(),
                local_id: 10,
                external_id: "ext-parent".into(),
                origin: BridgeOriginTag {
                    adapter_id: "tg-adapter".into(),
                    origin_event_id: "o5".into(),
                },
                reply_to_external: None,
                allow_content_sharing: true,
                attachment_kind: Some("photo"),
                now_ms: 1_500,
            }),
            BridgeOutcome::Bridged {
                resolved_parent_local: None
            }
        );
        let flushed = restored.flush_resolved_parents(2_000);
        assert_eq!(flushed.len(), 1);
        assert_eq!(restored.lookup_local(&scope, "ext-child"), Some(11));
        assert_eq!(restored.lookup_external(&scope, 10), Some("ext-parent"));
    }
}
