pub mod auth;
pub mod calls;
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
    pub fn reconnect(&self) {
        let _ = self.shared.cmd_tx.try_send(ActorCommand::Reconnect);
    }

    /// Alias for `reconnect()` for immediate network-change recovery.
    pub fn reconnect_now(&self) {
        self.reconnect();
    }

    /// Gracefully shut down the client background actor.
    pub async fn shutdown(&self) {
        self.shared.shutting_down.store(true, Ordering::SeqCst);
        self.shared.session_epoch.fetch_add(1, Ordering::SeqCst);
        let tx = &self.shared.cmd_tx;
        let _ = tx.send(ActorCommand::Shutdown).await;
        tx.closed().await;
    }

    pub fn session_epoch(&self) -> u64 {
        self.shared.session_epoch.load(Ordering::SeqCst)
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

    #[cfg(feature = "sqlite")]
    pub fn sqlite(&self) -> Option<&crate::store::SqliteStore> {
        self.shared.sqlite.as_ref()
    }

    /// Reconcile chats, folders, and an optional active chat snapshot after broadcast lag or reconnect,
    /// respecting Komet's 2-minute settle window before marking missing settled rows deleted.
    /// Retries retryable folder/chat-info failures once and returns an error if any step fails.
    pub async fn reconcile_after_lag(&self, active_chat_id: Option<i64>) -> Result<(), ClientError> {
        #[cfg(feature = "sqlite")]
        use std::collections::HashSet;
        use max_core::{Clock, SystemClock};

        let mut first_err: Option<ClientError> = None;

        let sync = self.shared.cache.read().unwrap().folder_sync;
        let folders_res = match self.folders().list(sync).await {
            Err(err) if err.is_retryable() => self.folders().list(sync).await,
            other => other,
        };
        match folders_res {
            Ok(_f_resp) => {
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
                Ok(_info_resp) => {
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
                .history(chat_id, now_ms.saturating_add(60_000), 50, 0)
                .await?;
            #[cfg(feature = "sqlite")]
            if let (Some(oldest), Some(newest)) = (
                _resp.messages.iter().map(|m| m.time).min(),
                _resp.messages.iter().map(|m| m.time).max(),
            ) {
                let remote_ids: HashSet<i64> = _resp.messages.iter().map(|m| m.id).collect();
                let settled_before = now_ms.saturating_sub(120_000);
                if let Some(sqlite) = &self.shared.sqlite {
                    let local_rows = sqlite
                        .list_messages_in_time_range(chat_id, oldest, newest)
                        .await?;
                    let missing_ids: Vec<i64> = local_rows
                        .into_iter()
                        .filter(|cm| {
                            cm.msg.id != 0
                                && matches!(cm.status, crate::cache::SendStatus::Sent)
                                && cm.deleted_remotely_at.is_none()
                                && cm.msg.time >= oldest
                                && cm.msg.time < settled_before
                                && !remote_ids.contains(&cm.msg.id)
                        })
                        .map(|cm| cm.msg.id)
                        .collect();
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
