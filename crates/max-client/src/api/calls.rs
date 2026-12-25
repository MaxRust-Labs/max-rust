use std::future::Future;
use std::pin::Pin;

use max_proto::payload::{
    CallHistoryClearRequest, CallHistorySyncRequest, CallHistorySyncResponse,
    VideoChatCreateJoinLinkRequest, VideoChatCreateJoinLinkResponse, VideoChatHangupRequest,
    VideoChatHistoryRequest, VideoChatHistoryResponse, VideoChatJoinRequest,
    VideoChatMembersRequest, VideoChatMembersResponse, VideoChatStartActiveRequest,
    VideoChatStartRequest, VideoChatStartResponse,
};
use max_proto::Opcode;

use crate::cache::CallLifecycleState;
use crate::error::ClientError;
use crate::MaxClient;

/// Pluggable WebRTC / media engine adapter for `CallsApi`.
pub trait CallMediaEngine: Send + Sync {
    fn create_offer(
        &self,
    ) -> Pin<Box<dyn Future<Output = Result<String, ClientError>> + Send + '_>>;

    fn accept_offer(
        &self,
        offer_sdp: String,
    ) -> Pin<Box<dyn Future<Output = Result<String, ClientError>> + Send + '_>>;

    fn set_answer(
        &self,
        answer_sdp: String,
    ) -> Pin<Box<dyn Future<Output = Result<(), ClientError>> + Send + '_>>;

    fn add_ice_candidate(
        &self,
        candidate_json: String,
    ) -> Pin<Box<dyn Future<Output = Result<(), ClientError>> + Send + '_>>;

    fn drain_ice_candidates(&self) -> Vec<String>;

    fn close(&self) -> Pin<Box<dyn Future<Output = Result<(), ClientError>> + Send + '_>>;
}

/// Calls & Video Chat signaling API (`VIDEO_CHAT_*`, `NOTIF_CALL_START`, `client.calls()`).
pub struct CallsApi<'a> {
    client: &'a MaxClient,
}

impl<'a> CallsApi<'a> {
    pub(crate) fn new(client: &'a MaxClient) -> Self {
        Self { client }
    }

    pub async fn start(
        &self,
        req: VideoChatStartRequest,
    ) -> Result<VideoChatStartResponse, ClientError> {
        self.client.raw_rpc(Opcode::VideoChatStart, &req).await
    }

    pub async fn start_active(
        &self,
        req: VideoChatStartActiveRequest,
    ) -> Result<VideoChatStartResponse, ClientError> {
        self.client
            .raw_rpc(Opcode::VideoChatStartActive, &req)
            .await
    }

    pub async fn join(
        &self,
        req: VideoChatJoinRequest,
    ) -> Result<VideoChatStartResponse, ClientError> {
        self.client.raw_rpc(Opcode::VideoChatJoin, &req).await
    }

    pub async fn hangup(
        &self,
        conversation_id: impl Into<String>,
        reason: Option<String>,
    ) -> Result<(), ClientError> {
        let conv_id = conversation_id.into();
        if conv_id.trim().is_empty() {
            return Err(ClientError::InvalidArgument(
                "conversation_id cannot be empty".into(),
            ));
        }
        let req = VideoChatHangupRequest {
            conversation_id: conv_id.clone(),
            reason: reason.clone(),
        };
        let res = self
            .client
            .raw_rpc_unit(Opcode::VideoChatHangup, &req)
            .await;
        if let Ok(mut cache) = self.client.cache().write() {
            cache.apply_call_signal(
                &conv_id,
                CallLifecycleState::Ended {
                    reason: reason.or_else(|| Some("HANGUP".into())),
                },
            );
        }
        res
    }

    pub async fn members(
        &self,
        conversation_id: impl Into<String>,
        marker: Option<i64>,
        count: Option<i32>,
    ) -> Result<VideoChatMembersResponse, ClientError> {
        let req = VideoChatMembersRequest {
            conversation_id: conversation_id.into(),
            marker,
            count,
        };
        self.client.raw_rpc(Opcode::VideoChatMembers, &req).await
    }

    pub async fn create_join_link(
        &self,
        conversation_id: Option<String>,
        chat_id: Option<i64>,
        is_video: bool,
    ) -> Result<VideoChatCreateJoinLinkResponse, ClientError> {
        let req = VideoChatCreateJoinLinkRequest {
            conversation_id,
            chat_id,
            is_video,
        };
        self.client
            .raw_rpc(Opcode::VideoChatCreateJoinLink, &req)
            .await
    }

    pub async fn history(
        &self,
        chat_id: Option<i64>,
        from_time: Option<i64>,
        count: Option<i32>,
    ) -> Result<VideoChatHistoryResponse, ClientError> {
        let req = VideoChatHistoryRequest {
            chat_id,
            from_time,
            count,
        };
        let resp: VideoChatHistoryResponse =
            self.client.raw_rpc(Opcode::VideoChatHistory, &req).await?;
        if let Ok(mut cache) = self.client.cache().write() {
            for entry in &resp.calls {
                cache.apply_call_history_entry(entry.clone());
            }
        }
        #[cfg(feature = "sqlite")]
        if let Some(sqlite) = self.client.sqlite() {
            if let Err(err) = sqlite.upsert_call_history(&resp.calls).await {
                tracing::warn!(error = %err, "failed to persist call history page");
            }
        }
        Ok(resp)
    }

    /// Synchronize call history using `CALL_HISTORY (163)` (`i2e.java:215`).
    /// Keeps the `callHistorySync` cursor separate from `VIDEO_CHAT_HISTORY (79)`.
    pub async fn sync_history(
        &self,
        call_history_sync: i64,
    ) -> Result<CallHistorySyncResponse, ClientError> {
        let req = CallHistorySyncRequest { call_history_sync };
        let resp: CallHistorySyncResponse = self.client.raw_rpc(Opcode::CallHistory, &req).await?;
        if let Ok(mut cache) = self.client.cache().write() {
            for entry in &resp.calls {
                cache.apply_call_history_entry(entry.clone());
            }
        }
        #[cfg(feature = "sqlite")]
        if let Some(sqlite) = self.client.sqlite() {
            if let Err(err) = sqlite.upsert_call_history(&resp.calls).await {
                tracing::warn!(error = %err, "failed to persist synced call history");
            }
            if resp.call_history_sync > 0 {
                if let Err(err) = sqlite
                    .set_sync_marker("call_history_sync", &resp.call_history_sync.to_string())
                    .await
                {
                    tracing::warn!(error = %err, "failed to persist call_history_sync marker");
                }
            }
        }
        Ok(resp)
    }

    /// Selectively clear call history records via `CALL_HISTORY_CLEAR (164)` (`i2e.java:134`).
    ///
    /// Rejects empty `history_ids` until server semantics for an empty list are confirmed.
    pub async fn clear_history(&self, history_ids: Vec<i64>) -> Result<(), ClientError> {
        if history_ids.is_empty() {
            return Err(ClientError::InvalidArgument(
                "history_ids must not be empty until empty-list semantics are confirmed".into(),
            ));
        }
        let req = CallHistoryClearRequest { history_ids };
        self.client
            .raw_rpc_unit(Opcode::CallHistoryClear, &req)
            .await
    }

    /// Request an OK CDN call token via `OK_TOKEN (158)` (`CALLX-01`).
    /// Returned token is redacted in `Debug`.
    pub async fn ok_token(
        &self,
    ) -> Result<crate::api::calls_signaling::OkTokenResponse, ClientError> {
        self.client
            .raw_rpc(
                Opcode::OkToken,
                &max_proto::payload::EmptyRequest::default(),
            )
            .await
    }

    /// Fetch pending inbound calls via `GET_INBOUND_CALLS (103)` (`CALLX-03`).
    pub async fn get_inbound_calls(
        &self,
    ) -> Result<crate::api::calls_signaling::InboundCallsResponse, ClientError> {
        self.client
            .raw_rpc(
                Opcode::GetInboundCalls,
                &max_proto::payload::EmptyRequest::default(),
            )
            .await
    }

    /// Start a call using a `CallMediaEngine` (attaching SDP offer inside `internalParams`).
    /// On RPC or answer failure, closes `engine` before returning the original error.
    pub async fn start_with_engine(
        &self,
        callee_ids: Vec<i64>,
        chat_id: Option<i64>,
        is_video: bool,
        engine: &dyn CallMediaEngine,
    ) -> Result<VideoChatStartResponse, ClientError> {
        let sdp_offer = engine.create_offer().await?;
        let internal_params = rmpv::Value::Map(vec![(
            rmpv::Value::String("sdpOffer".into()),
            rmpv::Value::String(sdp_offer.into()),
        )]);
        let resp = match self
            .start(VideoChatStartRequest {
                conversation_id: None,
                callee_ids,
                chat_id,
                is_video,
                internal_params: Some(internal_params),
            })
            .await
        {
            Ok(resp) => resp,
            Err(err) => {
                if let Err(close_err) = engine.close().await {
                    tracing::warn!(error = %close_err, "failed to close call media engine after start error");
                }
                return Err(err);
            }
        };
        if let Some(answer) = &resp.sdp_answer {
            if let Err(err) = engine.set_answer(answer.clone()).await {
                if let Err(close_err) = engine.close().await {
                    tracing::warn!(error = %close_err, "failed to close call media engine after set_answer error");
                }
                return Err(err);
            }
        }
        if !resp.conversation_id.is_empty() {
            if let Ok(mut cache) = self.client.cache().write() {
                cache.apply_call_signal(&resp.conversation_id, CallLifecycleState::Active);
            }
        }
        Ok(resp)
    }

    /// Join an existing call using a `CallMediaEngine` and apply remote SDP if provided.
    /// On RPC or SDP failure, closes `engine` before returning the original error.
    pub async fn join_with_engine(
        &self,
        conversation_id: impl Into<String>,
        is_video: bool,
        remote_offer_sdp: Option<String>,
        engine: &dyn CallMediaEngine,
    ) -> Result<VideoChatStartResponse, ClientError> {
        let conv_id = conversation_id.into();
        let sdp_answer = match remote_offer_sdp {
            Some(offer) => Some(engine.accept_offer(offer).await?),
            None => None,
        };
        let internal_params = sdp_answer.map(|ans| {
            rmpv::Value::Map(vec![(
                rmpv::Value::String("sdpAnswer".into()),
                rmpv::Value::String(ans.into()),
            )])
        });
        let resp = match self
            .join(VideoChatJoinRequest {
                conversation_id: conv_id.clone(),
                is_video,
                join_link: None,
                internal_params,
            })
            .await
        {
            Ok(resp) => resp,
            Err(err) => {
                if let Err(close_err) = engine.close().await {
                    tracing::warn!(error = %close_err, "failed to close call media engine after join error");
                }
                return Err(err);
            }
        };
        if let Some(offer) = &resp.sdp_offer {
            match engine.accept_offer(offer.clone()).await {
                Ok(generated_answer) if !generated_answer.trim().is_empty() => {}
                Ok(_) => {
                    if let Err(close_err) = engine.close().await {
                        tracing::warn!(error = %close_err, "failed to close call media engine after empty answer");
                    }
                    return Err(ClientError::InvalidArgument(
                        "call media engine returned empty SDP answer".into(),
                    ));
                }
                Err(err) => {
                    if let Err(close_err) = engine.close().await {
                        tracing::warn!(error = %close_err, "failed to close call media engine after accept_offer error");
                    }
                    return Err(err);
                }
            }
        } else if let Some(answer) = &resp.sdp_answer {
            if let Err(err) = engine.set_answer(answer.clone()).await {
                if let Err(close_err) = engine.close().await {
                    tracing::warn!(error = %close_err, "failed to close call media engine after set_answer error");
                }
                return Err(err);
            }
        }
        let active_id = if resp.conversation_id.is_empty() {
            &conv_id
        } else {
            &resp.conversation_id
        };
        if !active_id.is_empty() {
            if let Ok(mut cache) = self.client.cache().write() {
                cache.apply_call_signal(active_id, CallLifecycleState::Active);
            }
        }
        Ok(resp)
    }
}

#[cfg(feature = "webrtc")]
pub mod webrtc_engine {
    use std::sync::{Arc, Mutex};

    use webrtc::peer_connection::{
        PeerConnection, PeerConnectionBuilder, PeerConnectionEventHandler, RTCConfigurationBuilder,
        RTCIceCandidateInit, RTCIceServer, RTCPeerConnectionIceEvent, RTCSessionDescription,
    };

    use super::*;

    struct Handler {
        ice_candidates: Arc<Mutex<Vec<String>>>,
    }

    #[async_trait::async_trait]
    impl PeerConnectionEventHandler for Handler {
        async fn on_ice_candidate(&self, event: RTCPeerConnectionIceEvent) {
            if let Ok(init) = event.candidate.to_json() {
                if let Ok(json) = serde_json::to_string(&init) {
                    let mut guard = self
                        .ice_candidates
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    guard.push(json);
                }
            }
        }
    }

    /// Built-in Rust WebRTC session powered by `webrtc` (`ICE` / `DTLS` / `SRTP` / `SDP`).
    pub struct WebRtcCallSession {
        pc: Arc<dyn PeerConnection>,
        ice_candidates: Arc<Mutex<Vec<String>>>,
    }

    impl WebRtcCallSession {
        pub async fn new(ice_urls: Vec<String>) -> Result<Self, ClientError> {
            Self::new_with_udp_addrs(ice_urls, vec!["127.0.0.1:0"]).await
        }

        /// Create a WebRTC session bound to explicit UDP listen addresses (e.g. `0.0.0.0:0` for LAN/WAN).
        pub async fn new_with_udp_addrs(
            ice_urls: Vec<String>,
            udp_addrs: Vec<&str>,
        ) -> Result<Self, ClientError> {
            let mut cfg_builder = RTCConfigurationBuilder::default();
            if !ice_urls.is_empty() {
                cfg_builder = cfg_builder.with_ice_servers(vec![RTCIceServer {
                    urls: ice_urls,
                    ..Default::default()
                }]);
            }
            let config = cfg_builder.build();
            let ice_candidates = Arc::new(Mutex::new(Vec::new()));
            let handler = Arc::new(Handler {
                ice_candidates: Arc::clone(&ice_candidates),
            });

            let udp_addrs: Vec<String> = udp_addrs.into_iter().map(str::to_owned).collect();
            let pc = PeerConnectionBuilder::new()
                .with_configuration(config)
                .with_handler(handler)
                .with_udp_addrs(udp_addrs)
                .build()
                .await
                .map_err(|e| ClientError::InvalidArgument(format!("WebRTC init error: {e}")))?;

            // Create a control data channel so SDP offers always contain an active m= line.
            let _ = pc
                .create_data_channel("max-call-ctrl", None)
                .await
                .map_err(|e| ClientError::InvalidArgument(format!("WebRTC channel error: {e}")))?;

            Ok(Self {
                pc: Arc::new(pc),
                ice_candidates,
            })
        }
    }

    impl CallMediaEngine for WebRtcCallSession {
        fn create_offer(
            &self,
        ) -> Pin<Box<dyn Future<Output = Result<String, ClientError>> + Send + '_>> {
            let pc = Arc::clone(&self.pc);
            Box::pin(async move {
                let offer = pc
                    .create_offer(None)
                    .await
                    .map_err(|e| ClientError::InvalidArgument(format!("create_offer: {e}")))?;
                let sdp = offer.sdp.clone();
                pc.set_local_description(offer).await.map_err(|e| {
                    ClientError::InvalidArgument(format!("set_local_description: {e}"))
                })?;
                Ok(sdp)
            })
        }

        fn accept_offer(
            &self,
            offer_sdp: String,
        ) -> Pin<Box<dyn Future<Output = Result<String, ClientError>> + Send + '_>> {
            let pc = Arc::clone(&self.pc);
            Box::pin(async move {
                let offer = RTCSessionDescription::offer(offer_sdp).map_err(|e| {
                    ClientError::InvalidArgument(format!("invalid remote offer SDP: {e}"))
                })?;
                pc.set_remote_description(offer).await.map_err(|e| {
                    ClientError::InvalidArgument(format!("set_remote_description: {e}"))
                })?;
                let answer = pc
                    .create_answer(None)
                    .await
                    .map_err(|e| ClientError::InvalidArgument(format!("create_answer: {e}")))?;
                let sdp = answer.sdp.clone();
                pc.set_local_description(answer).await.map_err(|e| {
                    ClientError::InvalidArgument(format!("set_local_description: {e}"))
                })?;
                Ok(sdp)
            })
        }

        fn set_answer(
            &self,
            answer_sdp: String,
        ) -> Pin<Box<dyn Future<Output = Result<(), ClientError>> + Send + '_>> {
            let pc = Arc::clone(&self.pc);
            Box::pin(async move {
                let answer = RTCSessionDescription::answer(answer_sdp).map_err(|e| {
                    ClientError::InvalidArgument(format!("invalid remote answer SDP: {e}"))
                })?;
                pc.set_remote_description(answer).await.map_err(|e| {
                    ClientError::InvalidArgument(format!("set_remote_description: {e}"))
                })?;
                Ok(())
            })
        }

        fn add_ice_candidate(
            &self,
            candidate_json: String,
        ) -> Pin<Box<dyn Future<Output = Result<(), ClientError>> + Send + '_>> {
            let pc = Arc::clone(&self.pc);
            Box::pin(async move {
                let init: RTCIceCandidateInit =
                    serde_json::from_str(&candidate_json).map_err(|e| {
                        ClientError::InvalidArgument(format!("invalid ICE candidate JSON: {e}"))
                    })?;
                pc.add_ice_candidate(init)
                    .await
                    .map_err(|e| ClientError::InvalidArgument(format!("add_ice_candidate: {e}")))?;
                Ok(())
            })
        }

        fn drain_ice_candidates(&self) -> Vec<String> {
            let mut guard = self
                .ice_candidates
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            std::mem::take(&mut *guard)
        }

        fn close(&self) -> Pin<Box<dyn Future<Output = Result<(), ClientError>> + Send + '_>> {
            let pc = Arc::clone(&self.pc);
            Box::pin(async move {
                pc.close()
                    .await
                    .map_err(|e| ClientError::InvalidArgument(format!("WebRTC close: {e}")))
            })
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[tokio::test]
        async fn webrtc_offer_answer_and_ice_exchange_succeeds() {
            let caller = WebRtcCallSession::new(Vec::new()).await.unwrap();
            let callee = WebRtcCallSession::new(Vec::new()).await.unwrap();

            let offer_sdp = caller.create_offer().await.unwrap();
            assert!(offer_sdp.contains("v=0"));

            let answer_sdp = callee.accept_offer(offer_sdp).await.unwrap();
            assert!(answer_sdp.contains("v=0"));

            caller.set_answer(answer_sdp).await.unwrap();

            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            for cand in caller.drain_ice_candidates() {
                let _ = callee.add_ice_candidate(cand).await;
            }
            for cand in callee.drain_ice_candidates() {
                let _ = caller.add_ice_candidate(cand).await;
            }

            caller.close().await.unwrap();
            callee.close().await.unwrap();
        }
    }
}
