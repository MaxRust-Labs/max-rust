use max_proto::Packet;
use serde::{Deserialize, Serialize};

use crate::proxy::{ProxyRoutePolicy, RouteDecision};
use crate::tls::TransportError;

/// Explicit QR-login compatibility status for each WebSocket transport profile (`NET-03`, `NET-05`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WsQrCompatibility {
    /// Confirmed end-to-end against a live server.
    Confirmed,
    /// Documented candidate profile; not yet verified against a live server.
    CandidateUnverified,
    /// Dependency `AUTHX-01` remains blocked until live QR verification confirms this profile.
    BlockedPendingLiveVerification,
}

/// Separate WebSocket transport profiles (`NET-03`).
///
/// Profiles are never auto-switched and never transfer sessions automatically.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WsTransportProfile {
    /// Primary binary MsgPack/LZ4 profile (`wss://api.oneme.ru/websocket`, `ver = 10`,
    /// per `references/rumax/src/transport/web.rs`).
    BinaryMsgPackLz4,
    /// Alternative JSON text profile (`wss://ws-api.oneme.ru/websocket`, `ver = 11`,
    /// per `references/max-api-docs/protocol/websocket.md`).
    JsonTextV11,
}

impl WsTransportProfile {
    pub const fn endpoint_url(self) -> &'static str {
        match self {
            Self::BinaryMsgPackLz4 => "wss://api.oneme.ru/websocket",
            Self::JsonTextV11 => "wss://ws-api.oneme.ru/websocket",
        }
    }

    pub const fn protocol_version(self) -> u8 {
        match self {
            Self::BinaryMsgPackLz4 => max_proto::PROTOCOL_VERSION,
            Self::JsonTextV11 => 11,
        }
    }

    pub const fn expected_frame_kind(self) -> WsFrameKind {
        match self {
            Self::BinaryMsgPackLz4 => WsFrameKind::Binary,
            Self::JsonTextV11 => WsFrameKind::Text,
        }
    }

    pub const fn qr_compatibility(self) -> WsQrCompatibility {
        match self {
            Self::BinaryMsgPackLz4 => WsQrCompatibility::BlockedPendingLiveVerification,
            Self::JsonTextV11 => WsQrCompatibility::CandidateUnverified,
        }
    }
}

/// Incoming WebSocket frame opcode kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WsFrameKind {
    Text,
    Binary,
    Ping,
    Pong,
    Close,
}

/// JSON envelope used exclusively by [`WsTransportProfile::JsonTextV11`] (`ver = 11`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WsJsonEnvelope {
    pub ver: u8,
    pub cmd: u8,
    pub seq: u32,
    pub opcode: u16,
    #[serde(default)]
    pub payload: serde_json::Value,
}

/// Result of strictly validating and decoding a WebSocket frame for a specific profile.
#[derive(Debug)]
pub enum WsDecodedFrame {
    BinaryPacket(Packet),
    JsonEnvelope(WsJsonEnvelope),
    Control,
    Closed,
}

/// Resolve proxy/bypass routing for a WebSocket profile using the exact same policy as TCP/HTTP
/// (`NET-04`).
pub fn resolve_ws_route(
    profile: WsTransportProfile,
    policy: &ProxyRoutePolicy,
) -> Result<RouteDecision<'_>, TransportError> {
    policy.resolve_url(profile.endpoint_url())
}

/// Strictly decode an incoming WebSocket frame against `profile` (`NET-03`, `NET-05`).
///
/// Rejects incompatible frame kinds (e.g. `Text` on binary profile or `Binary` on JSON profile)
/// and unknown protocol versions. Returns [`WsDecodedFrame::Closed`] when the peer closes
/// the socket (including while waiting for QR login).
pub fn decode_ws_frame(
    profile: WsTransportProfile,
    kind: WsFrameKind,
    payload: &[u8],
) -> Result<WsDecodedFrame, TransportError> {
    match kind {
        WsFrameKind::Close => return Ok(WsDecodedFrame::Closed),
        WsFrameKind::Ping | WsFrameKind::Pong => return Ok(WsDecodedFrame::Control),
        WsFrameKind::Binary | WsFrameKind::Text => {}
    }

    match (profile, kind) {
        (WsTransportProfile::BinaryMsgPackLz4, WsFrameKind::Binary) => {
            let header = max_proto::PacketHeader::decode(payload)?;
            let end = max_proto::HEADER_LEN + header.payload_len as usize;
            if payload.len() != end {
                return Err(TransportError::Proxy(
                    "invalid or trailing bytes in WebSocket binary packet frame".to_owned(),
                ));
            }
            let pkt = Packet::decode_body(header, &payload[max_proto::HEADER_LEN..end])?;
            Ok(WsDecodedFrame::BinaryPacket(pkt))
        }
        (WsTransportProfile::JsonTextV11, WsFrameKind::Text) => {
            let env: WsJsonEnvelope = serde_json::from_slice(payload).map_err(|_| {
                TransportError::Proxy("malformed JSON text frame in WS v11 profile".to_owned())
            })?;
            if env.ver != profile.protocol_version() {
                return Err(TransportError::Proxy(format!(
                    "unsupported WebSocket JSON protocol version: {}",
                    env.ver
                )));
            }
            Ok(WsDecodedFrame::JsonEnvelope(env))
        }
        (expected, actual) => Err(TransportError::Proxy(format!(
            "incompatible WebSocket frame kind {actual:?} for profile {expected:?}"
        ))),
    }
}

/// Encode a binary protocol packet for [`WsTransportProfile::BinaryMsgPackLz4`].
pub fn encode_ws_binary_frame(packet: &Packet) -> Result<Vec<u8>, TransportError> {
    Ok(packet.encode()?)
}

/// Encode a JSON text envelope for [`WsTransportProfile::JsonTextV11`].
pub fn encode_ws_json_frame(envelope: &WsJsonEnvelope) -> Result<String, TransportError> {
    if envelope.ver != WsTransportProfile::JsonTextV11.protocol_version() {
        return Err(TransportError::Proxy(format!(
            "invalid WS JSON protocol version: {}",
            env_ver_safe(envelope.ver)
        )));
    }
    serde_json::to_string(envelope).map_err(|_| {
        TransportError::Proxy("failed to serialize JSON frame for WS v11 profile".to_owned())
    })
}

const fn env_ver_safe(ver: u8) -> u8 {
    ver
}

// ---------------------------------------------------------------------------
// 0.37.0 · Web/WS QR-login state machine (288 -> 289 -> 291 [-> 115], WS-only)
// ---------------------------------------------------------------------------

/// Web/WS opcode constants for QR login on a new device (`AUTHX-01`).
///
/// NOTE: `288` and `289` are Web/WS-only and absent from the mobile `MAX 26.45.0` opcode table
/// (which only contains `AUTH_QR_APPROVE = 290` for approving a scan from an existing device).
pub const WS_OPCODE_QR_REQUEST: u16 = 288;
pub const WS_OPCODE_QR_POLL: u16 = 289;
pub const WS_OPCODE_AUTH_BY_TRACK: u16 = 291;
pub const WS_OPCODE_LOGIN_CHECK_PASSWORD: u16 = 115;

/// Redacted QR login session returned by Web/WS opcode `288` (`AUTHX-01`).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WsQrSession {
    #[serde(rename = "trackId")]
    pub track_id: String,
    #[serde(rename = "qrLink", default)]
    pub qr_link: String,
    #[serde(rename = "pollingInterval", default)]
    pub polling_interval: i64,
    #[serde(default)]
    pub ttl: i64,
    #[serde(rename = "expiresAt", default)]
    pub expires_at: i64,
}

impl std::fmt::Debug for WsQrSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WsQrSession")
            .field("track_id", &"[REDACTED]")
            .field("qr_link", &"[REDACTED]")
            .field("polling_interval", &self.polling_interval)
            .field("ttl", &self.ttl)
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

/// Poll status returned by Web/WS opcode `289` (`AUTHX-01`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct WsQrPollStatus {
    #[serde(rename = "loginAvailable", default)]
    pub login_available: bool,
    #[serde(default)]
    pub expired: bool,
    #[serde(default)]
    pub cancelled: bool,
    #[serde(default)]
    pub rejected: bool,
}

/// State transitions for Web/WS QR login (`288 -> 289 -> 291 [-> 115]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WsQrLoginState {
    WaitingForScan,
    ScannedPendingApproval,
    ReadyToFinalize,
    Finalizing,
    NeedsPassword,
    Completed,
    Expired,
    Cancelled,
    Rejected,
}

/// Action returned by [`WsQrLoginMachine::on_poll_status`] so repeated `289` polls
/// never trigger a second `291` completion (`AUTHX-01`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WsQrNextAction {
    ContinuePolling,
    FinalizeByTrack,
    AlreadyFinalized,
    Stop(WsQrLoginState),
}

/// Sans-I/O Web/WS QR-login guard ensuring scanning alone is never treated as login
/// and repeated `289` polls cannot trigger duplicate session creation (`AUTHX-01`).
#[derive(Debug, Clone)]
pub struct WsQrLoginMachine {
    state: WsQrLoginState,
    finalize_dispatched: bool,
}

impl Default for WsQrLoginMachine {
    fn default() -> Self {
        Self::new()
    }
}

impl WsQrLoginMachine {
    pub fn new() -> Self {
        Self {
            state: WsQrLoginState::WaitingForScan,
            finalize_dispatched: false,
        }
    }

    pub fn state(&self) -> WsQrLoginState {
        self.state
    }

    /// Process a `289` poll response. Returns `FinalizeByTrack` at most once.
    pub fn on_poll_status(&mut self, status: &WsQrPollStatus) -> WsQrNextAction {
        if matches!(
            self.state,
            WsQrLoginState::Completed
                | WsQrLoginState::Expired
                | WsQrLoginState::Cancelled
                | WsQrLoginState::Rejected
        ) {
            return WsQrNextAction::Stop(self.state);
        }
        if status.expired {
            self.state = WsQrLoginState::Expired;
            return WsQrNextAction::Stop(self.state);
        }
        if status.cancelled {
            self.state = WsQrLoginState::Cancelled;
            return WsQrNextAction::Stop(self.state);
        }
        if status.rejected {
            self.state = WsQrLoginState::Rejected;
            return WsQrNextAction::Stop(self.state);
        }
        if status.login_available {
            if self.finalize_dispatched {
                return WsQrNextAction::AlreadyFinalized;
            }
            self.finalize_dispatched = true;
            self.state = WsQrLoginState::Finalizing;
            return WsQrNextAction::FinalizeByTrack;
        }
        self.state = WsQrLoginState::ScannedPendingApproval;
        WsQrNextAction::ContinuePolling
    }

    pub fn on_track_requires_password(&mut self) {
        if self.state == WsQrLoginState::Finalizing {
            self.state = WsQrLoginState::NeedsPassword;
        }
    }

    pub fn on_login_completed(&mut self) {
        if matches!(
            self.state,
            WsQrLoginState::Finalizing | WsQrLoginState::NeedsPassword
        ) {
            self.state = WsQrLoginState::Completed;
        }
    }

    pub fn cancel(&mut self) {
        if !matches!(self.state, WsQrLoginState::Completed) {
            self.state = WsQrLoginState::Cancelled;
        }
    }
}

#[cfg(test)]
mod ws_qr_tests {
    use super::*;

    #[test]
    fn qr_state_machine_prevents_double_finalize_and_redacts_secrets() {
        let s = WsQrSession {
            track_id: "CANARY_QR_TRACK".into(),
            qr_link: "https://max.ru/qr/CANARY_QR_LINK".into(),
            polling_interval: 2000,
            ttl: 60_000,
            expires_at: 0,
        };
        let dbg = format!("{s:?}");
        assert!(!dbg.contains("CANARY_QR_TRACK"));
        assert!(!dbg.contains("CANARY_QR_LINK"));

        let mut m = WsQrLoginMachine::new();
        assert_eq!(
            m.on_poll_status(&WsQrPollStatus::default()),
            WsQrNextAction::ContinuePolling
        );
        // Scanning alone is NOT login.
        assert_eq!(m.state(), WsQrLoginState::ScannedPendingApproval);

        let ready = WsQrPollStatus {
            login_available: true,
            ..Default::default()
        };
        assert_eq!(m.on_poll_status(&ready), WsQrNextAction::FinalizeByTrack);
        // Repeated 289 poll must NOT trigger a second 291 completion.
        assert_eq!(m.on_poll_status(&ready), WsQrNextAction::AlreadyFinalized);

        m.on_track_requires_password();
        assert_eq!(m.state(), WsQrLoginState::NeedsPassword);
        m.on_login_completed();
        assert_eq!(m.state(), WsQrLoginState::Completed);
        assert_eq!(
            m.on_poll_status(&ready),
            WsQrNextAction::Stop(WsQrLoginState::Completed)
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proxy::{ProxyBypassPolicy, ProxyConfig};
    use max_proto::{Opcode, PacketCmd};

    #[test]
    fn ws_profiles_are_distinct_and_qr_status_is_explicit() {
        assert_eq!(
            WsTransportProfile::BinaryMsgPackLz4.endpoint_url(),
            "wss://api.oneme.ru/websocket"
        );
        assert_eq!(
            WsTransportProfile::BinaryMsgPackLz4.protocol_version(),
            max_proto::PROTOCOL_VERSION
        );
        assert_eq!(
            WsTransportProfile::BinaryMsgPackLz4.qr_compatibility(),
            WsQrCompatibility::BlockedPendingLiveVerification
        );
        assert_eq!(
            WsTransportProfile::JsonTextV11.endpoint_url(),
            "wss://ws-api.oneme.ru/websocket"
        );
        assert_eq!(WsTransportProfile::JsonTextV11.protocol_version(), 11);
        assert_eq!(
            WsTransportProfile::JsonTextV11.qr_compatibility(),
            WsQrCompatibility::CandidateUnverified
        );
    }

    #[test]
    fn ws_frame_validation_rejects_wrong_kind_and_unknown_version_and_handles_close() {
        // Binary roundtrip.
        let pkt = Packet::new(PacketCmd::RequestOrNotif, 7, Opcode::Ping, vec![0x80]);
        let raw_bin = encode_ws_binary_frame(&pkt).unwrap();
        match decode_ws_frame(
            WsTransportProfile::BinaryMsgPackLz4,
            WsFrameKind::Binary,
            &raw_bin,
        )
        .unwrap()
        {
            WsDecodedFrame::BinaryPacket(decoded) => {
                assert_eq!(decoded.seq, 7);
                assert_eq!(decoded.opcode_enum(), Opcode::Ping);
            }
            other => panic!("expected BinaryPacket, got {other:?}"),
        }

        // Wrong frame kind rejected on both profiles.
        assert!(decode_ws_frame(
            WsTransportProfile::BinaryMsgPackLz4,
            WsFrameKind::Text,
            b"{}",
        )
        .is_err());
        assert!(decode_ws_frame(
            WsTransportProfile::JsonTextV11,
            WsFrameKind::Binary,
            &raw_bin,
        )
        .is_err());

        // Unknown protocol version rejected on both profiles.
        let mut bad_ver_bin = raw_bin.clone();
        bad_ver_bin[0] = 99;
        assert!(decode_ws_frame(
            WsTransportProfile::BinaryMsgPackLz4,
            WsFrameKind::Binary,
            &bad_ver_bin,
        )
        .is_err());

        let bad_ver_json = br#"{"ver":99,"cmd":0,"seq":1,"opcode":288,"payload":{}}"#;
        assert!(decode_ws_frame(
            WsTransportProfile::JsonTextV11,
            WsFrameKind::Text,
            bad_ver_json,
        )
        .is_err());

        // Valid JSON v11 roundtrip.
        let env = WsJsonEnvelope {
            ver: 11,
            cmd: 0,
            seq: 3,
            opcode: 288,
            payload: serde_json::json!({}),
        };
        let encoded_json = encode_ws_json_frame(&env).unwrap();
        match decode_ws_frame(
            WsTransportProfile::JsonTextV11,
            WsFrameKind::Text,
            encoded_json.as_bytes(),
        )
        .unwrap()
        {
            WsDecodedFrame::JsonEnvelope(decoded) => assert_eq!(decoded, env),
            other => panic!("expected JsonEnvelope, got {other:?}"),
        }

        // Close frame during QR wait returns Closed cleanly.
        assert!(matches!(
            decode_ws_frame(
                WsTransportProfile::BinaryMsgPackLz4,
                WsFrameKind::Close,
                &[],
            )
            .unwrap(),
            WsDecodedFrame::Closed
        ));
    }

    #[test]
    fn ws_routing_shares_proxy_and_bypass_policy_with_http() {
        let proxy = ProxyConfig::HttpConnect {
            addr: "127.0.0.1:8080".into(),
            username: Some("canary_ws_u".into()),
            password: Some("canary_ws_p".into()),
        };
        let bypass = ProxyBypassPolicy::from_raw(["*.oneme.ru"]);
        let policy = ProxyRoutePolicy::via_proxy(proxy.clone(), bypass);

        assert_eq!(
            resolve_ws_route(WsTransportProfile::BinaryMsgPackLz4, &policy).unwrap(),
            RouteDecision::Direct
        );
        assert_eq!(
            resolve_ws_route(WsTransportProfile::JsonTextV11, &policy).unwrap(),
            RouteDecision::Direct
        );
        assert_eq!(
            policy.resolve_url("https://api.oneme.ru/health").unwrap(),
            RouteDecision::Direct
        );

        let no_bypass = ProxyRoutePolicy::via_proxy(proxy.clone(), ProxyBypassPolicy::default());
        assert_eq!(
            resolve_ws_route(WsTransportProfile::BinaryMsgPackLz4, &no_bypass).unwrap(),
            RouteDecision::ViaProxy(&proxy)
        );
        assert!(!format!("{no_bypass:?}").contains("canary_ws_u"));
        assert!(!format!("{no_bypass:?}").contains("canary_ws_p"));
    }
}
