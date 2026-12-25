//! OK call signaling, strict `vcp` LZ4 decoder, `calls.okcdn.ru/fb.do` client, and
//! sans-I/O WS2 signaling state machine (`0.40.0`: `CALLX-01..CALLX-05a`).

use std::collections::BTreeMap;
use std::fmt;
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// Hard cap for `vcp` LZ4 decompression (256 KiB, `CALLX-03`).
pub const MAX_VCP_DECOMPRESSED_LEN: usize = 256 * 1024;

/// Default OK CDN REST endpoint (`CALLX-02`).
pub const DEFAULT_OKCDN_ENDPOINT: &str = "https://calls.okcdn.ru/fb.do";

/// Default OK CDN public application key (overridable via [`OkcdnConfig`]).
pub const DEFAULT_OKCDN_APP_KEY: &str = "CNHIJPLGDIHBABABA";

// ---------------------------------------------------------------------------
// CALLX-01 · OK_TOKEN (158)
// ---------------------------------------------------------------------------

/// Redacted response payload for `OK_TOKEN (158)` (`CALLX-01`).
#[derive(Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct OkTokenResponse {
    #[serde(default)]
    pub token: String,
    #[serde(flatten)]
    pub extra: BTreeMap<String, rmpv::Value>,
}

impl fmt::Debug for OkTokenResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OkTokenResponse")
            .field(
                "token",
                &if self.token.is_empty() {
                    ""
                } else {
                    "[REDACTED]"
                },
            )
            .field("extra_keys", &self.extra.len())
            .finish()
    }
}

/// Response payload for `GET_INBOUND_CALLS (103)` (`CALLX-03`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct InboundCallsResponse {
    #[serde(default)]
    pub calls: Vec<rmpv::Value>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, rmpv::Value>,
}

// ---------------------------------------------------------------------------
// CALLX-02 · `calls.okcdn.ru/fb.do` configuration & optional HTTP client
// ---------------------------------------------------------------------------

/// Configuration for the OK CDN signaling REST endpoint (`CALLX-02`).
/// Telemetry (`vchat.clientStats`) is disabled by default, and `wt_endpoint` (WebTransport)
/// is stored strictly separately from WS2 signaling URLs.
#[derive(Clone, PartialEq, Eq)]
pub struct OkcdnConfig {
    pub endpoint: String,
    pub application_key: String,
    pub timeout: Duration,
    pub send_client_stats: bool,
}

impl fmt::Debug for OkcdnConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OkcdnConfig")
            .field("endpoint", &self.endpoint)
            .field("application_key", &"[REDACTED]")
            .field("timeout", &self.timeout)
            .field("send_client_stats", &self.send_client_stats)
            .finish()
    }
}

impl Default for OkcdnConfig {
    fn default() -> Self {
        Self {
            endpoint: DEFAULT_OKCDN_ENDPOINT.to_owned(),
            application_key: DEFAULT_OKCDN_APP_KEY.to_owned(),
            timeout: Duration::from_secs(15),
            send_client_stats: false,
        }
    }
}

/// Parsed response from `auth.anonymLogin` or `vchat.startConversation` (`CALLX-02`).
#[derive(Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct OkcdnMethodResponse {
    #[serde(default)]
    pub session_key: Option<String>,
    #[serde(default)]
    pub endpoint: Option<String>,
    #[serde(default)]
    pub wt_endpoint: Option<String>,
    #[serde(default)]
    pub error_code: Option<i64>,
    #[serde(default)]
    pub error_msg: Option<String>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, serde_json::Value>,
}

impl OkcdnMethodResponse {
    /// Returns the WS2 signaling endpoint, NEVER falling back to `wt_endpoint` (WebTransport).
    pub fn ws2_endpoint(&self) -> Option<&str> {
        self.endpoint
            .as_deref()
            .filter(|u| u.starts_with("wss://") || u.starts_with("ws://"))
    }
}

impl fmt::Debug for OkcdnMethodResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OkcdnMethodResponse")
            .field("has_session_key", &self.session_key.is_some())
            .field("has_endpoint", &self.endpoint.is_some())
            .field("has_wt_endpoint", &self.wt_endpoint.is_some())
            .field("error_code", &self.error_code)
            .field("error_msg", &self.error_msg)
            .finish()
    }
}

#[cfg(feature = "media")]
pub struct OkcdnClient {
    config: OkcdnConfig,
    http: reqwest::Client,
}

#[cfg(feature = "media")]
impl OkcdnClient {
    pub fn new(config: OkcdnConfig) -> Result<Self, crate::error::ClientError> {
        let http = reqwest::Client::builder()
            .timeout(config.timeout)
            .build()
            .map_err(|e| crate::error::ClientError::InvalidArgument(format!("http client: {e}")))?;
        Ok(Self { config, http })
    }

    pub async fn call_method(
        &self,
        method: &str,
        params: &BTreeMap<String, String>,
    ) -> Result<OkcdnMethodResponse, crate::error::ClientError> {
        if method == "vchat.clientStats" && !self.config.send_client_stats {
            return Err(crate::error::ClientError::InvalidArgument(
                "vchat.clientStats telemetry is disabled by default".into(),
            ));
        }
        let mut form: Vec<(String, String)> = Vec::with_capacity(3 + params.len());
        form.push(("method".to_owned(), method.to_owned()));
        form.push(("format".to_owned(), "JSON".to_owned()));
        form.push((
            "application_key".to_owned(),
            self.config.application_key.clone(),
        ));
        for (k, v) in params {
            form.push((k.clone(), v.clone()));
        }
        let resp = self
            .http
            .post(&self.config.endpoint)
            .form(&form)
            .send()
            .await
            .map_err(|e| {
                crate::error::ClientError::InvalidArgument(format!("okcdn request: {e}"))
            })?;
        let text = resp
            .text()
            .await
            .map_err(|e| crate::error::ClientError::InvalidArgument(format!("okcdn body: {e}")))?;
        serde_json::from_str(&text)
            .map_err(|e| crate::error::ClientError::InvalidArgument(format!("okcdn json: {e}")))
    }

    pub async fn anonym_login(
        &self,
        ok_token: &str,
        device_id: &str,
    ) -> Result<OkcdnMethodResponse, crate::error::ClientError> {
        let mut params = BTreeMap::new();
        params.insert("token".to_owned(), ok_token.to_owned());
        params.insert("deviceId".to_owned(), device_id.to_owned());
        self.call_method("auth.anonymLogin", &params).await
    }

    pub async fn start_conversation(
        &self,
        session_key: &str,
        conversation_id: &str,
        is_video: bool,
    ) -> Result<OkcdnMethodResponse, crate::error::ClientError> {
        let mut params = BTreeMap::new();
        params.insert("session_key".to_owned(), session_key.to_owned());
        params.insert("conversationId".to_owned(), conversation_id.to_owned());
        params.insert("isVideo".to_owned(), is_video.to_string());
        self.call_method("vchat.startConversation", &params).await
    }

    pub async fn hangup_conversation(
        &self,
        session_key: &str,
        conversation_id: &str,
        reason: &str,
    ) -> Result<OkcdnMethodResponse, crate::error::ClientError> {
        if reason.trim().is_empty() {
            return Err(crate::error::ClientError::InvalidArgument(
                "vchat.hangupConversation requires an explicit reason".into(),
            ));
        }
        let mut params = BTreeMap::new();
        params.insert("session_key".to_owned(), session_key.to_owned());
        params.insert("conversationId".to_owned(), conversation_id.to_owned());
        params.insert("reason".to_owned(), reason.to_owned());
        self.call_method("vchat.hangupConversation", &params).await
    }
}

// ---------------------------------------------------------------------------
// CALLX-03 · Strict `vcp` LZ4 push decoder (`{rawLen}:{base64(lz4(json))}`)
// ---------------------------------------------------------------------------

/// Decoded incoming call `vcp` payload (`Debug` redacts tokens, URLs, and TURN credentials).
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct VcpDecoded {
    #[serde(rename = "tkn", default)]
    pub signaling_token: String,
    #[serde(rename = "wse", default)]
    pub signaling_server: String,
    #[serde(rename = "stne", default)]
    pub stun_server: String,
    #[serde(rename = "trne", default)]
    pub turn_servers: String,
    #[serde(rename = "trnu", default)]
    pub turn_user: String,
    #[serde(rename = "trnp", default)]
    pub turn_password: String,
}

impl fmt::Debug for VcpDecoded {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VcpDecoded")
            .field("signaling_token", &"[REDACTED]")
            .field("signaling_server", &"[REDACTED]")
            .field("has_stun", &!self.stun_server.is_empty())
            .field("has_turn", &!self.turn_servers.is_empty())
            .field("turn_user", &"[REDACTED]")
            .field("turn_password", &"[REDACTED]")
            .finish()
    }
}

/// Strictly decode an incoming call `vcp` string (`{rawLen}:{base64(lz4(json))}`) with a
/// bounded decompression limit (`CALLX-03`).
pub fn decode_vcp(vcp: &str) -> Result<VcpDecoded, String> {
    let Some((len_str, b64)) = vcp.trim().split_once(':') else {
        return Err("invalid vcp format: expected <rawLen>:<base64>".to_owned());
    };
    if len_str.is_empty() || !len_str.bytes().all(|b| b.is_ascii_digit()) {
        return Err("invalid vcp raw length prefix".to_owned());
    }
    let raw_len: usize = len_str
        .parse()
        .map_err(|_| "vcp raw length overflow".to_owned())?;
    if raw_len == 0 || raw_len > MAX_VCP_DECOMPRESSED_LEN {
        return Err(format!(
            "vcp raw length {raw_len} out of bounds (1..={MAX_VCP_DECOMPRESSED_LEN})"
        ));
    }
    let compressed = decode_base64_strict(b64)?;
    if compressed.is_empty() {
        return Err("vcp compressed payload is empty".to_owned());
    }
    let decompressed = max_proto::lz4_decompress_exact(&compressed, raw_len)
        .map_err(|e| format!("vcp lz4 decompress failed: {e}"))?;
    if decompressed.len() != raw_len {
        return Err(format!(
            "vcp decompressed length mismatch: expected {raw_len}, got {}",
            decompressed.len()
        ));
    }
    serde_json::from_slice(&decompressed).map_err(|e| format!("vcp JSON parse failed: {e}"))
}

fn decode_base64_strict(input: &str) -> Result<Vec<u8>, String> {
    let b = input.trim().as_bytes();
    if b.is_empty() || !b.len().is_multiple_of(4) {
        return Err("invalid base64 length".to_owned());
    }
    let val = |c: u8| -> Option<u8> {
        match c {
            b'A'..=b'Z' => Some(c - b'A'),
            b'a'..=b'z' => Some(c - b'a' + 26),
            b'0'..=b'9' => Some(c - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    };
    let mut out = Vec::with_capacity((b.len() / 4) * 3);
    let chunks = b.as_chunks::<4>().0;
    for (idx, chunk) in chunks.iter().enumerate() {
        let is_last = idx + 1 == chunks.len();
        let a = val(chunk[0]).ok_or_else(|| "invalid base64 char".to_owned())?;
        let c1 = val(chunk[1]).ok_or_else(|| "invalid base64 char".to_owned())?;
        let pad2 = chunk[2] == b'=';
        let pad3 = chunk[3] == b'=';
        if (pad2 && !pad3) || ((pad2 || pad3) && !is_last) {
            return Err("invalid base64 padding".to_owned());
        }
        let c2 = if pad2 {
            0
        } else {
            val(chunk[2]).ok_or_else(|| "invalid base64 char".to_owned())?
        };
        let c3 = if pad3 {
            0
        } else {
            val(chunk[3]).ok_or_else(|| "invalid base64 char".to_owned())?
        };
        let triple = ((a as u32) << 18) | ((c1 as u32) << 12) | ((c2 as u32) << 6) | (c3 as u32);
        out.push(((triple >> 16) & 0xFF) as u8);
        if !pad2 {
            out.push(((triple >> 8) & 0xFF) as u8);
        }
        if !pad3 {
            out.push((triple & 0xFF) as u8);
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// CALLX-04 / CALLX-05 · Sans-I/O WS2 Signaling Codec & State Machine
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallRole {
    Caller,
    Callee,
}

impl CallRole {
    pub const fn capabilities(self) -> &'static str {
        match self {
            Self::Caller => "603F",
            Self::Callee => "603F",
        }
    }

    pub const fn client_type(self) -> &'static str {
        "ONE_ME"
    }

    pub const fn should_send_accept_call(self) -> bool {
        matches!(self, Self::Callee)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaSettings {
    #[serde(rename = "isAudioEnabled")]
    pub is_audio_enabled: bool,
    #[serde(rename = "isVideoEnabled")]
    pub is_video_enabled: bool,
    #[serde(rename = "isScreenSharingEnabled")]
    pub is_screen_sharing_enabled: bool,
    #[serde(rename = "isFastScreenSharingEnabled")]
    pub is_fast_screen_sharing_enabled: bool,
    #[serde(rename = "isAudioSharingEnabled")]
    pub is_audio_sharing_enabled: bool,
    #[serde(rename = "isAnimojiEnabled")]
    pub is_animoji_enabled: bool,
}

impl Default for MediaSettings {
    fn default() -> Self {
        Self {
            is_audio_enabled: true,
            is_video_enabled: false,
            is_screen_sharing_enabled: false,
            is_fast_screen_sharing_enabled: false,
            is_audio_sharing_enabled: false,
            is_animoji_enabled: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Ws2Incoming {
    /// Raw text `"ping"` frame (MUST receive raw text `"pong"`, distinct from JSON/WS control).
    RawPing,
    ServerHello(serde_json::Value),
    TransmittedData(serde_json::Value),
    SettingsUpdate(serde_json::Value),
    MediaSettingsChanged(serde_json::Value),
    FeatureSetChanged(serde_json::Value),
    Hungup(serde_json::Value),
    ClosedConversation(serde_json::Value),
    Other(serde_json::Value),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ws2SignalingState {
    Connecting,
    Connected,
    Accepted,
    Ended,
}

/// Sans-I/O WS2 signaling machine enforcing role separation and idempotent teardown
/// (`CALLX-04`, `CALLX-05`, `CALLX-05a`).
#[derive(Debug, Clone)]
pub struct Ws2SignalingMachine {
    role: CallRole,
    state: Ws2SignalingState,
    next_seq: u32,
    accept_sent: bool,
    close_count: usize,
}

impl Ws2SignalingMachine {
    pub fn new(role: CallRole) -> Self {
        Self {
            role,
            state: Ws2SignalingState::Connecting,
            next_seq: 0,
            accept_sent: false,
            close_count: 0,
        }
    }

    pub fn state(&self) -> Ws2SignalingState {
        self.state
    }

    pub fn close_count(&self) -> usize {
        self.close_count
    }

    pub fn next_sequence(&mut self) -> u32 {
        self.next_seq += 1;
        self.next_seq
    }

    /// Classify an incoming WS2 text frame (distinguishing raw `"ping"` from JSON).
    pub fn parse_text_frame(raw: &str) -> Result<Ws2Incoming, String> {
        if raw == "ping" {
            return Ok(Ws2Incoming::RawPing);
        }
        let val: serde_json::Value =
            serde_json::from_str(raw).map_err(|e| format!("invalid WS2 JSON: {e}"))?;
        if val.get("conversation").is_some() {
            return Ok(Ws2Incoming::ServerHello(val));
        }
        let notif = val
            .get("notification")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("");
        Ok(match notif {
            "transmitted-data" => Ws2Incoming::TransmittedData(val),
            "settings-update" => Ws2Incoming::SettingsUpdate(val),
            "media-settings-changed" => Ws2Incoming::MediaSettingsChanged(val),
            "feature-set-changed" => Ws2Incoming::FeatureSetChanged(val),
            "hungup" => Ws2Incoming::Hungup(val),
            "closed-conversation" => Ws2Incoming::ClosedConversation(val),
            _ => Ws2Incoming::Other(val),
        })
    }

    /// Produce an optional immediate reply frame (e.g. raw `"pong"` for raw `"ping"`).
    /// Transitions cleanly to `Ended` exactly once on `hungup`/`closed-conversation`.
    pub fn handle_incoming(&mut self, msg: &Ws2Incoming) -> Option<String> {
        match msg {
            Ws2Incoming::RawPing => Some("pong".to_owned()),
            Ws2Incoming::ServerHello(_) => {
                if self.state == Ws2SignalingState::Connecting {
                    self.state = Ws2SignalingState::Connected;
                }
                None
            }
            Ws2Incoming::Hungup(_) | Ws2Incoming::ClosedConversation(_) => {
                self.close_once();
                None
            }
            _ => None,
        }
    }

    /// Build `accept-call` strictly once and ONLY for [`CallRole::Callee`].
    pub fn build_accept_call(&mut self, media: MediaSettings) -> Result<String, &'static str> {
        if !self.role.should_send_accept_call() {
            return Err("caller must not send accept-call");
        }
        if self.accept_sent {
            return Err("accept-call already sent");
        }
        if self.state == Ws2SignalingState::Ended {
            return Err("cannot accept ended call");
        }
        self.accept_sent = true;
        self.state = Ws2SignalingState::Accepted;
        let seq = self.next_sequence();
        serde_json::to_string(&serde_json::json!({
            "command": "accept-call",
            "sequence": seq,
            "mediaSettings": media,
        }))
        .map_err(|_| "failed to encode accept-call")
    }

    /// Build `change-media-settings` command.
    pub fn build_change_media_settings(&mut self, media: MediaSettings) -> Result<String, String> {
        let seq = self.next_sequence();
        serde_json::to_string(&serde_json::json!({
            "command": "change-media-settings",
            "sequence": seq,
            "mediaSettings": media,
        }))
        .map_err(|e| e.to_string())
    }

    /// Build `transmit-data` command targeting an internal participant ID.
    pub fn build_transmit_data(
        &mut self,
        participant_id: i64,
        data: serde_json::Value,
    ) -> Result<String, String> {
        let seq = self.next_sequence();
        serde_json::to_string(&serde_json::json!({
            "command": "transmit-data",
            "sequence": seq,
            "participantId": participant_id,
            "data": data,
        }))
        .map_err(|e| e.to_string())
    }

    /// Idempotent teardown shared between native `VIDEO_CHAT_HANGUP (167)` and WS2 close events.
    /// Returns `true` only on the FIRST call (resources should be closed exactly once).
    pub fn close_once(&mut self) -> bool {
        if self.state == Ws2SignalingState::Ended {
            return false;
        }
        self.state = Ws2SignalingState::Ended;
        self.close_count += 1;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode_base64(input: &[u8]) -> String {
        const TABLE: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for chunk in input.chunks(3) {
            let b0 = chunk[0] as u32;
            let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
            let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
            let triple = (b0 << 16) | (b1 << 8) | b2;
            out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
            out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
            out.push(if chunk.len() > 1 {
                TABLE[((triple >> 6) & 0x3F) as usize] as char
            } else {
                '='
            });
            out.push(if chunk.len() > 2 {
                TABLE[(triple & 0x3F) as usize] as char
            } else {
                '='
            });
        }
        out
    }

    #[test]
    fn vcp_decoder_roundtrips_and_rejects_corrupt_or_oversized_and_redacts_debug() {
        let json = br#"{"tkn":"CANARY_TKN","wse":"wss://sig.test/ws","stne":"stun:1.2.3.4:3478","trne":"turn:5.6.7.8:3478","trnu":"CANARY_U","trnp":"CANARY_P"}"#;
        let compressed = max_proto::lz4_compress_raw(json);
        let vcp = format!("{}:{}", json.len(), encode_base64(&compressed));

        let decoded = decode_vcp(&vcp).unwrap();
        assert_eq!(decoded.signaling_token, "CANARY_TKN");
        let dbg = format!("{decoded:?}");
        assert!(!dbg.contains("CANARY_TKN"));
        assert!(!dbg.contains("CANARY_U"));
        assert!(!dbg.contains("CANARY_P"));
        assert!(!dbg.contains("sig.test"));

        assert!(decode_vcp("no-colon").is_err());
        assert!(decode_vcp(&format!("{}:AAAA", MAX_VCP_DECOMPRESSED_LEN + 1)).is_err());
        assert!(decode_vcp("10:!!!").is_err());
    }

    #[test]
    fn ws2_machine_separates_caller_callee_handles_raw_ping_and_closes_once() {
        let mut caller = Ws2SignalingMachine::new(CallRole::Caller);
        assert!(caller.build_accept_call(MediaSettings::default()).is_err());

        let mut callee = Ws2SignalingMachine::new(CallRole::Callee);
        let ping = Ws2SignalingMachine::parse_text_frame("ping").unwrap();
        assert_eq!(callee.handle_incoming(&ping).as_deref(), Some("pong"));

        let hello =
            Ws2SignalingMachine::parse_text_frame(r#"{"conversation":{"participants":[]}}"#)
                .unwrap();
        callee.handle_incoming(&hello);
        assert_eq!(callee.state(), Ws2SignalingState::Connected);

        let accept = callee.build_accept_call(MediaSettings::default()).unwrap();
        assert!(accept.contains("\"accept-call\""));
        assert!(accept.contains("\"isFastScreenSharingEnabled\""));
        // Second accept-call refused.
        assert!(callee.build_accept_call(MediaSettings::default()).is_err());

        // Race between native hangup and WS2 closed-conversation closes resources strictly once.
        let hungup = Ws2SignalingMachine::parse_text_frame(r#"{"notification":"hungup"}"#).unwrap();
        callee.handle_incoming(&hungup);
        assert!(!callee.close_once());
        let closed =
            Ws2SignalingMachine::parse_text_frame(r#"{"notification":"closed-conversation"}"#)
                .unwrap();
        callee.handle_incoming(&closed);
        assert_eq!(callee.close_count(), 1);
    }

    #[test]
    fn okcdn_response_keeps_wt_endpoint_separate_from_ws2() {
        let resp = OkcdnMethodResponse {
            endpoint: None,
            wt_endpoint: Some("https://wt.okcdn.ru/call".into()),
            ..Default::default()
        };
        assert_eq!(resp.ws2_endpoint(), None);

        let cfg = OkcdnConfig::default();
        assert!(!cfg.send_client_stats);
        assert!(!format!("{cfg:?}").contains(DEFAULT_OKCDN_APP_KEY));
    }
}
