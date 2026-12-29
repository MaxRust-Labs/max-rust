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

// ---------------------------------------------------------------------------
// 0.69.0 · MAX deep-link & scheme parser without side effects (LINK-01..05)
// ---------------------------------------------------------------------------

pub const CALL_INVITEE_TTL_SECS: u64 = 60;
pub const MAX_ALT_APP_SCHEME: &str = "messaging-platform://";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MaxLinkTarget {
    User {
        handle: String,
    },
    Dialog {
        id: i64,
    },
    Post {
        channel: String,
        post_id: i64,
    },
    Comment {
        channel: String,
        post_id: i64,
        comment_id: i64,
    },
    Invite {
        hash: String,
    },
    Story {
        owner_id: i64,
        story_id: i64,
    },
    Bot {
        handle: String,
        start: Option<String>,
    },
    MiniApp {
        handle: String,
    },
    CallInvite {
        token: String,
        ttl_secs: u64,
        requires_link_info: bool,
    },
    Unsupported {
        reason: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkAction {
    OpenProfile,
    OpenDialog,
    ConfirmJoinChat,
    OpenPost,
    OpenComment,
    OpenStory,
    OpenBot,
    OpenMiniApp,
    VerifyCallInvite,
    None,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedMaxLink {
    pub raw: String,
    pub normalized_scheme: String,
    pub target: MaxLinkTarget,
    pub suggested_actions: Vec<LinkAction>,
    pub requires_confirmation: bool,
}

/// Pure local parser: never joins a chat, opens an app, or sends phone numbers (`LINK-02`).
pub fn parse_max_link(raw: &str) -> ParsedMaxLink {
    let trimmed = raw.trim();
    if trimmed.contains("%25") {
        return unsupported(trimmed, "", "double-encoded URL is rejected");
    }

    let (scheme, rest) = if let Some(r) = trimmed.strip_prefix(MAX_ALT_APP_SCHEME) {
        ("messaging-platform", r)
    } else if let Some(r) = trimmed.strip_prefix("https://") {
        let Some((host, path)) = r.split_once('/') else {
            return unsupported(trimmed, "https", "missing path");
        };
        let host_lc = host.to_ascii_lowercase();
        if host_lc != "max.ru" && host_lc != "web.max.ru" {
            return unsupported(trimmed, "https", "disallowed host");
        }
        ("https", path)
    } else {
        return unsupported(trimmed, "", "unsupported scheme");
    };

    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
    let query_param = |key: &str| -> Option<String> {
        query.split('&').find_map(|kv| {
            let (k, v) = kv.split_once('=')?;
            (k == key && !v.is_empty()).then(|| v.to_owned())
        })
    };

    if let Some(token) = query_param("c_invitee") {
        return ParsedMaxLink {
            raw: trimmed.to_owned(),
            normalized_scheme: scheme.to_owned(),
            target: MaxLinkTarget::CallInvite {
                token,
                ttl_secs: CALL_INVITEE_TTL_SECS,
                requires_link_info: true,
            },
            suggested_actions: vec![LinkAction::VerifyCallInvite],
            requires_confirmation: true,
        };
    }

    let parts: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    let (target, actions, confirm) = match parts.as_slice() {
        ["join", hash] if !hash.is_empty() => (
            MaxLinkTarget::Invite {
                hash: (*hash).to_owned(),
            },
            vec![LinkAction::ConfirmJoinChat],
            true,
        ),
        ["dialog", id] => match id.parse::<i64>() {
            Ok(id) => (
                MaxLinkTarget::Dialog { id },
                vec![LinkAction::OpenDialog],
                false,
            ),
            Err(_) => return unsupported(trimmed, scheme, "invalid dialog id"),
        },
        ["story", owner, story] => match (owner.parse::<i64>(), story.parse::<i64>()) {
            (Ok(owner_id), Ok(story_id)) => (
                MaxLinkTarget::Story { owner_id, story_id },
                vec![LinkAction::OpenStory],
                false,
            ),
            _ => return unsupported(trimmed, scheme, "invalid story ids"),
        },
        ["app", handle] if !handle.is_empty() => (
            MaxLinkTarget::MiniApp {
                handle: (*handle).to_owned(),
            },
            vec![LinkAction::OpenMiniApp],
            true,
        ),
        [channel, post_id] => match post_id.parse::<i64>() {
            Ok(post_id) => (
                MaxLinkTarget::Post {
                    channel: (*channel).to_owned(),
                    post_id,
                },
                vec![LinkAction::OpenPost],
                false,
            ),
            Err(_) => return unsupported(trimmed, scheme, "unrecognized two-segment path"),
        },
        [channel, post_id, comment_id] => match (post_id.parse::<i64>(), comment_id.parse::<i64>())
        {
            (Ok(post_id), Ok(comment_id)) => (
                MaxLinkTarget::Comment {
                    channel: (*channel).to_owned(),
                    post_id,
                    comment_id,
                },
                vec![LinkAction::OpenComment],
                false,
            ),
            _ => return unsupported(trimmed, scheme, "invalid comment ids"),
        },
        [handle] if !handle.is_empty() => {
            if let Some(start) = query_param("start") {
                (
                    MaxLinkTarget::Bot {
                        handle: (*handle).to_owned(),
                        start: Some(start),
                    },
                    vec![LinkAction::OpenBot],
                    true,
                )
            } else {
                (
                    MaxLinkTarget::User {
                        handle: (*handle).to_owned(),
                    },
                    vec![LinkAction::OpenProfile],
                    false,
                )
            }
        }
        _ => return unsupported(trimmed, scheme, "unrecognized link format"),
    };

    ParsedMaxLink {
        raw: trimmed.to_owned(),
        normalized_scheme: scheme.to_owned(),
        target,
        suggested_actions: actions,
        requires_confirmation: confirm,
    }
}

fn unsupported(raw: &str, scheme: &str, reason: &str) -> ParsedMaxLink {
    ParsedMaxLink {
        raw: raw.to_owned(),
        normalized_scheme: scheme.to_owned(),
        target: MaxLinkTarget::Unsupported {
            reason: reason.to_owned(),
        },
        suggested_actions: vec![LinkAction::None],
        requires_confirmation: false,
    }
}

// ---------------------------------------------------------------------------
// 0.81.0 · FilterExpr, EventFilterContext & command arg extraction (FILTER-01..05)
// ---------------------------------------------------------------------------

pub const MAX_FILTER_PATTERN_LEN: usize = 256;
pub const MAX_FILTER_DEPTH: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MessageDirection {
    Incoming,
    Outgoing,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventFilterContext {
    pub chat_id: Option<i64>,
    pub sender_id: Option<i64>,
    pub attach_kind: Option<String>,
    pub has_mention: bool,
    pub reply_to: Option<i64>,
    pub direction: MessageDirection,
    pub text: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum FilterPred {
    ChatId(i64),
    SenderId(i64),
    AttachKind(String),
    HasMention,
    IsReply,
    Direction(MessageDirection),
    TextContains(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum FilterExpr {
    Pred(FilterPred),
    And(Vec<FilterExpr>),
    Or(Vec<FilterExpr>),
    Not(Box<FilterExpr>),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum FilterOutcome {
    Matched,
    Mismatch,
    MissingField(String),
    ParseError { field: String, reason: String },
}

impl FilterExpr {
    pub fn eval(&self, ctx: &EventFilterContext) -> FilterOutcome {
        let mut count = 0usize;
        self.eval_inner(ctx, 0, &mut count)
    }

    pub fn eval_with_count(&self, ctx: &EventFilterContext) -> (FilterOutcome, usize) {
        let mut count = 0usize;
        let outcome = self.eval_inner(ctx, 0, &mut count);
        (outcome, count)
    }

    fn eval_inner(
        &self,
        ctx: &EventFilterContext,
        depth: usize,
        count: &mut usize,
    ) -> FilterOutcome {
        if depth > MAX_FILTER_DEPTH {
            return FilterOutcome::ParseError {
                field: "filter_expr".to_owned(),
                reason: "max filter depth exceeded".to_owned(),
            };
        }
        match self {
            FilterExpr::Pred(pred) => {
                *count = count.saturating_add(1);
                match pred {
                    FilterPred::ChatId(id) => match ctx.chat_id {
                        Some(v) if v == *id => FilterOutcome::Matched,
                        Some(_) => FilterOutcome::Mismatch,
                        None => FilterOutcome::MissingField("chat_id".to_owned()),
                    },
                    FilterPred::SenderId(id) => match ctx.sender_id {
                        Some(v) if v == *id => FilterOutcome::Matched,
                        Some(_) => FilterOutcome::Mismatch,
                        None => FilterOutcome::MissingField("sender_id".to_owned()),
                    },
                    FilterPred::AttachKind(kind) => match ctx.attach_kind.as_deref() {
                        Some(v) if v == kind.as_str() => FilterOutcome::Matched,
                        Some(_) => FilterOutcome::Mismatch,
                        None => FilterOutcome::MissingField("attach_kind".to_owned()),
                    },
                    FilterPred::HasMention => {
                        if ctx.has_mention {
                            FilterOutcome::Matched
                        } else {
                            FilterOutcome::Mismatch
                        }
                    }
                    FilterPred::IsReply => {
                        if ctx.reply_to.is_some() {
                            FilterOutcome::Matched
                        } else {
                            FilterOutcome::Mismatch
                        }
                    }
                    FilterPred::Direction(dir) => {
                        if ctx.direction == *dir {
                            FilterOutcome::Matched
                        } else {
                            FilterOutcome::Mismatch
                        }
                    }
                    FilterPred::TextContains(pat) => {
                        if pat.chars().count() > MAX_FILTER_PATTERN_LEN {
                            return FilterOutcome::ParseError {
                                field: "text_pattern".to_owned(),
                                reason: "pattern exceeds MAX_FILTER_PATTERN_LEN".to_owned(),
                            };
                        }
                        match ctx.text.as_deref() {
                            Some(t) if t.contains(pat.as_str()) => FilterOutcome::Matched,
                            Some(_) => FilterOutcome::Mismatch,
                            None => FilterOutcome::MissingField("text".to_owned()),
                        }
                    }
                }
            }
            FilterExpr::And(items) => {
                for item in items {
                    let out = item.eval_inner(ctx, depth + 1, count);
                    if out != FilterOutcome::Matched {
                        return out;
                    }
                }
                FilterOutcome::Matched
            }
            FilterExpr::Or(items) => {
                for item in items {
                    let out = item.eval_inner(ctx, depth + 1, count);
                    if out == FilterOutcome::Matched {
                        return FilterOutcome::Matched;
                    }
                    if matches!(out, FilterOutcome::ParseError { .. }) {
                        return out;
                    }
                }
                FilterOutcome::Mismatch
            }
            FilterExpr::Not(inner) => match inner.eval_inner(ctx, depth + 1, count) {
                FilterOutcome::Matched => FilterOutcome::Mismatch,
                FilterOutcome::Mismatch => FilterOutcome::Matched,
                other => other,
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtractedArgs {
    pub command: String,
    pub raw_args: Vec<String>,
}

pub fn extract_command_args(text: &str) -> Result<Option<ExtractedArgs>, FilterOutcome> {
    let trimmed = text.trim();
    if !trimmed.starts_with('/') {
        return Ok(None);
    }
    let mut parts = trimmed.split_whitespace();
    let cmd = match parts.next() {
        Some(c) if c.len() > 1 => c[1..].to_owned(),
        _ => {
            return Err(FilterOutcome::ParseError {
                field: "command".to_owned(),
                reason: "empty command name".to_owned(),
            });
        }
    };
    let raw_args = parts.map(|s| s.to_owned()).collect();
    Ok(Some(ExtractedArgs {
        command: cmd,
        raw_args,
    }))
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

    #[test]
    fn link_01_05_parses_max_links_alt_scheme_call_invite_and_rejects_bad_hosts() {
        let call = parse_max_link("https://max.ru/call/abc?c_invitee=tok123");
        assert!(matches!(
            call.target,
            MaxLinkTarget::CallInvite {
                ref token,
                ttl_secs: 60,
                requires_link_info: true
            } if token == "tok123"
        ));
        assert!(call.requires_confirmation);

        let alt = parse_max_link("messaging-platform://join/xyz789");
        assert!(matches!(alt.target, MaxLinkTarget::Invite { ref hash } if hash == "xyz789"));
        assert!(alt.requires_confirmation);
        assert!(alt.suggested_actions.contains(&LinkAction::ConfirmJoinChat));

        let bad_host = parse_max_link("https://evil.example.com/join/xyz789");
        assert!(matches!(bad_host.target, MaxLinkTarget::Unsupported { .. }));
        assert_eq!(bad_host.suggested_actions, vec![LinkAction::None]);

        let double_enc = parse_max_link("https://max.ru/join/%252e%252e");
        assert!(matches!(
            double_enc.target,
            MaxLinkTarget::Unsupported { .. }
        ));
    }

    #[test]
    fn filter_01_05_short_circuit_unicode_complexity_and_command_args() {
        let ctx = EventFilterContext {
            chat_id: Some(10),
            sender_id: Some(42),
            attach_kind: Some("PHOTO".into()),
            has_mention: false,
            reply_to: None,
            direction: MessageDirection::Incoming,
            text: Some("/ban 123 🚀 spam".into()),
        };

        let expr = FilterExpr::And(vec![
            FilterExpr::Pred(FilterPred::ChatId(999)),
            FilterExpr::Pred(FilterPred::TextContains("🚀".into())),
        ]);
        let (out, count) = expr.eval_with_count(&ctx);
        assert_eq!(out, FilterOutcome::Mismatch);
        assert_eq!(count, 1);

        let too_long = "x".repeat(MAX_FILTER_PATTERN_LEN + 1);
        let bad = FilterExpr::Pred(FilterPred::TextContains(too_long));
        assert!(matches!(bad.eval(&ctx), FilterOutcome::ParseError { .. }));

        let parsed = extract_command_args("/ban 123 🚀 spam").unwrap().unwrap();
        assert_eq!(parsed.command, "ban");
        assert_eq!(parsed.raw_args, vec!["123", "🚀", "spam"]);
    }
}
