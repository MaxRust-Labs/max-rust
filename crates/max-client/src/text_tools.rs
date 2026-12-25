//! Bidirectional Markdown/HTML entity parsers (UTF-16 offsets), MAX `MSG_SEND`/`MSG_EDIT`
//! attach-key helpers, `Mention`/safe `vCard` parsers, pre-flight validators, and `EventKind`
//! subscription bitmask (`0.48.0`: `TEXT-01..TEXT-05`).

use serde::{Deserialize, Serialize};

use crate::error::ClientError;

// ---------------------------------------------------------------------------
// TEXT-01 · Formatted entities with UTF-16 offsets + Markdown / HTML parsers
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EntityKind {
    Strong,
    Emphasized,
    Underline,
    Strikethrough,
    Monospaced,
    Heading,
    Quote,
    Link,
    UserMention,
    Highlighted,
    Animoji,
}

impl EntityKind {
    pub const fn wire_name(self) -> &'static str {
        match self {
            Self::Strong => "STRONG",
            Self::Emphasized => "EMPHASIZED",
            Self::Underline => "UNDERLINE",
            Self::Strikethrough => "STRIKETHROUGH",
            Self::Monospaced => "MONOSPACED",
            Self::Heading => "HEADING",
            Self::Quote => "QUOTE",
            Self::Link => "LINK",
            Self::UserMention => "USER_MENTION",
            Self::Highlighted => "HIGHLIGHTED",
            Self::Animoji => "ANIMOJI",
        }
    }
}

/// Text formatting span measured in UTF-16 code units (matching MAX/Android `MessageElement`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormattedEntity {
    pub kind: EntityKind,
    pub from_utf16: usize,
    pub len_utf16: usize,
    pub target: Option<String>,
}

/// Output of parsing Markdown or HTML markup into plain text + UTF-16 entity spans.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ParsedFormattedText {
    pub text: String,
    pub entities: Vec<FormattedEntity>,
}

fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

/// Parse a safe subset of Markdown (`**strong**`, `*em*`, `~~strike~~`, `` `code` ``, `[label](url)`)
/// into plain text with exact UTF-16 entity offsets (handles Cyrillic and emoji surrogate pairs).
pub fn parse_markdown(input: &str) -> ParsedFormattedText {
    let mut text = String::new();
    let mut entities = Vec::new();
    let mut i = 0usize;
    let bytes = input.as_bytes();

    while i < input.len() {
        let rest = &input[i..];
        if let Some(after) = rest.strip_prefix("**") {
            if let Some(end) = after.find("**") {
                let inner = &after[..end];
                if !inner.is_empty() {
                    let start = utf16_len(&text);
                    text.push_str(inner);
                    entities.push(FormattedEntity {
                        kind: EntityKind::Strong,
                        from_utf16: start,
                        len_utf16: utf16_len(inner),
                        target: None,
                    });
                    i += 2 + end + 2;
                    continue;
                }
            }
        } else if let Some(after) = rest.strip_prefix("~~") {
            if let Some(end) = after.find("~~") {
                let inner = &after[..end];
                if !inner.is_empty() {
                    let start = utf16_len(&text);
                    text.push_str(inner);
                    entities.push(FormattedEntity {
                        kind: EntityKind::Strikethrough,
                        from_utf16: start,
                        len_utf16: utf16_len(inner),
                        target: None,
                    });
                    i += 2 + end + 2;
                    continue;
                }
            }
        } else if let Some(after) = rest.strip_prefix('`') {
            if let Some(end) = after.find('`') {
                let inner = &after[..end];
                if !inner.is_empty() {
                    let start = utf16_len(&text);
                    text.push_str(inner);
                    entities.push(FormattedEntity {
                        kind: EntityKind::Monospaced,
                        from_utf16: start,
                        len_utf16: utf16_len(inner),
                        target: None,
                    });
                    i += 1 + end + 1;
                    continue;
                }
            }
        } else if let Some(after) = rest.strip_prefix('*') {
            if let Some(end) = after.find('*') {
                let inner = &after[..end];
                if !inner.is_empty() {
                    let start = utf16_len(&text);
                    text.push_str(inner);
                    entities.push(FormattedEntity {
                        kind: EntityKind::Emphasized,
                        from_utf16: start,
                        len_utf16: utf16_len(inner),
                        target: None,
                    });
                    i += 1 + end + 1;
                    continue;
                }
            }
        } else if bytes.get(i) == Some(&b'[') {
            if let Some(close_br) = rest.find("](") {
                let label = &rest[1..close_br];
                let url_rest = &rest[close_br + 2..];
                if let Some(close_p) = url_rest.find(')') {
                    let url = &url_rest[..close_p];
                    if !label.is_empty() && !url.is_empty() {
                        let start = utf16_len(&text);
                        text.push_str(label);
                        entities.push(FormattedEntity {
                            kind: EntityKind::Link,
                            from_utf16: start,
                            len_utf16: utf16_len(label),
                            target: Some(url.to_owned()),
                        });
                        i += close_br + 2 + close_p + 1;
                        continue;
                    }
                }
            }
        }

        if let Some(ch) = rest.chars().next() {
            text.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    ParsedFormattedText { text, entities }
}

/// Parse a safe subset of HTML (`<b>`, `<i>`, `<u>`, `<s>`, `<code>`, `<blockquote>`, `<a href="...">`).
pub fn parse_html(input: &str) -> ParsedFormattedText {
    let mut text = String::new();
    let mut entities = Vec::new();
    let mut stack: Vec<(EntityKind, usize, Option<String>)> = Vec::new();
    let mut i = 0usize;

    while i < input.len() {
        let rest = &input[i..];
        if let Some(after_lt) = rest.strip_prefix('<') {
            if let Some(gt) = after_lt.find('>') {
                let tag = after_lt[..gt].trim();
                let lower = tag.to_ascii_lowercase();
                if lower.starts_with('/') {
                    let close_kind = match lower.trim_start_matches('/').trim() {
                        "b" | "strong" => Some(EntityKind::Strong),
                        "i" | "em" => Some(EntityKind::Emphasized),
                        "u" => Some(EntityKind::Underline),
                        "s" | "del" => Some(EntityKind::Strikethrough),
                        "code" => Some(EntityKind::Monospaced),
                        "blockquote" => Some(EntityKind::Quote),
                        "a" => Some(EntityKind::Link),
                        _ => None,
                    };
                    if let Some(k) = close_kind {
                        if let Some(pos) = stack.iter().rposition(|(ek, _, _)| *ek == k) {
                            let (_, start, target) = stack.remove(pos);
                            let len = utf16_len(&text).saturating_sub(start);
                            if len > 0 {
                                entities.push(FormattedEntity {
                                    kind: k,
                                    from_utf16: start,
                                    len_utf16: len,
                                    target,
                                });
                            }
                        }
                    }
                    i += gt + 2;
                    continue;
                }
                let open = match lower.as_str() {
                    "b" | "strong" => Some((EntityKind::Strong, None)),
                    "i" | "em" => Some((EntityKind::Emphasized, None)),
                    "u" => Some((EntityKind::Underline, None)),
                    "s" | "del" => Some((EntityKind::Strikethrough, None)),
                    "code" => Some((EntityKind::Monospaced, None)),
                    "blockquote" => Some((EntityKind::Quote, None)),
                    _ if lower.starts_with("a ") => {
                        let href = extract_href(tag);
                        Some((EntityKind::Link, href))
                    }
                    _ => None,
                };
                if let Some((kind, target)) = open {
                    stack.push((kind, utf16_len(&text), target));
                    i += gt + 2;
                    continue;
                }
            }
        }
        if let Some(ch) = rest.chars().next() {
            text.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    ParsedFormattedText { text, entities }
}

fn extract_href(tag: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let idx = lower.find("href=")?;
    let val = tag[idx + 5..].trim_start();
    if let Some(q) = val.chars().next().filter(|&c| c == '"' || c == '\'') {
        let rest = &val[1..];
        let end = rest.find(q)?;
        Some(rest[..end].to_owned())
    } else {
        Some(val.split_whitespace().next()?.to_owned())
    }
}

/// Escape plain text for HTML output.
pub fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

// ---------------------------------------------------------------------------
// TEXT-02 · MAX wire field distinction (`MSG_SEND` attaches vs `MSG_EDIT` attachments)
// ---------------------------------------------------------------------------

/// MAX wire quirk: `MSG_SEND (64)` serializes attachments under `message.attaches`,
/// whereas `MSG_EDIT (67)` uses `attachments` (`TEXT-02`).
pub const MSG_SEND_ATTACHES_FIELD: &str = "attaches";
pub const MSG_EDIT_ATTACHMENTS_FIELD: &str = "attachments";

// ---------------------------------------------------------------------------
// TEXT-03 · Mentions & safe vCard parser
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ParsedVCard {
    pub full_name: Option<String>,
    pub phones: Vec<String>,
    pub emails: Vec<String>,
    pub org: Option<String>,
}

/// Safely parse a basic vCard payload (`FN`, `TEL`, `EMAIL`, `ORG`) with bounded line count.
pub fn parse_vcard(vcf: &str) -> Result<ParsedVCard, ClientError> {
    const MAX_LINES: usize = 256;
    let mut out = ParsedVCard::default();
    let mut saw_begin = false;
    let mut saw_end = false;

    for (idx, raw_line) in vcf.lines().enumerate() {
        if idx >= MAX_LINES {
            return Err(ClientError::InvalidArgument(
                "vCard exceeds safety line limit".to_owned(),
            ));
        }
        let line = raw_line.trim();
        if line.eq_ignore_ascii_case("BEGIN:VCARD") {
            saw_begin = true;
            continue;
        }
        if line.eq_ignore_ascii_case("END:VCARD") {
            saw_end = true;
            break;
        }
        if let Some((key, val)) = line.split_once(':') {
            let base_key = key.split(';').next().unwrap_or("").to_ascii_uppercase();
            let v = val.trim();
            if v.is_empty() {
                continue;
            }
            match base_key.as_str() {
                "FN" => out.full_name = Some(v.to_owned()),
                "TEL" => out.phones.push(v.to_owned()),
                "EMAIL" => out.emails.push(v.to_owned()),
                "ORG" => out.org = Some(v.to_owned()),
                _ => {}
            }
        }
    }
    if !saw_begin || !saw_end {
        return Err(ClientError::InvalidArgument(
            "invalid vCard: missing BEGIN/END markers".to_owned(),
        ));
    }
    Ok(out)
}

/// Format an `@username` mention safely.
pub fn format_mention(username: &str) -> String {
    let trimmed = username.trim().trim_start_matches('@');
    format!("@{trimmed}")
}

// ---------------------------------------------------------------------------
// TEXT-04 · Pre-flight request validator (limits checked before network RPC)
// ---------------------------------------------------------------------------

pub const MAX_MESSAGE_TEXT_CHARS: usize = 4_000;
pub const MAX_TITLE_CHARS: usize = 256;
pub const MAX_BOT_COMMANDS: usize = 32;
pub const MAX_START_PAYLOAD_CHARS: usize = 128;
pub const MAX_ALBUM_ITEMS: usize = 10;

pub fn validate_message_text(text: &str) -> Result<(), ClientError> {
    if text.chars().count() > MAX_MESSAGE_TEXT_CHARS {
        return Err(ClientError::InvalidArgument(format!(
            "message text exceeds {MAX_MESSAGE_TEXT_CHARS} chars"
        )));
    }
    Ok(())
}

pub fn validate_chat_title(title: &str) -> Result<(), ClientError> {
    let trimmed = title.trim();
    if trimmed.is_empty() || trimmed.chars().count() > MAX_TITLE_CHARS {
        return Err(ClientError::InvalidArgument(format!(
            "chat title must be 1..={MAX_TITLE_CHARS} chars"
        )));
    }
    Ok(())
}

pub fn validate_bot_commands_count(count: usize) -> Result<(), ClientError> {
    if count > MAX_BOT_COMMANDS {
        return Err(ClientError::InvalidArgument(format!(
            "bot commands count {count} exceeds limit {MAX_BOT_COMMANDS}"
        )));
    }
    Ok(())
}

pub fn validate_start_payload(payload: &str) -> Result<(), ClientError> {
    if payload.chars().count() > MAX_START_PAYLOAD_CHARS {
        return Err(ClientError::InvalidArgument(format!(
            "start_payload exceeds {MAX_START_PAYLOAD_CHARS} chars"
        )));
    }
    Ok(())
}

pub fn validate_album_size(count: usize) -> Result<(), ClientError> {
    if count == 0 || count > MAX_ALBUM_ITEMS {
        return Err(ClientError::InvalidArgument(format!(
            "album item count must be 1..={MAX_ALBUM_ITEMS}"
        )));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// TEXT-05 · EventKind bitmask filter (applied AFTER ACK/cache/storage)
// ---------------------------------------------------------------------------

/// Bitmask allowing subscribers to filter update classes after core state processing (`TEXT-05`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct EventKind(u32);

impl EventKind {
    pub const NONE: Self = Self(0);
    pub const MESSAGES: Self = Self(1 << 0);
    pub const EDITS: Self = Self(1 << 1);
    pub const DELETES: Self = Self(1 << 2);
    pub const REACTIONS: Self = Self(1 << 3);
    pub const TYPING: Self = Self(1 << 4);
    pub const PRESENCE: Self = Self(1 << 5);
    pub const CHATS: Self = Self(1 << 6);
    pub const FOLDERS: Self = Self(1 << 7);
    pub const CALLS: Self = Self(1 << 8);
    pub const ALL: Self = Self(0x1FF);

    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    pub const fn bits(self) -> u32 {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_and_html_parsers_compute_utf16_offsets_with_emoji() {
        let md = parse_markdown("😀 **hi** and [doc](https://example.com) ~~old~~ `x`");
        assert_eq!(md.text, "😀 hi and doc ~~old~~ x".replace("~~old~~", "old"));
        assert_eq!(md.entities[0].kind, EntityKind::Strong);
        assert_eq!(md.entities[0].from_utf16, 3); // 😀 = 2 UTF-16 units + space
        assert_eq!(md.entities[0].len_utf16, 2);
        assert_eq!(md.entities[1].kind, EntityKind::Link);
        assert_eq!(
            md.entities[1].target.as_deref(),
            Some("https://example.com")
        );

        let html = parse_html("<b>Привет</b> <i><a href=\"https://a.test\">мир</a></i>");
        assert_eq!(html.text, "Привет мир");
        assert!(html.entities.iter().any(|e| e.kind == EntityKind::Strong));
        assert!(html.entities.iter().any(|e| e.kind == EntityKind::Link));
        assert_eq!(escape_html("<a>&b"), "&lt;a&gt;&amp;b");
    }

    #[test]
    fn vcard_validators_and_event_kind_bitmask() {
        let vcf = "BEGIN:VCARD\nVERSION:3.0\nFN:Alice Smith\nTEL;TYPE=CELL:+79990001122\nEMAIL:a@example.com\nORG:MaxRust\nEND:VCARD";
        let parsed = parse_vcard(vcf).unwrap();
        assert_eq!(parsed.full_name.as_deref(), Some("Alice Smith"));
        assert_eq!(parsed.phones, vec!["+79990001122"]);
        assert_eq!(parsed.emails, vec!["a@example.com"]);
        assert!(parse_vcard("not a vcard").is_err());

        assert_eq!(format_mention("@@alice"), "@alice");
        assert_eq!(MSG_SEND_ATTACHES_FIELD, "attaches");
        assert_eq!(MSG_EDIT_ATTACHMENTS_FIELD, "attachments");

        assert!(validate_bot_commands_count(32).is_ok());
        assert!(validate_bot_commands_count(33).is_err());
        assert!(validate_start_payload(&"a".repeat(128)).is_ok());
        assert!(validate_start_payload(&"a".repeat(129)).is_err());
        assert!(validate_album_size(10).is_ok());
        assert!(validate_album_size(0).is_err());

        let mask = EventKind::MESSAGES.union(EventKind::REACTIONS);
        assert!(mask.contains(EventKind::MESSAGES));
        assert!(mask.contains(EventKind::REACTIONS));
        assert!(!mask.contains(EventKind::TYPING));
        assert!(EventKind::ALL.contains(EventKind::CALLS));
    }
}
