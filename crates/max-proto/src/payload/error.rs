use serde::{Deserialize, Serialize};
use std::fmt;

/// Typed classification of server `TamError::error` codes.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApiErrorKind {
    ProtoState,
    AuthTokenInvalid,
    WrongPassword,
    VerifyCodeWrong,
    NotReady,
    RateLimited,
    ChatDenied,
    NotFound,
    Unknown(String),
}

/// Server error payload returned when `cmd == PacketCmd::ResponseErr` (`3`) (`ppk.java` / `a8b.java`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TamError {
    #[serde(default)]
    pub error: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(
        rename = "localizedMessage",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub localized_message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

impl TamError {
    /// Classify the server error code into a typed `ApiErrorKind`.
    pub fn kind(&self) -> ApiErrorKind {
        match self.error.as_str() {
            "proto.state" => ApiErrorKind::ProtoState,
            "not.ready" => ApiErrorKind::NotReady,
            "FAIL_LOGIN_TOKEN" | "login.token" | "auth.token.invalid" => {
                ApiErrorKind::AuthTokenInvalid
            }
            "FAIL_WRONG_PASSWORD" | "password.wrong" | "verify.password.wrong" => {
                ApiErrorKind::WrongPassword
            }
            "verify.code.wrong" => ApiErrorKind::VerifyCodeWrong,
            "limit.exceeded" | "too.many.requests" | "rate.limit" => ApiErrorKind::RateLimited,
            "chat.denied" | "access.denied" => ApiErrorKind::ChatDenied,
            "not.found" | "chat.not.found" | "message.not.found" | "user.not.found" => {
                ApiErrorKind::NotFound
            }
            other => ApiErrorKind::Unknown(other.to_owned()),
        }
    }

    /// Returns true if the server signals invalid protocol/session state (`x0.java:762`),
    /// which requires closing the socket and re-initializing the session.
    pub fn is_proto_state(&self) -> bool {
        matches!(self.kind(), ApiErrorKind::ProtoState)
    }

    /// Returns true if the error is transient and safe to retry automatically (`not.ready`).
    pub fn is_retryable(&self) -> bool {
        matches!(self.kind(), ApiErrorKind::NotReady)
    }

    /// Returns true if the login token is rejected/expired and re-authentication is needed.
    pub fn is_session_expired(&self) -> bool {
        matches!(self.kind(), ApiErrorKind::AuthTokenInvalid)
    }

    /// Choose the best human-facing message (`localizedMessage` -> `title` -> `message`),
    /// skipping raw internal placeholder templates like `"Key: ..."`, falling back to `error`.
    pub fn user_message(&self) -> &str {
        for candidate in [
            self.localized_message.as_deref(),
            self.title.as_deref(),
            self.message.as_deref(),
        ]
        .into_iter()
        .flatten()
        {
            let trimmed = candidate.trim();
            if !trimmed.is_empty() && !trimmed.starts_with("Key:") && !trimmed.starts_with("key:")
            {
                return trimmed;
            }
        }
        self.error.as_str()
    }
}

impl fmt::Display for TamError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.error)?;
        if let Some(msg) = &self.message {
            write!(f, ": {msg}")?;
        }
        if let Some(loc) = &self.localized_message {
            write!(f, " ({loc})")?;
        }
        Ok(())
    }
}

impl std::error::Error for TamError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_classification_and_user_message_filtering() {
        let not_ready = TamError {
            error: "not.ready".into(),
            message: Some("Key: errors.not.ready".into()),
            localized_message: Some("Сервис ещё загружается".into()),
            ..Default::default()
        };
        assert_eq!(not_ready.kind(), ApiErrorKind::NotReady);
        assert!(not_ready.is_retryable());
        assert!(!not_ready.is_session_expired());
        assert_eq!(not_ready.user_message(), "Сервис ещё загружается");

        let expired = TamError {
            error: "FAIL_LOGIN_TOKEN".into(),
            message: Some("Key: auth.login.token".into()),
            ..Default::default()
        };
        assert_eq!(expired.kind(), ApiErrorKind::AuthTokenInvalid);
        assert!(expired.is_session_expired());
        assert_eq!(expired.user_message(), "FAIL_LOGIN_TOKEN");

        let proto = TamError {
            error: "proto.state".into(),
            ..Default::default()
        };
        assert!(proto.is_proto_state());
        assert_eq!(proto.kind(), ApiErrorKind::ProtoState);
    }
}
