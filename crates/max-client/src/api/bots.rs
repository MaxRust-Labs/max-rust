//! Native bot and mini-app helpers (`0.39.0`: `BOTX-01..BOTX-06`).
//!
//! Includes:
//! - `BotsApi::send_bot_start` (`MSG_SEND 64`, `CONTROL: botStarted`, payload <= 128 chars)
//! - `BotsApi::suspend_bot` (`SUSPEND_BOT 119`)
//! - Typed `InlineKeyboard` / `InlineButton` fluent builder covering all 7 button kinds
//! - Pure-Rust HMAC-SHA256 `initData` verifier (`"WebAppData"` + constant-time comparison)
//! - `/cmd@bot:param1,param2 rest` parser and leading bot mention stripper
//! - `NotReadyRetryPolicy` unified retry budget helper

use std::collections::BTreeMap;
use std::fmt;

use max_core::{Clock, SystemClock};
use max_proto::payload::MsgSendResponse;
use max_proto::Opcode;
use serde::{Deserialize, Serialize};

use crate::error::ClientError;
use crate::MaxClient;

/// Maximum allowed length for `botStarted` `startPayload` (`BOTX-01`).
pub const MAX_BOT_START_PAYLOAD_LEN: usize = 128;

/// High-level bot operations (`client.bots()`).
pub struct BotsApi<'a> {
    client: &'a MaxClient,
}

impl<'a> BotsApi<'a> {
    pub(crate) fn new(client: &'a MaxClient) -> Self {
        Self { client }
    }

    /// Start a bot via `MSG_SEND (64)` with `CONTROL: event="botStarted"` (`BOTX-01`).
    pub async fn send_bot_start(
        &self,
        chat_id: i64,
        start_payload: Option<String>,
    ) -> Result<MsgSendResponse, ClientError> {
        if let Some(ref p) = start_payload {
            if p.chars().count() > MAX_BOT_START_PAYLOAD_LEN {
                return Err(ClientError::InvalidArgument(format!(
                    "bot start_payload exceeds {MAX_BOT_START_PAYLOAD_LEN} characters"
                )));
            }
        }
        let cid = -SystemClock.now_millis();
        let attach = bot_started_attach(start_payload);
        let body = serde_json::json!({
            "chatId": chat_id,
            "message": {
                "cid": cid,
                "attaches": [attach],
            }
        });
        self.client.raw_rpc(Opcode::MsgSend, &body).await
    }

    /// Suspend or resume a bot via `SUSPEND_BOT (119)` (`BOTX-01`).
    pub async fn suspend_bot(&self, bot_id: i64, suspend: bool) -> Result<(), ClientError> {
        let req = SuspendBotRequest {
            bot_id,
            value: suspend,
        };
        self.client.raw_rpc_unit(Opcode::SuspendBot, &req).await
    }
}

/// Request payload for `SUSPEND_BOT (119)` (`references/rumax/src/api/bots.rs`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SuspendBotRequest {
    #[serde(rename = "botId")]
    pub bot_id: i64,
    pub value: bool,
}

/// Build the `CONTROL: botStarted` attachment map (`BOTX-01`, `BOTX-06`).
pub fn bot_started_attach(start_payload: Option<String>) -> serde_json::Value {
    let mut obj = serde_json::Map::new();
    obj.insert("_type".to_owned(), serde_json::json!("CONTROL"));
    obj.insert("event".to_owned(), serde_json::json!("botStarted"));
    if let Some(p) = start_payload {
        if !p.is_empty() {
            obj.insert("startPayload".to_owned(), serde_json::json!(p));
        }
    }
    serde_json::Value::Object(obj)
}

/// Build an inline keyboard attachment helper as raw JSON.
pub fn inline_keyboard_attach(keyboard: &InlineKeyboard) -> serde_json::Value {
    serde_json::json!({
        "_type": "INLINE_KEYBOARD",
        "keyboard": {
            "buttons": keyboard.rows,
        }
    })
}

// ---------------------------------------------------------------------------
// BOTX-02 · Typed InlineKeyboard & all 7 button types
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ButtonIntent {
    Default,
    Positive,
    Negative,
}

/// All 7 MAX bot inline keyboard button kinds (`BOTX-02`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum InlineButton {
    Callback {
        text: String,
        payload: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        intent: Option<ButtonIntent>,
    },
    Link {
        text: String,
        url: String,
    },
    RequestGeoLocation {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        quick: Option<bool>,
    },
    RequestContact {
        text: String,
    },
    Message {
        text: String,
    },
    OpenApp {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        web_app: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        contact_id: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        payload: Option<String>,
    },
    Clipboard {
        text: String,
        payload: String,
    },
}

/// Fluent builder for inline keyboards (`BOTX-02`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InlineKeyboard {
    pub rows: Vec<Vec<InlineButton>>,
}

impl InlineKeyboard {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn row(mut self, buttons: Vec<InlineButton>) -> Self {
        if !buttons.is_empty() {
            self.rows.push(buttons);
        }
        self
    }

    pub fn callback(text: impl Into<String>, payload: impl Into<String>) -> InlineButton {
        InlineButton::Callback {
            text: text.into(),
            payload: payload.into(),
            intent: None,
        }
    }

    pub fn link(text: impl Into<String>, url: impl Into<String>) -> InlineButton {
        InlineButton::Link {
            text: text.into(),
            url: url.into(),
        }
    }

    pub fn request_geo_location(text: impl Into<String>, quick: Option<bool>) -> InlineButton {
        InlineButton::RequestGeoLocation {
            text: text.into(),
            quick,
        }
    }

    pub fn request_contact(text: impl Into<String>) -> InlineButton {
        InlineButton::RequestContact { text: text.into() }
    }

    pub fn message(text: impl Into<String>) -> InlineButton {
        InlineButton::Message { text: text.into() }
    }

    pub fn open_app(
        text: impl Into<String>,
        web_app: Option<String>,
        contact_id: Option<i64>,
        payload: Option<String>,
    ) -> InlineButton {
        InlineButton::OpenApp {
            text: text.into(),
            web_app,
            contact_id,
            payload,
        }
    }

    pub fn clipboard(text: impl Into<String>, payload: impl Into<String>) -> InlineButton {
        InlineButton::Clipboard {
            text: text.into(),
            payload: payload.into(),
        }
    }
}

// ---------------------------------------------------------------------------
// BOTX-03 · Pure-Rust HMAC-SHA256 `initData` verifier
// ---------------------------------------------------------------------------

/// Verified mini-app `initData` claims (`Debug` redacts sensitive fields, `BOTX-03`).
#[derive(Clone, PartialEq, Eq)]
pub struct InitDataClaims {
    pub query_id: Option<String>,
    pub user: Option<String>,
    pub chat: Option<String>,
    pub auth_date: i64,
    pub start_param: Option<String>,
    pub ip: Option<String>,
    pub extra: BTreeMap<String, String>,
}

impl fmt::Debug for InitDataClaims {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("InitDataClaims")
            .field("has_query_id", &self.query_id.is_some())
            .field("has_user", &self.user.is_some())
            .field("has_chat", &self.chat.is_some())
            .field("auth_date", &self.auth_date)
            .field("has_start_param", &self.start_param.is_some())
            .field("has_ip", &self.ip.is_some())
            .field("extra_keys", &self.extra.len())
            .finish()
    }
}

/// Errors returned by [`verify_init_data`] (`BOTX-03`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InitDataError {
    Empty,
    MalformedEncoding,
    DuplicateKey(String),
    MissingHash,
    InvalidHashFormat,
    SignatureMismatch,
    MissingAuthDate,
    Expired,
}

/// Verify mini-app `initData` using HMAC-SHA256 (`"WebAppData"` key derivation) with
/// constant-time signature comparison, duplicate-key rejection, and TTL expiry check (`BOTX-03`).
pub fn verify_init_data(
    raw_init_data: &str,
    bot_token: &str,
    max_age_secs: i64,
    now_secs: i64,
) -> Result<InitDataClaims, InitDataError> {
    let trimmed = raw_init_data.trim();
    if trimmed.is_empty() {
        return Err(InitDataError::Empty);
    }

    let mut fields: BTreeMap<String, String> = BTreeMap::new();
    let mut provided_hash: Option<String> = None;

    for pair in trimmed.split('&') {
        if pair.is_empty() {
            continue;
        }
        let Some((raw_k, raw_v)) = pair.split_once('=') else {
            return Err(InitDataError::MalformedEncoding);
        };
        let key = percent_decode_strict(raw_k)?;
        let val = percent_decode_strict(raw_v)?;
        if key == "hash" {
            if provided_hash.is_some() {
                return Err(InitDataError::DuplicateKey(key));
            }
            provided_hash = Some(val);
        } else {
            if fields.contains_key(&key) {
                return Err(InitDataError::DuplicateKey(key));
            }
            fields.insert(key, val);
        }
    }

    let hash_hex = provided_hash.ok_or(InitDataError::MissingHash)?;
    let expected_bytes = hex_decode_32(&hash_hex).ok_or(InitDataError::InvalidHashFormat)?;

    let data_check_string = fields
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("\n");

    let secret_key = hmac_sha256(b"WebAppData", bot_token.as_bytes());
    let computed = hmac_sha256(&secret_key, data_check_string.as_bytes());
    if !constant_time_eq(&computed, &expected_bytes) {
        return Err(InitDataError::SignatureMismatch);
    }

    let auth_date = fields
        .get("auth_date")
        .and_then(|s| s.parse::<i64>().ok())
        .ok_or(InitDataError::MissingAuthDate)?;
    if max_age_secs > 0 && now_secs.saturating_sub(auth_date) > max_age_secs {
        return Err(InitDataError::Expired);
    }

    let query_id = fields.remove("query_id");
    let user = fields.remove("user");
    let chat = fields.remove("chat");
    let start_param = fields.remove("start_param");
    let ip = fields.remove("ip");
    fields.remove("auth_date");

    Ok(InitDataClaims {
        query_id,
        user,
        chat,
        auth_date,
        start_param,
        ip,
        extra: fields,
    })
}

fn percent_decode_strict(input: &str) -> Result<String, InitDataError> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' => {
                if i + 2 >= bytes.len() {
                    return Err(InitDataError::MalformedEncoding);
                }
                let hi = hex_nibble(bytes[i + 1]).ok_or(InitDataError::MalformedEncoding)?;
                let lo = hex_nibble(bytes[i + 2]).ok_or(InitDataError::MalformedEncoding)?;
                out.push((hi << 4) | lo);
                i += 3;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out).map_err(|_| InitDataError::MalformedEncoding)
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn hex_decode_32(hex: &str) -> Option<[u8; 32]> {
    let b = hex.as_bytes();
    if b.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, slot) in out.iter_mut().enumerate() {
        let hi = hex_nibble(b[i * 2])?;
        let lo = hex_nibble(b[i * 2 + 1])?;
        *slot = (hi << 4) | lo;
    }
    Some(out)
}

fn constant_time_eq(a: &[u8; 32], b: &[u8; 32]) -> bool {
    let mut diff = 0u8;
    for i in 0..32 {
        diff |= a[i] ^ b[i];
    }
    diff == 0
}

/// Pure-Rust RFC 2104 HMAC-SHA256 (zero external feature dependency).
pub fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    let mut key_block = [0u8; 64];
    if key.len() > 64 {
        let digest = sha256(key);
        key_block[..32].copy_from_slice(&digest);
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }
    let mut ipad = [0x36u8; 64];
    let mut opad = [0x5Cu8; 64];
    for i in 0..64 {
        ipad[i] ^= key_block[i];
        opad[i] ^= key_block[i];
    }
    let mut inner = Vec::with_capacity(64 + message.len());
    inner.extend_from_slice(&ipad);
    inner.extend_from_slice(message);
    let inner_hash = sha256(&inner);

    let mut outer = Vec::with_capacity(96);
    outer.extend_from_slice(&opad);
    outer.extend_from_slice(&inner_hash);
    sha256(&outer)
}

/// Pure-Rust FIPS 180-4 SHA-256.
pub fn sha256(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = data.to_vec();
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

// ---------------------------------------------------------------------------
// BOTX-04 · Command parser `/cmd@bot:param1,param2 rest` & mention stripper
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedBotCommand {
    pub command: String,
    pub bot_username: Option<String>,
    pub params: Vec<String>,
    pub args: String,
}

/// Parse a bot command of the form `/cmd@bot:param1,param2 rest` (`BOTX-04`).
pub fn parse_bot_command(text: &str) -> Option<ParsedBotCommand> {
    let trimmed = text.trim();
    let without_slash = trimmed.strip_prefix('/')?;
    if without_slash.is_empty() {
        return None;
    }
    let (head, args) = match without_slash.split_once(char::is_whitespace) {
        Some((h, rest)) => (h, rest.trim().to_owned()),
        None => (without_slash, String::new()),
    };
    let (cmd_and_bot, params) = match head.split_once(':') {
        Some((cb, p)) => (
            cb,
            p.split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect(),
        ),
        None => (head, Vec::new()),
    };
    let (command, bot_username) = match cmd_and_bot.split_once('@') {
        Some((c, b)) if !b.is_empty() => (c.to_owned(), Some(b.to_owned())),
        Some((c, _)) => (c.to_owned(), None),
        None => (cmd_and_bot.to_owned(), None),
    };
    if command.is_empty() {
        return None;
    }
    Some(ParsedBotCommand {
        command,
        bot_username,
        params,
        args,
    })
}

/// Strip a leading `@bot_username` mention (case-insensitive) from group messages (`BOTX-04`).
pub fn strip_leading_bot_mention<'a>(text: &'a str, bot_username: &str) -> &'a str {
    let trimmed = text.trim_start();
    let handle = bot_username.trim_start_matches('@');
    if handle.is_empty() {
        return trimmed;
    }
    if let Some(after_at) = trimmed.strip_prefix('@') {
        let len = handle.len();
        if after_at.len() >= len && after_at[..len].eq_ignore_ascii_case(handle) {
            let tail = &after_at[len..];
            if tail.is_empty() || tail.starts_with(char::is_whitespace) || tail.starts_with(',') {
                return tail.trim_start_matches([',', ' ', '\t']);
            }
        }
    }
    trimmed
}

// ---------------------------------------------------------------------------
// BOTX-05 · Unified `NotReady` retry budget helper
// ---------------------------------------------------------------------------

/// Shared client-side retry budget for `ApiErrorKind::NotReady` responses (`BOTX-05`).
/// Total attempts include the initial send (default 20 for text/photo/file, 30 for video).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotReadyRetryPolicy {
    pub max_total_attempts: usize,
    pub delay_ms: u64,
}

impl NotReadyRetryPolicy {
    pub const fn for_standard_send() -> Self {
        Self {
            max_total_attempts: 20,
            delay_ms: 250,
        }
    }

    pub const fn for_video_send() -> Self {
        Self {
            max_total_attempts: 30,
            delay_ms: 500,
        }
    }

    /// Returns `true` when `attempt` (1-indexed) may retry after `err`.
    /// Never retries on non-`NotReady` errors or ambiguous transport disconnects (`Unknown`).
    pub fn should_retry(&self, attempt: usize, err: &ClientError) -> bool {
        if attempt >= self.max_total_attempts {
            return false;
        }
        matches!(
            err,
            ClientError::Api(tam)
                if tam.kind() == max_proto::payload::ApiErrorKind::NotReady
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to_hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn inline_keyboard_covers_all_7_button_types() {
        let kb = InlineKeyboard::new()
            .row(vec![
                InlineKeyboard::callback("CB", "p1"),
                InlineKeyboard::link("Link", "https://example.org"),
            ])
            .row(vec![
                InlineKeyboard::request_geo_location("Geo", Some(true)),
                InlineKeyboard::request_contact("Contact"),
                InlineKeyboard::message("Msg"),
                InlineKeyboard::open_app("App", Some("https://mini.app".into()), None, None),
                InlineKeyboard::clipboard("Copy", "secret-text"),
            ]);
        let val = inline_keyboard_attach(&kb);
        let serialized = val.to_string();
        for kind in [
            "callback",
            "link",
            "request_geo_location",
            "request_contact",
            "message",
            "open_app",
            "clipboard",
        ] {
            assert!(serialized.contains(kind), "missing button type {kind}");
        }
    }

    #[test]
    fn init_data_hmac_verifies_and_rejects_duplicates_bad_sig_and_expiry() {
        let bot_token = "bot_tok_test_123";
        let fields = "auth_date=1700000000&ip=1.2.3.4&query_id=Q1&start_param=ref%2B1&user=%7B%22id%22%3A7%7D";
        // Build canonical decoded data_check_string.
        let decoded_check =
            "auth_date=1700000000\nip=1.2.3.4\nquery_id=Q1\nstart_param=ref+1\nuser={\"id\":7}";
        let key = hmac_sha256(b"WebAppData", bot_token.as_bytes());
        let sig = to_hex(&hmac_sha256(&key, decoded_check.as_bytes()));
        let raw = format!("{fields}&hash={sig}");

        let claims = verify_init_data(&raw, bot_token, 300, 1_700_000_100).unwrap();
        assert_eq!(claims.query_id.as_deref(), Some("Q1"));
        assert_eq!(claims.start_param.as_deref(), Some("ref+1"));
        assert_eq!(claims.ip.as_deref(), Some("1.2.3.4"));
        assert!(!format!("{claims:?}").contains("Q1"));

        // Expired.
        assert_eq!(
            verify_init_data(&raw, bot_token, 300, 1_700_000_500),
            Err(InitDataError::Expired)
        );
        // Duplicate key rejected.
        let dup = format!("{raw}&query_id=Q2");
        assert!(matches!(
            verify_init_data(&dup, bot_token, 300, 1_700_000_100),
            Err(InitDataError::DuplicateKey(_))
        ));
        // Wrong token rejected.
        assert_eq!(
            verify_init_data(&raw, "wrong_token", 300, 1_700_000_100),
            Err(InitDataError::SignatureMismatch)
        );
    }

    #[test]
    fn parses_bot_commands_and_strips_leading_mention() {
        let parsed = parse_bot_command("/start@MyBot:a,b hello world").unwrap();
        assert_eq!(parsed.command, "start");
        assert_eq!(parsed.bot_username.as_deref(), Some("MyBot"));
        assert_eq!(parsed.params, vec!["a", "b"]);
        assert_eq!(parsed.args, "hello world");

        assert_eq!(strip_leading_bot_mention("@mybot, /ping", "MyBot"), "/ping");
        assert_eq!(strip_leading_bot_mention("@other hi", "MyBot"), "@other hi");
    }

    #[test]
    fn not_ready_retry_policy_enforces_attempt_budget() {
        let std_p = NotReadyRetryPolicy::for_standard_send();
        let not_ready = ClientError::Api(max_proto::payload::TamError {
            error: "not.ready".into(),
            ..Default::default()
        });
        assert!(std_p.should_retry(1, &not_ready));
        assert!(std_p.should_retry(19, &not_ready));
        assert!(!std_p.should_retry(20, &not_ready));
        assert!(!std_p.should_retry(1, &ClientError::Disconnected));
    }
}
