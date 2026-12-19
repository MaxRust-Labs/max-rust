use max_proto::payload::{
    AuthQrApproveRequest, EmptyRequest, ProfileUpdateRequest, ProfileUpdateResponse,
    SessionsInfoResponse,
};
use max_proto::Opcode;

use crate::error::ClientError;
use crate::MaxClient;

pub struct SessionsApi<'a> {
    client: &'a MaxClient,
}

impl<'a> SessionsApi<'a> {
    pub(crate) fn new(client: &'a MaxClient) -> Self {
        Self { client }
    }

    pub async fn list(&self) -> Result<SessionsInfoResponse, ClientError> {
        self.client
            .raw_rpc(Opcode::SessionsInfo, &EmptyRequest::default())
            .await
    }

    pub async fn terminate_others(&self) -> Result<(), ClientError> {
        self.client
            .raw_rpc_unit(Opcode::SessionsClose, &EmptyRequest::default())
            .await
    }

    pub async fn approve_qr(&self, qr_link: impl Into<String>) -> Result<(), ClientError> {
        let req = AuthQrApproveRequest {
            qr_link: qr_link.into(),
        };
        self.client.raw_rpc_unit(Opcode::AuthQrApprove, &req).await
    }

    pub async fn logout(&self) -> Result<(), ClientError> {
        self.client
            .raw_rpc_unit(Opcode::Logout, &EmptyRequest::default())
            .await
    }

    pub async fn update_profile(
        &self,
        req: ProfileUpdateRequest,
    ) -> Result<ProfileUpdateResponse, ClientError> {
        let resp: ProfileUpdateResponse = self.client.raw_rpc(Opcode::Profile, &req).await?;
        if let Some(p) = &resp.profile {
            {
                let mut cache = self.client.shared.cache.write().unwrap();
                cache.my_id = p.contact.id;
                cache.apply_contacts(vec![p.contact.clone()]);
            }
            #[cfg(feature = "sqlite")]
            if let Some(sqlite) = &self.client.shared.sqlite {
                crate::runtime::report_storage_error(
                    &self.client.shared,
                    "upsert_contact",
                    sqlite.upsert_contact(&p.contact).await,
                );
            }
        }
        Ok(resp)
    }
}
