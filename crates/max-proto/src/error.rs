use thiserror::Error;

#[derive(Debug, Error)]
pub enum ProtoError {
    #[error("header too short: expected 10 bytes, got {0}")]
    HeaderTooShort(usize),

    #[error("unsupported protocol version: {0} (expected 5..=10)")]
    UnsupportedVersion(u8),

    #[error("payload length {0} exceeds 24-bit limit (16777215)")]
    PayloadTooLarge(usize),

    #[error("wire payload length mismatch: header declares {expected}, got {actual}")]
    PayloadLengthMismatch { expected: usize, actual: usize },

    #[error("unsupported compression flag: {0}")]
    UnsupportedCompression(i8),

    #[error("LZ4 decompression failed: {0}")]
    Lz4Decompress(String),

    #[error("Zstd decompression failed: {0}")]
    ZstdDecompress(String),

    #[error("MessagePack encode error: {0}")]
    MsgPackEncode(#[from] rmp_serde::encode::Error),

    #[error("MessagePack decode error: {0}")]
    MsgPackDecode(#[from] rmp_serde::decode::Error),
}
