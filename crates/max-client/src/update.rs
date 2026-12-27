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
}
