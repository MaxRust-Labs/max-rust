use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

/// Custom serde adapter so `Option<Vec<u8>>` encodes as MessagePack `bin` (`0xC4`/`0xC5`/`0xC6`),
/// matching APK `hbo.L` (`instanceof byte[]`), rather than an array of integers.
mod opt_msgpack_bytes {
    use std::fmt;

    use serde::de::{self, SeqAccess, Visitor};
    use serde::{Deserializer, Serializer};

    pub fn serialize<S>(value: &Option<Vec<u8>>, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        match value {
            Some(bytes) => serializer.serialize_bytes(bytes),
            None => serializer.serialize_none(),
        }
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<Option<Vec<u8>>, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct OptBytesVisitor;

        impl<'de> Visitor<'de> for OptBytesVisitor {
            type Value = Option<Vec<u8>>;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("optional binary bytes")
            }

            fn visit_none<E>(self) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                Ok(None)
            }

            fn visit_unit<E>(self) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                Ok(None)
            }

            fn visit_some<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
            where
                D: Deserializer<'de>,
            {
                deserializer.deserialize_bytes(BytesVisitor).map(Some)
            }

            fn visit_bytes<E>(self, v: &[u8]) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                Ok(Some(v.to_vec()))
            }

            fn visit_byte_buf<E>(self, v: Vec<u8>) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                Ok(Some(v))
            }

            fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
            where
                A: SeqAccess<'de>,
            {
                let mut out = Vec::new();
                while let Some(b) = seq.next_element::<u8>()? {
                    out.push(b);
                }
                Ok(Some(out))
            }
        }

        struct BytesVisitor;

        impl<'de> Visitor<'de> for BytesVisitor {
            type Value = Vec<u8>;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("binary bytes")
            }

            fn visit_bytes<E>(self, v: &[u8]) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                Ok(v.to_vec())
            }

            fn visit_byte_buf<E>(self, v: Vec<u8>) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                Ok(v)
            }

            fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
            where
                A: SeqAccess<'de>,
            {
                let mut out = Vec::new();
                while let Some(b) = seq.next_element::<u8>()? {
                    out.push(b);
                }
                Ok(out)
            }
        }

        deserializer.deserialize_option(OptBytesVisitor)
    }
}

/// Type of SMS/verification request in `AUTH_REQUEST (17)` (`so0.java`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AuthRequestType {
    #[serde(rename = "START_AUTH")]
    StartAuth,
    #[serde(rename = "RESEND")]
    Resend,
}

/// Request payload for `AUTH_REQUEST (17)` (`so0.java`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthRequest {
    pub phone: String,
    #[serde(rename = "type")]
    pub request_type: AuthRequestType,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "opt_msgpack_bytes"
    )]
    pub mode: Option<Vec<u8>>,
}

/// Response payload for `AUTH_REQUEST (17)` (`to0.java`).
#[derive(Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct AuthRequestResponse {
    /// Verification token (passed to `AUTH (18)` as `token`).
    #[serde(default)]
    pub token: String,
    #[serde(rename = "codeLength", default)]
    pub code_length: i32,
    #[serde(rename = "altActionDuration", default)]
    pub alt_action_duration: i64,
    #[serde(rename = "requestMaxDuration", default)]
    pub request_max_duration: i64,
    #[serde(rename = "requestCountLeft", default)]
    pub request_count_left: i32,
    #[serde(rename = "trackId", default)]
    pub track_id: Option<String>,
    #[serde(rename = "pollingInterval", default)]
    pub polling_interval: Option<i64>,
    #[serde(default)]
    pub ttl: Option<i64>,
    #[serde(rename = "callOutParams", default)]
    pub call_out_params: Option<rmpv::Value>,
}

impl fmt::Debug for AuthRequestResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AuthRequestResponse")
            .field(
                "token",
                &if self.token.is_empty() {
                    ""
                } else {
                    "[REDACTED]"
                },
            )
            .field("code_length", &self.code_length)
            .field("alt_action_duration", &self.alt_action_duration)
            .field("request_max_duration", &self.request_max_duration)
            .field("request_count_left", &self.request_count_left)
            .field("track_id", &self.track_id.as_ref().map(|_| "[REDACTED]"))
            .field("polling_interval", &self.polling_interval)
            .field("ttl", &self.ttl)
            .field("call_out_params", &self.call_out_params)
            .finish()
    }
}

/// Request payload for `AUTH (18)` (`ho0.java`).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthCheckCodeRequest {
    pub token: String,
    #[serde(rename = "verifyCode")]
    pub verify_code: String,
    #[serde(rename = "authTokenType")]
    pub auth_token_type: String,
}

impl fmt::Debug for AuthCheckCodeRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AuthCheckCodeRequest")
            .field("token", &"[REDACTED]")
            .field("verify_code", &"[REDACTED]")
            .field("auth_token_type", &self.auth_token_type)
            .finish()
    }
}

impl AuthCheckCodeRequest {
    pub fn check_code(token: impl Into<String>, verify_code: impl Into<String>) -> Self {
        Self {
            token: token.into(),
            verify_code: verify_code.into(),
            auth_token_type: "CHECK_CODE".to_owned(),
        }
    }
}

/// Token entry inside `AuthResponse::token_attrs` (`kno.java:42-98`).
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TokenAttr {
    #[serde(default)]
    pub token: String,
    #[serde(rename = "tokenTtl", default)]
    pub token_ttl: Option<i64>,
}

impl fmt::Debug for TokenAttr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TokenAttr")
            .field(
                "token",
                &if self.token.is_empty() {
                    ""
                } else {
                    "[REDACTED]"
                },
            )
            .field("token_ttl", &self.token_ttl)
            .finish()
    }
}

/// 2FA password challenge returned inside `AUTH (18)` (`mno.java:39-265`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct PasswordChallenge {
    #[serde(rename = "trackId", default)]
    pub track_id: String,
    #[serde(default)]
    pub hint: Option<String>,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub config: Option<rmpv::Value>,
}

/// Response payload for `AUTH (18)` (`un0.java`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct AuthResponse {
    /// Map keyed by token type, e.g. `"LOGIN"` or `"REGISTER"`.
    #[serde(rename = "tokenAttrs", default)]
    pub token_attrs: BTreeMap<String, TokenAttr>,
    #[serde(default)]
    pub profile: Option<rmpv::Value>,
    #[serde(rename = "passwordChallenge", default)]
    pub password_challenge: Option<PasswordChallenge>,
    #[serde(rename = "presetAvatars", default)]
    pub preset_avatars: Option<rmpv::Value>,
}

/// Request payload for `AUTH_LOGIN_CHECK_PASSWORD (115)` (`afl.java:120-129`).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthLoginCheckPasswordRequest {
    #[serde(rename = "trackId")]
    pub track_id: String,
    pub password: String,
}

impl fmt::Debug for AuthLoginCheckPasswordRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AuthLoginCheckPasswordRequest")
            .field("track_id", &"[REDACTED]")
            .field("password", &"[REDACTED]")
            .finish()
    }
}

/// Response payload for `AUTH_LOGIN_CHECK_PASSWORD (115)` (`co0.java` / `op4.java:1587-1731`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct AuthLoginCheckPasswordResponse {
    #[serde(rename = "tokenAttrs", default)]
    pub token_attrs: BTreeMap<String, TokenAttr>,
    #[serde(default)]
    pub profile: Option<rmpv::Value>,
}

impl AuthLoginCheckPasswordResponse {
    pub fn login_token(&self) -> Option<&str> {
        self.token_attrs
            .get("LOGIN")
            .map(|a| a.token.as_str())
            .filter(|t| !t.is_empty())
    }
}

/// Capability codes accepted by `AUTH_SET_2FA (111)` (`v3m.java` in MAX 26.44.0).
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TwoFaCapability {
    SetPassword,
    UpdatePassword,
    RestorePassword,
    Hint,
    Email,
    Remove2Fa,
}

impl TwoFaCapability {
    pub const fn as_u8(self) -> u8 {
        match self {
            Self::SetPassword => 0,
            Self::UpdatePassword => 1,
            Self::RestorePassword => 2,
            Self::Hint => 3,
            Self::Email => 4,
            Self::Remove2Fa => 5,
        }
    }
}

/// Request payload for `AUTH_CREATE_TRACK (112)` (`q7e.java:98`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AuthCreateTrackRequest {
    #[serde(rename = "type")]
    pub track_type: i16,
}

/// Response payload for `AUTH_CREATE_TRACK (112)` (`i3m.java:1561`).
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AuthCreateTrackResponse {
    #[serde(rename = "trackId", default)]
    pub track_id: String,
}

impl fmt::Debug for AuthCreateTrackResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AuthCreateTrackResponse")
            .field(
                "track_id",
                &if self.track_id.is_empty() {
                    ""
                } else {
                    "[REDACTED]"
                },
            )
            .finish()
    }
}

/// Request payload for `AUTH_2FA_DETAILS (104)` (`q7e.java:138`).
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AuthTwoFaDetailsRequest {
    #[serde(rename = "trackId", default, skip_serializing_if = "Option::is_none")]
    pub track_id: Option<String>,
}

impl fmt::Debug for AuthTwoFaDetailsRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AuthTwoFaDetailsRequest")
            .field("track_id", &self.track_id.as_ref().map(|_| "[REDACTED]"))
            .finish()
    }
}

/// Nested `password` info inside `AUTH_2FA_DETAILS (104)` (`m9p.java:158`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AuthTwoFaPasswordInfo {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
}

/// Response payload for `AUTH_2FA_DETAILS (104)` (`jt7.java:1539`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AuthTwoFaDetailsResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<AuthTwoFaPasswordInfo>,
}

/// Request payload for `AUTH_SET_2FA (111)` (`q7e.java:14`).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthSetTwoFaRequest {
    #[serde(rename = "trackId")]
    pub track_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    #[serde(rename = "remove2fa", default, skip_serializing_if = "Option::is_none")]
    pub remove_2fa: Option<bool>,
    #[serde(rename = "expectedCapabilities", default)]
    pub expected_capabilities: Vec<u8>,
}

impl fmt::Debug for AuthSetTwoFaRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AuthSetTwoFaRequest")
            .field("track_id", &"[REDACTED]")
            .field("password", &self.password.as_ref().map(|_| "[REDACTED]"))
            .field("hint", &self.hint)
            .field("remove_2fa", &self.remove_2fa)
            .field("expected_capabilities", &self.expected_capabilities)
            .finish()
    }
}

impl AuthSetTwoFaRequest {
    pub fn set_password(
        track_id: impl Into<String>,
        password: impl Into<String>,
        hint: Option<String>,
    ) -> Self {
        let mut caps = vec![TwoFaCapability::SetPassword.as_u8()];
        if hint.as_deref().is_some_and(|h| !h.is_empty()) {
            caps.push(TwoFaCapability::Hint.as_u8());
        }
        Self {
            track_id: track_id.into(),
            password: Some(password.into()),
            hint,
            remove_2fa: None,
            expected_capabilities: caps,
        }
    }

    pub fn update_password(
        track_id: impl Into<String>,
        password: impl Into<String>,
        hint: Option<String>,
    ) -> Self {
        let mut caps = vec![TwoFaCapability::UpdatePassword.as_u8()];
        if hint.as_deref().is_some_and(|h| !h.is_empty()) {
            caps.push(TwoFaCapability::Hint.as_u8());
        }
        Self {
            track_id: track_id.into(),
            password: Some(password.into()),
            hint,
            remove_2fa: None,
            expected_capabilities: caps,
        }
    }

    pub fn remove(track_id: impl Into<String>) -> Self {
        Self {
            track_id: track_id.into(),
            password: None,
            hint: None,
            remove_2fa: Some(true),
            expected_capabilities: vec![TwoFaCapability::Remove2Fa.as_u8()],
        }
    }

    /// Add `TwoFaCapability::Email (4)` to `expected_capabilities` when a recovery email
    /// has been verified on the same track (`references/rumax/src/api/two_factor.rs:173-183`).
    pub fn with_email_verified(mut self) -> Self {
        let cap = TwoFaCapability::Email.as_u8();
        if !self.expected_capabilities.contains(&cap) {
            self.expected_capabilities.push(cap);
        }
        self
    }
}

/// Request payload for `AUTH_VALIDATE_PASSWORD (107)` (`references/rumax/src/api/two_factor.rs:29-40`).
///
/// `Debug` redacts `track_id` and `password` (`2FA-04`).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthValidatePasswordRequest {
    #[serde(rename = "trackId")]
    pub track_id: String,
    pub password: String,
}

impl fmt::Debug for AuthValidatePasswordRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AuthValidatePasswordRequest")
            .field("track_id", &"[REDACTED]")
            .field("password", &"[REDACTED]")
            .finish()
    }
}

/// Request payload for `AUTH_VALIDATE_HINT (108)` (`references/rumax/src/api/two_factor.rs:42-53`).
///
/// `Debug` redacts `track_id` (`2FA-04`).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthValidateHintRequest {
    #[serde(rename = "trackId")]
    pub track_id: String,
    pub hint: String,
}

impl fmt::Debug for AuthValidateHintRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AuthValidateHintRequest")
            .field("track_id", &"[REDACTED]")
            .field("hint", &self.hint)
            .finish()
    }
}

/// Request payload for `AUTH_VERIFY_EMAIL (109)` (`references/rumax/src/api/two_factor.rs:55-66`).
///
/// `Debug` redacts `track_id` and `email` (`2FA-04`).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthVerifyEmailRequest {
    #[serde(rename = "trackId")]
    pub track_id: String,
    pub email: String,
}

impl fmt::Debug for AuthVerifyEmailRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AuthVerifyEmailRequest")
            .field("track_id", &"[REDACTED]")
            .field("email", &"[REDACTED]")
            .finish()
    }
}

/// Response payload for `AUTH_VERIFY_EMAIL (109)` (`decompiled/26.45.0` `m4d.java:673-827`, `np0`).
///
/// `Debug` redacts `track_id` (`2FA-04`).
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AuthVerifyEmailResponse {
    #[serde(rename = "trackId", default)]
    pub track_id: String,
    #[serde(rename = "codeLength", default)]
    pub code_length: i32,
    #[serde(rename = "blockingDuration", default)]
    pub blocking_duration: i32,
}

impl fmt::Debug for AuthVerifyEmailResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AuthVerifyEmailResponse")
            .field(
                "track_id",
                &if self.track_id.is_empty() {
                    ""
                } else {
                    "[REDACTED]"
                },
            )
            .field("code_length", &self.code_length)
            .field("blocking_duration", &self.blocking_duration)
            .finish()
    }
}

/// Request payload for `AUTH_CHECK_EMAIL (110)` (`references/rumax/src/api/two_factor.rs:68-79`).
///
/// `Debug` redacts `track_id` and `verify_code` (`2FA-04`).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthCheckEmailRequest {
    #[serde(rename = "trackId")]
    pub track_id: String,
    #[serde(rename = "verifyCode")]
    pub verify_code: String,
}

impl fmt::Debug for AuthCheckEmailRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AuthCheckEmailRequest")
            .field("track_id", &"[REDACTED]")
            .field("verify_code", &"[REDACTED]")
            .finish()
    }
}

/// Response payload for `AUTH_CHECK_EMAIL (110)` (`decompiled/26.45.0` `dif.java:1011-1132`, `eo0`).
///
/// `Debug` redacts `track_id` and `email` (`2FA-04`).
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AuthCheckEmailResponse {
    #[serde(rename = "trackId", default)]
    pub track_id: String,
    #[serde(default)]
    pub email: String,
}

impl fmt::Debug for AuthCheckEmailResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AuthCheckEmailResponse")
            .field(
                "track_id",
                &if self.track_id.is_empty() {
                    ""
                } else {
                    "[REDACTED]"
                },
            )
            .field(
                "email",
                &if self.email.is_empty() {
                    ""
                } else {
                    "[REDACTED]"
                },
            )
            .finish()
    }
}

/// Request payload for `AUTH_CHECK_PASSWORD (113)` (`references/rumax/src/api/two_factor.rs:89-100`).
///
/// Used to verify the current 2FA password inside an authenticated management track before
/// changing or removing protection. Distinct from `AUTH_LOGIN_CHECK_PASSWORD (115)` (`2FA-04`).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthCheckPasswordRequest {
    #[serde(rename = "trackId")]
    pub track_id: String,
    pub password: String,
}

impl fmt::Debug for AuthCheckPasswordRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AuthCheckPasswordRequest")
            .field("track_id", &"[REDACTED]")
            .field("password", &"[REDACTED]")
            .finish()
    }
}

/// Response payload for `AUTH_CHECK_PASSWORD (113)` (`decompiled/26.45.0` `uqj.java:1139-1234`, `fo0`).
///
/// `Debug` redacts `track_id` (`2FA-04`).
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AuthCheckPasswordResponse {
    #[serde(rename = "trackId", default)]
    pub track_id: String,
}

impl fmt::Debug for AuthCheckPasswordResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AuthCheckPasswordResponse")
            .field(
                "track_id",
                &if self.track_id.is_empty() {
                    ""
                } else {
                    "[REDACTED]"
                },
            )
            .finish()
    }
}

impl AuthResponse {
    pub fn login_token(&self) -> Option<&str> {
        self.token_attrs
            .get("LOGIN")
            .map(|a| a.token.as_str())
            .filter(|t| !t.is_empty())
    }

    pub fn register_token(&self) -> Option<&str> {
        self.token_attrs
            .get("REGISTER")
            .map(|a| a.token.as_str())
            .filter(|t| !t.is_empty())
    }

    pub fn requires_password(&self) -> bool {
        self.password_challenge.is_some()
    }
}

/// Request payload for `AUTH_CONFIRM (23)` (`xn0.java`).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthConfirmRequest {
    pub token: String,
    #[serde(rename = "tokenType")]
    pub token_type: String,
    #[serde(rename = "firstName")]
    pub first_name: String,
    #[serde(rename = "lastName", default, skip_serializing_if = "Option::is_none")]
    pub last_name: Option<String>,
    #[serde(rename = "photoId", default, skip_serializing_if = "Option::is_none")]
    pub photo_id: Option<i64>,
    #[serde(
        rename = "avatarType",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub avatar_type: Option<String>,
}

impl fmt::Debug for AuthConfirmRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AuthConfirmRequest")
            .field("token", &"[REDACTED]")
            .field("token_type", &self.token_type)
            .field("first_name", &self.first_name)
            .field("last_name", &self.last_name)
            .field("photo_id", &self.photo_id)
            .field("avatar_type", &self.avatar_type)
            .finish()
    }
}

impl AuthConfirmRequest {
    pub fn register(
        token: impl Into<String>,
        first_name: impl Into<String>,
        last_name: Option<String>,
    ) -> Self {
        Self {
            token: token.into(),
            token_type: "REGISTER".to_owned(),
            first_name: first_name.into(),
            last_name,
            photo_id: None,
            avatar_type: None,
        }
    }
}

/// Response payload for `AUTH_CONFIRM (23)` (`vn0.java`).
#[derive(Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct AuthConfirmResponse {
    #[serde(default)]
    pub token: String,
    #[serde(rename = "tokenType", default)]
    pub token_type: Option<String>,
    #[serde(default)]
    pub profile: Option<rmpv::Value>,
}

impl fmt::Debug for AuthConfirmResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AuthConfirmResponse")
            .field(
                "token",
                &if self.token.is_empty() {
                    ""
                } else {
                    "[REDACTED]"
                },
            )
            .field("token_type", &self.token_type)
            .field("profile", &self.profile)
            .finish()
    }
}

/// Experiment flags map inside `LOGIN (19)` (`e1b.java:34-39`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct LoginExperiments {
    #[serde(
        rename = "chatsCountGroups",
        default,
        skip_serializing_if = "Option::is_none",
        with = "opt_msgpack_bytes"
    )]
    pub chats_count_groups: Option<Vec<u8>>,
}

/// Request payload for `LOGIN (19)` (`e1b.java`).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoginRequest {
    pub token: String,
    pub interactive: bool,
    #[serde(rename = "chatsSync", default, skip_serializing_if = "Option::is_none")]
    pub chats_sync: Option<i64>,
    #[serde(
        rename = "contactsSync",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub contacts_sync: Option<i64>,
    #[serde(rename = "presenceSync")]
    pub presence_sync: i64,
    #[serde(
        rename = "configHash",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub config_hash: Option<String>,
    #[serde(rename = "callsSync", default, skip_serializing_if = "Option::is_none")]
    pub calls_sync: Option<i64>,
    #[serde(rename = "lastLogin", default, skip_serializing_if = "Option::is_none")]
    pub last_login: Option<i64>,
    #[serde(
        rename = "bannersSync",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub banners_sync: Option<i64>,
    #[serde(
        rename = "chatCacheFingerprint",
        default,
        skip_serializing_if = "Option::is_none",
        with = "opt_msgpack_bytes"
    )]
    pub chat_cache_fingerprint: Option<Vec<u8>>,
    pub exp: LoginExperiments,
    #[serde(rename = "aId", default, skip_serializing_if = "Option::is_none")]
    pub a_id: Option<String>,
}

impl fmt::Debug for LoginRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LoginRequest")
            .field("token", &"[REDACTED]")
            .field("interactive", &self.interactive)
            .field("chats_sync", &self.chats_sync)
            .field("contacts_sync", &self.contacts_sync)
            .field("presence_sync", &self.presence_sync)
            .field("config_hash", &self.config_hash)
            .field("calls_sync", &self.calls_sync)
            .field("last_login", &self.last_login)
            .field("banners_sync", &self.banners_sync)
            .field(
                "chat_cache_fingerprint",
                &self
                    .chat_cache_fingerprint
                    .as_ref()
                    .map(|b| format!("<{} bytes>", b.len())),
            )
            .field("exp", &self.exp)
            .field("a_id", &self.a_id)
            .finish()
    }
}

impl LoginRequest {
    pub fn fresh(token: impl Into<String>, interactive: bool) -> Self {
        Self {
            token: token.into(),
            interactive,
            chats_sync: None,
            contacts_sync: None,
            presence_sync: -1,
            config_hash: None,
            calls_sync: None,
            last_login: None,
            banners_sync: None,
            chat_cache_fingerprint: None,
            exp: LoginExperiments::default(),
            a_id: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Opcode, Packet, PacketCmd};

    #[test]
    fn auth_request_and_login_msgpack_roundtrip() {
        let req = AuthRequest {
            phone: "+79990001122".to_owned(),
            request_type: AuthRequestType::StartAuth,
            mode: None,
        };
        let pkt =
            Packet::from_msgpack(PacketCmd::RequestOrNotif, 2, Opcode::AuthRequest, &req).unwrap();
        let decoded: AuthRequest = pkt.decode_msgpack().unwrap();
        assert_eq!(decoded, req);

        let login = LoginRequest::fresh("secret_token_123", true);
        let pkt =
            Packet::from_msgpack(PacketCmd::RequestOrNotif, 3, Opcode::Login, &login).unwrap();
        let decoded: LoginRequest = pkt.decode_msgpack().unwrap();
        assert_eq!(decoded, login);
    }

    #[test]
    fn integrity_blobs_encode_as_msgpack_bin8() {
        let blob = vec![0xAB; 96];

        let req = AuthRequest {
            phone: "+79990001122".to_owned(),
            request_type: AuthRequestType::StartAuth,
            mode: Some(blob.clone()),
        };
        let pkt =
            Packet::from_msgpack(PacketCmd::RequestOrNotif, 4, Opcode::AuthRequest, &req).unwrap();
        // Verify raw MsgPack contains key "mode" followed by bin8 header 0xC4 0x60 + 96 bytes
        let mut expected_fragment = vec![0xA4, b'm', b'o', b'd', b'e', 0xC4, 0x60];
        expected_fragment.extend_from_slice(&blob);
        assert!(
            pkt.payload
                .windows(expected_fragment.len())
                .any(|w| w == expected_fragment.as_slice()),
            "expected MsgPack bin8 (0xC4 0x60) for AuthRequest.mode"
        );
        let decoded: AuthRequest = pkt.decode_msgpack().unwrap();
        assert_eq!(decoded, req);

        let mut login = LoginRequest::fresh("tok", true);
        login.chat_cache_fingerprint = Some(blob.clone());
        let pkt =
            Packet::from_msgpack(PacketCmd::RequestOrNotif, 5, Opcode::Login, &login).unwrap();
        let val = pkt.decode_value().unwrap();
        let map = val.as_map().unwrap();
        let fp = map
            .iter()
            .find(|(k, _)| k.as_str() == Some("chatCacheFingerprint"))
            .map(|(_, v)| v)
            .expect("missing chatCacheFingerprint key");
        assert_eq!(
            fp.as_slice(),
            Some(blob.as_slice()),
            "expected MsgPack Binary value"
        );
        let decoded: LoginRequest = pkt.decode_msgpack().unwrap();
        assert_eq!(decoded, login);
    }

    #[test]
    fn auth_2fa_password_payloads_roundtrip() {
        let auth_resp = AuthResponse {
            password_challenge: Some(PasswordChallenge {
                track_id: "track_2fa_xyz".to_owned(),
                hint: Some("pet name".to_owned()),
                email: Some("a***@b.ru".to_owned()),
                config: None,
            }),
            ..Default::default()
        };
        let pkt = Packet::from_msgpack(PacketCmd::ResponseOk, 6, Opcode::Auth, &auth_resp).unwrap();
        let decoded: AuthResponse = pkt.decode_msgpack().unwrap();
        assert_eq!(decoded, auth_resp);

        // CALLX-11: verify MAX 26.46.0 shape (`profile`, `tokenTypes`, `tokenAttrs`, `passwordChallenge`)
        // decodes cleanly whether `token` is absent or present.
        let synthetic_26_46 = rmpv::Value::Map(vec![
            (
                rmpv::Value::String("profile".into()),
                rmpv::Value::Map(vec![(
                    rmpv::Value::String("contact".into()),
                    rmpv::Value::Map(vec![]),
                )]),
            ),
            (
                rmpv::Value::String("tokenTypes".into()),
                rmpv::Value::Array(vec![rmpv::Value::String("LOGIN".into())]),
            ),
            (
                rmpv::Value::String("tokenAttrs".into()),
                rmpv::Value::Map(vec![(
                    rmpv::Value::String("LOGIN".into()),
                    rmpv::Value::Map(vec![(
                        rmpv::Value::String("tokenTtl".into()),
                        rmpv::Value::Integer(3600.into()),
                    )]),
                )]),
            ),
            (
                rmpv::Value::String("passwordChallenge".into()),
                rmpv::Value::Map(vec![
                    (
                        rmpv::Value::String("trackId".into()),
                        rmpv::Value::String("trk_2646".into()),
                    ),
                    (
                        rmpv::Value::String("hint".into()),
                        rmpv::Value::String("hint".into()),
                    ),
                ]),
            ),
        ]);
        let decoded_26_46: AuthResponse = rmpv::ext::from_value(synthetic_26_46).unwrap();
        assert!(decoded_26_46.requires_password());
        assert!(decoded_26_46.login_token().is_none());
        assert_eq!(
            decoded_26_46
                .token_attrs
                .get("LOGIN")
                .and_then(|a| a.token_ttl),
            Some(3600)
        );

        let check_req = AuthLoginCheckPasswordRequest {
            track_id: "track_2fa_xyz".to_owned(),
            password: "my-secret-password".to_owned(),
        };
        let pkt = Packet::from_msgpack(
            PacketCmd::RequestOrNotif,
            7,
            Opcode::AuthLoginCheckPassword,
            &check_req,
        )
        .unwrap();
        let decoded_req: AuthLoginCheckPasswordRequest = pkt.decode_msgpack().unwrap();
        assert_eq!(decoded_req, check_req);

        let mut token_attrs = BTreeMap::new();
        token_attrs.insert(
            "LOGIN".to_owned(),
            TokenAttr {
                token: "tok_after_2fa".to_owned(),
                token_ttl: Some(3600),
            },
        );
        let check_resp = AuthLoginCheckPasswordResponse {
            token_attrs,
            profile: None,
        };
        let pkt = Packet::from_msgpack(
            PacketCmd::ResponseOk,
            7,
            Opcode::AuthLoginCheckPassword,
            &check_resp,
        )
        .unwrap();
        let decoded_resp: AuthLoginCheckPasswordResponse = pkt.decode_msgpack().unwrap();
        assert_eq!(decoded_resp.login_token(), Some("tok_after_2fa"));
    }

    #[test]
    fn sensitive_auth_fields_are_redacted_in_debug() {
        let login = LoginRequest::fresh("super_secret_login_tok", true);
        let dbg = format!("{login:?}");
        assert!(!dbg.contains("super_secret_login_tok"));
        assert!(dbg.contains("[REDACTED]"));

        let attr = TokenAttr {
            token: "secret_token_attr".into(),
            token_ttl: Some(60),
        };
        assert!(!format!("{attr:?}").contains("secret_token_attr"));

        let pwd = AuthLoginCheckPasswordRequest {
            track_id: "track_secret_1".into(),
            password: "my_password_123".into(),
        };
        let pwd_dbg = format!("{pwd:?}");
        assert!(!pwd_dbg.contains("my_password_123"));
        assert!(!pwd_dbg.contains("track_secret_1"));

        let confirm = AuthConfirmResponse {
            token: "confirm_secret_tok".into(),
            ..Default::default()
        };
        assert!(!format!("{confirm:?}").contains("confirm_secret_tok"));

        let check = AuthCheckCodeRequest::check_code("verify_secret_tok", "123456");
        let check_dbg = format!("{check:?}");
        assert!(!check_dbg.contains("verify_secret_tok"));
        assert!(!check_dbg.contains("123456"));

        let set_2fa = AuthSetTwoFaRequest::set_password(
            "track_2fa_secret",
            "new_pass_777",
            Some("hint".into()),
        );
        let set_dbg = format!("{set_2fa:?}");
        assert!(!set_dbg.contains("track_2fa_secret"));
        assert!(!set_dbg.contains("new_pass_777"));

        let pkt =
            Packet::from_msgpack(PacketCmd::RequestOrNotif, 9, Opcode::AuthSetTwoFa, &set_2fa)
                .unwrap();
        assert_eq!(
            pkt.decode_msgpack::<AuthSetTwoFaRequest>().unwrap(),
            set_2fa
        );

        let details = AuthTwoFaDetailsResponse {
            password: Some(AuthTwoFaPasswordInfo {
                enabled: true,
                hint: Some("my hint".into()),
                email: Some("u***@example.com".into()),
            }),
        };
        let pkt = Packet::from_msgpack(
            PacketCmd::ResponseOk,
            10,
            Opcode::AuthTwoFaDetails,
            &details,
        )
        .unwrap();
        assert_eq!(
            pkt.decode_msgpack::<AuthTwoFaDetailsResponse>().unwrap(),
            details
        );
    }

    #[test]
    fn two_fa_management_payloads_roundtrip_and_redact_canaries() {
        const CANARY_TRACK: &str = "canary_2fa_track_a1b2";
        const CANARY_PASS: &str = "canary_2fa_pass_c3d4";
        const CANARY_EMAIL: &str = "canary.user@example.invalid";
        const CANARY_CODE: &str = "canary_code_987654";

        let vp = AuthValidatePasswordRequest {
            track_id: CANARY_TRACK.into(),
            password: CANARY_PASS.into(),
        };
        assert!(!format!("{vp:?}").contains(CANARY_TRACK));
        assert!(!format!("{vp:?}").contains(CANARY_PASS));

        let vh = AuthValidateHintRequest {
            track_id: CANARY_TRACK.into(),
            hint: "hint_ok".into(),
        };
        assert!(!format!("{vh:?}").contains(CANARY_TRACK));

        let ve_req = AuthVerifyEmailRequest {
            track_id: CANARY_TRACK.into(),
            email: CANARY_EMAIL.into(),
        };
        assert!(!format!("{ve_req:?}").contains(CANARY_TRACK));
        assert!(!format!("{ve_req:?}").contains(CANARY_EMAIL));

        let ve_raw = rmpv::Value::Map(vec![
            (
                rmpv::Value::String("trackId".into()),
                rmpv::Value::String(CANARY_TRACK.into()),
            ),
            (
                rmpv::Value::String("codeLength".into()),
                rmpv::Value::Integer(6.into()),
            ),
            (
                rmpv::Value::String("blockingDuration".into()),
                rmpv::Value::Integer(60.into()),
            ),
            (
                rmpv::Value::String("extraField".into()),
                rmpv::Value::Boolean(true),
            ),
        ]);
        let ve_resp: AuthVerifyEmailResponse = rmpv::ext::from_value(ve_raw).unwrap();
        assert_eq!(ve_resp.code_length, 6);
        assert_eq!(ve_resp.blocking_duration, 60);
        assert!(!format!("{ve_resp:?}").contains(CANARY_TRACK));

        let ce_req = AuthCheckEmailRequest {
            track_id: CANARY_TRACK.into(),
            verify_code: CANARY_CODE.into(),
        };
        assert!(!format!("{ce_req:?}").contains(CANARY_TRACK));
        assert!(!format!("{ce_req:?}").contains(CANARY_CODE));

        let ce_resp = AuthCheckEmailResponse {
            track_id: CANARY_TRACK.into(),
            email: CANARY_EMAIL.into(),
        };
        assert!(!format!("{ce_resp:?}").contains(CANARY_TRACK));
        assert!(!format!("{ce_resp:?}").contains(CANARY_EMAIL));

        let cp_req = AuthCheckPasswordRequest {
            track_id: CANARY_TRACK.into(),
            password: CANARY_PASS.into(),
        };
        assert!(!format!("{cp_req:?}").contains(CANARY_TRACK));
        assert!(!format!("{cp_req:?}").contains(CANARY_PASS));

        let cp_resp = AuthCheckPasswordResponse {
            track_id: CANARY_TRACK.into(),
        };
        assert!(!format!("{cp_resp:?}").contains(CANARY_TRACK));

        let set_with_email =
            AuthSetTwoFaRequest::set_password(CANARY_TRACK, CANARY_PASS, Some("my hint".into()))
                .with_email_verified();
        assert_eq!(set_with_email.expected_capabilities, vec![0, 3, 4]);
        let set_with_email = set_with_email.with_email_verified();
        assert_eq!(set_with_email.expected_capabilities, vec![0, 3, 4]);
    }
}

// ---------------------------------------------------------------------------
// 0.37.0 · Callout/Flash-call, Register w/ Avatar, Preset Avatars, Profile Delete & LOGIN2
// ---------------------------------------------------------------------------

/// Separate newtype for flash-call/callout tracks (`AUTH_CHECK_CALL 294`, `AUTH_BY_TRACK 291`).
/// Distinct from Web/WS QR tracks so the two track flows are never conflated (`AUTHX-02`).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallTrackId(pub String);

impl fmt::Debug for CallTrackId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("CallTrackId([REDACTED])")
    }
}

/// Request payload for `AUTH_CHECK_CALL (294)` and `AUTH_BY_TRACK (291)` (`AUTHX-02`).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthTrackRequest {
    #[serde(rename = "trackId")]
    pub track_id: String,
}

impl fmt::Debug for AuthTrackRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AuthTrackRequest")
            .field("track_id", &"[REDACTED]")
            .finish()
    }
}

/// Response payload for `AUTH_CHECK_CALL (294)` / `AUTH_BY_TRACK (291)` (`AUTHX-02`).
#[derive(Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct AuthTrackResponse {
    #[serde(default)]
    pub status: Option<rmpv::Value>,
    #[serde(rename = "tokenAttrs", default)]
    pub token_attrs: Option<BTreeMap<String, rmpv::Value>>,
    #[serde(rename = "passwordChallenge", default)]
    pub password_challenge: Option<PasswordChallenge>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, rmpv::Value>,
}

impl fmt::Debug for AuthTrackResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AuthTrackResponse")
            .field("has_status", &self.status.is_some())
            .field("has_token_attrs", &self.token_attrs.is_some())
            .field("has_password_challenge", &self.password_challenge.is_some())
            .finish()
    }
}

/// Request payload for `AUTH_CONFIRM (23)` with optional avatar (`AUTHX-03`).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthRegisterWithAvatarRequest {
    #[serde(rename = "firstName")]
    pub first_name: String,
    #[serde(rename = "lastName", default, skip_serializing_if = "Option::is_none")]
    pub last_name: Option<String>,
    #[serde(rename = "tokenType")]
    pub token_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    #[serde(rename = "photoId", default, skip_serializing_if = "Option::is_none")]
    pub photo_id: Option<i64>,
    #[serde(
        rename = "avatarType",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub avatar_type: Option<String>,
}

impl fmt::Debug for AuthRegisterWithAvatarRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AuthRegisterWithAvatarRequest")
            .field("first_name", &self.first_name)
            .field("has_last_name", &self.last_name.is_some())
            .field("token_type", &self.token_type)
            .field("has_token", &self.token.is_some())
            .field("photo_id", &self.photo_id)
            .field("avatar_type", &self.avatar_type)
            .finish()
    }
}

/// Request payload for `PROFILE (16)` setting avatar photo token (`AUTHX-03`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetProfilePhotoRequest {
    #[serde(rename = "photoToken")]
    pub photo_token: String,
    #[serde(rename = "avatarType")]
    pub avatar_type: String,
}

/// Response payload for `PRESET_AVATARS (25)` (`AUTHX-03`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct PresetAvatarsResponse {
    #[serde(default)]
    pub avatars: Vec<rmpv::Value>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, rmpv::Value>,
}

/// Request payload for `AUTH_LOGIN_PROFILE_DELETE (116)` verified against
/// `decompiled/26.45.0/sources/defpackage/lkc.java:246` (`AUTHX-05`).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthLoginProfileDeleteRequest {
    #[serde(rename = "trackId")]
    pub track_id: String,
    pub delete: bool,
}

impl fmt::Debug for AuthLoginProfileDeleteRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AuthLoginProfileDeleteRequest")
            .field("track_id", &"[REDACTED]")
            .field("delete", &self.delete)
            .finish()
    }
}

/// Response payload for `AUTH_LOGIN_PROFILE_DELETE (116)`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AuthLoginProfileDeleteResponse {
    #[serde(rename = "deleteTime", default)]
    pub delete_time: i64,
}

/// Evaluate whether `LOGIN2 (8)` should follow `LOGIN (19)` based on `login2Flags` (`AUTHX-07`).
pub fn needs_login2(login2_flags: Option<i64>) -> bool {
    matches!(login2_flags, Some(flags) if flags != 0)
}

/// Merge a `LOGIN2 (8)` partial response into an existing map without dropping keys when
/// `connection_generation` still matches the `LOGIN (19)` connection (`AUTHX-07`).
pub fn merge_login2_if_same_connection(
    login_conn_gen: u64,
    current_conn_gen: u64,
    target: &mut BTreeMap<String, rmpv::Value>,
    patch: &BTreeMap<String, rmpv::Value>,
) -> bool {
    if login_conn_gen != current_conn_gen {
        return false;
    }
    for (k, v) in patch {
        target.insert(k.clone(), v.clone());
    }
    true
}

#[cfg(test)]
mod rel_370_auth_tests {
    use super::*;

    #[test]
    fn track_and_profile_delete_redact_secrets_and_login2_guards_connection_gen() {
        let tid = CallTrackId("CANARY_CALL_TRACK_9".into());
        assert!(!format!("{tid:?}").contains("CANARY_CALL_TRACK_9"));

        let del_req = AuthLoginProfileDeleteRequest {
            track_id: "CANARY_DEL_TRACK".into(),
            delete: true,
        };
        assert!(!format!("{del_req:?}").contains("CANARY_DEL_TRACK"));

        let reg = AuthRegisterWithAvatarRequest {
            first_name: "Alice".into(),
            last_name: None,
            token_type: "REGISTER".into(),
            token: Some("CANARY_REG_TOK".into()),
            photo_id: Some(7),
            avatar_type: Some("PRESET_AVATAR".into()),
        };
        assert!(!format!("{reg:?}").contains("CANARY_REG_TOK"));

        assert!(!needs_login2(None));
        assert!(!needs_login2(Some(0)));
        assert!(needs_login2(Some(3)));

        let mut base = BTreeMap::new();
        base.insert("keep".into(), rmpv::Value::Boolean(true));
        let mut patch = BTreeMap::new();
        patch.insert("extra".into(), rmpv::Value::Integer(5.into()));
        // Reconnect between 19 and 8 discards stale LOGIN2 merge.
        assert!(!merge_login2_if_same_connection(1, 2, &mut base, &patch));
        assert!(!base.contains_key("extra"));
        // Same connection merges cleanly.
        assert!(merge_login2_if_same_connection(2, 2, &mut base, &patch));
        assert_eq!(base.get("extra"), Some(&rmpv::Value::Integer(5.into())));
    }
}
