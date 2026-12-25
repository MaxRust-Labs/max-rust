//! Thread-scoped comment actions with optimistic mutation rollback and
//! push-vs-response reorder protection (`0.50.0`: `CMT-01..CMT-05`).

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

/// Globally unique key scoping every comment mutation to `(account_id, chat_id, post_id, comment_id)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct CommentKey {
    pub account_id: i64,
    pub chat_id: i64,
    pub post_id: i64,
    pub comment_id: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommentRecord {
    pub key: CommentKey,
    pub text: String,
    pub attachments: Vec<String>,
    pub reactions: BTreeSet<String>,
    pub revision: u64,
    pub deleted: bool,
}

/// Typed outcome for comment mutations (`CMT-02`, `CMT-03`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommentMutationResult {
    Applied,
    PermissionDenied { reason: String },
    NotFound,
    ThreadMismatch,
    StaleIgnored,
}

#[derive(Debug, Clone)]
struct PendingRollback {
    previous: CommentRecord,
}

/// Locally scoped key identifying a comment thread `(account_id, chat_id, post_id)` (`THREAD-01`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ThreadKey {
    pub account_id: i64,
    pub chat_id: i64,
    pub post_id: i64,
}

impl From<CommentKey> for ThreadKey {
    fn from(k: CommentKey) -> Self {
        Self {
            account_id: k.account_id,
            chat_id: k.chat_id,
            post_id: k.post_id,
        }
    }
}

/// Inclusive history range `[from_id, to_id]` stored per post (`THREAD-01`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadHistoryRange {
    pub from_id: i64,
    pub to_id: i64,
}

/// Persisted per-post thread metadata (`THREAD-01`, `THREAD-03`, `THREAD-04`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ThreadState {
    pub read_position: i64,
    pub history_ranges: Vec<ThreadHistoryRange>,
    pub expected_total_count: Option<usize>,
    pub post_deleted: bool,
    pub access_revoked: bool,
}

impl ThreadState {
    pub fn is_blocked(&self) -> bool {
        self.post_deleted || self.access_revoked
    }
}

/// Result of reconciling persisted thread counts against available local history (`THREAD-03`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThreadReconciliation {
    pub stored_count: usize,
    pub expected_count: Option<usize>,
    pub incomplete: bool,
}

/// Portable serializable snapshot keeping SQLite schema v7 untouched (`THREAD-01`, `THREAD-05`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ThreadPersistenceSnapshot {
    pub comments: Vec<CommentRecord>,
    pub threads: Vec<(ThreadKey, ThreadState)>,
}

/// Local comment-thread state store ensuring edits, reactions, and deletes only touch
/// the exact comment inside its owning `(account_id, chat_id, post_id)` thread (`CMT-01..CMT-05`),
/// with per-post history/read state, ref-counted observers, reconciliation, and tombstones (`THREAD-01..THREAD-05`).
#[derive(Debug, Default)]
pub struct CommentThreadStore {
    comments: BTreeMap<CommentKey, CommentRecord>,
    pending_rollbacks: BTreeMap<CommentKey, PendingRollback>,
    threads: BTreeMap<ThreadKey, ThreadState>,
    observers: BTreeMap<ThreadKey, usize>,
}

impl CommentThreadStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, record: CommentRecord) {
        self.comments.insert(record.key, record);
    }

    /// `CMT-01`: Fetch a single comment by full `(account_id, chat_id, post_id, comment_id)` key.
    pub fn get_comment(&self, key: &CommentKey) -> Option<&CommentRecord> {
        self.comments.get(key).filter(|c| !c.deleted)
    }

    /// `CMT-02`: Begin an optimistic text/attachments edit after verifying thread membership.
    pub fn begin_edit(
        &mut self,
        key: CommentKey,
        expected_chat_id: i64,
        expected_post_id: i64,
        new_text: String,
        new_attachments: Vec<String>,
    ) -> CommentMutationResult {
        if key.chat_id != expected_chat_id || key.post_id != expected_post_id {
            return CommentMutationResult::ThreadMismatch;
        }
        let Some(rec) = self.comments.get_mut(&key) else {
            return CommentMutationResult::NotFound;
        };
        if rec.deleted {
            return CommentMutationResult::NotFound;
        }
        self.pending_rollbacks
            .entry(key)
            .or_insert_with(|| PendingRollback {
                previous: rec.clone(),
            });
        rec.text = new_text;
        rec.attachments = new_attachments;
        rec.revision = rec.revision.saturating_add(1);
        CommentMutationResult::Applied
    }

    /// Confirm an optimistic edit or reaction when the server accepts it.
    pub fn confirm_mutation(&mut self, key: &CommentKey) {
        self.pending_rollbacks.remove(key);
    }

    /// `CMT-03` / `CMT-05`: Roll back a denied edit/delete/reaction to the exact prior version.
    pub fn rollback_denied(
        &mut self,
        key: &CommentKey,
        reason: impl Into<String>,
    ) -> CommentMutationResult {
        if let Some(saved) = self.pending_rollbacks.remove(key) {
            self.comments.insert(*key, saved.previous);
        }
        CommentMutationResult::PermissionDenied {
            reason: reason.into(),
        }
    }

    /// `CMT-03`: Apply a comment deletion; returns `PermissionDenied` without mutating on denial.
    pub fn delete_comment(
        &mut self,
        key: &CommentKey,
        allowed: bool,
        deny_reason: &str,
    ) -> CommentMutationResult {
        if !allowed {
            return CommentMutationResult::PermissionDenied {
                reason: deny_reason.to_owned(),
            };
        }
        let Some(rec) = self.comments.get_mut(key) else {
            return CommentMutationResult::NotFound;
        };
        if rec.deleted {
            return CommentMutationResult::NotFound;
        }
        self.pending_rollbacks
            .entry(*key)
            .or_insert_with(|| PendingRollback {
                previous: rec.clone(),
            });
        rec.deleted = true;
        rec.revision = rec.revision.saturating_add(1);
        CommentMutationResult::Applied
    }

    /// `CMT-04`: Add or remove a reaction on the selected comment only.
    pub fn set_reaction(
        &mut self,
        key: &CommentKey,
        emoji: &str,
        add: bool,
        incoming_revision: u64,
    ) -> CommentMutationResult {
        let Some(rec) = self.comments.get_mut(key) else {
            return CommentMutationResult::NotFound;
        };
        if rec.deleted {
            return CommentMutationResult::NotFound;
        }
        if incoming_revision < rec.revision {
            return CommentMutationResult::StaleIgnored;
        }
        if add {
            rec.reactions.insert(emoji.to_owned());
        } else {
            rec.reactions.remove(emoji);
        }
        rec.revision = incoming_revision;
        CommentMutationResult::Applied
    }

    /// `CMT-05`: Apply an incoming server push update respecting monotonic revisions.
    /// Never overwrites a newer version or resurrects a confirmed deleted comment or blocked post.
    pub fn apply_server_push(&mut self, incoming: CommentRecord) -> CommentMutationResult {
        if self
            .threads
            .get(&ThreadKey::from(incoming.key))
            .is_some_and(ThreadState::is_blocked)
        {
            return CommentMutationResult::StaleIgnored;
        }
        if let Some(existing) = self.comments.get(&incoming.key) {
            if incoming.revision < existing.revision {
                return CommentMutationResult::StaleIgnored;
            }
            if existing.deleted && !incoming.deleted {
                return CommentMutationResult::StaleIgnored;
            }
        }
        self.pending_rollbacks.remove(&incoming.key);
        self.comments.insert(incoming.key, incoming);
        CommentMutationResult::Applied
    }

    /// `THREAD-01`: Update the local read position for one `(account_id, chat_id, post_id)` thread.
    pub fn set_thread_read_position(&mut self, thread: ThreadKey, position: i64) {
        let state = self.threads.entry(thread).or_default();
        if !state.is_blocked() {
            state.read_position = position;
        }
    }

    /// `THREAD-01`: Record an observed inclusive history range for one post thread.
    pub fn record_thread_range(&mut self, thread: ThreadKey, from_id: i64, to_id: i64) {
        let state = self.threads.entry(thread).or_default();
        if state.is_blocked() {
            return;
        }
        let (lo, hi) = if from_id <= to_id {
            (from_id, to_id)
        } else {
            (to_id, from_id)
        };
        state.history_ranges.push(ThreadHistoryRange {
            from_id: lo,
            to_id: hi,
        });
    }

    /// `THREAD-01`: Return persisted metadata for a post thread.
    pub fn thread_state(&self, thread: &ThreadKey) -> Option<&ThreadState> {
        self.threads.get(thread)
    }

    /// `THREAD-02`: Increment active observer count; returns `true` when upstream subscribe is needed.
    pub fn subscribe_thread(&mut self, thread: ThreadKey) -> bool {
        let count = self.observers.entry(thread).or_insert(0);
        let first = *count == 0;
        *count = count.saturating_add(1);
        first
    }

    /// `THREAD-02`: Decrement active observer count; returns `true` when the last observer exited.
    pub fn unsubscribe_thread(&mut self, thread: &ThreadKey) -> bool {
        let Some(count) = self.observers.get_mut(thread) else {
            return false;
        };
        *count = count.saturating_sub(1);
        if *count == 0 {
            self.observers.remove(thread);
            return true;
        }
        false
    }

    /// `THREAD-02`: Current active observer count for a thread.
    pub fn observer_count(&self, thread: &ThreadKey) -> usize {
        self.observers.get(thread).copied().unwrap_or(0)
    }

    /// `THREAD-03`: Reconcile local non-deleted comment count against expected server count.
    pub fn reconcile_thread_count(
        &mut self,
        thread: ThreadKey,
        expected_count: Option<usize>,
    ) -> ThreadReconciliation {
        let stored_count = self
            .comments
            .iter()
            .filter(|(k, v)| ThreadKey::from(**k) == thread && !v.deleted)
            .count();
        let state = self.threads.entry(thread).or_default();
        state.expected_total_count = expected_count;
        let incomplete = expected_count.is_some_and(|exp| stored_count < exp);
        ThreadReconciliation {
            stored_count,
            expected_count,
            incomplete,
        }
    }

    /// `THREAD-04`: Mark a post deleted, purge its local comments, and block late pushes.
    pub fn mark_post_deleted(&mut self, thread: ThreadKey) {
        let state = self.threads.entry(thread).or_default();
        state.post_deleted = true;
        state.history_ranges.clear();
        state.expected_total_count = Some(0);
        self.purge_thread_comments(thread);
    }

    /// `THREAD-04`: Mark access revoked for a post, purge local comments, and block late pushes.
    pub fn revoke_thread_access(&mut self, thread: ThreadKey) {
        let state = self.threads.entry(thread).or_default();
        state.access_revoked = true;
        state.history_ranges.clear();
        self.purge_thread_comments(thread);
    }

    fn purge_thread_comments(&mut self, thread: ThreadKey) {
        self.comments.retain(|k, _| ThreadKey::from(*k) != thread);
        self.pending_rollbacks
            .retain(|k, _| ThreadKey::from(*k) != thread);
    }

    /// `THREAD-01` / `THREAD-05`: Export a portable serializable snapshot for restart persistence.
    pub fn export_snapshot(&self) -> ThreadPersistenceSnapshot {
        ThreadPersistenceSnapshot {
            comments: self.comments.values().cloned().collect(),
            threads: self.threads.iter().map(|(k, v)| (*k, v.clone())).collect(),
        }
    }

    /// `THREAD-01` / `THREAD-05`: Restore store state from a previously exported snapshot.
    pub fn from_snapshot(snapshot: ThreadPersistenceSnapshot) -> Self {
        let mut store = Self::new();
        for (tk, st) in snapshot.threads {
            store.threads.insert(tk, st);
        }
        for rec in snapshot.comments {
            if !store
                .threads
                .get(&ThreadKey::from(rec.key))
                .is_some_and(ThreadState::is_blocked)
            {
                store.comments.insert(rec.key, rec);
            }
        }
        store
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(account_id: i64, chat_id: i64, post_id: i64, comment_id: i64) -> CommentKey {
        CommentKey {
            account_id,
            chat_id,
            post_id,
            comment_id,
        }
    }

    #[test]
    fn edit_thread_guard_and_permission_denied_rollback() {
        let mut store = CommentThreadStore::new();
        let k1 = key(1, 100, 50, 1);
        let k2 = key(1, 100, 50, 2);
        store.insert(CommentRecord {
            key: k1,
            text: "orig".to_owned(),
            attachments: vec![],
            reactions: BTreeSet::new(),
            revision: 1,
            deleted: false,
        });
        store.insert(CommentRecord {
            key: k2,
            text: "other".to_owned(),
            attachments: vec![],
            reactions: BTreeSet::new(),
            revision: 1,
            deleted: false,
        });

        // Wrong post_id rejected without mutating k1.
        assert_eq!(
            store.begin_edit(k1, 100, 99, "bad".to_owned(), vec![]),
            CommentMutationResult::ThreadMismatch
        );
        assert_eq!(store.get_comment(&k1).unwrap().text, "orig");

        // Optimistic edit followed by server denial restores exact original text & revision.
        assert_eq!(
            store.begin_edit(k1, 100, 50, "edited".to_owned(), vec!["img1".to_owned()]),
            CommentMutationResult::Applied
        );
        assert_eq!(store.get_comment(&k1).unwrap().text, "edited");
        assert_eq!(
            store.rollback_denied(&k1, "chat.denied"),
            CommentMutationResult::PermissionDenied {
                reason: "chat.denied".to_owned()
            }
        );
        assert_eq!(store.get_comment(&k1).unwrap().text, "orig");
        assert!(store.get_comment(&k1).unwrap().attachments.is_empty());
        assert_eq!(store.get_comment(&k1).unwrap().revision, 1);
        assert_eq!(store.get_comment(&k2).unwrap().text, "other");
    }

    #[test]
    fn reordered_push_reaction_and_delete_preserve_authoritative_state() {
        let mut store = CommentThreadStore::new();
        let k = key(1, 10, 20, 30);
        store.insert(CommentRecord {
            key: k,
            text: "v1".to_owned(),
            attachments: vec![],
            reactions: BTreeSet::new(),
            revision: 1,
            deleted: false,
        });

        // Newer reaction push arrives first (rev 5).
        assert_eq!(
            store.set_reaction(&k, "👍", true, 5),
            CommentMutationResult::Applied
        );
        // Delayed older edit push (rev 3) is ignored.
        assert_eq!(
            store.apply_server_push(CommentRecord {
                key: k,
                text: "stale".to_owned(),
                attachments: vec![],
                reactions: BTreeSet::new(),
                revision: 3,
                deleted: false,
            }),
            CommentMutationResult::StaleIgnored
        );
        assert_eq!(store.get_comment(&k).unwrap().text, "v1");
        assert!(store.get_comment(&k).unwrap().reactions.contains("👍"));

        // Denied delete leaves comment intact.
        assert_eq!(
            store.delete_comment(&k, false, "forbidden"),
            CommentMutationResult::PermissionDenied {
                reason: "forbidden".to_owned()
            }
        );
        assert!(store.get_comment(&k).is_some());

        // Allowed delete followed by stale non-deleted push never resurrects comment.
        assert_eq!(
            store.delete_comment(&k, true, ""),
            CommentMutationResult::Applied
        );
        assert!(store.get_comment(&k).is_none());
        assert_eq!(
            store.apply_server_push(CommentRecord {
                key: k,
                text: "ghost".to_owned(),
                attachments: vec![],
                reactions: BTreeSet::new(),
                revision: 10,
                deleted: false,
            }),
            CommentMutationResult::StaleIgnored
        );
        assert!(store.get_comment(&k).is_none());
    }

    #[test]
    fn rel610_thread_persistence_observers_reconciliation_and_post_deletion() {
        let t1 = ThreadKey {
            account_id: 1,
            chat_id: 10,
            post_id: 100,
        };
        let t2 = ThreadKey {
            account_id: 2,
            chat_id: 10,
            post_id: 100,
        };
        let mut store = CommentThreadStore::new();

        // Independent read positions and history ranges across two accounts.
        store.set_thread_read_position(t1, 42);
        store.record_thread_range(t1, 50, 1);
        store.set_thread_read_position(t2, 7);
        store.insert(CommentRecord {
            key: key(1, 10, 100, 1),
            text: "a1-c1".into(),
            attachments: vec![],
            reactions: BTreeSet::new(),
            revision: 1,
            deleted: false,
        });
        store.insert(CommentRecord {
            key: key(2, 10, 100, 1),
            text: "a2-c1".into(),
            attachments: vec![],
            reactions: BTreeSet::new(),
            revision: 1,
            deleted: false,
        });

        // Ref-counted observers coalesce upstream subscribe/unsubscribe.
        assert!(store.subscribe_thread(t1));
        assert!(!store.subscribe_thread(t1));
        assert!(!store.subscribe_thread(t1));
        assert_eq!(store.observer_count(&t1), 3);
        assert!(!store.unsubscribe_thread(&t1));
        assert!(!store.unsubscribe_thread(&t1));
        assert!(store.unsubscribe_thread(&t1));
        assert_eq!(store.observer_count(&t1), 0);

        // Session recovery reconciliation marks incomplete history explicitly.
        let rec = store.reconcile_thread_count(t1, Some(5));
        assert_eq!(rec.stored_count, 1);
        assert!(rec.incomplete);

        // Delete post on account 1 -> late push never resurrects; account 2 untouched.
        store.mark_post_deleted(t1);
        assert_eq!(
            store.apply_server_push(CommentRecord {
                key: key(1, 10, 100, 99),
                text: "late-ghost".into(),
                attachments: vec![],
                reactions: BTreeSet::new(),
                revision: 50,
                deleted: false,
            }),
            CommentMutationResult::StaleIgnored
        );
        assert!(store.get_comment(&key(1, 10, 100, 1)).is_none());
        assert!(store.get_comment(&key(1, 10, 100, 99)).is_none());
        assert_eq!(
            store.get_comment(&key(2, 10, 100, 1)).unwrap().text,
            "a2-c1"
        );

        // Snapshot round-trip preserves positions, tombstones, and other accounts.
        let json = serde_json::to_string(&store.export_snapshot()).unwrap();
        let restored = CommentThreadStore::from_snapshot(serde_json::from_str(&json).unwrap());
        assert!(restored.thread_state(&t1).unwrap().post_deleted);
        assert_eq!(restored.thread_state(&t2).unwrap().read_position, 7);
        assert_eq!(
            restored.get_comment(&key(2, 10, 100, 1)).unwrap().text,
            "a2-c1"
        );
        assert_eq!(restored.observer_count(&t1), 0);
    }

    #[test]
    fn watch_01_05_coalesces_observers_expires_presence_and_frees_on_last_unsub() {
        let mut reg = EntityWatcherRegistry::new();
        let key = EntityKey::Chat {
            account_id: 1,
            chat_id: 42,
        };
        assert!(reg.subscribe(key));
        assert!(!reg.subscribe(key));
        assert_eq!(reg.observer_count(&key), 2);
        reg.set_state(key, EntityState::AccessRevoked);
        assert_eq!(reg.state(&key), Some(&EntityState::AccessRevoked));

        // Typing expires cleanly against SDK clock.
        reg.set_presence(key, true, true, 1_500);
        assert!(reg.active_typing(&key, 1_499));
        assert!(!reg.active_typing(&key, 1_500));

        assert!(!reg.unsubscribe(&key));
        assert!(reg.unsubscribe(&key));
        assert_eq!(reg.observer_count(&key), 0);
        assert!(reg.state(&key).is_none());
    }
}

// ---------------------------------------------------------------------------
// 0.74.0 · Ref-counted entity watcher & expiring presence (WATCH-01..05)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum EntityKey {
    Profile {
        account_id: i64,
        user_id: i64,
    },
    Member {
        account_id: i64,
        chat_id: i64,
        user_id: i64,
    },
    Chat {
        account_id: i64,
        chat_id: i64,
    },
    Permissions {
        account_id: i64,
        chat_id: i64,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntityState {
    Loading,
    Ready(String),
    Missing,
    Deleted,
    AccessRevoked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntityPresence {
    pub online: bool,
    pub typing: bool,
    pub expires_at_ms: i64,
}

/// Coalesces subscriptions and frees per-key state/presence when the last observer leaves.
#[derive(Debug, Default)]
pub struct EntityWatcherRegistry {
    observers: BTreeMap<EntityKey, usize>,
    states: BTreeMap<EntityKey, EntityState>,
    presence: BTreeMap<EntityKey, EntityPresence>,
}

impl EntityWatcherRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns `true` when caller should trigger a single coalesced fetch (`0 -> 1`).
    pub fn subscribe(&mut self, key: EntityKey) -> bool {
        let count = self.observers.entry(key).or_insert(0);
        let first = *count == 0;
        *count = count.saturating_add(1);
        if first {
            self.states.entry(key).or_insert(EntityState::Loading);
        }
        first
    }

    /// Returns `true` when the last observer unsubscribed and resources were freed.
    pub fn unsubscribe(&mut self, key: &EntityKey) -> bool {
        let Some(count) = self.observers.get_mut(key) else {
            return false;
        };
        *count = count.saturating_sub(1);
        if *count == 0 {
            self.observers.remove(key);
            self.states.remove(key);
            self.presence.remove(key);
            return true;
        }
        false
    }

    pub fn observer_count(&self, key: &EntityKey) -> usize {
        self.observers.get(key).copied().unwrap_or(0)
    }

    pub fn set_state(&mut self, key: EntityKey, state: EntityState) {
        if self.observers.contains_key(&key) {
            self.states.insert(key, state);
        }
    }

    pub fn state(&self, key: &EntityKey) -> Option<&EntityState> {
        self.states.get(key)
    }

    pub fn set_presence(&mut self, key: EntityKey, online: bool, typing: bool, expires_at_ms: i64) {
        if self.observers.contains_key(&key) {
            self.presence.insert(
                key,
                EntityPresence {
                    online,
                    typing,
                    expires_at_ms,
                },
            );
        }
    }

    pub fn active_typing(&self, key: &EntityKey, now_ms: i64) -> bool {
        self.presence
            .get(key)
            .is_some_and(|p| p.typing && p.expires_at_ms > now_ms)
    }

    pub fn active_keys(&self) -> usize {
        self.observers.len()
    }
}
