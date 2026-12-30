use max_proto::payload::{
    BotInfoRequest, BotInfoResponse, ChatBotCommandsRequest, ChatBotCommandsResponse,
    ChatCheckLinkRequest, ChatCheckLinkType, ChatClearRequest, ChatDeleteRequest, ChatHideRequest,
    ChatIdRef, ChatInfoRequest, ChatInfoResponse, ChatJoinRequest, ChatJoinResponse,
    ChatLeaveRequest, ChatLinkCreateRequest, ChatLinkCreateResponse, ChatLinkDeleteRequest,
    ChatLinksListRequest, ChatLinksListResponse, ChatLivestreamInfoRequest,
    ChatLivestreamInfoResponse, ChatMediaRequest, ChatMediaResponse, ChatMembersRequest,
    ChatMembersResponse, ChatMembersUpdateRequest, ChatMembersUpdateResponse,
    ChatPersonalConfigRequest, ChatPinSetVisibilityRequest, ChatReactionsSettingsSetRequest,
    ChatReactionsSettingsSetResponse, ChatSearchRequest, ChatSearchResponse, ChatSubscribeRequest,
    ChatSuggestRequest, ChatSuggestResponse, ChatUpdateRequest, ChatUpdateResponse,
    ChatsListRequest, ChatsListResponse, CommonParticipantsRequest, CommonParticipantsResponse,
    EntityOrgInfoRequest, EntityOrgInfoResponse, GetCommentsUpdatesRequest,
    GetCommentsUpdatesResponse, GetPinnedMessageStatesRequest, GetPinnedMessageStatesResponse,
    LinkInfoRequest, LinkInfoResponse, OrgInfoRequest, OrgInfoResponse, OrganizationId,
    PinnedAction, PinnedMessageUpdateV2Request, PinnedMessagesGetRequest,
    PinnedMessagesGetResponse, PinnedMessagesStateEnvelope, PublicSearchRequest,
    PublicSearchResponse,
};
use max_proto::Opcode;

use crate::error::ClientError;
use crate::MaxClient;

/// Search section limits from MAX 26.45 PMS. Local results are filtered on the client.
#[derive(Debug, Clone, Copy, serde::Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct SearchLimits {
    pub local_collapsed_limit: usize,
    pub global_collapsed_limit: i32,
    pub global_expanded_limit: i32,
}

impl Default for SearchLimits {
    fn default() -> Self {
        Self {
            local_collapsed_limit: 3,
            global_collapsed_limit: 5,
            global_expanded_limit: 20,
        }
    }
}

impl SearchLimits {
    pub fn local<'a, T>(&self, results: &'a [T], expanded: bool) -> &'a [T] {
        if expanded {
            results
        } else {
            &results[..results.len().min(self.local_collapsed_limit)]
        }
    }

    pub fn global_count(&self, expanded: bool) -> i32 {
        if expanded {
            self.global_expanded_limit.max(5)
        } else {
            self.global_collapsed_limit.max(1)
        }
    }
}

pub struct ChatsApi<'a> {
    client: &'a MaxClient,
}

impl<'a> ChatsApi<'a> {
    pub(crate) fn new(client: &'a MaxClient) -> Self {
        Self { client }
    }

    pub async fn info(&self, mut chat_ids: Vec<i64>) -> Result<ChatInfoResponse, ClientError> {
        chat_ids.sort_unstable();
        chat_ids.dedup();
        if chat_ids.is_empty() {
            return Ok(ChatInfoResponse { chats: Vec::new() });
        }
        let req = ChatInfoRequest { chat_ids };
        let resp: ChatInfoResponse = self.client.raw_rpc(Opcode::ChatInfo, &req).await?;
        {
            let mut cache = self.client.shared.cache.write().unwrap();
            for chat in &resp.chats {
                cache.upsert_chat(chat.clone());
            }
        }
        #[cfg(feature = "sqlite")]
        if let Some(sqlite) = self.client.shared.sqlite.clone() {
            sqlite.upsert_chats(&resp.chats).await?;
        }
        Ok(resp)
    }

    pub async fn members(
        &self,
        chat_id: i64,
        member_type: Option<String>,
        marker: Option<i64>,
        count: Option<i32>,
        query: Option<String>,
    ) -> Result<ChatMembersResponse, ClientError> {
        let req = ChatMembersRequest {
            chat_id,
            member_type,
            marker,
            count,
            query,
        };
        self.client.raw_rpc(Opcode::ChatMembers, &req).await
    }

    async fn persist_updated_chat(
        &self,
        chat: &max_proto::payload::Chat,
    ) -> Result<(), ClientError> {
        self.client
            .shared
            .cache
            .write()
            .unwrap()
            .upsert_chat(chat.clone());
        #[cfg(feature = "sqlite")]
        if let Some(sqlite) = self.client.shared.sqlite.clone() {
            sqlite.upsert_chat(chat).await.map_err(|err| {
                crate::runtime::map_storage_error(&self.client.shared, "upsert_chat", err)
            })?;
        }
        Ok(())
    }

    pub async fn add_members(
        &self,
        chat_id: i64,
        user_ids: Vec<i64>,
        show_history: bool,
    ) -> Result<ChatMembersUpdateResponse, ClientError> {
        let req = ChatMembersUpdateRequest::add(chat_id, user_ids, show_history);
        let resp: ChatMembersUpdateResponse =
            self.client.raw_rpc(Opcode::ChatMembersUpdate, &req).await?;
        if let Some(chat) = &resp.chat {
            self.persist_updated_chat(chat).await?;
        }
        Ok(resp)
    }

    pub async fn remove_members(
        &self,
        chat_id: i64,
        user_ids: Vec<i64>,
    ) -> Result<ChatMembersUpdateResponse, ClientError> {
        let req = ChatMembersUpdateRequest::remove(chat_id, user_ids);
        let resp: ChatMembersUpdateResponse =
            self.client.raw_rpc(Opcode::ChatMembersUpdate, &req).await?;
        if let Some(chat) = &resp.chat {
            self.persist_updated_chat(chat).await?;
        }
        Ok(resp)
    }

    pub async fn join_by_link(
        &self,
        link: impl Into<String>,
    ) -> Result<ChatJoinResponse, ClientError> {
        let req = ChatJoinRequest { link: link.into() };
        let resp: ChatJoinResponse = self.client.raw_rpc(Opcode::ChatJoin, &req).await?;
        if let Some(chat) = &resp.chat {
            self.client
                .shared
                .cache
                .write()
                .unwrap()
                .clear_chat_left(chat.id);
            #[cfg(feature = "sqlite")]
            if let Some(sqlite) = self.client.shared.sqlite.clone() {
                sqlite.clear_chat_left(chat.id).await.map_err(|err| {
                    crate::runtime::map_storage_error(&self.client.shared, "clear_chat_left", err)
                })?;
            }
            self.persist_updated_chat(chat).await?;
        }
        Ok(resp)
    }

    pub async fn leave(&self, chat_id: i64) -> Result<(), ClientError> {
        let req = ChatLeaveRequest { chat_id };
        self.client.raw_rpc_unit(Opcode::ChatLeave, &req).await?;
        self.client
            .shared
            .cache
            .write()
            .unwrap()
            .mark_chat_left(chat_id);
        #[cfg(feature = "sqlite")]
        if let Some(sqlite) = self.client.shared.sqlite.clone() {
            sqlite.remove_chat(chat_id).await.map_err(|err| {
                crate::runtime::map_storage_error(&self.client.shared, "remove_chat", err)
            })?;
        }
        Ok(())
    }

    pub async fn set_title(
        &self,
        chat_id: i64,
        title: impl Into<String>,
    ) -> Result<ChatUpdateResponse, ClientError> {
        let req = ChatUpdateRequest::set_title(chat_id, title);
        let resp: ChatUpdateResponse = self.client.raw_rpc(Opcode::ChatUpdate, &req).await?;
        if let Some(chat) = &resp.chat {
            self.persist_updated_chat(chat).await?;
        }
        Ok(resp)
    }

    /// Pin a message inside a chat via `CHAT_UPDATE (55)` (`pinMessageId`, `notifyPin`).
    ///
    /// Protocol capability note (`C07`, `G01`):
    /// - Pin message: confirmed via `CHAT_UPDATE (55)` (`pin_message`).
    /// - `GET_PINNED_MESSAGE_STATES (240)` and `PINNED_MESSAGES_GET (241)`: opcode names are
    ///   known, but request/response payloads are not yet modeled in `max-proto`.
    /// - `PINNED_MESSAGE_UPDATE (242)`: `PinnedMessageUpdateRequest` exists in `max-proto`,
    ///   but `action: i16` enum values are unconfirmed and must not be guessed.
    /// - `NOTIF_CHAT_MESSAGE_PINNED (243)`: opcode name is known, payload is not yet modeled.
    /// - Archive chat / pin chat: not currently confirmed as standalone opcodes or `ChatUpdateRequest`
    ///   fields in `max-proto` (`CHAT_HIDE (196)` has no modeled payload).
    pub async fn pin_message(
        &self,
        chat_id: i64,
        message_id: i64,
        notify: bool,
    ) -> Result<ChatUpdateResponse, ClientError> {
        let req = ChatUpdateRequest::pin_message(chat_id, message_id, notify);
        let resp: ChatUpdateResponse = self.client.raw_rpc(Opcode::ChatUpdate, &req).await?;
        if let Some(chat) = &resp.chat {
            self.client
                .shared
                .cache
                .write()
                .unwrap()
                .upsert_chat(chat.clone());
            #[cfg(feature = "sqlite")]
            if let Some(sqlite) = self.client.shared.sqlite.clone() {
                sqlite.upsert_chat(chat).await?;
            }
        }
        Ok(resp)
    }

    pub async fn clear(
        &self,
        chat_id: i64,
        last_event_time: i64,
        for_all: bool,
    ) -> Result<(), ClientError> {
        let req = ChatClearRequest {
            chat_id,
            last_event_time,
            for_all,
        };
        self.client.raw_rpc_unit(Opcode::ChatClear, &req).await?;
        self.client
            .shared
            .cache
            .write()
            .unwrap()
            .clear_chat_messages_up_to(chat_id, last_event_time);
        #[cfg(feature = "sqlite")]
        if let Some(sqlite) = self.client.shared.sqlite.clone() {
            sqlite
                .clear_chat_history(chat_id, last_event_time)
                .await
                .map_err(|err| {
                    crate::runtime::map_storage_error(
                        &self.client.shared,
                        "clear_chat_history",
                        err,
                    )
                })?;
        }
        Ok(())
    }

    pub async fn delete(
        &self,
        chat_id: i64,
        last_event_time: i64,
        for_all: bool,
    ) -> Result<(), ClientError> {
        let req = ChatDeleteRequest {
            chat_id,
            last_event_time,
            for_all,
        };
        self.client.raw_rpc_unit(Opcode::ChatDelete, &req).await?;
        {
            let mut cache = self.client.shared.cache.write().unwrap();
            cache.clear_chat_messages_up_to(chat_id, last_event_time);
            cache.mark_chat_left(chat_id);
        }
        #[cfg(feature = "sqlite")]
        if let Some(sqlite) = self.client.shared.sqlite.clone() {
            sqlite
                .delete_chat(chat_id, last_event_time)
                .await
                .map_err(|err| {
                    crate::runtime::map_storage_error(&self.client.shared, "delete_chat", err)
                })?;
        }
        Ok(())
    }

    pub async fn search(
        &self,
        query: impl Into<String>,
        count: i32,
        marker: Option<String>,
    ) -> Result<ChatSearchResponse, ClientError> {
        let req = ChatSearchRequest {
            query: query.into(),
            count,
            marker,
        };
        self.client.raw_rpc(Opcode::ChatSearch, &req).await
    }

    pub async fn search_public_section(
        &self,
        query: impl Into<String>,
        limits: SearchLimits,
        expanded: bool,
        marker: Option<i64>,
    ) -> Result<PublicSearchResponse, ClientError> {
        self.search_public(query, limits.global_count(expanded), marker)
            .await
    }

    pub async fn search_public(
        &self,
        query: impl Into<String>,
        count: i32,
        marker: Option<i64>,
    ) -> Result<PublicSearchResponse, ClientError> {
        let req = PublicSearchRequest {
            query: query.into(),
            count,
            marker,
        };
        self.client.raw_rpc(Opcode::PublicSearch, &req).await
    }

    pub async fn list_links(
        &self,
        chat_id: i64,
        marker: Option<i64>,
        count: Option<i32>,
    ) -> Result<ChatLinksListResponse, ClientError> {
        let req = ChatLinksListRequest {
            chat_id,
            marker,
            count,
        };
        self.client.raw_rpc(Opcode::ChatLinksList, &req).await
    }

    pub async fn create_link(
        &self,
        req: ChatLinkCreateRequest,
    ) -> Result<ChatLinkCreateResponse, ClientError> {
        let resp: ChatLinkCreateResponse =
            self.client.raw_rpc(Opcode::ChatLinkCreate, &req).await?;
        if let Some(chat) = &resp.chat {
            self.persist_updated_chat(chat).await?;
        }
        Ok(resp)
    }

    pub async fn delete_link(
        &self,
        chat_id: i64,
        link: impl Into<String>,
    ) -> Result<(), ClientError> {
        let req = ChatLinkDeleteRequest {
            chat_id,
            link: link.into(),
        };
        self.client.raw_rpc_unit(Opcode::ChatLinkDelete, &req).await
    }

    pub async fn link_info(
        &self,
        link: impl Into<String>,
    ) -> Result<LinkInfoResponse, ClientError> {
        let req = LinkInfoRequest { link: link.into() };
        self.client.raw_rpc(Opcode::LinkInfo, &req).await
    }

    /// Fetch a single page of chats via `CHATS_LIST (53)`.
    ///
    /// Pass `marker = 0` for the first page. Stop iterating when `response.marker == 0`,
    /// `response.chats.is_empty()`, or a marker repeats.
    pub async fn list_page(
        &self,
        marker: i64,
        count: i32,
    ) -> Result<ChatsListResponse, ClientError> {
        let req = ChatsListRequest { marker, count };
        let resp: ChatsListResponse = self.client.raw_rpc(Opcode::ChatsList, &req).await?;
        if !resp.chats.is_empty() {
            let mut cache = self
                .client
                .shared
                .cache
                .write()
                .unwrap_or_else(|e| e.into_inner());
            for chat in &resp.chats {
                cache.upsert_chat(chat.clone());
            }
        }
        #[cfg(feature = "sqlite")]
        if let Some(sqlite) = self.client.shared.sqlite.clone() {
            for chat in &resp.chats {
                sqlite.upsert_chat(chat).await?;
            }
        }
        Ok(resp)
    }

    /// Walk `CHATS_LIST (53)` pages with deduplication by chat ID and loop protection on
    /// repeated or zero markers.
    pub async fn list_all_deduped(
        &self,
        page_size: i32,
    ) -> Result<Vec<max_proto::payload::Chat>, ClientError> {
        let mut seen_markers = std::collections::HashSet::new();
        let mut seen_chats = std::collections::HashSet::new();
        let mut out = Vec::new();
        let mut marker = 0i64;
        loop {
            let resp = self.list_page(marker, page_size).await?;
            if resp.chats.is_empty() {
                break;
            }
            for chat in resp.chats {
                if seen_chats.insert(chat.id) {
                    out.push(chat);
                }
            }
            if resp.marker == 0 || resp.marker == marker || !seen_markers.insert(resp.marker) {
                break;
            }
            marker = resp.marker;
        }
        Ok(out)
    }

    /// Fetch media gallery items around `message_id` via `CHAT_MEDIA (51)`.
    /// Does not mutate cached chat message history.
    pub async fn get_media(
        &self,
        req: &ChatMediaRequest,
    ) -> Result<ChatMediaResponse, ClientError> {
        self.client.raw_rpc(Opcode::ChatMedia, req).await
    }

    /// Validate a chat, channel, or user link via `CHAT_CHECK_LINK (56)` without joining.
    pub async fn check_link(
        &self,
        link: impl Into<String>,
        link_type: ChatCheckLinkType,
    ) -> Result<(), ClientError> {
        let req = ChatCheckLinkRequest {
            link: link.into(),
            link_type,
        };
        self.client.raw_rpc_unit(Opcode::ChatCheckLink, &req).await
    }

    /// Fetch multi-pin states for one or more chats via `GET_PINNED_MESSAGE_STATES (240)`.
    pub async fn get_pinned_states(
        &self,
        chat_ids: Vec<ChatIdRef>,
    ) -> Result<GetPinnedMessageStatesResponse, ClientError> {
        let req = GetPinnedMessageStatesRequest { chat_ids };
        let resp: GetPinnedMessageStatesResponse = self
            .client
            .raw_rpc(Opcode::GetPinnedMessageStates, &req)
            .await?;
        {
            let mut cache = self
                .client
                .shared
                .cache
                .write()
                .unwrap_or_else(|e| e.into_inner());
            for state in &resp.pinned_messages_states {
                cache.apply_pinned_state(state);
            }
        }
        #[cfg(feature = "sqlite")]
        if let Some(sqlite) = self.client.shared.sqlite.clone() {
            for state in &resp.pinned_messages_states {
                sqlite.upsert_pinned_state(state).await?;
            }
        }
        Ok(resp)
    }

    /// Fetch a page of pinned messages via `PINNED_MESSAGES_GET (241)`.
    pub async fn get_pinned_messages(
        &self,
        req: &PinnedMessagesGetRequest,
    ) -> Result<PinnedMessagesGetResponse, ClientError> {
        self.client.raw_rpc(Opcode::PinnedMessagesGet, req).await
    }

    /// Pin, unpin one, or unpin all messages via `PINNED_MESSAGE_UPDATE (242)` (`qof.java:18`).
    /// On permission error, cached state is left untouched.
    pub async fn update_pinned_messages(
        &self,
        chat_id: ChatIdRef,
        action: PinnedAction,
        message_ids: Vec<i64>,
        for_me: Option<bool>,
        notify: Option<bool>,
    ) -> Result<PinnedMessagesStateEnvelope, ClientError> {
        let req = PinnedMessageUpdateV2Request {
            chat_id,
            action: action as i16,
            message_ids,
            for_me,
            notify,
        };
        let resp: PinnedMessagesStateEnvelope = self
            .client
            .raw_rpc(Opcode::PinnedMessageUpdate, &req)
            .await?;
        if let Some(state) = &resp.pinned_messages_state {
            self.client
                .shared
                .cache
                .write()
                .unwrap_or_else(|e| e.into_inner())
                .apply_pinned_state(state);
            #[cfg(feature = "sqlite")]
            if let Some(sqlite) = self.client.shared.sqlite.clone() {
                sqlite.upsert_pinned_state(state).await?;
            }
        }
        Ok(resp)
    }

    /// Toggle pin banner visibility via `CHAT_PIN_SET_VISIBILITY (86)` (`s74.java:167`).
    pub async fn set_pin_visibility(&self, chat_id: i64, show: bool) -> Result<(), ClientError> {
        let req = ChatPinSetVisibilityRequest { chat_id, show };
        self.client
            .raw_rpc_unit(Opcode::ChatPinSetVisibility, &req)
            .await
    }

    /// Update per-chat personal config via `CHAT_PERSONAL_CONFIG (61)` (`g74.java:55`).
    pub async fn set_personal_config(
        &self,
        chat_id: i64,
        hide_non_contact_bar: bool,
    ) -> Result<(), ClientError> {
        let req = ChatPersonalConfigRequest {
            chat_id,
            hide_non_contact_bar,
        };
        self.client
            .raw_rpc_unit(Opcode::ChatPersonalConfig, &req)
            .await
    }

    /// Hide a chat via `CHAT_HIDE (196)` (`ru3.java:102`) without deleting message history.
    pub async fn hide(&self, chat_id: i64) -> Result<(), ClientError> {
        let req = ChatHideRequest { chat_id };
        self.client.raw_rpc_unit(Opcode::ChatHide, &req).await
    }

    /// Fetch recommended chats via `CHAT_SUGGEST (300)` (`hr3.java:319`).
    pub async fn suggest(
        &self,
        chat_id: Option<i64>,
        folder_id: Option<String>,
        user_chat_ids: Vec<i64>,
    ) -> Result<ChatSuggestResponse, ClientError> {
        let req = ChatSuggestRequest {
            chat_id,
            folder_id: folder_id.filter(|f| !f.is_empty()),
            user_chat_ids,
        };
        self.client.raw_rpc(Opcode::ChatSuggest, &req).await
    }

    /// Read bot command menu via `CHAT_BOT_COMMANDS (144)` (`o1k.java:464`).
    /// Never triggers any button callback.
    pub async fn bot_commands(&self, chat_id: i64) -> Result<ChatBotCommandsResponse, ClientError> {
        let req = ChatBotCommandsRequest { chat_id };
        self.client.raw_rpc(Opcode::ChatBotCommands, &req).await
    }

    /// Fetch bot metadata via `BOT_INFO (145)` (`lc1.java:66`).
    pub async fn bot_info(&self, bot_id: i64) -> Result<BotInfoResponse, ClientError> {
        let req = BotInfoRequest { bot_id };
        self.client.raw_rpc(Opcode::BotInfo, &req).await
    }

    /// Update chat reaction settings via `CHAT_REACTIONS_SETTINGS_SET (257)` (`dg4.java:169`).
    pub async fn set_reactions_settings(
        &self,
        req: &ChatReactionsSettingsSetRequest,
    ) -> Result<ChatReactionsSettingsSetResponse, ClientError> {
        self.client
            .raw_rpc(Opcode::ChatReactionsSettingsSet, req)
            .await
    }

    /// Subscribe or unsubscribe to a chat or comment thread via `CHAT_SUBSCRIBE (75)`.
    pub async fn subscribe(
        &self,
        chat_id: i64,
        post_id: Option<i64>,
        subscribe: bool,
    ) -> Result<(), ClientError> {
        let normalized_post = post_id.unwrap_or(0);
        if chat_id == 0 {
            return Err(ClientError::InvalidArgument(
                "chat_id must be non-zero".into(),
            ));
        }
        let req = ChatSubscribeRequest {
            chat_id,
            post_id: (normalized_post != 0).then_some(normalized_post),
            subscribe,
        };
        self.client
            .raw_rpc_unit(Opcode::ChatSubscribe, &req)
            .await?;
        self.client
            .shared
            .cache
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .set_subscription(chat_id, normalized_post, subscribe);
        Ok(())
    }

    /// Re-send `CHAT_SUBSCRIBE (75)` for all currently active subscriptions after reconnect.
    pub async fn restore_active_subscriptions(&self) -> Result<usize, ClientError> {
        let subs: Vec<(i64, i64)> = self
            .client
            .shared
            .cache
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .active_subscriptions
            .iter()
            .copied()
            .collect();
        let mut restored = 0usize;
        for (chat_id, post_id) in subs {
            let req = ChatSubscribeRequest {
                chat_id,
                post_id: (post_id != 0).then_some(post_id),
                subscribe: true,
            };
            self.client
                .raw_rpc_unit(Opcode::ChatSubscribe, &req)
                .await?;
            restored += 1;
        }
        Ok(restored)
    }

    /// Fetch comment-thread counters via `GET_COMMENTS_UPDATES (91)` without touching
    /// main-chat unread counters. Rejects empty `post_ids`.
    pub async fn get_comments_updates(
        &self,
        chat_id: i64,
        post_ids: Vec<i64>,
    ) -> Result<GetCommentsUpdatesResponse, ClientError> {
        if post_ids.is_empty() {
            return Err(ClientError::InvalidArgument(
                "post_ids must not be empty".into(),
            ));
        }
        let req = GetCommentsUpdatesRequest { chat_id, post_ids };
        let resp: GetCommentsUpdatesResponse = self
            .client
            .raw_rpc(Opcode::GetCommentsUpdates, &req)
            .await?;
        {
            let mut cache = self
                .client
                .shared
                .cache
                .write()
                .unwrap_or_else(|e| e.into_inner());
            for item in &resp.comments_info_updates {
                if let Some(info) = &item.comments_info {
                    cache.set_comment_count(chat_id, item.post_id, info.total_count);
                }
            }
        }
        Ok(resp)
    }

    /// Fetch a single page of common chats via `CHAT_SEARCH_COMMON_PARTICIPANTS (198)`.
    ///
    /// Brief chat entries are merged via `ClientCache::merge_chat_summary` so existing
    /// full local `Chat` fields are never overwritten.
    pub async fn common_chats_page(
        &self,
        user_ids: Vec<i64>,
        count: Option<i32>,
        marker: Option<i64>,
    ) -> Result<CommonParticipantsResponse, ClientError> {
        if user_ids.is_empty() {
            return Err(ClientError::InvalidArgument(
                "user_ids must not be empty".into(),
            ));
        }
        let req = CommonParticipantsRequest::new(user_ids, count, marker);
        let resp: CommonParticipantsResponse = self
            .client
            .raw_rpc(Opcode::ChatSearchCommonParticipants, &req)
            .await?;
        {
            let mut cache = self
                .client
                .shared
                .cache
                .write()
                .unwrap_or_else(|e| e.into_inner());
            for chat in &resp.common_chats {
                cache.merge_chat_summary(chat.clone());
            }
        }
        Ok(resp)
    }

    /// Collect pages of common chats via `CHAT_SEARCH_COMMON_PARTICIPANTS (198)`,
    /// preserving first-seen order, deduplicating by `chat.id`, and stopping with a
    /// diagnostic if `has_more == true` with a missing or repeating `marker`.
    pub async fn common_chats_all(
        &self,
        user_ids: Vec<i64>,
        count: Option<i32>,
        max_pages: usize,
    ) -> Result<CommonChatsResult, ClientError> {
        if user_ids.is_empty() {
            return Err(ClientError::InvalidArgument(
                "user_ids must not be empty".into(),
            ));
        }
        let mut chats = Vec::new();
        let mut seen_chat_ids = std::collections::HashSet::new();
        let mut seen_markers = std::collections::HashSet::new();
        let mut marker: Option<i64> = None;
        let mut pages_fetched = 0usize;
        let mut has_more = false;
        let mut stopped_reason = None;

        while pages_fetched < max_pages {
            let page = self
                .common_chats_page(user_ids.clone(), count, marker)
                .await?;
            pages_fetched += 1;
            has_more = page.has_more;

            for chat in page.common_chats {
                if seen_chat_ids.insert(chat.id) {
                    chats.push(chat);
                }
            }

            if !has_more {
                marker = page.marker;
                break;
            }

            match page.marker {
                None => {
                    stopped_reason = Some(
                        "common_chats pagination stopped: hasMore=true with missing marker".into(),
                    );
                    marker = None;
                    break;
                }
                Some(next) => {
                    if marker == Some(next) || !seen_markers.insert(next) {
                        stopped_reason = Some(format!(
                            "common_chats pagination stopped: repeating marker {next}"
                        ));
                        marker = Some(next);
                        break;
                    }
                    marker = Some(next);
                }
            }
        }

        if has_more && stopped_reason.is_none() && pages_fetched >= max_pages {
            stopped_reason = Some(format!(
                "common_chats pagination stopped: reached max_pages ({max_pages})"
            ));
        }

        Ok(CommonChatsResult {
            chats,
            has_more,
            next_marker: marker,
            stopped_reason,
        })
    }
    /// Fetch organization cards by ID via `ORG_INFO (256)` (`kte.java:7-13`, `y9d.java:356`).
    /// Deduplicates IDs, skips network on empty input, and uses no unproven TTL cache.
    pub async fn org_info(
        &self,
        mut organization_ids: Vec<OrganizationId>,
    ) -> Result<OrgInfoResponse, ClientError> {
        organization_ids.sort_unstable();
        organization_ids.dedup();
        if organization_ids.is_empty() {
            return Ok(OrgInfoResponse::default());
        }
        let req = OrgInfoRequest { organization_ids };
        self.client.raw_rpc(Opcode::OrgInfo, &req).await
    }

    /// Resolve organization linkage for a chat via `ENTITY_ORG_INFO (308)` (`mr7.java:9-13`).
    /// Distinctly surfaces absent linkage (`organization: None`) vs access denial (`Err`).
    pub async fn entity_org_info(
        &self,
        chat_id: i64,
    ) -> Result<EntityOrgInfoResponse, ClientError> {
        let req = EntityOrgInfoRequest::for_chat(chat_id);
        self.client.raw_rpc(Opcode::EntityOrgInfo, &req).await
    }

    /// Fetch livestream metadata via `CHAT_LIVESTREAM_INFO (62)` (`py3.java:19,33-43`).
    ///
    /// Deduplicates `chat_ids`, skips network on empty input, batches requests at
    /// `LIVESTREAM_INFO_BATCH_SIZE` (`40`), and merges results monotonically by `update_time`.
    /// Playback API is intentionally out of scope until protocol boundary is confirmed (`LIVE-05`).
    pub async fn livestream_info(
        &self,
        mut chat_ids: Vec<i64>,
    ) -> Result<ChatLivestreamInfoResponse, ClientError> {
        chat_ids.sort_unstable();
        chat_ids.dedup();
        if chat_ids.is_empty() {
            return Ok(ChatLivestreamInfoResponse::default());
        }
        let mut merged = std::collections::BTreeMap::new();
        for chunk in chat_ids.chunks(max_proto::payload::LIVESTREAM_INFO_BATCH_SIZE) {
            let req = ChatLivestreamInfoRequest {
                chat_ids: chunk.to_vec(),
            };
            let resp: ChatLivestreamInfoResponse = self
                .client
                .raw_rpc(Opcode::ChatLivestreamInfo, &req)
                .await?;
            resp.merge_monotonic(&mut merged);
        }
        Ok(ChatLivestreamInfoResponse {
            live_streams: merged.into_values().collect(),
        })
    }

    /// Prepare a mini-app launch via `WEB_APP_INIT_DATA (160)` (`fk6.java:1079-1216`, `fjn.java`).
    ///
    /// Isolates concurrent launches per caller and discards late responses if `session_epoch`
    /// changes while the RPC is in flight (`APP-04`). Validates that the returned URL uses
    /// `https://` with a non-empty host (`APP-06`). Never opens a WebView, persists launch data,
    /// or triggers phone sharing (`106`).
    pub async fn prepare_web_app(
        &self,
        bot_id: i64,
        start_param: Option<String>,
        chat_id: Option<i64>,
    ) -> Result<max_proto::payload::WebAppInitDataResponse, ClientError> {
        let normalized_start = start_param.filter(|s| !s.trim().is_empty());
        let origin_epoch = self.client.session_epoch();
        let req = max_proto::payload::WebAppInitDataRequest {
            bot_id,
            start_param: normalized_start,
            chat_id,
        };
        let resp: max_proto::payload::WebAppInitDataResponse =
            self.client.raw_rpc(Opcode::WebAppInitData, &req).await?;
        if self.client.session_epoch() != origin_epoch {
            return Err(ClientError::Disconnected);
        }
        if resp.validated_url().is_none() {
            return Err(ClientError::InvalidArgument(
                "mini-app launch URL is missing or uses an unsupported scheme".into(),
            ));
        }
        Ok(resp)
    }

    /// Share the user's phone number with a mini-app via `PHONE_WEBAPP_SHARE (106)` (`m4d.java:889-1042`).
    ///
    /// Refuses immediately without network I/O unless `user_consented` is explicitly `true`
    /// (`APP-05`). Discards late responses if `session_epoch` changes while in flight.
    pub async fn share_phone_with_webapp(
        &self,
        bot_id: i64,
        user_consented: bool,
    ) -> Result<max_proto::payload::PhoneWebappShareResponse, ClientError> {
        if !user_consented {
            return Err(ClientError::InvalidArgument(
                "explicit user consent is required before sharing phone number".into(),
            ));
        }
        let origin_epoch = self.client.session_epoch();
        let req = max_proto::payload::PhoneWebappShareRequest { bot_id };
        let resp: max_proto::payload::PhoneWebappShareResponse =
            self.client.raw_rpc(Opcode::PhoneWebappShare, &req).await?;
        if self.client.session_epoch() != origin_epoch {
            return Err(ClientError::Disconnected);
        }
        Ok(resp)
    }

    /// Submit an external callback URL via `EXTERNAL_CALLBACK (105)` (`references/rumax/src/api/bots.rs:106-111`).
    ///
    /// Validates `https://` before sending and never includes the raw URL in error messages.
    /// Kept separate from inline button callbacks (`MessagesApi::send_callback`, `118`) and
    /// phone sharing (`106`).
    pub async fn submit_external_callback(
        &self,
        url: impl Into<String>,
    ) -> Result<(), ClientError> {
        let url = url.into();
        if !max_proto::payload::is_valid_https_webapp_url(&url) {
            return Err(ClientError::InvalidArgument(
                "external callback URL is missing or uses an unsupported scheme".into(),
            ));
        }
        let req = max_proto::payload::ExternalCallbackRequest { url };
        self.client
            .raw_rpc_unit(Opcode::ExternalCallback, &req)
            .await
    }

    // --- 0.36.0 · Groups, Channels, Admins, Join Requests & Moderation ---

    /// Create a group chat via `MSG_SEND (64)` with `CONTROL: event="new", chatType="CHAT"` (`CHATX-01`).
    pub async fn create_group(
        &self,
        title: impl Into<String>,
        participant_ids: Vec<i64>,
        notify: bool,
    ) -> Result<max_proto::payload::MsgSendResponse, ClientError> {
        let cid = max_core::Clock::now_millis(&max_core::SystemClock);
        let req = max_proto::payload::CreateChatRequest::group(cid, title, participant_ids, notify);
        let resp: max_proto::payload::MsgSendResponse =
            self.client.raw_rpc(Opcode::MsgSend, &req).await?;
        if let Some(chat) = &resp.chat {
            self.persist_updated_chat_safe(chat).await?;
        }
        Ok(resp)
    }

    /// Create a channel via `MSG_SEND (64)` with `CONTROL: event="new", chatType="CHANNEL"` (`CHATX-01`).
    pub async fn create_channel(
        &self,
        title: impl Into<String>,
        participant_ids: Vec<i64>,
        notify: bool,
    ) -> Result<max_proto::payload::MsgSendResponse, ClientError> {
        let cid = max_core::Clock::now_millis(&max_core::SystemClock);
        let req =
            max_proto::payload::CreateChatRequest::channel(cid, title, participant_ids, notify);
        let resp: max_proto::payload::MsgSendResponse =
            self.client.raw_rpc(Opcode::MsgSend, &req).await?;
        if let Some(chat) = &resp.chat {
            self.persist_updated_chat_safe(chat).await?;
        }
        Ok(resp)
    }

    async fn persist_updated_chat_safe(
        &self,
        chat: &max_proto::payload::Chat,
    ) -> Result<(), ClientError> {
        self.client
            .shared
            .cache
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .upsert_chat(chat.clone());
        #[cfg(feature = "sqlite")]
        if let Some(sqlite) = self.client.shared.sqlite.clone() {
            sqlite.upsert_chat(chat).await.map_err(|err| {
                crate::runtime::map_storage_error(&self.client.shared, "upsert_chat", err)
            })?;
        }
        Ok(())
    }

    /// Update chat or channel description via `CHAT_UPDATE (55)` (`CHATX-01`).
    pub async fn set_description(
        &self,
        chat_id: i64,
        description: impl Into<String>,
    ) -> Result<ChatUpdateResponse, ClientError> {
        let req = ChatUpdateRequest::set_description(chat_id, description);
        let resp: ChatUpdateResponse = self.client.raw_rpc(Opcode::ChatUpdate, &req).await?;
        if let Some(chat) = &resp.chat {
            self.persist_updated_chat_safe(chat).await?;
        }
        Ok(resp)
    }

    /// Set chat or channel avatar using an uploaded `photo_token` via `CHAT_UPDATE (55)` (`CHATX-01`).
    pub async fn set_chat_photo(
        &self,
        chat_id: i64,
        photo_token: impl Into<String>,
    ) -> Result<ChatUpdateResponse, ClientError> {
        let req = ChatUpdateRequest::set_photo_token(chat_id, photo_token);
        let resp: ChatUpdateResponse = self.client.raw_rpc(Opcode::ChatUpdate, &req).await?;
        if let Some(chat) = &resp.chat {
            self.persist_updated_chat_safe(chat).await?;
        }
        Ok(resp)
    }

    /// Set chat/channel access (`PUBLIC`/`PRIVATE`) and optional link via `CHAT_UPDATE (55)` (`CHATX-01`).
    pub async fn set_chat_access(
        &self,
        chat_id: i64,
        access: impl Into<String>,
        link: Option<String>,
    ) -> Result<ChatUpdateResponse, ClientError> {
        let req = ChatUpdateRequest::set_access(chat_id, access, link);
        let resp: ChatUpdateResponse = self.client.raw_rpc(Opcode::ChatUpdate, &req).await?;
        if let Some(chat) = &resp.chat {
            self.persist_updated_chat_safe(chat).await?;
        }
        Ok(resp)
    }

    /// Revoke and rotate private invite link via `CHAT_UPDATE (55)` (`CHATX-01`).
    pub async fn refresh_invite_link(
        &self,
        chat_id: i64,
    ) -> Result<ChatUpdateResponse, ClientError> {
        let req = ChatUpdateRequest::refresh_invite_link(chat_id);
        let resp: ChatUpdateResponse = self.client.raw_rpc(Opcode::ChatUpdate, &req).await?;
        if let Some(chat) = &resp.chat {
            self.persist_updated_chat_safe(chat).await?;
        }
        Ok(resp)
    }

    /// Assign group administrator via `CHAT_UPDATE (55)` with string permissions and optional alias
    /// (`CHATX-02`). Never retries via opcode `77` on error.
    pub async fn assign_admin(
        &self,
        chat_id: i64,
        user_id: i64,
        permissions: Vec<max_proto::payload::ChatAdminPermission>,
        alias: Option<String>,
    ) -> Result<ChatUpdateResponse, ClientError> {
        let wire_perms = permissions
            .into_iter()
            .map(|p| p.as_wire_name().to_owned())
            .collect();
        let req = ChatUpdateRequest::assign_admin_55(chat_id, user_id, wire_perms, alias);
        let resp: ChatUpdateResponse = self.client.raw_rpc(Opcode::ChatUpdate, &req).await?;
        if let Some(chat) = &resp.chat {
            self.persist_updated_chat_safe(chat).await?;
        }
        Ok(resp)
    }

    /// Assign channel administrator via `CHAT_MEMBERS_UPDATE (77)` with bitmask permissions and
    /// `showHistory` (`CHATX-02`). Never retries via opcode `55` on error.
    pub async fn assign_admin_with_history(
        &self,
        chat_id: i64,
        user_id: i64,
        permissions: Vec<max_proto::payload::ChatAdminPermission>,
        show_history: bool,
    ) -> Result<ChatMembersUpdateResponse, ClientError> {
        let mask = max_proto::payload::ChatAdminPermission::bitmask(&permissions);
        let req = max_proto::payload::ChatAdminMembersUpdateRequest {
            chat_id,
            operation: "add".to_owned(),
            members: vec![max_proto::payload::MemberTarget { user_id }],
            member_type: "ADMIN".to_owned(),
            show_history: Some(show_history),
            permissions: (mask != 0).then_some(mask),
        };
        let resp: ChatMembersUpdateResponse =
            self.client.raw_rpc(Opcode::ChatMembersUpdate, &req).await?;
        if let Some(chat) = &resp.chat {
            self.persist_updated_chat_safe(chat).await?;
        }
        Ok(resp)
    }

    /// Revoke group administrator via `CHAT_UPDATE (55)` (`CHATX-02`).
    pub async fn revoke_admin(
        &self,
        chat_id: i64,
        user_id: i64,
    ) -> Result<ChatUpdateResponse, ClientError> {
        let req = ChatUpdateRequest::revoke_admin_55(chat_id, user_id);
        let resp: ChatUpdateResponse = self.client.raw_rpc(Opcode::ChatUpdate, &req).await?;
        if let Some(chat) = &resp.chat {
            self.persist_updated_chat_safe(chat).await?;
        }
        Ok(resp)
    }

    /// Transfer channel/chat ownership via `CHAT_UPDATE (55)` (`changeOwnerId`, `CHATX-02`).
    pub async fn transfer_channel_ownership(
        &self,
        chat_id: i64,
        new_owner_id: i64,
    ) -> Result<ChatUpdateResponse, ClientError> {
        let req = ChatUpdateRequest::transfer_ownership(chat_id, new_owner_id);
        let resp: ChatUpdateResponse = self.client.raw_rpc(Opcode::ChatUpdate, &req).await?;
        if let Some(chat) = &resp.chat {
            self.persist_updated_chat_safe(chat).await?;
        }
        Ok(resp)
    }

    /// List pending join requests via `CHAT_MEMBERS (59)` with `type="JOIN_REQUEST"` (`CHATX-03`).
    pub async fn get_join_requests(
        &self,
        chat_id: i64,
        marker: Option<i64>,
        count: Option<i32>,
    ) -> Result<ChatMembersResponse, ClientError> {
        self.members(
            chat_id,
            Some("JOIN_REQUEST".to_owned()),
            marker,
            Some(count.unwrap_or(100)),
            None,
        )
        .await
    }

    /// Approve pending join requests via `CHAT_MEMBERS_UPDATE (77)` (`CHATX-03`).
    pub async fn confirm_join_requests(
        &self,
        chat_id: i64,
        user_ids: Vec<i64>,
        show_history: bool,
    ) -> Result<ChatMembersUpdateResponse, ClientError> {
        let req = max_proto::payload::JoinRequestsUpdateRequest {
            chat_id,
            user_ids,
            operation: "add".to_owned(),
            member_type: Some("JOIN_REQUEST".to_owned()),
            show_history: Some(show_history),
        };
        let resp: ChatMembersUpdateResponse =
            self.client.raw_rpc(Opcode::ChatMembersUpdate, &req).await?;
        if let Some(chat) = &resp.chat {
            self.persist_updated_chat_safe(chat).await?;
        }
        Ok(resp)
    }

    /// Decline pending join requests via `CHAT_MEMBERS_UPDATE (77)` (`CHATX-03`).
    pub async fn decline_join_requests(
        &self,
        chat_id: i64,
        user_ids: Vec<i64>,
    ) -> Result<ChatMembersUpdateResponse, ClientError> {
        let req = max_proto::payload::JoinRequestsUpdateRequest {
            chat_id,
            user_ids,
            operation: "remove".to_owned(),
            member_type: None,
            show_history: None,
        };
        let resp: ChatMembersUpdateResponse =
            self.client.raw_rpc(Opcode::ChatMembersUpdate, &req).await?;
        if let Some(chat) = &resp.chat {
            self.persist_updated_chat_safe(chat).await?;
        }
        Ok(resp)
    }

    /// Toggle channel comments via `CHAT_UPDATE (55)` (`options.COMMENTS`, `CHATX-04`).
    pub async fn set_channel_comments(
        &self,
        chat_id: i64,
        enabled: bool,
    ) -> Result<ChatUpdateResponse, ClientError> {
        self.set_channel_options(chat_id, Some(enabled), None, None)
            .await
    }

    /// Update channel options (`COMMENTS`, `SIGN_ADMIN`, `JOIN_REQUEST`) via `CHAT_UPDATE (55)` (`CHATX-04`).
    pub async fn set_channel_options(
        &self,
        chat_id: i64,
        comments: Option<bool>,
        signatures: Option<bool>,
        join_request: Option<bool>,
    ) -> Result<ChatUpdateResponse, ClientError> {
        let mut options = std::collections::BTreeMap::new();
        if let Some(c) = comments {
            options.insert("COMMENTS".to_owned(), rmpv::Value::Boolean(c));
        }
        if let Some(s) = signatures {
            options.insert("SIGN_ADMIN".to_owned(), rmpv::Value::Boolean(s));
        }
        if let Some(j) = join_request {
            options.insert("JOIN_REQUEST".to_owned(), rmpv::Value::Boolean(j));
        }
        if options.is_empty() {
            return Err(ClientError::InvalidArgument(
                "at least one channel option must be specified".into(),
            ));
        }
        let req = ChatUpdateRequest {
            chat_id,
            options: Some(options),
            ..Default::default()
        };
        let resp: ChatUpdateResponse = self.client.raw_rpc(Opcode::ChatUpdate, &req).await?;
        if let Some(chat) = &resp.chat {
            self.persist_updated_chat_safe(chat).await?;
        }
        Ok(resp)
    }

    /// Block a comment author from the channel via `CHAT_MEMBERS_UPDATE (77)` (`CHATX-04`).
    pub async fn block_comment_author(
        &self,
        chat_id: i64,
        user_id: i64,
    ) -> Result<ChatMembersUpdateResponse, ClientError> {
        let req = max_proto::payload::ChatAdminMembersUpdateRequest {
            chat_id,
            operation: "add".to_owned(),
            members: vec![max_proto::payload::MemberTarget { user_id }],
            member_type: "BLOCKED".to_owned(),
            show_history: None,
            permissions: None,
        };
        self.client.raw_rpc(Opcode::ChatMembersUpdate, &req).await
    }

    /// Set mute deadline (`dontDisturbUntil`) for a chat via `CONFIG (22)` (`CHATX-04`).
    pub async fn set_chat_mute(
        &self,
        chat_id: i64,
        dont_disturb_until: i64,
    ) -> Result<(), ClientError> {
        let mut chats = std::collections::BTreeMap::new();
        chats.insert(
            chat_id.to_string(),
            rmpv::Value::Map(vec![(
                rmpv::Value::from("dontDisturbUntil"),
                rmpv::Value::from(dont_disturb_until),
            )]),
        );
        let req = max_proto::payload::ConfigUpdateRequest {
            settings: Some(max_proto::payload::AccountSettingsPatch {
                chats: Some(chats),
                ..Default::default()
            }),
            ..Default::default()
        };
        self.client.raw_rpc_unit(Opcode::Config, &req).await
    }

    /// Update partial user settings via `CONFIG (22)` (`CHATX-04`).
    pub async fn update_user_settings(
        &self,
        user_settings: std::collections::BTreeMap<String, rmpv::Value>,
    ) -> Result<(), ClientError> {
        let req = max_proto::payload::ConfigUpdateRequest {
            settings: Some(max_proto::payload::AccountSettingsPatch {
                user: Some(user_settings),
                ..Default::default()
            }),
            ..Default::default()
        };
        self.client.raw_rpc_unit(Opcode::Config, &req).await
    }

    /// Fetch complaint reason catalog via `COMPLAIN_REASONS_GET (162)` (`CHATX-05`).
    pub async fn get_complaint_reasons(
        &self,
        complain_sync: i64,
    ) -> Result<max_proto::payload::ComplaintReasonsResponse, ClientError> {
        let req = max_proto::payload::ComplaintReasonsRequest { complain_sync };
        self.client.raw_rpc(Opcode::ComplainReasonsGet, &req).await
    }

    /// Submit a complaint via `COMPLAIN (161)` (`hr3.java:293-310`, `CHATX-05`).
    pub async fn send_complaint(
        &self,
        req: max_proto::payload::ComplaintRequest,
    ) -> Result<(), ClientError> {
        if req.ids.is_empty() {
            return Err(ClientError::InvalidArgument(
                "complaint ids must not be empty".into(),
            ));
        }
        self.client.raw_rpc_unit(Opcode::Complain, &req).await
    }

    /// Submit a chat complaint via `CHAT_COMPLAIN (117)` (`CHATX-05`).
    pub async fn chat_complain(
        &self,
        chat_id: i64,
        complaint: Option<String>,
    ) -> Result<(), ClientError> {
        let req = max_proto::payload::ChatComplainRequest { chat_id, complaint };
        self.client.raw_rpc_unit(Opcode::ChatComplain, &req).await
    }

    /// Load history for a specific channel post comment thread via `CHAT_HISTORY (49)` with
    /// `postId` (`CHATX-07`). Never modifies the main chat's unread count or preview.
    pub async fn get_comment_thread_history(
        &self,
        chat_id: i64,
        post_id: i64,
        from: i64,
        backward: i32,
    ) -> Result<max_proto::payload::ChatHistoryResponse, ClientError> {
        let req = max_proto::payload::CommentThreadHistoryRequest {
            chat_id,
            post_id,
            from,
            forward: 0,
            backward,
            get_chat: false,
            get_messages: true,
            item_type: "REGULAR".to_owned(),
        };
        self.client.raw_rpc(Opcode::ChatHistory, &req).await
    }

    /// Reply inside a specific channel post comment thread via `MSG_SEND (64)` with `postId`
    /// (`CHATX-07`). Leaves main chat unread count and preview untouched.
    pub async fn reply_comment(
        &self,
        chat_id: i64,
        post_id: i64,
        text: impl Into<String>,
    ) -> Result<max_proto::payload::MsgSendResponse, ClientError> {
        let cid = max_core::Clock::now_millis(&max_core::SystemClock);
        let mut req =
            max_proto::payload::MsgSendRequest::text(chat_id, None, cid, text.into(), None);
        req.post_id = Some(post_id);
        self.client.raw_rpc(Opcode::MsgSend, &req).await
    }
}

/// Aggregated result of paginated `CHAT_SEARCH_COMMON_PARTICIPANTS (198)` traversal.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CommonChatsResult {
    pub chats: Vec<max_proto::payload::Chat>,
    pub has_more: bool,
    pub next_marker: Option<i64>,
    pub stopped_reason: Option<String>,
}

// ---------------------------------------------------------------------------
// 0.86.0 · UnifiedSearchSession & SearchSuggests source (SEARCH-01..05)
// ---------------------------------------------------------------------------

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum SearchSource {
    Local,
    Server,
    /// Zero-state recommendations (`SearchSuggestsLoader` / `chats_list_search_suggests_header`, MAX `26.46.0`).
    Suggests,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum SourceReadiness {
    Pending,
    Ready,
    Partial(String),
    Unavailable(String),
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct UnifiedSearchQuery {
    pub text: String,
    pub sources: Vec<SearchSource>,
    pub chat_id: Option<i64>,
    pub author_id: Option<i64>,
    pub from_ms: Option<i64>,
    pub to_ms: Option<i64>,
    pub content_kinds: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct UnifiedSearchHit {
    pub chat_id: i64,
    pub message_id: i64,
    pub author_id: Option<i64>,
    pub timestamp_ms: i64,
    pub version: u64,
    pub score: i32,
    pub source: SearchSource,
    pub snippet: String,
    pub content_kind: String,
    pub focus_target_message_id: i64,
}

#[derive(Debug, Clone, Default)]
pub struct UnifiedSearchSession {
    generation: u64,
    cancelled: bool,
    query: Option<UnifiedSearchQuery>,
    readiness: std::collections::BTreeMap<SearchSource, SourceReadiness>,
    hits: std::collections::BTreeMap<(i64, i64), UnifiedSearchHit>,
}

impl UnifiedSearchSession {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled
    }

    pub fn start_query(&mut self, query: UnifiedSearchQuery) -> u64 {
        self.generation = self.generation.saturating_add(1);
        self.cancelled = false;
        self.readiness.clear();
        self.hits.clear();
        for &src in &query.sources {
            self.readiness.insert(src, SourceReadiness::Pending);
        }
        self.query = Some(query);
        self.generation
    }

    pub fn cancel(&mut self) {
        self.generation = self.generation.saturating_add(1);
        self.cancelled = true;
    }

    pub fn readiness(&self, source: SearchSource) -> Option<&SourceReadiness> {
        self.readiness.get(&source)
    }

    pub fn overall_readiness(&self) -> SourceReadiness {
        if self.readiness.is_empty() {
            return SourceReadiness::Pending;
        }
        let mut any_ready = false;
        let mut partial_reason: Option<String> = None;
        for state in self.readiness.values() {
            match state {
                SourceReadiness::Ready => any_ready = true,
                SourceReadiness::Partial(r) => {
                    any_ready = true;
                    if partial_reason.is_none() {
                        partial_reason = Some(r.clone());
                    }
                }
                SourceReadiness::Unavailable(r) => {
                    if partial_reason.is_none() {
                        partial_reason = Some(r.clone());
                    }
                }
                SourceReadiness::Pending => {}
            }
        }
        match (any_ready, partial_reason) {
            (true, Some(r)) => SourceReadiness::Partial(r),
            (true, None) => SourceReadiness::Ready,
            (false, Some(r)) => SourceReadiness::Unavailable(r),
            (false, None) => SourceReadiness::Pending,
        }
    }

    /// Applies a page of search results only if `page_generation` matches the active query.
    pub fn apply_page(
        &mut self,
        page_generation: u64,
        source: SearchSource,
        page: Vec<UnifiedSearchHit>,
        readiness: SourceReadiness,
    ) -> bool {
        if self.cancelled || page_generation != self.generation {
            return false;
        }
        self.readiness.insert(source, readiness);
        for hit in page {
            if let Some(q) = &self.query {
                if let Some(cid) = q.chat_id {
                    if hit.chat_id != cid {
                        continue;
                    }
                }
                if let Some(aid) = q.author_id {
                    if hit.author_id != Some(aid) {
                        continue;
                    }
                }
                if let Some(from) = q.from_ms {
                    if hit.timestamp_ms < from {
                        continue;
                    }
                }
                if let Some(to) = q.to_ms {
                    if hit.timestamp_ms > to {
                        continue;
                    }
                }
                if !q.content_kinds.is_empty()
                    && !q.content_kinds.iter().any(|k| k == &hit.content_kind)
                {
                    continue;
                }
            }
            let key = (hit.chat_id, hit.message_id);
            match self.hits.get(&key) {
                Some(existing) if existing.version > hit.version => {}
                Some(existing) if existing.version == hit.version && existing.score > hit.score => {
                }
                _ => {
                    self.hits.insert(key, hit);
                }
            }
        }
        true
    }

    pub fn remove_hit(&mut self, chat_id: i64, message_id: i64) -> bool {
        self.hits.remove(&(chat_id, message_id)).is_some()
    }

    /// Returns merged hits ordered with local results first, then score desc, timestamp desc, key asc.
    pub fn merged_hits(&self) -> Vec<UnifiedSearchHit> {
        let mut out: Vec<UnifiedSearchHit> = self.hits.values().cloned().collect();
        out.sort_by(|a, b| {
            let src_rank = |s: SearchSource| match s {
                SearchSource::Local => 0u8,
                SearchSource::Server => 1u8,
                SearchSource::Suggests => 2u8,
            };
            src_rank(a.source)
                .cmp(&src_rank(b.source))
                .then_with(|| b.score.cmp(&a.score))
                .then_with(|| b.timestamp_ms.cmp(&a.timestamp_ms))
                .then_with(|| a.chat_id.cmp(&b.chat_id))
                .then_with(|| a.message_id.cmp(&b.message_id))
        });
        out
    }
}

// ---------------------------------------------------------------------------
// 0.88.0 · CapabilityEvaluator & ChannelAdminSection (CAP-01..05)
// ---------------------------------------------------------------------------

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum ChannelAdminSection {
    Posts,
    Stories,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum CapabilityAction {
    SendMessage,
    EditMessage,
    DeleteMessage,
    PostInChannel,
    /// Requires `stories_channel_entry_point` (`stories-channel-entry-point`, MAX `26.46.0`) and Stories admin right.
    PostStories,
    DeleteOtherStories,
    ManageAdmins,
    ReplyInThread,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum CapabilityStatus {
    Allowed,
    Denied,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum MemberRole {
    Owner,
    Admin,
    Member,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CapabilityContext {
    pub transport_connected: bool,
    pub feature_enabled: bool,
    pub snapshot_complete: bool,
    pub chat_restricted: bool,
    pub role: Option<MemberRole>,
    pub admin_sections: std::collections::BTreeSet<ChannelAdminSection>,
    pub can_delete_other_stories: Option<bool>,
    pub stories_channel_entry_point: bool,
    pub epoch: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CapabilityDecision {
    pub status: CapabilityStatus,
    pub reason: String,
    pub source: String,
    pub checked_at_ms: i64,
}

#[derive(Debug, Clone, Default)]
pub struct CapabilityEvaluator {
    epoch: u64,
    cache: std::collections::BTreeMap<(i64, CapabilityAction), (u64, CapabilityDecision)>,
}

impl CapabilityEvaluator {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn invalidate_all(&mut self) {
        self.epoch = self.epoch.saturating_add(1);
        self.cache.clear();
    }

    pub fn invalidate_chat(&mut self, chat_id: i64) {
        self.cache.retain(|(cid, _), _| *cid != chat_id);
    }

    /// Evaluates capability strictly: missing or incomplete data always yields `Unknown`, never `Allowed`.
    pub fn evaluate(
        &mut self,
        chat_id: i64,
        action: CapabilityAction,
        ctx: &CapabilityContext,
        now_ms: i64,
    ) -> CapabilityDecision {
        let decision = self.compute(action, ctx, now_ms);
        self.cache.insert(
            (chat_id, action),
            (self.epoch.max(ctx.epoch), decision.clone()),
        );
        decision
    }

    pub fn cached(&self, chat_id: i64, action: CapabilityAction) -> Option<&CapabilityDecision> {
        let (ep, dec) = self.cache.get(&(chat_id, action))?;
        if *ep < self.epoch {
            return None;
        }
        Some(dec)
    }

    fn compute(
        &self,
        action: CapabilityAction,
        ctx: &CapabilityContext,
        now_ms: i64,
    ) -> CapabilityDecision {
        let make = |status: CapabilityStatus, reason: &str, source: &str| CapabilityDecision {
            status,
            reason: reason.to_owned(),
            source: source.to_owned(),
            checked_at_ms: now_ms,
        };

        if !ctx.feature_enabled {
            return make(
                CapabilityStatus::Denied,
                "feature disabled in build",
                "build_features",
            );
        }
        if !ctx.transport_connected {
            return make(
                CapabilityStatus::Unknown,
                "transport disconnected",
                "transport",
            );
        }
        if !ctx.snapshot_complete {
            return make(
                CapabilityStatus::Unknown,
                "incomplete role snapshot",
                "snapshot",
            );
        }
        let Some(role) = ctx.role else {
            return make(CapabilityStatus::Unknown, "missing member role", "snapshot");
        };
        if ctx.chat_restricted
            && matches!(
                action,
                CapabilityAction::SendMessage | CapabilityAction::ReplyInThread
            )
        {
            return make(
                CapabilityStatus::Denied,
                "chat is restricted",
                "chat_policy",
            );
        }

        match action {
            CapabilityAction::SendMessage | CapabilityAction::ReplyInThread => {
                make(CapabilityStatus::Allowed, "member permitted", "role")
            }
            CapabilityAction::EditMessage | CapabilityAction::DeleteMessage => match role {
                MemberRole::Owner | MemberRole::Admin => {
                    make(CapabilityStatus::Allowed, "moderator role", "role")
                }
                MemberRole::Member => make(
                    CapabilityStatus::Unknown,
                    "depends on message authorship",
                    "role",
                ),
            },
            CapabilityAction::PostInChannel => match role {
                MemberRole::Owner => make(CapabilityStatus::Allowed, "owner", "role"),
                MemberRole::Admin if ctx.admin_sections.contains(&ChannelAdminSection::Posts) => {
                    make(
                        CapabilityStatus::Allowed,
                        "admin posts section",
                        "admin_section",
                    )
                }
                _ => make(
                    CapabilityStatus::Denied,
                    "missing posts admin right",
                    "admin_section",
                ),
            },
            CapabilityAction::PostStories => {
                if !ctx.stories_channel_entry_point {
                    return make(
                        CapabilityStatus::Denied,
                        "stories_channel_entry_point disabled",
                        "pms_flag",
                    );
                }
                match role {
                    MemberRole::Owner => make(CapabilityStatus::Allowed, "owner", "role"),
                    MemberRole::Admin
                        if ctx.admin_sections.contains(&ChannelAdminSection::Stories) =>
                    {
                        make(
                            CapabilityStatus::Allowed,
                            "admin stories section",
                            "admin_section",
                        )
                    }
                    _ => make(
                        CapabilityStatus::Denied,
                        "missing stories admin right",
                        "admin_section",
                    ),
                }
            }
            CapabilityAction::DeleteOtherStories => {
                if !ctx.stories_channel_entry_point {
                    return make(
                        CapabilityStatus::Denied,
                        "stories_channel_entry_point disabled",
                        "pms_flag",
                    );
                }
                match (role, ctx.can_delete_other_stories) {
                    (MemberRole::Owner, _) => make(CapabilityStatus::Allowed, "owner", "role"),
                    (MemberRole::Admin, Some(true)) => make(
                        CapabilityStatus::Allowed,
                        "explicit stories delete right",
                        "admin_section",
                    ),
                    (MemberRole::Admin, Some(false)) | (MemberRole::Member, _) => make(
                        CapabilityStatus::Denied,
                        "cannot delete other stories",
                        "admin_section",
                    ),
                    (MemberRole::Admin, None) => make(
                        CapabilityStatus::Unknown,
                        "stories delete right absent in snapshot",
                        "snapshot",
                    ),
                }
            }
            CapabilityAction::ManageAdmins => match role {
                MemberRole::Owner => make(CapabilityStatus::Allowed, "owner", "role"),
                _ => make(CapabilityStatus::Denied, "owner only", "role"),
            },
        }
    }
}

// ---------------------------------------------------------------------------
// 0.98.0 · ModerationRule, ModerationCard & ModerationQueue (MOD-01..05)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ModerationAction {
    DeleteMessage,
    WarnUser,
    MuteUser,
    BanUser,
    Dismiss,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ModerationRule {
    pub rule_id: String,
    pub chat_id: i64,
    pub description: String,
    pub suggested_action: ModerationAction,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ModerationRuleMatch {
    pub rule_id: String,
    pub explanation: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ModerationCardStatus {
    Open,
    Resolved { action: ModerationAction },
    ReopenedForReview { reason: String },
    TargetDeleted,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ModerationCard {
    pub card_id: String,
    pub chat_id: i64,
    pub target_message_id: i64,
    pub target_revision: u64,
    pub due_at_ms: Option<i64>,
    pub matched_rule: ModerationRuleMatch,
    pub available_actions: Vec<ModerationAction>,
    pub status: ModerationCardStatus,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ModerationDryRunPreview {
    pub card_id: String,
    pub action: ModerationAction,
    pub allowed: bool,
    pub reason: String,
}

/// Compact audit entry without message content or personal text (`MOD-03`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ModerationAuditEntry {
    pub card_id: String,
    pub chat_id: i64,
    pub moderator_id: i64,
    pub action: ModerationAction,
    pub target_revision: u64,
    pub decided_at_ms: i64,
    pub succeeded: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModerationDecisionError {
    CardNotFound,
    AlreadyResolved,
    RevisionConflict { expected: u64, actual: u64 },
    TargetDeleted,
    PermissionDenied { reason: String },
}

#[derive(Debug, Default)]
pub struct ModerationQueue {
    cards: std::collections::BTreeMap<String, ModerationCard>,
    audit_log: Vec<ModerationAuditEntry>,
}

impl ModerationQueue {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn enqueue(&mut self, card: ModerationCard) {
        self.cards.insert(card.card_id.clone(), card);
    }

    pub fn card(&self, card_id: &str) -> Option<&ModerationCard> {
        self.cards.get(card_id)
    }

    pub fn audit_log(&self) -> &[ModerationAuditEntry] {
        &self.audit_log
    }

    pub fn mark_target_deleted(&mut self, card_id: &str) -> bool {
        if let Some(card) = self.cards.get_mut(card_id) {
            card.status = ModerationCardStatus::TargetDeleted;
            return true;
        }
        false
    }

    pub fn preview_decision(
        &self,
        card_id: &str,
        action: ModerationAction,
        right_status: CapabilityStatus,
    ) -> ModerationDryRunPreview {
        let Some(card) = self.cards.get(card_id) else {
            return ModerationDryRunPreview {
                card_id: card_id.to_owned(),
                action,
                allowed: false,
                reason: "card not found".to_owned(),
            };
        };
        if matches!(card.status, ModerationCardStatus::TargetDeleted) {
            return ModerationDryRunPreview {
                card_id: card_id.to_owned(),
                action,
                allowed: false,
                reason: "target deleted".to_owned(),
            };
        }
        if !card.available_actions.contains(&action) {
            return ModerationDryRunPreview {
                card_id: card_id.to_owned(),
                action,
                allowed: false,
                reason: "action not allowed for card".to_owned(),
            };
        }
        let allowed = right_status == CapabilityStatus::Allowed;
        ModerationDryRunPreview {
            card_id: card_id.to_owned(),
            action,
            allowed,
            reason: if allowed {
                "ready".to_owned()
            } else {
                "moderator capability not confirmed".to_owned()
            },
        }
    }

    pub fn apply_decision(
        &mut self,
        req: ModerationDecisionRequest<'_>,
    ) -> Result<ModerationAuditEntry, ModerationDecisionError> {
        let Some(card) = self.cards.get_mut(req.card_id) else {
            return Err(ModerationDecisionError::CardNotFound);
        };
        match card.status {
            ModerationCardStatus::Resolved { .. } => {
                return Err(ModerationDecisionError::AlreadyResolved);
            }
            ModerationCardStatus::TargetDeleted => {
                return Err(ModerationDecisionError::TargetDeleted);
            }
            ModerationCardStatus::Open | ModerationCardStatus::ReopenedForReview { .. } => {}
        }
        if card.target_revision != req.expected_revision {
            return Err(ModerationDecisionError::RevisionConflict {
                expected: req.expected_revision,
                actual: card.target_revision,
            });
        }
        if req.right_status != CapabilityStatus::Allowed {
            return Err(ModerationDecisionError::PermissionDenied {
                reason: "moderator role revoked or unknown".to_owned(),
            });
        }
        if req.exec_ok {
            card.status = ModerationCardStatus::Resolved { action: req.action };
            card.target_revision = card.target_revision.saturating_add(1);
        } else {
            card.status = ModerationCardStatus::ReopenedForReview {
                reason: "execution outcome disputed or failed".to_owned(),
            };
        }
        let entry = ModerationAuditEntry {
            card_id: card.card_id.clone(),
            chat_id: card.chat_id,
            moderator_id: req.moderator_id,
            action: req.action,
            target_revision: card.target_revision,
            decided_at_ms: req.now_ms,
            succeeded: req.exec_ok,
        };
        self.audit_log.push(entry.clone());
        Ok(entry)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ModerationDecisionRequest<'a> {
    pub card_id: &'a str,
    pub moderator_id: i64,
    pub expected_revision: u64,
    pub action: ModerationAction,
    pub right_status: CapabilityStatus,
    pub exec_ok: bool,
    pub now_ms: i64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_01_05_stale_generation_merge_deletion_and_partial_failure() {
        let mut sess = UnifiedSearchSession::new();
        let g1 = sess.start_query(UnifiedSearchQuery {
            text: "rust".into(),
            sources: vec![
                SearchSource::Local,
                SearchSource::Server,
                SearchSource::Suggests,
            ],
            chat_id: None,
            author_id: None,
            from_ms: None,
            to_ms: None,
            content_kinds: vec![],
        });
        let g2 = sess.start_query(UnifiedSearchQuery {
            text: "max".into(),
            sources: vec![SearchSource::Local, SearchSource::Server],
            chat_id: None,
            author_id: None,
            from_ms: None,
            to_ms: None,
            content_kinds: vec![],
        });
        assert_ne!(g1, g2);

        let local_hit = UnifiedSearchHit {
            chat_id: 1,
            message_id: 10,
            author_id: Some(7),
            timestamp_ms: 1_000,
            version: 1,
            score: 50,
            source: SearchSource::Local,
            snippet: "max local".into(),
            content_kind: "text".into(),
            focus_target_message_id: 10,
        };
        // Late page from g1 is ignored.
        assert!(!sess.apply_page(
            g1,
            SearchSource::Local,
            vec![local_hit.clone()],
            SourceReadiness::Ready
        ));
        assert!(sess.merged_hits().is_empty());

        // Local succeeds first, server fails -> overall readiness is Partial.
        assert!(sess.apply_page(
            g2,
            SearchSource::Local,
            vec![local_hit],
            SourceReadiness::Ready
        ));
        assert!(sess.apply_page(
            g2,
            SearchSource::Server,
            vec![],
            SourceReadiness::Unavailable("network_timeout".into())
        ));
        assert!(matches!(
            sess.overall_readiness(),
            SourceReadiness::Partial(_)
        ));
        assert_eq!(sess.merged_hits().len(), 1);

        // Removing a hit deletes it from merged results.
        assert!(sess.remove_hit(1, 10));
        assert!(sess.merged_hits().is_empty());
    }

    #[test]
    fn cap_01_05_role_matrix_incomplete_snapshot_stories_flag_and_invalidation() {
        let mut eval = CapabilityEvaluator::new();
        let base_admin = CapabilityContext {
            transport_connected: true,
            feature_enabled: true,
            snapshot_complete: true,
            chat_restricted: false,
            role: Some(MemberRole::Admin),
            admin_sections: std::collections::BTreeSet::from([ChannelAdminSection::Posts]),
            can_delete_other_stories: None,
            stories_channel_entry_point: true,
            epoch: 1,
        };

        assert_eq!(
            eval.evaluate(10, CapabilityAction::PostInChannel, &base_admin, 1_000)
                .status,
            CapabilityStatus::Allowed
        );
        // Admin with Posts only cannot post Stories.
        assert_eq!(
            eval.evaluate(10, CapabilityAction::PostStories, &base_admin, 1_000)
                .status,
            CapabilityStatus::Denied
        );
        // Missing right info always yields Unknown, never Allowed.
        assert_eq!(
            eval.evaluate(10, CapabilityAction::DeleteOtherStories, &base_admin, 1_000)
                .status,
            CapabilityStatus::Unknown
        );
        // Incomplete snapshot yields Unknown.
        let mut incomplete = base_admin.clone();
        incomplete.snapshot_complete = false;
        assert_eq!(
            eval.evaluate(10, CapabilityAction::SendMessage, &incomplete, 1_000)
                .status,
            CapabilityStatus::Unknown
        );
        // Disconnected transport yields Unknown.
        let mut disconnected = base_admin;
        disconnected.transport_connected = false;
        assert_eq!(
            eval.evaluate(10, CapabilityAction::PostInChannel, &disconnected, 1_000)
                .status,
            CapabilityStatus::Unknown
        );
        // Invalidation clears cache.
        eval.invalidate_chat(10);
        assert!(eval.cached(10, CapabilityAction::PostInChannel).is_none());
    }

    #[test]
    fn mod_01_05_conflict_deleted_target_role_revoked_and_reopened() {
        let mut q = ModerationQueue::new();
        q.enqueue(ModerationCard {
            card_id: "m1".into(),
            chat_id: 10,
            target_message_id: 500,
            target_revision: 1,
            due_at_ms: Some(9_000),
            matched_rule: ModerationRuleMatch {
                rule_id: "spam".into(),
                explanation: "flood pattern".into(),
            },
            available_actions: vec![ModerationAction::DeleteMessage, ModerationAction::Dismiss],
            status: ModerationCardStatus::Open,
        });

        let dry = q.preview_decision(
            "m1",
            ModerationAction::DeleteMessage,
            CapabilityStatus::Allowed,
        );
        assert!(dry.allowed);

        // Failed execution reopens card for review.
        let e1 = q
            .apply_decision(ModerationDecisionRequest {
                card_id: "m1",
                moderator_id: 1,
                expected_revision: 1,
                action: ModerationAction::DeleteMessage,
                right_status: CapabilityStatus::Allowed,
                exec_ok: false,
                now_ms: 1_000,
            })
            .unwrap();
        assert!(!e1.succeeded);
        assert!(matches!(
            q.card("m1").unwrap().status,
            ModerationCardStatus::ReopenedForReview { .. }
        ));

        // Revoked role fails explicitly.
        assert!(matches!(
            q.apply_decision(ModerationDecisionRequest {
                card_id: "m1",
                moderator_id: 2,
                expected_revision: 1,
                action: ModerationAction::DeleteMessage,
                right_status: CapabilityStatus::Denied,
                exec_ok: true,
                now_ms: 1_100,
            }),
            Err(ModerationDecisionError::PermissionDenied { .. })
        ));

        // First moderator resolves; second moderator hits AlreadyResolved conflict.
        assert!(q
            .apply_decision(ModerationDecisionRequest {
                card_id: "m1",
                moderator_id: 1,
                expected_revision: 1,
                action: ModerationAction::DeleteMessage,
                right_status: CapabilityStatus::Allowed,
                exec_ok: true,
                now_ms: 1_200,
            })
            .is_ok());
        assert_eq!(
            q.apply_decision(ModerationDecisionRequest {
                card_id: "m1",
                moderator_id: 2,
                expected_revision: 1,
                action: ModerationAction::Dismiss,
                right_status: CapabilityStatus::Allowed,
                exec_ok: true,
                now_ms: 1_300,
            }),
            Err(ModerationDecisionError::AlreadyResolved)
        );
    }
}
