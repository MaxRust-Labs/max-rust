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
        let tx = &self.shared.cmd_tx;
        let _ = tx.send(ActorCommand::Shutdown).await;
        tx.closed().await;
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
}
