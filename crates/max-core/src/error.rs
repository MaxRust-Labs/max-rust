use max_proto::ProtoError;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("storage I/O error: {0}")]
    Io(String),

    #[error("storage serialization error: {0}")]
    Serde(String),
}

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("protocol error: {0}")]
    Proto(#[from] ProtoError),

    #[error("invalid session state: {0}")]
    InvalidState(&'static str),

    #[error("missing required credential or checkpoint: {0}")]
    MissingCredential(&'static str),
}
