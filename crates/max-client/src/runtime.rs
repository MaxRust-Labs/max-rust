use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use max_core::{
    Clock, MobileSession, SessionAction, SessionEvent, SessionRecord, SessionState, SystemClock,
};
use max_proto::payload::{
    AuthConfirmResponse, AuthLoginCheckPasswordResponse, AuthRequestResponse, AuthResponse,
    LoginResponse,
};
use max_proto::{Opcode, Packet};
use tokio::sync::{broadcast, mpsc, oneshot};
use tracing::{debug, info, warn};

use crate::cache::ClientCache;
#[cfg(feature = "sqlite")]
use crate::cache::{CachedMessage, SendStatus};
use crate::config::ClientConfig;
use crate::error::ClientError;
#[cfg(feature = "sqlite")]
use crate::store::{OutboxStatus, SqliteStore};
use crate::transport::{BoxedTransport, BoxedWriter, TransportConnector};
use crate::update::{ConnectionState, Update};
use crate::MaxClient;

struct AbortOnDrop(Option<tokio::task::AbortHandle>);
impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        if let Some(handle) = self.0.take() {
            handle.abort();
        }
    }
}

pub(crate) enum ActorCommand {
    RawRpc {
        opcode: Opcode,
        payload: Vec<u8>,
        reply: oneshot::Sender<Result<Packet, ClientError>>,
        timeout: Duration,
    },
    Ping {
        interactive: Option<bool>,
        reply: oneshot::Sender<Result<u16, ClientError>>,
        timeout: Duration,
    },
    RequestAuthCode {
        phone: String,
        resend: bool,
        now_ms: i64,
        reply: oneshot::Sender<Result<AuthRequestResponse, ClientError>>,
        timeout: Duration,
    },
    VerifyAuthCode {
        code: String,
        reply: oneshot::Sender<Result<AuthResponse, ClientError>>,
        timeout: Duration,
    },
    VerifyAuthPassword {
        password: String,
        reply: oneshot::Sender<Result<AuthLoginCheckPasswordResponse, ClientError>>,
        timeout: Duration,
    },
    ConfirmRegistration {
        first_name: String,
        last_name: Option<String>,
        reply: oneshot::Sender<Result<AuthConfirmResponse, ClientError>>,
        timeout: Duration,
    },
    Login {
        interactive: bool,
        reply: oneshot::Sender<Result<LoginResponse, ClientError>>,
        timeout: Duration,
    },
    Reconnect,
    Shutdown,
}

pub(crate) struct SharedState {
    pub(crate) host: String,
    pub(crate) request_timeout: Duration,
    pub(crate) preserve_deleted_messages: bool,
    pub(crate) cache: Arc<RwLock<ClientCache>>,
    pub(crate) record: Arc<RwLock<SessionRecord>>,
    pub(crate) connection_state: Arc<RwLock<ConnectionState>>,
    #[cfg(feature = "sqlite")]
    pub(crate) sqlite: Option<SqliteStore>,
    pub(crate) updates_tx: broadcast::Sender<Update>,
    pub(crate) cmd_tx: mpsc::Sender<ActorCommand>,
    pub(crate) session_epoch: AtomicU64,
    pub(crate) transport_generation: AtomicU64,
    pub(crate) range_deleted_chats: Arc<RwLock<std::collections::HashSet<i64>>>,
    pub(crate) shutting_down: AtomicBool,
    pub(crate) reconnect_pending: AtomicBool,
    pub(crate) reconnect_notify: tokio::sync::Notify,
    #[cfg(feature = "sqlite")]
    pub(crate) outbox_flushing: AtomicBool,
    #[cfg(feature = "media")]
    pub(crate) http: Option<reqwest::Client>,
}

struct PendingRpc {
    opcode: Opcode,
    reply: oneshot::Sender<Result<Packet, ClientError>>,
    deadline: Instant,
}

enum LifecycleWaiter {
    Ping(oneshot::Sender<Result<u16, ClientError>>),
    AuthRequest(oneshot::Sender<Result<AuthRequestResponse, ClientError>>),
    AuthVerify(oneshot::Sender<Result<AuthResponse, ClientError>>),
    AuthPassword(oneshot::Sender<Result<AuthLoginCheckPasswordResponse, ClientError>>),
    AuthConfirm(oneshot::Sender<Result<AuthConfirmResponse, ClientError>>),
    Login(oneshot::Sender<Result<LoginResponse, ClientError>>),
}

impl LifecycleWaiter {
    fn fail(self, err: ClientError) {
        match self {
            Self::Ping(tx) => {
                let _ = tx.send(Err(err));
            }
            Self::AuthRequest(tx) => {
                let _ = tx.send(Err(err));
            }
            Self::AuthVerify(tx) => {
                let _ = tx.send(Err(err));
            }
            Self::AuthPassword(tx) => {
                let _ = tx.send(Err(err));
            }
            Self::AuthConfirm(tx) => {
                let _ = tx.send(Err(err));
            }
            Self::Login(tx) => {
                let _ = tx.send(Err(err));
            }
        }
    }
}

struct PendingLifecycle {
    opcode: Opcode,
    waiter: LifecycleWaiter,
    deadline: Instant,
}

#[cfg(feature = "sqlite")]
enum DbWriteOp {
    LoggedIn {
        resp: Box<LoginResponse>,
        my_id: i64,
        shared: Arc<SharedState>,
        ack: oneshot::Sender<()>,
    },
    IncomingMessage {
        chat_id: i64,
        chat: Option<Box<max_proto::payload::Chat>>,
        msg: Box<max_proto::payload::Message>,
    },
    MessagesDeleted {
        chat_id: i64,
        ids: Vec<i64>,
        preserve: bool,
        deleted_at_ms: i64,
    },
    MessagesDeletedRange {
        chat_id: i64,
        post_id: i64,
        start_time: i64,
        end_time: i64,
        preserve: bool,
        deleted_at_ms: i64,
    },
    PinnedStateUpdated {
        state: Box<max_proto::payload::PinnedMessagesState>,
    },
    ReactionsChanged {
        notif: max_proto::payload::NotifMsgReactionsChanged,
    },
    ReactionInfo {
        chat_id: i64,
        message_id: i64,
        info: Box<max_proto::payload::MessageReactionInfo>,
    },
    ChatUpdated {
        chat: Box<max_proto::payload::Chat>,
    },
    ReadMark {
        chat_id: i64,
        my_id: i64,
        user_id: i64,
        mark_ms: i64,
        unread: i32,
    },
    FoldersUpdated {
        notif: max_proto::payload::NotifFolders,
    },
    CallHistoryUpdated {
        calls: Vec<max_proto::payload::CallHistoryEntry>,
    },
}

#[cfg(feature = "sqlite")]
pub(crate) fn map_storage_error(
    shared: &SharedState,
    operation: &str,
    err: max_core::StoreError,
) -> ClientError {
    let err_msg = err.to_string();
    warn!(operation, error = %err_msg, "sqlite storage operation failed");
    let _ = shared.updates_tx.send(Update::StorageError {
        operation: operation.to_owned(),
        error: err_msg,
    });
    ClientError::Store(err)
}

#[cfg(feature = "sqlite")]
pub(crate) fn report_storage_error<T>(
    shared: &SharedState,
    operation: &str,
    res: Result<T, max_core::StoreError>,
) {
    if let Err(err) = res {
        let _ = map_storage_error(shared, operation, err);
    }
}

#[cfg(feature = "sqlite")]
fn spawn_db_writer(
    sqlite: SqliteStore,
    capacity: usize,
    shared: Arc<SharedState>,
) -> (mpsc::Sender<DbWriteOp>, tokio::task::JoinHandle<()>) {
    let (tx, mut rx) = mpsc::channel::<DbWriteOp>(capacity);
    let handle = tokio::spawn(async move {
        while let Some(op) = rx.recv().await {
            match op {
                DbWriteOp::LoggedIn {
                    resp,
                    my_id,
                    shared: login_shared,
                    ack,
                } => {
                    if my_id != 0 {
                        report_storage_error(
                            &shared,
                            "set_sync_marker(my_id)",
                            sqlite.set_sync_marker("my_id", &my_id.to_string()).await,
                        );
                    }
                    if let Some(profile) = &resp.profile {
                        if profile.contact.id != 0 {
                            report_storage_error(
                                &shared,
                                "upsert_contact(profile)",
                                sqlite.upsert_contact(&profile.contact).await,
                            );
                        }
                    }
                    report_storage_error(
                        &shared,
                        "upsert_contacts",
                        sqlite.upsert_contacts(&resp.contacts).await,
                    );
                    report_storage_error(
                        &shared,
                        "upsert_chats",
                        sqlite.upsert_chats(&resp.chats).await,
                    );
                    for (&cid, msgs) in &resp.messages {
                        let batch: Vec<CachedMessage> = msgs
                            .iter()
                            .map(|m| CachedMessage::sent(m.clone()))
                            .collect();
                        report_storage_error(
                            &shared,
                            "upsert_messages_batch",
                            sqlite
                                .upsert_messages_batch(
                                    cid,
                                    &batch,
                                    SqliteStore::DEFAULT_WRITE_BATCH_SIZE,
                                )
                                .await,
                        );
                    }
                    let sqlite_clone = sqlite.clone();
                    tokio::spawn(async move {
                        flush_due_outbox(sqlite_clone, login_shared).await;
                    });
                    let _ = ack.send(());
                }
                DbWriteOp::IncomingMessage { chat_id, chat, msg } => {
                    if let Some(chat) = chat {
                        report_storage_error(
                            &shared,
                            "upsert_chat",
                            sqlite.upsert_chat(&chat).await,
                        );
                    }
                    report_storage_error(
                        &shared,
                        "upsert_message",
                        sqlite
                            .upsert_message(chat_id, &CachedMessage::sent(*msg))
                            .await,
                    );
                }
                DbWriteOp::MessagesDeleted {
                    chat_id,
                    ids,
                    preserve,
                    deleted_at_ms,
                } => {
                    if preserve {
                        report_storage_error(
                            &shared,
                            "mark_messages_deleted_remotely",
                            sqlite
                                .mark_messages_deleted_remotely(chat_id, &ids, deleted_at_ms)
                                .await,
                        );
                    } else {
                        report_storage_error(
                            &shared,
                            "delete_messages",
                            sqlite.delete_messages(chat_id, &ids).await,
                        );
                    }
                }
                DbWriteOp::MessagesDeletedRange {
                    chat_id,
                    post_id,
                    start_time,
                    end_time,
                    preserve,
                    deleted_at_ms,
                } => {
                    report_storage_error(
                        &shared,
                        "delete_message_range",
                        sqlite
                            .delete_message_range(
                                chat_id,
                                post_id,
                                start_time,
                                end_time,
                                preserve,
                                deleted_at_ms,
                            )
                            .await,
                    );
                }
                DbWriteOp::PinnedStateUpdated { state } => {
                    report_storage_error(
                        &shared,
                        "upsert_pinned_state",
                        sqlite.upsert_pinned_state(&state).await,
                    );
                }
                DbWriteOp::ReactionsChanged { notif } => {
                    report_storage_error(
                        &shared,
                        "apply_reactions_changed",
                        sqlite.apply_reactions_changed(&notif).await,
                    );
                }
                DbWriteOp::ReactionInfo {
                    chat_id,
                    message_id,
                    info,
                } => {
                    report_storage_error(
                        &shared,
                        "update_message_reaction_info",
                        sqlite
                            .update_message_reaction_info(chat_id, message_id, Some(&info))
                            .await,
                    );
                }
                DbWriteOp::ChatUpdated { chat } => {
                    report_storage_error(&shared, "upsert_chat", sqlite.upsert_chat(&chat).await);
                }
                DbWriteOp::ReadMark {
                    chat_id,
                    my_id,
                    user_id,
                    mark_ms,
                    unread,
                } => {
                    report_storage_error(
                        &shared,
                        "update_chat_read_mark",
                        sqlite
                            .update_chat_read_mark_for_account(
                                chat_id, my_id, user_id, mark_ms, unread,
                            )
                            .await,
                    );
                }
                DbWriteOp::FoldersUpdated { notif } => {
                    report_storage_error(
                        &shared,
                        "save_folders",
                        sqlite
                            .save_folders(notif.folder_sync, &notif.folders, &notif.folders_order)
                            .await,
                    );
                }
                DbWriteOp::CallHistoryUpdated { calls } => {
                    report_storage_error(
                        &shared,
                        "upsert_call_history",
                        sqlite.upsert_call_history(&calls).await,
                    );
                }
            }
        }
    });
    (tx, handle)
}

pub(crate) async fn spawn_client(
    config: ClientConfig,
    record: SessionRecord,
    connector: Arc<dyn TransportConnector>,
    auto_login: bool,
) -> Result<MaxClient, ClientError> {
    let capacity = config.resource_profile.capacity();
    let (cmd_tx, cmd_rx) = mpsc::channel(capacity);
    let (updates_tx, _) = broadcast::channel(capacity);
    let (ready_tx, ready_rx) = oneshot::channel();

    let mut session = match config.integrity {
        Some(baseline) => MobileSession::with_integrity(record.clone(), baseline),
        None => MobileSession::new(record.clone()),
    };
    let _ = &mut session;

    #[cfg_attr(not(feature = "sqlite"), allow(unused_mut))]
    let mut initial_cache = ClientCache {
        message_limit: Some(capacity),
        ..Default::default()
    };
    #[cfg(feature = "sqlite")]
    if let Some(sqlite) = &config.sqlite {
        if let Err(err) = sqlite.hydrate_cache(&mut initial_cache, 100).await {
            warn!(error = %err, "failed to hydrate cache from SqliteStore");
        } else {
            initial_cache.collect_all_unknown_contacts();
        }
    }

    let shared = Arc::new(SharedState {
        host: config.endpoint.host.clone(),
        request_timeout: config.request_timeout,
        preserve_deleted_messages: config.preserve_deleted_messages,
        cache: Arc::new(RwLock::new(initial_cache)),
        record: Arc::new(RwLock::new(record)),
        connection_state: Arc::new(RwLock::new(ConnectionState::Connecting)),
        #[cfg(feature = "sqlite")]
        sqlite: config.sqlite.clone(),
        updates_tx,
        cmd_tx,
        session_epoch: AtomicU64::new(1),
        transport_generation: AtomicU64::new(0),
        range_deleted_chats: Arc::new(RwLock::new(std::collections::HashSet::new())),
        shutting_down: AtomicBool::new(false),
        reconnect_pending: AtomicBool::new(false),
        reconnect_notify: tokio::sync::Notify::new(),
        #[cfg(feature = "sqlite")]
        outbox_flushing: AtomicBool::new(false),
        #[cfg(feature = "media")]
        http: reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(Duration::from_secs(60))
            .redirect(reqwest::redirect::Policy::limited(5))
            .build()
            .ok(),
    });

    #[cfg(feature = "sqlite")]
    let (db_tx, db_handle) = match config
        .sqlite
        .clone()
        .map(|s| spawn_db_writer(s, capacity, Arc::clone(&shared)))
    {
        Some((tx, handle)) => (Some(tx), Some(handle)),
        None => (None, None),
    };

    let rt = ActorRuntime {
        config,
        session,
        shared: Arc::clone(&shared),
        auto_login,
        pending_rpc: HashMap::new(),
        pending_lifecycle: Vec::new(),
        initial_ready: Some(ready_tx),
        #[cfg(feature = "sqlite")]
        db_tx,
        #[cfg(feature = "sqlite")]
        db_handle,
    };
    let duration = rt
        .config
        .endpoint
        .connect_timeout
        .saturating_add(rt.config.request_timeout);
    let task = tokio::spawn(run_actor(rt, connector, cmd_rx));
    let mut guard = AbortOnDrop(Some(task.abort_handle()));
    let ready = tokio::time::timeout(duration, ready_rx)
        .await
        .map_err(|_| ClientError::Timeout {
            opcode: Opcode::SessionInit,
            duration,
        })?;
    match ready {
        Ok(Ok(())) => {
            guard.0.take();
            Ok(MaxClient::from_shared(shared))
        }
        Ok(Err(err)) => Err(err),
        Err(_) => Err(ClientError::Disconnected),
    }
}

enum LoopOutcome {
    Shutdown,
    SessionExpired,
    Reconnect { immediate: bool, reason: String },
}

struct ActorRuntime {
    config: ClientConfig,
    session: MobileSession,
    shared: Arc<SharedState>,
    auto_login: bool,
    pending_rpc: HashMap<u16, PendingRpc>,
    pending_lifecycle: Vec<(Opcode, PendingLifecycle)>,
    initial_ready: Option<oneshot::Sender<Result<(), ClientError>>>,
    #[cfg(feature = "sqlite")]
    db_tx: Option<mpsc::Sender<DbWriteOp>>,
    #[cfg(feature = "sqlite")]
    db_handle: Option<tokio::task::JoinHandle<()>>,
}

impl ActorRuntime {
    #[cfg(feature = "sqlite")]
    async fn flush_db_writer(&mut self) {
        drop(self.db_tx.take());
        if let Some(handle) = self.db_handle.take() {
            drop(tokio::time::timeout(Duration::from_secs(5), handle).await);
        }
    }

    fn set_connection_state(&self, state: ConnectionState) {
        *self.shared.connection_state.write().unwrap() = state.clone();
        let _ = self.shared.updates_tx.send(Update::ConnectionState(state));
    }

    fn fail_all_pending_disconnected(&mut self) {
        for (_, pending) in self.pending_rpc.drain() {
            let _ = pending.reply.send(Err(ClientError::Disconnected));
        }
        for (_, item) in self.pending_lifecycle.drain(..) {
            item.waiter.fail(ClientError::Disconnected);
        }
    }

    fn fail_all_pending_session_expired(&mut self) {
        for (_, pending) in self.pending_rpc.drain() {
            let _ = pending.reply.send(Err(ClientError::SessionExpired));
        }
        for (_, item) in self.pending_lifecycle.drain(..) {
            item.waiter.fail(ClientError::SessionExpired);
        }
        if let Some(tx) = self.initial_ready.take() {
            let _ = tx.send(Err(ClientError::SessionExpired));
        }
    }

    fn sweep_expired(&mut self, now: Instant) {
        self.pending_rpc.retain(|_, p| !p.reply.is_closed());
        let expired_seqs: Vec<u16> = self
            .pending_rpc
            .iter()
            .filter(|(_, p)| p.deadline <= now)
            .map(|(&seq, _)| seq)
            .collect();
        for seq in expired_seqs {
            if let Some(p) = self.pending_rpc.remove(&seq) {
                let dur = self.config.request_timeout;
                let _ = p.reply.send(Err(ClientError::Timeout {
                    opcode: p.opcode,
                    duration: dur,
                }));
            }
        }

        let mut remaining = Vec::with_capacity(self.pending_lifecycle.len());
        for (op, item) in self.pending_lifecycle.drain(..) {
            if item.deadline <= now {
                item.waiter.fail(ClientError::Timeout {
                    opcode: item.opcode,
                    duration: self.config.request_timeout,
                });
            } else {
                remaining.push((op, item));
            }
        }
        self.pending_lifecycle = remaining;
    }

    fn take_lifecycle(&mut self, opcode: Opcode) -> Option<LifecycleWaiter> {
        let pos = self
            .pending_lifecycle
            .iter()
            .position(|(op, _)| *op == opcode)?;
        Some(self.pending_lifecycle.remove(pos).1.waiter)
    }

    fn sync_record(&self) {
        *self.shared.record.write().unwrap() = self.session.record().clone();
    }
}

async fn run_actor(
    mut rt: ActorRuntime,
    connector: Arc<dyn TransportConnector>,
    mut cmd_rx: mpsc::Receiver<ActorCommand>,
) {
    let mut backoff_idx = 0usize;
    let mut attempts = 0usize;

    loop {
        rt.set_connection_state(ConnectionState::Connecting);
        let connect_res = tokio::select! {
            res = tokio::time::timeout(rt.config.endpoint.connect_timeout, connector.connect()) => {
                Some(res.unwrap_or_else(|_| Err(std::io::Error::from(std::io::ErrorKind::TimedOut).into())))
            },
            cmd = cmd_rx.recv() => {
                match cmd {
                    None | Some(ActorCommand::Shutdown) => {
                        if let Some(tx) = rt.initial_ready.take() {
                            let _ = tx.send(Err(ClientError::Disconnected));
                        }
                        #[cfg(feature = "sqlite")]
                        rt.flush_db_writer().await;
                        rt.set_connection_state(ConnectionState::Disconnected);
                        return;
                    }
                    Some(ActorCommand::Reconnect) => {
                        rt.shared.reconnect_pending.store(false, Ordering::SeqCst);
                        None
                    }
                    Some(other) => {
                        reject_command(other, ClientError::Disconnected);
                        None
                    }
                }
            }
        };

        let transport = match connect_res {
            Some(Ok(t)) => t,
            Some(Err(err)) => {
                let reason = err.to_string();
                warn!(%reason, "transport connect failed");
                if let Some(tx) = rt.initial_ready.take() {
                    let _ = tx.send(Err(ClientError::Transport(err)));
                    rt.set_connection_state(ConnectionState::Disconnected);
                    return;
                }
                if rt.shared.shutting_down.load(Ordering::SeqCst)
                    || !rt.config.auto_reconnect
                    || rt
                        .config
                        .max_reconnect_attempts
                        .is_some_and(|max| attempts >= max)
                {
                    #[cfg(feature = "sqlite")]
                    rt.flush_db_writer().await;
                    rt.set_connection_state(ConnectionState::Disconnected);
                    return;
                }
                attempts += 1;
                let delay = rt
                    .config
                    .reconnect_backoff
                    .get(backoff_idx)
                    .copied()
                    .unwrap_or(Duration::from_secs(1));
                if !rt.config.reconnect_backoff.is_empty() {
                    backoff_idx = (backoff_idx + 1).min(rt.config.reconnect_backoff.len() - 1);
                }
                if !wait_backoff(&rt, delay, reason, &mut cmd_rx, &mut backoff_idx).await {
                    #[cfg(feature = "sqlite")]
                    rt.flush_db_writer().await;
                    rt.set_connection_state(ConnectionState::Disconnected);
                    return;
                }
                continue;
            }
            None => continue,
        };

        let outcome =
            run_single_connection(transport, &mut rt, &mut cmd_rx, &mut backoff_idx).await;
        if matches!(
            *rt.shared.connection_state.read().unwrap(),
            ConnectionState::Connected
        ) {
            attempts = 0;
        }
        rt.session.on_disconnected();

        match outcome {
            LoopOutcome::Shutdown => {
                rt.fail_all_pending_disconnected();
                if let Some(tx) = rt.initial_ready.take() {
                    let _ = tx.send(Err(ClientError::Disconnected));
                }
                #[cfg(feature = "sqlite")]
                rt.flush_db_writer().await;
                rt.set_connection_state(ConnectionState::Disconnected);
                return;
            }
            LoopOutcome::SessionExpired => {
                rt.fail_all_pending_session_expired();
                #[cfg(feature = "sqlite")]
                rt.flush_db_writer().await;
                rt.set_connection_state(ConnectionState::Disconnected);
                return;
            }
            LoopOutcome::Reconnect { immediate, reason } => {
                rt.fail_all_pending_disconnected();
                if let Some(tx) = rt.initial_ready.take() {
                    let _ = tx.send(Err(ClientError::Disconnected));
                    #[cfg(feature = "sqlite")]
                    rt.flush_db_writer().await;
                    rt.set_connection_state(ConnectionState::Disconnected);
                    return;
                }
                if rt.shared.shutting_down.load(Ordering::SeqCst)
                    || !rt.config.auto_reconnect
                    || rt
                        .config
                        .max_reconnect_attempts
                        .is_some_and(|max| attempts >= max)
                {
                    #[cfg(feature = "sqlite")]
                    rt.flush_db_writer().await;
                    rt.set_connection_state(ConnectionState::Disconnected);
                    return;
                }
                if immediate || rt.shared.reconnect_pending.swap(false, Ordering::SeqCst) {
                    backoff_idx = 0;
                    continue;
                }
                attempts += 1;
                let delay = rt
                    .config
                    .reconnect_backoff
                    .get(backoff_idx)
                    .copied()
                    .unwrap_or(Duration::from_secs(1));
                if !rt.config.reconnect_backoff.is_empty() {
                    backoff_idx = (backoff_idx + 1).min(rt.config.reconnect_backoff.len() - 1);
                }
                if !wait_backoff(&rt, delay, reason, &mut cmd_rx, &mut backoff_idx).await {
                    #[cfg(feature = "sqlite")]
                    rt.flush_db_writer().await;
                    rt.set_connection_state(ConnectionState::Disconnected);
                    return;
                }
            }
        }
    }
}

fn reject_command(cmd: ActorCommand, reason: ClientError) {
    match cmd {
        ActorCommand::RawRpc { reply, .. } => {
            let _ = reply.send(Err(reason));
        }
        ActorCommand::Ping { reply, .. } => {
            let _ = reply.send(Err(reason));
        }
        ActorCommand::RequestAuthCode { reply, .. } => {
            let _ = reply.send(Err(reason));
        }
        ActorCommand::VerifyAuthCode { reply, .. } => {
            let _ = reply.send(Err(reason));
        }
        ActorCommand::VerifyAuthPassword { reply, .. } => {
            let _ = reply.send(Err(reason));
        }
        ActorCommand::ConfirmRegistration { reply, .. } => {
            let _ = reply.send(Err(reason));
        }
        ActorCommand::Login { reply, .. } => {
            let _ = reply.send(Err(reason));
        }
        ActorCommand::Reconnect | ActorCommand::Shutdown => {}
    }
}

async fn wait_backoff(
    rt: &ActorRuntime,
    delay: Duration,
    reason: String,
    cmd_rx: &mut mpsc::Receiver<ActorCommand>,
    backoff_idx: &mut usize,
) -> bool {
    rt.set_connection_state(ConnectionState::Reconnecting {
        delay,
        reason: reason.clone(),
    });
    if rt.shared.shutting_down.load(Ordering::SeqCst) {
        return false;
    }
    if rt.shared.reconnect_pending.swap(false, Ordering::SeqCst) {
        *backoff_idx = 0;
        return true;
    }
    let sleep = tokio::time::sleep(delay);
    tokio::pin!(sleep);
    loop {
        tokio::select! {
            _ = &mut sleep => return !rt.shared.shutting_down.load(Ordering::SeqCst),
            _ = rt.shared.reconnect_notify.notified() => {
                if rt.shared.shutting_down.load(Ordering::SeqCst) {
                    return false;
                }
                if rt.shared.reconnect_pending.swap(false, Ordering::SeqCst) {
                    *backoff_idx = 0;
                    return true;
                }
            }
            cmd = cmd_rx.recv() => {
                match cmd {
                    None | Some(ActorCommand::Shutdown) => return false,
                    Some(ActorCommand::Reconnect) => {
                        rt.shared.reconnect_pending.store(false, Ordering::SeqCst);
                        *backoff_idx = 0;
                        return !rt.shared.shutting_down.load(Ordering::SeqCst);
                    }
                    Some(other) => reject_command(other, ClientError::Disconnected),
                }
            }
        }
    }
}

async fn run_single_connection(
    transport: BoxedTransport,
    rt: &mut ActorRuntime,
    cmd_rx: &mut mpsc::Receiver<ActorCommand>,
    backoff_idx: &mut usize,
) -> LoopOutcome {
    rt.shared
        .transport_generation
        .fetch_add(1, Ordering::SeqCst);
    let mut dead_socket = max_core::DeadSocketTracker::new();
    let conn_start = Instant::now();
    let dead_socket_timeout_ms = (rt
        .config
        .keepalive_interval
        .saturating_mul(2)
        .max(rt.config.request_timeout))
    .as_millis() as u64;
    let mut reader = transport.reader;
    let mut writer = transport.writer;

    match rt.session.on_connected() {
        Ok(actions) => {
            dead_socket.record_send(conn_start.elapsed().as_millis() as u64);
            if let Some(outcome) = execute_actions(actions, rt, &mut writer, backoff_idx).await {
                let _ = tokio::time::timeout(rt.config.request_timeout, writer.shutdown()).await;
                return outcome;
            }
        }
        Err(err) => {
            let _ = tokio::time::timeout(rt.config.request_timeout, writer.shutdown()).await;
            return LoopOutcome::Reconnect {
                immediate: false,
                reason: err.to_string(),
            };
        }
    }

    let keepalive = rt.config.keepalive_interval.max(Duration::from_secs(1));
    let mut ping_interval = tokio::time::interval(keepalive);
    ping_interval.tick().await;

    let sweep_period = rt
        .config
        .request_timeout
        .min(Duration::from_secs(10))
        .div_f32(2.0)
        .max(Duration::from_millis(25));
    let mut sweep_interval = tokio::time::interval(sweep_period);
    sweep_interval.tick().await;
    let mut outbox_interval = tokio::time::interval(Duration::from_secs(5));
    outbox_interval.tick().await;
    let handshake = tokio::time::sleep(rt.config.request_timeout);
    tokio::pin!(handshake);

    loop {
        tokio::select! {
            _ = &mut handshake, if !matches!(*rt.shared.connection_state.read().unwrap(), ConnectionState::Connected) => {
                if let Some(tx) = rt.initial_ready.take() {
                    let _ = tx.send(Err(ClientError::Timeout {
                        opcode: Opcode::SessionInit, duration: rt.config.request_timeout,
                    }));
                }
                return LoopOutcome::Reconnect { immediate: false, reason: "handshake timed out".into() };
            }

            pkt_res = reader.recv_packet() => {
                match pkt_res {
                    Ok(pkt) => {
                        dead_socket.record_recv();
                        match rt.session.on_packet(pkt) {
                            Ok(actions) => {
                                if let Some(outcome) = execute_actions(actions, rt, &mut writer, backoff_idx).await {
                                    let _ = tokio::time::timeout(rt.config.request_timeout, writer.shutdown()).await;
                                    return outcome;
                                }
                            }
                            Err(_) => {
                                warn!("failed to process incoming packet");
                                let _ = rt.shared.updates_tx.send(Update::Error {
                                    opcode: None,
                                    error: "malformed incoming packet".into(),
                                    api_error: None,
                                });
                            }
                        }
                    }
                    Err(err) => {
                        let reason = err.to_string();
                        warn!(%reason, "read error, will reconnect");
                        let _ = tokio::time::timeout(rt.config.request_timeout, writer.shutdown()).await;
                        return LoopOutcome::Reconnect {
                            immediate: false,
                            reason,
                        };
                    }
                }
            }

            _ = rt.shared.reconnect_notify.notified() => {
                if rt.shared.shutting_down.load(Ordering::SeqCst) {
                    if let Err(err) = tokio::time::timeout(rt.config.request_timeout, writer.shutdown()).await {
                        debug!(%err, "writer shutdown timed out");
                    }
                    return LoopOutcome::Shutdown;
                }
                if rt.shared.reconnect_pending.swap(false, Ordering::SeqCst) {
                    if let Err(err) = tokio::time::timeout(rt.config.request_timeout, writer.shutdown()).await {
                        debug!(%err, "writer shutdown timed out on reconnect");
                    }
                    return LoopOutcome::Reconnect {
                        immediate: true,
                        reason: "manual reconnect".to_owned(),
                    };
                }
            }

            maybe_cmd = cmd_rx.recv() => {
                let Some(cmd) = maybe_cmd else {
                    let _ = tokio::time::timeout(rt.config.request_timeout, writer.shutdown()).await;
                    return LoopOutcome::Shutdown;
                };
                match cmd {
                    ActorCommand::Shutdown => {
                        let _ = tokio::time::timeout(rt.config.request_timeout, writer.shutdown()).await;
                        return LoopOutcome::Shutdown;
                    }
                    ActorCommand::Reconnect => {
                        rt.shared.reconnect_pending.store(false, Ordering::SeqCst);
                        let _ = tokio::time::timeout(rt.config.request_timeout, writer.shutdown()).await;
                        return LoopOutcome::Reconnect {
                            immediate: true,
                            reason: "manual reconnect".to_owned(),
                        };
                    }
                    other => {
                        dead_socket.record_send(conn_start.elapsed().as_millis() as u64);
                        if let Some(outcome) = handle_actor_command(other, rt, &mut writer, backoff_idx).await {
                            let _ = tokio::time::timeout(rt.config.request_timeout, writer.shutdown()).await;
                            return outcome;
                        }
                    }
                }
            }

            _ = ping_interval.tick() => {
                if rt.session.state() == SessionState::LoggedIn {
                    debug!("sending keepalive PING");
                    dead_socket.record_send(conn_start.elapsed().as_millis() as u64);
                    if let Ok(actions) = rt.session.request_ping(Some(true)) {
                        if let Some(outcome) = execute_actions(actions, rt, &mut writer, backoff_idx).await {
                            let _ = tokio::time::timeout(rt.config.request_timeout, writer.shutdown()).await;
                            return outcome;
                        }
                    }
                }
            }

            _ = sweep_interval.tick() => {
                rt.sweep_expired(Instant::now());
                if rt.session.state() == SessionState::LoggedIn
                    && dead_socket.is_dead(
                        conn_start.elapsed().as_millis() as u64,
                        dead_socket_timeout_ms,
                    )
                {
                    warn!("dead socket detected (no recv since first send)");
                    if let Err(err) =
                        tokio::time::timeout(rt.config.request_timeout, writer.shutdown()).await
                    {
                        debug!(%err, "writer shutdown timed out on dead socket");
                    }
                    return LoopOutcome::Reconnect {
                        immediate: false,
                        reason: "dead socket timeout".to_owned(),
                    };
                }
            }

            _ = outbox_interval.tick(), if cfg!(feature = "sqlite") && rt.session.state() == SessionState::LoggedIn => {
                spawn_outbox_flush(&rt.shared);
            }
        }
    }
}

fn spawn_outbox_flush(shared: &Arc<SharedState>) {
    #[cfg(feature = "sqlite")]
    if let Some(sqlite) = shared.sqlite.clone() {
        let shared_clone = Arc::clone(shared);
        tokio::spawn(async move {
            flush_due_outbox(sqlite, shared_clone).await;
        });
    }
    #[cfg(not(feature = "sqlite"))]
    let _ = shared;
}

async fn handle_actor_command(
    cmd: ActorCommand,
    rt: &mut ActorRuntime,
    writer: &mut BoxedWriter,
    backoff_idx: &mut usize,
) -> Option<LoopOutcome> {
    if rt.pending_rpc.len() + rt.pending_lifecycle.len() >= rt.config.resource_profile.capacity() {
        reject_command(cmd, ClientError::Overloaded);
        return None;
    }
    match cmd {
        ActorCommand::RawRpc {
            opcode,
            payload,
            reply,
            timeout,
        } => {
            if reply.is_closed() {
                return None;
            }
            let (seq, pkt) = match rt.session.build_raw_rpc_packet(opcode, payload) {
                Ok(v) => v,
                Err(err) => {
                    let _ = reply.send(Err(ClientError::Core(err)));
                    return None;
                }
            };
            rt.pending_rpc.insert(
                seq,
                PendingRpc {
                    opcode,
                    reply,
                    deadline: Instant::now() + timeout,
                },
            );
            if let Err(err) = send_with_timeout(writer, &pkt, rt.config.request_timeout).await {
                if let Some(p) = rt.pending_rpc.remove(&seq) {
                    let _ = p.reply.send(Err(ClientError::Disconnected));
                }
                return Some(LoopOutcome::Reconnect {
                    immediate: false,
                    reason: format!("write failed: {err}"),
                });
            }
            None
        }
        ActorCommand::Ping {
            interactive,
            reply,
            timeout,
        } => match rt.session.request_ping(interactive) {
            Ok(actions) => {
                rt.pending_lifecycle.push((
                    Opcode::Ping,
                    PendingLifecycle {
                        opcode: Opcode::Ping,
                        waiter: LifecycleWaiter::Ping(reply),
                        deadline: Instant::now() + timeout,
                    },
                ));
                execute_actions(actions, rt, writer, backoff_idx).await
            }
            Err(err) => {
                let _ = reply.send(Err(ClientError::Core(err)));
                None
            }
        },
        ActorCommand::RequestAuthCode {
            phone,
            resend,
            now_ms,
            reply,
            timeout,
        } => match rt.session.request_auth_code(phone, resend, now_ms) {
            Ok(actions) => {
                rt.sync_record();
                rt.pending_lifecycle.push((
                    Opcode::AuthRequest,
                    PendingLifecycle {
                        opcode: Opcode::AuthRequest,
                        waiter: LifecycleWaiter::AuthRequest(reply),
                        deadline: Instant::now() + timeout,
                    },
                ));
                execute_actions(actions, rt, writer, backoff_idx).await
            }
            Err(err) => {
                let _ = reply.send(Err(ClientError::Core(err)));
                None
            }
        },
        ActorCommand::VerifyAuthCode {
            code,
            reply,
            timeout,
        } => match rt.session.submit_auth_code(code) {
            Ok(actions) => {
                rt.pending_lifecycle.push((
                    Opcode::Auth,
                    PendingLifecycle {
                        opcode: Opcode::Auth,
                        waiter: LifecycleWaiter::AuthVerify(reply),
                        deadline: Instant::now() + timeout,
                    },
                ));
                execute_actions(actions, rt, writer, backoff_idx).await
            }
            Err(err) => {
                let _ = reply.send(Err(ClientError::Core(err)));
                None
            }
        },
        ActorCommand::VerifyAuthPassword {
            password,
            reply,
            timeout,
        } => match rt.session.submit_auth_password(password) {
            Ok(actions) => {
                rt.pending_lifecycle.push((
                    Opcode::AuthLoginCheckPassword,
                    PendingLifecycle {
                        opcode: Opcode::AuthLoginCheckPassword,
                        waiter: LifecycleWaiter::AuthPassword(reply),
                        deadline: Instant::now() + timeout,
                    },
                ));
                execute_actions(actions, rt, writer, backoff_idx).await
            }
            Err(err) => {
                let _ = reply.send(Err(ClientError::Core(err)));
                None
            }
        },
        ActorCommand::ConfirmRegistration {
            first_name,
            last_name,
            reply,
            timeout,
        } => match rt.session.confirm_registration(first_name, last_name) {
            Ok(actions) => {
                rt.pending_lifecycle.push((
                    Opcode::AuthConfirm,
                    PendingLifecycle {
                        opcode: Opcode::AuthConfirm,
                        waiter: LifecycleWaiter::AuthConfirm(reply),
                        deadline: Instant::now() + timeout,
                    },
                ));
                execute_actions(actions, rt, writer, backoff_idx).await
            }
            Err(err) => {
                let _ = reply.send(Err(ClientError::Core(err)));
                None
            }
        },
        ActorCommand::Login {
            interactive,
            reply,
            timeout,
        } => {
            rt.auto_login = true;
            match rt.session.request_login(interactive) {
                Ok(actions) => {
                    rt.pending_lifecycle.push((
                        Opcode::Login,
                        PendingLifecycle {
                            opcode: Opcode::Login,
                            waiter: LifecycleWaiter::Login(reply),
                            deadline: Instant::now() + timeout,
                        },
                    ));
                    execute_actions(actions, rt, writer, backoff_idx).await
                }
                Err(err) => {
                    let _ = reply.send(Err(ClientError::Core(err)));
                    None
                }
            }
        }
        ActorCommand::Reconnect | ActorCommand::Shutdown => None,
    }
}

async fn execute_actions(
    actions: Vec<SessionAction>,
    rt: &mut ActorRuntime,
    writer: &mut BoxedWriter,
    backoff_idx: &mut usize,
) -> Option<LoopOutcome> {
    let mut queue = actions;
    while !queue.is_empty() {
        let mut next_queue = Vec::new();
        for action in queue {
            match action {
                SessionAction::SendPacket(pkt) => {
                    if let Err(err) =
                        send_with_timeout(writer, &pkt, rt.config.request_timeout).await
                    {
                        let reason = format!("write failed: {err}");
                        warn!(%reason);
                        return Some(LoopOutcome::Reconnect {
                            immediate: false,
                            reason,
                        });
                    }
                }
                SessionAction::PersistSession(rec) => {
                    *rt.shared.record.write().unwrap() = (*rec).clone();
                    #[cfg(feature = "sqlite")]
                    let save_res = if let Some(sqlite) = &rt.shared.sqlite {
                        sqlite.save_session_async(&rec).await
                    } else {
                        rt.config.store.save(&rec)
                    };
                    #[cfg(not(feature = "sqlite"))]
                    let save_res = rt.config.store.save(&rec);
                    if let Err(err) = save_res {
                        warn!(error = %err, "failed to persist session record");
                        let _ = rt.shared.updates_tx.send(Update::StorageError {
                            operation: "save_session".to_owned(),
                            error: err.to_string(),
                        });
                    }
                }
                SessionAction::CloseAndReconnect { reason } => {
                    warn!(%reason, "session requested reconnect");
                    return Some(LoopOutcome::Reconnect {
                        immediate: false,
                        reason,
                    });
                }
                SessionAction::Event(ev) => {
                    if let Some(outcome) =
                        handle_session_event(ev, rt, &mut next_queue, backoff_idx).await
                    {
                        return Some(outcome);
                    }
                }
            }
        }
        queue = next_queue;
    }
    None
}

async fn handle_session_event(
    ev: SessionEvent,
    rt: &mut ActorRuntime,
    next_queue: &mut Vec<SessionAction>,
    backoff_idx: &mut usize,
) -> Option<LoopOutcome> {
    match ev {
        SessionEvent::Initialized(_) => {
            if rt.auto_login && rt.session.record().login_token.is_some() {
                info!("SESSION_INIT OK, sending LOGIN");
                match rt.session.request_login(true) {
                    Ok(login_actions) => next_queue.extend(login_actions),
                    Err(err) => {
                        if let Some(tx) = rt.initial_ready.take() {
                            let _ = tx.send(Err(ClientError::Core(err)));
                        }
                        return Some(LoopOutcome::Shutdown);
                    }
                }
            } else {
                *backoff_idx = 0;
                rt.set_connection_state(ConnectionState::Connected);
                if let Some(tx) = rt.initial_ready.take() {
                    let _ = tx.send(Ok(()));
                }
            }
        }
        SessionEvent::Pong { seq } => {
            if let Some(LifecycleWaiter::Ping(tx)) = rt.take_lifecycle(Opcode::Ping) {
                let _ = tx.send(Ok(seq));
            }
        }
        SessionEvent::AuthCodeRequested(resp) => {
            rt.sync_record();
            if let Some(LifecycleWaiter::AuthRequest(tx)) = rt.take_lifecycle(Opcode::AuthRequest) {
                let _ = tx.send(Ok(resp));
            }
        }
        SessionEvent::AuthVerified(resp) => {
            rt.sync_record();
            if let Some(LifecycleWaiter::AuthVerify(tx)) = rt.take_lifecycle(Opcode::Auth) {
                let _ = tx.send(Ok(resp));
            }
        }
        SessionEvent::AuthPasswordVerified(resp) => {
            rt.sync_record();
            if let Some(LifecycleWaiter::AuthPassword(tx)) =
                rt.take_lifecycle(Opcode::AuthLoginCheckPassword)
            {
                let _ = tx.send(Ok(resp));
            }
        }
        SessionEvent::AuthConfirmed(resp) => {
            rt.sync_record();
            if let Some(LifecycleWaiter::AuthConfirm(tx)) = rt.take_lifecycle(Opcode::AuthConfirm) {
                let _ = tx.send(Ok(resp));
            }
        }
        SessionEvent::LoggedIn(resp) => {
            info!("LOGIN OK");
            *backoff_idx = 0;
            rt.sync_record();
            rt.shared.cache.write().unwrap().apply_login(&resp);
            #[cfg(feature = "sqlite")]
            if let Some(db_tx) = &rt.db_tx {
                let my_id = rt.shared.cache.read().unwrap().my_id;
                let (ack_tx, ack_rx) = oneshot::channel();
                let sent = db_tx
                    .send(DbWriteOp::LoggedIn {
                        resp: resp.clone(),
                        my_id,
                        shared: Arc::clone(&rt.shared),
                        ack: ack_tx,
                    })
                    .await;
                if sent.is_ok() {
                    drop(ack_rx.await);
                }
            }
            rt.set_connection_state(ConnectionState::Connected);
            if let Some(tx) = rt.initial_ready.take() {
                let _ = tx.send(Ok(()));
            }
            if let Some(LifecycleWaiter::Login(tx)) = rt.take_lifecycle(Opcode::Login) {
                let _ = tx.send(Ok((*resp).clone()));
            }
            let _ = rt.shared.updates_tx.send(Update::LoggedIn(resp));
        }
        SessionEvent::RpcResponse {
            seq,
            opcode: _,
            result,
        } => {
            if let Some(pending) = rt.pending_rpc.remove(&seq) {
                match result {
                    Ok(pkt) => {
                        let _ = pending.reply.send(Ok(pkt));
                    }
                    Err(err) => {
                        if err.is_session_expired() {
                            let _ = pending.reply.send(Err(ClientError::SessionExpired));
                            let _ = rt.shared.updates_tx.send(Update::SessionExpired);
                            return Some(LoopOutcome::SessionExpired);
                        }
                        let _ = pending.reply.send(Err(ClientError::Api(err)));
                    }
                }
            } else if let Err(err) = result {
                if err.is_session_expired() {
                    let _ = rt.shared.updates_tx.send(Update::SessionExpired);
                    return Some(LoopOutcome::SessionExpired);
                }
            }
        }
        SessionEvent::RpcNotFound { seq, opcode } => {
            if let Some(pending) = rt.pending_rpc.remove(&seq) {
                let _ = pending.reply.send(Err(ClientError::NotFound { opcode }));
            }
        }
        SessionEvent::IncomingMessage(notif) => {
            let is_edit = notif.message.is_edited();
            rt.shared
                .cache
                .write()
                .unwrap()
                .apply_incoming_message(&notif);
            let has_subscribers = rt.shared.updates_tx.receiver_count() > 0;
            #[cfg(feature = "sqlite")]
            if let Some(db_tx) = &rt.db_tx {
                let (chat, msg) = if has_subscribers {
                    (notif.chat.clone(), notif.message.clone())
                } else {
                    drop(
                        db_tx
                            .send(DbWriteOp::IncomingMessage {
                                chat_id: notif.chat_id,
                                chat: notif.chat.map(Box::new),
                                msg: Box::new(notif.message),
                            })
                            .await,
                    );
                    return None;
                };
                let _ = db_tx
                    .send(DbWriteOp::IncomingMessage {
                        chat_id: notif.chat_id,
                        chat: chat.map(Box::new),
                        msg: Box::new(msg),
                    })
                    .await;
            }
            if has_subscribers {
                if is_edit {
                    let _ = rt.shared.updates_tx.send(Update::MessageEdited {
                        chat_id: notif.chat_id,
                        message: Box::new(notif.message),
                    });
                } else {
                    let _ = rt.shared.updates_tx.send(Update::NewMessage(notif));
                }
            }
        }
        SessionEvent::MessageEdited { chat_id, response } => {
            if let Some(msg) = response.message {
                rt.shared
                    .cache
                    .write()
                    .unwrap()
                    .apply_message_edited(chat_id, msg.clone());
                let has_subscribers = rt.shared.updates_tx.receiver_count() > 0;
                #[cfg(feature = "sqlite")]
                if let Some(db_tx) = &rt.db_tx {
                    if !has_subscribers {
                        drop(
                            db_tx
                                .send(DbWriteOp::IncomingMessage {
                                    chat_id,
                                    chat: None,
                                    msg: Box::new(msg),
                                })
                                .await,
                        );
                        return None;
                    }
                    let _ = db_tx
                        .send(DbWriteOp::IncomingMessage {
                            chat_id,
                            chat: None,
                            msg: Box::new(msg.clone()),
                        })
                        .await;
                }
                if has_subscribers {
                    let _ = rt.shared.updates_tx.send(Update::MessageEdited {
                        chat_id,
                        message: Box::new(msg),
                    });
                }
            }
        }
        SessionEvent::TypingUpdate(notif) => {
            rt.shared
                .cache
                .write()
                .unwrap()
                .apply_typing(&notif, Instant::now());
            let _ = rt.shared.updates_tx.send(Update::Typing(notif));
        }
        SessionEvent::ReadMarkUpdate(notif) => {
            let _my_id = {
                let mut cache = rt.shared.cache.write().unwrap();
                cache.apply_read_mark(&notif);
                cache.my_id
            };
            #[cfg(feature = "sqlite")]
            if let Some(db_tx) = &rt.db_tx {
                let _ = db_tx
                    .send(DbWriteOp::ReadMark {
                        chat_id: notif.chat_id,
                        my_id: _my_id,
                        user_id: notif.user_id,
                        mark_ms: notif.mark,
                        unread: notif.unread,
                    })
                    .await;
            }
            let _ = rt.shared.updates_tx.send(Update::ReadMark(notif));
        }
        SessionEvent::ChatUpdated(chat) => {
            rt.shared
                .cache
                .write()
                .unwrap()
                .apply_chat_updated((*chat).clone());
            #[cfg(feature = "sqlite")]
            if let Some(db_tx) = &rt.db_tx {
                let _ = db_tx
                    .send(DbWriteOp::ChatUpdated { chat: chat.clone() })
                    .await;
            }
            let _ = rt.shared.updates_tx.send(Update::ChatUpdated(chat));
        }
        SessionEvent::IncomingMessagesDeleted(notif) => {
            let now_ms = SystemClock.now_millis();
            if rt.config.preserve_deleted_messages {
                rt.shared
                    .cache
                    .write()
                    .unwrap()
                    .apply_notif_delete_preserving(&notif, now_ms);
            } else {
                rt.shared.cache.write().unwrap().apply_notif_delete(&notif);
            }
            #[cfg(feature = "sqlite")]
            if let Some(db_tx) = &rt.db_tx {
                let _ = db_tx
                    .send(DbWriteOp::MessagesDeleted {
                        chat_id: notif.chat_id,
                        ids: notif.message_ids.clone(),
                        preserve: rt.config.preserve_deleted_messages,
                        deleted_at_ms: now_ms,
                    })
                    .await;
            }
            let _ = rt.shared.updates_tx.send(Update::MessagesDeleted(notif));
        }
        SessionEvent::IncomingMessagesDeletedRange(notif) => {
            let now_ms = SystemClock.now_millis();
            {
                let mut cache = rt.shared.cache.write().unwrap_or_else(|e| e.into_inner());
                if rt.config.preserve_deleted_messages {
                    cache.apply_notif_delete_range_preserving(&notif, now_ms);
                } else {
                    cache.apply_notif_delete_range(&notif);
                }
            }
            #[cfg(feature = "sqlite")]
            if let (Some(db_tx), Some(chat_id)) = (&rt.db_tx, notif.chat_id()) {
                drop(
                    db_tx
                        .send(DbWriteOp::MessagesDeletedRange {
                            chat_id,
                            post_id: notif.post_id,
                            start_time: notif.start_time,
                            end_time: notif.end_time,
                            preserve: rt.config.preserve_deleted_messages,
                            deleted_at_ms: now_ms,
                        })
                        .await,
                );
            }
            drop(
                rt.shared
                    .updates_tx
                    .send(Update::MessagesDeletedRange(notif)),
            );
        }
        SessionEvent::AttachUpdated(notif) => {
            drop(rt.shared.updates_tx.send(Update::AttachUpdated(notif)));
        }
        SessionEvent::PinnedMessagesUpdated(env) => {
            if let Some(state) = env.pinned_messages_state {
                let needs_resync = rt
                    .shared
                    .cache
                    .write()
                    .unwrap_or_else(|e| e.into_inner())
                    .apply_pinned_state(&state);
                #[cfg(feature = "sqlite")]
                if let Some(db_tx) = &rt.db_tx {
                    drop(
                        db_tx
                            .send(DbWriteOp::PinnedStateUpdated {
                                state: Box::new(state.clone()),
                            })
                            .await,
                    );
                }
                drop(rt.shared.updates_tx.send(Update::PinnedMessagesUpdated {
                    state,
                    needs_resync,
                }));
            }
        }
        SessionEvent::AssetsUpdated(notif) => {
            drop(rt.shared.updates_tx.send(Update::AssetsUpdated(notif)));
        }
        SessionEvent::ContactUpdated(notif) => {
            if let Some(contact) = &notif.contact {
                rt.shared
                    .cache
                    .write()
                    .unwrap_or_else(|e| e.into_inner())
                    .apply_contacts(vec![contact.clone()]);
            }
            drop(rt.shared.updates_tx.send(Update::ContactUpdated(notif)));
        }
        SessionEvent::ContactSortUpdated => {
            drop(rt.shared.updates_tx.send(Update::ContactSortUpdated));
        }
        SessionEvent::PresenceUpdate(notif) => {
            rt.shared.cache.write().unwrap().apply_presence(&notif);
            let _ = rt.shared.updates_tx.send(Update::Presence(notif));
        }
        SessionEvent::ReactionsChanged(notif) => {
            rt.shared
                .cache
                .write()
                .unwrap()
                .apply_reactions_changed(&notif);
            #[cfg(feature = "sqlite")]
            if let Some(db_tx) = &rt.db_tx {
                let _ = db_tx
                    .send(DbWriteOp::ReactionsChanged {
                        notif: notif.clone(),
                    })
                    .await;
            }
            let _ = rt.shared.updates_tx.send(Update::ReactionsChanged(notif));
        }
        SessionEvent::YouReacted(notif) => {
            rt.shared.cache.write().unwrap().apply_you_reacted(&notif);
            #[cfg(feature = "sqlite")]
            if let (Some(db_tx), Some(info)) = (&rt.db_tx, notif.reaction_info.clone()) {
                let _ = db_tx
                    .send(DbWriteOp::ReactionInfo {
                        chat_id: notif.chat_id,
                        message_id: notif.message_id,
                        info: Box::new(info),
                    })
                    .await;
            }
            let _ = rt.shared.updates_tx.send(Update::YouReacted(notif));
        }
        SessionEvent::FoldersUpdated(notif) => {
            rt.shared
                .cache
                .write()
                .unwrap()
                .apply_folders(notif.clone());
            #[cfg(feature = "sqlite")]
            if let Some(db_tx) = &rt.db_tx {
                let _ = db_tx
                    .send(DbWriteOp::FoldersUpdated {
                        notif: notif.clone(),
                    })
                    .await;
            }
            let _ = rt.shared.updates_tx.send(Update::FoldersUpdated(notif));
        }
        SessionEvent::ProfileUpdated(notif) => {
            rt.shared.cache.write().unwrap().apply_profile(&notif);
            let _ = rt.shared.updates_tx.send(Update::ProfileUpdated(notif));
        }
        SessionEvent::StoriesUpdated(notif) => {
            let _ = rt.shared.updates_tx.send(Update::StoriesUpdated(notif));
        }
        SessionEvent::CallStart(notif) => {
            if let Ok(mut cache) = rt.shared.cache.write() {
                cache.apply_call_signal(
                    &notif.conversation_id,
                    crate::cache::CallLifecycleState::Ringing,
                );
            }
            let _ = rt.shared.updates_tx.send(Update::IncomingCall(notif));
        }
        SessionEvent::CallHistoryUpdated(notif) => {
            if let Ok(mut cache) = rt.shared.cache.write() {
                for entry in &notif.calls {
                    cache.apply_call_history_entry(entry.clone());
                }
            }
            #[cfg(feature = "sqlite")]
            if let Some(db_tx) = &rt.db_tx {
                if let Err(err) = db_tx
                    .send(DbWriteOp::CallHistoryUpdated {
                        calls: notif.calls.clone(),
                    })
                    .await
                {
                    warn!(error = %err, "failed to enqueue call history sqlite write");
                }
            }
            let _ = rt.shared.updates_tx.send(Update::CallHistoryUpdated(notif));
        }
        SessionEvent::CallbackAnswer(notif) => {
            let _ = rt.shared.updates_tx.send(Update::CallbackAnswer(notif));
        }
        SessionEvent::DelayedMessageUpdated(notif) => {
            let _ = rt
                .shared
                .updates_tx
                .send(Update::DelayedMessageUpdated(notif));
        }
        SessionEvent::TranscriptionUpdated(notif) => {
            if let Ok(mut cache) = rt.shared.cache.write() {
                cache.apply_transcription(
                    notif.chat_id,
                    notif.message_id,
                    notif.media_id,
                    notif.transcription.clone(),
                    notif.transcription_status,
                );
            }
            let _ = rt
                .shared
                .updates_tx
                .send(Update::TranscriptionUpdated(notif));
        }
        SessionEvent::BannersUpdated(notif) => {
            drop(rt.shared.updates_tx.send(Update::BannersUpdated(notif)));
        }
        SessionEvent::ConfigUpdated(notif) => {
            drop(rt.shared.updates_tx.send(Update::ConfigUpdated(notif)));
        }
        SessionEvent::LocationUpdated(notif) => {
            drop(rt.shared.updates_tx.send(Update::LocationUpdated(notif)));
        }
        SessionEvent::LocationRequested(notif) => {
            drop(rt.shared.updates_tx.send(Update::LocationRequested(notif)));
        }
        SessionEvent::ServerError { opcode, error, .. } => {
            let is_expired = error.is_session_expired();
            let err_clone = error.clone();
            if let Some(waiter) = rt.take_lifecycle(opcode) {
                waiter.fail(if is_expired {
                    ClientError::SessionExpired
                } else {
                    ClientError::Api(error.clone())
                });
            }
            if is_expired {
                let _ = rt.shared.updates_tx.send(Update::SessionExpired);
                return Some(LoopOutcome::SessionExpired);
            }
            if opcode == Opcode::SessionInit || opcode == Opcode::Login {
                if let Some(tx) = rt.initial_ready.take() {
                    let _ = tx.send(Err(ClientError::Api(error)));
                    return Some(LoopOutcome::Shutdown);
                }
            }
            let _ = rt.shared.updates_tx.send(Update::Error {
                opcode: Some(opcode),
                error: err_clone.user_message().to_owned(),
                api_error: Some(err_clone),
            });
        }
        SessionEvent::ProtocolWarning(msg) => {
            let _ = rt.shared.updates_tx.send(Update::Error {
                opcode: None,
                error: msg,
                api_error: None,
            });
        }
        _ => {}
    }
    None
}

#[cfg(feature = "sqlite")]
const MAX_OUTBOX_ATTEMPTS: i32 = 8;

#[cfg(feature = "sqlite")]
struct OutboxFlushGuard<'a>(&'a AtomicBool);

#[cfg(feature = "sqlite")]
impl Drop for OutboxFlushGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

#[cfg(feature = "sqlite")]
pub(crate) async fn flush_due_outbox(sqlite: SqliteStore, shared: Arc<SharedState>) {
    use max_core::{Clock, SystemClock};
    use max_proto::payload::{Message, MsgSendResponse};

    if shared.shutting_down.load(Ordering::SeqCst) {
        return;
    }
    if shared.outbox_flushing.swap(true, Ordering::SeqCst) {
        return;
    }
    let _guard = OutboxFlushGuard(&shared.outbox_flushing);
    let flush_epoch = shared.session_epoch.load(Ordering::SeqCst);

    let now_ms = SystemClock.now_millis();
    let items = match sqlite.due_outbox(now_ms, 50).await {
        Ok(items) => items,
        Err(err) => {
            report_storage_error::<()>(&shared, "due_outbox", Err(err));
            return;
        }
    };
    let client = MaxClient::from_shared(Arc::clone(&shared));

    for item in items {
        if shared.shutting_down.load(Ordering::SeqCst)
            || shared.session_epoch.load(Ordering::SeqCst) != flush_epoch
            || !matches!(
                *shared.connection_state.read().unwrap(),
                ConnectionState::Connected
            )
        {
            break;
        }

        let active_account = shared.cache.read().unwrap().my_id;
        if active_account == 0 || (item.account_id != 0 && item.account_id != active_account) {
            continue;
        }

        // Check whether a confirmed message with this (chat_id, cid) already exists before retrying.
        let mut confirmed_existing: Option<Message> = {
            let cache = shared.cache.read().unwrap();
            cache
                .find_message_by_cid(item.chat_id, item.cid)
                .filter(|cm| cm.msg.id != 0)
                .map(|cm| cm.msg.clone())
        };
        if confirmed_existing.is_none() {
            match sqlite.find_message_by_cid(item.chat_id, item.cid).await {
                Ok(Some(cm)) if cm.msg.id != 0 => {
                    confirmed_existing = Some(cm.msg);
                }
                Ok(_) => {}
                Err(err) => {
                    report_storage_error::<()>(&shared, "find_message_by_cid", Err(err));
                }
            }
        }
        if confirmed_existing.is_none()
            && item.status == OutboxStatus::Uncertain
            && client
                .messages()
                .history(item.chat_id, now_ms.saturating_add(60_000), 30, 0)
                .await
                .is_ok()
        {
            confirmed_existing = {
                let cache = shared.cache.read().unwrap();
                cache
                    .find_message_by_cid(item.chat_id, item.cid)
                    .filter(|cm| cm.msg.id != 0)
                    .map(|cm| cm.msg.clone())
            };
            if confirmed_existing.is_none() {
                match sqlite.find_message_by_cid(item.chat_id, item.cid).await {
                    Ok(Some(cm)) if cm.msg.id != 0 => {
                        confirmed_existing = Some(cm.msg);
                    }
                    Ok(_) => {}
                    Err(err) => {
                        report_storage_error::<()>(&shared, "find_message_by_cid", Err(err));
                    }
                }
            }
        }

        if let Some(mut msg) = confirmed_existing {
            if msg.cid.is_none() {
                msg.cid = Some(item.cid);
            }
            report_storage_error(
                &shared,
                "mark_outbox_sent",
                sqlite.mark_outbox_sent(item.id).await,
            );
            report_storage_error(
                &shared,
                "upsert_message",
                sqlite
                    .upsert_message(item.chat_id, &CachedMessage::sent(msg.clone()))
                    .await,
            );
            shared.cache.write().unwrap().apply_message_sent(
                item.chat_id,
                item.chat_id,
                item.cid,
                None,
                Some(msg.clone()),
                0,
            );
            let _ = shared.updates_tx.send(Update::OutboxConfirmed {
                chat_id: item.chat_id,
                cid: item.cid,
                message: Box::new(msg),
            });
            continue;
        }

        report_storage_error(
            &shared,
            "mark_outbox_status",
            sqlite
                .mark_outbox_status(item.id, OutboxStatus::Sending, None)
                .await,
        );
        shared.cache.write().unwrap().set_message_send_status(
            item.chat_id,
            item.cid,
            SendStatus::Sending,
        );
        report_storage_error(
            &shared,
            "update_message_send_status_by_cid",
            sqlite
                .update_message_send_status_by_cid(item.chat_id, item.cid, &SendStatus::Sending)
                .await,
        );

        match client
            .raw_rpc::<_, MsgSendResponse>(Opcode::MsgSend, &item.request)
            .await
        {
            Ok(resp) => {
                if shared.shutting_down.load(Ordering::SeqCst)
                    || shared.session_epoch.load(Ordering::SeqCst) != flush_epoch
                {
                    break;
                }
                let resolved_chat = if resp.chat_id != 0 {
                    resp.chat_id
                } else {
                    item.chat_id
                };
                report_storage_error(
                    &shared,
                    "mark_outbox_sent",
                    sqlite.mark_outbox_sent(item.id).await,
                );
                if let Some(c) = &resp.chat {
                    report_storage_error(&shared, "upsert_chat", sqlite.upsert_chat(c).await);
                }
                let confirmed_msg = resp.message.clone().map(|mut m| {
                    if m.cid.is_none() {
                        m.cid = Some(item.cid);
                    }
                    m
                });
                if let Some(m) = &confirmed_msg {
                    report_storage_error(
                        &shared,
                        "upsert_message",
                        sqlite
                            .upsert_message(resolved_chat, &CachedMessage::sent(m.clone()))
                            .await,
                    );
                }
                shared.cache.write().unwrap().apply_message_sent(
                    item.chat_id,
                    resp.chat_id,
                    item.cid,
                    resp.chat,
                    confirmed_msg.clone(),
                    resp.mark,
                );
                if let Some(m) = confirmed_msg {
                    let _ = shared.updates_tx.send(Update::OutboxConfirmed {
                        chat_id: resolved_chat,
                        cid: item.cid,
                        message: Box::new(m),
                    });
                }
            }
            Err(err) => {
                if shared.shutting_down.load(Ordering::SeqCst)
                    || shared.session_epoch.load(Ordering::SeqCst) != flush_epoch
                {
                    break;
                }
                let reason = err.to_string();
                let next_attempts = item.attempts + 1;
                let permanent =
                    err.is_permanent_send_failure() || next_attempts >= MAX_OUTBOX_ATTEMPTS;

                if permanent {
                    report_storage_error(
                        &shared,
                        "mark_outbox_failed",
                        sqlite.mark_outbox_failed(item.id, &reason).await,
                    );
                    let failed_status = SendStatus::Failed(reason.clone());
                    shared.cache.write().unwrap().set_message_send_status(
                        item.chat_id,
                        item.cid,
                        failed_status.clone(),
                    );
                    report_storage_error(
                        &shared,
                        "update_message_send_status_by_cid",
                        sqlite
                            .update_message_send_status_by_cid(
                                item.chat_id,
                                item.cid,
                                &failed_status,
                            )
                            .await,
                    );
                    let _ = shared.updates_tx.send(Update::OutboxFailed {
                        chat_id: item.chat_id,
                        cid: item.cid,
                        reason,
                        permanent: true,
                    });
                } else {
                    let is_uncertain = matches!(
                        err,
                        ClientError::Timeout { .. }
                            | ClientError::Disconnected
                            | ClientError::Transport(_)
                    );
                    let outbox_status = if is_uncertain {
                        OutboxStatus::Uncertain
                    } else {
                        OutboxStatus::Pending
                    };
                    let send_status = if is_uncertain {
                        SendStatus::Uncertain(reason.clone())
                    } else {
                        SendStatus::Pending
                    };
                    shared.cache.write().unwrap().set_message_send_status(
                        item.chat_id,
                        item.cid,
                        send_status.clone(),
                    );
                    report_storage_error(
                        &shared,
                        "update_message_send_status_by_cid",
                        sqlite
                            .update_message_send_status_by_cid(item.chat_id, item.cid, &send_status)
                            .await,
                    );
                    let backoff_ms = (5_000i64).saturating_mul(1i64 << next_attempts.min(6));
                    let next_retry = SystemClock.now_millis().saturating_add(backoff_ms);
                    report_storage_error(
                        &shared,
                        "mark_outbox_retry_with_status",
                        sqlite
                            .mark_outbox_retry_with_status(
                                item.id,
                                outbox_status,
                                next_attempts,
                                next_retry,
                                &reason,
                            )
                            .await,
                    );
                    let _ = shared.updates_tx.send(Update::OutboxFailed {
                        chat_id: item.chat_id,
                        cid: item.cid,
                        reason,
                        permanent: false,
                    });
                }
            }
        }
    }
}

async fn send_with_timeout(
    writer: &mut BoxedWriter,
    pkt: &Packet,
    duration: Duration,
) -> Result<(), ClientError> {
    tokio::time::timeout(duration, writer.send_packet(pkt))
        .await
        .map_err(|_| ClientError::Timeout {
            opcode: pkt.opcode_enum(),
            duration,
        })??;
    Ok(())
}

impl SharedState {
    pub(crate) fn enqueue(&self, command: ActorCommand) -> Result<(), ClientError> {
        self.cmd_tx.try_send(command).map_err(|e| match e {
            mpsc::error::TrySendError::Full(_) => ClientError::Overloaded,
            mpsc::error::TrySendError::Closed(_) => ClientError::Disconnected,
        })
    }
}
