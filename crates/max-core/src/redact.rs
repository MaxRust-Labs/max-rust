//! Recursive secret redaction utilities (`SEC-06`).
//!
//! Masks tokens, secrets, passwords, verification codes, QR payloads, phone numbers,
//! `initData`, cookies, and sensitive URL query parameters across strings and dynamic
//! MessagePack values.

use rmpv::Value;

pub const REDACTED: &str = "[REDACTED]";

const SENSITIVE_KEY_FRAGMENTS: &[&str] = &[
    "token",
    "secret",
    "password",
    "passwd",
    "verifycode",
    "verify_code",
    "smscode",
    "sms_code",
    "emailcode",
    "email_code",
    "otp",
    "pin",
    "qr",
    "phone",
    "initdata",
    "init_data",
    "authorization",
    "cookie",
    "set-cookie",
    "signature",
    "hash",
    "trackid",
    "track_id",
    "credential",
    "private_key",
    "privatekey",
    "api_key",
    "apikey",
    "callout",
];

/// Returns `true` if `key` names a sensitive field that should be redacted in logs.
pub fn is_sensitive_key(key: &str) -> bool {
    let lower = key.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return false;
    }
    if lower == "code" {
        return true;
    }
    SENSITIVE_KEY_FRAGMENTS
        .iter()
        .any(|frag| lower.contains(frag))
}

/// Recursively redact sensitive keys inside a dynamic MessagePack `rmpv::Value`.
pub fn redact_msgpack(value: &Value) -> Value {
    match value {
        Value::Map(entries) => Value::Map(
            entries
                .iter()
                .map(|(k, v)| {
                    if let Some(name) = k.as_str() {
                        if is_sensitive_key(name) {
                            return (k.clone(), Value::from(REDACTED));
                        }
                    }
                    (k.clone(), redact_msgpack(v))
                })
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(redact_msgpack).collect()),
        Value::String(s) => match s.as_str() {
            Some(text) => Value::from(redact_str(text)),
            None => value.clone(),
        },
        other => other.clone(),
    }
}

/// Redact sensitive URL query parameters (`token=`, `initData=`, `password=`, etc.)
/// and obvious international phone numbers (`+79991234567`, etc.) from a log string.
pub fn redact_str(input: &str) -> String {
    let query_redacted = redact_query_params(input);
    redact_phone_numbers(&query_redacted)
}

fn redact_query_params(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(eq_idx) = rest.find('=') {
        let prefix = &rest[..eq_idx];
        // Identify parameter name token immediately preceding `=`.
        let name_start = prefix
            .rfind(['?', '&', ';', ' ', '\t', '\n', '\r', '#'])
            .map_or(0, |i| i + 1);
        let key = &prefix[name_start..];
        out.push_str(prefix);
        out.push('=');

        let after_eq = &rest[eq_idx + 1..];
        let val_end = after_eq
            .find(['&', ';', ' ', '\t', '\n', '\r', '#'])
            .unwrap_or(after_eq.len());

        if is_sensitive_key(key) {
            out.push_str(REDACTED);
        } else {
            out.push_str(&after_eq[..val_end]);
        }
        rest = &after_eq[val_end..];
    }
    out.push_str(rest);
    out
}

fn redact_phone_numbers(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'+' {
            let mut j = i + 1;
            let mut digits = 0usize;
            while j < bytes.len() {
                let b = bytes[j];
                if b.is_ascii_digit() {
                    digits += 1;
                    j += 1;
                } else if matches!(b, b'-' | b' ' | b'(' | b')') && digits > 0 && digits < 15 {
                    j += 1;
                } else {
                    break;
                }
            }
            if (10..=15).contains(&digits) {
                out.push_str(REDACTED);
                i = j;
                continue;
            }
        }
        let Some(ch) = input[i..].chars().next() else {
            break;
        };
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_nested_msgpack_and_query_params_and_phones() {
        let canary_token = "tok_canary_987654321";
        let canary_pwd = "pwd_canary_secret";
        let canary_init = "query_id=1&hash=abc123&user=bob";
        let canary_phone = "+79991234567";
        let canary_qr = "qr_track_canary";

        let value = Value::Map(vec![
            (Value::from("token"), Value::from(canary_token)),
            (
                Value::from("nested"),
                Value::Array(vec![Value::Map(vec![
                    (Value::from("password"), Value::from(canary_pwd)),
                    (Value::from("initData"), Value::from(canary_init)),
                    (Value::from("qrUrl"), Value::from(canary_qr)),
                    (Value::from("phone"), Value::from(canary_phone)),
                    (Value::from("code"), Value::from("481516")),
                    (Value::from("chatId"), Value::from(42i64)),
                ])]),
            ),
        ]);

        let redacted = format!("{:?}", redact_msgpack(&value));
        assert!(!redacted.contains(canary_token));
        assert!(!redacted.contains(canary_pwd));
        assert!(!redacted.contains("abc123"));
        assert!(!redacted.contains(canary_phone));
        assert!(!redacted.contains(canary_qr));
        assert!(!redacted.contains("481516"));
        assert!(redacted.contains(REDACTED));
        assert!(redacted.contains("42"));

        let url = format!(
            "https://example.test/cb?token={canary_token}&initData=raw_init&ok=1&phone={canary_phone}"
        );
        let red_url = redact_str(&url);
        assert!(!red_url.contains(canary_token));
        assert!(!red_url.contains("raw_init"));
        assert!(!red_url.contains(canary_phone));
        assert!(red_url.contains("ok=1"));
    }
}
