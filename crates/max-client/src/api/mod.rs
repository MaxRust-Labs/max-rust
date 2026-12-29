pub mod auth;
pub mod bots;
pub mod calls;
pub mod calls_signaling;
pub mod chats;
pub mod contacts;
pub mod folders;
pub mod media;
pub mod messages;
pub mod polls;
pub mod sessions;
pub mod stickers;
pub mod stories;

use std::sync::atomic::Ordering;
use std::sync::{Arc, RwLock};

use serde::de::DeserializeOwned;
use serde::Serialize;
use tokio::sync::{broadcast, oneshot};

use max_core::SessionRecord;
use max_proto::Opcode;

use crate::cache::ClientCache;
use crate::config::MaxClientBuilder;
use crate::error::ClientError;
use crate::runtime::{ActorCommand, SharedState};
use crate::update::{ConnectionState, Update};

use self::auth::AuthApi;
use self::bots::BotsApi;
use self::calls::CallsApi;
use self::chats::ChatsApi;
use self::contacts::ContactsApi;
use self::folders::FoldersApi;
use self::media::MediaApi;
use self::messages::MessagesApi;
use self::polls::PollsApi;
use self::sessions::SessionsApi;
use self::stickers::StickersApi;
use self::stories::StoriesApi;

/// Cheap-to-clone async handle to a running MAX mobile client session.
#[derive(Clone)]
pub struct MaxClient {
    shared: Arc<SharedState>,
}

impl MaxClient {
    pub(crate) fn from_shared(shared: Arc<SharedState>) -> Self {
        Self { shared }
    }

    pub fn builder() -> MaxClientBuilder {
        MaxClientBuilder::new()
    }

    /// Subscribe to the broadcast stream of server updates and connection state changes.
    pub fn subscribe(&self) -> broadcast::Receiver<Update> {
        self.shared.updates_tx.subscribe()
    }

    /// Access the shared in-memory cache of chats, contacts, messages, presence, and folders.
    pub fn cache(&self) -> &Arc<RwLock<ClientCache>> {
        &self.shared.cache
    }

    /// Snapshot of the current persisted `SessionRecord`.
    pub fn session_record(&self) -> SessionRecord {
        self.shared.record.read().unwrap().clone()
    }

    pub fn connection_state(&self) -> ConnectionState {
        self.shared.connection_state.read().unwrap().clone()
    }

    pub fn host(&self) -> &str {
        &self.shared.host
    }

    /// Request an immediate transport reconnect.
    ///
    /// Sets an atomic pending flag and notifies the actor directly so the signal is never
    /// dropped even when the bounded command queue is full.
    pub fn reconnect(&self) {
        if self.shared.shutting_down.load(Ordering::SeqCst) {
            return;
        }
        self.shared.reconnect_pending.store(true, Ordering::SeqCst);
        self.shared.reconnect_notify.notify_one();
        let _ = self.shared.cmd_tx.try_send(ActorCommand::Reconnect);
    }

    /// Alias for `reconnect()` for immediate network-change recovery.
    pub fn reconnect_now(&self) {
        self.reconnect();
    }

    /// Gracefully shut down the client background actor.
    pub async fn shutdown(&self) {
        self.shared.shutting_down.store(true, Ordering::SeqCst);
        self.shared.reconnect_pending.store(false, Ordering::SeqCst);
        self.shared.session_epoch.fetch_add(1, Ordering::SeqCst);
        self.shared.reconnect_notify.notify_one();
        let tx = &self.shared.cmd_tx;
        let _ = tx.send(ActorCommand::Shutdown).await;
        tx.closed().await;
    }

    pub fn session_epoch(&self) -> u64 {
        self.shared.session_epoch.load(Ordering::SeqCst)
    }

    /// Monotonic transport generation counter incremented on each new socket connection (`SEC-05`).
    pub fn transport_generation(&self) -> u64 {
        self.shared.transport_generation.load(Ordering::SeqCst)
    }

    /// Probe socket liveness with a `PING (1)` using a caller-specified short timeout (`SEC-05`).
    pub async fn probe_liveness(&self, timeout: std::time::Duration) -> Result<u16, ClientError> {
        let (tx, rx) = oneshot::channel();
        self.shared.enqueue(ActorCommand::Ping {
            interactive: Some(false),
            reply: tx,
            timeout,
        })?;
        tokio::time::timeout(timeout, rx)
            .await
            .map_err(|_| ClientError::Timeout {
                opcode: Opcode::Ping,
                duration: timeout,
            })?
            .map_err(|_| ClientError::Disconnected)?
    }

    /// Send a `PING (1)` frame and await the matching `Pong` sequence number.
    pub async fn ping(&self, interactive: Option<bool>) -> Result<u16, ClientError> {
        let timeout = self.shared.request_timeout;
        let (tx, rx) = oneshot::channel();
        self.shared.enqueue(ActorCommand::Ping {
            interactive,
            reply: tx,
            timeout,
        })?;
        tokio::time::timeout(timeout, rx)
            .await
            .map_err(|_| ClientError::Timeout {
                opcode: Opcode::Ping,
                duration: timeout,
            })?
            .map_err(|_| ClientError::Disconnected)?
    }

    /// Execute a typed `oneshot` request/response RPC for any MAX protocol opcode.
    pub async fn raw_rpc<Req: Serialize, Resp: DeserializeOwned>(
        &self,
        opcode: Opcode,
        body: &Req,
    ) -> Result<Resp, ClientError> {
        let payload = rmp_serde::to_vec_named(body).map_err(max_proto::ProtoError::from)?;
        let timeout = self.shared.request_timeout;
        let (tx, rx) = oneshot::channel();
        self.shared.enqueue(ActorCommand::RawRpc {
            opcode,
            payload,
            reply: tx,
            timeout,
        })?;
        let pkt = tokio::time::timeout(timeout, rx)
            .await
            .map_err(|_| ClientError::Timeout {
                opcode,
                duration: timeout,
            })?
            .map_err(|_| ClientError::Disconnected)??;
        pkt.decode_msgpack()
            .map_err(|_| ClientError::MalformedResponse { opcode })
    }

    /// Execute a typed RPC and ignore an empty response payload.
    pub(crate) async fn raw_rpc_unit<Req: Serialize>(
        &self,
        opcode: Opcode,
        body: &Req,
    ) -> Result<(), ClientError> {
        let payload = rmp_serde::to_vec_named(body).map_err(max_proto::ProtoError::from)?;
        let timeout = self.shared.request_timeout;
        let (tx, rx) = oneshot::channel();
        self.shared.enqueue(ActorCommand::RawRpc {
            opcode,
            payload,
            reply: tx,
            timeout,
        })?;
        let _ = tokio::time::timeout(timeout, rx)
            .await
            .map_err(|_| ClientError::Timeout {
                opcode,
                duration: timeout,
            })?
            .map_err(|_| ClientError::Disconnected)??;
        Ok(())
    }

    pub fn auth(&self) -> AuthApi<'_> {
        AuthApi::new(self)
    }

    pub fn messages(&self) -> MessagesApi<'_> {
        MessagesApi::new(self)
    }

    pub fn chats(&self) -> ChatsApi<'_> {
        ChatsApi::new(self)
    }

    pub fn contacts(&self) -> ContactsApi<'_> {
        ContactsApi::new(self)
    }

    pub fn folders(&self) -> FoldersApi<'_> {
        FoldersApi::new(self)
    }

    pub fn polls(&self) -> PollsApi<'_> {
        PollsApi::new(self)
    }

    pub fn sessions(&self) -> SessionsApi<'_> {
        SessionsApi::new(self)
    }

    pub fn media(&self) -> MediaApi<'_> {
        MediaApi::new(self)
    }

    pub fn stickers(&self) -> StickersApi<'_> {
        StickersApi::new(self)
    }

    pub fn stories(&self) -> StoriesApi<'_> {
        StoriesApi::new(self)
    }

    pub fn calls(&self) -> CallsApi<'_> {
        CallsApi::new(self)
    }

    pub fn bots(&self) -> BotsApi<'_> {
        BotsApi::new(self)
    }

    #[cfg(feature = "sqlite")]
    pub fn sqlite(&self) -> Option<&crate::store::SqliteStore> {
        self.shared.sqlite.as_ref()
    }

    /// Reconcile chats, folders, and an optional active chat snapshot after broadcast lag or reconnect,
    /// respecting Komet's 2-minute settle window before marking missing settled rows deleted.
    /// Retries retryable folder/chat-info failures once and returns an error if any step fails.
    ///
    /// Note (`L05`): background OS push delivery while the process is stopped is not implemented
    /// or claimed by this SDK.
    pub async fn reconcile_after_lag(
        &self,
        active_chat_id: Option<i64>,
    ) -> Result<(), ClientError> {
        use max_core::{Clock, SystemClock};

        let mut first_err: Option<ClientError> = None;

        let sync = self.shared.cache.read().unwrap().folder_sync;
        let folders_res = match self.folders().list(sync).await {
            Err(err) if err.is_retryable() => self.folders().list(sync).await,
            other => other,
        };
        match folders_res {
            Ok(_f_resp) =>
            {
                #[cfg(feature = "sqlite")]
                if let Some(sqlite) = &self.shared.sqlite {
                    crate::runtime::report_storage_error(
                        &self.shared,
                        "save_folders",
                        sqlite
                            .save_folders(
                                _f_resp.folder_sync,
                                &_f_resp.folders,
                                &_f_resp.folders_order,
                            )
                            .await,
                    );
                }
            }
            Err(err) => {
                self.emit_reconcile_error(Opcode::FoldersGet, &err);
                if first_err.is_none() {
                    first_err = Some(err);
                }
            }
        }

        let chat_ids: Vec<i64> = {
            let cache = self.shared.cache.read().unwrap();
            let mut ids: Vec<i64> = cache.chats.keys().copied().collect();
            ids.sort_unstable();
            ids
        };
        for chunk in chat_ids.chunks(100) {
            let chunk_vec = chunk.to_vec();
            let info_res = match self.chats().info(chunk_vec.clone()).await {
                Err(err) if err.is_retryable() => self.chats().info(chunk_vec).await,
                other => other,
            };
            match info_res {
                Ok(_info_resp) =>
                {
                    #[cfg(feature = "sqlite")]
                    if let Some(sqlite) = &self.shared.sqlite {
                        crate::runtime::report_storage_error(
                            &self.shared,
                            "upsert_chats",
                            sqlite.upsert_chats(&_info_resp.chats).await,
                        );
                    }
                }
                Err(err) => {
                    self.emit_reconcile_error(Opcode::ChatInfo, &err);
                    if first_err.is_none() {
                        first_err = Some(err);
                    }
                }
            }
        }

        if let Some(chat_id) = active_chat_id {
            let now_ms = SystemClock.now_millis();
            let _resp = self
                .messages()
                .history(
                    chat_id,
                    now_ms.saturating_add(60_000),
                    RECONCILE_HISTORY_PAGE_LIMIT as i32,
                    0,
                )
                .await?;
            #[cfg(feature = "sqlite")]
            if let (Some(oldest), Some(newest)) = (
                _resp.messages.iter().map(|m| m.time).min(),
                _resp.messages.iter().map(|m| m.time).max(),
            ) {
                let settled_before = now_ms.saturating_sub(120_000);
                if let Some(sqlite) = &self.shared.sqlite {
                    let local_rows = sqlite
                        .list_messages_in_time_range(chat_id, oldest, newest)
                        .await?;
                    let missing_ids = select_settled_missing_ids(
                        &local_rows,
                        &_resp.messages,
                        RECONCILE_HISTORY_PAGE_LIMIT,
                        settled_before,
                    );
                    if !missing_ids.is_empty() {
                        if self.shared.preserve_deleted_messages {
                            crate::runtime::report_storage_error(
                                &self.shared,
                                "mark_messages_deleted_remotely",
                                sqlite
                                    .mark_messages_deleted_remotely(chat_id, &missing_ids, now_ms)
                                    .await,
                            );
                            let notif = max_proto::payload::NotifMsgDelete {
                                chat_id,
                                message_ids: missing_ids,
                                ..Default::default()
                            };
                            self.shared
                                .cache
                                .write()
                                .unwrap()
                                .apply_notif_delete_preserving(&notif, now_ms);
                        } else {
                            crate::runtime::report_storage_error(
                                &self.shared,
                                "delete_messages",
                                sqlite.delete_messages(chat_id, &missing_ids).await,
                            );
                            self.shared
                                .cache
                                .write()
                                .unwrap()
                                .apply_messages_deleted(chat_id, &missing_ids);
                        }
                    }
                }
            }
        }
        if let Some(err) = first_err {
            return Err(err);
        }
        Ok(())
    }

    fn emit_reconcile_error(&self, opcode: Opcode, err: &ClientError) {
        let api_error = match err {
            ClientError::Api(tam) => Some(tam.clone()),
            _ => None,
        };
        drop(self.shared.updates_tx.send(Update::Error {
            opcode: Some(opcode),
            error: err.to_string(),
            api_error,
        }));
    }
}

const RECONCILE_HISTORY_PAGE_LIMIT: usize = 50;

/// Select confirmed local messages that are proven missing from a history page and past the settle window.
/// Never deletes on an empty response, an all-equal-timestamp full page, or the lower timestamp boundary
/// of a potentially truncated page (50-item boundary safety for `C05`).
#[cfg(any(feature = "sqlite", test))]
pub(crate) fn select_settled_missing_ids(
    local_rows: &[crate::cache::CachedMessage],
    remote_msgs: &[max_proto::payload::Message],
    page_limit: usize,
    settled_before_ms: i64,
) -> Vec<i64> {
    if remote_msgs.is_empty() {
        return Vec::new();
    }
    let (Some(oldest), Some(newest)) = (
        remote_msgs.iter().map(|m| m.time).min(),
        remote_msgs.iter().map(|m| m.time).max(),
    ) else {
        return Vec::new();
    };
    let page_may_be_truncated = remote_msgs.len() >= page_limit;
    if page_may_be_truncated && oldest == newest {
        return Vec::new();
    }
    let remote_ids: std::collections::HashSet<i64> = remote_msgs.iter().map(|m| m.id).collect();
    local_rows
        .iter()
        .filter(|cm| {
            let after_lower_bound = if page_may_be_truncated {
                cm.msg.time > oldest
            } else {
                cm.msg.time >= oldest
            };
            cm.msg.id != 0
                && matches!(cm.status, crate::cache::SendStatus::Sent)
                && cm.deleted_remotely_at.is_none()
                && after_lower_bound
                && cm.msg.time <= newest
                && cm.msg.time < settled_before_ms
                && !remote_ids.contains(&cm.msg.id)
        })
        .map(|cm| cm.msg.id)
        .collect()
}

// ---------------------------------------------------------------------------
// 0.85.0 · Account-scoped lightweight handles (HANDLE-01..05)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
pub enum HandleError {
    AccountMismatch { expected: i64, actual: i64 },
    StaleSessionEpoch { expected: u64, actual: u64 },
    Disconnected,
    TargetNotFound,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, serde::Deserialize,
)]
pub struct AccountScopedRef {
    pub account_id: i64,
    pub session_epoch: u64,
}

impl AccountScopedRef {
    pub fn ensure_matches(
        &self,
        active_account_id: i64,
        active_epoch: u64,
    ) -> Result<(), HandleError> {
        if self.account_id != active_account_id {
            return Err(HandleError::AccountMismatch {
                expected: self.account_id,
                actual: active_account_id,
            });
        }
        if self.session_epoch != active_epoch {
            return Err(HandleError::StaleSessionEpoch {
                expected: self.session_epoch,
                actual: active_epoch,
            });
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, serde::Deserialize)]
pub struct MessageHandle {
    pub scope: AccountScopedRef,
    pub chat_id: i64,
    pub message_id: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, serde::Deserialize)]
pub struct UserHandle {
    pub scope: AccountScopedRef,
    pub user_id: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, serde::Deserialize)]
pub struct ChatHandle {
    pub scope: AccountScopedRef,
    pub chat_id: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, serde::Deserialize)]
pub struct ChannelHandle {
    pub scope: AccountScopedRef,
    pub channel_id: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, serde::Deserialize)]
pub struct CommentHandle {
    pub scope: AccountScopedRef,
    pub chat_id: i64,
    pub root_message_id: i64,
    pub comment_id: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, serde::Deserialize)]
pub struct StoryHandle {
    pub scope: AccountScopedRef,
    pub owner_id: i64,
    pub story_id: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, serde::Deserialize)]
pub struct MediaHandle {
    pub scope: AccountScopedRef,
    pub chat_id: i64,
    pub message_id: i64,
    pub file_id: i64,
}

impl MessageHandle {
    pub fn validate(&self, active_account_id: i64, active_epoch: u64) -> Result<(), HandleError> {
        self.scope.ensure_matches(active_account_id, active_epoch)
    }
}

impl ChatHandle {
    pub fn validate(&self, active_account_id: i64, active_epoch: u64) -> Result<(), HandleError> {
        self.scope.ensure_matches(active_account_id, active_epoch)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cache::CachedMessage;
    use max_proto::payload::Message;

    fn cm(id: i64, time: i64) -> CachedMessage {
        CachedMessage::sent(Message {
            id,
            time,
            ..Default::default()
        })
    }

    #[test]
    fn c05_boundary_51_equal_timestamps_and_settle_window_prevent_false_deletes() {
        let now_ms = 1_000_000;
        let settled_before = now_ms - 120_000;

        // 1. 51 local IDs sharing the exact same timestamp, server returns 50 -> ZERO deletes.
        let local_same: Vec<CachedMessage> = (1..=51).map(|i| cm(i, 500_000)).collect();
        let remote_same: Vec<Message> = local_same.iter().take(50).map(|c| c.msg.clone()).collect();
        assert!(
            select_settled_missing_ids(&local_same, &remote_same, 50, settled_before).is_empty()
        );

        // 2. Full page (50) with mixed timestamps: 51st message sharing `oldest` is NOT deleted,
        //    while a genuinely missing message strictly above `oldest` and past settle window IS deleted.
        let mut local_mixed: Vec<CachedMessage> =
            (1..=49).map(|i| cm(i, 500_000 + i * 1_000)).collect();
        local_mixed.push(cm(50, 500_000)); // boundary oldest on server
        local_mixed.push(cm(51, 500_000)); // 51st sharing boundary oldest (must NOT delete)
        local_mixed.push(cm(999, 510_500)); // strictly inside (oldest, newest) and settled -> delete
        local_mixed.push(cm(1000, now_ms - 119_000)); // inside 2-min settle window (must NOT delete)
        let mut remote_mixed: Vec<Message> =
            (1..=49).map(|i| cm(i, 500_000 + i * 1_000).msg).collect();
        remote_mixed.push(cm(50, 500_000).msg);
        assert_eq!(
            select_settled_missing_ids(&local_mixed, &remote_mixed, 50, settled_before),
            vec![999]
        );

        // 3. Empty/incomplete server response -> ZERO deletes.
        assert!(select_settled_missing_ids(&local_same, &[], 50, settled_before).is_empty());

        // 4. Proven-complete short page (< 50): real deletion at oldest and both sides of 2-min window.
        let local_short = vec![
            cm(1, now_ms - 200_000),
            cm(2, now_ms - 121_000), // settled and missing -> delete
            cm(3, now_ms - 119_000), // unsettled -> keep
            cm(4, now_ms - 100_000),
        ];
        let remote_short = vec![cm(1, now_ms - 200_000).msg, cm(4, now_ms - 100_000).msg];
        assert_eq!(
            select_settled_missing_ids(&local_short, &remote_short, 50, settled_before),
            vec![2]
        );
    }

    #[test]
    fn handle_01_05_account_scope_epoch_validation_and_clone() {
        let scope = AccountScopedRef {
            account_id: 1,
            session_epoch: 5,
        };
        let mh = MessageHandle {
            scope,
            chat_id: 100,
            message_id: 999,
        };
        let cloned = mh;
        assert!(cloned.validate(1, 5).is_ok());
        assert_eq!(
            cloned.validate(2, 5),
            Err(HandleError::AccountMismatch {
                expected: 1,
                actual: 2
            })
        );
        assert_eq!(
            cloned.validate(1, 6),
            Err(HandleError::StaleSessionEpoch {
                expected: 5,
                actual: 6
            })
        );
    }
}
