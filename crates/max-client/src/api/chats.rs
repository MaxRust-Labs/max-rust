use max_proto::payload::{
    ChatCheckLinkRequest, ChatCheckLinkType, ChatClearRequest, ChatDeleteRequest, ChatInfoRequest,
    ChatInfoResponse, ChatJoinRequest, ChatJoinResponse, ChatLeaveRequest, ChatLinkCreateRequest,
    ChatLinkCreateResponse, ChatLinkDeleteRequest, ChatLinksListRequest, ChatLinksListResponse,
    ChatMediaRequest, ChatMediaResponse, ChatMembersRequest, ChatMembersResponse,
    ChatMembersUpdateRequest, ChatMembersUpdateResponse, ChatSearchRequest, ChatSearchResponse,
    ChatUpdateRequest, ChatUpdateResponse, ChatsListRequest, ChatsListResponse, LinkInfoRequest,
    LinkInfoResponse, PublicSearchRequest, PublicSearchResponse,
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
}
