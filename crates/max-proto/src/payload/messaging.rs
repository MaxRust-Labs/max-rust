use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::payload::types::{
    lenient, Chat, Contact, DelayedAttributes, Message, MessageElement, OutgoingAttach, Profile,
};

/// Response payload for `LOGIN (19)` (`r4f.java:477-1025`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct LoginResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<Profile>,
    #[serde(default, deserialize_with = "lenient::null_default")]
    pub chats: Vec<Chat>,
    #[serde(default, deserialize_with = "lenient::null_default")]
    pub contacts: Vec<Contact>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    #[serde(default, deserialize_with = "lenient::i64_lenient")]
    pub time: i64,
    #[serde(default, deserialize_with = "lenient::i64_map")]
    pub messages: BTreeMap<i64, Vec<Message>>,
    #[serde(
        rename = "chatMarker",
        default,
        deserialize_with = "lenient::opt_i64_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub chat_marker: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updates: Option<rmpv::Value>,
    #[serde(
        rename = "videoChatHistory",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub video_chat_history: Option<rmpv::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config: Option<rmpv::Value>,
}

/// Request payload for `CONTACT_INFO (32)` (`bl3.java:427`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContactInfoRequest {
    #[serde(rename = "contactIds")]
    pub contact_ids: Vec<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat_id: Option<i64>,
}

/// Response payload for `CONTACT_INFO (32)` (`wdl.java:165`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ContactInfoResponse {
    #[serde(default, deserialize_with = "lenient::null_default")]
    pub contacts: Vec<Contact>,
}

/// Request payload for `CHAT_HISTORY (49)` (`bl3.java:524`, `qo3.java:152`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatHistoryRequest {
    #[serde(rename = "chatId")]
    pub chat_id: i64,
    pub from: i64,
    pub forward: i32,
    #[serde(rename = "forwardTime")]
    pub forward_time: i64,
    pub backward: i32,
    #[serde(rename = "backwardTime")]
    pub backward_time: i64,
    #[serde(rename = "getChat")]
    pub get_chat: bool,
    #[serde(rename = "getMessages")]
    pub get_messages: bool,
    #[serde(rename = "itemType")]
    pub item_type: String,
    pub interactive: bool,
}

impl ChatHistoryRequest {
    pub fn new(chat_id: i64, from_ms: i64, backward: i32, forward: i32) -> Self {
        Self {
            chat_id,
            from: from_ms,
            forward,
            forward_time: 0,
            backward,
            backward_time: 0,
            get_chat: false,
            get_messages: true,
            item_type: "REGULAR".to_owned(),
            interactive: true,
        }
    }
}

/// Response payload for `CHAT_HISTORY (49)` (`ro3.java`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ChatHistoryResponse {
    #[serde(default, deserialize_with = "lenient::null_default")]
    pub messages: Vec<Message>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat: Option<Chat>,
    #[serde(
        rename = "messageIds",
        default,
        deserialize_with = "lenient::vec_i64_lenient"
    )]
    pub message_ids: Vec<i64>,
}

/// Request payload for `CHAT_MARK (50)` (`fs3.java:256`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMarkRequest {
    #[serde(rename = "chatId")]
    pub chat_id: i64,
    pub mark: i64,
    #[serde(rename = "messageId", default, skip_serializing_if = "Option::is_none")]
    pub message_id: Option<i64>,
    #[serde(rename = "type")]
    pub mark_type: String,
}

impl ChatMarkRequest {
    pub fn read_message(chat_id: i64, mark: i64, message_id: Option<i64>) -> Self {
        Self {
            chat_id,
            mark,
            message_id,
            mark_type: "READ_MESSAGE".to_owned(),
        }
    }

    pub fn set_as_unread(chat_id: i64, mark: i64, message_id: Option<i64>) -> Self {
        Self {
            chat_id,
            mark,
            message_id,
            mark_type: "SET_AS_UNREAD".to_owned(),
        }
    }
}

/// Response payload for `CHAT_MARK (50)` (`v37.java:1015`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ChatMarkResponse {
    #[serde(default, deserialize_with = "lenient::i64_lenient")]
    pub mark: i64,
    #[serde(default, deserialize_with = "lenient::null_default")]
    pub unread: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub success: Option<bool>,
}

/// Reply / Forward reference inside outgoing `MSG_SEND (64)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutgoingMessageLink {
    #[serde(rename = "type")]
    pub link_type: String,
    #[serde(rename = "chatId", default, skip_serializing_if = "Option::is_none")]
    pub chat_id: Option<i64>,
    #[serde(rename = "messageId")]
    pub message_id: i64,
}

/// Outgoing message body inside `MSG_SEND (64)` (`jje.java`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OutgoingMessage {
    pub cid: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(rename = "detectShare")]
    pub detect_share: bool,
    #[serde(rename = "isLive")]
    pub is_live: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<OutgoingMessageLink>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attaches: Vec<rmpv::Value>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub elements: Vec<MessageElement>,
    #[serde(
        rename = "delayedAttributes",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub delayed_attributes: Option<DelayedAttributes>,
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    pub msg_type: Option<String>,
}

/// Request payload for `MSG_SEND (64)` (`ru5.java:273`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MsgSendRequest {
    #[serde(rename = "chatId", default, skip_serializing_if = "Option::is_none")]
    pub chat_id: Option<i64>,
    #[serde(rename = "postId", default, skip_serializing_if = "Option::is_none")]
    pub post_id: Option<i64>,
    #[serde(rename = "userId", default, skip_serializing_if = "Option::is_none")]
    pub user_id: Option<i64>,
    pub message: OutgoingMessage,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notify: Option<bool>,
    #[serde(rename = "senderId", default, skip_serializing_if = "Option::is_none")]
    pub sender_id: Option<i64>,
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    pub msg_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub silent: Option<bool>,
}

impl MsgSendRequest {
    pub fn text(
        chat_id: i64,
        user_id: Option<i64>,
        cid: i64,
        text: String,
        reply_to_message_id: Option<i64>,
    ) -> Self {
        let wire_chat_id = if chat_id != 0 { Some(chat_id) } else { None };
        let link = reply_to_message_id.map(|message_id| OutgoingMessageLink {
            link_type: "REPLY".to_owned(),
            chat_id: wire_chat_id,
            message_id,
        });
        Self {
            chat_id: wire_chat_id,
            post_id: None,
            user_id,
            message: OutgoingMessage {
                cid,
                text: Some(text),
                detect_share: true,
                is_live: false,
                link,
                attaches: Vec::new(),
                elements: Vec::new(),
                delayed_attributes: None,
                msg_type: None,
            },
            notify: Some(true),
            sender_id: None,
            msg_type: None,
            silent: None,
        }
    }

    pub fn forward(
        chat_id: i64,
        user_id: Option<i64>,
        cid: i64,
        from_chat_id: i64,
        message_id: i64,
        text: Option<String>,
    ) -> Self {
        let wire_chat_id = if chat_id != 0 { Some(chat_id) } else { None };
        let wire_from_chat_id = if from_chat_id != 0 {
            Some(from_chat_id)
        } else {
            None
        };
        Self {
            chat_id: wire_chat_id,
            post_id: None,
            user_id,
            message: OutgoingMessage {
                cid,
                text,
                detect_share: true,
                is_live: false,
                link: Some(OutgoingMessageLink {
                    link_type: "FORWARD".to_owned(),
                    chat_id: wire_from_chat_id,
                    message_id,
                }),
                attaches: Vec::new(),
                elements: Vec::new(),
                delayed_attributes: None,
                msg_type: None,
            },
            notify: Some(true),
            sender_id: None,
            msg_type: None,
            silent: None,
        }
    }

    pub fn with_elements(mut self, elements: Vec<MessageElement>) -> Self {
        self.message.elements = elements;
        self
    }

    pub fn with_attaches(mut self, attaches: Vec<rmpv::Value>) -> Self {
        self.message.attaches = attaches;
        self
    }

    pub fn with_outgoing_attaches(mut self, attaches: Vec<OutgoingAttach>) -> Self {
        self.message.attaches = attaches.into_iter().map(|a| a.to_value()).collect();
        self
    }

    pub fn add_attach(mut self, attach: OutgoingAttach) -> Self {
        self.message.attaches.push(attach.to_value());
        self
    }

    pub fn with_delayed(mut self, delayed: DelayedAttributes) -> Self {
        self.message.delayed_attributes = Some(delayed);
        self
    }

    pub fn schedule_at(self, time_to_fire_ms: i64, notify_sender: bool) -> Self {
        self.with_delayed(DelayedAttributes {
            time_to_fire: time_to_fire_ms,
            notify_sender,
        })
    }

    pub fn with_post_id(mut self, post_id: i64) -> Self {
        self.post_id = Some(post_id);
        self
    }

    pub fn silent(mut self, silent: bool) -> Self {
        self.silent = Some(silent);
        if silent {
            self.notify = Some(false);
        }
        self
    }
}

/// Response payload for `MSG_SEND (64)` (`rxc.java`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct MsgSendResponse {
    #[serde(rename = "chatId", default, deserialize_with = "lenient::i64_lenient")]
    pub chat_id: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<Message>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat: Option<Chat>,
    #[serde(default, deserialize_with = "lenient::null_default")]
    pub unread: i32,
    #[serde(default, deserialize_with = "lenient::i64_lenient")]
    pub mark: i64,
}

/// Request payload for `MSG_TYPING (65)` (`wb1.java:77`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MsgTypingRequest {
    #[serde(rename = "chatId")]
    pub chat_id: i64,
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    pub typing_type: Option<String>,
}

/// Request payload for `MSG_DELETE (66)` (`ck5.java:250`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MsgDeleteRequest {
    #[serde(rename = "chatId")]
    pub chat_id: i64,
    #[serde(rename = "messageIds")]
    pub message_ids: Vec<i64>,
    #[serde(rename = "forMe")]
    pub for_me: bool,
    #[serde(rename = "itemType")]
    pub item_type: String,
}

impl MsgDeleteRequest {
    pub fn regular(chat_id: i64, message_ids: Vec<i64>, for_me: bool) -> Self {
        Self {
            chat_id,
            message_ids,
            for_me,
            item_type: "REGULAR".to_owned(),
        }
    }
}

/// Response payload for `MSG_DELETE (66)` (`gvc.java`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MsgDeleteResponse {
    #[serde(rename = "chatId", default, deserialize_with = "lenient::i64_lenient")]
    pub chat_id: i64,
    #[serde(
        rename = "messageIds",
        default,
        deserialize_with = "lenient::vec_i64_lenient"
    )]
    pub message_ids: Vec<i64>,
    #[serde(
        rename = "postId",
        default,
        deserialize_with = "lenient::opt_i64_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub post_id: Option<i64>,
}

/// Request payload for `MSG_EDIT (67)` (`ru5.java:187`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MsgEditRequest {
    #[serde(rename = "chatId")]
    pub chat_id: i64,
    #[serde(rename = "postId", default, skip_serializing_if = "Option::is_none")]
    pub post_id: Option<i64>,
    #[serde(rename = "messageId")]
    pub message_id: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<rmpv::Value>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub elements: Vec<MessageElement>,
    #[serde(
        rename = "delayedAttributes",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub delayed_attributes: Option<DelayedAttributes>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub silent: Option<bool>,
}

impl MsgEditRequest {
    pub fn text(chat_id: i64, message_id: i64, text: String) -> Self {
        Self {
            chat_id,
            post_id: None,
            message_id,
            text: Some(text),
            attachments: Vec::new(),
            elements: Vec::new(),
            delayed_attributes: None,
            silent: None,
        }
    }

    pub fn with_delayed(mut self, delayed: DelayedAttributes) -> Self {
        self.delayed_attributes = Some(delayed);
        self
    }

    pub fn silent(mut self, silent: bool) -> Self {
        self.silent = Some(silent);
        self
    }
}

/// Server push payload for `NOTIF_MSG_DELAYED (154)` (`gvj.java:181` / `chp.java:8`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct NotifMsgDelayed {
    #[serde(rename = "chatId", default, deserialize_with = "lenient::i64_lenient")]
    pub chat_id: i64,
    #[serde(rename = "userId", default, deserialize_with = "lenient::i64_lenient")]
    pub user_id: i64,
    #[serde(
        rename = "updateTypeId",
        default,
        deserialize_with = "lenient::opt_i32_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub update_type_id: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<Message>,
    #[serde(
        rename = "messageIds",
        default,
        deserialize_with = "lenient::vec_i64_lenient"
    )]
    pub message_ids: Vec<i64>,
    #[serde(
        rename = "lastDelayedUpdateTime",
        default,
        deserialize_with = "lenient::opt_i64_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub last_delayed_update_time: Option<i64>,
}

/// Response payload for `MSG_EDIT (67)` (`svc.java`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct MsgEditResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<Message>,
}

/// Server push payload for `NOTIF_MESSAGE (128)` (`kgd.java`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct NotifMessage {
    #[serde(rename = "chatId", default, deserialize_with = "lenient::i64_lenient")]
    pub chat_id: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat: Option<Chat>,
    #[serde(
        rename = "postId",
        default,
        deserialize_with = "lenient::opt_i64_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub post_id: Option<i64>,
    #[serde(default, deserialize_with = "lenient::null_default")]
    pub message: Message,
    #[serde(default, deserialize_with = "lenient::null_default")]
    pub invisible: bool,
    #[serde(
        rename = "prevMessageId",
        default,
        deserialize_with = "lenient::opt_i64_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub prev_message_id: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ttl: Option<rmpv::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unread: Option<i32>,
    #[serde(
        default,
        deserialize_with = "lenient::opt_i64_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub mark: Option<i64>,
}

impl NotifMessage {
    /// Build the mandatory client ACK payload (`zkg.java:251-264`).
    pub fn to_ack(&self) -> NotifMessageAck {
        let chat_type = self.chat.as_ref().and_then(|c| {
            if c.chat_type == "CHAT" {
                Some("GROUP_CHAT".to_owned())
            } else {
                None
            }
        });
        NotifMessageAck {
            chat_id: self.chat_id,
            message_id: self.message.id,
            post_id: self.post_id.filter(|&p| p != 0),
            chat_type,
        }
    }
}

/// Mandatory client ACK (`cmd = 1`, same `seq`, `opcode = 128`) for `NOTIF_MESSAGE` (`zkg.java:251-264`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotifMessageAck {
    #[serde(rename = "chatId")]
    pub chat_id: i64,
    #[serde(rename = "messageId")]
    pub message_id: i64,
    #[serde(rename = "postId", default, skip_serializing_if = "Option::is_none")]
    pub post_id: Option<i64>,
    #[serde(rename = "chatType", default, skip_serializing_if = "Option::is_none")]
    pub chat_type: Option<String>,
}

/// Server push payload for `NOTIF_TYPING (129)` (`mhd.java`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct NotifTyping {
    #[serde(rename = "chatId", default, deserialize_with = "lenient::i64_lenient")]
    pub chat_id: i64,
    #[serde(rename = "userId", default, deserialize_with = "lenient::i64_lenient")]
    pub user_id: i64,
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    pub typing_type: Option<String>,
}

/// Server push payload for `NOTIF_MARK (130)` (`r4f.java:1030`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct NotifMark {
    #[serde(rename = "chatId", default, deserialize_with = "lenient::i64_lenient")]
    pub chat_id: i64,
    #[serde(rename = "userId", default, deserialize_with = "lenient::i64_lenient")]
    pub user_id: i64,
    #[serde(default, deserialize_with = "lenient::i64_lenient")]
    pub mark: i64,
    #[serde(default, deserialize_with = "lenient::null_default")]
    pub unread: i32,
}

/// Server push payload for `NOTIF_CHAT (135)` (`ffd.java`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct NotifChat {
    #[serde(default, deserialize_with = "lenient::null_default")]
    pub chat: Chat,
}

/// Server push payload for `NOTIF_MSG_DELETE (142)` (`wdl.java:603`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct NotifMsgDelete {
    #[serde(
        rename = "chat",
        alias = "chatId",
        default,
        deserialize_with = "lenient::chat_id_or_map"
    )]
    pub chat_id: i64,
    #[serde(
        rename = "postId",
        default,
        deserialize_with = "lenient::opt_i64_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub post_id: Option<i64>,
    #[serde(
        rename = "messageIds",
        default,
        deserialize_with = "lenient::vec_i64_lenient"
    )]
    pub message_ids: Vec<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ttl: Option<rmpv::Value>,
}

/// Request payload for `MSG_GET (71)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MsgGetRequest {
    #[serde(rename = "chatId")]
    pub chat_id: i64,
    #[serde(rename = "messageIds")]
    pub message_ids: Vec<i64>,
}

/// Response payload for `MSG_GET (71)`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct MsgGetResponse {
    #[serde(default, deserialize_with = "lenient::vec_skip_invalid")]
    pub messages: Vec<Message>,
}

/// Response payload for `GET_LAST_MENTIONS (127)` (`a79.java:23`, `ut5.java:18`).
///
/// The outgoing request constructor for opcode `127` is not yet confirmed in
/// decompiled `26.45.0` / `26.44.1`, so only the response decoder is provided.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct GetLastMentionsResponse {
    #[serde(default, deserialize_with = "lenient::vec_skip_invalid")]
    pub mentions: Vec<Message>,
}

/// Request payload for `LINK_INFO (89)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkInfoRequest {
    pub link: String,
}

/// Response payload for `LINK_INFO (89)`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct LinkInfoResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat: Option<Chat>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contact: Option<Contact>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<Message>,
    #[serde(
        rename = "chatId",
        default,
        deserialize_with = "lenient::opt_i64_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub chat_id: Option<i64>,
    #[serde(
        rename = "stickerSetId",
        default,
        deserialize_with = "lenient::opt_i64_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub sticker_set_id: Option<i64>,
    #[serde(
        rename = "startParam",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub start_param: Option<String>,
}

/// Request payload for `MSG_SEND_CALLBACK (118)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MsgSendCallbackRequest {
    #[serde(rename = "chatId")]
    pub chat_id: i64,
    #[serde(rename = "messageId")]
    pub message_id: i64,
    #[serde(rename = "callbackId")]
    pub callback_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payload: Option<String>,
    #[serde(
        rename = "isCountdown",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub is_countdown: Option<bool>,
}

/// Response payload for `MSG_SEND_CALLBACK (118)`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct MsgSendCallbackResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<Message>,
    #[serde(
        rename = "callbackAnswer",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub callback_answer: Option<String>,
}

/// Server push payload for `NOTIF_CALLBACK_ANSWER (143)`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct NotifCallbackAnswer {
    #[serde(
        rename = "callbackId",
        default,
        deserialize_with = "lenient::null_default"
    )]
    pub callback_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

/// Server push payload for `NOTIF_MSG_DELETE_RANGE (140)` (`dtd.java:18`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct NotifMsgDeleteRange {
    #[serde(
        rename = "startTime",
        default,
        deserialize_with = "lenient::i64_lenient"
    )]
    pub start_time: i64,
    #[serde(rename = "endTime", default, deserialize_with = "lenient::i64_lenient")]
    pub end_time: i64,
    #[serde(rename = "postId", default, deserialize_with = "lenient::i64_lenient")]
    pub post_id: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat: Option<Chat>,
}

impl NotifMsgDeleteRange {
    pub fn chat_id(&self) -> Option<i64> {
        self.chat.as_ref().map(|c| c.id)
    }

    pub fn is_comment_thread(&self) -> bool {
        self.post_id != 0
    }
}

/// Server push payload for `NOTIF_ATTACH (136)` (`zqd.java:36`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct NotifAttach {
    #[serde(rename = "audioId", default, deserialize_with = "lenient::i64_lenient")]
    pub audio_id: i64,
    #[serde(rename = "videoId", default, deserialize_with = "lenient::i64_lenient")]
    pub video_id: i64,
    #[serde(rename = "fileId", default, deserialize_with = "lenient::i64_lenient")]
    pub file_id: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl NotifAttach {
    pub fn is_error(&self) -> bool {
        self.error.as_deref().is_some_and(|e| !e.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::payload::types::{ContactName, MessageAttach, MessageLink};
    use crate::{Opcode, Packet, PacketCmd};

    #[test]
    fn typing_event_ignores_unknown_nested_fields() {
        #[derive(Serialize)]
        struct FutureMetadata {
            indicator: bool,
        }

        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct FutureTypingEvent {
            chat_id: i64,
            user_id: i64,
            #[serde(rename = "type")]
            typing_type: &'static str,
            extra: FutureMetadata,
        }

        let event = FutureTypingEvent {
            chat_id: 42,
            user_id: 7,
            typing_type: "typing",
            extra: FutureMetadata { indicator: true },
        };
        let encoded = rmp_serde::to_vec_named(&event).unwrap();
        let decoded: NotifTyping = rmp_serde::from_slice(&encoded).unwrap();
        assert_eq!(
            decoded,
            NotifTyping {
                chat_id: 42,
                user_id: 7,
                typing_type: Some("typing".into()),
            }
        );
    }

    #[test]
    fn messaging_requests_roundtrip_msgpack() {
        let hist = ChatHistoryRequest::new(100, 1_700_000_000_000, 40, 0);
        let pkt =
            Packet::from_msgpack(PacketCmd::RequestOrNotif, 1, Opcode::ChatHistory, &hist).unwrap();
        let decoded: ChatHistoryRequest = pkt.decode_msgpack().unwrap();
        assert_eq!(decoded, hist);

        // Plain text send
        let send_plain = MsgSendRequest::text(100, None, 12345, "Привет!".into(), None);
        let pkt = Packet::from_msgpack(PacketCmd::RequestOrNotif, 2, Opcode::MsgSend, &send_plain)
            .unwrap();
        let decoded: MsgSendRequest = pkt.decode_msgpack().unwrap();
        assert_eq!(decoded, send_plain);
        assert_eq!(decoded.chat_id, Some(100));
        assert_eq!(decoded.user_id, None);

        // Reply send
        let send_reply = MsgSendRequest::text(100, None, 12346, "Ответ".into(), Some(999));
        let pkt = Packet::from_msgpack(PacketCmd::RequestOrNotif, 3, Opcode::MsgSend, &send_reply)
            .unwrap();
        let decoded: MsgSendRequest = pkt.decode_msgpack().unwrap();
        assert_eq!(decoded, send_reply);
        assert_eq!(decoded.message.link.as_ref().unwrap().link_type, "REPLY");
        assert_eq!(decoded.message.link.as_ref().unwrap().message_id, 999);

        // Saved messages send (chatId omitted when 0, userId provided)
        let send_saved = MsgSendRequest::text(0, Some(777), 12347, "Заметка".into(), None);
        let pkt = Packet::from_msgpack(PacketCmd::RequestOrNotif, 4, Opcode::MsgSend, &send_saved)
            .unwrap();
        let val = pkt.decode_value().unwrap();
        let map = val.as_map().unwrap();
        assert!(
            !map.iter().any(|(k, _)| k.as_str() == Some("chatId")),
            "chatId must be omitted when 0"
        );
        assert!(map
            .iter()
            .any(|(k, v)| k.as_str() == Some("userId") && v.as_i64() == Some(777)));
        let decoded: MsgSendRequest = pkt.decode_msgpack().unwrap();
        assert_eq!(decoded, send_saved);

        // ChatMark
        let mark = ChatMarkRequest::read_message(100, 1_700_000_000_500, Some(999));
        let pkt =
            Packet::from_msgpack(PacketCmd::RequestOrNotif, 5, Opcode::ChatMark, &mark).unwrap();
        let decoded: ChatMarkRequest = pkt.decode_msgpack().unwrap();
        assert_eq!(decoded, mark);

        // ContactInfo
        let ci = ContactInfoRequest {
            contact_ids: vec![1, 2, 3],
            chat_id: Some(100),
        };
        let pkt =
            Packet::from_msgpack(PacketCmd::RequestOrNotif, 6, Opcode::ContactInfo, &ci).unwrap();
        let decoded: ContactInfoRequest = pkt.decode_msgpack().unwrap();
        assert_eq!(decoded, ci);

        // MsgEdit
        let edit = MsgEditRequest::text(100, 999, "Отредактировано".into());
        let pkt =
            Packet::from_msgpack(PacketCmd::RequestOrNotif, 7, Opcode::MsgEdit, &edit).unwrap();
        let decoded: MsgEditRequest = pkt.decode_msgpack().unwrap();
        assert_eq!(decoded, edit);

        // MsgDelete
        let del = MsgDeleteRequest::regular(100, vec![999, 1000], false);
        let pkt =
            Packet::from_msgpack(PacketCmd::RequestOrNotif, 8, Opcode::MsgDelete, &del).unwrap();
        let decoded: MsgDeleteRequest = pkt.decode_msgpack().unwrap();
        assert_eq!(decoded, del);

        // NotifMessageAck
        let ack = NotifMessageAck {
            chat_id: 100,
            message_id: 555,
            post_id: None,
            chat_type: Some("GROUP_CHAT".into()),
        };
        let pkt =
            Packet::from_msgpack(PacketCmd::ResponseOk, 9, Opcode::NotifMessage, &ack).unwrap();
        let decoded: NotifMessageAck = pkt.decode_msgpack().unwrap();
        assert_eq!(decoded, ack);

        // MsgGet / LinkInfo / MsgSendCallback + OutgoingAttach
        let send_attach = MsgSendRequest::text(100, None, 12348, String::new(), None)
            .with_outgoing_attaches(vec![OutgoingAttach::photo("ptok")]);
        let pkt =
            Packet::from_msgpack(PacketCmd::RequestOrNotif, 10, Opcode::MsgSend, &send_attach)
                .unwrap();
        let decoded: MsgSendRequest = pkt.decode_msgpack().unwrap();
        assert_eq!(decoded.message.attaches.len(), 1);

        let msg_get = MsgGetRequest {
            chat_id: 100,
            message_ids: vec![1, 2, 3],
        };
        let pkt =
            Packet::from_msgpack(PacketCmd::RequestOrNotif, 11, Opcode::MsgGet, &msg_get).unwrap();
        assert_eq!(pkt.decode_msgpack::<MsgGetRequest>().unwrap(), msg_get);

        let link_info = LinkInfoRequest {
            link: "https://max.ru/join/abc".into(),
        };
        let pkt = Packet::from_msgpack(PacketCmd::RequestOrNotif, 12, Opcode::LinkInfo, &link_info)
            .unwrap();
        assert_eq!(pkt.decode_msgpack::<LinkInfoRequest>().unwrap(), link_info);

        let cb = MsgSendCallbackRequest {
            chat_id: 100,
            message_id: 555,
            callback_id: "cb_1".into(),
            payload: Some("btn_ok".into()),
            is_countdown: None,
        };
        let pkt = Packet::from_msgpack(PacketCmd::RequestOrNotif, 13, Opcode::MsgSendCallback, &cb)
            .unwrap();
        assert_eq!(pkt.decode_msgpack::<MsgSendCallbackRequest>().unwrap(), cb);
    }

    #[test]
    fn rel_140_notif_delete_range_and_notif_attach_decode_leniently() {
        let raw_range = rmpv::Value::Map(vec![
            (
                rmpv::Value::String("startTime".into()),
                rmpv::Value::Integer(1_000i64.into()),
            ),
            (
                rmpv::Value::String("endTime".into()),
                rmpv::Value::Integer(2_000i64.into()),
            ),
            (
                rmpv::Value::String("postId".into()),
                rmpv::Value::Integer(0i64.into()),
            ),
            (
                rmpv::Value::String("chat".into()),
                rmpv::Value::Map(vec![
                    (
                        rmpv::Value::String("id".into()),
                        rmpv::Value::Integer(77i64.into()),
                    ),
                    (
                        rmpv::Value::String("type".into()),
                        rmpv::Value::String("CHAT".into()),
                    ),
                ]),
            ),
            (
                rmpv::Value::String("unknownExtra".into()),
                rmpv::Value::Boolean(true),
            ),
        ]);
        let bytes = rmp_serde::to_vec_named(&raw_range).unwrap();
        let decoded: NotifMsgDeleteRange = rmp_serde::from_slice(&bytes).unwrap();
        assert_eq!(decoded.start_time, 1_000);
        assert_eq!(decoded.end_time, 2_000);
        assert_eq!(decoded.post_id, 0);
        assert_eq!(decoded.chat_id(), Some(77));
        assert!(!decoded.is_comment_thread());

        let attach_ok = NotifAttach {
            audio_id: 11,
            video_id: 0,
            file_id: 0,
            error: None,
        };
        let pkt = Packet::from_msgpack(
            PacketCmd::RequestOrNotif,
            14,
            Opcode::NotifAttach,
            &attach_ok,
        )
        .unwrap();
        let decoded_attach: NotifAttach = pkt.decode_msgpack().unwrap();
        assert_eq!(decoded_attach, attach_ok);
        assert!(!decoded_attach.is_error());

        let attach_err = NotifAttach {
            audio_id: 0,
            video_id: 22,
            file_id: 0,
            error: Some("transcode.failed".into()),
        };
        let pkt = Packet::from_msgpack(
            PacketCmd::RequestOrNotif,
            15,
            Opcode::NotifAttach,
            &attach_err,
        )
        .unwrap();
        let decoded_err: NotifAttach = pkt.decode_msgpack().unwrap();
        assert_eq!(decoded_err, attach_err);
        assert!(decoded_err.is_error());
    }

    #[test]
    fn decode_realistic_login_response_with_integer_and_string_map_keys() {
        // Construct a raw rmpv::Value mirroring real MAX server output (including integer map keys,
        // unknown extra fields, and explicit null fields).
        let raw = rmpv::Value::Map(vec![
            (
                rmpv::Value::String("token".into()),
                rmpv::Value::String("refreshed_tok".into()),
            ),
            (
                rmpv::Value::String("time".into()),
                rmpv::Value::Integer(1_710_000_000_000i64.into()),
            ),
            (
                rmpv::Value::String("profile".into()),
                rmpv::Value::Map(vec![
                    (
                        rmpv::Value::String("contact".into()),
                        rmpv::Value::Map(vec![
                            (
                                rmpv::Value::String("id".into()),
                                rmpv::Value::Integer(10i64.into()),
                            ),
                            (
                                rmpv::Value::String("names".into()),
                                rmpv::Value::Array(vec![rmpv::Value::Map(vec![
                                    (
                                        rmpv::Value::String("firstName".into()),
                                        rmpv::Value::String("Степан".into()),
                                    ),
                                    (
                                        rmpv::Value::String("type".into()),
                                        rmpv::Value::String("ONEME".into()),
                                    ),
                                ])]),
                            ),
                        ]),
                    ),
                    (
                        rmpv::Value::String("profileOptions".into()),
                        rmpv::Value::Array(vec![rmpv::Value::Integer(1i64.into())]),
                    ),
                ]),
            ),
            (
                rmpv::Value::String("chats".into()),
                rmpv::Value::Array(vec![rmpv::Value::Map(vec![
                    (
                        rmpv::Value::String("id".into()),
                        rmpv::Value::Integer(500i64.into()),
                    ),
                    (
                        rmpv::Value::String("type".into()),
                        rmpv::Value::String("DIALOG".into()),
                    ),
                    (
                        rmpv::Value::String("participants".into()),
                        rmpv::Value::Map(vec![
                            (
                                rmpv::Value::Integer(10i64.into()),
                                rmpv::Value::Integer(1_710_000_000_100i64.into()),
                            ),
                            (
                                rmpv::Value::Integer(20i64.into()),
                                rmpv::Value::Integer(1_710_000_000_200i64.into()),
                            ),
                        ]),
                    ),
                    (
                        rmpv::Value::String("newMessages".into()),
                        rmpv::Value::Integer(2i64.into()),
                    ),
                    (rmpv::Value::String("options".into()), rmpv::Value::Nil),
                    (
                        rmpv::Value::String("unknownServerField".into()),
                        rmpv::Value::Boolean(true),
                    ),
                ])]),
            ),
            (
                rmpv::Value::String("messages".into()),
                rmpv::Value::Map(vec![(
                    rmpv::Value::Integer(500i64.into()),
                    rmpv::Value::Array(vec![rmpv::Value::Map(vec![
                        (
                            rmpv::Value::String("id".into()),
                            rmpv::Value::Integer(9001i64.into()),
                        ),
                        (
                            rmpv::Value::String("sender".into()),
                            rmpv::Value::Integer(20i64.into()),
                        ),
                        (
                            rmpv::Value::String("time".into()),
                            rmpv::Value::Integer(1_710_000_000_050i64.into()),
                        ),
                        (
                            rmpv::Value::String("text".into()),
                            rmpv::Value::String("Привет!".into()),
                        ),
                        (
                            rmpv::Value::String("attaches".into()),
                            rmpv::Value::Array(vec![rmpv::Value::Map(vec![
                                (
                                    rmpv::Value::String("_type".into()),
                                    rmpv::Value::String("PHOTO".into()),
                                ),
                                (
                                    rmpv::Value::String("width".into()),
                                    rmpv::Value::Integer(800i64.into()),
                                ),
                                (
                                    rmpv::Value::String("height".into()),
                                    rmpv::Value::Integer(600i64.into()),
                                ),
                            ])]),
                        ),
                        (
                            rmpv::Value::String("link".into()),
                            rmpv::Value::Map(vec![
                                (
                                    rmpv::Value::String("type".into()),
                                    rmpv::Value::String("REPLY".into()),
                                ),
                                (
                                    rmpv::Value::String("chatId".into()),
                                    rmpv::Value::Integer(500i64.into()),
                                ),
                                (
                                    rmpv::Value::String("message".into()),
                                    rmpv::Value::Map(vec![
                                        (
                                            rmpv::Value::String("id".into()),
                                            rmpv::Value::Integer(9000i64.into()),
                                        ),
                                        (
                                            rmpv::Value::String("text".into()),
                                            rmpv::Value::String("Оригинал".into()),
                                        ),
                                    ]),
                                ),
                            ]),
                        ),
                    ])]),
                )]),
            ),
        ]);

        let bytes = rmp_serde::to_vec(&raw).unwrap();
        let pkt = Packet::new(PacketCmd::ResponseOk, 1, Opcode::Login, bytes);
        let resp: LoginResponse = pkt.decode_msgpack().unwrap();

        assert_eq!(resp.token.as_deref(), Some("refreshed_tok"));
        assert_eq!(resp.time, 1_710_000_000_000);
        assert_eq!(
            resp.profile.as_ref().unwrap().contact.display_name(),
            "Степан"
        );
        assert_eq!(resp.chats.len(), 1);
        assert_eq!(
            resp.chats[0].participants.get(&20),
            Some(&1_710_000_000_200)
        );
        assert_eq!(resp.chats[0].new_messages, 2);

        let chat_msgs = resp.messages.get(&500).unwrap();
        assert_eq!(chat_msgs.len(), 1);
        assert_eq!(chat_msgs[0].attaches[0].badge(), "[Фото 800x600]");
        assert_eq!(
            chat_msgs[0]
                .link
                .as_ref()
                .unwrap()
                .message
                .as_ref()
                .unwrap()
                .text,
            "Оригинал"
        );
    }

    #[test]
    fn decode_notifications_and_responses() {
        let notif_msg = NotifMessage {
            chat_id: 500,
            chat: Some(Chat {
                id: 500,
                chat_type: "CHAT".into(),
                ..Default::default()
            }),
            post_id: Some(0),
            message: Message {
                id: 1234,
                sender: 20,
                time: 1_710_000_001_000,
                text: "Входящее".into(),
                attaches: vec![MessageAttach {
                    attach_type: "STICKER".into(),
                    ..Default::default()
                }],
                link: Some(MessageLink {
                    link_type: "REPLY".into(),
                    chat_id: Some(500),
                    message_id: Some(1200),
                    message: None,
                }),
                ..Default::default()
            },
            unread: Some(1),
            ..Default::default()
        };
        let pkt = Packet::from_msgpack(
            PacketCmd::RequestOrNotif,
            77,
            Opcode::NotifMessage,
            &notif_msg,
        )
        .unwrap();
        let decoded: NotifMessage = pkt.decode_msgpack().unwrap();
        assert_eq!(decoded, notif_msg);
        let ack = decoded.to_ack();
        assert_eq!(ack.chat_id, 500);
        assert_eq!(ack.message_id, 1234);
        assert_eq!(ack.post_id, None); // 0 omitted
        assert_eq!(ack.chat_type.as_deref(), Some("GROUP_CHAT"));

        // Forward + elements + silent builder
        let fwd = MsgSendRequest::forward(500, None, 9876, 100, 42, Some("Пересылаю".into()))
            .with_elements(vec![MessageElement {
                element_type: "STRONG".into(),
                from: 0,
                length: 9,
                ..Default::default()
            }])
            .silent(true);
        let pkt =
            Packet::from_msgpack(PacketCmd::RequestOrNotif, 10, Opcode::MsgSend, &fwd).unwrap();
        let decoded_fwd: MsgSendRequest = pkt.decode_msgpack().unwrap();
        assert_eq!(
            decoded_fwd.message.link.as_ref().unwrap().link_type,
            "FORWARD"
        );
        assert_eq!(decoded_fwd.message.elements.len(), 1);
        assert_eq!(decoded_fwd.silent, Some(true));
        assert_eq!(decoded_fwd.notify, Some(false));

        let typing = NotifTyping {
            chat_id: 500,
            user_id: 20,
            typing_type: Some("TEXT".into()),
        };
        let pkt = Packet::from_msgpack(PacketCmd::RequestOrNotif, 78, Opcode::NotifTyping, &typing)
            .unwrap();
        assert_eq!(pkt.decode_msgpack::<NotifTyping>().unwrap(), typing);

        let mark = NotifMark {
            chat_id: 500,
            user_id: 20,
            mark: 1_710_000_002_000,
            unread: 0,
        };
        let pkt =
            Packet::from_msgpack(PacketCmd::RequestOrNotif, 79, Opcode::NotifMark, &mark).unwrap();
        assert_eq!(pkt.decode_msgpack::<NotifMark>().unwrap(), mark);

        let chat_upd = NotifChat {
            chat: Chat {
                id: 500,
                title: Some("Команда".into()),
                ..Default::default()
            },
        };
        let pkt = Packet::from_msgpack(PacketCmd::RequestOrNotif, 80, Opcode::NotifChat, &chat_upd)
            .unwrap();
        assert_eq!(pkt.decode_msgpack::<NotifChat>().unwrap(), chat_upd);

        // NotifMsgDelete with raw integer `chat` key
        let del_raw = rmpv::Value::Map(vec![
            (
                rmpv::Value::String("chat".into()),
                rmpv::Value::Integer(500i64.into()),
            ),
            (
                rmpv::Value::String("messageIds".into()),
                rmpv::Value::Array(vec![rmpv::Value::Integer(1234i64.into())]),
            ),
            (
                rmpv::Value::String("ttl".into()),
                rmpv::Value::Boolean(false),
            ),
        ]);
        let pkt = Packet::new(
            PacketCmd::RequestOrNotif,
            81,
            Opcode::NotifMsgDelete,
            rmp_serde::to_vec(&del_raw).unwrap(),
        );
        let decoded_del: NotifMsgDelete = pkt.decode_msgpack().unwrap();
        assert_eq!(decoded_del.chat_id, 500);
        assert_eq!(decoded_del.message_ids, vec![1234]);

        // ContactInfoResponse & MsgSendResponse & ChatHistoryResponse
        let ci_resp = ContactInfoResponse {
            contacts: vec![Contact {
                id: 20,
                names: vec![ContactName {
                    first_name: Some("Иван".into()),
                    ..Default::default()
                }],
                ..Default::default()
            }],
        };
        let pkt =
            Packet::from_msgpack(PacketCmd::ResponseOk, 82, Opcode::ContactInfo, &ci_resp).unwrap();
        assert_eq!(
            pkt.decode_msgpack::<ContactInfoResponse>().unwrap(),
            ci_resp
        );

        let hist_resp = ChatHistoryResponse {
            messages: vec![Message {
                id: 10,
                text: "msg".into(),
                ..Default::default()
            }],
            chat: None,
            message_ids: vec![10],
        };
        let pkt = Packet::from_msgpack(PacketCmd::ResponseOk, 83, Opcode::ChatHistory, &hist_resp)
            .unwrap();
        assert_eq!(
            pkt.decode_msgpack::<ChatHistoryResponse>().unwrap(),
            hist_resp
        );

        let send_resp = MsgSendResponse {
            chat_id: 500,
            message: Some(Message {
                id: 11,
                cid: Some(99),
                text: "ok".into(),
                ..Default::default()
            }),
            chat: None,
            unread: 0,
            mark: 1_710_000_003_000,
        };
        let pkt =
            Packet::from_msgpack(PacketCmd::ResponseOk, 84, Opcode::MsgSend, &send_resp).unwrap();
        assert_eq!(pkt.decode_msgpack::<MsgSendResponse>().unwrap(), send_resp);

        let delayed_req = MsgSendRequest::text(500, None, 1234, "Scheduled!".into(), None)
            .schedule_at(1_800_000_000_000, false)
            .silent(true);
        let pkt =
            Packet::from_msgpack(PacketCmd::RequestOrNotif, 85, Opcode::MsgSend, &delayed_req)
                .unwrap();
        let decoded_delayed: MsgSendRequest = pkt.decode_msgpack().unwrap();
        assert_eq!(
            decoded_delayed.message.delayed_attributes,
            Some(DelayedAttributes {
                time_to_fire: 1_800_000_000_000,
                notify_sender: false
            })
        );
        assert_eq!(decoded_delayed.silent, Some(true));

        let notif_delayed = NotifMsgDelayed {
            chat_id: 500,
            user_id: 10,
            update_type_id: Some(1),
            message: Some(Message {
                id: 99,
                text: "later".into(),
                delayed_attributes: Some(DelayedAttributes {
                    time_to_fire: 1_800_000_000_000,
                    notify_sender: true,
                }),
                ..Default::default()
            }),
            message_ids: vec![99],
            last_delayed_update_time: Some(1_710_000_005_000),
        };
        let pkt = Packet::from_msgpack(
            PacketCmd::RequestOrNotif,
            0,
            Opcode::NotifMsgDelayed,
            &notif_delayed,
        )
        .unwrap();
        assert_eq!(
            pkt.decode_msgpack::<NotifMsgDelayed>().unwrap(),
            notif_delayed
        );
    }

    #[test]
    fn m04_elements_unicode_utf16_offsets_and_unknown_element_preserve_text() {
        // Text mixes ASCII, emoji (surrogate pair = 2 UTF-16 units), ZWJ family, combining mark, link, mention.
        let text = "😀 Привет 👨‍👩‍👧‍👦 e\u{0301} https://example.com @alice";
        let emoji_len = "😀".encode_utf16().count() as i32;
        let mention_start = text.find("@alice").unwrap();
        let mention_utf16_from = text[..mention_start].encode_utf16().count() as i32;
        let mention_utf16_len = "@alice".encode_utf16().count() as i32;
        let link_start = text.find("https://example.com").unwrap();
        let link_utf16_from = text[..link_start].encode_utf16().count() as i32;
        let link_utf16_len = "https://example.com".encode_utf16().count() as i32;

        let req = MsgSendRequest::text(10, None, 4242, text.to_owned(), None).with_elements(vec![
            MessageElement {
                element_type: "STRONG".to_owned(),
                from: 0,
                length: emoji_len,
                ..Default::default()
            },
            MessageElement {
                element_type: "LINK".to_owned(),
                from: link_utf16_from,
                length: link_utf16_len,
                ..Default::default()
            },
            MessageElement {
                element_type: "USER_MENTION".to_owned(),
                from: mention_utf16_from,
                length: mention_utf16_len,
                entity_id: Some(777),
                entity_name: Some("Alice".to_owned()),
                ..Default::default()
            },
        ]);
        let pkt =
            Packet::from_msgpack(PacketCmd::RequestOrNotif, 1, Opcode::MsgSend, &req).unwrap();
        let decoded: MsgSendRequest = pkt.decode_msgpack().unwrap();
        assert_eq!(decoded.message.text.as_deref(), Some(text));
        assert_eq!(decoded.message.elements.len(), 3);
        assert_eq!(decoded.message.elements[0].from, 0);
        assert_eq!(decoded.message.elements[0].length, 2);
        assert_eq!(decoded.message.elements[2].entity_id, Some(777));

        // Incoming message with unknown element type and extra unknown field keeps all text.
        let raw_msg = rmpv::Value::Map(vec![
            (
                rmpv::Value::String("id".into()),
                rmpv::Value::Integer(88.into()),
            ),
            (
                rmpv::Value::String("text".into()),
                rmpv::Value::String(text.into()),
            ),
            (
                rmpv::Value::String("elements".into()),
                rmpv::Value::Array(vec![rmpv::Value::Map(vec![
                    (
                        rmpv::Value::String("type".into()),
                        rmpv::Value::String("FUTURE_STYLE".into()),
                    ),
                    (
                        rmpv::Value::String("from".into()),
                        rmpv::Value::Integer(0.into()),
                    ),
                    (
                        rmpv::Value::String("length".into()),
                        rmpv::Value::Integer(2.into()),
                    ),
                    (
                        rmpv::Value::String("extraFlag".into()),
                        rmpv::Value::Boolean(true),
                    ),
                ])]),
            ),
        ]);
        let parsed: Message = rmpv::ext::from_value(raw_msg).unwrap();
        assert_eq!(parsed.text, text);
        assert_eq!(parsed.elements.len(), 1);
        assert_eq!(parsed.elements[0].element_type, "FUTURE_STYLE");
    }

    #[test]
    fn get_last_mentions_response_decodes_valid_empty_missing_and_skips_invalid() {
        let two = rmpv::Value::Map(vec![(
            rmpv::Value::String("mentions".into()),
            rmpv::Value::Array(vec![
                rmpv::Value::Map(vec![
                    (
                        rmpv::Value::String("id".into()),
                        rmpv::Value::Integer(101.into()),
                    ),
                    (
                        rmpv::Value::String("text".into()),
                        rmpv::Value::String("@me one".into()),
                    ),
                ]),
                rmpv::Value::String("bad-entry".into()),
                rmpv::Value::Map(vec![
                    (
                        rmpv::Value::String("id".into()),
                        rmpv::Value::Integer(202.into()),
                    ),
                    (
                        rmpv::Value::String("text".into()),
                        rmpv::Value::String("@me two".into()),
                    ),
                ]),
            ]),
        )]);
        let decoded: GetLastMentionsResponse = rmpv::ext::from_value(two).unwrap();
        assert_eq!(decoded.mentions.len(), 2);
        assert_eq!(decoded.mentions[0].id, 101);
        assert_eq!(decoded.mentions[1].id, 202);

        let empty: GetLastMentionsResponse = rmpv::ext::from_value(rmpv::Value::Map(vec![(
            rmpv::Value::String("mentions".into()),
            rmpv::Value::Array(vec![]),
        )]))
        .unwrap();
        assert!(empty.mentions.is_empty());

        let missing: GetLastMentionsResponse =
            rmpv::ext::from_value(rmpv::Value::Map(vec![])).unwrap();
        assert!(missing.mentions.is_empty());
    }
}
