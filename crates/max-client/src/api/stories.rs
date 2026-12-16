use max_proto::payload::{
    OwnerStoriesRequest, OwnerStoryRequest, Reaction, StoriesBatchRequest, StoriesBatchResponse,
    StoriesByOwnersRequest, StoriesByOwnersResponse, StoriesDeleteRequest,
    StoriesGetByStoryIdRequest, StoriesGetByStoryIdResponse, StoriesListByOwnerIdRequest,
    StoriesListRequest, StoriesListResponse, StoriesMarkRequest, StoriesReactRequest,
    StoriesSendRequest, StoriesSendResponse, StoryDraft, StoryOwner, StoryReaction,
};
use max_proto::Opcode;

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
}
