use max_proto::payload::{
    GetPollUpdatesRequest, GetPollUpdatesResponse, PollQuery, SendVoteRequest, SendVoteResponse,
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
        self.client.raw_rpc(Opcode::SendVote, &req).await
    }

    pub async fn updates(
        &self,
        chat_id: i64,
        polls: Vec<PollQuery>,
    ) -> Result<GetPollUpdatesResponse, ClientError> {
        let req = GetPollUpdatesRequest { chat_id, polls };
        self.client.raw_rpc(Opcode::GetPollUpdates, &req).await
    }
}
