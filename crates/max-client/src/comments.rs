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

/// Local comment-thread state store ensuring edits, reactions, and deletes only touch
/// the exact comment inside its owning `(account_id, chat_id, post_id)` thread (`CMT-01..CMT-05`).
#[derive(Debug, Default)]
pub struct CommentThreadStore {
    comments: BTreeMap<CommentKey, CommentRecord>,
    pending_rollbacks: BTreeMap<CommentKey, PendingRollback>,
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
    /// Never overwrites a newer version or resurrects a confirmed deleted comment.
    pub fn apply_server_push(&mut self, incoming: CommentRecord) -> CommentMutationResult {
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
}
