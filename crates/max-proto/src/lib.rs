pub mod error;
pub mod frame;
pub mod msgpack_guard;
pub mod opcode;
pub mod payload;

pub use error::ProtoError;
pub use frame::{
    lz4_compress_raw, lz4_decompress_exact, Packet, PacketCmd, PacketHeader, HEADER_LEN,
    LZ4_COMPRESS_THRESHOLD, MAX_DECOMPRESSED_LEN, MAX_PAYLOAD_LEN, PROTOCOL_VERSION,
};
pub use msgpack_guard::{
    extract_opaque_ext, require_binary_field, validate_msgpack_bytes, validate_msgpack_value,
    PreservedExt, BINARY_FIELD_NAMES, MAX_MSGPACK_DEPTH, MAX_MSGPACK_NODES, WAVE_CANDIDATE_LEN,
};
pub use opcode::Opcode;
