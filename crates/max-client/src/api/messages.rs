use std::time::Duration;

use max_core::{Clock, SystemClock};
use max_proto::payload::{
    ChatHistoryRequest, ChatHistoryResponse, ChatMarkRequest, ChatMarkResponse, DelayedAttributes,
    MessageElement, MsgCancelReactionRequest, MsgDeleteRequest, MsgDeleteResponse, MsgEditRequest,
    MsgEditResponse, MsgGetDetailedReactionsRequest, MsgGetDetailedReactionsResponse,
    MsgGetReactionsRequest, MsgGetReactionsResponse, MsgGetRequest, MsgGetResponse,
    MsgReactionRequest, MsgReactionResponse, MsgSearchRequest, MsgSearchResponse,
    MsgSendCallbackRequest, MsgSendCallbackResponse, MsgSendRequest, MsgSendResponse,
    MsgTypingRequest, OutgoingAttach, TranscribeMediaRequest, TranscribeMediaResponse,
};
use max_proto::Opcode;

use crate::error::ClientError;
use crate::MaxClient;

/// Fluent builder for `client.messages().send(...)`.
#[derive(Debug, Clone)]
pub struct SendMessageBuilder {
    pub chat_id: i64,
    pub user_id: Option<i64>,
    pub cid: Option<i64>,
    pub text: Option<String>,
    pub reply_to: Option<i64>,
    pub forward: Option<(i64, i64)>,
    pub elements: Vec<MessageElement>,
    pub attaches: Vec<rmpv::Value>,
    pub silent: bool,
    pub delayed_attributes: Option<DelayedAttributes>,
}

impl SendMessageBuilder {
    pub fn new(chat_id: i64) -> Self {
        Self {
            chat_id,
            user_id: None,
            cid: None,
            text: None,
            reply_to: None,
            forward: None,
            elements: Vec::new(),
            attaches: Vec::new(),
            silent: false,
            delayed_attributes: None,
        }
    }

    pub fn text(mut self, text: impl Into<String>) -> Self {
        self.text = Some(text.into());
        self
    }

    pub fn user_id(mut self, user_id: i64) -> Self {
        self.user_id = Some(user_id);
        self
    }

    pub fn cid(mut self, cid: i64) -> Self {
        self.cid = Some(cid);
        self
    }

    pub fn reply_to(mut self, message_id: i64) -> Self {
        self.reply_to = Some(message_id);
        self
    }

    pub fn forward(mut self, from_chat_id: i64, message_id: i64) -> Self {
        self.forward = Some((from_chat_id, message_id));
        self
    }

    pub fn elements(mut self, elements: Vec<MessageElement>) -> Self {
        self.elements = elements;
        self
    }

    pub fn attach(mut self, attach: OutgoingAttach) -> Self {
        self.attaches.push(attach.to_value());
        self
    }

    pub fn attaches(mut self, attaches: Vec<rmpv::Value>) -> Self {
        self.attaches = attaches;
        self
    }

    pub fn typed_attaches(mut self, attaches: Vec<OutgoingAttach>) -> Self {
        self.attaches = attaches.into_iter().map(|a| a.to_value()).collect();
        self
    }

    pub fn silent(mut self, silent: bool) -> Self {
        self.silent = silent;
        self
    }

    pub fn delayed(mut self, delayed: DelayedAttributes) -> Self {
        self.delayed_attributes = Some(delayed);
        self
    }

    pub fn schedule_at(self, time_to_fire_ms: i64, notify_sender: bool) -> Self {
        self.delayed(DelayedAttributes {
            time_to_fire: time_to_fire_ms,
            notify_sender,
        })
    }

    pub fn contact(
        self,
        contact_id: Option<i64>,
        vcf_body: Option<String>,
        hash: Option<String>,
    ) -> Self {
        self.attach(OutgoingAttach::contact(contact_id, vcf_body, hash))
    }
}

pub struct MessagesApi<'a> {
    client: &'a MaxClient,
}

impl<'a> MessagesApi<'a> {
    pub(crate) fn new(client: &'a MaxClient) -> Self {
        Self { client }
    }

    /// Send a text, reply, forward, or attachment message (`MSG_SEND (64)`).
    /// Automatically assigns `cid`, resolves `user_id` for Saved Messages (`chat_id == 0`),
    /// updates `ClientCache`, and retries once after 400ms on `not.ready`.
    pub async fn send(&self, builder: SendMessageBuilder) -> Result<MsgSendResponse, ClientError> {
        let now_ms = SystemClock.now_millis();
        let (cid, user_id) = {
            let mut cache = self.client.shared.cache.write().unwrap();
            let cid = builder.cid.unwrap_or_else(|| cache.next_cid(now_ms));
            let user_id = builder
                .user_id
                .or_else(|| cache.send_target_user_id(builder.chat_id));
            (cid, user_id)
        };

        let mut req = if let Some((from_chat_id, msg_id)) = builder.forward {
            MsgSendRequest::forward(
                builder.chat_id,
                user_id,
                cid,
                from_chat_id,
                msg_id,
                builder.text,
            )
        } else {
            MsgSendRequest::text(
                builder.chat_id,
                user_id,
                cid,
                builder.text.unwrap_or_default(),
                builder.reply_to,
            )
        };

        if !builder.elements.is_empty() {
            req = req.with_elements(builder.elements);
        }
        if !builder.attaches.is_empty() {
            req = req.with_attaches(builder.attaches);
        }
        if builder.silent {
            req = req.silent(true);
        }
        let is_scheduled = builder.delayed_attributes.is_some();
        if let Some(delayed) = builder.delayed_attributes {
            req = req.with_delayed(delayed);
        }

        let res: Result<MsgSendResponse, ClientError> =
            match self.client.raw_rpc(Opcode::MsgSend, &req).await {
                Err(err) if err.is_retryable() => {
                    tokio::time::sleep(Duration::from_millis(400)).await;
                    self.client.raw_rpc(Opcode::MsgSend, &req).await
                }
                other => other,
            };

        match res {
            Ok(resp) => {
                if !is_scheduled {
                    self.client.shared.cache.write().unwrap().apply_message_sent(
                        builder.chat_id,
                        resp.chat_id,
                        cid,
                        resp.chat.clone(),
                        resp.message.clone(),
                        resp.mark,
                    );
                    #[cfg(feature = "sqlite")]
                    if let Some(sqlite) = self.client.shared.sqlite.clone() {
                        let resolved_chat = if resp.chat_id != 0 {
                            resp.chat_id
                        } else {
                            builder.chat_id
                        };
                        if let Some(c) = &resp.chat {
                            let _ = sqlite.upsert_chat(c).await;
                        }
                        if let Some(m) = &resp.message {
                            let _ = sqlite
                                .upsert_message(
                                    resolved_chat,
                                    &crate::cache::CachedMessage::sent(m.clone()),
                                )
                                .await;
                        }
                    }
                }
                Ok(resp)
            }
            Err(err) => {
                #[cfg(feature = "sqlite")]
                if matches!(err, ClientError::Disconnected | ClientError::Timeout { .. }) {
                    if let Some(sqlite) = self.client.shared.sqlite.clone() {
                        // Return only after the retry survives a process restart.
                        sqlite.enqueue_outbox(builder.chat_id, cid, &req, now_ms).await?;
                    }
                }
                self.client
                    .shared
                    .cache
                    .write()
                    .unwrap()
                    .apply_message_send_failed(builder.chat_id, cid, err.to_string());
                Err(err)
            }
        }
    }

    pub async fn history(
        &self,
        chat_id: i64,
        from_ms: i64,
        backward: i32,
        forward: i32,
    ) -> Result<ChatHistoryResponse, ClientError> {
        let req = ChatHistoryRequest::new(chat_id, from_ms, backward, forward);
        let resp: ChatHistoryResponse = self.client.raw_rpc(Opcode::ChatHistory, &req).await?;
        self.client
            .shared
            .cache
            .write()
            .unwrap()
            .apply_chat_history(chat_id, resp.chat.clone(), resp.messages.clone());
        #[cfg(feature = "sqlite")]
        if let Some(sqlite) = self.client.shared.sqlite.clone() {
            if let Some(c) = &resp.chat {
                let _ = sqlite.upsert_chat(c).await;
            }
            for m in &resp.messages {
                let _ = sqlite
                    .upsert_message(chat_id, &crate::cache::CachedMessage::sent(m.clone()))
                    .await;
            }
        }
        Ok(resp)
    }

    pub async fn edit(
        &self,
        chat_id: i64,
        message_id: i64,
        text: impl Into<String>,
    ) -> Result<MsgEditResponse, ClientError> {
        self.edit_request(MsgEditRequest::text(chat_id, message_id, text.into()))
            .await
    }

    pub async fn edit_request(&self, req: MsgEditRequest) -> Result<MsgEditResponse, ClientError> {
        let chat_id = req.chat_id;
        let resp: MsgEditResponse = self.client.raw_rpc(Opcode::MsgEdit, &req).await?;
        if let Some(msg) = &resp.message {
            self.client
                .shared
                .cache
                .write()
                .unwrap()
                .apply_message_edited(chat_id, msg.clone());
            #[cfg(feature = "sqlite")]
            if let Some(sqlite) = self.client.shared.sqlite.clone() {
                let _ = sqlite
                    .upsert_message(chat_id, &crate::cache::CachedMessage::sent(msg.clone()))
                    .await;
            }
        }
        Ok(resp)
    }

    pub async fn delete(
        &self,
        chat_id: i64,
        message_ids: Vec<i64>,
        for_me: bool,
    ) -> Result<MsgDeleteResponse, ClientError> {
        if message_ids.is_empty() {
            return Ok(MsgDeleteResponse::default());
        }
        let req = MsgDeleteRequest::regular(chat_id, message_ids, for_me);
        let resp: MsgDeleteResponse = self.client.raw_rpc(Opcode::MsgDelete, &req).await?;
        self.client
            .shared
            .cache
            .write()
            .unwrap()
            .apply_messages_deleted(resp.chat_id, &resp.message_ids);
        Ok(resp)
    }

    pub async fn mark_read(
        &self,
        chat_id: i64,
        mark_ms: i64,
        message_id: Option<i64>,
    ) -> Result<ChatMarkResponse, ClientError> {
        let req = ChatMarkRequest::read_message(chat_id, mark_ms, message_id);
        let resp: ChatMarkResponse = self.client.raw_rpc(Opcode::ChatMark, &req).await?;
        self.client
            .shared
            .cache
            .write()
            .unwrap()
            .apply_chat_marked_read(chat_id, resp.mark, resp.unread);
        Ok(resp)
    }

    pub async fn typing(&self, chat_id: i64) -> Result<(), ClientError> {
        let req = MsgTypingRequest {
            chat_id,
            typing_type: None,
        };
        self.client.raw_rpc_unit(Opcode::MsgTyping, &req).await
    }

    pub async fn search(
        &self,
        chat_id: i64,
        query: impl Into<String>,
        count: i32,
        marker: Option<i64>,
    ) -> Result<MsgSearchResponse, ClientError> {
        let req = MsgSearchRequest {
            chat_id,
            query: query.into(),
            count,
            marker,
        };
        self.client.raw_rpc(Opcode::MsgSearch, &req).await
    }

    /// Fetch reactions only for the supplied visible IDs. Empty views require no RPC.
    pub async fn get_reactions(
        &self,
        chat_id: i64,
        post_id: Option<i64>,
        mut message_ids: Vec<i64>,
    ) -> Result<MsgGetReactionsResponse, ClientError> {
        message_ids.sort_unstable();
        message_ids.dedup();
        if message_ids.is_empty() {
            return Ok(MsgGetReactionsResponse {
                messages_reactions: Default::default(),
            });
        }
        let req = MsgGetReactionsRequest {
            chat_id,
            post_id,
            message_ids,
        };
        let resp: MsgGetReactionsResponse =
            self.client.raw_rpc(Opcode::MsgGetReactions, &req).await?;
        if post_id.is_none() {
            {
                let mut cache = self.client.shared.cache.write().unwrap();
                for (&id, info) in &resp.messages_reactions {
                    cache.apply_message_reaction_info(chat_id, id, info.clone());
                }
            }
            #[cfg(feature = "sqlite")]
            if let Some(sqlite) = self.client.shared.sqlite.clone() {
                for (&id, info) in &resp.messages_reactions {
                    let _ = sqlite
                        .update_message_reaction_info(chat_id, id, Some(info))
                        .await;
                }
            }
        }
        Ok(resp)
    }

    pub async fn react(
        &self,
        chat_id: i64,
        message_id: i64,
        emoji: impl Into<String>,
    ) -> Result<MsgReactionResponse, ClientError> {
        let req = MsgReactionRequest::emoji(chat_id, message_id, emoji);
        let resp: MsgReactionResponse = self.client.raw_rpc(Opcode::MsgReaction, &req).await?;
        if let Some(info) = &resp.reaction_info {
            self.client
                .shared
                .cache
                .write()
                .unwrap()
                .apply_message_reaction_info(chat_id, message_id, info.clone());
            #[cfg(feature = "sqlite")]
            if let Some(sqlite) = self.client.shared.sqlite.clone() {
                let _ = sqlite
                    .update_message_reaction_info(chat_id, message_id, Some(info))
                    .await;
            }
        }
        Ok(resp)
    }

    pub async fn cancel_reaction(
        &self,
        chat_id: i64,
        message_id: i64,
    ) -> Result<MsgReactionResponse, ClientError> {
        let req = MsgCancelReactionRequest {
            chat_id,
            message_id,
            post_id: None,
        };
        let resp: MsgReactionResponse =
            self.client.raw_rpc(Opcode::MsgCancelReaction, &req).await?;
        if let Some(info) = &resp.reaction_info {
            self.client
                .shared
                .cache
                .write()
                .unwrap()
                .apply_message_reaction_info(chat_id, message_id, info.clone());
            #[cfg(feature = "sqlite")]
            if let Some(sqlite) = self.client.shared.sqlite.clone() {
                let _ = sqlite
                    .update_message_reaction_info(chat_id, message_id, Some(info))
                    .await;
            }
        }
        Ok(resp)
    }

    pub async fn detailed_reactions(
        &self,
        chat_id: i64,
        message_id: i64,
        count: Option<i32>,
        marker: Option<i64>,
    ) -> Result<MsgGetDetailedReactionsResponse, ClientError> {
        let req = MsgGetDetailedReactionsRequest {
            chat_id,
            message_id,
            count,
            marker,
        };
        self.client
            .raw_rpc(Opcode::MsgGetDetailedReactions, &req)
            .await
    }

    /// Fetch specific messages by ID (`MSG_GET (71)`).
    pub async fn get_by_ids(
        &self,
        chat_id: i64,
        message_ids: Vec<i64>,
    ) -> Result<MsgGetResponse, ClientError> {
        let req = MsgGetRequest {
            chat_id,
            message_ids,
        };
        let resp: MsgGetResponse = self.client.raw_rpc(Opcode::MsgGet, &req).await?;
        if !resp.messages.is_empty() {
            let mut cache = self.client.shared.cache.write().unwrap();
            for msg in &resp.messages {
                cache.upsert_message(chat_id, crate::cache::CachedMessage::sent(msg.clone()));
            }
        }
        Ok(resp)
    }

    /// Trigger an inline button callback (`MSG_SEND_CALLBACK (118)`).
    pub async fn send_callback(
        &self,
        chat_id: i64,
        message_id: i64,
        callback_id: impl Into<String>,
        payload: Option<String>,
        is_countdown: Option<bool>,
    ) -> Result<MsgSendCallbackResponse, ClientError> {
        let req = MsgSendCallbackRequest {
            chat_id,
            message_id,
            callback_id: callback_id.into(),
            payload,
            is_countdown,
        };
        self.client.raw_rpc(Opcode::MsgSendCallback, &req).await
    }

    /// Request voice/video-circle speech transcription (`TRANSCRIBE_MEDIA (202)`).
    pub async fn transcribe(
        &self,
        chat_id: i64,
        message_id: i64,
        media_id: i64,
    ) -> Result<TranscribeMediaResponse, ClientError> {
        let req = TranscribeMediaRequest {
            media_id,
            message_id,
            chat_id,
        };
        self.client.raw_rpc(Opcode::TranscribeMedia, &req).await
    }
}
