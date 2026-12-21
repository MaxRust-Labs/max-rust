use max_proto::payload::{
    GetPollUpdatesRequest, GetPollUpdatesResponse, PollQuery, SendVoteRequest, SendVoteResponse,
    VotersListByAnswerRequest, VotersListByAnswerResponse,
};
use max_proto::Opcode;

use crate::error::ClientError;
use crate::MaxClient;

pub struct PollsApi<'a> {
    client: &'a MaxClient,
}

impl<'a> PollsApi<'a> {
    pub(crate) fn new(client: &'a MaxClient) -> Self {
        Self { client }
    }

    pub async fn vote(
        &self,
        chat_id: i64,
        poll_id: i64,
        message_id: i64,
        answers_ids: Vec<i64>,
    ) -> Result<SendVoteResponse, ClientError> {
        let req = SendVoteRequest {
            chat_id,
            poll_id,
            message_id,
            answers_ids,
        };
        let resp: SendVoteResponse = self.client.raw_rpc(Opcode::SendVote, &req).await?;
        if let Some(msg) = &resp.message {
            self.client
                .shared
                .cache
                .write()
                .map_err(|_| ClientError::Disconnected)?
                .upsert_message(chat_id, crate::cache::CachedMessage::sent(msg.clone()));
        }
        Ok(resp)
    }

    pub async fn updates(
        &self,
        chat_id: i64,
        polls: Vec<PollQuery>,
    ) -> Result<GetPollUpdatesResponse, ClientError> {
        let req = GetPollUpdatesRequest { chat_id, polls };
        let resp: GetPollUpdatesResponse =
            self.client.raw_rpc(Opcode::GetPollUpdates, &req).await?;
        if !resp.messages.is_empty() {
            let mut cache = self
                .client
                .shared
                .cache
                .write()
                .map_err(|_| ClientError::Disconnected)?;
            for msg in &resp.messages {
                cache.upsert_message(chat_id, crate::cache::CachedMessage::sent(msg.clone()));
            }
        }
        Ok(resp)
    }

    /// Fetch voters for a poll answer option via `VOTERS_LIST_BY_ANSWER (305)` (`m4g.java:12`).
    /// Does not persist participant lists into client cache or SQLite.
    pub async fn voters_by_answer(
        &self,
        chat_id: i64,
        poll_id: i64,
        message_id: i64,
        answer_id: i32,
        marker: Option<i64>,
    ) -> Result<VotersListByAnswerResponse, ClientError> {
        let req = VotersListByAnswerRequest {
            chat_id,
            poll_id,
            message_id,
            answer_id,
            marker: marker.filter(|&m| m > 0),
        };
        self.client.raw_rpc(Opcode::VotersListByAnswer, &req).await
    }
}
