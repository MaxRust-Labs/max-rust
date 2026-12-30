//! Portable, WebRTC-independent call runtime traits, TURN-over-proxy relay,
//! multi-device duplicate session guard, callout modes, and hold mic restore
//! (`0.41.0`: `CALLX-06..CALLX-11`).

use std::collections::HashSet;
use std::fmt;
use std::future::Future;
use std::net::{IpAddr, SocketAddr};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use tokio::io::copy_bidirectional;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{broadcast, watch, Mutex};

use crate::error::ClientError;

#[cfg(feature = "proxy")]
use max_transport_native::proxy::connect_tcp_through_proxy;
#[cfg(feature = "proxy")]
use max_transport_native::{Endpoint, ProxyConfig};

/// Boxed future helper matching the repository's trait style without requiring `async_trait`.
pub type CallBoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

// ---------------------------------------------------------------------------
// CALLX-06 · Portable `call-runtime` interfaces (independent of native WebRTC)
// ---------------------------------------------------------------------------

/// High-level call runtime event stream (`CALLX-06`).
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallEvent {
    StateChanged(CallRuntimeState),
    RemoteTrackAdded { track_id: String, is_video: bool },
    RemoteTrackRemoved { track_id: String },
    IceCandidate { candidate_sdp: String },
    MediaError { message: String },
    Closed { reason: Option<String> },
}

/// Lifecycle state emitted by portable [`CallHandle`] implementations.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallRuntimeState {
    Idle,
    Connecting,
    Connected,
    OnHold,
    Reconnecting,
    Closed,
}

/// Subscription receiver wrapping broadcast [`CallEvent`]s.
pub struct CallEvents {
    rx: broadcast::Receiver<CallEvent>,
}

impl CallEvents {
    pub fn new(rx: broadcast::Receiver<CallEvent>) -> Self {
        Self { rx }
    }

    pub async fn recv(&mut self) -> Option<CallEvent> {
        loop {
            match self.rx.recv().await {
                Ok(ev) => return Some(ev),
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => return None,
            }
        }
    }
}

/// Decoded PCM audio frame for portable [`AudioSource`] / [`AudioSink`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioFrame {
    pub sample_rate: u32,
    pub channels: u16,
    pub samples: Vec<i16>,
    pub timestamp_ms: u64,
}

/// Encoded audio frame (e.g. Opus) for portable [`EncodedAudioSource`] / [`EncodedAudioSink`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncodedAudioFrame {
    pub codec: String,
    pub payload: Vec<u8>,
    pub timestamp_ms: u64,
    pub duration_ms: u32,
}

/// Video frame placeholder for portable [`VideoSource`] / [`VideoSink`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoFrame {
    pub width: u32,
    pub height: u32,
    pub format: String,
    pub data: Vec<u8>,
    pub timestamp_ms: u64,
}

pub trait AudioSource: Send + Sync {
    fn next_frame(&self) -> CallBoxFuture<'_, Result<Option<AudioFrame>, ClientError>>;
}

pub trait AudioSink: Send + Sync {
    fn push_frame(&self, frame: AudioFrame) -> CallBoxFuture<'_, Result<(), ClientError>>;
}

pub trait EncodedAudioSource: Send + Sync {
    fn next_encoded(&self) -> CallBoxFuture<'_, Result<Option<EncodedAudioFrame>, ClientError>>;
}

pub trait EncodedAudioSink: Send + Sync {
    fn push_encoded(&self, frame: EncodedAudioFrame) -> CallBoxFuture<'_, Result<(), ClientError>>;
}

pub trait VideoSource: Send + Sync {
    fn next_video_frame(&self) -> CallBoxFuture<'_, Result<Option<VideoFrame>, ClientError>>;
}

pub trait VideoSink: Send + Sync {
    fn push_video_frame(&self, frame: VideoFrame) -> CallBoxFuture<'_, Result<(), ClientError>>;
}

/// Factory creating relay-capable transport streams for ICE/TURN without tying callers to WebRTC.
pub trait RelayTransportFactory: Send + Sync {
    fn open_relay(&self, turn_uri: &TurnUri) -> CallBoxFuture<'_, Result<SocketAddr, ClientError>>;
}

/// Portable handle for controlling an active call session across native and future WASM runtimes.
pub trait CallHandle: Send + Sync {
    fn call_id(&self) -> &str;
    fn state(&self) -> CallRuntimeState;
    fn set_mic_muted(&self, muted: bool) -> CallBoxFuture<'_, Result<(), ClientError>>;
    fn set_hold(&self, hold: bool) -> CallBoxFuture<'_, Result<(), ClientError>>;
    fn add_ice_candidate(&self, candidate: &str) -> CallBoxFuture<'_, Result<(), ClientError>>;
    fn subscribe(&self) -> CallEvents;
    fn close(&self, reason: Option<String>) -> CallBoxFuture<'_, Result<(), ClientError>>;
}

/// Minimal in-memory [`CallHandle`] useful for tests, CLI, and non-WebRTC consumers.
pub struct NullCallHandle {
    call_id: String,
    state: Arc<Mutex<CallRuntimeState>>,
    muted: AtomicBool,
    tx: broadcast::Sender<CallEvent>,
    closed: AtomicBool,
}

impl NullCallHandle {
    pub fn new(call_id: impl Into<String>) -> Self {
        let (tx, _rx) = broadcast::channel(32);
        Self {
            call_id: call_id.into(),
            state: Arc::new(Mutex::new(CallRuntimeState::Idle)),
            muted: AtomicBool::new(false),
            tx,
            closed: AtomicBool::new(false),
        }
    }

    pub fn is_muted(&self) -> bool {
        self.muted.load(Ordering::SeqCst)
    }
}

impl CallHandle for NullCallHandle {
    fn call_id(&self) -> &str {
        &self.call_id
    }

    fn state(&self) -> CallRuntimeState {
        if self.closed.load(Ordering::SeqCst) {
            CallRuntimeState::Closed
        } else {
            CallRuntimeState::Connected
        }
    }

    fn set_mic_muted(&self, muted: bool) -> CallBoxFuture<'_, Result<(), ClientError>> {
        self.muted.store(muted, Ordering::SeqCst);
        Box::pin(async { Ok(()) })
    }

    fn set_hold(&self, hold: bool) -> CallBoxFuture<'_, Result<(), ClientError>> {
        let state = Arc::clone(&self.state);
        let tx = self.tx.clone();
        Box::pin(async move {
            let next = if hold {
                CallRuntimeState::OnHold
            } else {
                CallRuntimeState::Connected
            };
            *state.lock().await = next;
            drop(tx.send(CallEvent::StateChanged(next)));
            Ok(())
        })
    }

    fn add_ice_candidate(&self, candidate: &str) -> CallBoxFuture<'_, Result<(), ClientError>> {
        let ev = CallEvent::IceCandidate {
            candidate_sdp: candidate.to_owned(),
        };
        let tx = self.tx.clone();
        Box::pin(async move {
            drop(tx.send(ev));
            Ok(())
        })
    }

    fn subscribe(&self) -> CallEvents {
        CallEvents::new(self.tx.subscribe())
    }

    fn close(&self, reason: Option<String>) -> CallBoxFuture<'_, Result<(), ClientError>> {
        let already = self.closed.swap(true, Ordering::SeqCst);
        let state = Arc::clone(&self.state);
        let tx = self.tx.clone();
        Box::pin(async move {
            if !already {
                *state.lock().await = CallRuntimeState::Closed;
                drop(tx.send(CallEvent::Closed { reason }));
            }
            Ok(())
        })
    }
}

// ---------------------------------------------------------------------------
// CALLX-07 · Strict TURN URI parser, relay-only ICE policy & local TCP relay
// ---------------------------------------------------------------------------

/// Parsed `turn:` / `turns:` URI supporting IPv4, hostnames, and bracketed IPv6 (`CALLX-07`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnUri {
    pub tls: bool,
    pub host: String,
    pub port: u16,
    pub transport: TurnTransport,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnTransport {
    Udp,
    Tcp,
}

impl TurnUri {
    pub fn parse(raw: &str) -> Result<Self, ClientError> {
        let trimmed = raw.trim();
        let (tls, rest) = if let Some(r) = trimmed.strip_prefix("turns:") {
            (true, r)
        } else if let Some(r) = trimmed.strip_prefix("turn:") {
            (false, r)
        } else {
            return Err(ClientError::InvalidArgument(
                "expected turn: or turns: URI scheme".to_owned(),
            ));
        };

        let (hostport, query) = match rest.split_once('?') {
            Some((hp, q)) => (hp, Some(q)),
            None => (rest, None),
        };
        if hostport.is_empty() {
            return Err(ClientError::InvalidArgument(
                "TURN URI host is empty".to_owned(),
            ));
        }

        let default_port = if tls { 5349u16 } else { 3478u16 };
        let (host, port) = parse_turn_hostport(hostport, default_port)?;

        let mut transport = if tls {
            TurnTransport::Tcp
        } else {
            TurnTransport::Udp
        };
        if let Some(q) = query {
            for pair in q.split('&') {
                if let Some(val) = pair.strip_prefix("transport=") {
                    transport = match val.to_ascii_lowercase().as_str() {
                        "tcp" => TurnTransport::Tcp,
                        "udp" => TurnTransport::Udp,
                        other => {
                            return Err(ClientError::InvalidArgument(format!(
                                "unsupported TURN transport: {other}"
                            )));
                        }
                    };
                }
            }
        }

        Ok(Self {
            tls,
            host,
            port,
            transport,
        })
    }

    pub fn formatted_host_port(&self) -> String {
        if self.host.contains(':') {
            format!("[{}]:{}", self.host, self.port)
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }
}

fn parse_turn_hostport(hostport: &str, default_port: u16) -> Result<(String, u16), ClientError> {
    if let Some(rest) = hostport.strip_prefix('[') {
        let (ip_str, after) = rest.split_once(']').ok_or_else(|| {
            ClientError::InvalidArgument("unclosed bracket in IPv6 TURN URI".to_owned())
        })?;
        let ip: IpAddr = ip_str.parse().map_err(|_| {
            ClientError::InvalidArgument("invalid IPv6 address in TURN URI".to_owned())
        })?;
        let port = if after.is_empty() {
            default_port
        } else if let Some(p_str) = after.strip_prefix(':') {
            p_str.parse::<u16>().map_err(|_| {
                ClientError::InvalidArgument("invalid port in IPv6 TURN URI".to_owned())
            })?
        } else {
            return Err(ClientError::InvalidArgument(
                "unexpected characters after IPv6 TURN host".to_owned(),
            ));
        };
        return Ok((ip.to_string(), port));
    }

    if let Some((h, p_str)) = hostport.rsplit_once(':') {
        if h.contains(':') {
            return Err(ClientError::InvalidArgument(
                "IPv6 address in TURN URI must be enclosed in brackets".to_owned(),
            ));
        }
        if h.is_empty() {
            return Err(ClientError::InvalidArgument(
                "TURN URI host is empty".to_owned(),
            ));
        }
        let port = p_str
            .parse::<u16>()
            .map_err(|_| ClientError::InvalidArgument("invalid port in TURN URI".to_owned()))?;
        Ok((h.to_owned(), port))
    } else {
        Ok((hostport.to_owned(), default_port))
    }
}

/// Strict relay-only ICE enforcement policy (`CALLX-07`).
/// Prevents publishing host/srflx/prflx candidates or falling back to direct STUN.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RelayOnlyPolicy {
    pub enforce_relay_only: bool,
    pub allow_direct_fallback: bool,
}

impl Default for RelayOnlyPolicy {
    fn default() -> Self {
        Self {
            enforce_relay_only: true,
            allow_direct_fallback: false,
        }
    }
}

impl RelayOnlyPolicy {
    /// Validate an SDP ICE candidate string under this policy.
    /// Returns `Err` for `typ host`, `typ srflx`, `typ prflx` when `enforce_relay_only` is true.
    pub fn allow_candidate(&self, candidate_sdp: &str) -> Result<bool, ClientError> {
        if !self.enforce_relay_only {
            return Ok(true);
        }
        let lower = candidate_sdp.to_ascii_lowercase();
        let tokens: Vec<&str> = lower.split_whitespace().collect();
        if let Some(pos) = tokens.iter().position(|t| *t == "typ") {
            let cand_type = tokens.get(pos + 1).copied().unwrap_or("");
            if cand_type == "relay" {
                return Ok(true);
            }
            return Ok(false);
        }
        // Reject malformed candidate strings without a declared `typ` under relay-only mode.
        Err(ClientError::InvalidArgument(
            "ICE candidate missing typ attribute under relay-only policy".to_owned(),
        ))
    }

    /// Reject `stun:` / `stuns:` ICE servers when direct STUN is disallowed.
    pub fn validate_ice_servers(&self, urls: &[String]) -> Result<Vec<TurnUri>, ClientError> {
        if !self.enforce_relay_only {
            return urls
                .iter()
                .filter(|u| u.starts_with("turn:") || u.starts_with("turns:"))
                .map(|u| TurnUri::parse(u))
                .collect();
        }
        let mut parsed = Vec::new();
        for url in urls {
            let lower = url.trim().to_ascii_lowercase();
            if lower.starts_with("stun:") || lower.starts_with("stuns:") {
                return Err(ClientError::InvalidArgument(
                    "STUN server forbidden under relay-only policy".to_owned(),
                ));
            }
            parsed.push(TurnUri::parse(url)?);
        }
        if parsed.is_empty() && !self.allow_direct_fallback {
            return Err(ClientError::InvalidArgument(
                "relay-only policy requires at least one TURN server without direct fallback"
                    .to_owned(),
            ));
        }
        Ok(parsed)
    }
}

/// Active local TCP relay listener forwarding loopback TURN traffic through a proxy or
/// an explicitly supplied test upstream (`CALLX-07`). Shuts down cleanly on `close()` or `Drop`.
pub struct TurnProxyRelay {
    local_addr: SocketAddr,
    shutdown_tx: watch::Sender<bool>,
    active_conns: Arc<AtomicU64>,
    task: Option<tokio::task::JoinHandle<()>>,
}

impl fmt::Debug for TurnProxyRelay {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TurnProxyRelay")
            .field("local_addr", &self.local_addr)
            .field("active_conns", &self.active_conns.load(Ordering::Relaxed))
            .finish()
    }
}

impl TurnProxyRelay {
    /// Start a local loopback TCP relay forwarding to `target` strictly through `proxy`.
    /// Never performs a direct fallback if the proxy refuses or disconnects.
    #[cfg(feature = "proxy")]
    pub async fn start_via_proxy(
        target: TurnUri,
        proxy: ProxyConfig,
        connect_timeout: Duration,
    ) -> Result<Self, ClientError> {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .map_err(|e| ClientError::Transport(max_transport_native::TransportError::Io(e)))?;
        let local_addr = listener
            .local_addr()
            .map_err(|e| ClientError::Transport(max_transport_native::TransportError::Io(e)))?;
        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let active_conns = Arc::new(AtomicU64::new(0));
        let conns_ref = Arc::clone(&active_conns);

        let task = tokio::spawn(async move {
            let mut rx = shutdown_rx;
            loop {
                tokio::select! {
                    changed = rx.changed() => {
                        if changed.is_err() || *rx.borrow() {
                            break;
                        }
                    }
                    accepted = listener.accept() => {
                        let Ok((mut client, _peer)) = accepted else {
                            break;
                        };
                        let endpoint = Endpoint {
                            host: target.host.clone(),
                            port: target.port,
                            connect_timeout,
                        };
                        let proxy_clone = proxy.clone();
                        let mut conn_shutdown = rx.clone();
                        let counter = Arc::clone(&conns_ref);
                        counter.fetch_add(1, Ordering::Relaxed);
                        tokio::spawn(async move {
                            let upstream_res = tokio::time::timeout(
                                connect_timeout,
                                connect_tcp_through_proxy(&endpoint, &proxy_clone),
                            )
                            .await;
                            if let Ok(Ok(mut upstream)) = upstream_res {
                                tokio::select! {
                                    _ = conn_shutdown.changed() => {}
                                    _ = copy_bidirectional(&mut client, &mut upstream) => {}
                                }
                            }
                            counter.fetch_sub(1, Ordering::Relaxed);
                        });
                    }
                }
            }
        });

        Ok(Self {
            local_addr,
            shutdown_tx,
            active_conns,
            task: Some(task),
        })
    }

    /// Start a local loopback TCP relay forwarding directly to a loopback upstream address
    /// (intended exclusively for synthetic loopback tests without external network access).
    pub async fn start_loopback_forward(
        upstream: SocketAddr,
        connect_timeout: Duration,
    ) -> Result<Self, ClientError> {
        if !upstream.ip().is_loopback() {
            return Err(ClientError::InvalidArgument(
                "start_loopback_forward only allows loopback upstream addresses".to_owned(),
            ));
        }
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .map_err(|e| ClientError::Transport(max_transport_native::TransportError::Io(e)))?;
        let local_addr = listener
            .local_addr()
            .map_err(|e| ClientError::Transport(max_transport_native::TransportError::Io(e)))?;
        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let active_conns = Arc::new(AtomicU64::new(0));
        let conns_ref = Arc::clone(&active_conns);

        let task = tokio::spawn(async move {
            let mut rx = shutdown_rx;
            loop {
                tokio::select! {
                    changed = rx.changed() => {
                        if changed.is_err() || *rx.borrow() {
                            break;
                        }
                    }
                    accepted = listener.accept() => {
                        let Ok((mut client, _)) = accepted else {
                            break;
                        };
                        let mut conn_shutdown = rx.clone();
                        let counter = Arc::clone(&conns_ref);
                        counter.fetch_add(1, Ordering::Relaxed);
                        tokio::spawn(async move {
                            let res = tokio::time::timeout(
                                connect_timeout,
                                TcpStream::connect(upstream),
                            )
                            .await;
                            if let Ok(Ok(mut up)) = res {
                                tokio::select! {
                                    _ = conn_shutdown.changed() => {}
                                    _ = copy_bidirectional(&mut client, &mut up) => {}
                                }
                            }
                            counter.fetch_sub(1, Ordering::Relaxed);
                        });
                    }
                }
            }
        });

        Ok(Self {
            local_addr,
            shutdown_tx,
            active_conns,
            task: Some(task),
        })
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    pub fn active_connections(&self) -> u64 {
        self.active_conns.load(Ordering::Relaxed)
    }

    pub async fn close(mut self) {
        self.shutdown_tx.send_replace(true);
        if let Some(handle) = self.task.take() {
            drop(handle.await);
        }
    }
}

impl Drop for TurnProxyRelay {
    fn drop(&mut self) {
        self.shutdown_tx.send_replace(true);
        if let Some(handle) = self.task.take() {
            handle.abort();
        }
    }
}

// ---------------------------------------------------------------------------
// CALLX-08 · Multi-device duplicate passive session guard
// ---------------------------------------------------------------------------

/// Tracks active and duplicate passive call sessions sharing the same signaling token (`CALLX-08`).
#[derive(Default)]
pub struct MultiDeviceCallTracker {
    active_sessions: HashSet<String>,
}

impl fmt::Debug for MultiDeviceCallTracker {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MultiDeviceCallTracker")
            .field("active_count", &self.active_sessions.len())
            .finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionJoinOutcome {
    PrimaryAccepted,
    DuplicatePassiveIgnored,
}

impl MultiDeviceCallTracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a signaling token fingerprint. Returns `DuplicatePassiveIgnored` when another
    /// device session already owns the active call context for this token.
    pub fn register_token(&mut self, token_fingerprint: &str) -> SessionJoinOutcome {
        if self.active_sessions.insert(token_fingerprint.to_owned()) {
            SessionJoinOutcome::PrimaryAccepted
        } else {
            SessionJoinOutcome::DuplicatePassiveIgnored
        }
    }

    pub fn release_token(&mut self, token_fingerprint: &str) -> bool {
        self.active_sessions.remove(token_fingerprint)
    }

    pub fn active_count(&self) -> usize {
        self.active_sessions.len()
    }
}

// ---------------------------------------------------------------------------
// CALLX-10 · Callout modes, statuses, and incoming group call summary
// ---------------------------------------------------------------------------

/// MAX `26.46.0` `calls-callout-participant` mode (`0`/`1`/`2`).
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CalloutMode {
    Disabled = 0,
    RingSingle = 1,
    RingAll = 2,
}

impl CalloutMode {
    pub fn from_code(code: i32) -> Option<Self> {
        match code {
            0 => Some(Self::Disabled),
            1 => Some(Self::RingSingle),
            2 => Some(Self::RingAll),
            _ => None,
        }
    }
}

/// Typed callout participant outcomes (`CALLX-10`).
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CalloutStatus {
    AlreadyInCall,
    WaitingForAnswer,
    Missed,
    Unavailable,
    Unconfirmed(String),
}

impl CalloutStatus {
    pub fn from_wire(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "already_in_call" => Self::AlreadyInCall,
            "waiting_for_answer" => Self::WaitingForAnswer,
            "missed" => Self::Missed,
            "unavailable" => Self::Unavailable,
            other => Self::Unconfirmed(other.to_owned()),
        }
    }
}

/// Account-aware descriptor for incoming group calls (`CALLX-10`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncomingGroupCallSummary {
    pub account_id: i64,
    pub conversation_id: String,
    pub caller_id: i64,
    pub participant_ids: Vec<i64>,
    pub has_join_link: bool,
}

impl IncomingGroupCallSummary {
    /// Other participants excluding the current account.
    pub fn other_participants(&self) -> Vec<i64> {
        self.participant_ids
            .iter()
            .copied()
            .filter(|&id| id != self.account_id)
            .collect()
    }
}

// ---------------------------------------------------------------------------
// CALLX-11 · P2P hold mic restore helper (`calls-hold-mic-restore`)
// ---------------------------------------------------------------------------

/// Preserves pre-hold microphone mute state and restores it on `returnToSession`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HoldMicRestoreState {
    on_hold: bool,
    mic_muted_before_hold: Option<bool>,
}

impl HoldMicRestoreState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn enter_hold(&mut self, current_mic_muted: bool) {
        if !self.on_hold {
            self.mic_muted_before_hold = Some(current_mic_muted);
            self.on_hold = true;
        }
    }

    /// Returns the mute state that should be restored when returning from hold, if any.
    pub fn return_to_session(&mut self) -> Option<bool> {
        if !self.on_hold {
            return None;
        }
        self.on_hold = false;
        self.mic_muted_before_hold.take()
    }

    pub fn is_on_hold(&self) -> bool {
        self.on_hold
    }
}

// ---------------------------------------------------------------------------
// 0.99.0 · CallTrackManager & TrackControllerAdapter (TRACK-01..05)
// ---------------------------------------------------------------------------

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum TrackKind {
    Mic,
    Camera,
    ScreenShare,
}

#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct MediaSourceId(pub String);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct TrackQualityStats {
    pub rtt_ms: u32,
    pub packet_loss_ppm: u32,
    pub audio_level_db: i16,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ParticipantTrackState {
    pub participant_id: i64,
    pub kind: TrackKind,
    pub active_source: Option<MediaSourceId>,
    pub muted: bool,
    pub quality: TrackQualityStats,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrackControlError {
    ScreenShareNotAllowed,
    HostConsentRequired,
    TrackNotOpen,
    DeviceLost { source_id: String },
}

pub trait TrackControllerAdapter: Send + Sync {
    fn open_source(
        &mut self,
        kind: TrackKind,
        source: &MediaSourceId,
    ) -> Result<(), TrackControlError>;
    fn close_source(&mut self, kind: TrackKind, source: &MediaSourceId);
}

#[derive(Debug, Default)]
pub struct NullTrackControllerAdapter {
    pub opened: Vec<(TrackKind, MediaSourceId)>,
    pub closed: Vec<(TrackKind, MediaSourceId)>,
}

impl TrackControllerAdapter for NullTrackControllerAdapter {
    fn open_source(
        &mut self,
        kind: TrackKind,
        source: &MediaSourceId,
    ) -> Result<(), TrackControlError> {
        self.opened.push((kind, source.clone()));
        Ok(())
    }

    fn close_source(&mut self, kind: TrackKind, source: &MediaSourceId) {
        self.closed.push((kind, source.clone()));
    }
}

#[derive(Debug)]
pub struct CallTrackManager<A: TrackControllerAdapter> {
    adapter: A,
    tracks: std::collections::BTreeMap<(i64, TrackKind), ParticipantTrackState>,
}

impl<A: TrackControllerAdapter> CallTrackManager<A> {
    pub fn new(adapter: A) -> Self {
        Self {
            adapter,
            tracks: std::collections::BTreeMap::new(),
        }
    }

    pub fn adapter(&self) -> &A {
        &self.adapter
    }

    pub fn active_track_count(&self) -> usize {
        self.tracks
            .values()
            .filter(|t| t.active_source.is_some())
            .count()
    }

    pub fn state(&self, participant_id: i64, kind: TrackKind) -> Option<&ParticipantTrackState> {
        self.tracks.get(&(participant_id, kind))
    }

    /// Replaces or starts the single active source for `(participant_id, kind)`.
    /// Screen share strictly requires `capability_allowed && host_consent`.
    pub fn set_source(
        &mut self,
        participant_id: i64,
        kind: TrackKind,
        new_source: MediaSourceId,
        capability_status: crate::api::chats::CapabilityStatus,
        host_consent: bool,
    ) -> Result<(), TrackControlError> {
        if kind == TrackKind::ScreenShare {
            if capability_status != crate::api::chats::CapabilityStatus::Allowed {
                return Err(TrackControlError::ScreenShareNotAllowed);
            }
            if !host_consent {
                return Err(TrackControlError::HostConsentRequired);
            }
        }
        let previous = self
            .tracks
            .get(&(participant_id, kind))
            .and_then(|t| t.active_source.clone());

        self.adapter.open_source(kind, &new_source)?;
        if let Some(prev) = previous {
            self.adapter.close_source(kind, &prev);
        }

        let entry = self
            .tracks
            .entry((participant_id, kind))
            .or_insert(ParticipantTrackState {
                participant_id,
                kind,
                active_source: None,
                muted: false,
                quality: TrackQualityStats::default(),
            });
        entry.active_source = Some(new_source);
        Ok(())
    }

    pub fn update_quality(
        &mut self,
        participant_id: i64,
        kind: TrackKind,
        stats: TrackQualityStats,
    ) -> Result<(), TrackControlError> {
        let Some(entry) = self.tracks.get_mut(&(participant_id, kind)) else {
            return Err(TrackControlError::TrackNotOpen);
        };
        entry.quality = stats;
        Ok(())
    }

    pub fn stop_track(&mut self, participant_id: i64, kind: TrackKind) {
        if let Some(entry) = self.tracks.get_mut(&(participant_id, kind)) {
            if let Some(src) = entry.active_source.take() {
                self.adapter.close_source(kind, &src);
            }
        }
    }

    /// Closes every active track (e.g. on call end or takeover on another device).
    pub fn close_all(&mut self) -> usize {
        let mut closed_count = 0usize;
        for state in self.tracks.values_mut() {
            if let Some(src) = state.active_source.take() {
                self.adapter.close_source(state.kind, &src);
                closed_count += 1;
            }
        }
        closed_count
    }
}

// ---------------------------------------------------------------------------
// CALLX-09 · Unit & loopback tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn turn_uri_parses_ipv4_ipv6_and_defaults() {
        let u4 = TurnUri::parse("turn:198.51.100.1").unwrap();
        assert!(!u4.tls);
        assert_eq!(u4.port, 3478);
        assert_eq!(u4.transport, TurnTransport::Udp);

        let u6 = TurnUri::parse("turns:[2001:db8::1]:5350?transport=tcp").unwrap();
        assert!(u6.tls);
        assert_eq!(u6.host, "2001:db8::1");
        assert_eq!(u6.port, 5350);
        assert_eq!(u6.transport, TurnTransport::Tcp);
        assert_eq!(u6.formatted_host_port(), "[2001:db8::1]:5350");

        assert!(TurnUri::parse("turn:2001:db8::1:3478").is_err());
        assert!(TurnUri::parse("stun:example.com").is_err());
    }

    #[test]
    fn relay_only_policy_blocks_stun_and_non_relay_candidates() {
        let policy = RelayOnlyPolicy::default();
        assert!(!policy
            .allow_candidate("candidate:1 1 udp 2122260223 192.0.2.1 5000 typ host")
            .unwrap());
        assert!(!policy
            .allow_candidate("candidate:2 1 udp 1686052607 198.51.100.2 5001 typ srflx")
            .unwrap());
        assert!(policy
            .allow_candidate("candidate:3 1 tcp 41885439 203.0.113.5 3478 typ relay")
            .unwrap());
        assert!(policy.allow_candidate("candidate:bad-no-typ").is_err());
        assert!(policy
            .validate_ice_servers(&["stun:stun.example.com:3478".to_owned()])
            .is_err());
        assert!(policy.validate_ice_servers(&[]).is_err());
        assert_eq!(
            policy
                .validate_ice_servers(&["turns:relay.example.com:5349".to_owned()])
                .unwrap()
                .len(),
            1
        );
    }

    #[tokio::test]
    async fn loopback_turn_relay_forwards_and_closes_cleanly() {
        let upstream = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let up_addr = upstream.local_addr().unwrap();
        let echo_task = tokio::spawn(async move {
            if let Ok((mut s, _)) = upstream.accept().await {
                let mut buf = [0u8; 4];
                if s.read_exact(&mut buf).await.is_ok() {
                    let _ = s.write_all(&buf).await;
                }
            }
        });

        let relay = TurnProxyRelay::start_loopback_forward(up_addr, Duration::from_secs(2))
            .await
            .unwrap();
        let mut client = TcpStream::connect(relay.local_addr()).await.unwrap();
        client.write_all(b"TURN").await.unwrap();
        let mut resp = [0u8; 4];
        client.read_exact(&mut resp).await.unwrap();
        assert_eq!(&resp, b"TURN");
        drop(client);

        relay.close().await;
        echo_task.await.unwrap();
    }

    #[tokio::test]
    async fn null_call_handle_and_multi_device_guard() {
        let handle = NullCallHandle::new("conv-1");
        let mut events = handle.subscribe();
        handle.set_mic_muted(true).await.unwrap();
        assert!(handle.is_muted());
        handle.set_hold(true).await.unwrap();
        assert_eq!(
            events.recv().await,
            Some(CallEvent::StateChanged(CallRuntimeState::OnHold))
        );
        handle.close(Some("BYE".to_owned())).await.unwrap();
        handle.close(Some("DUP".to_owned())).await.unwrap();
        assert_eq!(handle.state(), CallRuntimeState::Closed);

        let mut tracker = MultiDeviceCallTracker::new();
        assert_eq!(
            tracker.register_token("tok-a"),
            SessionJoinOutcome::PrimaryAccepted
        );
        assert_eq!(
            tracker.register_token("tok-a"),
            SessionJoinOutcome::DuplicatePassiveIgnored
        );
        assert!(tracker.release_token("tok-a"));
        assert_eq!(tracker.active_count(), 0);
    }

    #[test]
    fn callout_and_hold_mic_restore_behave_accurately() {
        assert_eq!(CalloutMode::from_code(0), Some(CalloutMode::Disabled));
        assert_eq!(CalloutMode::from_code(1), Some(CalloutMode::RingSingle));
        assert_eq!(CalloutMode::from_code(2), Some(CalloutMode::RingAll));
        assert_eq!(CalloutMode::from_code(9), None);

        assert_eq!(
            CalloutStatus::from_wire("already_in_call"),
            CalloutStatus::AlreadyInCall
        );
        assert_eq!(
            CalloutStatus::from_wire("waiting_for_answer"),
            CalloutStatus::WaitingForAnswer
        );
        assert_eq!(
            CalloutStatus::from_wire("mystery_state"),
            CalloutStatus::Unconfirmed("mystery_state".to_owned())
        );

        let summary = IncomingGroupCallSummary {
            account_id: 10,
            conversation_id: "c1".to_owned(),
            caller_id: 20,
            participant_ids: vec![10, 20, 30],
            has_join_link: true,
        };
        assert_eq!(summary.other_participants(), vec![20, 30]);

        let mut hold = HoldMicRestoreState::new();
        assert_eq!(hold.return_to_session(), None);
        hold.enter_hold(false);
        hold.enter_hold(true); // repeated hold keeps original state
        assert_eq!(hold.return_to_session(), Some(false));
        assert_eq!(hold.return_to_session(), None);
    }

    #[test]
    fn track_01_05_screen_share_consent_device_swap_and_zero_leaks() {
        let mut mgr = CallTrackManager::new(NullTrackControllerAdapter::default());
        assert_eq!(
            mgr.set_source(
                1,
                TrackKind::ScreenShare,
                MediaSourceId("screen-0".into()),
                crate::api::chats::CapabilityStatus::Unknown,
                true,
            ),
            Err(TrackControlError::ScreenShareNotAllowed)
        );
        assert_eq!(
            mgr.set_source(
                1,
                TrackKind::ScreenShare,
                MediaSourceId("screen-0".into()),
                crate::api::chats::CapabilityStatus::Allowed,
                false,
            ),
            Err(TrackControlError::HostConsentRequired)
        );

        // Device swap closes old source before finishing, keeping exactly 1 active source.
        mgr.set_source(
            1,
            TrackKind::Mic,
            MediaSourceId("mic-1".into()),
            crate::api::chats::CapabilityStatus::Allowed,
            true,
        )
        .unwrap();
        mgr.set_source(
            1,
            TrackKind::Mic,
            MediaSourceId("mic-2".into()),
            crate::api::chats::CapabilityStatus::Allowed,
            true,
        )
        .unwrap();
        assert_eq!(mgr.active_track_count(), 1);
        assert_eq!(mgr.adapter().closed.len(), 1);

        mgr.update_quality(
            1,
            TrackKind::Mic,
            TrackQualityStats {
                rtt_ms: 42,
                packet_loss_ppm: 100,
                audio_level_db: -18,
            },
        )
        .unwrap();

        // Call end closes all tracks -> 0 leaked tracks.
        assert_eq!(mgr.close_all(), 1);
        assert_eq!(mgr.active_track_count(), 0);
        assert_eq!(mgr.adapter().opened.len(), mgr.adapter().closed.len());
    }
}
