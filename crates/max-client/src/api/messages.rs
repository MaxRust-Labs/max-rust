use std::sync::atomic::Ordering;
#[cfg(feature = "sqlite")]
use std::sync::Arc;
use std::time::Duration;

use max_core::{Clock, SystemClock};
use max_proto::payload::{
    ChatHistoryRequest, ChatHistoryResponse, ChatMarkRequest, ChatMarkResponse, DelayedAttributes,
    LocationStopRequest, Message, MessageElement, MessageLink, MsgCancelReactionRequest,
    MsgDeleteRangeRequest, MsgDeleteRangeResponse, MsgDeleteRequest, MsgDeleteResponse,
    MsgDeleteUserRequest, MsgEditRequest, MsgEditResponse, MsgGetDetailedReactionsRequest,
    MsgGetDetailedReactionsResponse, MsgGetReactionsRequest, MsgGetReactionsResponse,
    MsgGetRequest, MsgGetResponse, MsgGetStatRequest, MsgGetStatResponse, MsgReactionRequest,
    MsgReactionResponse, MsgSearchRequest, MsgSearchResponse, MsgSendCallbackRequest,
    MsgSendCallbackResponse, MsgSendRequest, MsgSendResponse, MsgSharePreviewRequest,
    MsgSharePreviewResponse, MsgTypingRequest, OutgoingAttach, TranscribeMediaRequest,
    TranscribeMediaResponse,
};
use max_proto::Opcode;

use crate::cache::{CachedMessage, SendStatus};
use crate::error::ClientError;
#[cfg(feature = "sqlite")]
use crate::runtime::{flush_due_outbox, map_storage_error, report_storage_error};
#[cfg(feature = "sqlite")]
use crate::store::OutboxStatus;
#[cfg(feature = "sqlite")]
use crate::update::ConnectionState;
use crate::update::Update;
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

    /// Schedule a message for delayed delivery (`time_to_fire_ms`).
    ///
    /// Protocol note (`M05`): scheduled sends are not queued in the regular outbox and are not
    /// retried blindly on ambiguous failures (`Timeout`/`Disconnected`). A standalone confirmed
    /// cancel-scheduled-message command is not currently modeled in `max-proto`.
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
    /// persists local `Sending` state before network I/O, updates `ClientCache`,
    /// and classifies permanent vs uncertain/retryable failures.
    pub async fn send(&self, builder: SendMessageBuilder) -> Result<MsgSendResponse, ClientError> {
        let now_ms = SystemClock.now_millis();
        let session_epoch = self.client.shared.session_epoch.load(Ordering::SeqCst);
        let (cid, user_id, my_id, reply_target) = {
            let mut cache = self.client.shared.cache.write().unwrap();
            let cid = builder.cid.unwrap_or_else(|| cache.next_cid(now_ms));
            let user_id = builder
                .user_id
                .or_else(|| cache.send_target_user_id(builder.chat_id));
            let reply_target = builder.reply_to.and_then(|rid| {
                cache
                    .messages
                    .get(&builder.chat_id)
                    .and_then(|list| list.iter().find(|m| m.msg.id == rid))
                    .map(|cm| cm.msg.clone())
            });
            (cid, user_id, cache.my_id, reply_target)
        };

        let local_text = builder.text.clone().unwrap_or_default();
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
                local_text.clone(),
                builder.reply_to,
            )
        };

        let local_elements = builder.elements.clone();
        let local_attaches: Vec<max_proto::payload::MessageAttach> = builder
            .attaches
            .iter()
            .filter_map(|v| rmpv::ext::from_value(v.clone()).ok())
            .collect();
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

        #[cfg(feature = "sqlite")]
        let mut outbox_row_id: Option<i64> = None;

        if !is_scheduled {
            let link = if let Some((from_chat_id, msg_id)) = builder.forward {
                Some(MessageLink {
                    link_type: "FORWARD".to_owned(),
                    chat_id: Some(from_chat_id),
                    message_id: Some(msg_id),
                    message: None,
                })
            } else if let Some(rid) = builder.reply_to {
                Some(MessageLink {
                    link_type: "REPLY".to_owned(),
                    chat_id: if builder.chat_id != 0 {
                        Some(builder.chat_id)
                    } else {
                        None
                    },
                    message_id: Some(rid),
                    message: reply_target.map(Box::new),
                })
            } else {
                None
            };
            let local_msg = Message {
                id: 0,
                time: now_ms,
                update_time: None,
                sender: my_id,
                cid: Some(cid),
                text: local_text,
                msg_type: Some("USER".to_owned()),
                status: None,
                attaches: local_attaches,
                link,
                elements: local_elements,
                options: None,
                reaction_info: None,
                delayed_attributes: None,
            };
            let local_cm = CachedMessage {
                msg: local_msg.clone(),
                status: SendStatus::Sending,
                deleted_remotely_at: None,
                edit_count: 0,
                decrypted_text: None,
            };
            {
                let mut cache = self.client.shared.cache.write().unwrap();
                cache.upsert_message(builder.chat_id, local_cm.clone());
                if let Some(chat) = cache.chats.get_mut(&builder.chat_id) {
                    chat.last_message = Some(local_msg);
                    if now_ms > chat.last_event_time {
                        chat.last_event_time = now_ms;
                    }
                }
            }
            #[cfg(feature = "sqlite")]
            if let Some(sqlite) = self.client.shared.sqlite.clone() {
                sqlite.upsert_message(builder.chat_id, &local_cm).await?;
                outbox_row_id = Some(
                    sqlite
                        .enqueue_outbox_with_meta(
                            builder.chat_id,
                            cid,
                            &req,
                            now_ms,
                            OutboxStatus::Sending,
                            my_id,
                            session_epoch,
                        )
                        .await?,
                );
            }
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
            Ok(mut resp) => {
                if !is_scheduled {
                    let resolved_chat = if resp.chat_id != 0 {
                        resp.chat_id
                    } else {
                        builder.chat_id
                    };
                    if let Some(m) = resp.message.as_mut() {
                        if m.cid.is_none() {
                            m.cid = Some(cid);
                        }
                    }
                    self.client
                        .shared
                        .cache
                        .write()
                        .unwrap()
                        .apply_message_sent(
                            builder.chat_id,
                            resp.chat_id,
                            cid,
                            resp.chat.clone(),
                            resp.message.clone(),
                            resp.mark,
                        );
                    #[cfg(feature = "sqlite")]
                    if let Some(sqlite) = self.client.shared.sqlite.clone() {
                        if let Some(row_id) = outbox_row_id {
                            report_storage_error(
                                &self.client.shared,
                                "mark_outbox_sent",
                                sqlite.mark_outbox_sent(row_id).await,
                            );
                        } else {
                            report_storage_error(
                                &self.client.shared,
                                "mark_outbox_sent_by_cid",
                                sqlite.mark_outbox_sent_by_cid(builder.chat_id, cid).await,
                            );
                        }
                        if let Some(c) = &resp.chat {
                            report_storage_error(
                                &self.client.shared,
                                "upsert_chat",
                                sqlite.upsert_chat(c).await,
                            );
                        }
                        if let Some(m) = &resp.message {
                            report_storage_error(
                                &self.client.shared,
                                "upsert_message",
                                sqlite
                                    .upsert_message(resolved_chat, &CachedMessage::sent(m.clone()))
                                    .await,
                            );
                        }
                    }
                    if let Some(m) = &resp.message {
                        let _ = self.client.shared.updates_tx.send(Update::OutboxConfirmed {
                            chat_id: resolved_chat,
                            cid,
                            message: Box::new(m.clone()),
                        });
                    }
                }
                Ok(resp)
            }
            Err(err) => {
                if !is_scheduled
                    && !self.client.shared.shutting_down.load(Ordering::SeqCst)
                    && self.client.shared.session_epoch.load(Ordering::SeqCst) == session_epoch
                {
                    let reason = err.to_string();
                    let permanent = err.is_permanent_send_failure();
                    let is_uncertain = !permanent
                        && matches!(
                            err,
                            ClientError::Disconnected
                                | ClientError::Timeout { .. }
                                | ClientError::Transport(_)
                        );
                    let next_send_status = if permanent {
                        SendStatus::Failed(reason.clone())
                    } else if is_uncertain {
                        SendStatus::Uncertain(reason.clone())
                    } else {
                        SendStatus::Pending
                    };

                    self.client
                        .shared
                        .cache
                        .write()
                        .unwrap()
                        .set_message_send_status(builder.chat_id, cid, next_send_status.clone());

                    #[cfg(feature = "sqlite")]
                    if let Some(sqlite) = self.client.shared.sqlite.clone() {
                        report_storage_error(
                            &self.client.shared,
                            "update_message_send_status_by_cid",
                            sqlite
                                .update_message_send_status_by_cid(
                                    builder.chat_id,
                                    cid,
                                    &next_send_status,
                                )
                                .await,
                        );
                        if let Some(row_id) = outbox_row_id {
                            if permanent {
                                report_storage_error(
                                    &self.client.shared,
                                    "mark_outbox_failed",
                                    sqlite.mark_outbox_failed(row_id, &reason).await,
                                );
                            } else {
                                let outbox_status = if is_uncertain {
                                    OutboxStatus::Uncertain
                                } else {
                                    OutboxStatus::Pending
                                };
                                let next_retry = SystemClock.now_millis().saturating_add(5_000);
                                report_storage_error(
                                    &self.client.shared,
                                    "mark_outbox_retry_with_status",
                                    sqlite
                                        .mark_outbox_retry_with_status(
                                            row_id,
                                            outbox_status,
                                            1,
                                            next_retry,
                                            &reason,
                                        )
                                        .await,
                                );
                            }
                        }
                    }

                    let _ = self.client.shared.updates_tx.send(Update::OutboxFailed {
                        chat_id: builder.chat_id,
                        cid,
                        reason,
                        permanent,
                    });
                }
                Err(err)
            }
        }
    }

    #[cfg(feature = "sqlite")]
    pub async fn retry_outbox(&self, chat_id: i64, cid: i64) -> Result<bool, ClientError> {
        let Some(sqlite) = self.client.shared.sqlite.clone() else {
            return Ok(false);
        };
        let now_ms = SystemClock.now_millis();
        let requeued = sqlite.requeue_outbox_item(chat_id, cid, now_ms).await?;
        if requeued {
            self.client
                .shared
                .cache
                .write()
                .unwrap()
                .set_message_send_status(chat_id, cid, SendStatus::Pending);
            sqlite
                .update_message_send_status_by_cid(chat_id, cid, &SendStatus::Pending)
                .await
                .map_err(|err| {
                    map_storage_error(
                        &self.client.shared,
                        "update_message_send_status_by_cid",
                        err,
                    )
                })?;
            if matches!(
                *self.client.shared.connection_state.read().unwrap(),
                ConnectionState::Connected
            ) {
                let shared = Arc::clone(&self.client.shared);
                tokio::spawn(async move {
                    flush_due_outbox(sqlite, shared).await;
                });
            }
        }
        Ok(requeued)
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
                sqlite
                    .upsert_chat(c)
                    .await
                    .map_err(|err| map_storage_error(&self.client.shared, "upsert_chat", err))?;
            }
            let batch: Vec<crate::cache::CachedMessage> = resp
                .messages
                .iter()
                .map(|m| crate::cache::CachedMessage::sent(m.clone()))
                .collect();
            sqlite
                .upsert_messages_batch(
                    chat_id,
                    &batch,
                    crate::store::sqlite::SqliteStore::DEFAULT_WRITE_BATCH_SIZE,
                )
                .await
                .map_err(|err| {
                    map_storage_error(&self.client.shared, "upsert_messages_batch", err)
                })?;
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
                sqlite
                    .upsert_message(chat_id, &crate::cache::CachedMessage::sent(msg.clone()))
                    .await
                    .map_err(|err| map_storage_error(&self.client.shared, "upsert_message", err))?;
            }
        }
        Ok(resp)
    }

    /// Delete specific messages via `MSG_DELETE (66)`.
    ///
    /// **Cascade-delete warning (`SEC-04`):** issuing `MSG_DELETE (66)` with `for_me = false`
    /// on a chat where `MSG_DELETE_RANGE (92)` was recently executed can trigger a server-side
    /// cascading delete. Use [`Self::delete_checked`] to enforce a fail-closed guard.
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
        let target_chat = if resp.chat_id != 0 {
            resp.chat_id
        } else {
            chat_id
        };
        self.client
            .shared
            .cache
            .write()
            .unwrap()
            .apply_messages_deleted(target_chat, &resp.message_ids);
        #[cfg(feature = "sqlite")]
        if let Some(sqlite) = self.client.shared.sqlite.clone() {
            sqlite
                .delete_messages(target_chat, &resp.message_ids)
                .await
                .map_err(|err| map_storage_error(&self.client.shared, "delete_messages", err))?;
        }
        Ok(resp)
    }

    /// Check whether issuing `MSG_DELETE (66)` with `for_me = false` on `chat_id` is risky
    /// because `MSG_DELETE_RANGE (92)` was previously executed on that chat (`SEC-04`).
    pub fn is_cascade_delete_risky(&self, chat_id: i64, for_me: bool) -> bool {
        if for_me {
            return false;
        }
        self.client
            .shared
            .range_deleted_chats
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .contains(&chat_id)
    }

    /// Safe variant of [`Self::delete`] that refuses `for_me = false` after
    /// `MSG_DELETE_RANGE (92)` on the same chat unless `allow_after_delete_range` is `true`
    /// (`SEC-04`).
    pub async fn delete_checked(
        &self,
        chat_id: i64,
        message_ids: Vec<i64>,
        for_me: bool,
        allow_after_delete_range: bool,
    ) -> Result<MsgDeleteResponse, ClientError> {
        if !allow_after_delete_range && self.is_cascade_delete_risky(chat_id, for_me) {
            return Err(ClientError::InvalidArgument(
                "blocked MSG_DELETE (66) with forMe=false after MSG_DELETE_RANGE (92) on the same chat (cascade-delete guard)"
                    .into(),
            ));
        }
        self.delete(chat_id, message_ids, for_me).await
    }

    pub async fn mark_read(
        &self,
        chat_id: i64,
        mark_ms: i64,
        message_id: Option<i64>,
    ) -> Result<ChatMarkResponse, ClientError> {
        let req = ChatMarkRequest::read_message(chat_id, mark_ms, message_id);
        let resp: ChatMarkResponse = self.client.raw_rpc(Opcode::ChatMark, &req).await?;
        let _my_id = {
            let mut cache = self.client.shared.cache.write().unwrap();
            cache.apply_chat_marked_read(chat_id, resp.mark, resp.unread);
            cache.my_id
        };
        #[cfg(feature = "sqlite")]
        if let Some(sqlite) = self.client.shared.sqlite.clone() {
            sqlite
                .update_chat_read_mark_for_account(
                    chat_id,
                    _my_id,
                    _my_id,
                    resp.mark,
                    resp.unread.max(0),
                )
                .await
                .map_err(|err| {
                    map_storage_error(&self.client.shared, "update_chat_read_mark", err)
                })?;
        }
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
                    report_storage_error(
                        &self.client.shared,
                        "update_message_reaction_info",
                        sqlite
                            .update_message_reaction_info(chat_id, id, Some(info))
                            .await,
                    );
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
                report_storage_error(
                    &self.client.shared,
                    "update_message_reaction_info",
                    sqlite
                        .update_message_reaction_info(chat_id, message_id, Some(info))
                        .await,
                );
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
                report_storage_error(
                    &self.client.shared,
                    "update_message_reaction_info",
                    sqlite
                        .update_message_reaction_info(chat_id, message_id, Some(info))
                        .await,
                );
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
        let resp: TranscribeMediaResponse =
            self.client.raw_rpc(Opcode::TranscribeMedia, &req).await?;
        self.client
            .shared
            .cache
            .write()
            .map_err(|_| ClientError::Disconnected)?
            .apply_transcription(
                chat_id,
                message_id,
                media_id,
                resp.transcription.clone(),
                resp.transcription_status,
            );
        Ok(resp)
    }

    /// Request link preview attachments for `text` via `MSG_SHARE_PREVIEW (70)` (`q9d.java:129`).
    /// Does not mutate any pending or draft message.
    pub async fn share_preview(
        &self,
        text: impl Into<String>,
    ) -> Result<MsgSharePreviewResponse, ClientError> {
        let req = MsgSharePreviewRequest { text: text.into() };
        self.client.raw_rpc(Opcode::MsgSharePreview, &req).await
    }

    /// Delete a message time range via `MSG_DELETE_RANGE (92)` (`d7d.java:107`).
    /// Local state is only updated after server confirmation; on error nothing is deleted.
    pub async fn delete_range(
        &self,
        chat_id: i64,
        start_time: i64,
        end_time: i64,
        item_type: impl Into<String>,
    ) -> Result<MsgDeleteRangeResponse, ClientError> {
        if end_time < start_time || end_time == 0 {
            return Err(ClientError::InvalidArgument(
                "invalid delete range bounds".into(),
            ));
        }
        let req = MsgDeleteRangeRequest {
            chat_id,
            start_time,
            end_time,
            item_type: item_type.into(),
        };
        let resp: MsgDeleteRangeResponse =
            self.client.raw_rpc(Opcode::MsgDeleteRange, &req).await?;
        self.client
            .shared
            .range_deleted_chats
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(chat_id);
        let now_ms = SystemClock.now_millis();
        let notif = max_proto::payload::NotifMsgDeleteRange {
            start_time,
            end_time,
            post_id: 0,
            chat: resp.chat.clone(),
        };
        {
            let mut cache = self
                .client
                .shared
                .cache
                .write()
                .unwrap_or_else(|e| e.into_inner());
            if self.client.shared.preserve_deleted_messages {
                cache.apply_notif_delete_range_preserving(&notif, now_ms);
            } else {
                cache.apply_notif_delete_range(&notif);
            }
        }
        #[cfg(feature = "sqlite")]
        if let Some(sqlite) = self.client.shared.sqlite.clone() {
            sqlite
                .delete_message_range(
                    chat_id,
                    0,
                    start_time,
                    end_time,
                    self.client.shared.preserve_deleted_messages,
                    now_ms,
                )
                .await?;
        }
        Ok(resp)
    }

    /// Delete messages sent by a specific user in a chat/post via `MSG_DELETE_USER (94)` (`q55.java:155`).
    pub async fn delete_user_messages(
        &self,
        chat_id: i64,
        user_id: i64,
        post_id: i64,
        message_id: i64,
    ) -> Result<(), ClientError> {
        let req = MsgDeleteUserRequest {
            chat_id,
            user_id,
            post_id,
            message_id,
        };
        self.client.raw_rpc_unit(Opcode::MsgDeleteUser, &req).await
    }

    /// Fetch message view/forward statistics via `MSG_GET_STAT (74)` (`ys5.java:133-143`).
    ///
    /// Distinctly represents zero counters (`Some(MessageStatCounters { views: 0, forwards: 0 })`),
    /// absent/empty entries (`None` or missing key), and access errors (`Err(...)`).
    /// Kept separate from `StoryStats`, reactions, and read marks.
    pub async fn get_stats(
        &self,
        chat_id: i64,
        message_ids: Vec<i64>,
    ) -> Result<MsgGetStatResponse, ClientError> {
        if message_ids.is_empty() {
            return Err(ClientError::InvalidArgument(
                "message_ids must not be empty".into(),
            ));
        }
        let req = MsgGetStatRequest::new(chat_id, message_ids);
        self.client.raw_rpc(Opcode::MsgGetStat, &req).await
    }

    /// Explicitly stop an active live-location broadcast via `LOCATION_STOP (124)` (`b7b.java:166-171`).
    ///
    /// Coordinates are never stored in SQLite, outbox retry queues, or diagnostics (`GEO-07`).
    /// Outgoing `LOCATION_SEND (125)` remains open until its wire constructor is confirmed.
    pub async fn stop_location(&self, chat_id: i64, message_id: i64) -> Result<(), ClientError> {
        let req = LocationStopRequest {
            chat_id,
            message_id,
        };
        self.client.raw_rpc_unit(Opcode::LocationStop, &req).await
    }
}
