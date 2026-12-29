//! Client-side privacy read gate (`GhostRead`), account-isolated local drafts (`DraftStore`),
//! deferred chat scroll anchors, `MessageRanges` coverage algebra, and FTS5 query optimization
//! helpers (`0.45.0`: `STATE-01..STATE-05`).

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// STATE-01 · GhostRead (Read Marker Gate) separating ghostMode and antiRead
// ---------------------------------------------------------------------------

/// Independent privacy toggles for presence (`ghost_mode`) and read receipts (`anti_read`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PrivacyReadPolicy {
    /// Suppress outgoing online/typing presence updates.
    pub ghost_mode: bool,
    /// Block automatic `CHAT_MARK (50)` read marker transmission.
    pub anti_read: bool,
}

impl PrivacyReadPolicy {
    pub fn should_send_auto_read_mark(self) -> bool {
        !self.anti_read
    }

    pub fn should_send_presence(self) -> bool {
        !self.ghost_mode
    }
}

/// Actions that may implicitly reveal a read marker on the server (e.g. voting in a poll).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImplicitRevealAction {
    SendMessage,
    AddReaction,
    VotePoll,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadGateDecision {
    Allow,
    RequireExplicitReveal(ImplicitRevealAction),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct GhostReadEntry {
    pub local_mark: i64,
    pub revealed_mark: i64,
    pub server_unread: i32,
    pub server_own_mark: i64,
}

/// Per-account, per-chat read marker gate (`STATE-01`).
/// Implements the `15 -> 0 -> 3` scenario without automatically emitting `CHAT_MARK (50)`.
#[derive(Debug, Clone, Default)]
pub struct GhostReadStore {
    policy: PrivacyReadPolicy,
    entries: HashMap<(i64, i64), GhostReadEntry>,
}

impl GhostReadStore {
    pub fn new(policy: PrivacyReadPolicy) -> Self {
        Self {
            policy,
            entries: HashMap::new(),
        }
    }

    pub fn policy(&self) -> PrivacyReadPolicy {
        self.policy
    }

    pub fn set_policy(&mut self, policy: PrivacyReadPolicy) {
        self.policy = policy;
    }

    pub fn sync_from_server(
        &mut self,
        account_id: i64,
        chat_id: i64,
        server_unread: i32,
        server_own_mark: i64,
    ) {
        let entry = self.entries.entry((account_id, chat_id)).or_default();
        entry.server_unread = server_unread.max(0);
        entry.server_own_mark = server_own_mark.max(entry.server_own_mark);
    }

    /// Update local read position when user scrolls inside chat.
    /// Returns `Some(mark)` to send `CHAT_MARK (50)` ONLY when `anti_read` is disabled.
    pub fn mark_read_local(&mut self, account_id: i64, chat_id: i64, mark: i64) -> Option<i64> {
        let entry = self.entries.entry((account_id, chat_id)).or_default();
        entry.local_mark = entry.local_mark.max(mark);
        if self.policy.should_send_auto_read_mark() {
            entry.revealed_mark = entry.revealed_mark.max(entry.local_mark);
            entry.server_unread = 0;
            Some(entry.revealed_mark)
        } else {
            None
        }
    }

    /// Record new incoming messages arriving after a local read (e.g. `15 -> 0 -> 3`).
    pub fn local_unread_count(
        &self,
        account_id: i64,
        chat_id: i64,
        messages_after_local_mark: i32,
    ) -> i32 {
        let Some(entry) = self.entries.get(&(account_id, chat_id)) else {
            return messages_after_local_mark.max(0);
        };
        if entry.local_mark <= entry.revealed_mark && self.policy.should_send_auto_read_mark() {
            return entry.server_unread.max(messages_after_local_mark.max(0));
        }
        messages_after_local_mark.max(0)
    }

    /// Check whether an action such as poll voting requires explicit caller consent under `anti_read`.
    pub fn check_action(&self, action: ImplicitRevealAction) -> ReadGateDecision {
        if self.policy.anti_read {
            ReadGateDecision::RequireExplicitReveal(action)
        } else {
            ReadGateDecision::Allow
        }
    }

    /// Explicitly reveal the local read marker for one chat (returns mark to transmit if advanced).
    pub fn reveal(&mut self, account_id: i64, chat_id: i64) -> Option<i64> {
        let entry = self.entries.get_mut(&(account_id, chat_id))?;
        if entry.local_mark > entry.revealed_mark {
            entry.revealed_mark = entry.local_mark;
            entry.server_unread = 0;
            Some(entry.revealed_mark)
        } else {
            None
        }
    }

    /// Explicitly reveal all pending local read markers for `account_id`.
    pub fn reveal_all(&mut self, account_id: i64) -> Vec<(i64, i64)> {
        let mut out = Vec::new();
        for (&(acc, chat_id), entry) in &mut self.entries {
            if acc == account_id && entry.local_mark > entry.revealed_mark {
                entry.revealed_mark = entry.local_mark;
                entry.server_unread = 0;
                out.push((chat_id, entry.revealed_mark));
            }
        }
        out.sort_unstable_by_key(|(chat_id, _)| *chat_id);
        out
    }

    pub fn entry(&self, account_id: i64, chat_id: i64) -> Option<GhostReadEntry> {
        self.entries.get(&(account_id, chat_id)).copied()
    }
}

// ---------------------------------------------------------------------------
// STATE-02 · Local DraftStore isolated by (account_id, chat_id, post_id)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct DraftKey {
    pub account_id: i64,
    pub chat_id: i64,
    pub post_id: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftRecord {
    pub text: String,
    pub reply_to: Option<i64>,
    pub updated_at_ms: i64,
}

/// Strictly local draft store (does NOT emit speculative opcodes `152`/`153`/`176`/`177`).
/// Separates active account memory from persisted per-account drafts.
#[derive(Debug, Default)]
pub struct DraftStore {
    active_account_id: Option<i64>,
    active_cache: HashMap<(i64, Option<i64>), DraftRecord>,
    persisted: BTreeMap<DraftKey, DraftRecord>,
}

impl DraftStore {
    pub fn new(active_account_id: i64) -> Self {
        Self {
            active_account_id: Some(active_account_id),
            active_cache: HashMap::new(),
            persisted: BTreeMap::new(),
        }
    }

    pub fn active_account(&self) -> Option<i64> {
        self.active_account_id
    }

    /// Save a draft, deduplicating identical writes with no state churn.
    pub fn set_draft(
        &mut self,
        account_id: i64,
        chat_id: i64,
        post_id: Option<i64>,
        text: impl Into<String>,
        reply_to: Option<i64>,
        updated_at_ms: i64,
    ) -> bool {
        let text = text.into();
        let key = DraftKey {
            account_id,
            chat_id,
            post_id,
        };
        if text.is_empty() && reply_to.is_none() {
            let removed = self.persisted.remove(&key).is_some();
            if self.active_account_id == Some(account_id) {
                self.active_cache.remove(&(chat_id, post_id));
            }
            return removed;
        }
        if let Some(existing) = self.persisted.get(&key) {
            if existing.text == text && existing.reply_to == reply_to {
                return false; // deduplicated
            }
        }
        let rec = DraftRecord {
            text,
            reply_to,
            updated_at_ms,
        };
        self.persisted.insert(key, rec.clone());
        if self.active_account_id == Some(account_id) {
            self.active_cache.insert((chat_id, post_id), rec);
        }
        true
    }

    pub fn get_draft(
        &self,
        account_id: i64,
        chat_id: i64,
        post_id: Option<i64>,
    ) -> Option<&DraftRecord> {
        if self.active_account_id == Some(account_id) {
            return self.active_cache.get(&(chat_id, post_id));
        }
        self.persisted.get(&DraftKey {
            account_id,
            chat_id,
            post_id,
        })
    }

    /// Switch active account: clears active memory while keeping previous account drafts persisted.
    pub fn switch_account(&mut self, next_account_id: i64) {
        self.active_cache.clear();
        self.active_account_id = Some(next_account_id);
        for (k, v) in &self.persisted {
            if k.account_id == next_account_id {
                self.active_cache.insert((k.chat_id, k.post_id), v.clone());
            }
        }
    }

    /// Completely remove all drafts belonging to a deleted account.
    pub fn delete_account(&mut self, account_id: i64) -> usize {
        let before = self.persisted.len();
        self.persisted.retain(|k, _| k.account_id != account_id);
        if self.active_account_id == Some(account_id) {
            self.active_cache.clear();
            self.active_account_id = None;
        }
        before - self.persisted.len()
    }
}

// ---------------------------------------------------------------------------
// STATE-03 · Persistent chat scroll anchors with deferred flush on close
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ScrollAnchor {
    pub message_id: i64,
    pub time_ms: i64,
    pub offset_px: f32,
}

#[derive(Debug, Default)]
pub struct ChatScrollMemory {
    anchors: HashMap<(i64, i64), ScrollAnchor>,
    dirty: HashMap<(i64, i64), ScrollAnchor>,
}

impl ChatScrollMemory {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn update(&mut self, account_id: i64, chat_id: i64, anchor: ScrollAnchor) {
        self.anchors.insert((account_id, chat_id), anchor);
        self.dirty.insert((account_id, chat_id), anchor);
    }

    pub fn get(&self, account_id: i64, chat_id: i64) -> Option<ScrollAnchor> {
        self.anchors.get(&(account_id, chat_id)).copied()
    }

    /// Drain dirty scroll anchor on chat close for deferred persistence.
    pub fn flush_on_close(&mut self, account_id: i64, chat_id: i64) -> Option<ScrollAnchor> {
        self.dirty.remove(&(account_id, chat_id))
    }

    pub fn delete_account(&mut self, account_id: i64) {
        self.anchors.retain(|(acc, _), _| *acc != account_id);
        self.dirty.retain(|(acc, _), _| *acc != account_id);
    }
}

// ---------------------------------------------------------------------------
// STATE-04 · MessageRanges coverage algebra + 2-min historySettleWindow
// ---------------------------------------------------------------------------

/// Default history settle window taken from Komet (`history_reconcile.dart`: 2 minutes).
pub const HISTORY_SETTLE_WINDOW_MS: i64 = 120_000;

/// Inclusive timestamp interval `[start_ms, end_ms]` proven loaded from the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct TimeRange {
    pub start_ms: i64,
    pub end_ms: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageRanges {
    ranges: Vec<TimeRange>,
}

impl MessageRanges {
    pub fn new() -> Self {
        Self { ranges: Vec::new() }
    }

    pub fn ranges(&self) -> &[TimeRange] {
        &self.ranges
    }

    /// Merge a proven contiguous fetched interval into the sorted disjoint range set.
    pub fn record_range(&mut self, start_ms: i64, end_ms: i64) {
        if start_ms > end_ms {
            return;
        }
        self.ranges.push(TimeRange { start_ms, end_ms });
        self.ranges.sort_by_key(|r| (r.start_ms, r.end_ms));
        let mut merged: Vec<TimeRange> = Vec::with_capacity(self.ranges.len());
        for r in self.ranges.drain(..) {
            if let Some(last) = merged.last_mut() {
                if r.start_ms <= last.end_ms.saturating_add(1) {
                    last.end_ms = last.end_ms.max(r.end_ms);
                    continue;
                }
            }
            merged.push(r);
        }
        self.ranges = merged;
    }

    /// Returns true if `[start_ms, end_ms]` is completely covered without gaps.
    pub fn covers_window(&self, start_ms: i64, end_ms: i64) -> bool {
        if start_ms > end_ms {
            return true;
        }
        self.ranges
            .iter()
            .any(|r| r.start_ms <= start_ms && r.end_ms >= end_ms)
    }

    /// Compute coverage ratio `[0.0, 1.0]` of `[start_ms, end_ms]` inside local history.
    pub fn coverage_of_fetch(&self, start_ms: i64, end_ms: i64) -> f64 {
        if start_ms >= end_ms {
            return if self.covers_window(start_ms, end_ms) {
                1.0
            } else {
                0.0
            };
        }
        let span = (end_ms as i128 - start_ms as i128) as f64;
        let mut covered = 0i128;
        for r in &self.ranges {
            let lo = r.start_ms.max(start_ms);
            let hi = r.end_ms.min(end_ms);
            if hi > lo {
                covered += hi as i128 - lo as i128;
            }
        }
        (covered as f64 / span).clamp(0.0, 1.0)
    }

    /// Clip an older-history candidate slice so gaps are never bridged silently.
    pub fn clip_older(&self, anchor_ms: i64) -> Option<TimeRange> {
        self.ranges
            .iter()
            .find(|r| r.start_ms <= anchor_ms && anchor_ms <= r.end_ms)
            .map(|r| TimeRange {
                start_ms: r.start_ms,
                end_ms: anchor_ms,
            })
    }

    /// Clip a newer-history candidate slice so gaps are never bridged silently.
    pub fn clip_newer(&self, anchor_ms: i64) -> Option<TimeRange> {
        self.ranges
            .iter()
            .find(|r| r.start_ms <= anchor_ms && anchor_ms <= r.end_ms)
            .map(|r| TimeRange {
                start_ms: anchor_ms,
                end_ms: r.end_ms,
            })
    }

    /// Clip an around-anchor window to the single contiguous covered range containing `anchor_ms`.
    pub fn clip_around(&self, anchor_ms: i64, half_window_ms: i64) -> Option<TimeRange> {
        self.ranges
            .iter()
            .find(|r| r.start_ms <= anchor_ms && anchor_ms <= r.end_ms)
            .map(|r| TimeRange {
                start_ms: r.start_ms.max(anchor_ms.saturating_sub(half_window_ms)),
                end_ms: r.end_ms.min(anchor_ms.saturating_add(half_window_ms)),
            })
    }
}

/// Evaluate whether a locally stored message missing from a server history page may be
/// considered deleted under the settle window (`STATE-04`: 119 s keep / 120 s keep / 121 s delete).
pub fn should_confirm_remote_delete(
    msg_time_ms: i64,
    now_ms: i64,
    settle_window_ms: i64,
    is_pending: bool,
    page_complete: bool,
    explicit_server_delete: bool,
) -> bool {
    if explicit_server_delete {
        return true;
    }
    if is_pending || !page_complete {
        return false;
    }
    now_ms.saturating_sub(msg_time_ms) > settle_window_ms
}

// ---------------------------------------------------------------------------
// STATE-05 · SQLite FTS5 query optimizer helpers (waxum pattern)
// ---------------------------------------------------------------------------

/// Minimum term length required before enabling `ORDER BY rank` in FTS5 (`STATE-05`).
pub const MIN_RANKED_TERM_LEN: usize = 3;

/// Maximum IDs per SQLite `IN (...)` hydration chunk (`STATE-05`).
pub const FTS_HYDRATE_CHUNK_SIZE: usize = 900;

/// Escape arbitrary user input into safe FTS5 prefix tokens (`"tok"*`).
pub fn build_fts5_prefix_query(input: &str) -> String {
    input
        .split_whitespace()
        .filter_map(|raw| {
            let cleaned: String = raw
                .chars()
                .filter(|c| c.is_alphanumeric() || *c == '_' || *c == '-')
                .collect();
            if cleaned.is_empty() {
                None
            } else {
                Some(format!("\"{cleaned}\"*"))
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Returns `true` only when every token is at least `MIN_RANKED_TERM_LEN` chars long,
/// avoiding slow `ORDER BY rank` scans on 1–2 char queries over 100k+ rows.
pub fn should_rank_fts5_query(input: &str) -> bool {
    let tokens: Vec<usize> = input
        .split_whitespace()
        .map(|t| t.chars().filter(|c| c.is_alphanumeric()).count())
        .filter(|&len| len > 0)
        .collect();
    !tokens.is_empty() && tokens.iter().any(|&len| len >= MIN_RANKED_TERM_LEN)
}

/// Partition IDs into chunks of at most `FTS_HYDRATE_CHUNK_SIZE` (900) for safe SQLite hydration.
pub fn chunk_ids_for_hydration(ids: &[i64]) -> Vec<&[i64]> {
    ids.chunks(FTS_HYDRATE_CHUNK_SIZE).collect()
}

// ---------------------------------------------------------------------------
// 0.65.0 · Privacy management, scope diff, preview & conflicts (PRIV-01..05)
// ---------------------------------------------------------------------------

/// Explicitly surfaces whether a privacy setting applies to device, account, or server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PrivacyScope {
    Device,
    Account,
    Server,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrivacyDiffEntry {
    pub key: String,
    pub scope: PrivacyScope,
    pub local_value: Option<String>,
    pub server_value: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrivacyPreview {
    pub applicable: Vec<PrivacyDiffEntry>,
    pub unknown_or_unavailable: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrivacyApplyOutcome {
    Applied {
        revision: u64,
        key: String,
        value: String,
    },
    Conflict {
        server_revision: u64,
        key: String,
        server_value: Option<String>,
        local_intent: String,
    },
    Cancelled,
}

/// Manages privacy settings, exceptions, diff vs server, and optimistic conflict detection.
#[derive(Debug, Clone)]
pub struct PrivacyApi {
    pub account_id: i64,
    server_revision: u64,
    server_values: BTreeMap<String, String>,
    local_policies: BTreeMap<String, (PrivacyScope, String)>,
    exceptions: BTreeMap<String, Vec<i64>>,
    supported_keys: BTreeMap<String, PrivacyScope>,
}

impl PrivacyApi {
    pub fn new(
        account_id: i64,
        server_revision: u64,
        server_values: BTreeMap<String, String>,
    ) -> Self {
        let mut supported_keys = BTreeMap::new();
        supported_keys.insert("phone_visibility".to_owned(), PrivacyScope::Server);
        supported_keys.insert("last_seen".to_owned(), PrivacyScope::Server);
        supported_keys.insert("calls".to_owned(), PrivacyScope::Server);
        supported_keys.insert("group_invites".to_owned(), PrivacyScope::Server);
        supported_keys.insert("ghost_mode".to_owned(), PrivacyScope::Device);
        supported_keys.insert("anti_read".to_owned(), PrivacyScope::Device);
        Self {
            account_id,
            server_revision,
            server_values,
            local_policies: BTreeMap::new(),
            exceptions: BTreeMap::new(),
            supported_keys,
        }
    }

    pub fn server_revision(&self) -> u64 {
        self.server_revision
    }

    pub fn server_value(&self, key: &str) -> Option<&str> {
        self.server_values.get(key).map(String::as_str)
    }

    pub fn set_local_policy(
        &mut self,
        key: impl Into<String>,
        value: impl Into<String>,
        scope: PrivacyScope,
    ) {
        self.local_policies
            .insert(key.into(), (scope, value.into()));
    }

    pub fn set_exception(&mut self, key: impl Into<String>, user_ids: Vec<i64>) {
        self.exceptions.insert(key.into(), user_ids);
    }

    pub fn exceptions(&self, key: &str) -> &[i64] {
        self.exceptions.get(key).map(Vec::as_slice).unwrap_or(&[])
    }

    pub fn diff_local_vs_server(&self) -> Vec<PrivacyDiffEntry> {
        let mut diffs = Vec::new();
        for (key, (scope, local_val)) in &self.local_policies {
            let server_val = self.server_values.get(key).cloned();
            if server_val.as_deref() != Some(local_val.as_str()) {
                diffs.push(PrivacyDiffEntry {
                    key: key.clone(),
                    scope: *scope,
                    local_value: Some(local_val.clone()),
                    server_value: server_val,
                });
            }
        }
        diffs
    }

    pub fn preview_changes(&self, desired: &BTreeMap<String, String>) -> PrivacyPreview {
        let mut applicable = Vec::new();
        let mut unknown_or_unavailable = Vec::new();
        for (key, val) in desired {
            match self.supported_keys.get(key) {
                Some(&scope) => applicable.push(PrivacyDiffEntry {
                    key: key.clone(),
                    scope,
                    local_value: Some(val.clone()),
                    server_value: self.server_values.get(key).cloned(),
                }),
                None => unknown_or_unavailable.push(key.clone()),
            }
        }
        PrivacyPreview {
            applicable,
            unknown_or_unavailable,
        }
    }

    /// Detect concurrent change from another device before overwriting (`PRIV-04`).
    pub fn apply_server_update(
        &mut self,
        incoming_revision: u64,
        key: impl Into<String>,
        server_value: impl Into<String>,
        expected_revision: Option<u64>,
        local_intent: impl Into<String>,
    ) -> PrivacyApplyOutcome {
        let key = key.into();
        let server_value = server_value.into();
        let local_intent = local_intent.into();
        self.server_values.insert(key.clone(), server_value.clone());
        self.server_revision = self.server_revision.max(incoming_revision);
        if let Some(expected) = expected_revision {
            if expected != incoming_revision {
                return PrivacyApplyOutcome::Conflict {
                    server_revision: self.server_revision,
                    key,
                    server_value: Some(server_value),
                    local_intent,
                };
            }
        }
        PrivacyApplyOutcome::Applied {
            revision: self.server_revision,
            key,
            value: server_value,
        }
    }
}

// ---------------------------------------------------------------------------
// 0.72.0 · History focus, gaps & stale-page cancellation (FOCUS-01..05)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryFocusTarget {
    Latest,
    FirstUnread,
    MessageId(i64),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FocusWindow {
    pub generation: u64,
    pub target: HistoryFocusTarget,
    pub anchor_id: Option<i64>,
    pub item_ids: Vec<i64>,
    pub gap_before: bool,
    pub gap_after: bool,
    pub force_load_around: bool,
    pub fallback_reason: Option<String>,
}

/// Manages history navigation windows without sending network read marks (`FOCUS-01..05`).
#[derive(Debug)]
pub struct HistoryFocusController {
    max_window_items: usize,
    window: FocusWindow,
}

impl HistoryFocusController {
    pub fn new(max_window_items: usize) -> Self {
        Self {
            max_window_items: max_window_items.max(1),
            window: FocusWindow {
                generation: 0,
                target: HistoryFocusTarget::Latest,
                anchor_id: None,
                item_ids: Vec::new(),
                gap_before: false,
                gap_after: false,
                force_load_around: false,
                fallback_reason: None,
            },
        }
    }

    pub fn focus(
        &mut self,
        target: HistoryFocusTarget,
        is_unsubscribed_public_channel: bool,
        is_regular_tier: bool,
    ) -> u64 {
        self.window.generation = self.window.generation.saturating_add(1);
        self.window.target = target;
        self.window.anchor_id = match target {
            HistoryFocusTarget::MessageId(id) => Some(id),
            HistoryFocusTarget::Latest | HistoryFocusTarget::FirstUnread => None,
        };
        // Per MAX 26.46.0 `chat-history-force-update-uns-pchannels` for `REGULAR`.
        self.window.force_load_around = is_unsubscribed_public_channel && is_regular_tier;
        self.window.fallback_reason = None;
        self.window.generation
    }

    pub fn requires_force_load_around(&self) -> bool {
        self.window.force_load_around
    }

    pub fn apply_window_page(
        &mut self,
        generation: u64,
        mut item_ids: Vec<i64>,
        gap_before: bool,
        gap_after: bool,
        fallback_reason: Option<String>,
    ) -> bool {
        if generation != self.window.generation {
            return false;
        }
        if item_ids.len() > self.max_window_items {
            item_ids.truncate(self.max_window_items);
        }
        self.window.item_ids = item_ids;
        self.window.gap_before = gap_before;
        self.window.gap_after = gap_after;
        self.window.fallback_reason = fallback_reason;
        true
    }

    pub fn current_window(&self) -> &FocusWindow {
        &self.window
    }
}

// ---------------------------------------------------------------------------
// 0.77.0 · NotificationDecisionEngine & ChannelViewFilterPolicy (NOTIFY-01..05)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NotificationContentVisibility {
    Full,
    SenderOnly,
    Hidden,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NotificationEventKind {
    New,
    Edited,
    Deleted,
    ReadOnOtherDevice,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct NotificationGroupKey {
    pub account_id: i64,
    pub chat_id: i64,
    pub thread_id: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum NotificationReason {
    Visible,
    MentionOverride,
    EditedExisting,
    DeletedMessage,
    ReadElsewhere,
    DuplicateEvent,
    MutedChat,
    ActiveChat,
    LocallyRead,
    ChannelViewFiltered,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationPayload {
    pub notification_id: String,
    pub group: NotificationGroupKey,
    pub message_id: i64,
    pub sender_label: Option<String>,
    pub text_preview: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum NotificationDecision {
    Show {
        payload: NotificationPayload,
        reason: NotificationReason,
    },
    Replace {
        payload: NotificationPayload,
        reason: NotificationReason,
    },
    Dismiss {
        notification_id: String,
        group: NotificationGroupKey,
        reason: NotificationReason,
    },
    Suppress {
        group: NotificationGroupKey,
        reason: NotificationReason,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationInput {
    pub account_id: i64,
    pub chat_id: i64,
    pub thread_id: Option<i64>,
    pub message_id: i64,
    pub event_id: String,
    pub kind: NotificationEventKind,
    pub sender_name: String,
    pub body_text: String,
    pub muted: bool,
    pub is_mention: bool,
    pub is_active_chat: bool,
    pub locally_read: bool,
    pub lock_screen: bool,
    pub channel_views: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ChannelViewFilterPolicy {
    pub channel_view_filter: bool,
    pub channel_view_skip_debounce: bool,
}

impl ChannelViewFilterPolicy {
    pub fn should_suppress_view_count(&self, views: Option<u32>) -> bool {
        self.channel_view_filter && views == Some(1)
    }
}

/// Resets single-view placeholder entries (`channel_views == 1`) to `0` for the given message ids.
/// Mirrors `UPDATE messages SET channel_views = 0 WHERE channel_views = 1 AND id IN (...)`
/// (`decompiled/26.46.1/sources/defpackage/fbi.java:2642`).
pub fn batch_reset_single_channel_views(views: &mut BTreeMap<i64, u32>, ids: &[i64]) -> usize {
    let mut updated = 0usize;
    for id in ids {
        if let Some(v) = views.get_mut(id) {
            if *v == 1 {
                *v = 0;
                updated += 1;
            }
        }
    }
    updated
}

#[derive(Debug, Default)]
pub struct NotificationDecisionEngine {
    visibility: Option<NotificationContentVisibility>,
    channel_view_policy: ChannelViewFilterPolicy,
    seen_events: std::collections::BTreeSet<String>,
    active_ids: std::collections::BTreeSet<String>,
    suppressed_ids: std::collections::BTreeSet<String>,
}

impl NotificationDecisionEngine {
    pub fn new(
        visibility: NotificationContentVisibility,
        channel_view_policy: ChannelViewFilterPolicy,
    ) -> Self {
        Self {
            visibility: Some(visibility),
            channel_view_policy,
            seen_events: std::collections::BTreeSet::new(),
            active_ids: std::collections::BTreeSet::new(),
            suppressed_ids: std::collections::BTreeSet::new(),
        }
    }

    pub fn notification_id(group: NotificationGroupKey, message_id: i64) -> String {
        match group.thread_id {
            Some(t) => format!(
                "{}:{}:{}:{}",
                group.account_id, group.chat_id, t, message_id
            ),
            None => format!("{}:{}:{}", group.account_id, group.chat_id, message_id),
        }
    }

    pub fn evaluate(&mut self, input: &NotificationInput) -> NotificationDecision {
        let group = NotificationGroupKey {
            account_id: input.account_id,
            chat_id: input.chat_id,
            thread_id: input.thread_id,
        };
        let notification_id = Self::notification_id(group, input.message_id);

        if !self.seen_events.insert(input.event_id.clone()) {
            return NotificationDecision::Suppress {
                group,
                reason: NotificationReason::DuplicateEvent,
            };
        }

        match input.kind {
            NotificationEventKind::Deleted => {
                self.active_ids.remove(&notification_id);
                return NotificationDecision::Dismiss {
                    notification_id,
                    group,
                    reason: NotificationReason::DeletedMessage,
                };
            }
            NotificationEventKind::ReadOnOtherDevice => {
                self.active_ids.remove(&notification_id);
                return NotificationDecision::Dismiss {
                    notification_id,
                    group,
                    reason: NotificationReason::ReadElsewhere,
                };
            }
            NotificationEventKind::Edited => {
                if input.locally_read
                    || self.suppressed_ids.contains(&notification_id)
                    || !self.active_ids.contains(&notification_id)
                {
                    return NotificationDecision::Suppress {
                        group,
                        reason: NotificationReason::LocallyRead,
                    };
                }
                let payload = self.build_payload(notification_id, group, input);
                return NotificationDecision::Replace {
                    payload,
                    reason: NotificationReason::EditedExisting,
                };
            }
            NotificationEventKind::New => {}
        }

        if self
            .channel_view_policy
            .should_suppress_view_count(input.channel_views)
        {
            self.suppressed_ids.insert(notification_id);
            return NotificationDecision::Suppress {
                group,
                reason: NotificationReason::ChannelViewFiltered,
            };
        }
        if input.locally_read {
            self.suppressed_ids.insert(notification_id);
            return NotificationDecision::Suppress {
                group,
                reason: NotificationReason::LocallyRead,
            };
        }
        if input.is_active_chat {
            self.suppressed_ids.insert(notification_id);
            return NotificationDecision::Suppress {
                group,
                reason: NotificationReason::ActiveChat,
            };
        }
        if input.muted && !input.is_mention {
            self.suppressed_ids.insert(notification_id);
            return NotificationDecision::Suppress {
                group,
                reason: NotificationReason::MutedChat,
            };
        }

        let payload = self.build_payload(notification_id.clone(), group, input);
        self.active_ids.insert(notification_id);
        NotificationDecision::Show {
            payload,
            reason: if input.muted && input.is_mention {
                NotificationReason::MentionOverride
            } else {
                NotificationReason::Visible
            },
        }
    }

    fn build_payload(
        &self,
        notification_id: String,
        group: NotificationGroupKey,
        input: &NotificationInput,
    ) -> NotificationPayload {
        let effective_visibility = if input.lock_screen {
            match self
                .visibility
                .unwrap_or(NotificationContentVisibility::Full)
            {
                NotificationContentVisibility::Full => NotificationContentVisibility::Hidden,
                other => other,
            }
        } else {
            self.visibility
                .unwrap_or(NotificationContentVisibility::Full)
        };
        let (sender_label, text_preview) = match effective_visibility {
            NotificationContentVisibility::Full => (
                Some(input.sender_name.clone()),
                Some(input.body_text.clone()),
            ),
            NotificationContentVisibility::SenderOnly => (Some(input.sender_name.clone()), None),
            NotificationContentVisibility::Hidden => (None, None),
        };
        NotificationPayload {
            notification_id,
            group,
            message_id: input.message_id,
            sender_label,
            text_preview,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ghost_read_15_to_0_to_3_and_all_policy_combinations() {
        let mut store = GhostReadStore::new(PrivacyReadPolicy {
            ghost_mode: false,
            anti_read: true,
        });
        store.sync_from_server(1, 100, 15, 1000);
        // Local scroll clears visible unread without sending CHAT_MARK (50).
        assert_eq!(store.mark_read_local(1, 100, 2000), None);
        assert_eq!(store.local_unread_count(1, 100, 0), 0);
        // Three new messages arrive -> local unread is 3, still no CHAT_MARK sent.
        assert_eq!(store.local_unread_count(1, 100, 3), 3);
        assert_eq!(
            store.check_action(ImplicitRevealAction::VotePoll),
            ReadGateDecision::RequireExplicitReveal(ImplicitRevealAction::VotePoll)
        );
        // Explicit reveal emits 2000 once.
        assert_eq!(store.reveal(1, 100), Some(2000));
        assert_eq!(store.reveal(1, 100), None);

        // Verify all 4 combinations of ghost_mode / anti_read.
        for ghost in [false, true] {
            for anti in [false, true] {
                let p = PrivacyReadPolicy {
                    ghost_mode: ghost,
                    anti_read: anti,
                };
                assert_eq!(p.should_send_presence(), !ghost);
                assert_eq!(p.should_send_auto_read_mark(), !anti);
            }
        }
    }

    #[test]
    fn drafts_and_scroll_anchors_are_isolated_per_account_and_post() {
        let mut drafts = DraftStore::new(1);
        assert!(drafts.set_draft(1, 10, None, "hello", None, 100));
        assert!(!drafts.set_draft(1, 10, None, "hello", None, 200)); // deduplicated
        assert!(drafts.set_draft(1, 10, Some(77), "comment draft", None, 150));

        drafts.switch_account(2);
        assert!(drafts.get_draft(2, 10, None).is_none());
        drafts.set_draft(2, 10, None, "acct2", None, 300);

        drafts.switch_account(1);
        assert_eq!(drafts.get_draft(1, 10, None).unwrap().text, "hello");
        assert_eq!(
            drafts.get_draft(1, 10, Some(77)).unwrap().text,
            "comment draft"
        );

        assert_eq!(drafts.delete_account(1), 2);
        assert!(drafts.get_draft(1, 10, None).is_none());
        assert_eq!(drafts.get_draft(2, 10, None).unwrap().text, "acct2");

        let mut scroll = ChatScrollMemory::new();
        let a = ScrollAnchor {
            message_id: 55,
            time_ms: 999,
            offset_px: 12.5,
        };
        scroll.update(2, 10, a);
        assert_eq!(scroll.flush_on_close(2, 10), Some(a));
        assert_eq!(scroll.flush_on_close(2, 10), None);
        assert_eq!(scroll.get(2, 10), Some(a));
    }

    #[test]
    fn message_ranges_and_settle_window_boundary_119_120_121() {
        let mut r = MessageRanges::new();
        r.record_range(100, 200);
        r.record_range(201, 300); // merges cleanly
        r.record_range(500, 600);
        assert!(r.covers_window(150, 280));
        assert!(!r.covers_window(250, 520));
        assert_eq!(
            r.clip_older(250),
            Some(TimeRange {
                start_ms: 100,
                end_ms: 250
            })
        );
        assert_eq!(
            r.clip_newer(250),
            Some(TimeRange {
                start_ms: 250,
                end_ms: 300
            })
        );
        assert_eq!(
            r.clip_around(250, 20),
            Some(TimeRange {
                start_ms: 230,
                end_ms: 270
            })
        );
        assert!((r.coverage_of_fetch(200, 400) - 0.5).abs() < 1e-6);

        let now = 1_000_000;
        assert!(!should_confirm_remote_delete(
            now - 119_000,
            now,
            HISTORY_SETTLE_WINDOW_MS,
            false,
            true,
            false
        ));
        assert!(!should_confirm_remote_delete(
            now - 120_000,
            now,
            HISTORY_SETTLE_WINDOW_MS,
            false,
            true,
            false
        ));
        assert!(should_confirm_remote_delete(
            now - 121_000,
            now,
            HISTORY_SETTLE_WINDOW_MS,
            false,
            true,
            false
        ));
        assert!(!should_confirm_remote_delete(
            now - 900_000,
            now,
            HISTORY_SETTLE_WINDOW_MS,
            true,
            true,
            false
        ));
        assert!(!should_confirm_remote_delete(
            now - 900_000,
            now,
            HISTORY_SETTLE_WINDOW_MS,
            false,
            false,
            false
        ));
        assert!(should_confirm_remote_delete(
            now,
            now,
            HISTORY_SETTLE_WINDOW_MS,
            false,
            false,
            true
        ));
    }

    #[test]
    fn fts5_query_escaping_rank_gate_and_chunking() {
        assert_eq!(
            build_fts5_prefix_query("привет, мир!"),
            "\"привет\"* \"мир\"*"
        );
        assert!(!should_rank_fts5_query("a b"));
        assert!(should_rank_fts5_query("ab hello"));
        let ids: Vec<i64> = (0..1850).collect();
        let chunks = chunk_ids_for_hydration(&ids);
        assert_eq!(chunks.len(), 3);
        assert_eq!(chunks[0].len(), 900);
        assert_eq!(chunks[2].len(), 50);
    }

    #[test]
    fn priv_01_05_diff_preview_conflict_and_scope_tracking() {
        let mut server = BTreeMap::new();
        server.insert("phone_visibility".to_owned(), "contacts".to_owned());
        server.insert("unknown_flag".to_owned(), "v1".to_owned());
        let mut api = PrivacyApi::new(7, 1, server);
        api.set_local_policy("phone_visibility", "nobody", PrivacyScope::Account);
        api.set_local_policy("ghost_mode", "true", PrivacyScope::Device);

        let diffs = api.diff_local_vs_server();
        assert!(diffs
            .iter()
            .any(|d| d.key == "phone_visibility" && d.scope == PrivacyScope::Account));

        let mut desired = BTreeMap::new();
        desired.insert("phone_visibility".to_owned(), "nobody".to_owned());
        desired.insert("unknown_flag".to_owned(), "v2".to_owned());
        let preview = api.preview_changes(&desired);
        assert_eq!(preview.applicable.len(), 1);
        assert_eq!(
            preview.unknown_or_unavailable,
            vec!["unknown_flag".to_owned()]
        );

        // Conflict when server revision changed from another device.
        let conflict =
            api.apply_server_update(2, "phone_visibility", "everyone", Some(1), "nobody");
        assert!(matches!(conflict, PrivacyApplyOutcome::Conflict { .. }));
        assert_eq!(api.server_value("phone_visibility"), Some("everyone"));
    }

    #[test]
    fn focus_01_05_ignores_stale_pages_and_forces_unsub_public_channel() {
        let mut ctrl = HistoryFocusController::new(10);
        let g1 = ctrl.focus(HistoryFocusTarget::MessageId(500), true, true);
        assert!(ctrl.requires_force_load_around());

        // Switching focus advances generation; late page from g1 is ignored.
        let g2 = ctrl.focus(HistoryFocusTarget::FirstUnread, false, true);
        assert_ne!(g1, g2);
        assert!(!ctrl.apply_window_page(g1, vec![100, 101], true, true, None));
        assert!(ctrl.apply_window_page(
            g2,
            vec![600, 601],
            true,
            false,
            Some("target_deleted".into())
        ));
        let w = ctrl.current_window();
        assert_eq!(w.item_ids, vec![600, 601]);
        assert!(w.gap_before);
        assert!(!w.gap_after);
        assert_eq!(w.fallback_reason.as_deref(), Some("target_deleted"));
    }

    #[test]
    fn notify_01_05_lockscreen_canary_dedup_edit_dismiss_and_channel_views() {
        let mut engine = NotificationDecisionEngine::new(
            NotificationContentVisibility::Full,
            ChannelViewFilterPolicy {
                channel_view_filter: true,
                channel_view_skip_debounce: false,
            },
        );
        let secret = "CANARY_SECRET_OTP_994411";
        let mut input = NotificationInput {
            account_id: 1,
            chat_id: 50,
            thread_id: Some(7),
            message_id: 100,
            event_id: "ev-1".into(),
            kind: NotificationEventKind::New,
            sender_name: "Alice".into(),
            body_text: secret.into(),
            muted: false,
            is_mention: false,
            is_active_chat: false,
            locally_read: false,
            lock_screen: true,
            channel_views: None,
        };

        let d = engine.evaluate(&input);
        let serialized = serde_json::to_string(&d).unwrap();
        assert!(!serialized.contains(secret));
        assert!(!serialized.contains("Alice"));
        assert!(matches!(d, NotificationDecision::Show { .. }));

        // Duplicate event is suppressed.
        assert!(matches!(
            engine.evaluate(&input),
            NotificationDecision::Suppress {
                reason: NotificationReason::DuplicateEvent,
                ..
            }
        ));

        // Edit replaces active notification.
        input.event_id = "ev-2".into();
        input.kind = NotificationEventKind::Edited;
        assert!(matches!(
            engine.evaluate(&input),
            NotificationDecision::Replace { .. }
        ));

        // Delete dismisses it.
        input.event_id = "ev-3".into();
        input.kind = NotificationEventKind::Deleted;
        assert!(matches!(
            engine.evaluate(&input),
            NotificationDecision::Dismiss { .. }
        ));

        // Channel view reset helper mirrors fbi.java:2642.
        let mut views = BTreeMap::from([(1_i64, 1_u32), (2, 5), (3, 1)]);
        let changed = batch_reset_single_channel_views(&mut views, &[1, 2, 3]);
        assert_eq!(changed, 2);
        assert_eq!(views[&1], 0);
        assert_eq!(views[&2], 5);
        assert_eq!(views[&3], 0);
    }
}
