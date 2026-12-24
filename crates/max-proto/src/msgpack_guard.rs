//! MessagePack byte-level validation guards (`SEC-07`).
//!
//! Enforces `bin` encoding for confirmed binary fields (rejecting `array<int>`),
//! bounds nesting depth and total container/payload size, and preserves unknown
//! MessagePack extension types (`Ext`) without arbitrary expansion.

use rmpv::Value;

use crate::error::ProtoError;

/// Maximum allowed nesting depth when inspecting dynamic MessagePack values.
pub const MAX_MSGPACK_DEPTH: usize = 32;

/// Maximum allowed total node count when inspecting dynamic MessagePack values.
pub const MAX_MSGPACK_NODES: usize = 8192;

/// Confirmed binary field names that MUST be encoded as MessagePack `bin` rather than `array<int>`.
pub const BINARY_FIELD_NAMES: &[&str] = &[
    "mode",
    "chatCacheFingerprint",
    "chatsCountGroups",
    "wave",
    "previewData",
];

/// Expected length of voice waveform bytes when present as `bin`.
pub const WAVE_CANDIDATE_LEN: usize = 80;

/// Preserved opaque MessagePack extension record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreservedExt {
    pub type_id: i8,
    pub data: Vec<u8>,
}

/// Inspect a dynamic `rmpv::Value` enforcing nesting depth, node count, and `bin` vs `array<int>`
/// rules for known binary fields (`SEC-07`).
pub fn validate_msgpack_value(value: &Value) -> Result<(), ProtoError> {
    let mut nodes = 0usize;
    validate_node(value, 0, &mut nodes, None)
}

/// Inspect raw MessagePack bytes without unbounded expansion.
pub fn validate_msgpack_bytes(bytes: &[u8], max_bytes: usize) -> Result<Value, ProtoError> {
    if bytes.len() > max_bytes {
        return Err(ProtoError::PayloadTooLarge(bytes.len()));
    }
    let value: Value = rmp_serde::from_slice(bytes)?;
    validate_msgpack_value(&value)?;
    Ok(value)
}

/// Require a named field in a MessagePack map to be encoded as `bin` (rejects `array<int>`).
pub fn require_binary_field<'a>(value: &'a Value, field: &str) -> Result<&'a [u8], ProtoError> {
    let map = value.as_map().ok_or_else(|| {
        ProtoError::Lz4Decompress(format!("expected MessagePack map for field `{field}`"))
    })?;
    for (k, v) in map {
        if k.as_str() == Some(field) {
            return match v {
                Value::Binary(bytes) => Ok(bytes.as_slice()),
                other => Err(ProtoError::Lz4Decompress(format!(
                    "field `{field}` must be MessagePack bin, got {}",
                    value_kind(other)
                ))),
            };
        }
    }
    Err(ProtoError::Lz4Decompress(format!(
        "missing binary field `{field}`"
    )))
}

/// Extract an opaque MessagePack `Ext(type_id, data)` without attempting to expand its contents.
pub fn extract_opaque_ext(value: &Value) -> Option<PreservedExt> {
    match value {
        Value::Ext(type_id, data) => Some(PreservedExt {
            type_id: *type_id,
            data: data.clone(),
        }),
        _ => None,
    }
}

fn value_kind(v: &Value) -> &'static str {
    match v {
        Value::Nil => "nil",
        Value::Boolean(_) => "bool",
        Value::Integer(_) => "int",
        Value::F32(_) | Value::F64(_) => "float",
        Value::String(_) => "str",
        Value::Binary(_) => "bin",
        Value::Array(_) => "array",
        Value::Map(_) => "map",
        Value::Ext(_, _) => "ext",
    }
}

fn validate_node(
    value: &Value,
    depth: usize,
    nodes: &mut usize,
    field_name: Option<&str>,
) -> Result<(), ProtoError> {
    if depth > MAX_MSGPACK_DEPTH {
        return Err(ProtoError::Lz4Decompress(format!(
            "MessagePack nesting depth exceeds {MAX_MSGPACK_DEPTH}"
        )));
    }
    *nodes = nodes.saturating_add(1);
    if *nodes > MAX_MSGPACK_NODES {
        return Err(ProtoError::Lz4Decompress(format!(
            "MessagePack node count exceeds {MAX_MSGPACK_NODES}"
        )));
    }

    if let Some(name) = field_name {
        if matches!(
            name,
            "chatCacheFingerprint" | "chatsCountGroups" | "wave" | "previewData"
        ) && matches!(value, Value::Array(items) if items.iter().all(|item| item.is_i64() || item.is_u64()))
            && !matches!(value, Value::Array(items) if items.is_empty())
        {
            return Err(ProtoError::Lz4Decompress(format!(
                "binary field `{name}` must not be encoded as array<int>"
            )));
        }
    }

    match value {
        Value::Array(items) => {
            for item in items {
                validate_node(item, depth + 1, nodes, None)?;
            }
        }
        Value::Map(entries) => {
            for (k, v) in entries {
                validate_node(k, depth + 1, nodes, None)?;
                validate_node(v, depth + 1, nodes, k.as_str())?;
            }
        }
        // Preserve unknown and ExtType(1) extensions opaquely without decoding.
        Value::Ext(_, _) => {}
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binary_fields_accept_bin_and_reject_array_of_ints() {
        let valid = Value::Map(vec![
            (
                Value::from("wave"),
                Value::Binary(vec![0u8; WAVE_CANDIDATE_LEN]),
            ),
            (Value::from("previewData"), Value::Binary(vec![1, 2, 3])),
            (
                Value::from("chatCacheFingerprint"),
                Value::Binary(vec![9u8; 96]),
            ),
            (
                Value::from("exp"),
                Value::Map(vec![(
                    Value::from("chatsCountGroups"),
                    Value::Binary(vec![0x01, 0x02]),
                )]),
            ),
        ]);
        assert!(validate_msgpack_value(&valid).is_ok());
        assert_eq!(require_binary_field(&valid, "wave").unwrap().len(), 80);

        let bad_wave = Value::Map(vec![(
            Value::from("wave"),
            Value::Array(vec![Value::from(1), Value::from(2), Value::from(3)]),
        )]);
        assert!(validate_msgpack_value(&bad_wave).is_err());

        let bad_fp = Value::Map(vec![(
            Value::from("chatCacheFingerprint"),
            Value::Array(vec![Value::from(0)]),
        )]);
        assert!(validate_msgpack_value(&bad_fp).is_err());

        let bad_exp = Value::Map(vec![(
            Value::from("exp"),
            Value::Map(vec![(
                Value::from("chatsCountGroups"),
                Value::Array(vec![Value::from(42)]),
            )]),
        )]);
        assert!(validate_msgpack_value(&bad_exp).is_err());
    }

    #[test]
    fn preserves_ext_and_rejects_excessive_nesting_and_size() {
        let ext = Value::Ext(1, vec![0xDE, 0xAD, 0xBE, 0xEF]);
        assert!(validate_msgpack_value(&ext).is_ok());
        assert_eq!(
            extract_opaque_ext(&ext),
            Some(PreservedExt {
                type_id: 1,
                data: vec![0xDE, 0xAD, 0xBE, 0xEF],
            })
        );

        let unknown_ext = Value::Ext(42, vec![1, 2]);
        assert!(validate_msgpack_value(&unknown_ext).is_ok());
        assert_eq!(extract_opaque_ext(&unknown_ext).unwrap().type_id, 42);

        let mut deep = Value::from(1);
        for _ in 0..=MAX_MSGPACK_DEPTH {
            deep = Value::Array(vec![deep]);
        }
        assert!(validate_msgpack_value(&deep).is_err());

        let raw = rmp_serde::to_vec(&Value::Binary(vec![0u8; 64])).unwrap();
        assert!(validate_msgpack_bytes(&raw, 16).is_err());
        assert!(validate_msgpack_bytes(&raw, 128).is_ok());
    }
}
