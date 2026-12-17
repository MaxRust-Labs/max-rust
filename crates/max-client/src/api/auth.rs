use max_core::{AuthCheckpoint, Clock, SystemClock};
use max_proto::payload::{
    AuthConfirmResponse, AuthCreateTrackRequest, AuthCreateTrackResponse,
    AuthLoginCheckPasswordResponse, AuthRequestResponse, AuthSetTwoFaRequest,
    AuthTwoFaDetailsRequest, AuthTwoFaDetailsResponse, LoginResponse, PasswordChallenge,
};
use max_proto::Opcode;
use tokio::sync::oneshot;

use crate::error::ClientError;
use crate::runtime::ActorCommand;
use crate::MaxClient;

/// Outcome of `client.auth().verify_code(code)`.
#[derive(Debug, Clone)]
pub enum AuthOutcome {
    LoggedIn { token: String },
    NeedsPassword(PasswordChallenge),
    NeedsRegistration { register_token: String },
}

pub struct AuthApi<'a> {
    client: &'a MaxClient,
}

impl<'a> AuthApi<'a> {
    pub(crate) fn new(client: &'a MaxClient) -> Self {
        Self { client }
    }

    pub fn checkpoint(&self) -> Option<AuthCheckpoint> {
        self.client
            .shared
            .record
            .read()
            .unwrap()
            .auth_checkpoint
            .clone()
    }

    pub fn has_login_token(&self) -> bool {
        self.client
            .shared
            .record
            .read()
            .unwrap()
            .login_token
            .is_some()
    }

    pub fn device_id(&self) -> String {
        self.client.shared.record.read().unwrap().device_id.clone()
    }

    pub async fn request_code(
        &self,
        phone: impl Into<String>,
        resend: bool,
    ) -> Result<AuthRequestResponse, ClientError> {
        let timeout = self.client.shared.request_timeout;
        let now_ms = SystemClock.now_millis();
        let (tx, rx) = oneshot::channel();
        self.client.shared.enqueue(ActorCommand::RequestAuthCode {
            phone: phone.into(),
            resend,
            now_ms,
            reply: tx,
            timeout,
        })?;
        tokio::time::timeout(timeout, rx)
            .await
            .map_err(|_| ClientError::Timeout {
                opcode: Opcode::AuthRequest,
                duration: timeout,
            })?
            .map_err(|_| ClientError::Disconnected)?
    }

    pub async fn verify_code(&self, code: impl Into<String>) -> Result<AuthOutcome, ClientError> {
        let timeout = self.client.shared.request_timeout;
        let (tx, rx) = oneshot::channel();
        self.client.shared.enqueue(ActorCommand::VerifyAuthCode {
            code: code.into(),
            reply: tx,
            timeout,
        })?;
        let resp = tokio::time::timeout(timeout, rx)
            .await
            .map_err(|_| ClientError::Timeout {
                opcode: Opcode::Auth,
                duration: timeout,
            })?
            .map_err(|_| ClientError::Disconnected)??;
        if let Some(tok) = resp.login_token() {
            Ok(AuthOutcome::LoggedIn {
                token: tok.to_owned(),
            })
        } else if let Some(challenge) = resp.password_challenge {
            Ok(AuthOutcome::NeedsPassword(challenge))
        } else if let Some(reg_tok) = resp.register_token() {
            Ok(AuthOutcome::NeedsRegistration {
                register_token: reg_tok.to_owned(),
            })
        } else {
            Err(ClientError::InvalidArgument(
                "AUTH response contained neither token nor challenge".to_owned(),
            ))
        }
    }

    pub async fn verify_password(
        &self,
        password: impl Into<String>,
    ) -> Result<AuthLoginCheckPasswordResponse, ClientError> {
        let timeout = self.client.shared.request_timeout;
        let (tx, rx) = oneshot::channel();
        self.client
            .shared
            .enqueue(ActorCommand::VerifyAuthPassword {
                password: password.into(),
                reply: tx,
                timeout,
            })?;
        tokio::time::timeout(timeout, rx)
            .await
            .map_err(|_| ClientError::Timeout {
                opcode: Opcode::AuthLoginCheckPassword,
                duration: timeout,
            })?
            .map_err(|_| ClientError::Disconnected)?
    }

    pub async fn confirm_registration(
        &self,
        first_name: impl Into<String>,
        last_name: Option<String>,
    ) -> Result<AuthConfirmResponse, ClientError> {
        let timeout = self.client.shared.request_timeout;
        let (tx, rx) = oneshot::channel();
        self.client
            .shared
            .enqueue(ActorCommand::ConfirmRegistration {
                first_name: first_name.into(),
                last_name,
                reply: tx,
                timeout,
            })?;
        tokio::time::timeout(timeout, rx)
            .await
            .map_err(|_| ClientError::Timeout {
                opcode: Opcode::AuthConfirm,
                duration: timeout,
            })?
            .map_err(|_| ClientError::Disconnected)?
    }

    pub async fn login(&self, interactive: bool) -> Result<LoginResponse, ClientError> {
        let timeout = self.client.shared.request_timeout;
        let (tx, rx) = oneshot::channel();
        self.client.shared.enqueue(ActorCommand::Login {
            interactive,
            reply: tx,
            timeout,
        })?;
        tokio::time::timeout(timeout, rx)
            .await
            .map_err(|_| ClientError::Timeout {
                opcode: Opcode::Login,
                duration: timeout,
            })?
            .map_err(|_| ClientError::Disconnected)?
    }

    /// Create a short-lived 2FA management track (`AUTH_CREATE_TRACK (112)`).
    pub async fn create_two_fa_track(&self) -> Result<AuthCreateTrackResponse, ClientError> {
        self.client
            .raw_rpc(
                Opcode::AuthCreateTrack,
                &AuthCreateTrackRequest { track_type: 0 },
            )
            .await
    }

    /// Fetch current 2FA password status/hint/email (`AUTH_2FA_DETAILS (104)`).
    pub async fn two_fa_details(
        &self,
        track_id: Option<String>,
    ) -> Result<AuthTwoFaDetailsResponse, ClientError> {
        self.client
            .raw_rpc(
                Opcode::AuthTwoFaDetails,
                &AuthTwoFaDetailsRequest { track_id },
            )
            .await
    }

    /// Set, update, or remove 2FA password (`AUTH_SET_2FA (111)`).
    pub async fn set_two_fa(&self, req: AuthSetTwoFaRequest) -> Result<(), ClientError> {
        self.client.raw_rpc_unit(Opcode::AuthSetTwoFa, &req).await
    }
}
