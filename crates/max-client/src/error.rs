use std::time::Duration;

use max_core::{CoreError, StoreError};
use max_proto::payload::{ApiErrorKind, TamError};
use max_proto::{Opcode, ProtoError};
use max_transport_native::TransportError;
use thiserror::Error;

/// Unified error type returned by `MaxClient` async operations.
#[non_exhaustive]
#[derive(Debug, Error)]
pub enum ClientError {
    #[error("MAX API error: {0}")]
    Api(#[from] TamError),

    #[error("resource or command not found for opcode {opcode}")]
    NotFound { opcode: Opcode },

    #[error("request {opcode} timed out after {duration:?}")]
    Timeout { opcode: Opcode, duration: Duration },

    #[error("client request capacity reached")]
    Overloaded,

    #[error("client disconnected before response arrived")]
    Disconnected,

    #[error("client is not logged in")]
    NotLoggedIn,

    #[error("session token expired or revoked; re-authentication required")]
    SessionExpired,

    #[error("session store error: {0}")]
    Store(#[from] StoreError),

    #[error("session state machine error: {0}")]
    Core(#[from] CoreError),

    #[error("malformed response for opcode {opcode}")]
    MalformedResponse { opcode: Opcode },

    #[error("protocol error: {0}")]
    Proto(#[from] ProtoError),

    #[error("transport error: {0}")]
    Transport(#[from] TransportError),

    #[error("invalid argument: {0}")]
    InvalidArgument(String),

    #[cfg(feature = "media")]
    #[error("HTTP media error: {0}")]
    Http(String),
}

impl ClientError {
    /// Returns the classified `ApiErrorKind` if this is a server `TamError`.
    pub fn api_kind(&self) -> Option<ApiErrorKind> {
        match self {
            Self::Api(err) => Some(err.kind()),
            _ => None,
        }
    }

    pub fn is_retryable(&self) -> bool {
        matches!(self, Self::Api(err) if err.is_retryable())
    }

    pub fn is_permanent_send_failure(&self) -> bool {
        match self {
            Self::InvalidArgument(_) | Self::Proto(_) => true,
            Self::Api(err) => {
                !err.is_retryable()
                    && !err.is_session_expired()
                    && !err.is_proto_state()
                    && !matches!(
                        err.kind(),
                        ApiErrorKind::RateLimited | ApiErrorKind::NotReady
                    )
            }
            _ => false,
        }
    }

    pub fn is_session_expired(&self) -> bool {
        matches!(self, Self::SessionExpired)
            || matches!(self, Self::Api(err) if err.is_session_expired())
    }
}
