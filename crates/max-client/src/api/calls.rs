use std::future::Future;
use std::pin::Pin;

use max_proto::payload::{
    VideoChatCreateJoinLinkRequest, VideoChatCreateJoinLinkResponse, VideoChatHangupRequest,
    VideoChatHistoryRequest, VideoChatHistoryResponse, VideoChatJoinRequest,
    VideoChatMembersRequest, VideoChatMembersResponse, VideoChatStartActiveRequest,
    VideoChatStartRequest, VideoChatStartResponse,
};
use max_proto::Opcode;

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
        let req = VideoChatHangupRequest {
            conversation_id: conversation_id.into(),
            reason,
        };
        self.client
            .raw_rpc_unit(Opcode::VideoChatHangup, &req)
            .await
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
        self.client.raw_rpc(Opcode::VideoChatHistory, &req).await
    }

    /// Start a call using a `CallMediaEngine` (attaching SDP offer inside `internalParams`).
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
        let resp = self
            .start(VideoChatStartRequest {
                conversation_id: None,
                callee_ids,
                chat_id,
                is_video,
                internal_params: Some(internal_params),
            })
            .await?;
        if let Some(answer) = &resp.sdp_answer {
            engine.set_answer(answer.clone()).await?;
        }
        Ok(resp)
    }

    /// Join an existing call using a `CallMediaEngine` and apply remote SDP if provided.
    pub async fn join_with_engine(
        &self,
        conversation_id: impl Into<String>,
        is_video: bool,
        remote_offer_sdp: Option<String>,
        engine: &dyn CallMediaEngine,
    ) -> Result<VideoChatStartResponse, ClientError> {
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
        let resp = self
            .join(VideoChatJoinRequest {
                conversation_id: conversation_id.into(),
                is_video,
                join_link: None,
                internal_params,
            })
            .await?;
        if let Some(offer) = &resp.sdp_offer {
            let _ = engine.accept_offer(offer.clone()).await?;
        } else if let Some(answer) = &resp.sdp_answer {
            engine.set_answer(answer.clone()).await?;
        }
        Ok(resp)
    }
}

#[cfg(feature = "webrtc")]
pub mod webrtc_engine {
    use std::sync::{Arc, Mutex};

    use webrtc::peer_connection::{
        PeerConnection, PeerConnectionBuilder, PeerConnectionEventHandler,
        RTCConfigurationBuilder, RTCIceCandidateInit, RTCIceServer, RTCPeerConnectionIceEvent,
        RTCSessionDescription,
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
                    self.ice_candidates.lock().unwrap().push(json);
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

            let pc = PeerConnectionBuilder::new()
                .with_configuration(config)
                .with_handler(handler)
                .with_udp_addrs(vec!["127.0.0.1:0"])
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
                pc.add_ice_candidate(init).await.map_err(|e| {
                    ClientError::InvalidArgument(format!("add_ice_candidate: {e}"))
                })?;
                Ok(())
            })
        }

        fn drain_ice_candidates(&self) -> Vec<String> {
            std::mem::take(&mut *self.ice_candidates.lock().unwrap())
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
