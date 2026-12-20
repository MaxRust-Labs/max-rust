use std::io::Read;

use serde::{de::DeserializeOwned, Serialize};

use crate::error::ProtoError;
use crate::opcode::Opcode;

pub const PROTOCOL_VERSION: u8 = 10;
pub const MIN_PROTOCOL_VERSION: u8 = 5;
pub const MAX_PROTOCOL_VERSION: u8 = 10;
pub const HEADER_LEN: usize = 10;
pub const MAX_PAYLOAD_LEN: usize = 0x00FF_FFFF;
pub const LZ4_COMPRESS_THRESHOLD: usize = 32;

/// Packet command direction/status byte (`mme.b` in APK).
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PacketCmd {
    /// `0` — client request or server-initiated notification (`NOTIF_*`).
    RequestOrNotif,
    /// `1` — successful response to request, or client ack to server notification.
    ResponseOk,
    /// `2` — resource/command not found (`CmdType.notFound` in Komet / MAX).
    NotFound,
    /// `3` — error response (`TamError`).
    ResponseErr,
    /// Any other command byte.
    Unknown(u8),
}

impl From<u8> for PacketCmd {
    fn from(value: u8) -> Self {
        match value {
            0 => Self::RequestOrNotif,
            1 => Self::ResponseOk,
            2 => Self::NotFound,
            3 => Self::ResponseErr,
            other => Self::Unknown(other),
        }
    }
}

impl From<PacketCmd> for u8 {
    fn from(value: PacketCmd) -> Self {
        match value {
            PacketCmd::RequestOrNotif => 0,
            PacketCmd::ResponseOk => 1,
            PacketCmd::NotFound => 2,
            PacketCmd::ResponseErr => 3,
            PacketCmd::Unknown(other) => other,
        }
    }
}

/// Decoded 10-byte wire header (`mme.java`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PacketHeader {
    pub ver: u8,
    pub cmd: PacketCmd,
    pub seq: u16,
    pub opcode: u16,
    /// Compression factor/flag: `0` = raw, `1..=127` = LZ4 factor, `-1` (`0xFF`) = Zstd.
    pub cof: i8,
    /// Wire length of the payload bytes immediately following the header (24-bit unsigned).
    pub payload_len: u32,
}

impl PacketHeader {
    pub fn decode(buf: &[u8]) -> Result<Self, ProtoError> {
        if buf.len() < HEADER_LEN {
            return Err(ProtoError::HeaderTooShort(buf.len()));
        }
        let ver = buf[0];
        if !(MIN_PROTOCOL_VERSION..=MAX_PROTOCOL_VERSION).contains(&ver) {
            return Err(ProtoError::UnsupportedVersion(ver));
        }
        let cmd = PacketCmd::from(buf[1]);
        let seq = u16::from_be_bytes([buf[2], buf[3]]);
        let opcode = u16::from_be_bytes([buf[4], buf[5]]);
        let len_word = u32::from_be_bytes([buf[6], buf[7], buf[8], buf[9]]);
        let cof = (len_word >> 24) as u8 as i8;
        let payload_len = len_word & (MAX_PAYLOAD_LEN as u32);
        Ok(Self {
            ver,
            cmd,
            seq,
            opcode,
            cof,
            payload_len,
        })
    }

    pub fn encode(&self) -> Result<[u8; HEADER_LEN], ProtoError> {
        if self.payload_len as usize > MAX_PAYLOAD_LEN {
            return Err(ProtoError::PayloadTooLarge(self.payload_len as usize));
        }
        let mut out = [0u8; HEADER_LEN];
        out[0] = self.ver;
        out[1] = u8::from(self.cmd);
        out[2..4].copy_from_slice(&self.seq.to_be_bytes());
        out[4..6].copy_from_slice(&self.opcode.to_be_bytes());
        let len_word =
            (((self.cof as u8) as u32) << 24) | (self.payload_len & (MAX_PAYLOAD_LEN as u32));
        out[6..10].copy_from_slice(&len_word.to_be_bytes());
        Ok(out)
    }

    pub fn opcode_enum(&self) -> Opcode {
        Opcode::from(self.opcode)
    }
}

/// Complete decoded MAX packet with uncompressed MessagePack payload bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Packet {
    pub ver: u8,
    pub cmd: PacketCmd,
    pub seq: u16,
    pub opcode: u16,
    pub payload: Vec<u8>,
}

impl Packet {
    pub fn new(cmd: PacketCmd, seq: u16, opcode: Opcode, payload: Vec<u8>) -> Self {
        Self {
            ver: PROTOCOL_VERSION,
            cmd,
            seq,
            opcode: opcode.as_u16(),
            payload,
        }
    }

    pub fn empty(cmd: PacketCmd, seq: u16, opcode: Opcode) -> Self {
        Self::new(cmd, seq, opcode, Vec::new())
    }

    /// Serialize `body` as a named-field MessagePack map (matching APK `hbo.h0`).
    pub fn from_msgpack<T: Serialize>(
        cmd: PacketCmd,
        seq: u16,
        opcode: Opcode,
        body: &T,
    ) -> Result<Self, ProtoError> {
        let payload = rmp_serde::to_vec_named(body)?;
        Ok(Self::new(cmd, seq, opcode, payload))
    }

    /// Deserialize the MessagePack payload into a typed struct.
    pub fn decode_msgpack<T: DeserializeOwned>(&self) -> Result<T, ProtoError> {
        if self.payload.is_empty() {
            // Empty MessagePack map (0x80) for commands whose response is empty/optional
            return Ok(rmp_serde::from_slice(&[0x80])?);
        }
        Ok(rmp_serde::from_slice(&self.payload)?)
    }

    /// Decode payload into a dynamic `rmpv::Value` for inspection or unmodeled opcodes.
    pub fn decode_value(&self) -> Result<rmpv::Value, ProtoError> {
        if self.payload.is_empty() {
            return Ok(rmpv::Value::Map(Vec::new()));
        }
        Ok(rmp_serde::from_slice(&self.payload)?)
    }

    pub fn opcode_enum(&self) -> Opcode {
        Opcode::from(self.opcode)
    }

    /// Encode without compression (`mme.b`).
    pub fn encode_uncompressed(&self) -> Result<Vec<u8>, ProtoError> {
        if self.payload.len() > MAX_PAYLOAD_LEN {
            return Err(ProtoError::PayloadTooLarge(self.payload.len()));
        }
        let header = PacketHeader {
            ver: self.ver,
            cmd: self.cmd,
            seq: self.seq,
            opcode: self.opcode,
            cof: 0,
            payload_len: self.payload.len() as u32,
        };
        let mut out = Vec::with_capacity(HEADER_LEN + self.payload.len());
        out.extend_from_slice(&header.encode()?);
        out.extend_from_slice(&self.payload);
        Ok(out)
    }

    /// Encode using APK rules (`mme.c`): raw if `< 32` bytes, otherwise LZ4 raw block
    /// with `cof = (uncompressed_len / compressed_len) + 1`.
    pub fn encode(&self) -> Result<Vec<u8>, ProtoError> {
        let uncompressed_len = self.payload.len();
        if uncompressed_len < LZ4_COMPRESS_THRESHOLD {
            return self.encode_uncompressed();
        }
        let compressed = lz4_flex::block::compress(&self.payload);
        if compressed.is_empty() || compressed.len() > MAX_PAYLOAD_LEN {
            return self.encode_uncompressed();
        }
        let cof_usize = (uncompressed_len / compressed.len()) + 1;
        if cof_usize > i8::MAX as usize {
            // Guard against overflowing signed `cof` into negative values (e.g. -1 = Zstd).
            return self.encode_uncompressed();
        }
        let header = PacketHeader {
            ver: self.ver,
            cmd: self.cmd,
            seq: self.seq,
            opcode: self.opcode,
            cof: cof_usize as i8,
            payload_len: compressed.len() as u32,
        };
        let mut out = Vec::with_capacity(HEADER_LEN + compressed.len());
        out.extend_from_slice(&header.encode()?);
        out.extend_from_slice(&compressed);
        Ok(out)
    }

    /// Decode and decompress wire payload according to `header.cof` (`x0.java:699-768`).
    pub fn decode_body(header: PacketHeader, wire_payload: &[u8]) -> Result<Self, ProtoError> {
        if wire_payload.len() != header.payload_len as usize {
            return Err(ProtoError::PayloadLengthMismatch {
                expected: header.payload_len as usize,
                actual: wire_payload.len(),
            });
        }

        let payload = match header.cof {
            0 => wire_payload.to_vec(),
            cof if cof > 0 => {
                let max_uncompressed = (header.payload_len as usize)
                    .checked_mul(cof as usize)
                    .ok_or_else(|| ProtoError::Lz4Decompress("buffer size overflow".into()))?;
                lz4_flex::block::decompress(wire_payload, max_uncompressed)
                    .map_err(|e| ProtoError::Lz4Decompress(e.to_string()))?
            }
            -1 => {
                let mut decoder = ruzstd::StreamingDecoder::new(wire_payload)
                    .map_err(|e| ProtoError::ZstdDecompress(e.to_string()))?;
                let mut out = Vec::new();
                decoder
                    .read_to_end(&mut out)
                    .map_err(|e| ProtoError::ZstdDecompress(e.to_string()))?;
                out
            }
            other => return Err(ProtoError::UnsupportedCompression(other)),
        };

        Ok(Self {
            ver: header.ver,
            cmd: header.cmd,
            seq: header.seq,
            opcode: header.opcode,
            payload,
        })
    }

    /// Convenience helper for decoding a complete single-packet slice.
    pub fn decode(buf: &[u8]) -> Result<Self, ProtoError> {
        let header = PacketHeader::decode(buf)?;
        let end = HEADER_LEN + header.payload_len as usize;
        if buf.len() < end {
            return Err(ProtoError::PayloadLengthMismatch {
                expected: header.payload_len as usize,
                actual: buf.len() - HEADER_LEN,
            });
        }
        Self::decode_body(header, &buf[HEADER_LEN..end])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_small_uncompressed_packet() {
        let pkt = Packet::new(PacketCmd::RequestOrNotif, 7, Opcode::Ping, vec![0x80]);
        let wire = pkt.encode().unwrap();
        assert_eq!(wire.len(), 11);
        assert_eq!(wire[0], 10);
        assert_eq!(wire[1], 0);
        assert_eq!(&wire[2..4], &7u16.to_be_bytes());
        assert_eq!(&wire[4..6], &1u16.to_be_bytes());
        assert_eq!(wire[6], 0); // cof = 0 (< 32 bytes)

        let decoded = Packet::decode(&wire).unwrap();
        assert_eq!(decoded, pkt);
    }

    #[test]
    fn roundtrip_large_lz4_packet() {
        let body =
            b"hello max protocol repeating payload hello max protocol repeating payload".to_vec();
        let pkt = Packet::new(
            PacketCmd::RequestOrNotif,
            42,
            Opcode::SessionInit,
            body.clone(),
        );
        let wire = pkt.encode().unwrap();
        let header = PacketHeader::decode(&wire).unwrap();
        assert!(
            header.cof > 0,
            "expected LZ4 compression for >=32 byte payload"
        );
        let expected_cof = ((body.len() / (header.payload_len as usize)) + 1) as i8;
        assert_eq!(header.cof, expected_cof);

        let decoded = Packet::decode(&wire).unwrap();
        assert_eq!(decoded, pkt);
    }

    #[test]
    fn rejects_invalid_protocol_version() {
        let mut wire = [0u8; 10];
        wire[0] = 4; // below min 5
        assert!(matches!(
            PacketHeader::decode(&wire),
            Err(ProtoError::UnsupportedVersion(4))
        ));
        wire[0] = 11; // above max 10
        assert!(matches!(
            PacketHeader::decode(&wire),
            Err(ProtoError::UnsupportedVersion(11))
        ));
    }

    #[test]
    fn decodes_zstd_incoming_packet() {
        // Minimal valid zstd frame containing raw uncompressed block "hello zstd"
        // Magic: 28 B5 2F FD
        // FHD: 0x20 (single_segment_flag=1, 1-byte FCS)
        // FCS: 0x0A (10 bytes)
        // Block header (3 bytes LE): last=1, type=0 (raw), size=10 -> (10 << 3) | 1 = 81 = 0x51 0x00 0x00
        let zstd_frame: Vec<u8> = vec![
            0x28, 0xB5, 0x2F, 0xFD, 0x20, 0x0A, 0x51, 0x00, 0x00, b'h', b'e', b'l', b'l', b'o',
            b' ', b'z', b's', b't', b'd',
        ];
        let header = PacketHeader {
            ver: 10,
            cmd: PacketCmd::ResponseOk,
            seq: 3,
            opcode: Opcode::SessionInit.as_u16(),
            cof: -1,
            payload_len: zstd_frame.len() as u32,
        };
        let mut wire = header.encode().unwrap().to_vec();
        wire.extend_from_slice(&zstd_frame);

        let decoded = Packet::decode(&wire).unwrap();
        assert_eq!(decoded.payload, b"hello zstd");
    }

    #[test]
    fn packet_cmd_not_found_roundtrips() {
        let pkt = Packet::empty(PacketCmd::NotFound, 12, Opcode::MsgReaction);
        let wire = pkt.encode().unwrap();
        assert_eq!(wire[1], 2);
        let decoded = Packet::decode(&wire).unwrap();
        assert_eq!(decoded.cmd, PacketCmd::NotFound);
        assert_eq!(decoded.seq, 12);
        assert_eq!(decoded.opcode_enum(), Opcode::MsgReaction);
    }
}
