//! Ergonomic SDK helpers: cursor-safe `IterBuffer`, leak-free `Standby`, RAII
//! `StanzaInterceptor`, `RetryPolicy`/`SendWindow`/`RateLimiter`, `AccountManager`,
//! and PII-free atomic telemetry counters (`0.49.0`: `DX-01..DX-06`).

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::ops::ControlFlow;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serde::Serialize;
use tokio::sync::{oneshot, Mutex};

// ---------------------------------------------------------------------------
// DX-01 · Cursor-safe IterBuffer & reactions first-page size clamp
// ---------------------------------------------------------------------------

/// Default first-page size for `msg-get-reactions-first-page-size` (`DX-01`).
pub const DEFAULT_REACTIONS_FIRST_PAGE_SIZE: usize = 15;

/// Normalize `msg-get-reactions-first-page-size` to `1..=100`, falling back to `15`.
pub fn clamp_reactions_first_page_size(raw: Option<usize>) -> usize {
    match raw {
        Some(n) if (1..=100).contains(&n) => n,
        _ => DEFAULT_REACTIONS_FIRST_PAGE_SIZE,
    }
}

/// Generic paginated buffer guarding against empty pages, repeated cursors, and overlaps.
#[derive(Debug)]
pub struct IterBuffer<T, C: Eq + Clone> {
    buffer: VecDeque<T>,
    last_cursor: Option<C>,
    seen_cursors: HashSet<String>,
    exhausted: bool,
}

impl<T, C: Eq + Clone> Default for IterBuffer<T, C> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T, C: Eq + Clone> IterBuffer<T, C> {
    pub fn new() -> Self {
        Self {
            buffer: VecDeque::new(),
            last_cursor: None,
            seen_cursors: HashSet::new(),
            exhausted: false,
        }
    }

    pub fn is_exhausted(&self) -> bool {
        self.exhausted && self.buffer.is_empty()
    }

    /// Push a fetched page. Stops automatically on empty page or repeated cursor token.
    pub fn push_page(&mut self, items: Vec<T>, next_cursor: Option<C>, cursor_key: Option<String>) {
        if items.is_empty() {
            self.exhausted = true;
            return;
        }
        self.buffer.extend(items);
        match next_cursor {
            None => self.exhausted = true,
            Some(c) => {
                let repeated = self.last_cursor.as_ref() == Some(&c)
                    || cursor_key
                        .as_ref()
                        .is_some_and(|k| !self.seen_cursors.insert(k.clone()));
                if repeated {
                    self.exhausted = true;
                } else {
                    self.last_cursor = Some(c);
                }
            }
        }
    }

    pub fn pop_next(&mut self) -> Option<T> {
        self.buffer.pop_front()
    }

    pub fn next_cursor(&self) -> Option<&C> {
        if self.exhausted {
            None
        } else {
            self.last_cursor.as_ref()
        }
    }
}

// ---------------------------------------------------------------------------
// DX-02 · Standby one-shot event waiter with guaranteed cleanup on timeout
// ---------------------------------------------------------------------------

type StandbyWaiter<T> = (
    u64,
    Box<dyn Fn(&T) -> bool + Send + Sync>,
    oneshot::Sender<T>,
);

/// Leak-free waiter matching incoming events against registered predicates (`DX-02`).
pub struct Standby<T: Clone + Send + 'static> {
    next_id: AtomicU64,
    waiters: Arc<Mutex<Vec<StandbyWaiter<T>>>>,
}

impl<T: Clone + Send + 'static> Default for Standby<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Clone + Send + 'static> Standby<T> {
    pub fn new() -> Self {
        Self {
            next_id: AtomicU64::new(1),
            waiters: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// Wait for the first event matching `predicate`, removing the waiter on timeout/cancel.
    pub async fn wait_for<F>(&self, timeout: Duration, predicate: F) -> Option<T>
    where
        F: Fn(&T) -> bool + Send + Sync + 'static,
    {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.waiters
            .lock()
            .await
            .push((id, Box::new(predicate), tx));
        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(val)) => Some(val),
            _ => {
                // Always clean up expired or cancelled waiter to prevent memory leaks.
                self.waiters.lock().await.retain(|(wid, _, _)| *wid != id);
                None
            }
        }
    }

    /// Dispatch an event to all matching waiters (each fires once).
    pub async fn process(&self, event: &T) {
        let mut guard = self.waiters.lock().await;
        let mut remaining = Vec::with_capacity(guard.len());
        for (id, pred, tx) in guard.drain(..) {
            if tx.is_closed() {
                continue;
            }
            if pred(event) {
                drop(tx.send(event.clone()));
            } else {
                remaining.push((id, pred, tx));
            }
        }
        *guard = remaining;
    }

    pub async fn pending_count(&self) -> usize {
        self.waiters.lock().await.len()
    }
}

// ---------------------------------------------------------------------------
// DX-03 · StanzaInterceptor with protected frames and RAII removal
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameClass {
    Ping,
    Ack,
    Auth,
    Regular,
}

impl FrameClass {
    pub fn is_protected(self) -> bool {
        matches!(self, Self::Ping | Self::Ack | Self::Auth)
    }
}

pub trait StanzaInterceptor: Send + Sync {
    /// Return `true` to allow the stanza, `false` to block it (never overrides protected frames).
    fn on_outgoing(&self, frame_class: FrameClass, opcode: u16) -> bool;
}

type InterceptorList = Vec<(u64, Arc<dyn StanzaInterceptor>)>;

/// Registry holding active interceptors; zero overhead when empty.
#[derive(Clone, Default)]
pub struct InterceptorRegistry {
    list: Arc<Mutex<InterceptorList>>,
    next_id: Arc<AtomicU64>,
}

impl InterceptorRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn register(&self, interceptor: Arc<dyn StanzaInterceptor>) -> u64 {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        self.list.lock().await.push((id, interceptor));
        id
    }

    pub async fn unregister(&self, id: u64) {
        self.list.lock().await.retain(|(wid, _)| *wid != id);
    }

    /// Evaluate all interceptors; protected frames (`ping`, `ack`, `auth`) are ALWAYS allowed.
    pub async fn allow_outgoing(&self, frame_class: FrameClass, opcode: u16) -> bool {
        if frame_class.is_protected() {
            return true;
        }
        let guard = self.list.lock().await;
        if guard.is_empty() {
            return true;
        }
        guard
            .iter()
            .all(|(_, ic)| ic.on_outgoing(frame_class, opcode))
    }
}

// ---------------------------------------------------------------------------
// DX-04 · RetryPolicy, retryable codes, SendWindow & PingReservedRateLimiter
// ---------------------------------------------------------------------------

pub trait RetryPolicy: Send + Sync {
    fn should_retry(&self, attempt: u32, error_code: &str) -> ControlFlow<(), Duration>;
}

#[derive(Debug, Default)]
pub struct NoRetries;

impl RetryPolicy for NoRetries {
    fn should_retry(&self, _attempt: u32, _error_code: &str) -> ControlFlow<(), Duration> {
        ControlFlow::Break(())
    }
}

#[derive(Debug, Clone)]
pub struct AutoSleep {
    pub max_attempts: u32,
    pub base_delay: Duration,
    pub retryable_codes: Vec<String>,
}

impl Default for AutoSleep {
    fn default() -> Self {
        Self {
            max_attempts: 3,
            base_delay: Duration::from_millis(250),
            // Matches `pmb-retry-codes` default from MAX 26.46.0.
            retryable_codes: vec!["io.exception".to_owned()],
        }
    }
}

impl RetryPolicy for AutoSleep {
    fn should_retry(&self, attempt: u32, error_code: &str) -> ControlFlow<(), Duration> {
        if attempt >= self.max_attempts {
            return ControlFlow::Break(());
        }
        let norm = error_code.trim().to_ascii_lowercase();
        if self
            .retryable_codes
            .iter()
            .any(|c| c.eq_ignore_ascii_case(&norm))
        {
            let mult = 1u32.checked_shl(attempt.min(5)).unwrap_or(32);
            ControlFlow::Continue(self.base_delay.saturating_mul(mult))
        } else {
            ControlFlow::Break(())
        }
    }
}

/// Signal emitted by MAX `26.46.0` `SendWindow` (`closed` / `opened` / `overflow`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendWindowSignal {
    Opened,
    Closed,
    Overflow,
}

/// Token-bucket-style limiter reserving capacity exclusively for `PING` frames.
#[derive(Debug)]
pub struct PingReservedRateLimiter {
    max_total: usize,
    reserved_for_ping: usize,
    in_flight: usize,
}

impl PingReservedRateLimiter {
    pub fn new(max_total: usize, reserved_for_ping: usize) -> Self {
        let max_t = max_total.max(1);
        let res = reserved_for_ping.min(max_t.saturating_sub(1).max(1));
        Self {
            max_total: max_t,
            reserved_for_ping: res,
            in_flight: 0,
        }
    }

    pub fn try_acquire(&mut self, is_ping: bool) -> bool {
        let limit = if is_ping {
            self.max_total
        } else {
            self.max_total.saturating_sub(self.reserved_for_ping)
        };
        if self.in_flight >= limit {
            return false;
        }
        self.in_flight += 1;
        true
    }

    pub fn release(&mut self) {
        self.in_flight = self.in_flight.saturating_sub(1);
    }
}

// ---------------------------------------------------------------------------
// DX-05 · Multi-account AccountManager with per-account proxy label
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountSlot {
    pub account_id: i64,
    pub proxy_url: Option<String>,
    pub events_dropped: u64,
}

/// Tracks isolated multi-account sessions and filters stale events after switching (`DX-05`).
#[derive(Debug, Default)]
pub struct AccountManager {
    active_account_id: Option<i64>,
    slots: BTreeMap<i64, AccountSlot>,
}

impl AccountManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_account(&mut self, account_id: i64, proxy_url: Option<String>) {
        self.slots.insert(
            account_id,
            AccountSlot {
                account_id,
                proxy_url,
                events_dropped: 0,
            },
        );
        if self.active_account_id.is_none() {
            self.active_account_id = Some(account_id);
        }
    }

    pub fn switch_active(&mut self, account_id: i64) -> bool {
        if self.slots.contains_key(&account_id) {
            self.active_account_id = Some(account_id);
            true
        } else {
            false
        }
    }

    pub fn active_account(&self) -> Option<i64> {
        self.active_account_id
    }

    pub fn should_deliver_event(&self, event_account_id: i64) -> bool {
        self.active_account_id == Some(event_account_id)
    }

    pub fn record_dropped(&mut self, account_id: i64, count: u64) {
        if let Some(slot) = self.slots.get_mut(&account_id) {
            slot.events_dropped = slot.events_dropped.saturating_add(count);
        }
    }

    pub fn slot(&self, account_id: i64) -> Option<&AccountSlot> {
        self.slots.get(&account_id)
    }
}

// ---------------------------------------------------------------------------
// DX-06 · PII-free telemetry counters (atomic, zero external deps)
// ---------------------------------------------------------------------------

/// PII-free operational metrics snapshot (`DX-06`). Never stores phones, texts, or tokens.
#[derive(Debug, Default)]
pub struct SdkTelemetry {
    pub rpc_requests: AtomicU64,
    pub rpc_errors: AtomicU64,
    pub reconnects: AtomicU64,
    pub broadcast_lag: AtomicU64,
    pub outbox_depth: AtomicU64,
    pub events_dropped: AtomicU64,
    pub send_window_overflow: AtomicU64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TelemetrySnapshot {
    pub rpc_requests: u64,
    pub rpc_errors: u64,
    pub reconnects: u64,
    pub broadcast_lag: u64,
    pub outbox_depth: u64,
    pub events_dropped: u64,
    pub send_window_overflow: u64,
}

impl SdkTelemetry {
    pub fn snapshot(&self) -> TelemetrySnapshot {
        TelemetrySnapshot {
            rpc_requests: self.rpc_requests.load(Ordering::Relaxed),
            rpc_errors: self.rpc_errors.load(Ordering::Relaxed),
            reconnects: self.reconnects.load(Ordering::Relaxed),
            broadcast_lag: self.broadcast_lag.load(Ordering::Relaxed),
            outbox_depth: self.outbox_depth.load(Ordering::Relaxed),
            events_dropped: self.events_dropped.load(Ordering::Relaxed),
            send_window_overflow: self.send_window_overflow.load(Ordering::Relaxed),
        }
    }
}

// ---------------------------------------------------------------------------
// 0.70.0 · SyncService lifecycle, per-section readiness & coalescing (SYNC-01..05)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncState {
    RestoringLocal,
    Connecting,
    Syncing,
    Ready,
    Paused,
    PartialFailure,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SyncSection {
    Contacts,
    Folders,
    Chats,
    Subscriptions,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SectionReadiness {
    Pending,
    Syncing,
    Ready,
    Failed(String),
}

/// Coordinates local restore, ordered sync sections, open-chat priority & coalesced waiters.
#[derive(Debug)]
pub struct SyncService {
    account_id: i64,
    epoch: u64,
    state: SyncState,
    local_ready: bool,
    priority_chat_id: Option<i64>,
    sections: std::collections::BTreeMap<SyncSection, SectionReadiness>,
    active_sync_token: Option<u64>,
    waiters: usize,
}

impl SyncService {
    pub fn new(account_id: i64) -> Self {
        let mut sections = std::collections::BTreeMap::new();
        for s in [
            SyncSection::Contacts,
            SyncSection::Folders,
            SyncSection::Chats,
            SyncSection::Subscriptions,
        ] {
            sections.insert(s, SectionReadiness::Pending);
        }
        Self {
            account_id,
            epoch: 1,
            state: SyncState::RestoringLocal,
            local_ready: false,
            priority_chat_id: None,
            sections,
            active_sync_token: None,
            waiters: 0,
        }
    }

    pub fn account_id(&self) -> i64 {
        self.account_id
    }

    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    pub fn state(&self) -> SyncState {
        self.state
    }

    pub fn local_history_ready(&self) -> bool {
        self.local_ready
    }

    pub fn priority_chat(&self) -> Option<i64> {
        self.priority_chat_id
    }

    pub fn set_active_chat(&mut self, chat_id: Option<i64>) {
        self.priority_chat_id = chat_id;
    }

    pub fn in_flight_waiters(&self) -> usize {
        self.waiters
    }

    pub fn mark_local_restored(&mut self, ready: bool) {
        self.local_ready = ready;
        if ready && self.state == SyncState::RestoringLocal {
            self.state = SyncState::Connecting;
        }
    }

    pub fn pause(&mut self) {
        self.state = SyncState::Paused;
    }

    pub fn resume(&mut self) {
        if self.state == SyncState::Paused {
            self.recompute_state();
        }
    }

    /// Coalesce concurrent sync requests into a single token (`SYNC-04`).
    pub fn request_sync(&mut self, account_id: i64) -> u64 {
        if account_id != self.account_id {
            self.switch_account(account_id);
        }
        let token = *self.active_sync_token.get_or_insert(self.epoch);
        self.waiters = self.waiters.saturating_add(1);
        if self.state == SyncState::Connecting {
            self.state = SyncState::Syncing;
        }
        token
    }

    pub fn cancel_waiter(&mut self) {
        self.waiters = self.waiters.saturating_sub(1);
        if self.waiters == 0 {
            self.active_sync_token = None;
        }
    }

    pub fn update_section(&mut self, section: SyncSection, status: SectionReadiness) {
        self.sections.insert(section, status);
        self.recompute_state();
    }

    pub fn section_status(&self, section: SyncSection) -> &SectionReadiness {
        self.sections
            .get(&section)
            .unwrap_or(&SectionReadiness::Pending)
    }

    pub fn switch_account(&mut self, new_account_id: i64) {
        self.account_id = new_account_id;
        self.epoch = self.epoch.saturating_add(1);
        self.state = SyncState::RestoringLocal;
        self.local_ready = false;
        self.priority_chat_id = None;
        self.active_sync_token = None;
        self.waiters = 0;
        for v in self.sections.values_mut() {
            *v = SectionReadiness::Pending;
        }
    }

    fn recompute_state(&mut self) {
        if self
            .sections
            .values()
            .any(|s| matches!(s, SectionReadiness::Failed(_)))
        {
            self.state = SyncState::PartialFailure;
        } else if self
            .sections
            .values()
            .all(|s| matches!(s, SectionReadiness::Ready))
        {
            self.state = SyncState::Ready;
            self.active_sync_token = None;
        } else if self.local_ready {
            self.state = SyncState::Syncing;
        }
    }
}

// ---------------------------------------------------------------------------
// 0.73.0 · Observable chat list with stable order & filters (LIST-01..05)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatListFilter {
    All,
    Archived,
    Folder(i64),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatListRow {
    pub chat_id: i64,
    pub pinned: bool,
    pub archived: bool,
    pub folder_id: Option<i64>,
    pub last_message_time_ms: i64,
    pub preview_text: String,
    pub draft_text: Option<String>,
    pub unread_count: i32,
    pub has_pending_send: bool,
}

impl ChatListRow {
    pub fn effective_preview(&self) -> &str {
        self.draft_text
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or(&self.preview_text)
    }
}

/// Deterministic revisioned chat list matching full-query ordering (`LIST-01..05`).
#[derive(Debug, Default)]
pub struct ObservableChatList {
    revision: u64,
    rows: std::collections::BTreeMap<i64, ChatListRow>,
}

impl ObservableChatList {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn upsert(&mut self, row: ChatListRow) -> u64 {
        self.rows.insert(row.chat_id, row);
        self.revision = self.revision.saturating_add(1);
        self.revision
    }

    pub fn remove(&mut self, chat_id: i64) -> Option<u64> {
        self.rows.remove(&chat_id)?;
        self.revision = self.revision.saturating_add(1);
        Some(self.revision)
    }

    pub fn snapshot(&self, filter: ChatListFilter) -> Vec<&ChatListRow> {
        let mut out: Vec<&ChatListRow> = self
            .rows
            .values()
            .filter(|r| match filter {
                ChatListFilter::All => !r.archived,
                ChatListFilter::Archived => r.archived,
                ChatListFilter::Folder(fid) => r.folder_id == Some(fid) && !r.archived,
            })
            .collect();
        out.sort_by(|a, b| {
            b.pinned
                .cmp(&a.pinned)
                .then_with(|| b.last_message_time_ms.cmp(&a.last_message_time_ms))
                .then_with(|| a.chat_id.cmp(&b.chat_id))
        });
        out
    }
}

// ---------------------------------------------------------------------------
// 0.78.0 · ClientLifecycleCoordinator (BG-01..05)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub enum WorkPriority {
    ActiveDialog,
    BackgroundSync,
    ConstrainedNetwork,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum LifecycleState {
    Active,
    Suspended,
    Resuming,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SuspendReport {
    pub started_at_ms: i64,
    pub deadline_ms: i64,
    pub deadline_exceeded: bool,
    pub pending_tasks: Vec<String>,
    pub active_call_preserved: bool,
    pub prefetches_paused: usize,
    pub checkpoints_saved: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ResumeOutcome {
    pub reason: String,
    pub coalesced_signals: usize,
    pub sync_cycle_started: bool,
    pub priority: WorkPriority,
}

#[derive(Debug)]
pub struct ClientLifecycleCoordinator {
    state: LifecycleState,
    active_call: bool,
    constrained_network: bool,
    pending_tasks: Vec<String>,
    prefetches_active: usize,
    checkpoints_saved: usize,
    pending_resume_signals: usize,
    sync_cycles: u64,
}

impl Default for ClientLifecycleCoordinator {
    fn default() -> Self {
        Self::new()
    }
}

impl ClientLifecycleCoordinator {
    pub fn new() -> Self {
        Self {
            state: LifecycleState::Active,
            active_call: false,
            constrained_network: false,
            pending_tasks: Vec::new(),
            prefetches_active: 0,
            checkpoints_saved: 0,
            pending_resume_signals: 0,
            sync_cycles: 0,
        }
    }

    pub fn state(&self) -> LifecycleState {
        self.state
    }

    pub fn sync_cycles(&self) -> u64 {
        self.sync_cycles
    }

    pub fn set_active_call(&mut self, active: bool) {
        self.active_call = active;
    }

    pub fn set_constrained_network(&mut self, constrained: bool) {
        self.constrained_network = constrained;
    }

    pub fn register_task(&mut self, task: impl Into<String>) {
        self.pending_tasks.push(task.into());
    }

    pub fn set_prefetches_active(&mut self, count: usize) {
        self.prefetches_active = count;
    }

    pub fn current_priority(&self) -> WorkPriority {
        if self.constrained_network {
            WorkPriority::ConstrainedNetwork
        } else if self.active_call || self.state == LifecycleState::Active {
            WorkPriority::ActiveDialog
        } else {
            WorkPriority::BackgroundSync
        }
    }

    pub fn suspend(&mut self, deadline_ms: i64, now_ms: i64) -> SuspendReport {
        self.state = LifecycleState::Suspended;
        let prefetches_paused = self.prefetches_active;
        self.prefetches_active = 0;
        let deadline_exceeded = now_ms > deadline_ms;
        if !deadline_exceeded {
            self.checkpoints_saved = self.checkpoints_saved.saturating_add(1);
        }
        SuspendReport {
            started_at_ms: now_ms,
            deadline_ms,
            deadline_exceeded,
            pending_tasks: self.pending_tasks.clone(),
            active_call_preserved: self.active_call,
            prefetches_paused,
            checkpoints_saved: self.checkpoints_saved,
        }
    }

    pub fn enqueue_resume_signal(&mut self) {
        self.pending_resume_signals = self.pending_resume_signals.saturating_add(1);
    }

    pub fn resume(
        &mut self,
        reason: impl Into<String>,
        _now_ms: i64,
        _sync: &mut SyncService,
    ) -> ResumeOutcome {
        let reason = reason.into();
        let coalesced_signals = self.pending_resume_signals.max(1);
        self.pending_resume_signals = 0;
        let sync_cycle_started = self.state != LifecycleState::Active;
        if sync_cycle_started {
            self.sync_cycles = self.sync_cycles.saturating_add(1);
        }
        self.state = LifecycleState::Active;
        ResumeOutcome {
            reason,
            coalesced_signals,
            sync_cycle_started,
            priority: self.current_priority(),
        }
    }
}

// ---------------------------------------------------------------------------
// 0.80.0 · Router, RouteTarget, RouteOutcome (ROUTE-01..05)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub enum RouteTarget {
    Command,
    Message,
    Comment,
    Reaction,
    Button,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum RouteOutcome {
    Handled,
    Continue,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum RouteSource {
    Update,
    EventJournal { seq: u64 },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RouteEvent {
    pub account_id: i64,
    pub target: RouteTarget,
    pub kind: String,
    pub source: RouteSource,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RouterShutdownReport {
    pub accepted_stopped: bool,
    pub drained_in_flight: usize,
    pub remaining_in_flight: usize,
}

type RouteHandlerFn = std::sync::Arc<dyn Fn(&RouteEvent) -> RouteOutcome + Send + Sync>;

struct RouteEntry {
    name: String,
    target: RouteTarget,
    priority: i32,
    handler: RouteHandlerFn,
}

#[derive(Default)]
pub struct Router {
    routes: Vec<RouteEntry>,
    accepting: bool,
    in_flight: usize,
}

impl std::fmt::Debug for Router {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Router")
            .field("routes", &self.routes.len())
            .field("accepting", &self.accepting)
            .field("in_flight", &self.in_flight)
            .finish()
    }
}

impl Router {
    pub fn new() -> Self {
        Self {
            routes: Vec::new(),
            accepting: false,
            in_flight: 0,
        }
    }

    pub fn register<F>(
        &mut self,
        name: impl Into<String>,
        target: RouteTarget,
        priority: i32,
        handler: F,
    ) where
        F: Fn(&RouteEvent) -> RouteOutcome + Send + Sync + 'static,
    {
        self.routes.push(RouteEntry {
            name: name.into(),
            target,
            priority,
            handler: std::sync::Arc::new(handler),
        });
        self.routes.sort_by_key(|r| (r.priority, r.name.clone()));
    }

    pub fn include_router(&mut self, child: Router) {
        self.routes.extend(child.routes);
        self.routes.sort_by_key(|r| (r.priority, r.name.clone()));
    }

    pub fn start(&mut self) {
        self.accepting = true;
    }

    pub fn stop_accepting(&mut self) {
        self.accepting = false;
    }

    pub fn drain_in_flight(&mut self) -> RouterShutdownReport {
        let drained = self.in_flight;
        self.in_flight = 0;
        RouterShutdownReport {
            accepted_stopped: !self.accepting,
            drained_in_flight: drained,
            remaining_in_flight: 0,
        }
    }

    pub fn dispatch(&mut self, event: &RouteEvent) -> RouteOutcome {
        if !self.accepting {
            return RouteOutcome::Continue;
        }
        self.in_flight = self.in_flight.saturating_add(1);
        let mut outcome = RouteOutcome::Continue;
        for entry in &self.routes {
            if entry.target == event.target {
                outcome = (entry.handler)(event);
                if outcome == RouteOutcome::Handled {
                    break;
                }
            }
        }
        self.in_flight = self.in_flight.saturating_sub(1);
        outcome
    }

    pub fn dispatch_update(
        &mut self,
        account_id: i64,
        target: RouteTarget,
        kind: impl Into<String>,
    ) -> RouteOutcome {
        let ev = RouteEvent {
            account_id,
            target,
            kind: kind.into(),
            source: RouteSource::Update,
        };
        self.dispatch(&ev)
    }

    pub fn dispatch_journal_entry(
        &mut self,
        account_id: i64,
        seq: u64,
        target: RouteTarget,
        kind: impl Into<String>,
    ) -> RouteOutcome {
        let ev = RouteEvent {
            account_id,
            target,
            kind: kind.into(),
            source: RouteSource::EventJournal { seq },
        };
        self.dispatch(&ev)
    }
}

// ---------------------------------------------------------------------------
// 0.82.0 · DispatchContext, MiddlewareChain & PerKeyConcurrencyLimiter (CTX-01..05)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ChainAckDisposition {
    Ack,
    Retry,
    Reject,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct DispatchMetrics {
    pub total: u64,
    pub acked: u64,
    pub retried: u64,
    pub rejected: u64,
    pub short_circuited: u64,
}

pub struct DispatchContext {
    pub account_id: i64,
    pub key: String,
    pub event_kind: String,
    pub cancelled: bool,
    pub state: std::collections::BTreeMap<String, String>,
    acknowledged: bool,
    pub disposition: Option<ChainAckDisposition>,
}

impl std::fmt::Debug for DispatchContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DispatchContext")
            .field("account_id", &self.account_id)
            .field("key", &self.key)
            .field("event_kind", &self.event_kind)
            .field("cancelled", &self.cancelled)
            .field("state_keys", &self.state.keys().collect::<Vec<_>>())
            .field("acknowledged", &self.acknowledged)
            .field("disposition", &self.disposition)
            .finish()
    }
}

impl DispatchContext {
    pub fn new(account_id: i64, key: impl Into<String>, event_kind: impl Into<String>) -> Self {
        Self {
            account_id,
            key: key.into(),
            event_kind: event_kind.into(),
            cancelled: false,
            state: std::collections::BTreeMap::new(),
            acknowledged: false,
            disposition: None,
        }
    }

    pub fn set_disposition(&mut self, disposition: ChainAckDisposition) -> bool {
        if self.acknowledged {
            return false;
        }
        self.acknowledged = true;
        self.disposition = Some(disposition);
        true
    }

    pub fn is_acknowledged(&self) -> bool {
        self.acknowledged
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MiddlewareStep {
    Continue,
    ShortCircuit(ChainAckDisposition),
}

type MiddlewareFn = std::sync::Arc<dyn Fn(&mut DispatchContext) -> MiddlewareStep + Send + Sync>;

#[derive(Default)]
pub struct MiddlewareChain {
    before: Vec<MiddlewareFn>,
    after: Vec<MiddlewareFn>,
    pub metrics: DispatchMetrics,
}

impl std::fmt::Debug for MiddlewareChain {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MiddlewareChain")
            .field("before", &self.before.len())
            .field("after", &self.after.len())
            .field("metrics", &self.metrics)
            .finish()
    }
}

impl MiddlewareChain {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_before<F>(&mut self, f: F)
    where
        F: Fn(&mut DispatchContext) -> MiddlewareStep + Send + Sync + 'static,
    {
        self.before.push(std::sync::Arc::new(f));
    }

    pub fn add_after<F>(&mut self, f: F)
    where
        F: Fn(&mut DispatchContext) -> MiddlewareStep + Send + Sync + 'static,
    {
        self.after.push(std::sync::Arc::new(f));
    }

    pub fn execute<F>(&mut self, ctx: &mut DispatchContext, handler: F) -> ChainAckDisposition
    where
        F: FnOnce(&mut DispatchContext) -> ChainAckDisposition,
    {
        self.metrics.total = self.metrics.total.saturating_add(1);
        for mw in &self.before {
            if let MiddlewareStep::ShortCircuit(d) = mw(ctx) {
                self.metrics.short_circuited = self.metrics.short_circuited.saturating_add(1);
                ctx.set_disposition(d);
                self.record_disposition(d);
                return d;
            }
        }
        let d = handler(ctx);
        ctx.set_disposition(d);
        for mw in self.after.iter().rev() {
            if let MiddlewareStep::ShortCircuit(_) = mw(ctx) {
                break;
            }
        }
        let final_d = ctx.disposition.unwrap_or(d);
        self.record_disposition(final_d);
        final_d
    }

    fn record_disposition(&mut self, d: ChainAckDisposition) {
        match d {
            ChainAckDisposition::Ack => self.metrics.acked = self.metrics.acked.saturating_add(1),
            ChainAckDisposition::Retry => {
                self.metrics.retried = self.metrics.retried.saturating_add(1)
            }
            ChainAckDisposition::Reject => {
                self.metrics.rejected = self.metrics.rejected.saturating_add(1)
            }
        }
    }
}

#[derive(Debug)]
pub struct PerKeyConcurrencyLimiter {
    max_per_key: usize,
    active: std::collections::BTreeMap<String, usize>,
}

impl PerKeyConcurrencyLimiter {
    pub fn new(max_per_key: usize) -> Self {
        Self {
            max_per_key: max_per_key.max(1),
            active: std::collections::BTreeMap::new(),
        }
    }

    pub fn try_acquire(&mut self, key: &str) -> bool {
        let count = self.active.entry(key.to_owned()).or_insert(0);
        if *count >= self.max_per_key {
            return false;
        }
        *count += 1;
        true
    }

    pub fn release(&mut self, key: &str) {
        if let Some(count) = self.active.get_mut(key) {
            if *count <= 1 {
                self.active.remove(key);
            } else {
                *count -= 1;
            }
        }
    }

    pub fn active_for(&self, key: &str) -> usize {
        self.active.get(key).copied().unwrap_or(0)
    }
}

// ---------------------------------------------------------------------------
// 0.91.0 · AccountGroup, FairBudgetScheduler & Coordinator (GROUP-01..05)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum AccountMemberStatus {
    Active,
    Paused,
    RateLimitedUntil(i64),
    AuthFailed,
    Removed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GroupSnapshot {
    pub group_id: String,
    pub revision: u64,
    pub account_ids: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum GroupAccountOutcome {
    Succeeded,
    SkippedPaused,
    SkippedRateLimited,
    SkippedRemoved,
    Failed { reason: String },
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GroupOperationReport {
    pub operation: String,
    pub snapshot_revision: u64,
    pub outcomes: BTreeMap<i64, GroupAccountOutcome>,
}

#[derive(Debug, Clone, Default)]
pub struct AccountGroup {
    group_id: String,
    revision: u64,
    members: BTreeMap<i64, AccountMemberStatus>,
}

impl AccountGroup {
    pub fn new(group_id: impl Into<String>) -> Self {
        Self {
            group_id: group_id.into(),
            revision: 0,
            members: BTreeMap::new(),
        }
    }

    pub fn add_member(&mut self, account_id: i64) {
        self.members
            .insert(account_id, AccountMemberStatus::Active);
        self.revision = self.revision.saturating_add(1);
    }

    pub fn remove_member(&mut self, account_id: i64) -> bool {
        if self.members.remove(&account_id).is_some() {
            self.revision = self.revision.saturating_add(1);
            return true;
        }
        false
    }

    pub fn set_status(&mut self, account_id: i64, status: AccountMemberStatus) {
        if let Some(entry) = self.members.get_mut(&account_id) {
            *entry = status;
            self.revision = self.revision.saturating_add(1);
        }
    }

    pub fn status(&self, account_id: i64) -> Option<AccountMemberStatus> {
        self.members.get(&account_id).copied()
    }

    pub fn snapshot(&self) -> GroupSnapshot {
        GroupSnapshot {
            group_id: self.group_id.clone(),
            revision: self.revision,
            account_ids: self.members.keys().copied().collect(),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct FairBudgetScheduler {
    cursor: usize,
}

impl FairBudgetScheduler {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn next_batch(
        &mut self,
        group: &AccountGroup,
        snapshot: &GroupSnapshot,
        budget: usize,
        now_ms: i64,
    ) -> Vec<i64> {
        let len = snapshot.account_ids.len();
        if len == 0 || budget == 0 {
            return Vec::new();
        }
        let mut selected = Vec::new();
        let mut checked = 0usize;
        while checked < len && selected.len() < budget {
            let idx = (self.cursor + checked) % len;
            let account_id = snapshot.account_ids[idx];
            let eligible = match group.status(account_id) {
                Some(AccountMemberStatus::Active) => true,
                Some(AccountMemberStatus::RateLimitedUntil(until)) => now_ms >= until,
                _ => false,
            };
            if eligible {
                selected.push(account_id);
            }
            checked += 1;
        }
        self.cursor = (self.cursor + checked) % len;
        selected
    }
}

#[derive(Debug, Default)]
pub struct AccountGroupCoordinator {
    cancelled_accounts: HashSet<i64>,
}

impl AccountGroupCoordinator {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel_member(&mut self, account_id: i64) {
        self.cancelled_accounts.insert(account_id);
    }

    pub fn run_over_snapshot<F>(
        &mut self,
        operation: impl Into<String>,
        group: &AccountGroup,
        snapshot: &GroupSnapshot,
        now_ms: i64,
        mut op: F,
    ) -> GroupOperationReport
    where
        F: FnMut(i64) -> Result<(), String>,
    {
        let mut outcomes = BTreeMap::new();
        for &account_id in &snapshot.account_ids {
            if self.cancelled_accounts.remove(&account_id) {
                outcomes.insert(account_id, GroupAccountOutcome::Cancelled);
                continue;
            }
            let outcome = match group.status(account_id) {
                None | Some(AccountMemberStatus::Removed) => GroupAccountOutcome::SkippedRemoved,
                Some(AccountMemberStatus::Paused) => GroupAccountOutcome::SkippedPaused,
                Some(AccountMemberStatus::RateLimitedUntil(until)) if now_ms < until => {
                    GroupAccountOutcome::SkippedRateLimited
                }
                Some(AccountMemberStatus::AuthFailed) => GroupAccountOutcome::Failed {
                    reason: "auth_failed".to_owned(),
                },
                Some(AccountMemberStatus::Active)
                | Some(AccountMemberStatus::RateLimitedUntil(_)) => match op(account_id) {
                    Ok(()) => GroupAccountOutcome::Succeeded,
                    Err(reason) => GroupAccountOutcome::Failed { reason },
                },
            };
            outcomes.insert(account_id, outcome);
        }
        GroupOperationReport {
            operation: operation.into(),
            snapshot_revision: snapshot.revision,
            outcomes,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct BlockAll;
    impl StanzaInterceptor for BlockAll {
        fn on_outgoing(&self, _frame_class: FrameClass, _opcode: u16) -> bool {
            false
        }
    }

    #[test]
    fn iter_buffer_stops_on_repeat_and_reactions_page_clamps() {
        assert_eq!(clamp_reactions_first_page_size(None), 15);
        assert_eq!(clamp_reactions_first_page_size(Some(0)), 15);
        assert_eq!(clamp_reactions_first_page_size(Some(500)), 15);
        assert_eq!(clamp_reactions_first_page_size(Some(42)), 42);

        let mut buf = IterBuffer::new();
        buf.push_page(vec![1, 2], Some(10), Some("c10".to_owned()));
        assert!(!buf.is_exhausted());
        buf.push_page(vec![3], Some(10), Some("c10".to_owned())); // repeat stops loop
        assert_eq!(buf.pop_next(), Some(1));
        assert_eq!(buf.pop_next(), Some(2));
        assert_eq!(buf.pop_next(), Some(3));
        assert!(buf.is_exhausted());
    }

    #[tokio::test]
    async fn standby_cleans_up_on_timeout_and_interceptor_protects_critical_frames() {
        let sb: Standby<i32> = Standby::new();
        let res = sb.wait_for(Duration::from_millis(15), |&x| x == 42).await;
        assert_eq!(res, None);
        assert_eq!(sb.pending_count().await, 0);

        let sb2 = Arc::new(Standby::new());
        let sb_bg = Arc::clone(&sb2);
        let waiter =
            tokio::spawn(async move { sb_bg.wait_for(Duration::from_secs(2), |&x| x == 7).await });
        tokio::time::sleep(Duration::from_millis(10)).await;
        sb2.process(&3).await;
        sb2.process(&7).await;
        assert_eq!(waiter.await.unwrap(), Some(7));

        let reg = InterceptorRegistry::new();
        let id = reg.register(Arc::new(BlockAll)).await;
        assert!(reg.allow_outgoing(FrameClass::Ping, 1).await);
        assert!(reg.allow_outgoing(FrameClass::Ack, 2).await);
        assert!(!reg.allow_outgoing(FrameClass::Regular, 64).await);
        reg.unregister(id).await;
        assert!(reg.allow_outgoing(FrameClass::Regular, 64).await);
    }

    #[test]
    fn retry_policy_rate_limiter_account_manager_and_telemetry() {
        let policy = AutoSleep::default();
        assert!(matches!(
            policy.should_retry(0, "io.exception"),
            ControlFlow::Continue(_)
        ));
        assert!(matches!(
            policy.should_retry(0, "chat.denied"),
            ControlFlow::Break(())
        ));

        let mut lim = PingReservedRateLimiter::new(3, 1);
        assert!(lim.try_acquire(false));
        assert!(lim.try_acquire(false));
        assert!(!lim.try_acquire(false)); // reserved slot kept for PING!
        assert!(lim.try_acquire(true));
        lim.release();

        let mut mgr = AccountManager::new();
        mgr.add_account(1, Some("socks5://127.0.0.1:1080".to_owned()));
        mgr.add_account(2, None);
        assert!(mgr.should_deliver_event(1));
        assert!(!mgr.should_deliver_event(2));
        mgr.switch_active(2);
        assert!(!mgr.should_deliver_event(1));
        mgr.record_dropped(2, 4);
        assert_eq!(mgr.slot(2).unwrap().events_dropped, 4);

        let tel = SdkTelemetry::default();
        tel.send_window_overflow.fetch_add(2, Ordering::Relaxed);
        assert_eq!(tel.snapshot().send_window_overflow, 2);
    }

    #[test]
    fn sync_01_05_tracks_sections_priority_chat_coalescing_and_account_switch() {
        let mut svc = SyncService::new(1);
        assert_eq!(svc.state(), SyncState::RestoringLocal);
        svc.mark_local_restored(true);
        assert_eq!(svc.state(), SyncState::Connecting);
        svc.set_active_chat(Some(77));
        assert_eq!(svc.priority_chat(), Some(77));

        // Coalesce concurrent sync requests per account.
        let r1 = svc.request_sync(1);
        let r2 = svc.request_sync(1);
        assert_eq!(r1, r2);
        assert_eq!(svc.in_flight_waiters(), 2);
        svc.cancel_waiter();
        assert_eq!(svc.in_flight_waiters(), 1);

        // Partial failure in Contacts stays visible without blocking Chats readiness.
        svc.update_section(SyncSection::Chats, SectionReadiness::Ready);
        svc.update_section(
            SyncSection::Contacts,
            SectionReadiness::Failed("timeout".into()),
        );
        assert_eq!(svc.state(), SyncState::PartialFailure);
        assert_eq!(
            svc.section_status(SyncSection::Chats),
            &SectionReadiness::Ready
        );

        // Switching account discards stale in-flight state.
        svc.switch_account(2);
        assert_eq!(svc.account_id(), 2);
        assert_eq!(svc.in_flight_waiters(), 0);
        assert_eq!(svc.state(), SyncState::RestoringLocal);
    }

    #[test]
    fn list_01_05_stable_ordering_pins_folders_and_preview_priority() {
        let mut list = ObservableChatList::new();
        list.upsert(ChatListRow {
            chat_id: 2,
            pinned: false,
            archived: false,
            folder_id: Some(1),
            last_message_time_ms: 100,
            preview_text: "old".into(),
            draft_text: None,
            unread_count: 1,
            has_pending_send: false,
        });
        list.upsert(ChatListRow {
            chat_id: 1,
            pinned: false,
            archived: false,
            folder_id: Some(1),
            last_message_time_ms: 100,
            preview_text: "tie".into(),
            draft_text: Some("draft!".into()),
            unread_count: 0,
            has_pending_send: false,
        });
        list.upsert(ChatListRow {
            chat_id: 3,
            pinned: true,
            archived: false,
            folder_id: Some(2),
            last_message_time_ms: 50,
            preview_text: "pinned".into(),
            draft_text: None,
            unread_count: 0,
            has_pending_send: true,
        });
        let all = list.snapshot(ChatListFilter::All);
        assert_eq!(
            all.iter().map(|r| r.chat_id).collect::<Vec<_>>(),
            vec![3, 1, 2]
        );
        assert_eq!(all[1].effective_preview(), "draft!");
        let f1 = list.snapshot(ChatListFilter::Folder(1));
        assert_eq!(f1.len(), 2);
        assert_eq!(list.revision(), 3);
    }

    #[test]
    fn bg_01_05_suspend_deadline_active_call_and_coalesced_resume() {
        let mut coord = ClientLifecycleCoordinator::new();
        let mut sync = SyncService::new(1);
        coord.set_active_call(true);
        coord.set_prefetches_active(4);
        coord.register_task("media-upload-1");

        let report = coord.suspend(1_000, 1_500);
        assert!(report.deadline_exceeded);
        assert!(report.active_call_preserved);
        assert_eq!(report.prefetches_paused, 4);
        assert_eq!(report.pending_tasks, vec!["media-upload-1"]);

        for _ in 0..10 {
            coord.enqueue_resume_signal();
        }
        let outcome = coord.resume("network_changed", 2_000, &mut sync);
        assert_eq!(outcome.coalesced_signals, 10);
        assert!(outcome.sync_cycle_started);
        assert_eq!(coord.sync_cycles(), 1);
        assert_eq!(coord.state(), LifecycleState::Active);
    }

    #[test]
    fn route_01_05_priority_continue_handled_and_unified_sources() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let log = std::sync::Arc::new(AtomicUsize::new(0));
        let log1 = log.clone();
        let log2 = log.clone();

        let mut child = Router::new();
        child.register("second", RouteTarget::Message, 20, move |_| {
            log2.fetch_add(10, Ordering::SeqCst);
            RouteOutcome::Handled
        });

        let mut router = Router::new();
        router.register("first", RouteTarget::Message, 10, move |_| {
            log1.fetch_add(1, Ordering::SeqCst);
            RouteOutcome::Continue
        });
        router.include_router(child);
        router.start();

        assert_eq!(
            router.dispatch_update(1, RouteTarget::Message, "NewMessage"),
            RouteOutcome::Handled
        );
        assert_eq!(log.load(Ordering::SeqCst), 11);

        assert_eq!(
            router.dispatch_journal_entry(1, 42, RouteTarget::Message, "NewMessage"),
            RouteOutcome::Handled
        );
        assert_eq!(log.load(Ordering::SeqCst), 22);

        // Unhandled target returns Continue.
        assert_eq!(
            router.dispatch_update(1, RouteTarget::Reaction, "ReactionsChanged"),
            RouteOutcome::Continue
        );

        router.stop_accepting();
        let report = router.drain_in_flight();
        assert!(report.accepted_stopped);
        assert_eq!(report.remaining_in_flight, 0);
    }

    #[test]
    fn ctx_01_05_middleware_short_circuit_double_ack_and_per_key_limiter() {
        let mut chain = MiddlewareChain::new();
        chain.add_before(|ctx| {
            if ctx.event_kind == "Unauthorized" {
                MiddlewareStep::ShortCircuit(ChainAckDisposition::Reject)
            } else {
                ctx.state.insert("trace".into(), "ok".into());
                MiddlewareStep::Continue
            }
        });

        let mut c1 = DispatchContext::new(1, "chat:10", "NewMessage");
        let d1 = chain.execute(&mut c1, |ctx| {
            assert_eq!(ctx.state.get("trace").map(String::as_str), Some("ok"));
            ChainAckDisposition::Ack
        });
        assert_eq!(d1, ChainAckDisposition::Ack);
        assert!(!c1.set_disposition(ChainAckDisposition::Retry));

        let mut c2 = DispatchContext::new(1, "chat:10", "Unauthorized");
        let d2 = chain.execute(&mut c2, |_| ChainAckDisposition::Ack);
        assert_eq!(d2, ChainAckDisposition::Reject);
        assert_eq!(chain.metrics.short_circuited, 1);

        let mut limiter = PerKeyConcurrencyLimiter::new(1);
        assert!(limiter.try_acquire("chat:1"));
        assert!(!limiter.try_acquire("chat:1"));
        assert!(limiter.try_acquire("chat:2"));
        limiter.release("chat:1");
        assert!(limiter.try_acquire("chat:1"));
    }

    #[test]
    fn group_01_05_snapshot_fair_budget_partial_auth_failure_and_removal() {
        let mut group = AccountGroup::new("team");
        group.add_member(1);
        group.add_member(2);
        group.add_member(3);
        group.add_member(4);
        group.set_status(2, AccountMemberStatus::Paused);
        group.set_status(3, AccountMemberStatus::AuthFailed);
        let snap = group.snapshot();
        // Remove member 4 after snapshot creation.
        assert!(group.remove_member(4));

        let mut sched = FairBudgetScheduler::new();
        assert_eq!(sched.next_batch(&group, &snap, 2, 1_000), vec![1]);

        let mut coord = AccountGroupCoordinator::new();
        let report = coord.run_over_snapshot("sync", &group, &snap, 1_000, |_| Ok(()));
        assert_eq!(report.outcomes[&1], GroupAccountOutcome::Succeeded);
        assert_eq!(report.outcomes[&2], GroupAccountOutcome::SkippedPaused);
        assert!(matches!(
            report.outcomes[&3],
            GroupAccountOutcome::Failed { .. }
        ));
        assert_eq!(report.outcomes[&4], GroupAccountOutcome::SkippedRemoved);
    }
}
