use std::collections::HashMap;

use max_integrity::{IntegrityBaseline, SESSION_SEED_OUTPUT_LEN};
use max_proto::payload::{
    AuthCheckCodeRequest, AuthConfirmRequest, AuthConfirmResponse, AuthLoginCheckPasswordRequest,
    AuthLoginCheckPasswordResponse, AuthRequest, AuthRequestResponse, AuthRequestType,
    AuthResponse, Chat, ChatHistoryRequest, ChatHistoryResponse, ChatMarkRequest, ChatMarkResponse,
    Contact, ContactInfoRequest, ContactInfoResponse, LoginRequest, LoginResponse,
    MsgDeleteRequest, MsgDeleteResponse, MsgEditRequest, MsgEditResponse, MsgSendRequest,
    MsgSendResponse, MsgTypingRequest, NotifAssetsUpdate, NotifAttach, NotifBanners,
    NotifCallHistory, NotifCallStart, NotifCallbackAnswer, NotifChat, NotifConfig, NotifContact,
    NotifFolders, NotifLocation, NotifLocationRequest, NotifMark, NotifMessage, NotifMsgDelayed,
    NotifMsgDelete, NotifMsgDeleteRange, NotifMsgReactionsChanged, NotifMsgYouReacted,
    NotifPresence, NotifProfile, NotifStoriesUpdate, NotifTranscription, NotifTyping, PingRequest,
    PinnedMessagesStateEnvelope, SessionInitRequest, SessionInitResponse, TamError,
};
use max_proto::{Opcode, Packet, PacketCmd};

use crate::error::CoreError;
use crate::traits::{AuthCheckpoint, SessionRecord};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionState {
    Disconnected,
    Initializing,
    Ready,
    LoggedIn,
}

/// Side effects requested by the sans-I/O `MobileSession` state machine.
#[derive(Debug, Clone)]
pub enum SessionAction {
    SendPacket(Packet),
    PersistSession(Box<SessionRecord>),
    CloseAndReconnect { reason: String },
    Event(SessionEvent),
}

/// High-level protocol events surfaced to the host application.
#[non_exhaustive]
#[derive(Debug, Clone)]
pub enum SessionEvent {
    Initialized(SessionInitResponse),
    Pong {
        seq: u16,
    },
    AuthCodeRequested(AuthRequestResponse),
    AuthVerified(AuthResponse),
    AuthPasswordVerified(AuthLoginCheckPasswordResponse),
    AuthConfirmed(AuthConfirmResponse),
    LoggedIn(Box<LoginResponse>),
    ContactsLoaded(Vec<Contact>),
    ChatHistoryLoaded {
        chat_id: i64,
        response: Box<ChatHistoryResponse>,
    },
    MessageSent {
        chat_id: i64,
        cid: i64,
        response: Box<MsgSendResponse>,
    },
    MessageSendFailed {
        chat_id: i64,
        cid: i64,
        error: TamError,
    },
    MessageEdited {
        chat_id: i64,
        response: Box<MsgEditResponse>,
    },
    MessagesDeleted(MsgDeleteResponse),
    ChatMarkedRead {
        chat_id: i64,
        response: ChatMarkResponse,
    },
    IncomingMessage(Box<NotifMessage>),
    TypingUpdate(NotifTyping),
    ReadMarkUpdate(NotifMark),
    ChatUpdated(Box<Chat>),
    IncomingMessagesDeleted(NotifMsgDelete),
    IncomingMessagesDeletedRange(Box<NotifMsgDeleteRange>),
    AttachUpdated(NotifAttach),
    PinnedMessagesUpdated(PinnedMessagesStateEnvelope),
    AssetsUpdated(Box<NotifAssetsUpdate>),
    ContactUpdated(Box<NotifContact>),
    ContactSortUpdated,
    PresenceUpdate(NotifPresence),
    ReactionsChanged(NotifMsgReactionsChanged),
    YouReacted(NotifMsgYouReacted),
    FoldersUpdated(NotifFolders),
    ProfileUpdated(Box<NotifProfile>),
    StoriesUpdated(NotifStoriesUpdate),
    CallStart(Box<NotifCallStart>),
    CallHistoryUpdated(NotifCallHistory),
    CallbackAnswer(NotifCallbackAnswer),
    DelayedMessageUpdated(Box<NotifMsgDelayed>),
    TranscriptionUpdated(NotifTranscription),
    BannersUpdated(NotifBanners),
    ConfigUpdated(NotifConfig),
    LocationUpdated(NotifLocation),
    LocationRequested(NotifLocationRequest),
    RpcResponse {
        seq: u16,
        opcode: Opcode,
        result: Result<Packet, TamError>,
    },
    RpcNotFound {
        seq: u16,
        opcode: Opcode,
    },
    Notification {
        opcode: Opcode,
        seq: u16,
        payload: rmpv::Value,
    },
    ServerError {
        opcode: Opcode,
        seq: u16,
        error: TamError,
    },
    ProtocolWarning(String),
}

#[derive(Debug, Clone, Copy)]
enum InFlightKind {
    Simple(Opcode),
    RawRpc(Opcode),
    ChatHistory { chat_id: i64 },
    MsgSend { chat_id: i64, cid: i64 },
    MsgEdit { chat_id: i64 },
    MsgDelete,
    ChatMark { chat_id: i64 },
}

impl InFlightKind {
    const fn opcode(self) -> Opcode {
        match self {
            Self::Simple(op) | Self::RawRpc(op) => op,
            Self::ChatHistory { .. } => Opcode::ChatHistory,
            Self::MsgSend { .. } => Opcode::MsgSend,
            Self::MsgEdit { .. } => Opcode::MsgEdit,
            Self::MsgDelete => Opcode::MsgDelete,
            Self::ChatMark { .. } => Opcode::ChatMark,
        }
    }
}

/// Sans-I/O state machine for a MAX primary-device mobile session.
#[derive(Debug)]
pub struct MobileSession {
    state: SessionState,
    record: SessionRecord,
    integrity: IntegrityBaseline,
    calls_seed: Option<i64>,
    cached_attestation: Option<(i64, [u8; SESSION_SEED_OUTPUT_LEN])>,
    next_seq: u16,
    in_flight: HashMap<u16, InFlightKind>,
    login_limiter: crate::keepalive::LoginRateLimiter,
    clock_tick_ms: u64,
}

impl MobileSession {
    pub fn new(record: SessionRecord) -> Self {
        let integrity = IntegrityBaseline::for_app_version(
            &record.user_agent.app_version,
            &record.user_agent.arch,
        )
        .or_else(|| IntegrityBaseline::latest_for_abi(&record.user_agent.arch))
        .unwrap_or_else(IntegrityBaseline::latest_arm64);
        Self::with_integrity(record, integrity)
    }

    pub fn with_integrity(record: SessionRecord, integrity: IntegrityBaseline) -> Self {
        Self {
            state: SessionState::Disconnected,
            record,
            integrity,
            calls_seed: None,
            cached_attestation: None,
            next_seq: 0,
            in_flight: HashMap::new(),
            login_limiter: crate::keepalive::LoginRateLimiter::default(),
            clock_tick_ms: 0,
        }
    }

    /// Configure the sliding-window rate limiter protecting repeated `LOGIN (19)` attempts
    /// per token (`SEC-05`).
    pub fn set_login_rate_limit(&mut self, max_attempts: usize, window_ms: u64) {
        self.login_limiter = crate::keepalive::LoginRateLimiter::new(max_attempts, window_ms);
    }

    /// Advance the session's monotonic clock used by `LoginRateLimiter` (`SEC-05`).
    pub fn set_now_ms(&mut self, now_ms: u64) {
        self.clock_tick_ms = now_ms;
    }

    pub fn state(&self) -> SessionState {
        self.state
    }

    pub fn record(&self) -> &SessionRecord {
        &self.record
    }

    pub fn calls_seed(&self) -> Option<i64> {
        self.calls_seed
    }

    pub fn set_integrity(&mut self, integrity: IntegrityBaseline) {
        self.integrity = integrity;
        self.cached_attestation = None;
    }

    /// Compute (and cache per `calls_seed`) the 96-byte native attestation blob
    /// mirroring `defpackage/l2a.java` + `CallsSdkInitializer.initializeSessionSeed`.
    fn session_attestation(&mut self) -> Option<Vec<u8>> {
        let seed = self.calls_seed?;
        if let Some((cached_seed, bytes)) = self.cached_attestation {
            if cached_seed == seed {
                return Some(bytes.to_vec());
            }
        }
        let bytes = self
            .integrity
            .compute_session_seed(seed, &self.record.device_id);
        self.cached_attestation = Some((seed, bytes));
        Some(bytes.to_vec())
    }

    fn alloc_seq(&mut self) -> u16 {
        self.next_seq = self.next_seq.wrapping_add(1);
        if self.next_seq == 0 {
            self.next_seq = 1;
        }
        self.next_seq
    }

    fn enqueue_request<T: serde::Serialize>(
        &mut self,
        opcode: Opcode,
        body: &T,
    ) -> Result<Packet, CoreError> {
        self.enqueue_tracked(InFlightKind::Simple(opcode), body)
    }

    fn enqueue_tracked<T: serde::Serialize>(
        &mut self,
        kind: InFlightKind,
        body: &T,
    ) -> Result<Packet, CoreError> {
        let seq = self.alloc_seq();
        let pkt = Packet::from_msgpack(PacketCmd::RequestOrNotif, seq, kind.opcode(), body)?;
        self.in_flight.insert(seq, kind);
        Ok(pkt)
    }

    fn ensure_logged_in(&self, op_name: &'static str) -> Result<(), CoreError> {
        if self.state != SessionState::LoggedIn {
            return Err(CoreError::InvalidState(op_name));
        }
        Ok(())
    }

    /// Build and register a typed request, returning `(seq, Packet)` so an async host
    /// can correlate the raw response packet with a `oneshot::Sender`.
    pub fn build_rpc_request<T: serde::Serialize>(
        &mut self,
        opcode: Opcode,
        body: &T,
    ) -> Result<(u16, Packet), CoreError> {
        if self.state == SessionState::Disconnected {
            return Err(CoreError::InvalidState(
                "cannot send RPC while disconnected",
            ));
        }
        if opcode.is_push_only() {
            return Err(CoreError::InvalidState(
                "push-only opcode cannot be sent as a client RPC",
            ));
        }
        let seq = self.alloc_seq();
        let pkt = Packet::from_msgpack(PacketCmd::RequestOrNotif, seq, opcode, body)?;
        self.in_flight.insert(seq, InFlightKind::RawRpc(opcode));
        Ok((seq, pkt))
    }

    /// Build and register a pre-encoded MessagePack RPC request, returning `(seq, Packet)`.
    pub fn build_raw_rpc_packet(
        &mut self,
        opcode: Opcode,
        payload: Vec<u8>,
    ) -> Result<(u16, Packet), CoreError> {
        if self.state == SessionState::Disconnected {
            return Err(CoreError::InvalidState(
                "cannot send RPC while disconnected",
            ));
        }
        if opcode.is_push_only() {
            return Err(CoreError::InvalidState(
                "push-only opcode cannot be sent as a client RPC",
            ));
        }
        let seq = self.alloc_seq();
        let pkt = Packet::new(PacketCmd::RequestOrNotif, seq, opcode, payload);
        self.in_flight.insert(seq, InFlightKind::RawRpc(opcode));
        Ok((seq, pkt))
    }

    /// Notify the state machine that the underlying TLS socket connected.
    /// Emits `SESSION_INIT (6)` immediately.
    pub fn on_connected(&mut self) -> Result<Vec<SessionAction>, CoreError> {
        self.in_flight.clear();
        self.calls_seed = None;
        self.cached_attestation = None;
        self.state = SessionState::Initializing;

        let req = SessionInitRequest {
            user_agent: self.record.user_agent.clone(),
            device_id: self.record.device_id.clone(),
            client_session_id: self.record.client_session_id,
            mt_instance_id: self.record.mt_instance_id.clone(),
        };
        let pkt = self.enqueue_request(Opcode::SessionInit, &req)?;
        Ok(vec![SessionAction::SendPacket(pkt)])
    }

    /// Notify the state machine that the transport disconnected.
    pub fn on_disconnected(&mut self) {
        self.state = SessionState::Disconnected;
        self.calls_seed = None;
        self.cached_attestation = None;
        self.in_flight.clear();
    }

    /// Queue a `PING (1)` keepalive frame.
    pub fn request_ping(
        &mut self,
        interactive: Option<bool>,
    ) -> Result<Vec<SessionAction>, CoreError> {
        if self.state == SessionState::Disconnected {
            return Err(CoreError::InvalidState(
                "cannot send PING while disconnected",
            ));
        }
        let seq = self.alloc_seq();
        let pkt = if interactive.is_some() {
            Packet::from_msgpack(
                PacketCmd::RequestOrNotif,
                seq,
                Opcode::Ping,
                &PingRequest { interactive },
            )?
        } else {
            Packet::empty(PacketCmd::RequestOrNotif, seq, Opcode::Ping)
        };
        self.in_flight
            .insert(seq, InFlightKind::Simple(Opcode::Ping));
        Ok(vec![SessionAction::SendPacket(pkt)])
    }

    /// Start or resend SMS verification (`AUTH_REQUEST (17)`).
    /// Persists a `CodeRequested` checkpoint BEFORE emitting the wire packet.
    pub fn request_auth_code(
        &mut self,
        phone: String,
        resend: bool,
        now_ms: i64,
    ) -> Result<Vec<SessionAction>, CoreError> {
        if self.state != SessionState::Ready {
            return Err(CoreError::InvalidState(
                "SESSION_INIT must complete before AUTH_REQUEST",
            ));
        }

        self.record.auth_checkpoint = Some(AuthCheckpoint::CodeRequested {
            phone: phone.clone(),
            requested_at_ms: now_ms,
            verify_token: None,
            code_length: None,
            track_id: None,
        });

        let mode = self.session_attestation();
        let req = AuthRequest {
            phone,
            request_type: if resend {
                AuthRequestType::Resend
            } else {
                AuthRequestType::StartAuth
            },
            mode,
        };
        let pkt = self.enqueue_request(Opcode::AuthRequest, &req)?;
        Ok(vec![
            SessionAction::PersistSession(Box::new(self.record.clone())),
            SessionAction::SendPacket(pkt),
        ])
    }

    /// Submit SMS verification code (`AUTH (18)`) using the persisted checkpoint's `verify_token`.
    pub fn submit_auth_code(
        &mut self,
        verify_code: String,
    ) -> Result<Vec<SessionAction>, CoreError> {
        if self.state != SessionState::Ready {
            return Err(CoreError::InvalidState(
                "SESSION_INIT must complete before AUTH",
            ));
        }
        let verify_token = match &self.record.auth_checkpoint {
            Some(AuthCheckpoint::CodeRequested {
                verify_token: Some(tok),
                ..
            }) => tok.clone(),
            _ => {
                return Err(CoreError::MissingCredential(
                    "no verify_token in auth_checkpoint; call request_auth_code first",
                ))
            }
        };

        let req = AuthCheckCodeRequest::check_code(verify_token, verify_code);
        let pkt = self.enqueue_request(Opcode::Auth, &req)?;
        Ok(vec![SessionAction::SendPacket(pkt)])
    }

    /// Complete registration for a brand-new account (`AUTH_CONFIRM (23)`).
    pub fn confirm_registration(
        &mut self,
        first_name: String,
        last_name: Option<String>,
    ) -> Result<Vec<SessionAction>, CoreError> {
        if self.state != SessionState::Ready {
            return Err(CoreError::InvalidState(
                "SESSION_INIT must complete before AUTH_CONFIRM",
            ));
        }
        let register_token = match &self.record.auth_checkpoint {
            Some(AuthCheckpoint::AwaitingRegistration { register_token, .. }) => {
                register_token.clone()
            }
            _ => {
                return Err(CoreError::MissingCredential(
                    "no register_token in auth_checkpoint",
                ))
            }
        };

        let req = AuthConfirmRequest::register(register_token, first_name, last_name);
        let pkt = self.enqueue_request(Opcode::AuthConfirm, &req)?;
        Ok(vec![SessionAction::SendPacket(pkt)])
    }

    /// Submit 2FA cloud password (`AUTH_LOGIN_CHECK_PASSWORD (115)`) using the saved `trackId`.
    pub fn submit_auth_password(
        &mut self,
        password: String,
    ) -> Result<Vec<SessionAction>, CoreError> {
        if self.state != SessionState::Ready {
            return Err(CoreError::InvalidState(
                "SESSION_INIT must complete before AUTH_LOGIN_CHECK_PASSWORD",
            ));
        }
        let track_id = match &self.record.auth_checkpoint {
            Some(AuthCheckpoint::AwaitingPassword { track_id, .. }) if !track_id.is_empty() => {
                track_id.clone()
            }
            _ => {
                return Err(CoreError::MissingCredential(
                    "no 2FA track_id in auth_checkpoint",
                ))
            }
        };

        let req = AuthLoginCheckPasswordRequest { track_id, password };
        let pkt = self.enqueue_request(Opcode::AuthLoginCheckPassword, &req)?;
        Ok(vec![SessionAction::SendPacket(pkt)])
    }

    /// Authenticate the initialized session using the stored `LOGIN` token (`LOGIN (19)`).
    pub fn request_login(&mut self, interactive: bool) -> Result<Vec<SessionAction>, CoreError> {
        if self.state != SessionState::Ready {
            return Err(CoreError::InvalidState(
                "SESSION_INIT must complete before LOGIN",
            ));
        }
        let token = self
            .record
            .login_token
            .clone()
            .ok_or(CoreError::MissingCredential(
                "no login_token in session record",
            ))?;
        if self.clock_tick_ms > 0
            && !self
                .login_limiter
                .check_and_record(&token, self.clock_tick_ms)
        {
            return Err(CoreError::InvalidState(
                "LOGIN rate limit exceeded for current token",
            ));
        }

        let mut req = LoginRequest::fresh(token, interactive);
        req.last_login = self.record.last_login_ms;
        req.chat_cache_fingerprint = self.session_attestation();
        let pkt = self.enqueue_request(Opcode::Login, &req)?;
        Ok(vec![SessionAction::SendPacket(pkt)])
    }

    /// Fetch user/contact profiles (`CONTACT_INFO (32)`).
    pub fn request_contact_info(
        &mut self,
        contact_ids: Vec<i64>,
        chat_id: Option<i64>,
    ) -> Result<Vec<SessionAction>, CoreError> {
        self.ensure_logged_in("LOGIN must complete before CONTACT_INFO")?;
        if contact_ids.is_empty() {
            return Ok(Vec::new());
        }
        let req = ContactInfoRequest {
            contact_ids,
            chat_id,
        };
        let pkt = self.enqueue_request(Opcode::ContactInfo, &req)?;
        Ok(vec![SessionAction::SendPacket(pkt)])
    }

    /// Load message history for a chat (`CHAT_HISTORY (49)`).
    pub fn request_chat_history(
        &mut self,
        chat_id: i64,
        from_ms: i64,
        backward: i32,
        forward: i32,
    ) -> Result<Vec<SessionAction>, CoreError> {
        self.ensure_logged_in("LOGIN must complete before CHAT_HISTORY")?;
        let req = ChatHistoryRequest::new(chat_id, from_ms, backward, forward);
        let pkt = self.enqueue_tracked(InFlightKind::ChatHistory { chat_id }, &req)?;
        Ok(vec![SessionAction::SendPacket(pkt)])
    }

    /// Send a text message or reply (`MSG_SEND (64)`).
    pub fn send_text_message(
        &mut self,
        chat_id: i64,
        user_id: Option<i64>,
        cid: i64,
        text: String,
        reply_to_message_id: Option<i64>,
    ) -> Result<Vec<SessionAction>, CoreError> {
        self.ensure_logged_in("LOGIN must complete before MSG_SEND")?;
        let req = MsgSendRequest::text(chat_id, user_id, cid, text, reply_to_message_id);
        let pkt = self.enqueue_tracked(InFlightKind::MsgSend { chat_id, cid }, &req)?;
        Ok(vec![SessionAction::SendPacket(pkt)])
    }

    /// Edit an existing message (`MSG_EDIT (67)`).
    pub fn edit_message(
        &mut self,
        chat_id: i64,
        message_id: i64,
        text: String,
    ) -> Result<Vec<SessionAction>, CoreError> {
        self.ensure_logged_in("LOGIN must complete before MSG_EDIT")?;
        let req = MsgEditRequest::text(chat_id, message_id, text);
        let pkt = self.enqueue_tracked(InFlightKind::MsgEdit { chat_id }, &req)?;
        Ok(vec![SessionAction::SendPacket(pkt)])
    }

    /// Delete one or more messages (`MSG_DELETE (66)`).
    pub fn delete_messages(
        &mut self,
        chat_id: i64,
        message_ids: Vec<i64>,
        for_me: bool,
    ) -> Result<Vec<SessionAction>, CoreError> {
        self.ensure_logged_in("LOGIN must complete before MSG_DELETE")?;
        if message_ids.is_empty() {
            return Ok(Vec::new());
        }
        let req = MsgDeleteRequest::regular(chat_id, message_ids, for_me);
        let pkt = self.enqueue_tracked(InFlightKind::MsgDelete, &req)?;
        Ok(vec![SessionAction::SendPacket(pkt)])
    }

    /// Mark messages up to `mark_ms` as read (`CHAT_MARK (50)`).
    pub fn mark_chat_read(
        &mut self,
        chat_id: i64,
        mark_ms: i64,
        message_id: Option<i64>,
    ) -> Result<Vec<SessionAction>, CoreError> {
        self.ensure_logged_in("LOGIN must complete before CHAT_MARK")?;
        let req = ChatMarkRequest::read_message(chat_id, mark_ms, message_id);
        let pkt = self.enqueue_tracked(InFlightKind::ChatMark { chat_id }, &req)?;
        Ok(vec![SessionAction::SendPacket(pkt)])
    }

    /// Send typing indicator (`MSG_TYPING (65)`).
    pub fn send_typing(&mut self, chat_id: i64) -> Result<Vec<SessionAction>, CoreError> {
        self.ensure_logged_in("LOGIN must complete before MSG_TYPING")?;
        let req = MsgTypingRequest {
            chat_id,
            typing_type: None,
        };
        let pkt = self.enqueue_request(Opcode::MsgTyping, &req)?;
        Ok(vec![SessionAction::SendPacket(pkt)])
    }

    /// Process a decoded incoming packet from the transport.
    pub fn on_packet(&mut self, packet: Packet) -> Result<Vec<SessionAction>, CoreError> {
        let opcode = packet.opcode_enum();
        let seq = packet.seq;

        match packet.cmd {
            PacketCmd::RequestOrNotif => self.handle_server_notif(opcode, seq, packet),
            PacketCmd::ResponseErr => {
                let pending = self.in_flight.remove(&seq);
                let err_opcode = pending.map(InFlightKind::opcode).unwrap_or(opcode);
                let error: TamError = packet.decode_msgpack()?;
                let mut actions = Vec::new();
                if let Some(InFlightKind::RawRpc(op)) = pending {
                    actions.push(SessionAction::Event(SessionEvent::RpcResponse {
                        seq,
                        opcode: op,
                        result: Err(error.clone()),
                    }));
                } else {
                    if let Some(InFlightKind::MsgSend { chat_id, cid }) = pending {
                        actions.push(SessionAction::Event(SessionEvent::MessageSendFailed {
                            chat_id,
                            cid,
                            error: error.clone(),
                        }));
                    }
                    actions.push(SessionAction::Event(SessionEvent::ServerError {
                        opcode: err_opcode,
                        seq,
                        error: error.clone(),
                    }));
                }
                if error.is_proto_state() {
                    self.on_disconnected();
                    actions.push(SessionAction::CloseAndReconnect {
                        reason: "server returned proto.state".to_owned(),
                    });
                }
                Ok(actions)
            }
            PacketCmd::NotFound => {
                let pending = self.in_flight.remove(&seq);
                if let Some(InFlightKind::RawRpc(op)) = pending {
                    Ok(vec![SessionAction::Event(SessionEvent::RpcNotFound {
                        seq,
                        opcode: op,
                    })])
                } else {
                    let op = pending.map(InFlightKind::opcode).unwrap_or(opcode);
                    Ok(vec![SessionAction::Event(SessionEvent::ProtocolWarning(
                        format!("server returned NotFound for seq={seq}, opcode={op}"),
                    ))])
                }
            }
            PacketCmd::ResponseOk => {
                let Some(pending) = self.in_flight.remove(&seq) else {
                    return Ok(vec![SessionAction::Event(SessionEvent::ProtocolWarning(
                        format!("unexpected response for unknown seq={seq}, opcode={opcode}"),
                    ))]);
                };
                self.handle_response_ok(pending, seq, packet)
            }
            PacketCmd::Unknown(other) => {
                Ok(vec![SessionAction::Event(SessionEvent::ProtocolWarning(
                    format!("unrecognized cmd={other} for seq={seq}, opcode={opcode}"),
                ))])
            }
            other => Ok(vec![SessionAction::Event(SessionEvent::ProtocolWarning(
                format!("unhandled cmd={other:?} for seq={seq}, opcode={opcode}"),
            ))]),
        }
    }

    fn handle_server_notif(
        &mut self,
        opcode: Opcode,
        seq: u16,
        packet: Packet,
    ) -> Result<Vec<SessionAction>, CoreError> {
        match opcode {
            Opcode::NotifMessage => {
                let notif: NotifMessage = packet.decode_msgpack()?;
                let ack = notif.to_ack();
                let ack_pkt =
                    Packet::from_msgpack(PacketCmd::ResponseOk, seq, Opcode::NotifMessage, &ack)?;
                Ok(vec![
                    SessionAction::SendPacket(ack_pkt),
                    SessionAction::Event(SessionEvent::IncomingMessage(Box::new(notif))),
                ])
            }
            Opcode::NotifTyping => {
                let notif: NotifTyping = packet.decode_msgpack()?;
                Ok(vec![SessionAction::Event(SessionEvent::TypingUpdate(
                    notif,
                ))])
            }
            Opcode::NotifMark => {
                let notif: NotifMark = packet.decode_msgpack()?;
                Ok(vec![SessionAction::Event(SessionEvent::ReadMarkUpdate(
                    notif,
                ))])
            }
            Opcode::NotifChat => {
                let notif: NotifChat = packet.decode_msgpack()?;
                Ok(vec![SessionAction::Event(SessionEvent::ChatUpdated(
                    Box::new(notif.chat),
                ))])
            }
            Opcode::NotifMsgDelete => {
                let notif: NotifMsgDelete = packet.decode_msgpack()?;
                Ok(vec![SessionAction::Event(
                    SessionEvent::IncomingMessagesDeleted(notif),
                )])
            }
            Opcode::NotifMsgDeleteRange => {
                let notif: NotifMsgDeleteRange = packet.decode_msgpack()?;
                Ok(vec![SessionAction::Event(
                    SessionEvent::IncomingMessagesDeletedRange(Box::new(notif)),
                )])
            }
            Opcode::NotifAttach => {
                let notif: NotifAttach = packet.decode_msgpack()?;
                Ok(vec![SessionAction::Event(SessionEvent::AttachUpdated(
                    notif,
                ))])
            }
            Opcode::NotifChatMessagePinned => {
                let notif: PinnedMessagesStateEnvelope = packet.decode_msgpack()?;
                Ok(vec![SessionAction::Event(
                    SessionEvent::PinnedMessagesUpdated(notif),
                )])
            }
            Opcode::NotifAssetsUpdate => {
                let notif: NotifAssetsUpdate = packet.decode_msgpack()?;
                Ok(vec![SessionAction::Event(SessionEvent::AssetsUpdated(
                    Box::new(notif),
                ))])
            }
            Opcode::NotifContact => {
                let notif: NotifContact = packet.decode_msgpack()?;
                Ok(vec![SessionAction::Event(SessionEvent::ContactUpdated(
                    Box::new(notif),
                ))])
            }
            Opcode::NotifContactSort => {
                Ok(vec![SessionAction::Event(SessionEvent::ContactSortUpdated)])
            }
            Opcode::NotifPresence => {
                let notif: NotifPresence = packet.decode_msgpack()?;
                Ok(vec![SessionAction::Event(SessionEvent::PresenceUpdate(
                    notif,
                ))])
            }
            Opcode::NotifMsgReactionsChanged => {
                let notif: NotifMsgReactionsChanged = packet.decode_msgpack()?;
                Ok(vec![SessionAction::Event(SessionEvent::ReactionsChanged(
                    notif,
                ))])
            }
            Opcode::NotifMsgYouReacted => {
                let notif: NotifMsgYouReacted = packet.decode_msgpack()?;
                Ok(vec![SessionAction::Event(SessionEvent::YouReacted(notif))])
            }
            Opcode::NotifFolders => {
                let notif: NotifFolders = packet.decode_msgpack()?;
                Ok(vec![SessionAction::Event(SessionEvent::FoldersUpdated(
                    notif,
                ))])
            }
            Opcode::NotifProfile => {
                let notif: NotifProfile = packet.decode_msgpack()?;
                Ok(vec![SessionAction::Event(SessionEvent::ProfileUpdated(
                    Box::new(notif),
                ))])
            }
            Opcode::NotifStoriesUpdate => {
                let notif: NotifStoriesUpdate = packet.decode_msgpack()?;
                Ok(vec![SessionAction::Event(SessionEvent::StoriesUpdated(
                    notif,
                ))])
            }
            Opcode::NotifCallStart => {
                let notif: NotifCallStart = packet.decode_msgpack()?;
                Ok(vec![SessionAction::Event(SessionEvent::CallStart(
                    Box::new(notif),
                ))])
            }
            Opcode::NotifCallHistory => {
                let notif: NotifCallHistory = packet.decode_msgpack()?;
                Ok(vec![SessionAction::Event(
                    SessionEvent::CallHistoryUpdated(notif),
                )])
            }
            Opcode::NotifCallbackAnswer => {
                let notif: NotifCallbackAnswer = packet.decode_msgpack()?;
                Ok(vec![SessionAction::Event(SessionEvent::CallbackAnswer(
                    notif,
                ))])
            }
            Opcode::NotifMsgDelayed => {
                let notif: NotifMsgDelayed = packet.decode_msgpack()?;
                Ok(vec![SessionAction::Event(
                    SessionEvent::DelayedMessageUpdated(Box::new(notif)),
                )])
            }
            Opcode::NotifTranscription => {
                let notif: NotifTranscription = packet.decode_msgpack()?;
                Ok(vec![SessionAction::Event(
                    SessionEvent::TranscriptionUpdated(notif),
                )])
            }
            Opcode::NotifBanners => {
                let notif: NotifBanners = packet.decode_msgpack()?;
                Ok(vec![SessionAction::Event(SessionEvent::BannersUpdated(
                    notif,
                ))])
            }
            Opcode::NotifConfig => {
                let notif: NotifConfig = packet.decode_msgpack()?;
                Ok(vec![SessionAction::Event(SessionEvent::ConfigUpdated(
                    notif,
                ))])
            }
            Opcode::NotifLocation => {
                let notif: NotifLocation = packet.decode_msgpack()?;
                Ok(vec![SessionAction::Event(SessionEvent::LocationUpdated(
                    notif,
                ))])
            }
            Opcode::NotifLocationRequest => {
                let notif: NotifLocationRequest = packet.decode_msgpack()?;
                Ok(vec![SessionAction::Event(SessionEvent::LocationRequested(
                    notif,
                ))])
            }
            Opcode::Reconnect => {
                self.on_disconnected();
                Ok(vec![SessionAction::CloseAndReconnect {
                    reason: "server requested RECONNECT".to_owned(),
                }])
            }
            _ => {
                let payload = packet.decode_value()?;
                Ok(vec![SessionAction::Event(SessionEvent::Notification {
                    opcode,
                    seq,
                    payload,
                })])
            }
        }
    }

    fn handle_response_ok(
        &mut self,
        pending: InFlightKind,
        seq: u16,
        packet: Packet,
    ) -> Result<Vec<SessionAction>, CoreError> {
        match pending {
            InFlightKind::Simple(Opcode::SessionInit) => {
                let resp: SessionInitResponse = packet.decode_msgpack()?;
                self.calls_seed = resp.calls_seed;
                self.cached_attestation = None;
                self.state = SessionState::Ready;
                Ok(vec![SessionAction::Event(SessionEvent::Initialized(resp))])
            }
            InFlightKind::Simple(Opcode::Ping) => {
                Ok(vec![SessionAction::Event(SessionEvent::Pong { seq })])
            }
            InFlightKind::Simple(Opcode::AuthRequest) => {
                let resp: AuthRequestResponse = packet.decode_msgpack()?;
                if let Some(AuthCheckpoint::CodeRequested {
                    verify_token,
                    code_length,
                    track_id,
                    ..
                }) = &mut self.record.auth_checkpoint
                {
                    if !resp.token.is_empty() {
                        *verify_token = Some(resp.token.clone());
                    }
                    if resp.code_length > 0 {
                        *code_length = Some(resp.code_length);
                    }
                    if resp.track_id.is_some() {
                        *track_id = resp.track_id.clone();
                    }
                }
                Ok(vec![
                    SessionAction::PersistSession(Box::new(self.record.clone())),
                    SessionAction::Event(SessionEvent::AuthCodeRequested(resp)),
                ])
            }
            InFlightKind::Simple(Opcode::Auth) => {
                let resp: AuthResponse = packet.decode_msgpack()?;
                let phone = match &self.record.auth_checkpoint {
                    Some(AuthCheckpoint::CodeRequested { phone, .. }) => phone.clone(),
                    _ => String::new(),
                };
                if let Some(login_token) = resp.login_token() {
                    self.record.login_token = Some(login_token.to_owned());
                    self.record.auth_checkpoint = None;
                } else if let Some(register_token) = resp.register_token() {
                    self.record.auth_checkpoint = Some(AuthCheckpoint::AwaitingRegistration {
                        phone,
                        register_token: register_token.to_owned(),
                    });
                } else if let Some(challenge) = &resp.password_challenge {
                    self.record.auth_checkpoint = Some(AuthCheckpoint::AwaitingPassword {
                        phone,
                        track_id: challenge.track_id.clone(),
                        hint: challenge.hint.clone(),
                        email: challenge.email.clone(),
                    });
                }
                Ok(vec![
                    SessionAction::PersistSession(Box::new(self.record.clone())),
                    SessionAction::Event(SessionEvent::AuthVerified(resp)),
                ])
            }
            InFlightKind::Simple(Opcode::AuthLoginCheckPassword) => {
                let resp: AuthLoginCheckPasswordResponse = packet.decode_msgpack()?;
                if let Some(login_token) = resp.login_token() {
                    self.record.login_token = Some(login_token.to_owned());
                    self.record.auth_checkpoint = None;
                }
                Ok(vec![
                    SessionAction::PersistSession(Box::new(self.record.clone())),
                    SessionAction::Event(SessionEvent::AuthPasswordVerified(resp)),
                ])
            }
            InFlightKind::Simple(Opcode::AuthConfirm) => {
                let resp: AuthConfirmResponse = packet.decode_msgpack()?;
                if !resp.token.is_empty() {
                    self.record.login_token = Some(resp.token.clone());
                    self.record.auth_checkpoint = None;
                }
                Ok(vec![
                    SessionAction::PersistSession(Box::new(self.record.clone())),
                    SessionAction::Event(SessionEvent::AuthConfirmed(resp)),
                ])
            }
            InFlightKind::Simple(Opcode::Login) => {
                let resp: LoginResponse = packet.decode_msgpack()?;
                self.state = SessionState::LoggedIn;
                let mut actions = Vec::new();
                let mut should_persist = false;
                if let Some(new_token) = resp.token.as_deref().filter(|t| !t.is_empty()) {
                    self.record.login_token = Some(new_token.to_owned());
                    should_persist = true;
                }
                if resp.time > 0 {
                    self.record.last_login_ms = Some(resp.time);
                }
                if should_persist {
                    actions.push(SessionAction::PersistSession(Box::new(self.record.clone())));
                }
                actions.push(SessionAction::Event(SessionEvent::LoggedIn(Box::new(resp))));
                Ok(actions)
            }
            InFlightKind::Simple(Opcode::ContactInfo) => {
                let resp: ContactInfoResponse = packet.decode_msgpack()?;
                Ok(vec![SessionAction::Event(SessionEvent::ContactsLoaded(
                    resp.contacts,
                ))])
            }
            InFlightKind::Simple(Opcode::MsgTyping) => Ok(Vec::new()),
            InFlightKind::ChatHistory { chat_id } => {
                let response: ChatHistoryResponse = packet.decode_msgpack()?;
                Ok(vec![SessionAction::Event(
                    SessionEvent::ChatHistoryLoaded {
                        chat_id,
                        response: Box::new(response),
                    },
                )])
            }
            InFlightKind::MsgSend { chat_id, cid } => {
                let response: MsgSendResponse = packet.decode_msgpack()?;
                Ok(vec![SessionAction::Event(SessionEvent::MessageSent {
                    chat_id,
                    cid,
                    response: Box::new(response),
                })])
            }
            InFlightKind::MsgEdit { chat_id } => {
                let response: MsgEditResponse = packet.decode_msgpack()?;
                Ok(vec![SessionAction::Event(SessionEvent::MessageEdited {
                    chat_id,
                    response: Box::new(response),
                })])
            }
            InFlightKind::MsgDelete => {
                let response: MsgDeleteResponse = packet.decode_msgpack()?;
                Ok(vec![SessionAction::Event(SessionEvent::MessagesDeleted(
                    response,
                ))])
            }
            InFlightKind::ChatMark { chat_id } => {
                let response: ChatMarkResponse = packet.decode_msgpack()?;
                Ok(vec![SessionAction::Event(SessionEvent::ChatMarkedRead {
                    chat_id,
                    response,
                })])
            }
            InFlightKind::RawRpc(op) => Ok(vec![SessionAction::Event(SessionEvent::RpcResponse {
                seq,
                opcode: op,
                result: Ok(packet),
            })]),
            InFlightKind::Simple(other) => {
                let payload = packet.decode_value()?;
                Ok(vec![SessionAction::Event(SessionEvent::Notification {
                    opcode: other,
                    seq,
                    payload,
                })])
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::traits::{MemoryStore, SessionStore};
    use max_proto::payload::{Message, NotifMessageAck, TokenAttr};
    use std::collections::BTreeMap;

    fn make_logged_in_session() -> MobileSession {
        let mut rec = SessionRecord::new_random(1_700_000_000_000);
        rec.login_token = Some("initial_tok".to_owned());
        let mut session = MobileSession::new(rec);
        let init_seq = match &session.on_connected().unwrap()[0] {
            SessionAction::SendPacket(p) => p.seq,
            _ => unreachable!(),
        };
        session
            .on_packet(
                Packet::from_msgpack(
                    PacketCmd::ResponseOk,
                    init_seq,
                    Opcode::SessionInit,
                    &SessionInitResponse {
                        calls_seed: Some(7),
                        ..Default::default()
                    },
                )
                .unwrap(),
            )
            .unwrap();
        let login_seq = match &session.request_login(true).unwrap()[0] {
            SessionAction::SendPacket(p) => p.seq,
            _ => unreachable!(),
        };
        session
            .on_packet(
                Packet::from_msgpack(
                    PacketCmd::ResponseOk,
                    login_seq,
                    Opcode::Login,
                    &LoginResponse {
                        time: 1_710_000_000_000,
                        ..Default::default()
                    },
                )
                .unwrap(),
            )
            .unwrap();
        assert_eq!(session.state(), SessionState::LoggedIn);
        session
    }

    #[test]
    fn handshake_ping_and_checkpoint_survive_restart() {
        let store = MemoryStore::default();
        let rec = SessionRecord::new_random(1_700_000_000_000);
        let mut session = MobileSession::new(rec);

        // 1. Connect -> emits SESSION_INIT
        let actions = session.on_connected().unwrap();
        assert_eq!(session.state(), SessionState::Initializing);
        let init_pkt = match &actions[0] {
            SessionAction::SendPacket(p) => p.clone(),
            other => panic!("expected SendPacket, got {other:?}"),
        };
        assert_eq!(init_pkt.opcode_enum(), Opcode::SessionInit);

        // 2. Receive SESSION_INIT response -> Ready
        let init_resp = SessionInitResponse {
            location: Some("RU".to_owned()),
            app_update_type: 0,
            reg_country_code: vec!["RU".to_owned()],
            recovery_url: None,
            calls_seed: Some(42),
            is_vpn: false,
        };
        let resp_pkt = Packet::from_msgpack(
            PacketCmd::ResponseOk,
            init_pkt.seq,
            Opcode::SessionInit,
            &init_resp,
        )
        .unwrap();
        let actions = session.on_packet(resp_pkt).unwrap();
        assert_eq!(session.state(), SessionState::Ready);
        assert!(matches!(
            actions[0],
            SessionAction::Event(SessionEvent::Initialized(_))
        ));

        // 3. Request auth code -> persists checkpoint BEFORE sending packet
        let actions = session
            .request_auth_code("+79990001122".to_owned(), false, 1_700_000_001_000)
            .unwrap();
        assert!(matches!(actions[0], SessionAction::PersistSession(_)));
        let auth_req_pkt = match &actions[1] {
            SessionAction::SendPacket(p) => p.clone(),
            other => panic!("expected SendPacket, got {other:?}"),
        };
        let decoded_auth_req: AuthRequest = auth_req_pkt.decode_msgpack().unwrap();
        let expected_attest = IntegrityBaseline::latest_arm64()
            .compute_session_seed(42, &session.record().device_id)
            .to_vec();
        assert_eq!(
            decoded_auth_req.mode.as_deref(),
            Some(expected_attest.as_slice())
        );

        // 4. Server responds with verify_token
        let auth_req_resp = AuthRequestResponse {
            token: "verify_tok_abc".to_owned(),
            code_length: 6,
            ..Default::default()
        };
        let actions = session
            .on_packet(
                Packet::from_msgpack(
                    PacketCmd::ResponseOk,
                    auth_req_pkt.seq,
                    Opcode::AuthRequest,
                    &auth_req_resp,
                )
                .unwrap(),
            )
            .unwrap();
        if let SessionAction::PersistSession(saved) = &actions[0] {
            store.save(saved).unwrap();
        } else {
            panic!("expected PersistSession");
        }

        // 5. Simulate process restart: reload from store and reconnect
        let reloaded = store.load().unwrap().unwrap();
        let mut session2 = MobileSession::new(reloaded);
        let init_actions = session2.on_connected().unwrap();
        let init_seq = match &init_actions[0] {
            SessionAction::SendPacket(p) => p.seq,
            _ => unreachable!(),
        };
        session2
            .on_packet(
                Packet::from_msgpack(
                    PacketCmd::ResponseOk,
                    init_seq,
                    Opcode::SessionInit,
                    &init_resp,
                )
                .unwrap(),
            )
            .unwrap();

        // 6. Submit SMS code using restored checkpoint
        let actions = session2.submit_auth_code("123456".to_owned()).unwrap();
        let auth_pkt = match &actions[0] {
            SessionAction::SendPacket(p) => p.clone(),
            _ => panic!("expected SendPacket"),
        };
        let mut token_attrs = BTreeMap::new();
        token_attrs.insert(
            "LOGIN".to_owned(),
            TokenAttr {
                token: "long_lived_login_tok".to_owned(),
                token_ttl: None,
            },
        );
        let auth_resp = AuthResponse {
            token_attrs,
            ..Default::default()
        };
        let actions = session2
            .on_packet(
                Packet::from_msgpack(
                    PacketCmd::ResponseOk,
                    auth_pkt.seq,
                    Opcode::Auth,
                    &auth_resp,
                )
                .unwrap(),
            )
            .unwrap();
        assert!(matches!(actions[0], SessionAction::PersistSession(_)));
        assert_eq!(
            session2.record().login_token.as_deref(),
            Some("long_lived_login_tok")
        );

        // 7. Login
        let actions = session2.request_login(true).unwrap();
        let login_pkt = match &actions[0] {
            SessionAction::SendPacket(p) => p.clone(),
            _ => panic!("expected SendPacket"),
        };
        let decoded_login: LoginRequest = login_pkt.decode_msgpack().unwrap();
        assert_eq!(
            decoded_login.chat_cache_fingerprint.as_deref(),
            Some(expected_attest.as_slice())
        );
        session2
            .on_packet(Packet::empty(
                PacketCmd::ResponseOk,
                login_pkt.seq,
                Opcode::Login,
            ))
            .unwrap();
        assert_eq!(session2.state(), SessionState::LoggedIn);
    }

    #[test]
    fn login_with_refreshed_token_persists_updated_record() {
        let mut rec = SessionRecord::new_random(1_700_000_000_000);
        rec.login_token = Some("old_tok".to_owned());
        let mut session = MobileSession::new(rec);

        let init_seq = match &session.on_connected().unwrap()[0] {
            SessionAction::SendPacket(p) => p.seq,
            _ => unreachable!(),
        };
        session
            .on_packet(
                Packet::from_msgpack(
                    PacketCmd::ResponseOk,
                    init_seq,
                    Opcode::SessionInit,
                    &SessionInitResponse::default(),
                )
                .unwrap(),
            )
            .unwrap();

        let login_seq = match &session.request_login(true).unwrap()[0] {
            SessionAction::SendPacket(p) => p.seq,
            _ => unreachable!(),
        };
        let login_resp = LoginResponse {
            token: Some("new_refreshed_tok".to_owned()),
            time: 1_710_123_456_789,
            ..Default::default()
        };
        let actions = session
            .on_packet(
                Packet::from_msgpack(PacketCmd::ResponseOk, login_seq, Opcode::Login, &login_resp)
                    .unwrap(),
            )
            .unwrap();

        assert_eq!(session.state(), SessionState::LoggedIn);
        assert_eq!(
            session.record().login_token.as_deref(),
            Some("new_refreshed_tok")
        );
        assert_eq!(session.record().last_login_ms, Some(1_710_123_456_789));
        assert!(matches!(actions[0], SessionAction::PersistSession(_)));
        assert!(matches!(
            actions[1],
            SessionAction::Event(SessionEvent::LoggedIn(_))
        ));
    }

    #[test]
    fn incoming_notif_message_auto_emits_protocol_ack_before_event() {
        let mut session = make_logged_in_session();
        let notif = NotifMessage {
            chat_id: 500,
            chat: Some(Chat {
                id: 500,
                chat_type: "CHAT".to_owned(),
                ..Default::default()
            }),
            post_id: Some(77),
            message: Message {
                id: 98765,
                sender: 20,
                time: 1_710_000_005_000,
                text: "Привет!".to_owned(),
                ..Default::default()
            },
            ..Default::default()
        };
        let incoming =
            Packet::from_msgpack(PacketCmd::RequestOrNotif, 321, Opcode::NotifMessage, &notif)
                .unwrap();

        let actions = session.on_packet(incoming).unwrap();
        assert_eq!(actions.len(), 2);

        let ack_pkt = match &actions[0] {
            SessionAction::SendPacket(p) => p,
            other => panic!("expected SendPacket ACK first, got {other:?}"),
        };
        assert_eq!(ack_pkt.cmd, PacketCmd::ResponseOk);
        assert_eq!(ack_pkt.seq, 321);
        assert_eq!(ack_pkt.opcode_enum(), Opcode::NotifMessage);
        let ack: NotifMessageAck = ack_pkt.decode_msgpack().unwrap();
        assert_eq!(ack.chat_id, 500);
        assert_eq!(ack.message_id, 98765);
        assert_eq!(ack.post_id, Some(77));
        assert_eq!(ack.chat_type.as_deref(), Some("GROUP_CHAT"));

        match &actions[1] {
            SessionAction::Event(SessionEvent::IncomingMessage(ev)) => {
                assert_eq!(ev.chat_id, 500);
                assert_eq!(ev.message.text, "Привет!");
            }
            other => panic!("expected IncomingMessage event, got {other:?}"),
        }
    }

    #[test]
    fn msg_send_and_chat_history_correlate_by_seq() {
        let mut session = make_logged_in_session();

        let send_actions = session
            .send_text_message(500, None, 424242, "hello".to_owned(), None)
            .unwrap();
        let send_pkt = match &send_actions[0] {
            SessionAction::SendPacket(p) => p.clone(),
            _ => unreachable!(),
        };

        let hist_actions = session
            .request_chat_history(500, 1_710_000_000_000, 40, 0)
            .unwrap();
        let hist_pkt = match &hist_actions[0] {
            SessionAction::SendPacket(p) => p.clone(),
            _ => unreachable!(),
        };

        // Respond out of order: history first, then send.
        let hist_events = session
            .on_packet(
                Packet::from_msgpack(
                    PacketCmd::ResponseOk,
                    hist_pkt.seq,
                    Opcode::ChatHistory,
                    &ChatHistoryResponse {
                        messages: vec![Message {
                            id: 1,
                            text: "older".to_owned(),
                            ..Default::default()
                        }],
                        chat: None,
                        message_ids: vec![1],
                    },
                )
                .unwrap(),
            )
            .unwrap();
        match &hist_events[0] {
            SessionAction::Event(SessionEvent::ChatHistoryLoaded { chat_id, response }) => {
                assert_eq!(*chat_id, 500);
                assert_eq!(response.messages.len(), 1);
            }
            other => panic!("unexpected {other:?}"),
        }

        let send_events = session
            .on_packet(
                Packet::from_msgpack(
                    PacketCmd::ResponseOk,
                    send_pkt.seq,
                    Opcode::MsgSend,
                    &MsgSendResponse {
                        chat_id: 500,
                        message: Some(Message {
                            id: 2,
                            cid: Some(424242),
                            text: "hello".to_owned(),
                            ..Default::default()
                        }),
                        ..Default::default()
                    },
                )
                .unwrap(),
            )
            .unwrap();
        match &send_events[0] {
            SessionAction::Event(SessionEvent::MessageSent {
                chat_id,
                cid,
                response,
            }) => {
                assert_eq!(*chat_id, 500);
                assert_eq!(*cid, 424242);
                assert_eq!(response.message.as_ref().unwrap().id, 2);
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn proto_state_error_triggers_reconnect() {
        let mut session = MobileSession::new(SessionRecord::new_random(1));
        let actions = session.on_connected().unwrap();
        let seq = match &actions[0] {
            SessionAction::SendPacket(p) => p.seq,
            _ => unreachable!(),
        };
        let err = TamError {
            error: "proto.state".to_owned(),
            message: Some("invalid state".to_owned()),
            ..Default::default()
        };
        let actions = session
            .on_packet(
                Packet::from_msgpack(PacketCmd::ResponseErr, seq, Opcode::SessionInit, &err)
                    .unwrap(),
            )
            .unwrap();
        assert_eq!(session.state(), SessionState::Disconnected);
        assert!(actions
            .iter()
            .any(|a| matches!(a, SessionAction::CloseAndReconnect { .. })));
    }

    #[test]
    fn twofa_password_flow_completes_and_persists_login_token() {
        use max_proto::payload::PasswordChallenge;

        let store = MemoryStore::default();
        let rec = SessionRecord::new_random(1_700_000_000_000);
        let mut session = MobileSession::new(rec);

        let init_actions = session.on_connected().unwrap();
        let init_seq = match &init_actions[0] {
            SessionAction::SendPacket(p) => p.seq,
            _ => unreachable!(),
        };
        let init_resp = SessionInitResponse {
            calls_seed: Some(99),
            ..Default::default()
        };
        session
            .on_packet(
                Packet::from_msgpack(
                    PacketCmd::ResponseOk,
                    init_seq,
                    Opcode::SessionInit,
                    &init_resp,
                )
                .unwrap(),
            )
            .unwrap();

        let actions = session
            .request_auth_code("+79990001122".to_owned(), false, 1_700_000_001_000)
            .unwrap();
        let auth_req_seq = match &actions[1] {
            SessionAction::SendPacket(p) => p.seq,
            _ => unreachable!(),
        };
        session
            .on_packet(
                Packet::from_msgpack(
                    PacketCmd::ResponseOk,
                    auth_req_seq,
                    Opcode::AuthRequest,
                    &AuthRequestResponse {
                        token: "verify_tok".to_owned(),
                        code_length: 6,
                        ..Default::default()
                    },
                )
                .unwrap(),
            )
            .unwrap();

        let actions = session.submit_auth_code("654321".to_owned()).unwrap();
        let auth_seq = match &actions[0] {
            SessionAction::SendPacket(p) => p.seq,
            _ => unreachable!(),
        };
        let auth_resp = AuthResponse {
            password_challenge: Some(PasswordChallenge {
                track_id: "track_2fa_123".to_owned(),
                hint: Some("my hint".to_owned()),
                email: None,
                config: None,
            }),
            ..Default::default()
        };
        let actions = session
            .on_packet(
                Packet::from_msgpack(PacketCmd::ResponseOk, auth_seq, Opcode::Auth, &auth_resp)
                    .unwrap(),
            )
            .unwrap();
        if let SessionAction::PersistSession(saved) = &actions[0] {
            store.save(saved).unwrap();
        } else {
            panic!("expected PersistSession");
        }

        // Reload after restart and finish 2FA password step
        let reloaded = store.load().unwrap().unwrap();
        let mut session2 = MobileSession::new(reloaded);
        let init_actions = session2.on_connected().unwrap();
        let init_seq = match &init_actions[0] {
            SessionAction::SendPacket(p) => p.seq,
            _ => unreachable!(),
        };
        session2
            .on_packet(
                Packet::from_msgpack(
                    PacketCmd::ResponseOk,
                    init_seq,
                    Opcode::SessionInit,
                    &init_resp,
                )
                .unwrap(),
            )
            .unwrap();

        let actions = session2
            .submit_auth_password("super_secret".to_owned())
            .unwrap();
        let pwd_pkt = match &actions[0] {
            SessionAction::SendPacket(p) => p.clone(),
            _ => panic!("expected SendPacket"),
        };
        assert_eq!(pwd_pkt.opcode_enum(), Opcode::AuthLoginCheckPassword);
        let decoded_req: AuthLoginCheckPasswordRequest = pwd_pkt.decode_msgpack().unwrap();
        assert_eq!(decoded_req.track_id, "track_2fa_123");
        assert_eq!(decoded_req.password, "super_secret");

        let mut token_attrs = BTreeMap::new();
        token_attrs.insert(
            "LOGIN".to_owned(),
            TokenAttr {
                token: "login_tok_after_2fa".to_owned(),
                token_ttl: None,
            },
        );
        let actions = session2
            .on_packet(
                Packet::from_msgpack(
                    PacketCmd::ResponseOk,
                    pwd_pkt.seq,
                    Opcode::AuthLoginCheckPassword,
                    &AuthLoginCheckPasswordResponse {
                        token_attrs,
                        profile: None,
                    },
                )
                .unwrap(),
            )
            .unwrap();
        assert!(matches!(actions[0], SessionAction::PersistSession(_)));
        assert_eq!(
            session2.record().login_token.as_deref(),
            Some("login_tok_after_2fa")
        );
        assert!(session2.record().auth_checkpoint.is_none());
    }

    #[test]
    fn build_rpc_request_correlates_ok_err_and_not_found() {
        use max_proto::payload::{EmptyRequest, SessionsInfoResponse};

        let mut session = make_logged_in_session();
        let (seq_ok, pkt_ok) = session
            .build_rpc_request(Opcode::SessionsInfo, &EmptyRequest::default())
            .unwrap();
        let (seq_err, _) = session
            .build_rpc_request(Opcode::FoldersGet, &EmptyRequest::default())
            .unwrap();
        let (seq_nf, _) = session
            .build_rpc_request(Opcode::MsgReaction, &EmptyRequest::default())
            .unwrap();
        assert_eq!(pkt_ok.seq, seq_ok);

        // Out-of-order responses
        let actions_nf = session
            .on_packet(Packet::empty(
                PacketCmd::NotFound,
                seq_nf,
                Opcode::MsgReaction,
            ))
            .unwrap();
        assert!(matches!(
            actions_nf.as_slice(),
            [SessionAction::Event(SessionEvent::RpcNotFound {
                seq,
                opcode: Opcode::MsgReaction
            })] if *seq == seq_nf
        ));

        let err = TamError {
            error: "not.ready".into(),
            ..Default::default()
        };
        let actions_err = session
            .on_packet(
                Packet::from_msgpack(PacketCmd::ResponseErr, seq_err, Opcode::FoldersGet, &err)
                    .unwrap(),
            )
            .unwrap();
        assert!(matches!(
            actions_err.as_slice(),
            [SessionAction::Event(SessionEvent::RpcResponse {
                seq,
                opcode: Opcode::FoldersGet,
                result: Err(e)
            })] if *seq == seq_err && e.is_retryable()
        ));

        let actions_ok = session
            .on_packet(
                Packet::from_msgpack(
                    PacketCmd::ResponseOk,
                    seq_ok,
                    Opcode::SessionsInfo,
                    &SessionsInfoResponse::default(),
                )
                .unwrap(),
            )
            .unwrap();
        assert!(matches!(
            actions_ok.as_slice(),
            [SessionAction::Event(SessionEvent::RpcResponse {
                seq,
                opcode: Opcode::SessionsInfo,
                result: Ok(_)
            })] if *seq == seq_ok
        ));
    }

    #[test]
    fn handles_new_server_notifications_and_masks_record_debug() {
        use max_proto::payload::{Folder, Presence, Profile};

        let mut rec = SessionRecord::new_random(1);
        rec.login_token = Some("super_secret_login_tok".into());
        rec.auth_checkpoint = Some(AuthCheckpoint::CodeRequested {
            phone: "+79990001122".into(),
            requested_at_ms: 1,
            verify_token: Some("super_secret_verify_tok".into()),
            code_length: Some(6),
            track_id: Some("super_secret_track".into()),
        });
        let dbg = format!("{rec:?}");
        assert!(!dbg.contains("super_secret_login_tok"));
        assert!(!dbg.contains("super_secret_verify_tok"));
        assert!(!dbg.contains("super_secret_track"));
        assert!(dbg.contains("[REDACTED]"));

        let mut session = make_logged_in_session();
        let pres = NotifPresence {
            user_id: 20,
            presence: Presence {
                seen: 1_710_000_000,
                status: Some(1),
            },
        };
        let actions = session
            .on_packet(
                Packet::from_msgpack(PacketCmd::RequestOrNotif, 0, Opcode::NotifPresence, &pres)
                    .unwrap(),
            )
            .unwrap();
        assert!(matches!(
            actions.as_slice(),
            [SessionAction::Event(SessionEvent::PresenceUpdate(p))] if p.user_id == 20
        ));

        let folders = NotifFolders {
            folder_sync: 5,
            folders: vec![Folder {
                id: "f1".into(),
                title: "Избранное".into(),
                ..Default::default()
            }],
            folders_order: vec!["f1".into()],
        };
        let actions = session
            .on_packet(
                Packet::from_msgpack(PacketCmd::RequestOrNotif, 0, Opcode::NotifFolders, &folders)
                    .unwrap(),
            )
            .unwrap();
        assert!(matches!(
            actions.as_slice(),
            [SessionAction::Event(SessionEvent::FoldersUpdated(f))] if f.folder_sync == 5
        ));

        let prof = NotifProfile {
            profile: Profile::default(),
        };
        let actions = session
            .on_packet(
                Packet::from_msgpack(PacketCmd::RequestOrNotif, 0, Opcode::NotifProfile, &prof)
                    .unwrap(),
            )
            .unwrap();
        assert!(matches!(
            actions.as_slice(),
            [SessionAction::Event(SessionEvent::ProfileUpdated(_))]
        ));

        let delayed = NotifMsgDelayed {
            chat_id: 500,
            user_id: 10,
            update_type_id: Some(1),
            message_ids: vec![77],
            ..Default::default()
        };
        let actions = session
            .on_packet(
                Packet::from_msgpack(
                    PacketCmd::RequestOrNotif,
                    0,
                    Opcode::NotifMsgDelayed,
                    &delayed,
                )
                .unwrap(),
            )
            .unwrap();
        assert!(matches!(
            actions.as_slice(),
            [SessionAction::Event(SessionEvent::DelayedMessageUpdated(n))] if n.chat_id == 500
        ));

        let tr = NotifTranscription {
            chat_id: 500,
            message_id: 77,
            media_id: 88,
            transcription: Some("Готово".into()),
            transcription_status: Some(1),
        };
        let actions = session
            .on_packet(
                Packet::from_msgpack(
                    PacketCmd::RequestOrNotif,
                    0,
                    Opcode::NotifTranscription,
                    &tr,
                )
                .unwrap(),
            )
            .unwrap();
        assert!(matches!(
            actions.as_slice(),
            [SessionAction::Event(SessionEvent::TranscriptionUpdated(t))] if t.transcription.as_deref() == Some("Готово")
        ));
    }

    #[test]
    fn mobile_session_selects_integrity_by_app_version() {
        let mut rec_old = SessionRecord::new_random(1_700_000_000_000);
        rec_old.user_agent = rec_old.user_agent.with_app_version("26.43.0", 6941);
        let s_old = MobileSession::new(rec_old);
        assert_eq!(s_old.integrity, IntegrityBaseline::max_26_43_0_arm64());

        let mut rec_44_0 = SessionRecord::new_random(1_700_000_000_000);
        rec_44_0.user_agent = rec_44_0.user_agent.with_app_version("26.44.0", 6948);
        let s_44_0 = MobileSession::new(rec_44_0);
        assert_eq!(s_44_0.integrity, IntegrityBaseline::max_26_44_0_arm64());

        let rec_new = SessionRecord::new_random(1_700_000_000_000);
        let s_new = MobileSession::new(rec_new);
        assert_eq!(s_new.integrity, IntegrityBaseline::latest_arm64());
    }
}
