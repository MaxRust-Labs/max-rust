use std::collections::HashMap;
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use max_core::{Clock, MobileSession, SessionAction, SessionEvent, SessionRecord, SessionState, SystemClock};
use max_proto::payload::{
    AuthConfirmResponse, AuthLoginCheckPasswordResponse, AuthRequestResponse, AuthResponse,
    LoginResponse,
};
use max_proto::{Opcode, Packet};
use tokio::sync::{broadcast, mpsc, oneshot};
use tracing::{debug, info, warn};

use crate::cache::ClientCache;
#[cfg(feature = "sqlite")]
use crate::cache::CachedMessage;
use crate::config::ClientConfig;
use crate::error::ClientError;
#[cfg(feature = "sqlite")]
use crate::store::SqliteStore;
use crate::transport::{BoxedTransport, BoxedWriter, TransportConnector};
use crate::update::{ConnectionState, Update};
use crate::MaxClient;

const UPDATE_CHANNEL_CAPACITY: usize = 512;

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
    pub(crate) cache: Arc<RwLock<ClientCache>>,
    pub(crate) record: Arc<RwLock<SessionRecord>>,
    pub(crate) connection_state: Arc<RwLock<ConnectionState>>,
    #[cfg(feature = "sqlite")]
    pub(crate) sqlite: Option<SqliteStore>,
    pub(crate) updates_tx: broadcast::Sender<Update>,
    pub(crate) cmd_tx: mpsc::UnboundedSender<ActorCommand>,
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
}

#[cfg(feature = "sqlite")]
fn spawn_db_writer(sqlite: SqliteStore) -> mpsc::UnboundedSender<DbWriteOp> {
    let (tx, mut rx) = mpsc::unbounded_channel::<DbWriteOp>();
    tokio::spawn(async move {
        while let Some(op) = rx.recv().await {
            match op {
                DbWriteOp::LoggedIn {
                    resp,
                    my_id,
                    shared,
                } => {
                    if my_id != 0 {
                        let _ = sqlite.set_sync_marker("my_id", &my_id.to_string()).await;
                    }
                    let _ = sqlite.upsert_contacts(&resp.contacts).await;
                    let _ = sqlite.upsert_chats(&resp.chats).await;
                    for (&cid, msgs) in &resp.messages {
                        for m in msgs {
                            let _ = sqlite
                                .upsert_message(cid, &CachedMessage::sent(m.clone()))
                                .await;
                        }
                    }
                    let sqlite_clone = sqlite.clone();
                    tokio::spawn(async move {
                        flush_due_outbox(sqlite_clone, shared).await;
                    });
                }
                DbWriteOp::IncomingMessage { chat_id, chat, msg } => {
                    if let Some(chat) = chat {
                        let _ = sqlite.upsert_chat(&chat).await;
                    }
                    let _ = sqlite
                        .upsert_message(chat_id, &CachedMessage::sent(*msg))
                        .await;
                }
                DbWriteOp::MessagesDeleted {
                    chat_id,
                    ids,
                    preserve,
                    deleted_at_ms,
                } => {
                    if preserve {
                        let _ = sqlite
                            .mark_messages_deleted_remotely(chat_id, &ids, deleted_at_ms)
                            .await;
                    } else {
                        let _ = sqlite.delete_messages(chat_id, &ids).await;
                    }
                }
            }
        }
    });
    tx
}

pub(crate) async fn spawn_client(
    config: ClientConfig,
    record: SessionRecord,
    connector: Arc<dyn TransportConnector>,
    auto_login: bool,
) -> Result<MaxClient, ClientError> {
    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
    let (updates_tx, _) = broadcast::channel(UPDATE_CHANNEL_CAPACITY);
    let (ready_tx, ready_rx) = oneshot::channel();

    let mut session = match config.integrity {
        Some(baseline) => MobileSession::with_integrity(record.clone(), baseline),
        None => MobileSession::new(record.clone()),
    };
    let _ = &mut session;

    #[cfg_attr(not(feature = "sqlite"), allow(unused_mut))]
    let mut initial_cache = ClientCache::new();
    #[cfg(feature = "sqlite")]
    if let Some(sqlite) = &config.sqlite {
        if let Err(err) = sqlite.hydrate_cache(&mut initial_cache, 100).await {
            warn!(error = %err, "failed to hydrate cache from SqliteStore");
        }
    }

    let shared = Arc::new(SharedState {
        host: config.endpoint.host.clone(),
        request_timeout: config.request_timeout,
        cache: Arc::new(RwLock::new(initial_cache)),
        record: Arc::new(RwLock::new(record)),
        connection_state: Arc::new(RwLock::new(ConnectionState::Connecting)),
        #[cfg(feature = "sqlite")]
        sqlite: config.sqlite.clone(),
        updates_tx,
        cmd_tx,
    });

    #[cfg(feature = "sqlite")]
    let db_tx = config.sqlite.clone().map(spawn_db_writer);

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
    };
    tokio::spawn(run_actor(rt, connector, cmd_rx));

    match ready_rx.await {
        Ok(Ok(())) => Ok(MaxClient::from_shared(shared)),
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
    db_tx: Option<mpsc::UnboundedSender<DbWriteOp>>,
}

impl ActorRuntime {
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
    mut cmd_rx: mpsc::UnboundedReceiver<ActorCommand>,
) {
    let mut backoff_idx = 0usize;

    loop {
        rt.set_connection_state(ConnectionState::Connecting);
        let connect_res = tokio::select! {
            res = connector.connect() => Some(res),
            cmd = cmd_rx.recv() => {
                match cmd {
                    None | Some(ActorCommand::Shutdown) => {
                        if let Some(tx) = rt.initial_ready.take() {
                            let _ = tx.send(Err(ClientError::Disconnected));
                        }
                        rt.set_connection_state(ConnectionState::Disconnected);
                        return;
                    }
                    Some(other) => {
                        reject_command_while_disconnected(other);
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
                if !rt.config.auto_reconnect {
                    rt.set_connection_state(ConnectionState::Disconnected);
                    return;
                }
                let delay = rt.config.reconnect_backoff[backoff_idx];
                backoff_idx = (backoff_idx + 1).min(rt.config.reconnect_backoff.len() - 1);
                if !wait_backoff(&rt, delay, reason, &mut cmd_rx, &mut backoff_idx).await {
                    rt.set_connection_state(ConnectionState::Disconnected);
                    return;
                }
                continue;
            }
            None => continue,
        };

        let outcome = run_single_connection(transport, &mut rt, &mut cmd_rx, &mut backoff_idx).await;
        rt.session.on_disconnected();

        match outcome {
            LoopOutcome::Shutdown => {
                rt.fail_all_pending_disconnected();
                if let Some(tx) = rt.initial_ready.take() {
                    let _ = tx.send(Err(ClientError::Disconnected));
                }
                rt.set_connection_state(ConnectionState::Disconnected);
                return;
            }
            LoopOutcome::SessionExpired => {
                rt.fail_all_pending_session_expired();
                rt.set_connection_state(ConnectionState::Disconnected);
                return;
            }
            LoopOutcome::Reconnect { immediate, reason } => {
                rt.fail_all_pending_disconnected();
                if let Some(tx) = rt.initial_ready.take() {
                    let _ = tx.send(Err(ClientError::Disconnected));
                    rt.set_connection_state(ConnectionState::Disconnected);
                    return;
                }
                if !rt.config.auto_reconnect {
                    rt.set_connection_state(ConnectionState::Disconnected);
                    return;
                }
                if immediate {
                    backoff_idx = 0;
                    continue;
                }
                let delay = rt.config.reconnect_backoff[backoff_idx];
                backoff_idx = (backoff_idx + 1).min(rt.config.reconnect_backoff.len() - 1);
                if !wait_backoff(&rt, delay, reason, &mut cmd_rx, &mut backoff_idx).await {
                    rt.set_connection_state(ConnectionState::Disconnected);
                    return;
                }
            }
        }
    }
}

fn reject_command_while_disconnected(cmd: ActorCommand) {
    match cmd {
        ActorCommand::RawRpc { reply, .. } => {
            let _ = reply.send(Err(ClientError::Disconnected));
        }
        ActorCommand::Ping { reply, .. } => {
            let _ = reply.send(Err(ClientError::Disconnected));
        }
        ActorCommand::RequestAuthCode { reply, .. } => {
            let _ = reply.send(Err(ClientError::Disconnected));
        }
        ActorCommand::VerifyAuthCode { reply, .. } => {
            let _ = reply.send(Err(ClientError::Disconnected));
        }
        ActorCommand::VerifyAuthPassword { reply, .. } => {
            let _ = reply.send(Err(ClientError::Disconnected));
        }
        ActorCommand::ConfirmRegistration { reply, .. } => {
            let _ = reply.send(Err(ClientError::Disconnected));
        }
        ActorCommand::Login { reply, .. } => {
            let _ = reply.send(Err(ClientError::Disconnected));
        }
        ActorCommand::Reconnect | ActorCommand::Shutdown => {}
    }
}

async fn wait_backoff(
    rt: &ActorRuntime,
    delay: Duration,
    reason: String,
    cmd_rx: &mut mpsc::UnboundedReceiver<ActorCommand>,
    backoff_idx: &mut usize,
) -> bool {
    rt.set_connection_state(ConnectionState::Reconnecting {
        delay,
        reason: reason.clone(),
    });
    let sleep = tokio::time::sleep(delay);
    tokio::pin!(sleep);
    loop {
        tokio::select! {
            _ = &mut sleep => return true,
            cmd = cmd_rx.recv() => {
                match cmd {
                    None | Some(ActorCommand::Shutdown) => return false,
                    Some(ActorCommand::Reconnect) => {
                        *backoff_idx = 0;
                        return true;
                    }
                    Some(other) => reject_command_while_disconnected(other),
                }
            }
        }
    }
}

async fn run_single_connection(
    transport: BoxedTransport,
    rt: &mut ActorRuntime,
    cmd_rx: &mut mpsc::UnboundedReceiver<ActorCommand>,
    backoff_idx: &mut usize,
) -> LoopOutcome {
    let mut reader = transport.reader;
    let mut writer = transport.writer;

    match rt.session.on_connected() {
        Ok(actions) => {
            if let Some(outcome) = execute_actions(actions, rt, &mut writer, backoff_idx).await {
                let _ = writer.shutdown().await;
                return outcome;
            }
        }
        Err(err) => {
            let _ = writer.shutdown().await;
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

    loop {
        tokio::select! {
            pkt_res = reader.recv_packet() => {
                match pkt_res {
                    Ok(pkt) => {
                        match rt.session.on_packet(pkt) {
                            Ok(actions) => {
                                if let Some(outcome) = execute_actions(actions, rt, &mut writer, backoff_idx).await {
                                    let _ = writer.shutdown().await;
                                    return outcome;
                                }
                            }
                            Err(err) => {
                                warn!(error = %err, "failed to process incoming packet");
                                let _ = rt.shared.updates_tx.send(Update::Error {
                                    opcode: None,
                                    error: err.to_string(),
                                    api_error: None,
                                });
                            }
                        }
                    }
                    Err(err) => {
                        let reason = err.to_string();
                        warn!(%reason, "read error, will reconnect");
                        let _ = writer.shutdown().await;
                        return LoopOutcome::Reconnect {
                            immediate: false,
                            reason,
                        };
                    }
                }
            }

            maybe_cmd = cmd_rx.recv() => {
                let Some(cmd) = maybe_cmd else {
                    let _ = writer.shutdown().await;
                    return LoopOutcome::Shutdown;
                };
                match cmd {
                    ActorCommand::Shutdown => {
                        let _ = writer.shutdown().await;
                        return LoopOutcome::Shutdown;
                    }
                    ActorCommand::Reconnect => {
                        let _ = writer.shutdown().await;
                        return LoopOutcome::Reconnect {
                            immediate: true,
                            reason: "manual reconnect".to_owned(),
                        };
                    }
                    other => {
                        if let Some(outcome) = handle_actor_command(other, rt, &mut writer, backoff_idx).await {
                            let _ = writer.shutdown().await;
                            return outcome;
                        }
                    }
                }
            }

            _ = ping_interval.tick() => {
                if rt.session.state() == SessionState::LoggedIn {
                    debug!("sending keepalive PING");
                    if let Ok(actions) = rt.session.request_ping(Some(true)) {
                        if let Some(outcome) = execute_actions(actions, rt, &mut writer, backoff_idx).await {
                            let _ = writer.shutdown().await;
                            return outcome;
                        }
                    }
                }
            }

            _ = sweep_interval.tick() => {
                rt.sweep_expired(Instant::now());
            }
        }
    }
}

async fn handle_actor_command(
    cmd: ActorCommand,
    rt: &mut ActorRuntime,
    writer: &mut BoxedWriter,
    backoff_idx: &mut usize,
) -> Option<LoopOutcome> {
    match cmd {
        ActorCommand::RawRpc {
            opcode,
            payload,
            reply,
            timeout,
        } => {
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
            if let Err(err) = writer.send_packet(&pkt).await {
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
                    if let Err(err) = writer.send_packet(&pkt).await {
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
                    if let Err(err) = rt.config.store.save(&rec) {
                        warn!(error = %err, "failed to persist session record");
                        let _ = rt.shared.updates_tx.send(Update::Error {
                            opcode: None,
                            error: format!("failed to persist session: {err}"),
                            api_error: None,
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
                    if let Some(outcome) = handle_session_event(ev, rt, &mut next_queue, backoff_idx)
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

fn handle_session_event(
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
                let _ = db_tx.send(DbWriteOp::LoggedIn {
                    resp: resp.clone(),
                    my_id,
                    shared: Arc::clone(&rt.shared),
                });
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
            rt.shared
                .cache
                .write()
                .unwrap()
                .apply_incoming_message(&notif);
            #[cfg(feature = "sqlite")]
            if let Some(db_tx) = &rt.db_tx {
                let _ = db_tx.send(DbWriteOp::IncomingMessage {
                    chat_id: notif.chat_id,
                    chat: notif.chat.clone().map(Box::new),
                    msg: Box::new(notif.message.clone()),
                });
            }
            let _ = rt.shared.updates_tx.send(Update::NewMessage(notif));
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
            rt.shared.cache.write().unwrap().apply_read_mark(&notif);
            let _ = rt.shared.updates_tx.send(Update::ReadMark(notif));
        }
        SessionEvent::ChatUpdated(chat) => {
            rt.shared
                .cache
                .write()
                .unwrap()
                .apply_chat_updated((*chat).clone());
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
                let _ = db_tx.send(DbWriteOp::MessagesDeleted {
                    chat_id: notif.chat_id,
                    ids: notif.message_ids.clone(),
                    preserve: rt.config.preserve_deleted_messages,
                    deleted_at_ms: now_ms,
                });
            }
            let _ = rt.shared.updates_tx.send(Update::MessagesDeleted(notif));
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
            let _ = rt.shared.updates_tx.send(Update::ReactionsChanged(notif));
        }
        SessionEvent::YouReacted(notif) => {
            rt.shared.cache.write().unwrap().apply_you_reacted(&notif);
            let _ = rt.shared.updates_tx.send(Update::YouReacted(notif));
        }
        SessionEvent::FoldersUpdated(notif) => {
            rt.shared
                .cache
                .write()
                .unwrap()
                .apply_folders(notif.clone());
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
            let _ = rt.shared.updates_tx.send(Update::IncomingCall(notif));
        }
        SessionEvent::CallHistoryUpdated(notif) => {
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
            let _ = rt
                .shared
                .updates_tx
                .send(Update::TranscriptionUpdated(notif));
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
async fn flush_due_outbox(sqlite: SqliteStore, shared: Arc<SharedState>) {
    use max_core::{Clock, SystemClock};
    use max_proto::payload::MsgSendResponse;

    let now_ms = SystemClock.now_millis();
    let Ok(items) = sqlite.due_outbox(now_ms, 50).await else {
        return;
    };
    let client = MaxClient::from_shared(shared);
    for item in items {
        match client
            .raw_rpc::<_, MsgSendResponse>(Opcode::MsgSend, &item.request)
            .await
        {
            Ok(resp) => {
                let _ = sqlite.mark_outbox_sent(item.id).await;
                client.cache().write().unwrap().apply_message_sent(
                    item.chat_id,
                    resp.chat_id,
                    item.cid,
                    resp.chat,
                    resp.message,
                    resp.mark,
                );
            }
            Err(err) => {
                let next_attempts = item.attempts + 1;
                let backoff_ms = (5_000i64).saturating_mul(1i64 << next_attempts.min(6));
                let next_retry = SystemClock.now_millis().saturating_add(backoff_ms);
                let _ = sqlite
                    .mark_outbox_retry(item.id, next_attempts, next_retry, &err.to_string())
                    .await;
            }
        }
    }
}
