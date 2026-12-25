use std::collections::BTreeMap;
use std::fmt;

use serde::de::{MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};

use crate::payload::types::{
    lenient, Chat, ChatMember, Contact, Folder, Message, MessageAttach, MessageReactionInfo,
    Presence, Profile, Reaction, ReactionCounter, SessionInfo,
};

pub use crate::payload::social_ext::*;

// ---------------------------------------------------------------------------
// Common
// ---------------------------------------------------------------------------

/// Empty MessagePack map `{}` used for parameterless opcodes (`SESSIONS_INFO`, `SESSIONS_CLOSE`, `LOGOUT`, `CONTACT_PRESENCE`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct EmptyRequest {}

// ---------------------------------------------------------------------------
// Reactions (178, 179, 181, 155, 156)
// ---------------------------------------------------------------------------

/// Request payload for `MSG_REACTION (178)` (`hwc.java`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MsgReactionRequest {
    #[serde(rename = "chatId")]
    pub chat_id: i64,
    #[serde(rename = "messageId")]
    pub message_id: i64,
    pub reaction: Reaction,
    #[serde(rename = "postId", default, skip_serializing_if = "Option::is_none")]
    pub post_id: Option<i64>,
}

impl MsgReactionRequest {
    pub fn emoji(chat_id: i64, message_id: i64, emoji: impl Into<String>) -> Self {
        Self {
            chat_id,
            message_id,
            reaction: Reaction::emoji(emoji),
            post_id: None,
        }
    }
}

/// Request payload for `MSG_CANCEL_REACTION (179)` (`yuc.java`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MsgCancelReactionRequest {
    #[serde(rename = "chatId")]
    pub chat_id: i64,
    #[serde(rename = "messageId")]
    pub message_id: i64,
    #[serde(rename = "postId", default, skip_serializing_if = "Option::is_none")]
    pub post_id: Option<i64>,
}

/// Response payload for `MSG_REACTION (178)` and `MSG_CANCEL_REACTION (179)` (`eyc.java`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MsgReactionResponse {
    #[serde(
        rename = "reactionInfo",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub reaction_info: Option<MessageReactionInfo>,
}

/// Request payload for `MSG_GET_DETAILED_REACTIONS (181)` (`by8.java`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MsgGetDetailedReactionsRequest {
    #[serde(rename = "chatId")]
    pub chat_id: i64,
    #[serde(rename = "messageId")]
    pub message_id: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub marker: Option<i64>,
}

/// Single user reaction entry inside `MsgGetDetailedReactionsResponse`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct DetailedReactionEntry {
    #[serde(rename = "userId", default, deserialize_with = "lenient::i64_lenient")]
    pub user_id: i64,
    #[serde(default)]
    pub reaction: Reaction,
}

/// Response payload for `MSG_GET_DETAILED_REACTIONS (181)`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MsgGetDetailedReactionsResponse {
    #[serde(default, deserialize_with = "lenient::vec_skip_invalid")]
    pub reactions: Vec<DetailedReactionEntry>,
    #[serde(
        default,
        deserialize_with = "lenient::opt_i64_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub marker: Option<i64>,
}

/// Server push payload for `NOTIF_MSG_REACTIONS_CHANGED (155)` (`ygd.java`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct NotifMsgReactionsChanged {
    #[serde(rename = "chatId", default, deserialize_with = "lenient::i64_lenient")]
    pub chat_id: i64,
    #[serde(
        rename = "postId",
        default,
        deserialize_with = "lenient::opt_i64_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub post_id: Option<i64>,
    #[serde(
        rename = "messageId",
        default,
        deserialize_with = "lenient::i64_lenient"
    )]
    pub message_id: i64,
    #[serde(
        rename = "totalCount",
        default,
        deserialize_with = "lenient::i32_lenient"
    )]
    pub total_count: i32,
    #[serde(default, deserialize_with = "lenient::vec_skip_invalid")]
    pub counters: Vec<ReactionCounter>,
}

/// Server push payload for `NOTIF_MSG_YOU_REACTED (156)` (`ahd.java`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct NotifMsgYouReacted {
    #[serde(rename = "chatId", default, deserialize_with = "lenient::i64_lenient")]
    pub chat_id: i64,
    #[serde(
        rename = "postId",
        default,
        deserialize_with = "lenient::opt_i64_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub post_id: Option<i64>,
    #[serde(
        rename = "messageId",
        default,
        deserialize_with = "lenient::i64_lenient"
    )]
    pub message_id: i64,
    #[serde(
        rename = "reactionInfo",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub reaction_info: Option<MessageReactionInfo>,
}

// ---------------------------------------------------------------------------
// Search (73, 68, 60)
// ---------------------------------------------------------------------------

/// Request payload for `MSG_SEARCH (73)` (`pwc.java`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MsgSearchRequest {
    #[serde(rename = "chatId")]
    pub chat_id: i64,
    pub query: String,
    pub count: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub marker: Option<i64>,
}

/// Message hit entry in `MSG_SEARCH (73)` / `CHAT_SEARCH (68)` (`rj5.c`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct SearchMessageResult {
    #[serde(rename = "chatId", default, deserialize_with = "lenient::i64_lenient")]
    pub chat_id: i64,
    #[serde(default, deserialize_with = "lenient::null_default")]
    pub message: Message,
    #[serde(default, deserialize_with = "lenient::vec_skip_invalid")]
    pub highlights: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feedback: Option<String>,
}

/// Response payload for `MSG_SEARCH (73)` (`qwc.java`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct MsgSearchResponse {
    #[serde(default, deserialize_with = "lenient::vec_skip_invalid")]
    pub result: Vec<SearchMessageResult>,
    #[serde(default, deserialize_with = "lenient::i32_lenient")]
    pub total: i32,
    #[serde(
        default,
        deserialize_with = "lenient::opt_i64_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub marker: Option<i64>,
}

/// Request payload for `CHAT_SEARCH (68)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatSearchRequest {
    pub query: String,
    pub count: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub marker: Option<String>,
}

/// Response payload for `CHAT_SEARCH (68)` (`g84.java`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ChatSearchResponse {
    #[serde(default, deserialize_with = "lenient::vec_skip_invalid")]
    pub result: Vec<SearchMessageResult>,
    #[serde(default, deserialize_with = "lenient::i32_lenient")]
    pub total: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub marker: Option<String>,
}

/// MSG_GET_REACTIONS (180), including comment threads (ys5.java).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MsgGetReactionsRequest {
    pub chat_id: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub post_id: Option<i64>,
    pub message_ids: Vec<i64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MsgGetReactionsResponse {
    #[serde(
        rename = "messagesReactions",
        default,
        deserialize_with = "lenient::i64_map"
    )]
    pub messages_reactions: std::collections::BTreeMap<i64, MessageReactionInfo>,
}

/// Request payload for `PUBLIC_SEARCH (60)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicSearchRequest {
    pub query: String,
    pub count: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub marker: Option<i64>,
}

/// Single entity hit inside `PublicSearchResponse` (`ukg.java`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct PublicSearchResult {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat: Option<Chat>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contact: Option<Contact>,
    #[serde(default, deserialize_with = "lenient::vec_skip_invalid")]
    pub highlights: Vec<String>,
}

/// Response payload for `PUBLIC_SEARCH (60)` (`ukg.java`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct PublicSearchResponse {
    #[serde(default, deserialize_with = "lenient::vec_skip_invalid")]
    pub result: Vec<PublicSearchResult>,
    #[serde(default, deserialize_with = "lenient::i32_lenient")]
    pub total: i32,
    #[serde(
        default,
        deserialize_with = "lenient::opt_i64_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub marker: Option<i64>,
}

// ---------------------------------------------------------------------------
// Chats & Members (48, 59, 77, 57, 58, 55, 54, 52, 242)
// ---------------------------------------------------------------------------

/// Request payload for `CHAT_INFO (48)` (`y60.java:87`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatInfoRequest {
    #[serde(rename = "chatIds")]
    pub chat_ids: Vec<i64>,
}

/// Response payload for `CHAT_INFO (48)`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ChatInfoResponse {
    #[serde(default, deserialize_with = "lenient::vec_skip_invalid")]
    pub chats: Vec<Chat>,
}

/// Request payload for `CHAT_MEMBERS (59)` (`bl3.java:356`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMembersRequest {
    #[serde(rename = "chatId")]
    pub chat_id: i64,
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    pub member_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub marker: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub query: Option<String>,
}

/// Response payload for `CHAT_MEMBERS (59)`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ChatMembersResponse {
    #[serde(default, deserialize_with = "lenient::vec_skip_invalid")]
    pub members: Vec<ChatMember>,
    #[serde(
        default,
        deserialize_with = "lenient::opt_i64_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub marker: Option<i64>,
}

/// Target entry inside `ChatMembersUpdateRequest::members` (`bl3.java:256`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemberTarget {
    #[serde(rename = "userId")]
    pub user_id: i64,
}

/// Request payload for `CHAT_MEMBERS_UPDATE (77)` (`bl3.java:247`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMembersUpdateRequest {
    #[serde(rename = "chatId")]
    pub chat_id: i64,
    pub operation: String,
    pub members: Vec<MemberTarget>,
    #[serde(rename = "type")]
    pub member_type: String,
    #[serde(
        rename = "showHistory",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub show_history: Option<bool>,
}

impl ChatMembersUpdateRequest {
    pub fn add(chat_id: i64, user_ids: Vec<i64>, show_history: bool) -> Self {
        Self {
            chat_id,
            operation: "add".to_owned(),
            members: user_ids
                .into_iter()
                .map(|user_id| MemberTarget { user_id })
                .collect(),
            member_type: "MEMBER".to_owned(),
            show_history: Some(show_history),
        }
    }

    pub fn remove(chat_id: i64, user_ids: Vec<i64>) -> Self {
        Self {
            chat_id,
            operation: "remove".to_owned(),
            members: user_ids
                .into_iter()
                .map(|user_id| MemberTarget { user_id })
                .collect(),
            member_type: "MEMBER".to_owned(),
            show_history: None,
        }
    }
}

/// Response payload for `CHAT_MEMBERS_UPDATE (77)`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ChatMembersUpdateResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat: Option<Chat>,
    #[serde(
        rename = "notAddedContactIds",
        default,
        deserialize_with = "lenient::vec_i64_lenient"
    )]
    pub not_added_contact_ids: Vec<i64>,
}

/// Request payload for `CHAT_JOIN (57)` (`v9a.java`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatJoinRequest {
    pub link: String,
}

/// Response payload for `CHAT_JOIN (57)`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ChatJoinResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat: Option<Chat>,
}

/// Request payload for `CHAT_LEAVE (58)` (`bl3.java:240`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatLeaveRequest {
    #[serde(rename = "chatId")]
    pub chat_id: i64,
}

/// Request payload for `CHAT_UPDATE (55)` (`bl3.java:376`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ChatUpdateRequest {
    #[serde(rename = "chatId")]
    pub chat_id: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<BTreeMap<String, rmpv::Value>>,
    #[serde(
        rename = "pinMessageId",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub pin_message_id: Option<i64>,
    #[serde(rename = "notifyPin", default, skip_serializing_if = "Option::is_none")]
    pub notify_pin: Option<bool>,
    #[serde(
        rename = "photoToken",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub photo_token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub access: Option<String>,
    #[serde(
        rename = "revokePrivateLink",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub revoke_private_link: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    #[serde(
        rename = "changeOwnerId",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub change_owner_id: Option<i64>,
    #[serde(
        rename = "adminParticipants",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub admin_participants: Option<BTreeMap<String, rmpv::Value>>,
}

impl ChatUpdateRequest {
    pub fn set_title(chat_id: i64, title: impl Into<String>) -> Self {
        Self {
            chat_id,
            theme: Some(title.into()),
            ..Default::default()
        }
    }

    pub fn set_description(chat_id: i64, description: impl Into<String>) -> Self {
        Self {
            chat_id,
            description: Some(description.into()),
            ..Default::default()
        }
    }

    pub fn set_photo_token(chat_id: i64, photo_token: impl Into<String>) -> Self {
        Self {
            chat_id,
            photo_token: Some(photo_token.into()),
            ..Default::default()
        }
    }

    pub fn set_access(chat_id: i64, access: impl Into<String>, link: Option<String>) -> Self {
        Self {
            chat_id,
            access: Some(access.into()),
            link: link.filter(|s| !s.trim().is_empty()),
            ..Default::default()
        }
    }

    pub fn refresh_invite_link(chat_id: i64) -> Self {
        Self {
            chat_id,
            revoke_private_link: Some(true),
            ..Default::default()
        }
    }

    pub fn transfer_ownership(chat_id: i64, new_owner_id: i64) -> Self {
        Self {
            chat_id,
            change_owner_id: Some(new_owner_id),
            ..Default::default()
        }
    }

    /// Build a `CHAT_UPDATE (55)` admin assignment request (distinct from `77` bitmask form).
    pub fn assign_admin_55(
        chat_id: i64,
        user_id: i64,
        permissions: Vec<String>,
        alias: Option<String>,
    ) -> Self {
        let mut entry = vec![(
            rmpv::Value::from("permissions"),
            rmpv::Value::Array(permissions.into_iter().map(rmpv::Value::from).collect()),
        )];
        if let Some(a) = alias {
            let trimmed = a.trim();
            if !trimmed.is_empty() {
                entry.push((rmpv::Value::from("alias"), rmpv::Value::from(trimmed)));
            }
        }
        let mut admin_participants = BTreeMap::new();
        admin_participants.insert(user_id.to_string(), rmpv::Value::Map(entry));
        Self {
            chat_id,
            admin_participants: Some(admin_participants),
            ..Default::default()
        }
    }

    /// Build a `CHAT_UPDATE (55)` admin revocation request (sets user entry to `Null`).
    pub fn revoke_admin_55(chat_id: i64, user_id: i64) -> Self {
        let mut admin_participants = BTreeMap::new();
        admin_participants.insert(user_id.to_string(), rmpv::Value::Nil);
        Self {
            chat_id,
            admin_participants: Some(admin_participants),
            ..Default::default()
        }
    }

    pub fn pin_message(chat_id: i64, message_id: i64, notify: bool) -> Self {
        Self {
            chat_id,
            pin_message_id: Some(message_id),
            notify_pin: Some(notify),
            ..Default::default()
        }
    }
}

/// Response payload for `CHAT_UPDATE (55)`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ChatUpdateResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat: Option<Chat>,
}

/// Request payload for `CHAT_CLEAR (54)` (`al3.java:364`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatClearRequest {
    #[serde(rename = "chatId")]
    pub chat_id: i64,
    #[serde(rename = "lastEventTime")]
    pub last_event_time: i64,
    #[serde(rename = "forAll")]
    pub for_all: bool,
}

/// Request payload for `CHAT_DELETE (52)` (`al3.java:370`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatDeleteRequest {
    #[serde(rename = "chatId")]
    pub chat_id: i64,
    #[serde(rename = "lastEventTime")]
    pub last_event_time: i64,
    #[serde(rename = "forAll")]
    pub for_all: bool,
}

/// Request payload for `PINNED_MESSAGE_UPDATE (242)` (`hbf.java:209`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PinnedMessageUpdateRequest {
    #[serde(rename = "chatId")]
    pub chat_id: i64,
    pub action: i16,
    #[serde(rename = "messageIds", default, skip_serializing_if = "Vec::is_empty")]
    pub message_ids: Vec<i64>,
    #[serde(rename = "forMe", default, skip_serializing_if = "Option::is_none")]
    pub for_me: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notify: Option<bool>,
}

/// Wire chat identifier object used by multi-pin RPCs (`hv3.java` / `ChatId$Type`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatIdRef {
    #[serde(rename = "type")]
    pub chat_type: i8,
    #[serde(rename = "primaryId")]
    pub primary_id: i64,
    #[serde(
        rename = "secondaryId",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub secondary_id: Option<i64>,
}

impl ChatIdRef {
    pub fn dialog(id: i64) -> Self {
        Self {
            chat_type: 0,
            primary_id: id,
            secondary_id: None,
        }
    }

    pub fn chat(id: i64) -> Self {
        Self {
            chat_type: 1,
            primary_id: id,
            secondary_id: None,
        }
    }

    pub fn channel(id: i64) -> Self {
        Self {
            chat_type: 2,
            primary_id: id,
            secondary_id: None,
        }
    }

    pub fn post(chat_id: i64, post_id: i64) -> Self {
        Self {
            chat_type: 3,
            primary_id: chat_id,
            secondary_id: Some(post_id),
        }
    }
}

/// Pin mutation action codes from `qof.java:18`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum PinnedAction {
    Pinned = 0,
    Unpinned = 1,
    UnpinnedAll = 2,
}

/// Multi-pin state payload (`lpf.java:4`, used by `240`, `242`, `243`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PinnedMessagesState {
    #[serde(rename = "chatId", default, deserialize_with = "lenient::i64_lenient")]
    pub chat_id: i64,
    #[serde(
        rename = "lastPinnedUpdateTime",
        default,
        deserialize_with = "lenient::i64_lenient"
    )]
    pub last_pinned_update_time: i64,
    #[serde(
        rename = "prevPinnedUpdateTime",
        default,
        deserialize_with = "lenient::i64_lenient"
    )]
    pub prev_pinned_update_time: i64,
    #[serde(
        rename = "totalPinnedMessagesCount",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub total_pinned_messages_count: Option<i32>,
    #[serde(
        rename = "changedPinnedMessageIds",
        default,
        skip_serializing_if = "Vec::is_empty"
    )]
    pub changed_pinned_message_ids: Vec<i64>,
    #[serde(
        rename = "changedPinnedMessageType",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub changed_pinned_message_type: Option<i32>,
    #[serde(
        rename = "lastAction",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub last_action: Option<i16>,
    #[serde(
        rename = "lastPinnedMessageId",
        default,
        deserialize_with = "lenient::i64_lenient"
    )]
    pub last_pinned_message_id: i64,
}

/// Request payload for `GET_PINNED_MESSAGE_STATES (240)` (`ys5.java:162`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GetPinnedMessageStatesRequest {
    #[serde(rename = "chatIds")]
    pub chat_ids: Vec<ChatIdRef>,
}

/// Response payload for `GET_PINNED_MESSAGE_STATES (240)` (`y9d.java:546`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct GetPinnedMessageStatesResponse {
    #[serde(
        rename = "pinnedMessagesStates",
        default,
        deserialize_with = "lenient::vec_skip_invalid"
    )]
    pub pinned_messages_states: Vec<PinnedMessagesState>,
}

/// Request payload for `PINNED_MESSAGES_GET (241)` (`trf.java:418`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PinnedMessagesGetRequest {
    #[serde(rename = "chatId")]
    pub chat_id: ChatIdRef,
    pub from: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forward: Option<i32>,
    #[serde(
        rename = "forwardTime",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub forward_time: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backward: Option<i32>,
    #[serde(
        rename = "backwardTime",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub backward_time: Option<i64>,
}

/// Response payload for `PINNED_MESSAGES_GET (241)` (`tpd.java:153`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct PinnedMessagesGetResponse {
    #[serde(
        rename = "pinnedMessages",
        default,
        deserialize_with = "lenient::vec_skip_invalid"
    )]
    pub pinned_messages: Vec<Message>,
}

/// Wire request for `PINNED_MESSAGE_UPDATE (242)` matching `spf.java:209` (`ChatIdRef`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PinnedMessageUpdateV2Request {
    #[serde(rename = "chatId")]
    pub chat_id: ChatIdRef,
    pub action: i16,
    #[serde(rename = "messageIds", default, skip_serializing_if = "Vec::is_empty")]
    pub message_ids: Vec<i64>,
    #[serde(rename = "forMe", default, skip_serializing_if = "Option::is_none")]
    pub for_me: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notify: Option<bool>,
}

/// Response payload for `PINNED_MESSAGE_UPDATE (242)` (`jpf.java:4`) and push `243` (`nrd.java:5`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PinnedMessagesStateEnvelope {
    #[serde(
        rename = "pinnedMessagesState",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub pinned_messages_state: Option<PinnedMessagesState>,
}

/// Request payload for `CHAT_PIN_SET_VISIBILITY (86)` (`s74.java:167`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatPinSetVisibilityRequest {
    #[serde(rename = "chatId")]
    pub chat_id: i64,
    pub show: bool,
}

/// Request payload for `CHAT_SUBSCRIBE (75)` (`sg4.java:53`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatSubscribeRequest {
    #[serde(rename = "chatId")]
    pub chat_id: i64,
    #[serde(rename = "postId", default, skip_serializing_if = "Option::is_none")]
    pub post_id: Option<i64>,
    pub subscribe: bool,
}

/// Request payload for `GET_COMMENTS_UPDATES (91)` (`bcc.java:275`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GetCommentsUpdatesRequest {
    #[serde(rename = "chatId")]
    pub chat_id: i64,
    #[serde(rename = "postIds")]
    pub post_ids: Vec<i64>,
}

/// Comment counter summary (`wbc.java:6`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CommentsInfo {
    #[serde(
        rename = "totalCount",
        default,
        deserialize_with = "lenient::i32_lenient"
    )]
    pub total_count: i32,
}

/// Entry in `GET_COMMENTS_UPDATES (91)` response (`lap.java:85`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CommentInfoUpdate {
    #[serde(rename = "postId", default, deserialize_with = "lenient::i64_lenient")]
    pub post_id: i64,
    #[serde(
        rename = "commentsInfo",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub comments_info: Option<CommentsInfo>,
}

/// Response payload for `GET_COMMENTS_UPDATES (91)` (`hd7.java:317`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct GetCommentsUpdatesResponse {
    #[serde(
        rename = "commentsInfoUpdates",
        default,
        deserialize_with = "lenient::vec_skip_invalid"
    )]
    pub comments_info_updates: Vec<CommentInfoUpdate>,
}

// ---------------------------------------------------------------------------
// Contacts & Presence (8 / LOGIN2, 46, 34, 36, 35, 132)
// ---------------------------------------------------------------------------

/// Request payload for `LOGIN2 (8)` (`contactsSync`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ContactsSyncRequest {
    #[serde(rename = "contactsSync")]
    pub contacts_sync: i64,
}

/// Response payload for `LOGIN2 (8)` (`contactsSync`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ContactsSyncResponse {
    #[serde(default, deserialize_with = "lenient::vec_skip_invalid")]
    pub contacts: Vec<Contact>,
    #[serde(default, deserialize_with = "lenient::i64_map")]
    pub presence: BTreeMap<i64, Presence>,
    #[serde(default, deserialize_with = "lenient::i64_lenient")]
    pub time: i64,
}

/// Request payload for `CONTACT_INFO_BY_PHONE (46)` (`uw8.java`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContactInfoByPhoneRequest {
    pub phone: String,
}

/// Response payload for `CONTACT_INFO_BY_PHONE (46)` (`bh5`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ContactInfoByPhoneResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contact: Option<Contact>,
}

/// Request payload for `CONTACT_UPDATE (34)` (`bk5.java:154`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContactUpdateRequest {
    #[serde(rename = "contactId")]
    pub contact_id: i64,
    pub action: String,
    #[serde(rename = "firstName", default, skip_serializing_if = "Option::is_none")]
    pub first_name: Option<String>,
    #[serde(rename = "lastName", default, skip_serializing_if = "Option::is_none")]
    pub last_name: Option<String>,
}

impl ContactUpdateRequest {
    pub fn add(contact_id: i64, first_name: Option<String>, last_name: Option<String>) -> Self {
        Self {
            contact_id,
            action: "ADD".to_owned(),
            first_name,
            last_name,
        }
    }

    /// Rename an existing contact via `CONTACT_UPDATE (34)` (`action: "UPDATE"`, `OP-01`).
    pub fn rename(
        contact_id: i64,
        first_name: impl Into<String>,
        last_name: Option<String>,
    ) -> Self {
        Self {
            contact_id,
            action: "UPDATE".to_owned(),
            first_name: Some(first_name.into()),
            last_name: last_name.filter(|s| !s.trim().is_empty()),
        }
    }

    pub fn remove(contact_id: i64) -> Self {
        Self {
            contact_id,
            action: "REMOVE".to_owned(),
            first_name: None,
            last_name: None,
        }
    }

    pub fn block(contact_id: i64) -> Self {
        Self {
            contact_id,
            action: "BLOCK".to_owned(),
            first_name: None,
            last_name: None,
        }
    }

    pub fn unblock(contact_id: i64) -> Self {
        Self {
            contact_id,
            action: "UNBLOCK".to_owned(),
            first_name: None,
            last_name: None,
        }
    }
}

/// Response payload for `CONTACT_UPDATE (34)`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ContactUpdateResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contact: Option<Contact>,
}

/// Request payload for `CONTACT_LIST (36)` (`lh5.java:32`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContactListRequest {
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<i32>,
    pub count: i32,
}

impl ContactListRequest {
    pub fn blocked(from: Option<i32>, count: i32) -> Self {
        Self {
            status: "BLOCKED".to_owned(),
            from,
            count,
        }
    }
}

/// Response payload for `CONTACT_LIST (36)`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ContactListResponse {
    #[serde(default, deserialize_with = "lenient::vec_skip_invalid")]
    pub contacts: Vec<Contact>,
}

/// Request payload for `CONTACT_PRESENCE (35)` (`y60.java:94`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ContactPresenceRequest {
    #[serde(rename = "contactIds", default, skip_serializing_if = "Vec::is_empty")]
    pub contact_ids: Vec<i64>,
}

/// Response payload for `CONTACT_PRESENCE (35)` (`op4.java:218`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ContactPresenceResponse {
    #[serde(default, deserialize_with = "lenient::i64_map")]
    pub presence: BTreeMap<i64, Presence>,
    #[serde(default, deserialize_with = "lenient::i64_lenient")]
    pub time: i64,
}

/// Server push payload for `NOTIF_PRESENCE (132)` (`bhd.java`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct NotifPresence {
    #[serde(rename = "userId", default, deserialize_with = "lenient::i64_lenient")]
    pub user_id: i64,
    #[serde(default, deserialize_with = "lenient::null_default")]
    pub presence: Presence,
}

// ---------------------------------------------------------------------------
// Folders, Polls, Sessions, Profile (272, 273, 277, 304, 306, 96, 290, 16, 159)
// ---------------------------------------------------------------------------

/// Request payload for `FOLDERS_GET (272)` (`tf8.java`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct FoldersGetRequest {
    #[serde(rename = "folderSync")]
    pub folder_sync: i64,
}

/// Response payload for `FOLDERS_GET (272)` (`op4.java:805-945`) and `FOLDERS_GET_BY_ID (273)`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct FoldersGetResponse {
    #[serde(
        rename = "folderSync",
        default,
        deserialize_with = "lenient::i64_lenient"
    )]
    pub folder_sync: i64,
    #[serde(default, deserialize_with = "lenient::vec_skip_invalid")]
    pub folders: Vec<Folder>,
    #[serde(
        rename = "foldersOrder",
        default,
        deserialize_with = "lenient::vec_skip_invalid"
    )]
    pub folders_order: Vec<String>,
}

/// Request payload for `FOLDERS_GET_BY_ID (273)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FoldersGetByIdRequest {
    #[serde(rename = "folderIds")]
    pub folder_ids: Vec<String>,
}

/// Server push payload for `NOTIF_FOLDERS (277)` (`x48.java:1124`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct NotifFolders {
    #[serde(
        rename = "folderSync",
        default,
        deserialize_with = "lenient::i64_lenient"
    )]
    pub folder_sync: i64,
    #[serde(default, deserialize_with = "lenient::vec_skip_invalid")]
    pub folders: Vec<Folder>,
    #[serde(
        rename = "foldersOrder",
        default,
        deserialize_with = "lenient::vec_skip_invalid"
    )]
    pub folders_order: Vec<String>,
}

/// Request payload for `SEND_VOTE (304)` (`yof.java`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SendVoteRequest {
    #[serde(rename = "chatId")]
    pub chat_id: i64,
    #[serde(rename = "pollId")]
    pub poll_id: i64,
    #[serde(rename = "messageId")]
    pub message_id: i64,
    #[serde(rename = "answersIds")]
    pub answers_ids: Vec<i64>,
}

/// Response payload for `SEND_VOTE (304)`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct SendVoteResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<Message>,
}

/// Poll identifier pair inside `GetPollUpdatesRequest`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PollQuery {
    #[serde(rename = "messageId")]
    pub message_id: i64,
    #[serde(rename = "pollId")]
    pub poll_id: i64,
}

/// Request payload for `GET_POLL_UPDATES (306)` (`vvc.java`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GetPollUpdatesRequest {
    #[serde(rename = "chatId")]
    pub chat_id: i64,
    pub polls: Vec<PollQuery>,
}

/// Response payload for `GET_POLL_UPDATES (306)`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct GetPollUpdatesResponse {
    #[serde(default, deserialize_with = "lenient::vec_skip_invalid")]
    pub messages: Vec<Message>,
    #[serde(default, deserialize_with = "lenient::null_default")]
    pub polls: Vec<rmpv::Value>,
}

/// Response payload for `SESSIONS_INFO (96)` (`gmi.java`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SessionsInfoResponse {
    #[serde(default, deserialize_with = "lenient::vec_skip_invalid")]
    pub sessions: Vec<SessionInfo>,
}

/// Request payload for `AUTH_QR_APPROVE (290)` (`ro0.java`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthQrApproveRequest {
    #[serde(rename = "qrLink")]
    pub qr_link: String,
}

/// Request payload for `PROFILE (16)` (`ck5.java:142`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ProfileUpdateRequest {
    #[serde(rename = "firstName", default, skip_serializing_if = "Option::is_none")]
    pub first_name: Option<String>,
    #[serde(rename = "lastName", default, skip_serializing_if = "Option::is_none")]
    pub last_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    #[serde(
        rename = "photoToken",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub photo_token: Option<String>,
    #[serde(rename = "photoId", default, skip_serializing_if = "Option::is_none")]
    pub photo_id: Option<i64>,
}

/// Response payload for `PROFILE (16)`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ProfileUpdateResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<Profile>,
}

/// Server push payload for `NOTIF_PROFILE (159)` (`op4.g`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct NotifProfile {
    #[serde(default, deserialize_with = "lenient::null_default")]
    pub profile: Profile,
}

// ---------------------------------------------------------------------------
// Media signaling (80, 87, 88, 83, 301)
// ---------------------------------------------------------------------------

/// Request payload for `PHOTO_UPLOAD (80)` (`ck5.java:95`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhotoUploadRequest {
    pub count: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<bool>,
}

/// Response payload for `PHOTO_UPLOAD (80)`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PhotoUploadResponse {
    #[serde(default, deserialize_with = "lenient::null_default")]
    pub url: String,
}

/// Request payload for `FILE_UPLOAD (87)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileUploadRequest {
    pub count: i32,
}

/// Single upload target inside `FileUploadResponse` (`h38.java`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct FileUploadInfo {
    #[serde(rename = "fileId", default, deserialize_with = "lenient::i64_lenient")]
    pub file_id: i64,
    #[serde(default, deserialize_with = "lenient::null_default")]
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
}

/// Response payload for `FILE_UPLOAD (87)` (`h38.java`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct FileUploadResponse {
    #[serde(default, deserialize_with = "lenient::vec_skip_invalid")]
    pub info: Vec<FileUploadInfo>,
}

/// Request payload for `FILE_DOWNLOAD (88)` (`ck5.java:170`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileDownloadRequest {
    #[serde(rename = "fileId")]
    pub file_id: i64,
    #[serde(rename = "chatId")]
    pub chat_id: i64,
    #[serde(rename = "messageId")]
    pub message_id: i64,
    #[serde(rename = "postId", default, skip_serializing_if = "Option::is_none")]
    pub post_id: Option<i64>,
}

/// Response payload for `FILE_DOWNLOAD (88)`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct FileDownloadResponse {
    #[serde(default, deserialize_with = "lenient::null_default")]
    pub url: String,
    #[serde(rename = "unsafe", default, skip_serializing_if = "Option::is_none")]
    pub is_unsafe: Option<bool>,
}

/// Request payload for `VIDEO_PLAY (83)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoPlayRequest {
    #[serde(rename = "videoId")]
    pub video_id: i64,
    #[serde(rename = "chatId", default, skip_serializing_if = "Option::is_none")]
    pub chat_id: Option<i64>,
    #[serde(rename = "messageId", default, skip_serializing_if = "Option::is_none")]
    pub message_id: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
}

/// Response payload for `VIDEO_PLAY (83)` (`tfm.java`).
/// Server returns quality keys (`"MP4_720"`, `"HLS"`, etc.) as top-level string fields
/// alongside `live`, `startTime`, and `failoverHosts`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct VideoPlayResponse {
    pub urls: BTreeMap<String, String>,
    pub live: bool,
    #[serde(rename = "startTime")]
    pub start_time: i64,
    #[serde(rename = "failoverHosts")]
    pub failover_hosts: Vec<String>,
}

impl<'de> Deserialize<'de> for VideoPlayResponse {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct VideoPlayVisitor;

        impl<'de> Visitor<'de> for VideoPlayVisitor {
            type Value = VideoPlayResponse;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a VIDEO_PLAY response map")
            }

            fn visit_none<E>(self) -> Result<Self::Value, E> {
                Ok(VideoPlayResponse::default())
            }

            fn visit_unit<E>(self) -> Result<Self::Value, E> {
                Ok(VideoPlayResponse::default())
            }

            fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
            where
                A: MapAccess<'de>,
            {
                let mut out = VideoPlayResponse::default();
                while let Some(key) = map.next_key::<String>()? {
                    match key.as_str() {
                        "live" => {
                            out.live = map.next_value::<Option<bool>>()?.unwrap_or(false);
                        }
                        "startTime" => {
                            let val = map.next_value::<rmpv::Value>()?;
                            if let Some(n) = lenient::value_to_i64(&val) {
                                out.start_time = n;
                            }
                        }
                        "failoverHosts" | "FAILOVER_HOSTS" => {
                            if let Ok(Some(h)) = map.next_value::<Option<Vec<String>>>() {
                                out.failover_hosts = h;
                            }
                        }
                        "urls" => {
                            if let Ok(nested) = map.next_value::<BTreeMap<String, String>>() {
                                out.urls.extend(nested);
                            }
                        }
                        other => {
                            let val = map.next_value::<rmpv::Value>()?;
                            if let Some(url) = val.as_str() {
                                if !url.is_empty() {
                                    out.urls.insert(other.to_owned(), url.to_owned());
                                }
                            }
                        }
                    }
                }
                Ok(out)
            }
        }

        deserializer.deserialize_any(VideoPlayVisitor)
    }
}

/// Request payload for `AUDIO_PLAY (301)` (`ci0.java:337`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioPlayRequest {
    #[serde(rename = "audioId")]
    pub audio_id: i64,
    #[serde(rename = "chatId", default, skip_serializing_if = "Option::is_none")]
    pub chat_id: Option<i64>,
    #[serde(rename = "messageId", default, skip_serializing_if = "Option::is_none")]
    pub message_id: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
}

/// Response payload for `AUDIO_PLAY (301)`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AudioPlayResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

/// Request payload for `CHATS_LIST (53)` (`rl4.java:63`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatsListRequest {
    pub marker: i64,
    pub count: i32,
}

/// Response payload for `CHATS_LIST (53)` (`am4.java:7`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ChatsListResponse {
    #[serde(default, deserialize_with = "lenient::i64_lenient")]
    pub marker: i64,
    #[serde(default, deserialize_with = "lenient::vec_skip_invalid")]
    pub chats: Vec<Chat>,
}

/// Request payload for `CHAT_MEDIA (51)` (`hr3.java:435`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMediaRequest {
    #[serde(rename = "chatId")]
    pub chat_id: i64,
    #[serde(rename = "postId", default, skip_serializing_if = "Option::is_none")]
    pub post_id: Option<i64>,
    #[serde(rename = "messageId", default, skip_serializing_if = "Option::is_none")]
    pub message_id: Option<i64>,
    #[serde(rename = "attachTypes", default, skip_serializing_if = "Vec::is_empty")]
    pub attach_types: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forward: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backward: Option<i32>,
}

/// Response payload for `CHAT_MEDIA (51)` (`jz3.java:7`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ChatMediaResponse {
    #[serde(default, deserialize_with = "lenient::vec_skip_invalid")]
    pub messages: Vec<Message>,
    #[serde(default, deserialize_with = "lenient::i32_lenient")]
    pub pos: i32,
    #[serde(default, deserialize_with = "lenient::i32_lenient")]
    pub total: i32,
    #[serde(default, deserialize_with = "lenient::i64_lenient")]
    pub forward: i64,
    #[serde(default, deserialize_with = "lenient::i64_lenient")]
    pub backward: i64,
}

/// Target link type for `CHAT_CHECK_LINK (56)` (`lza.java:6`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum ChatCheckLinkType {
    Chat,
    Channel,
    User,
}

/// Request payload for `CHAT_CHECK_LINK (56)` (`wu4.java:39`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatCheckLinkRequest {
    pub link: String,
    #[serde(rename = "linkType")]
    pub link_type: ChatCheckLinkType,
}

/// Request payload for `VOTERS_LIST_BY_ANSWER (305)` (`m4g.java:12`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VotersListByAnswerRequest {
    #[serde(rename = "chatId")]
    pub chat_id: i64,
    #[serde(rename = "pollId")]
    pub poll_id: i64,
    #[serde(rename = "messageId")]
    pub message_id: i64,
    #[serde(rename = "answerId")]
    pub answer_id: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub marker: Option<i64>,
}

/// Single voter entry inside `VotersListByAnswerResponse` (`fyf.java`, `inp.java`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PollVoter {
    #[serde(rename = "userId", default, deserialize_with = "lenient::i64_lenient")]
    pub user_id: i64,
    #[serde(default, deserialize_with = "lenient::i64_lenient")]
    pub timestamp: i64,
}

/// Response payload for `VOTERS_LIST_BY_ANSWER (305)` (`u01.java:877`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct VotersListByAnswerResponse {
    #[serde(default, deserialize_with = "lenient::vec_skip_invalid")]
    pub voters: Vec<PollVoter>,
    #[serde(default, deserialize_with = "lenient::i64_lenient")]
    pub marker: i64,
}

/// Request payload for `MSG_SHARE_PREVIEW (70)` (`ys5.java:83`, `q9d.java:129`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MsgSharePreviewRequest {
    pub text: String,
}

/// Response payload for `MSG_SHARE_PREVIEW (70)` (`r9d.java:4`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct MsgSharePreviewResponse {
    #[serde(default, deserialize_with = "lenient::vec_skip_invalid")]
    pub attachments: Vec<MessageAttach>,
}

/// Chat reactions settings payload (`db4.java:6`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ChatReactionsSettings {
    #[serde(rename = "chatId", default, deserialize_with = "lenient::i64_lenient")]
    pub chat_id: i64,
    #[serde(rename = "isActive", default)]
    pub is_active: bool,
    #[serde(
        rename = "updateTime",
        default,
        deserialize_with = "lenient::i64_lenient"
    )]
    pub update_time: i64,
    #[serde(default, deserialize_with = "lenient::i32_lenient")]
    pub count: i32,
    #[serde(default)]
    pub included: bool,
    #[serde(rename = "reactionIds", default)]
    pub reaction_ids: Vec<String>,
}

/// Request payload for `CHAT_REACTIONS_SETTINGS_SET (257)` (`dg4.java:169`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatReactionsSettingsSetRequest {
    #[serde(rename = "chatId")]
    pub chat_id: i64,
    pub value: bool,
    pub count: i32,
    pub included: bool,
    #[serde(rename = "reactionIds", default)]
    pub reaction_ids: Vec<String>,
    pub reset: bool,
}

/// Response payload for `CHAT_REACTIONS_SETTINGS_SET (257)` (`cg4.java:4`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ChatReactionsSettingsSetResponse {
    #[serde(
        rename = "chatReactionsSettings",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub chat_reactions_settings: Option<ChatReactionsSettings>,
}

/// Request payload for `MSG_DELETE_RANGE (92)` (`d7d.java:107`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MsgDeleteRangeRequest {
    #[serde(rename = "chatId")]
    pub chat_id: i64,
    #[serde(rename = "startTime")]
    pub start_time: i64,
    #[serde(rename = "endTime")]
    pub end_time: i64,
    #[serde(rename = "itemType")]
    pub item_type: String,
}

/// Response payload for `MSG_DELETE_RANGE (92)` (`e7d.java:7`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct MsgDeleteRangeResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat: Option<Chat>,
}

/// Request payload for `MSG_DELETE_USER (94)` (`q55.java:155`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MsgDeleteUserRequest {
    #[serde(rename = "chatId")]
    pub chat_id: i64,
    #[serde(rename = "userId")]
    pub user_id: i64,
    #[serde(rename = "postId")]
    pub post_id: i64,
    #[serde(rename = "messageId")]
    pub message_id: i64,
}

/// Complaint target type codes (`ld5.java:19`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum ComplainType {
    Chat = 1,
    Channel = 2,
    MsgDialog = 3,
    MsgChat = 4,
    MsgChannel = 5,
    UserProfile = 6,
    BotProfile = 7,
    UnknownCall = 8,
    Story = 9,
    Sticker = 10,
}

/// Request model for `COMPLAIN (161)` (`hr3.java:294`).
/// Must NOT be auto-retried on lost responses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComplainRequest {
    #[serde(rename = "typeId")]
    pub type_id: u8,
    #[serde(rename = "reasonId")]
    pub reason_id: u8,
    pub ids: Vec<i64>,
    #[serde(rename = "parentId", default, skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<i64>,
    #[serde(rename = "postId", default, skip_serializing_if = "Option::is_none")]
    pub post_id: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<String>,
}

// ---------------------------------------------------------------------------
// 0.18.0 · Contacts sync/notifs, personal config, chat suggest & bots
// ---------------------------------------------------------------------------

/// Server push payload for `NOTIF_CONTACT (131)` (`gsd.java:13`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct NotifContact {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contact: Option<Contact>,
}

/// Request payload for `SYNC (21)` (`t1h.java:303`).
/// Never sets `resetContacts: true` by default.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SyncAddressBookRequest {
    #[serde(rename = "contactList", default)]
    pub contact_list: BTreeMap<String, Vec<String>>,
    #[serde(
        rename = "resetContacts",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub reset_contacts: Option<bool>,
}

/// Response payload for `SYNC (21)` (lenient container).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct SyncAddressBookResponse {
    #[serde(default, deserialize_with = "lenient::vec_skip_invalid")]
    pub contacts: Vec<Contact>,
    #[serde(
        rename = "contactsSync",
        default,
        deserialize_with = "lenient::i64_lenient"
    )]
    pub contacts_sync: i64,
}

/// Request payload for `CHAT_PERSONAL_CONFIG (61)` (`g74.java:55`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatPersonalConfigRequest {
    #[serde(rename = "chatId")]
    pub chat_id: i64,
    #[serde(rename = "hideNonContactBar")]
    pub hide_non_contact_bar: bool,
}

/// Request payload for `CHAT_HIDE (196)` (`ru3.java:102`).
/// Does not delete chat message history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatHideRequest {
    #[serde(rename = "chatId")]
    pub chat_id: i64,
}

/// Request payload for `CHAT_SUGGEST (300)` (`hr3.java:319`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ChatSuggestRequest {
    #[serde(rename = "chatId", default, skip_serializing_if = "Option::is_none")]
    pub chat_id: Option<i64>,
    #[serde(rename = "folderId", default, skip_serializing_if = "Option::is_none")]
    pub folder_id: Option<String>,
    #[serde(rename = "userChatIds", default, skip_serializing_if = "Vec::is_empty")]
    pub user_chat_ids: Vec<i64>,
}

/// Lenient response payload for `CHAT_SUGGEST (300)`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ChatSuggestResponse {
    #[serde(default, deserialize_with = "lenient::vec_skip_invalid")]
    pub chats: Vec<Chat>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw: Option<rmpv::Value>,
}

/// Request payload for `CHAT_BOT_COMMANDS (144)` (`o1k.java:464`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatBotCommandsRequest {
    #[serde(rename = "chatId")]
    pub chat_id: i64,
}

/// Bot command menu entry (lenient).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct BotCommand {
    #[serde(default)]
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// Response payload for `CHAT_BOT_COMMANDS (144)`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ChatBotCommandsResponse {
    #[serde(default, deserialize_with = "lenient::vec_skip_invalid")]
    pub commands: Vec<BotCommand>,
}

/// Request payload for `BOT_INFO (145)` (`lc1.java:66`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotInfoRequest {
    #[serde(rename = "botId")]
    pub bot_id: i64,
}

/// Response payload for `BOT_INFO (145)` (lenient container).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct BotInfoResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commands: Option<Vec<BotCommand>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Opcode, Packet, PacketCmd};

    #[test]
    fn social_requests_roundtrip_msgpack() {
        let react = MsgReactionRequest::emoji(100, 555, "👍");
        let pkt = Packet::from_msgpack(PacketCmd::RequestOrNotif, 1, Opcode::MsgReaction, &react)
            .unwrap();
        let decoded: MsgReactionRequest = pkt.decode_msgpack().unwrap();
        assert_eq!(decoded, react);

        let search = MsgSearchRequest {
            chat_id: 0,
            query: "ping".into(),
            count: 20,
            marker: None,
        };
        let pkt =
            Packet::from_msgpack(PacketCmd::RequestOrNotif, 2, Opcode::MsgSearch, &search).unwrap();
        assert_eq!(pkt.decode_msgpack::<MsgSearchRequest>().unwrap(), search);

        let members = ChatMembersUpdateRequest::add(777, vec![10, 20], true);
        let pkt = Packet::from_msgpack(
            PacketCmd::RequestOrNotif,
            3,
            Opcode::ChatMembersUpdate,
            &members,
        )
        .unwrap();
        assert_eq!(
            pkt.decode_msgpack::<ChatMembersUpdateRequest>().unwrap(),
            members
        );

        let vote = SendVoteRequest {
            chat_id: 10,
            poll_id: 20,
            message_id: 30,
            answers_ids: vec![1, 2],
        };
        let pkt =
            Packet::from_msgpack(PacketCmd::RequestOrNotif, 4, Opcode::SendVote, &vote).unwrap();
        assert_eq!(pkt.decode_msgpack::<SendVoteRequest>().unwrap(), vote);

        let qr = AuthQrApproveRequest {
            qr_link: "https://max.ru/qr/abc".into(),
        };
        let pkt =
            Packet::from_msgpack(PacketCmd::RequestOrNotif, 5, Opcode::AuthQrApprove, &qr).unwrap();
        assert_eq!(pkt.decode_msgpack::<AuthQrApproveRequest>().unwrap(), qr);
    }

    #[test]
    fn social_responses_and_notifications_decode_leniently() {
        // SESSIONS_INFO (96)
        let sess_raw = rmpv::Value::Map(vec![(
            rmpv::Value::String("sessions".into()),
            rmpv::Value::Array(vec![rmpv::Value::Map(vec![
                (
                    rmpv::Value::String("client".into()),
                    rmpv::Value::String("MAX Android 26.44.0".into()),
                ),
                (
                    rmpv::Value::String("info".into()),
                    rmpv::Value::String("Google Pixel 8".into()),
                ),
                (
                    rmpv::Value::String("location".into()),
                    rmpv::Value::String("Moscow, Russia".into()),
                ),
                (
                    rmpv::Value::String("time".into()),
                    rmpv::Value::Integer(1_710_000_000_000i64.into()),
                ),
                (
                    rmpv::Value::String("current".into()),
                    rmpv::Value::Boolean(true),
                ),
            ])]),
        )]);
        let pkt = Packet::new(
            PacketCmd::ResponseOk,
            1,
            Opcode::SessionsInfo,
            rmp_serde::to_vec(&sess_raw).unwrap(),
        );
        let sess_resp: SessionsInfoResponse = pkt.decode_msgpack().unwrap();
        assert_eq!(sess_resp.sessions.len(), 1);
        assert!(sess_resp.sessions[0].current);

        // FOLDERS_GET (272) with numeric & string folder fields
        let folders_raw = rmpv::Value::Map(vec![
            (
                rmpv::Value::String("folderSync".into()),
                rmpv::Value::Integer(42.into()),
            ),
            (
                rmpv::Value::String("foldersOrder".into()),
                rmpv::Value::Array(vec![rmpv::Value::String("f1".into())]),
            ),
            (
                rmpv::Value::String("folders".into()),
                rmpv::Value::Array(vec![rmpv::Value::Map(vec![
                    (
                        rmpv::Value::String("id".into()),
                        rmpv::Value::String("f1".into()),
                    ),
                    (
                        rmpv::Value::String("title".into()),
                        rmpv::Value::String("Работа".into()),
                    ),
                    (
                        rmpv::Value::String("include".into()),
                        rmpv::Value::Array(vec![rmpv::Value::Integer(100.into())]),
                    ),
                    (
                        rmpv::Value::String("filters".into()),
                        rmpv::Value::Array(vec![rmpv::Value::Integer(1.into())]),
                    ),
                ])]),
            ),
        ]);
        let pkt = Packet::new(
            PacketCmd::ResponseOk,
            2,
            Opcode::FoldersGet,
            rmp_serde::to_vec(&folders_raw).unwrap(),
        );
        let folders_resp: FoldersGetResponse = pkt.decode_msgpack().unwrap();
        assert_eq!(folders_resp.folder_sync, 42);
        assert_eq!(folders_resp.folders[0].title, "Работа");
        assert_eq!(folders_resp.folders_order, vec!["f1"]);

        // VIDEO_PLAY (83) flattened top-level stream URLs + failoverHosts
        let video_raw = rmpv::Value::Map(vec![
            (
                rmpv::Value::String("MP4_720".into()),
                rmpv::Value::String("https://cdn.example/720.mp4".into()),
            ),
            (
                rmpv::Value::String("HLS".into()),
                rmpv::Value::String("https://cdn.example/master.m3u8".into()),
            ),
            (
                rmpv::Value::String("live".into()),
                rmpv::Value::Boolean(false),
            ),
            (
                rmpv::Value::String("startTime".into()),
                rmpv::Value::Integer(0.into()),
            ),
            (
                rmpv::Value::String("failoverHosts".into()),
                rmpv::Value::Array(vec![rmpv::Value::String("cdn2.example".into())]),
            ),
        ]);
        let pkt = Packet::new(
            PacketCmd::ResponseOk,
            3,
            Opcode::VideoPlay,
            rmp_serde::to_vec(&video_raw).unwrap(),
        );
        let video_resp: VideoPlayResponse = pkt.decode_msgpack().unwrap();
        assert_eq!(
            video_resp.urls.get("MP4_720").map(String::as_str),
            Some("https://cdn.example/720.mp4")
        );
        assert_eq!(video_resp.failover_hosts, vec!["cdn2.example"]);

        // CONTACT_PRESENCE (35) with integer map keys
        let pres_raw = rmpv::Value::Map(vec![
            (
                rmpv::Value::String("time".into()),
                rmpv::Value::Integer(1_710_000_000_000i64.into()),
            ),
            (
                rmpv::Value::String("presence".into()),
                rmpv::Value::Map(vec![(
                    rmpv::Value::Integer(20.into()),
                    rmpv::Value::Map(vec![
                        (
                            rmpv::Value::String("seen".into()),
                            rmpv::Value::Integer(1_710_000_000i64.into()),
                        ),
                        (
                            rmpv::Value::String("status".into()),
                            rmpv::Value::Integer(1.into()),
                        ),
                    ]),
                )]),
            ),
        ]);
        let pkt = Packet::new(
            PacketCmd::ResponseOk,
            4,
            Opcode::ContactPresence,
            rmp_serde::to_vec(&pres_raw).unwrap(),
        );
        let pres_resp: ContactPresenceResponse = pkt.decode_msgpack().unwrap();
        assert_eq!(pres_resp.presence.get(&20).unwrap().status, Some(1));
    }

    #[test]
    fn rel_140_chats_list_media_and_check_link_roundtrip() {
        let list_req = ChatsListRequest {
            marker: 1_700_000,
            count: 50,
        };
        let pkt = Packet::from_msgpack(PacketCmd::RequestOrNotif, 10, Opcode::ChatsList, &list_req)
            .unwrap();
        assert_eq!(pkt.decode_msgpack::<ChatsListRequest>().unwrap(), list_req);

        let list_resp = ChatsListResponse {
            marker: 0,
            chats: vec![Chat {
                id: 1,
                chat_type: "CHAT".into(),
                ..Default::default()
            }],
        };
        let pkt =
            Packet::from_msgpack(PacketCmd::ResponseOk, 10, Opcode::ChatsList, &list_resp).unwrap();
        assert_eq!(
            pkt.decode_msgpack::<ChatsListResponse>().unwrap(),
            list_resp
        );

        let media_req = ChatMediaRequest {
            chat_id: 77,
            post_id: Some(9),
            message_id: Some(500),
            attach_types: vec!["PHOTO".into(), "VIDEO".into()],
            forward: Some(10),
            backward: Some(10),
        };
        let pkt =
            Packet::from_msgpack(PacketCmd::RequestOrNotif, 11, Opcode::ChatMedia, &media_req)
                .unwrap();
        assert_eq!(pkt.decode_msgpack::<ChatMediaRequest>().unwrap(), media_req);

        let media_resp = ChatMediaResponse {
            messages: vec![],
            pos: 2,
            total: 5,
            forward: 100,
            backward: 200,
        };
        let pkt = Packet::from_msgpack(PacketCmd::ResponseOk, 11, Opcode::ChatMedia, &media_resp)
            .unwrap();
        assert_eq!(
            pkt.decode_msgpack::<ChatMediaResponse>().unwrap(),
            media_resp
        );

        let check_req = ChatCheckLinkRequest {
            link: "my_channel".into(),
            link_type: ChatCheckLinkType::Channel,
        };
        let pkt = Packet::from_msgpack(
            PacketCmd::RequestOrNotif,
            12,
            Opcode::ChatCheckLink,
            &check_req,
        )
        .unwrap();
        let val = pkt.decode_value().unwrap();
        assert!(val
            .as_map()
            .unwrap()
            .iter()
            .any(|(k, v)| k.as_str() == Some("linkType") && v.as_str() == Some("CHANNEL")));
        assert_eq!(
            pkt.decode_msgpack::<ChatCheckLinkRequest>().unwrap(),
            check_req
        );
    }
}
