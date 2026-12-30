use std::collections::{BTreeMap, BTreeSet};

use max_proto::payload::{
    OwnerStoriesRequest, OwnerStoryRequest, Reaction, StoriesBatchRequest, StoriesBatchResponse,
    StoriesByOwnersRequest, StoriesByOwnersResponse, StoriesDeleteRequest, StoriesEditRequest,
    StoriesGetByStoryIdRequest, StoriesGetByStoryIdResponse, StoriesGetDetailedStatsRequest,
    StoriesGetDetailedStatsResponse, StoriesGetStatsRequest, StoriesGetStatsResponse,
    StoriesHistoryRequest, StoriesListByOwnerIdRequest, StoriesListRequest, StoriesListResponse,
    StoriesMarkRequest, StoriesReactRequest, StoriesSendRequest, StoriesSendResponse, Story,
    StoryDraft, StoryLayer, StoryOwner, StoryReaction, StoryTtl,
};
use max_proto::Opcode;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::error::ClientError;
use crate::MaxClient;

/// Stories API (`STORIES_*`, `client.stories()`).
pub struct StoriesApi<'a> {
    client: &'a MaxClient,
}

impl<'a> StoriesApi<'a> {
    pub(crate) fn new(client: &'a MaxClient) -> Self {
        Self { client }
    }

    pub async fn list(
        &self,
        marker: Option<i64>,
        count: Option<i32>,
    ) -> Result<StoriesListResponse, ClientError> {
        let req = StoriesListRequest { marker, count };
        self.client.raw_rpc(Opcode::StoriesList, &req).await
    }

    pub async fn list_by_owner(
        &self,
        owner_id: i64,
        marker: Option<i64>,
        count: Option<i32>,
    ) -> Result<StoriesListResponse, ClientError> {
        let req = StoriesListByOwnerIdRequest {
            owner_id,
            marker,
            count,
        };
        self.client
            .raw_rpc(Opcode::StoriesListByOwnerId, &req)
            .await
    }

    pub async fn get_by_ids(
        &self,
        story_ids: Vec<i64>,
    ) -> Result<StoriesGetByStoryIdResponse, ClientError> {
        let single = (story_ids.len() == 1).then(|| story_ids[0]);
        let req = StoriesGetByStoryIdRequest {
            story_ids,
            story_id: single,
        };
        self.client.raw_rpc(Opcode::StoriesGetByStoryId, &req).await
    }

    /// Fetch stories for users, chats and channels (210).
    pub async fn get_by_owners(
        &self,
        owners: Vec<StoryOwner>,
    ) -> Result<StoriesByOwnersResponse, ClientError> {
        if owners.is_empty() {
            return Err(ClientError::InvalidArgument(
                "owners cannot be empty".into(),
            ));
        }
        self.client
            .raw_rpc(
                Opcode::StoriesGetByOwnerId,
                &StoriesByOwnersRequest { owners },
            )
            .await
    }

    pub async fn get_for_owner(
        &self,
        owner: StoryOwner,
        story_ids: Vec<i64>,
    ) -> Result<StoriesGetByStoryIdResponse, ClientError> {
        if story_ids.is_empty() {
            return Err(ClientError::InvalidArgument(
                "story_ids cannot be empty".into(),
            ));
        }
        self.client
            .raw_rpc(
                Opcode::StoriesGetByStoryId,
                &OwnerStoriesRequest { owner, story_ids },
            )
            .await
    }

    /// Omit the reaction to remove it.
    pub async fn react_for_owner(
        &self,
        owner: StoryOwner,
        story_id: i64,
        reaction: Option<StoryReaction>,
    ) -> Result<(), ClientError> {
        self.client
            .raw_rpc_unit(
                Opcode::StoriesReact,
                &OwnerStoryRequest {
                    owner,
                    story_id,
                    reaction,
                },
            )
            .await
    }

    pub async fn mark_viewed_for_owner(
        &self,
        owner: StoryOwner,
        story_id: i64,
    ) -> Result<(), ClientError> {
        self.client
            .raw_rpc_unit(
                Opcode::StoriesMark,
                &OwnerStoryRequest {
                    owner,
                    story_id,
                    reaction: None,
                },
            )
            .await
    }

    /// Publish one or more stories using the MAX 26.45 wire format.
    pub async fn send_batch(
        &self,
        stories: Vec<StoryDraft>,
    ) -> Result<StoriesBatchResponse, ClientError> {
        if stories.is_empty() {
            return Err(ClientError::InvalidArgument(
                "stories cannot be empty".into(),
            ));
        }
        self.client
            .raw_rpc(Opcode::StoriesSend, &StoriesBatchRequest { stories })
            .await
    }

    /// Legacy single-story request. Use send_batch for MAX 26.45.
    pub async fn send(&self, req: StoriesSendRequest) -> Result<StoriesSendResponse, ClientError> {
        self.client.raw_rpc(Opcode::StoriesSend, &req).await
    }

    pub async fn react(
        &self,
        story_id: i64,
        owner_id: i64,
        emoji: impl Into<String>,
    ) -> Result<(), ClientError> {
        let req = StoriesReactRequest {
            story_id,
            owner_id,
            reaction: Reaction::emoji(emoji),
        };
        self.client.raw_rpc_unit(Opcode::StoriesReact, &req).await
    }

    pub async fn mark_viewed(&self, story_id: i64, owner_id: i64) -> Result<(), ClientError> {
        let req = StoriesMarkRequest { story_id, owner_id };
        self.client.raw_rpc_unit(Opcode::StoriesMark, &req).await
    }

    pub async fn delete(&self, story_id: i64) -> Result<(), ClientError> {
        let req = StoriesDeleteRequest { story_id };
        self.client.raw_rpc_unit(Opcode::StoriesDelete, &req).await
    }

    /// Fetch summary stats for one or more stories via `STORIES_GET_STATS (211)` (`t1h.java:228`).
    pub async fn get_stats(
        &self,
        story_ids: Vec<i64>,
    ) -> Result<StoriesGetStatsResponse, ClientError> {
        let req = StoriesGetStatsRequest { story_ids };
        self.client.raw_rpc(Opcode::StoriesGetStats, &req).await
    }

    /// Fetch detailed paginated stats via `STORIES_GET_DETAILED_STATS (212)` (`t1h.java:277`).
    pub async fn get_detailed_stats(
        &self,
        story_id: i64,
        filter: i8,
        marker: Option<i64>,
    ) -> Result<StoriesGetDetailedStatsResponse, ClientError> {
        let req = StoriesGetDetailedStatsRequest {
            story_id,
            filter,
            marker: marker.filter(|&m| m != 0),
        };
        self.client
            .raw_rpc(Opcode::StoriesGetDetailedStats, &req)
            .await
    }

    /// Fetch publishing history via `STORIES_HISTORY_GET_BY_OWNER_ID (219)` (`t1h.java:175`).
    pub async fn history(
        &self,
        count: i32,
        marker: Option<i64>,
    ) -> Result<StoriesListResponse, ClientError> {
        let req = StoriesHistoryRequest {
            count: if count > 0 { count } else { 30 },
            marker: marker.filter(|&m| m != 0),
        };
        self.client
            .raw_rpc(Opcode::StoriesHistoryGetByOwnerId, &req)
            .await
    }

    /// Edit confirmed story settings and optional blacklist via `STORIES_EDIT (217)` (`t1h.java:247`).
    pub async fn edit_settings(
        &self,
        story_id: i64,
        settings: i32,
        blacklist_ids: Option<Vec<i64>>,
    ) -> Result<(), ClientError> {
        let req = StoriesEditRequest {
            story_id,
            settings,
            blacklist_ids,
        };
        self.client.raw_rpc_unit(Opcode::StoriesEdit, &req).await
    }

    /// Build and validate a `STORY_REPLY` envelope for confirmed owner types
    /// without emitting an unconfirmed wire opcode when unavailable.
    pub fn prepare_story_reply(
        &self,
        draft: StoryReplyDraft,
    ) -> Result<StoryReplyDraft, StorySegmentError> {
        draft.validate()?;
        Ok(draft)
    }
}

// ---------------------------------------------------------------------------
// 0.62.0 · Story publishing, segments, replies & local feed (STORY-01..05)
// ---------------------------------------------------------------------------

/// Segment metadata from MAX `26.46.0` `story_publish` migration (`STORY-01`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct StorySegmentSpec {
    pub is_sequential_upload: bool,
    pub start_fraction: f32,
    pub end_fraction: f32,
}

impl Default for StorySegmentSpec {
    fn default() -> Self {
        Self {
            is_sequential_upload: false,
            start_fraction: 0.0,
            end_fraction: 1.0,
        }
    }
}

impl StorySegmentSpec {
    pub fn validate(&self) -> Result<(), StorySegmentError> {
        if !self.start_fraction.is_finite()
            || !self.end_fraction.is_finite()
            || self.start_fraction < 0.0
            || self.end_fraction > 1.0
            || self.start_fraction >= self.end_fraction
        {
            return Err(StorySegmentError::InvalidSegments {
                reason: format!(
                    "expected 0.0 <= start_fraction ({}) < end_fraction ({}) <= 1.0",
                    self.start_fraction, self.end_fraction
                ),
            });
        }
        Ok(())
    }
}

/// Typed story media payload validated before hitting the network (`STORY-01`).
#[derive(Debug, Clone)]
pub enum StoryMedia {
    Photo {
        media: rmpv::Value,
    },
    Video {
        media: rmpv::Value,
        segment: StorySegmentSpec,
    },
}

impl StoryMedia {
    pub fn validate(&self) -> Result<(), StorySegmentError> {
        match self {
            StoryMedia::Photo { media } => {
                if media.is_nil() {
                    return Err(StorySegmentError::Preparation {
                        reason: "photo media payload is empty".into(),
                    });
                }
                Ok(())
            }
            StoryMedia::Video { media, segment } => {
                if media.is_nil() {
                    return Err(StorySegmentError::Preparation {
                        reason: "video media payload is empty".into(),
                    });
                }
                segment.validate()
            }
        }
    }

    pub fn into_value(self) -> rmpv::Value {
        match self {
            StoryMedia::Photo { media } | StoryMedia::Video { media, .. } => media,
        }
    }

    pub fn segment(&self) -> Option<StorySegmentSpec> {
        match self {
            StoryMedia::Photo { .. } => None,
            StoryMedia::Video { segment, .. } => Some(*segment),
        }
    }
}

/// Story audience settings mapped to Android bit mask + optional blacklist (`STORY-01`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoryAudience {
    All,
    Contacts,
    Except(Vec<i64>),
    CustomMask {
        settings: i32,
        blacklist_ids: Vec<i64>,
    },
}

impl StoryAudience {
    pub fn to_wire(&self) -> (i32, Vec<i64>) {
        match self {
            StoryAudience::All => (0, Vec::new()),
            StoryAudience::Contacts => (1, Vec::new()),
            StoryAudience::Except(ids) => (2, ids.clone()),
            StoryAudience::CustomMask {
                settings,
                blacklist_ids,
            } => (*settings, blacklist_ids.clone()),
        }
    }
}

/// Typed segment-upload and story-builder error hierarchy (`STORY-02a`).
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum StorySegmentError {
    #[error("missing story draft")]
    MissingDraft,
    #[error("invalid story segments: {reason}")]
    InvalidSegments { reason: String },
    #[error("unexpected story status: {status}")]
    UnexpectedStatus { status: String },
    #[error("story preparation failed: {reason}")]
    Preparation { reason: String },
    #[error("story upload failed at segment {index}: {reason}")]
    Upload { index: usize, reason: String },
    #[error("incomplete sequential upload: {completed}/{total} segments finished")]
    IncompleteUpload { completed: usize, total: usize },
}

/// Outcome of a single item in a partial batch story publish (`STORY-05`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoryPublishItemResult {
    Published { cid: i64, story_id: i64 },
    Failed { cid: i64, error: String },
}

/// Draft-preserving typed builder for MAX 26.45 `STORIES_SEND` (`STORY-01`, `STORY-02`).
#[derive(Debug, Clone)]
pub struct StoryBuilder {
    pub account_id: i64,
    pub cid: i64,
    pub media: Option<StoryMedia>,
    pub expiration: StoryTtl,
    pub audience: StoryAudience,
    pub layers: Vec<StoryLayer>,
    pub upload_url_expires_at_ms: Option<i64>,
}

impl StoryBuilder {
    pub fn new(account_id: i64, cid: i64, expiration: StoryTtl) -> Self {
        Self {
            account_id,
            cid,
            media: None,
            expiration,
            audience: StoryAudience::All,
            layers: Vec::new(),
            upload_url_expires_at_ms: None,
        }
    }

    pub fn media(mut self, media: StoryMedia) -> Self {
        self.media = Some(media);
        self
    }

    pub fn audience(mut self, audience: StoryAudience) -> Self {
        self.audience = audience;
        self
    }

    pub fn layer(mut self, layer: StoryLayer) -> Self {
        self.layers.push(layer);
        self
    }

    pub fn upload_url_expires_at_ms(mut self, expires_at_ms: i64) -> Self {
        self.upload_url_expires_at_ms = Some(expires_at_ms);
        self
    }

    /// Validate before network I/O; does not consume `self` so drafts survive failures.
    pub fn validate(&self, now_ms: i64) -> Result<(), StorySegmentError> {
        let Some(media) = &self.media else {
            return Err(StorySegmentError::MissingDraft);
        };
        media.validate()?;
        if let Some(exp) = self.upload_url_expires_at_ms {
            if exp <= now_ms {
                return Err(StorySegmentError::UnexpectedStatus {
                    status: "upload_url_expired".into(),
                });
            }
        }
        Ok(())
    }

    /// Produce a wire `StoryDraft` while keeping this builder intact for retries.
    pub fn build_draft(&self, now_ms: i64) -> Result<StoryDraft, StorySegmentError> {
        self.validate(now_ms)?;
        let Some(media) = &self.media else {
            return Err(StorySegmentError::MissingDraft);
        };
        let (settings, blacklist_ids) = self.audience.to_wire();
        Ok(StoryDraft {
            cid: self.cid,
            settings,
            media: media.clone().into_value(),
            expiration: self.expiration,
            layers: self.layers.clone(),
            blacklist_ids,
        })
    }

    /// Publish via `StoriesApi::send_batch`, keeping the draft on error.
    pub async fn publish(
        &self,
        api: &StoriesApi<'_>,
        now_ms: i64,
    ) -> Result<StoriesBatchResponse, ClientError> {
        let draft = self
            .build_draft(now_ms)
            .map_err(|e| ClientError::InvalidArgument(e.to_string()))?;
        api.send_batch(vec![draft]).await
    }
}

/// Sequential segment upload tracker behind `stories-sequential-upload` (`STORY-02a`).
#[cfg(feature = "stories-sequential-upload")]
#[derive(Debug, Clone)]
pub struct SequentialStoryUploadPlan {
    pub account_id: i64,
    pub cid: i64,
    pub segments: Vec<StorySegmentSpec>,
    completed: BTreeSet<usize>,
}

#[cfg(feature = "stories-sequential-upload")]
impl SequentialStoryUploadPlan {
    pub fn new(
        account_id: i64,
        cid: i64,
        segments: Vec<StorySegmentSpec>,
    ) -> Result<Self, StorySegmentError> {
        if segments.is_empty() {
            return Err(StorySegmentError::InvalidSegments {
                reason: "segments cannot be empty".into(),
            });
        }
        let mut prev_end = 0.0_f32;
        for seg in &segments {
            seg.validate()?;
            if seg.start_fraction < prev_end - f32::EPSILON {
                return Err(StorySegmentError::InvalidSegments {
                    reason: format!(
                        "overlapping sequential segment: start {} < prev_end {}",
                        seg.start_fraction, prev_end
                    ),
                });
            }
            prev_end = seg.end_fraction;
        }
        Ok(Self {
            account_id,
            cid,
            segments,
            completed: BTreeSet::new(),
        })
    }

    pub fn completed_count(&self) -> usize {
        self.completed.len()
    }

    pub fn remaining_indices(&self) -> Vec<usize> {
        (0..self.segments.len())
            .filter(|i| !self.completed.contains(i))
            .collect()
    }

    pub fn mark_uploaded(
        &mut self,
        active_account_id: i64,
        index: usize,
    ) -> Result<(), StorySegmentError> {
        if active_account_id != self.account_id {
            return Err(StorySegmentError::UnexpectedStatus {
                status: "account_switched".into(),
            });
        }
        if index >= self.segments.len() {
            return Err(StorySegmentError::InvalidSegments {
                reason: format!("segment index {index} out of range"),
            });
        }
        self.completed.insert(index);
        Ok(())
    }

    pub fn rollback(&mut self) {
        self.completed.clear();
    }

    pub fn finish(&self, active_account_id: i64) -> Result<(), StorySegmentError> {
        if active_account_id != self.account_id {
            return Err(StorySegmentError::UnexpectedStatus {
                status: "account_switched".into(),
            });
        }
        if self.completed.len() < self.segments.len() {
            return Err(StorySegmentError::IncompleteUpload {
                completed: self.completed.len(),
                total: self.segments.len(),
            });
        }
        Ok(())
    }
}

/// Validated `STORY_REPLY` request for confirmed owner types (`STORY-03`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoryReplyDraft {
    pub owner: StoryOwner,
    pub story_id: i64,
    pub chat_id: i64,
    pub dialog_available: bool,
    pub story_closed: bool,
    pub text: String,
}

impl StoryReplyDraft {
    pub fn validate(&self) -> Result<(), StorySegmentError> {
        if self.story_closed {
            return Err(StorySegmentError::UnexpectedStatus {
                status: "story_closed".into(),
            });
        }
        if !self.dialog_available || self.chat_id == 0 {
            return Err(StorySegmentError::UnexpectedStatus {
                status: "dialog_unavailable".into(),
            });
        }
        if self.text.trim().is_empty() {
            return Err(StorySegmentError::Preparation {
                reason: "reply text cannot be empty".into(),
            });
        }
        Ok(())
    }
}

/// Account-scoped local story feed aggregating pages and updates (`STORY-04`).
#[derive(Debug, Default)]
pub struct StoryFeedStore {
    stories: BTreeMap<(i64, i64), Story>,
    deleted: BTreeSet<(i64, i64)>,
}

impl StoryFeedStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn upsert_page(&mut self, account_id: i64, items: Vec<Story>, now_ms: i64) {
        for story in items {
            let key = (account_id, story.id);
            if self.deleted.contains(&key) {
                continue;
            }
            if story.expire_at.is_some_and(|exp| exp <= now_ms) {
                self.stories.remove(&key);
                continue;
            }
            self.stories.insert(key, story);
        }
    }

    pub fn mark_deleted(&mut self, account_id: i64, story_id: i64) {
        let key = (account_id, story_id);
        self.deleted.insert(key);
        self.stories.remove(&key);
    }

    pub fn prune_expired(&mut self, now_ms: i64) -> usize {
        let before = self.stories.len();
        self.stories
            .retain(|_, s| s.expire_at.is_none_or(|exp| exp > now_ms));
        before.saturating_sub(self.stories.len())
    }

    pub fn active_for_account(&self, account_id: i64, now_ms: i64) -> Vec<&Story> {
        self.stories
            .range((account_id, i64::MIN)..=(account_id, i64::MAX))
            .filter_map(|(_, s)| {
                if s.expire_at.is_some_and(|exp| exp <= now_ms) {
                    None
                } else {
                    Some(s)
                }
            })
            .collect()
    }
}

// ---------------------------------------------------------------------------
// 0.97.0 · ChannelPostCard, ChannelCalendar & donations (PUBLISH-01..06)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum StatsValue {
    Missing,
    Count(u64),
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum PublishRightCheck {
    Allowed,
    Denied { reason: String },
    Unknown { reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ChannelPostState {
    Draft,
    Approved,
    Scheduled { send_at_ms: i64 },
    Published { message_id: i64 },
    Ambiguous { reason: String },
    Blocked { reason: String },
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ChannelPostCard {
    pub card_id: String,
    pub channel_id: i64,
    pub draft_revision: u64,
    pub approved_revision: Option<u64>,
    pub preview_text: String,
    pub discussion_thread_id: Option<i64>,
    pub views: StatsValue,
    pub forwards: StatsValue,
    pub state: ChannelPostState,
}

impl ChannelPostCard {
    pub fn new(
        card_id: impl Into<String>,
        channel_id: i64,
        preview_text: impl Into<String>,
    ) -> Self {
        Self {
            card_id: card_id.into(),
            channel_id,
            draft_revision: 1,
            approved_revision: None,
            preview_text: preview_text.into(),
            discussion_thread_id: None,
            views: StatsValue::Missing,
            forwards: StatsValue::Missing,
            state: ChannelPostState::Draft,
        }
    }

    pub fn update_draft(&mut self, new_text: impl Into<String>) {
        self.preview_text = new_text.into();
        self.draft_revision = self.draft_revision.saturating_add(1);
        // Editing after approval invalidates previous approval.
        self.approved_revision = None;
        if matches!(
            self.state,
            ChannelPostState::Approved | ChannelPostState::Scheduled { .. }
        ) {
            self.state = ChannelPostState::Draft;
        }
    }

    pub fn approve(&mut self, right: &PublishRightCheck) -> Result<(), &'static str> {
        match right {
            PublishRightCheck::Allowed => {
                self.approved_revision = Some(self.draft_revision);
                self.state = ChannelPostState::Approved;
                Ok(())
            }
            PublishRightCheck::Denied { reason } | PublishRightCheck::Unknown { reason } => {
                self.state = ChannelPostState::Blocked {
                    reason: reason.clone(),
                };
                Err("publish right not confirmed")
            }
        }
    }
}

#[derive(Debug, Default)]
pub struct ChannelCalendar {
    cards: std::collections::BTreeMap<String, ChannelPostCard>,
}

impl ChannelCalendar {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, card: ChannelPostCard) {
        self.cards.insert(card.card_id.clone(), card);
    }

    pub fn get(&self, card_id: &str) -> Option<&ChannelPostCard> {
        self.cards.get(card_id)
    }

    pub fn get_mut(&mut self, card_id: &str) -> Option<&mut ChannelPostCard> {
        self.cards.get_mut(card_id)
    }

    pub fn schedule(&mut self, card_id: &str, send_at_ms: i64) -> Result<(), &'static str> {
        let Some(card) = self.cards.get_mut(card_id) else {
            return Err("card not found");
        };
        if card.approved_revision != Some(card.draft_revision) {
            return Err("current draft revision is not approved");
        }
        card.state = ChannelPostState::Scheduled { send_at_ms };
        Ok(())
    }

    pub fn reschedule(&mut self, card_id: &str, new_send_at_ms: i64) -> Result<(), &'static str> {
        let Some(card) = self.cards.get_mut(card_id) else {
            return Err("card not found");
        };
        if matches!(card.state, ChannelPostState::Scheduled { .. }) {
            card.state = ChannelPostState::Scheduled {
                send_at_ms: new_send_at_ms,
            };
            Ok(())
        } else {
            Err("card is not scheduled")
        }
    }

    pub fn cancel(&mut self, card_id: &str) -> bool {
        if let Some(card) = self.cards.get_mut(card_id) {
            if !matches!(
                card.state,
                ChannelPostState::Published { .. } | ChannelPostState::Ambiguous { .. }
            ) {
                card.state = ChannelPostState::Cancelled;
                return true;
            }
        }
        false
    }

    /// Second right check right before execution; never auto-retries `Ambiguous` or duplicates `Published`.
    pub fn execute_if_ready<F>(
        &mut self,
        card_id: &str,
        right: &PublishRightCheck,
        mut send_fn: F,
    ) -> Result<ChannelPostState, &'static str>
    where
        F: FnMut(&ChannelPostCard) -> Result<i64, String>,
    {
        let Some(card) = self.cards.get_mut(card_id) else {
            return Err("card not found");
        };
        if matches!(
            card.state,
            ChannelPostState::Published { .. } | ChannelPostState::Ambiguous { .. }
        ) {
            return Err("post already published or ambiguous");
        }
        if card.approved_revision != Some(card.draft_revision) {
            return Err("draft changed since approval");
        }
        match right {
            PublishRightCheck::Allowed => match send_fn(card) {
                Ok(message_id) => {
                    card.state = ChannelPostState::Published { message_id };
                    Ok(card.state.clone())
                }
                Err(reason) => {
                    card.state = ChannelPostState::Ambiguous { reason };
                    Ok(card.state.clone())
                }
            },
            PublishRightCheck::Denied { reason } | PublishRightCheck::Unknown { reason } => {
                card.state = ChannelPostState::Blocked {
                    reason: reason.clone(),
                };
                Ok(card.state.clone())
            }
        }
    }
}

/// Entry point for channel/org donation mini-app launch (`decompiled/26.46.0/sources/defpackage/fc9.java`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum DonationEntryPoint {
    DonationFab,
    ChatProfile,
    OrgActionButton,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DonationWebAppParams {
    pub bot_id: i64,
    pub entry_point: DonationEntryPoint,
    pub source_id: i64,
    pub start_param: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DonationParamsOutcome {
    Available(DonationWebAppParams),
    Unavailable { reason: &'static str },
}

pub fn build_donation_web_app_params(
    donation_bot_id: i64,
    entry_point: DonationEntryPoint,
    chat_server_id: i64,
) -> DonationParamsOutcome {
    if donation_bot_id == 0 {
        return DonationParamsOutcome::Unavailable {
            reason: "donation_bot_id is 0",
        };
    }
    DonationParamsOutcome::Available(DonationWebAppParams {
        bot_id: donation_bot_id,
        entry_point,
        source_id: chat_server_id,
        start_param: format!("donate_{chat_server_id}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_ttl() -> StoryTtl {
        StoryTtl::Hours24
    }

    #[test]
    fn story_01_validates_segment_fractions_and_preserves_draft_on_error() {
        let bad = StorySegmentSpec {
            is_sequential_upload: true,
            start_fraction: 0.7,
            end_fraction: 0.3,
        };
        assert!(matches!(
            bad.validate(),
            Err(StorySegmentError::InvalidSegments { .. })
        ));
        let nan = StorySegmentSpec {
            is_sequential_upload: true,
            start_fraction: f32::NAN,
            end_fraction: 1.0,
        };
        assert!(matches!(
            nan.validate(),
            Err(StorySegmentError::InvalidSegments { .. })
        ));

        let expired = StoryBuilder::new(1, 100, sample_ttl())
            .media(StoryMedia::Photo {
                media: rmpv::Value::String("photo_token".into()),
            })
            .upload_url_expires_at_ms(500);
        assert!(matches!(
            expired.build_draft(500),
            Err(StorySegmentError::UnexpectedStatus { status }) if status == "upload_url_expired"
        ));
        // Draft stays intact after validation failure.
        assert!(expired.media.is_some());
        assert_eq!(expired.cid, 100);
    }

    #[cfg(feature = "stories-sequential-upload")]
    #[test]
    fn story_02a_sequential_upload_resumes_and_guards_account_switch() {
        let segs = vec![
            StorySegmentSpec {
                is_sequential_upload: true,
                start_fraction: 0.0,
                end_fraction: 0.5,
            },
            StorySegmentSpec {
                is_sequential_upload: true,
                start_fraction: 0.5,
                end_fraction: 1.0,
            },
        ];
        let mut plan = SequentialStoryUploadPlan::new(42, 7, segs).unwrap();
        plan.mark_uploaded(42, 0).unwrap();
        assert_eq!(plan.remaining_indices(), vec![1]);
        assert!(matches!(
            plan.finish(42),
            Err(StorySegmentError::IncompleteUpload {
                completed: 1,
                total: 2
            })
        ));
        assert!(matches!(
            plan.mark_uploaded(99, 1),
            Err(StorySegmentError::UnexpectedStatus { status }) if status == "account_switched"
        ));
        plan.mark_uploaded(42, 1).unwrap();
        assert!(plan.finish(42).is_ok());
    }

    #[test]
    fn story_03_04_reply_guards_and_feed_expiration() {
        let closed = StoryReplyDraft {
            owner: StoryOwner {
                owner_id: 1,
                kind: max_proto::payload::StoryOwnerKind::USER,
            },
            story_id: 10,
            chat_id: 20,
            dialog_available: true,
            story_closed: true,
            text: "hi".into(),
        };
        assert!(matches!(
            closed.validate(),
            Err(StorySegmentError::UnexpectedStatus { status }) if status == "story_closed"
        ));

        let mut feed = StoryFeedStore::new();
        let active = Story {
            id: 1,
            expire_at: Some(2_000),
            ..Default::default()
        };
        let expired = Story {
            id: 2,
            expire_at: Some(1_000),
            ..Default::default()
        };
        feed.upsert_page(7, vec![active, expired], 1_500);
        assert_eq!(feed.active_for_account(7, 1_500).len(), 1);
        feed.mark_deleted(7, 1);
        assert_eq!(feed.active_for_account(7, 1_500).len(), 0);
        // Late page does not resurrect deleted story.
        feed.upsert_page(
            7,
            vec![Story {
                id: 1,
                expire_at: Some(3_000),
                ..Default::default()
            }],
            1_500,
        );
        assert_eq!(feed.active_for_account(7, 1_500).len(), 0);
    }

    #[test]
    fn publish_01_06_card_approval_double_check_stats_and_donations() {
        let mut cal = ChannelCalendar::new();
        let mut card = ChannelPostCard::new("post-1", 42, "v1");
        assert_eq!(card.views, StatsValue::Missing);
        card.views = StatsValue::Count(0);
        assert_ne!(card.views, StatsValue::Missing);

        assert!(card.approve(&PublishRightCheck::Allowed).is_ok());
        cal.insert(card);
        cal.schedule("post-1", 10_000).unwrap();

        // Editing after approval clears approval and blocks scheduling.
        cal.get_mut("post-1").unwrap().update_draft("v2");
        assert!(cal.schedule("post-1", 11_000).is_err());

        // Re-approve, then revoke right before execution -> Blocked.
        cal.get_mut("post-1")
            .unwrap()
            .approve(&PublishRightCheck::Allowed)
            .unwrap();
        let revoked = cal
            .execute_if_ready(
                "post-1",
                &PublishRightCheck::Denied {
                    reason: "role_revoked".into(),
                },
                |_| Ok(1),
            )
            .unwrap();
        assert!(matches!(revoked, ChannelPostState::Blocked { .. }));

        // Ambiguous outcome prevents duplicate send.
        let amb = cal
            .execute_if_ready("post-1", &PublishRightCheck::Allowed, |_| {
                Err("timeout".into())
            })
            .unwrap();
        assert!(matches!(amb, ChannelPostState::Ambiguous { .. }));
        assert!(cal
            .execute_if_ready("post-1", &PublishRightCheck::Allowed, |_| Ok(9))
            .is_err());

        // Confirmed fc9.java donation params contract.
        assert_eq!(
            build_donation_web_app_params(0, DonationEntryPoint::DonationFab, 123),
            DonationParamsOutcome::Unavailable {
                reason: "donation_bot_id is 0"
            }
        );
        assert_eq!(
            build_donation_web_app_params(555, DonationEntryPoint::ChatProfile, 999),
            DonationParamsOutcome::Available(DonationWebAppParams {
                bot_id: 555,
                entry_point: DonationEntryPoint::ChatProfile,
                source_id: 999,
                start_param: "donate_999".into(),
            })
        );
    }
}
