use max_core::{AuthCheckpoint, Clock, SystemClock};
use max_proto::payload::{
    AuthCheckEmailRequest, AuthCheckEmailResponse, AuthCheckPasswordRequest,
    AuthCheckPasswordResponse, AuthConfirmResponse, AuthCreateTrackRequest,
    AuthCreateTrackResponse, AuthLoginCheckPasswordResponse, AuthRequestResponse,
    AuthSetTwoFaRequest, AuthTwoFaDetailsRequest, AuthTwoFaDetailsResponse,
    AuthValidateHintRequest, AuthValidatePasswordRequest, AuthVerifyEmailRequest,
    AuthVerifyEmailResponse, LoginResponse, PasswordChallenge,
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
    ///
    /// Never blindly retries on timeout/disconnect because `111` mutates security state (`2FA-06`).
    pub async fn set_two_fa(&self, req: AuthSetTwoFaRequest) -> Result<(), ClientError> {
        self.client.raw_rpc_unit(Opcode::AuthSetTwoFa, &req).await
    }

    /// Validate a candidate 2FA password on an active track (`AUTH_VALIDATE_PASSWORD (107)`).
    pub async fn validate_two_fa_password(
        &self,
        track_id: impl Into<String>,
        password: impl Into<String>,
    ) -> Result<(), ClientError> {
        let req = AuthValidatePasswordRequest {
            track_id: track_id.into(),
            password: password.into(),
        };
        self.client
            .raw_rpc_unit(Opcode::AuthValidatePassword, &req)
            .await
    }

    /// Validate a candidate 2FA password hint on an active track (`AUTH_VALIDATE_HINT (108)`).
    pub async fn validate_two_fa_hint(
        &self,
        track_id: impl Into<String>,
        hint: impl Into<String>,
    ) -> Result<(), ClientError> {
        let req = AuthValidateHintRequest {
            track_id: track_id.into(),
            hint: hint.into(),
        };
        self.client
            .raw_rpc_unit(Opcode::AuthValidateHint, &req)
            .await
    }

    /// Request a recovery email verification code (`AUTH_VERIFY_EMAIL (109)`).
    pub async fn verify_two_fa_email(
        &self,
        track_id: impl Into<String>,
        email: impl Into<String>,
    ) -> Result<AuthVerifyEmailResponse, ClientError> {
        let req = AuthVerifyEmailRequest {
            track_id: track_id.into(),
            email: email.into(),
        };
        self.client.raw_rpc(Opcode::AuthVerifyEmail, &req).await
    }

    /// Confirm a recovery email verification code (`AUTH_CHECK_EMAIL (110)`).
    pub async fn check_two_fa_email(
        &self,
        track_id: impl Into<String>,
        verify_code: impl Into<String>,
    ) -> Result<AuthCheckEmailResponse, ClientError> {
        let req = AuthCheckEmailRequest {
            track_id: track_id.into(),
            verify_code: verify_code.into(),
        };
        self.client.raw_rpc(Opcode::AuthCheckEmail, &req).await
    }

    /// Verify the **current** 2FA password inside an authenticated management track
    /// (`AUTH_CHECK_PASSWORD (113)`).
    ///
    /// Distinct from [`Self::verify_password`] which answers a login `passwordChallenge`
    /// via `AUTH_LOGIN_CHECK_PASSWORD (115)` (including QR login) (`2FA-04`).
    pub async fn check_two_fa_password(
        &self,
        track_id: impl Into<String>,
        password: impl Into<String>,
    ) -> Result<AuthCheckPasswordResponse, ClientError> {
        let req = AuthCheckPasswordRequest {
            track_id: track_id.into(),
            password: password.into(),
        };
        self.client.raw_rpc(Opcode::AuthCheckPassword, &req).await
    }

    /// Create a management track (`112`) and read current 2FA status (`104`) (`2FA-04`).
    pub async fn fetch_two_fa_status(
        &self,
    ) -> Result<(AuthCreateTrackResponse, AuthTwoFaDetailsResponse), ClientError> {
        let track = self.create_two_fa_track().await?;
        let details = self.two_fa_details(Some(track.track_id.clone())).await?;
        Ok((track, details))
    }

    /// Set up 2FA on a new or existing track (`112` -> `107` -> optional `108` -> `111` -> `104`).
    ///
    /// Sends `AUTH_SET_2FA (111)` at most once (no blind retry on ambiguous outcome) and
    /// re-reads `AUTH_2FA_DETAILS (104)` after success (`2FA-06`).
    pub async fn setup_two_fa(
        &self,
        password: impl Into<String>,
        hint: Option<String>,
        email_verified: bool,
        track_id: Option<String>,
    ) -> Result<AuthTwoFaDetailsResponse, ClientError> {
        let password = password.into();
        let track = match track_id.filter(|t| !t.trim().is_empty()) {
            Some(t) => t,
            None => self.create_two_fa_track().await?.track_id,
        };
        self.validate_two_fa_password(&track, &password).await?;
        let trimmed_hint = hint.map(|h| h.trim().to_owned()).filter(|h| !h.is_empty());
        if let Some(ref h) = trimmed_hint {
            self.validate_two_fa_hint(&track, h).await?;
        }
        let mut req = AuthSetTwoFaRequest::set_password(&track, password, trimmed_hint);
        if email_verified {
            req = req.with_email_verified();
        }
        self.set_two_fa(req).await?;
        self.two_fa_details(Some(track)).await
    }

    /// Change an existing 2FA password (`112` -> `113` -> `107` -> optional `108` -> `111` -> `104`).
    ///
    /// Failure on `AUTH_CHECK_PASSWORD (113)` aborts before `AUTH_SET_2FA (111)` is ever sent.
    /// Sends `111` at most once and re-reads `104` after success (`2FA-06`).
    pub async fn change_two_fa(
        &self,
        current_password: impl Into<String>,
        new_password: impl Into<String>,
        new_hint: Option<String>,
    ) -> Result<AuthTwoFaDetailsResponse, ClientError> {
        let new_password = new_password.into();
        let track = self.create_two_fa_track().await?.track_id;
        self.check_two_fa_password(&track, current_password).await?;
        self.validate_two_fa_password(&track, &new_password).await?;
        let trimmed_hint = new_hint
            .map(|h| h.trim().to_owned())
            .filter(|h| !h.is_empty());
        if let Some(ref h) = trimmed_hint {
            self.validate_two_fa_hint(&track, h).await?;
        }
        let req = AuthSetTwoFaRequest::update_password(&track, new_password, trimmed_hint);
        self.set_two_fa(req).await?;
        self.two_fa_details(Some(track)).await
    }

    /// Disable 2FA (`112` -> `113` -> `111 [5] remove2fa=true` -> `104`).
    ///
    /// Failure on `AUTH_CHECK_PASSWORD (113)` blocks `AUTH_SET_2FA (111)`. Sends `111` at most
    /// once and re-reads `104` after success (`2FA-06`).
    pub async fn disable_two_fa(
        &self,
        current_password: impl Into<String>,
    ) -> Result<AuthTwoFaDetailsResponse, ClientError> {
        let track = self.create_two_fa_track().await?.track_id;
        self.check_two_fa_password(&track, current_password).await?;
        self.set_two_fa(AuthSetTwoFaRequest::remove(&track)).await?;
        self.two_fa_details(Some(track)).await
    }

    // --- 0.37.0 · Callout, Avatar Registration, Preset Avatars & Profile Delete ---

    /// Poll flash-call/callout status via `AUTH_CHECK_CALL (294)` (`AUTHX-02`).
    pub async fn check_call_status(
        &self,
        track_id: &max_proto::payload::CallTrackId,
    ) -> Result<max_proto::payload::AuthTrackResponse, ClientError> {
        let req = max_proto::payload::AuthTrackRequest {
            track_id: track_id.0.clone(),
        };
        self.client.raw_rpc(Opcode::AuthCheckCall, &req).await
    }

    /// Complete verification for a callout track via `AUTH_BY_TRACK (291)` (`AUTHX-02`).
    pub async fn auth_by_call_track(
        &self,
        track_id: &max_proto::payload::CallTrackId,
    ) -> Result<max_proto::payload::AuthTrackResponse, ClientError> {
        let origin_epoch = self.client.session_epoch();
        let req = max_proto::payload::AuthTrackRequest {
            track_id: track_id.0.clone(),
        };
        let resp: max_proto::payload::AuthTrackResponse =
            self.client.raw_rpc(Opcode::AuthByTrack, &req).await?;
        if self.client.session_epoch() != origin_epoch {
            return Err(ClientError::Disconnected);
        }
        Ok(resp)
    }

    /// Register a new account with an optional preset avatar via `AUTH_CONFIRM (23)` (`AUTHX-03`).
    pub async fn register_with_avatar(
        &self,
        first_name: impl Into<String>,
        last_name: Option<String>,
        register_token: impl Into<String>,
        photo_id: Option<i64>,
        avatar_type: Option<String>,
    ) -> Result<AuthConfirmResponse, ClientError> {
        let req = max_proto::payload::AuthRegisterWithAvatarRequest {
            first_name: first_name.into(),
            last_name,
            token_type: "REGISTER".to_owned(),
            token: Some(register_token.into()),
            photo_id,
            avatar_type: photo_id
                .map(|_| avatar_type.unwrap_or_else(|| "PRESET_AVATAR".to_owned())),
        };
        self.client.raw_rpc(Opcode::AuthConfirm, &req).await
    }

    /// Set the current profile avatar photo via `PROFILE (16)` (`AUTHX-03`).
    pub async fn set_profile_photo(
        &self,
        photo_token: impl Into<String>,
    ) -> Result<max_proto::payload::ProfileUpdateResponse, ClientError> {
        let req = max_proto::payload::SetProfilePhotoRequest {
            photo_token: photo_token.into(),
            avatar_type: "USER_AVATAR".to_owned(),
        };
        self.client.raw_rpc(Opcode::Profile, &req).await
    }

    /// Fetch available preset avatars via `PRESET_AVATARS (25)` (`AUTHX-03`).
    pub async fn preset_avatars(
        &self,
    ) -> Result<max_proto::payload::PresetAvatarsResponse, ClientError> {
        self.client
            .raw_rpc(
                Opcode::PresetAvatars,
                &max_proto::payload::EmptyRequest::default(),
            )
            .await
    }

    /// Explicitly request account deletion during login challenge via
    /// `AUTH_LOGIN_PROFILE_DELETE (116)` (`lkc.java:246`, `AUTHX-05`).
    ///
    /// NOTE: `PHONE_BIND_REQUEST (98)`, `PHONE_BIND_CONFIRM (99)`,
    /// `AUTH_LOGIN_RESTORE_PASSWORD (101)`, `PROFILE_DELETE (199)`, and
    /// `PROFILE_DELETE_TIME (200)` remain unmodeled pending verified wire captures.
    pub async fn login_profile_delete(
        &self,
        track_id: impl Into<String>,
        confirm_delete: bool,
    ) -> Result<max_proto::payload::AuthLoginProfileDeleteResponse, ClientError> {
        if !confirm_delete {
            return Err(ClientError::InvalidArgument(
                "explicit confirm_delete=true is required for profile deletion".into(),
            ));
        }
        let req = max_proto::payload::AuthLoginProfileDeleteRequest {
            track_id: track_id.into(),
            delete: true,
        };
        self.client
            .raw_rpc(Opcode::AuthLoginProfileDelete, &req)
            .await
    }
}

/// Pure auth input provider traits decoupled from terminal/UI/transport layers (`AUTHX-04`).
pub trait SmsCodeProvider: Send + Sync {
    fn provide_sms_code(&self, phone_masked: &str) -> Option<String>;
}

pub trait PasswordProvider: Send + Sync {
    fn provide_password(&self, hint: Option<&str>) -> Option<String>;
}

pub trait EmailCodeProvider: Send + Sync {
    fn provide_email_code(&self, email_masked: &str) -> Option<String>;
}

pub trait QrHandler: Send + Sync {
    fn on_qr_link(&self, qr_link: &str);
}

/// Bounded relogin policy preventing infinite retry loops on revoked tokens (`AUTHX-04`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReloginPolicy {
    pub max_attempts: usize,
    pub attempts_used: usize,
}

impl Default for ReloginPolicy {
    fn default() -> Self {
        Self::new(1)
    }
}

impl ReloginPolicy {
    pub const fn new(max_attempts: usize) -> Self {
        Self {
            max_attempts,
            attempts_used: 0,
        }
    }

    /// Consume one relogin attempt if budget remains; returns `false` when exhausted.
    pub fn try_consume(&mut self) -> bool {
        if self.attempts_used >= self.max_attempts {
            return false;
        }
        self.attempts_used += 1;
        true
    }

    pub fn reset(&mut self) {
        self.attempts_used = 0;
    }
}
