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
/// Hard cap for Zstd (`cof = -1` / `0xFF`) decompressed payload size (5 MiB, `SEC-01`).
pub const MAX_DECOMPRESSED_LEN: usize = 5 * 1024 * 1024;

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
                let limit = MAX_DECOMPRESSED_LEN.checked_add(1).ok_or_else(|| {
                    ProtoError::ZstdDecompress("decompression limit overflow".into())
                })?;
                let mut cursor = std::io::Cursor::new(wire_payload);
                let mut decoder = ruzstd::StreamingDecoder::new(&mut cursor)
                    .map_err(|e| ProtoError::ZstdDecompress(e.to_string()))?;
                let mut out = Vec::new();
                decoder
                    .by_ref()
                    .take(limit as u64)
                    .read_to_end(&mut out)
                    .map_err(|e| ProtoError::ZstdDecompress(e.to_string()))?;
                if out.len() > MAX_DECOMPRESSED_LEN {
                    return Err(ProtoError::ZstdDecompress(format!(
                        "decompressed payload exceeds {MAX_DECOMPRESSED_LEN} byte limit"
                    )));
                }
                let consumed = decoder.get_ref().position() as usize;
                let remaining = wire_payload.len().saturating_sub(consumed);
                if remaining > 0 {
                    return Err(ProtoError::ZstdDecompress(format!(
                        "unexpected trailing bytes after zstd frame: {remaining} bytes"
                    )));
                }
                if let Some(&fhd) = wire_payload.get(4) {
                    if wire_payload.starts_with(&[0x28, 0xB5, 0x2F, 0xFD]) && (fhd & 0x04) != 0 {
                        if wire_payload.len() < 9 {
                            return Err(ProtoError::ZstdDecompress(
                                "zstd frame truncated before checksum".into(),
                            ));
                        }
                        let tail = &wire_payload[wire_payload.len() - 4..];
                        let expected = u32::from_le_bytes([tail[0], tail[1], tail[2], tail[3]]);
                        let actual = (xxh64_seed0(&out) & 0xFFFF_FFFF) as u32;
                        if actual != expected {
                            return Err(ProtoError::ZstdDecompress(format!(
                                "zstd content checksum mismatch: expected {expected:#010x}, got {actual:#010x}"
                            )));
                        }
                    }
                }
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

/// Compress raw bytes using the wire LZ4 block codec (`CALLX-03`).
pub fn lz4_compress_raw(input: &[u8]) -> Vec<u8> {
    lz4_flex::block::compress(input)
}

/// Decompress raw LZ4 block bytes into an exact expected size (`CALLX-03`).
pub fn lz4_decompress_exact(input: &[u8], expected_len: usize) -> Result<Vec<u8>, ProtoError> {
    lz4_flex::block::decompress(input, expected_len)
        .map_err(|e| ProtoError::Lz4Decompress(e.to_string()))
}

/// Compute XXH64 with seed 0 (used by Zstd RFC 8878 content checksum verification, `SEC-01`).
fn xxh64_seed0(input: &[u8]) -> u64 {
    const P1: u64 = 0x9E37_79B1_85EB_CA87;
    const P2: u64 = 0xC2B2_AE3D_27D4_EB4F;
    const P3: u64 = 0x1656_67B1_9E37_79F9;
    const P4: u64 = 0x85EB_CA77_C2B2_AE63;
    const P5: u64 = 0x27D4_EB2F_1656_67C5;

    let round = |acc: u64, lane: u64| -> u64 {
        acc.wrapping_add(lane.wrapping_mul(P2))
            .rotate_left(31)
            .wrapping_mul(P1)
    };
    let merge = |acc: u64, val: u64| -> u64 {
        let val = round(0, val);
        (acc ^ val).wrapping_mul(P1).wrapping_add(P4)
    };
    let read_u64 = |slice: &[u8]| -> u64 {
        u64::from_le_bytes([
            slice[0], slice[1], slice[2], slice[3], slice[4], slice[5], slice[6], slice[7],
        ])
    };
    let read_u32 =
        |slice: &[u8]| -> u32 { u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]) };

    let mut idx = 0usize;
    let mut h: u64;
    if input.len() >= 32 {
        let mut v1 = P1.wrapping_add(P2);
        let mut v2 = P2;
        let mut v3 = 0u64;
        let mut v4 = 0u64.wrapping_sub(P1);
        while idx + 32 <= input.len() {
            v1 = round(v1, read_u64(&input[idx..idx + 8]));
            v2 = round(v2, read_u64(&input[idx + 8..idx + 16]));
            v3 = round(v3, read_u64(&input[idx + 16..idx + 24]));
            v4 = round(v4, read_u64(&input[idx + 24..idx + 32]));
            idx += 32;
        }
        h = v1
            .rotate_left(1)
            .wrapping_add(v2.rotate_left(7))
            .wrapping_add(v3.rotate_left(12))
            .wrapping_add(v4.rotate_left(18));
        h = merge(h, v1);
        h = merge(h, v2);
        h = merge(h, v3);
        h = merge(h, v4);
    } else {
        h = P5;
    }
    h = h.wrapping_add(input.len() as u64);

    while idx + 8 <= input.len() {
        let k1 = round(0, read_u64(&input[idx..idx + 8]));
        h ^= k1;
        h = h.rotate_left(27).wrapping_mul(P1).wrapping_add(P4);
        idx += 8;
    }
    if idx + 4 <= input.len() {
        h ^= (read_u32(&input[idx..idx + 4]) as u64).wrapping_mul(P1);
        h = h.rotate_left(23).wrapping_mul(P2).wrapping_add(P3);
        idx += 4;
    }
    while idx < input.len() {
        h ^= (input[idx] as u64).wrapping_mul(P5);
        h = h.rotate_left(11).wrapping_mul(P1);
        idx += 1;
    }
    h ^= h >> 33;
    h = h.wrapping_mul(P2);
    h ^= h >> 29;
    h = h.wrapping_mul(P3);
    h ^= h >> 32;
    h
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

    /// Build a single-block raw (uncompressed) Zstd frame with optional content checksum.
    fn make_raw_zstd_frame(payload: &[u8], with_checksum: bool) -> Vec<u8> {
        let mut frame = vec![0x28, 0xB5, 0x2F, 0xFD];
        // FHD: single_segment_flag=1 (0x20), FCS_field_size=2 (4 bytes -> 0x80), checksum (0x04)
        let fhd = 0x20 | 0x80 | if with_checksum { 0x04 } else { 0x00 };
        frame.push(fhd);
        frame.extend_from_slice(&(payload.len() as u32).to_le_bytes());

        let mut offset = 0usize;
        while offset < payload.len() || payload.is_empty() {
            let chunk_len = (payload.len() - offset).min(0x1FFFF);
            let is_last = offset + chunk_len == payload.len();
            let bh = ((chunk_len as u32) << 3) | if is_last { 1 } else { 0 };
            frame.push((bh & 0xFF) as u8);
            frame.push(((bh >> 8) & 0xFF) as u8);
            frame.push(((bh >> 16) & 0xFF) as u8);
            frame.extend_from_slice(&payload[offset..offset + chunk_len]);
            offset += chunk_len;
            if payload.is_empty() {
                break;
            }
        }
        if with_checksum {
            // Invalid checksum placeholder used for corruption tests when overridden.
            frame.extend_from_slice(&0u32.to_le_bytes());
        }
        frame
    }

    #[test]
    fn zstd_enforces_5mib_cap_truncation_trailing_and_checksum() {
        // 1. Valid frame without checksum flag decodes cleanly.
        let ok_frame = make_raw_zstd_frame(b"hello no checksum", false);
        let hdr = PacketHeader {
            ver: 10,
            cmd: PacketCmd::ResponseOk,
            seq: 1,
            opcode: Opcode::SessionInit.as_u16(),
            cof: -1,
            payload_len: ok_frame.len() as u32,
        };
        assert_eq!(
            Packet::decode_body(hdr, &ok_frame).unwrap().payload,
            b"hello no checksum"
        );

        // 2. Trailing garbage bytes rejected.
        let mut with_tail = ok_frame.clone();
        with_tail.push(0xAA);
        let tail_hdr = PacketHeader {
            payload_len: with_tail.len() as u32,
            ..hdr
        };
        assert!(matches!(
            Packet::decode_body(tail_hdr, &with_tail),
            Err(ProtoError::ZstdDecompress(_))
        ));

        // 3. Truncated frame rejected.
        let trunc = &ok_frame[..ok_frame.len() - 3];
        let trunc_hdr = PacketHeader {
            payload_len: trunc.len() as u32,
            ..hdr
        };
        assert!(matches!(
            Packet::decode_body(trunc_hdr, trunc),
            Err(ProtoError::ZstdDecompress(_))
        ));

        // 4. Bad checksum at end of stream rejected when checksum flag is set.
        let bad_csum = make_raw_zstd_frame(b"checksum test", true);
        let csum_hdr = PacketHeader {
            payload_len: bad_csum.len() as u32,
            ..hdr
        };
        assert!(matches!(
            Packet::decode_body(csum_hdr, &bad_csum),
            Err(ProtoError::ZstdDecompress(_))
        ));

        // 4b. Valid checksum passes cleanly.
        let mut good_csum = bad_csum.clone();
        let good_len = good_csum.len();
        let sum = (xxh64_seed0(b"checksum test") & 0xFFFF_FFFF) as u32;
        good_csum[good_len - 4..].copy_from_slice(&sum.to_le_bytes());
        assert_eq!(
            Packet::decode_body(csum_hdr, &good_csum).unwrap().payload,
            b"checksum test"
        );

        // 5. Exactly 5 MiB succeeds.
        let exact = vec![0x42u8; MAX_DECOMPRESSED_LEN];
        let exact_frame = make_raw_zstd_frame(&exact, false);
        let exact_hdr = PacketHeader {
            payload_len: exact_frame.len() as u32,
            ..hdr
        };
        let decoded = Packet::decode_body(exact_hdr, &exact_frame).unwrap();
        assert_eq!(decoded.payload.len(), MAX_DECOMPRESSED_LEN);

        // 6. 5 MiB + 1 byte (bomb) rejected without unbounded growth.
        let over = vec![0x42u8; MAX_DECOMPRESSED_LEN + 1];
        let over_frame = make_raw_zstd_frame(&over, false);
        let over_hdr = PacketHeader {
            payload_len: over_frame.len() as u32,
            ..hdr
        };
        assert!(matches!(
            Packet::decode_body(over_hdr, &over_frame),
            Err(ProtoError::ZstdDecompress(_))
        ));
    }

    #[test]
    fn lz4_threshold_and_cof_boundaries_never_emit_zstd_flag() {
        // 31 bytes -> raw (cof = 0)
        let p31 = Packet::new(PacketCmd::RequestOrNotif, 1, Opcode::Ping, vec![b'a'; 31]);
        let h31 = PacketHeader::decode(&p31.encode().unwrap()).unwrap();
        assert_eq!(h31.cof, 0);

        // 32 and 33 bytes -> compressed with positive cof in 1..=127
        for len in [32usize, 33usize] {
            let p = Packet::new(PacketCmd::RequestOrNotif, 1, Opcode::Ping, vec![b'a'; len]);
            let h = PacketHeader::decode(&p.encode().unwrap()).unwrap();
            assert!((1..=i8::MAX).contains(&h.cof));
            assert_ne!(h.cof, -1);
            assert_eq!(
                Packet::decode(&p.encode().unwrap()).unwrap().payload.len(),
                len
            );
        }

        // Highly compressible payload pushing cof > 127 -> falls back to uncompressed (cof = 0),
        // never emits 0xFF (-1 / Zstd).
        let huge_zeros = vec![0u8; 64 * 1024];
        let p_huge = Packet::new(
            PacketCmd::RequestOrNotif,
            2,
            Opcode::Ping,
            huge_zeros.clone(),
        );
        let wire_huge = p_huge.encode().unwrap();
        let h_huge = PacketHeader::decode(&wire_huge).unwrap();
        assert_eq!(h_huge.cof, 0);
        assert_ne!(h_huge.cof as u8, 0xFF);
        assert_eq!(Packet::decode(&wire_huge).unwrap().payload, huge_zeros);

        // Unsupported negative cof values (-2, -128) rejected cleanly.
        for bad_cof in [-2i8, -128i8] {
            let hdr = PacketHeader {
                ver: 10,
                cmd: PacketCmd::ResponseOk,
                seq: 9,
                opcode: Opcode::Ping.as_u16(),
                cof: bad_cof,
                payload_len: 1,
            };
            assert!(matches!(
                Packet::decode_body(hdr, &[0x80]),
                Err(ProtoError::UnsupportedCompression(c)) if c == bad_cof
            ));
        }
    }
}
