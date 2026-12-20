use std::fmt;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use max_proto::payload::{DevicePreset, UserAgent};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::StoreError;

/// Host-supplied wall clock (sans-I/O abstraction modeled on `whatsapp-rust` 0.8.0).
pub trait Clock: Send + Sync {
    fn now_millis(&self) -> i64;
}

/// Default `std` system clock.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now_millis(&self) -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0)
    }
}

/// Restart-safe primary-device registration/auth checkpoint.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AuthCheckpoint {
    /// SMS/call verification requested (persisted before network write so restarts don't burn attempts).
    CodeRequested {
        phone: String,
        requested_at_ms: i64,
        verify_token: Option<String>,
        code_length: Option<i32>,
        track_id: Option<String>,
    },
    /// Phone code verified for a brand-new account; awaiting `AUTH_CONFIRM (23)` with user name.
    AwaitingRegistration {
        phone: String,
        register_token: String,
    },
    /// Account has 2FA password enabled; awaiting `AUTH_LOGIN_CHECK_PASSWORD (115)`.
    AwaitingPassword {
        phone: String,
        #[serde(default)]
        track_id: String,
        #[serde(default)]
        hint: Option<String>,
        #[serde(default)]
        email: Option<String>,
    },
}

impl fmt::Debug for AuthCheckpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CodeRequested {
                phone,
                requested_at_ms,
                verify_token,
                code_length,
                track_id,
            } => f
                .debug_struct("CodeRequested")
                .field("phone", phone)
                .field("requested_at_ms", requested_at_ms)
                .field("verify_token", &verify_token.as_ref().map(|_| "[REDACTED]"))
                .field("code_length", code_length)
                .field("track_id", &track_id.as_ref().map(|_| "[REDACTED]"))
                .finish(),
            Self::AwaitingRegistration {
                phone,
                register_token: _,
            } => f
                .debug_struct("AwaitingRegistration")
                .field("phone", phone)
                .field("register_token", &"[REDACTED]")
                .finish(),
            Self::AwaitingPassword {
                phone,
                track_id,
                hint,
                email,
            } => f
                .debug_struct("AwaitingPassword")
                .field("phone", phone)
                .field(
                    "track_id",
                    &if track_id.is_empty() {
                        ""
                    } else {
                        "[REDACTED]"
                    },
                )
                .field("hint", hint)
                .field("email", email)
                .finish(),
        }
    }
}

/// Persistent session record owned by the host storage backend.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionRecord {
    pub device_id: String,
    pub client_session_id: i64,
    #[serde(default)]
    pub mt_instance_id: Option<String>,
    pub user_agent: UserAgent,
    pub login_token: Option<String>,
    pub auth_checkpoint: Option<AuthCheckpoint>,
    pub last_login_ms: Option<i64>,
}

impl fmt::Debug for SessionRecord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SessionRecord")
            .field("device_id", &self.device_id)
            .field("client_session_id", &self.client_session_id)
            .field("mt_instance_id", &self.mt_instance_id)
            .field("user_agent", &self.user_agent)
            .field(
                "login_token",
                &self.login_token.as_ref().map(|_| "[REDACTED]"),
            )
            .field("auth_checkpoint", &self.auth_checkpoint)
            .field("last_login_ms", &self.last_login_ms)
            .finish()
    }
}

impl SessionRecord {
    pub fn new_random(now_ms: i64) -> Self {
        Self::with_preset(DevicePreset::Pixel8, now_ms)
    }

    pub fn with_preset(preset: DevicePreset, now_ms: i64) -> Self {
        Self::with_user_agent(UserAgent::from_preset(preset), now_ms)
    }

    pub fn with_user_agent(user_agent: UserAgent, _now_ms: i64) -> Self {
        // Real Android `rn6.a()` uses `Settings.Secure.ANDROID_ID` (16 lowercase hex chars).
        let android_id = format!("{:016x}", Uuid::new_v4().as_u128() as u64);
        Self {
            device_id: android_id,
            // Real APK `c7d.h()` increments `app.stats.session.id` starting from 0 -> 1.
            client_session_id: 1,
            // Real APK `b5d.a()` -> `f5o.b()` persists a random UUIDv4 as `mt_instanceid`.
            mt_instance_id: Some(Uuid::new_v4().to_string()),
            user_agent,
            login_token: None,
            auth_checkpoint: None,
            last_login_ms: None,
        }
    }

    pub fn with_device_id(mut self, device_id: impl Into<String>) -> Self {
        let id = device_id.into();
        if !id.trim().is_empty() {
            self.device_id = id;
        }
        self
    }

    pub fn with_mt_instance_id(mut self, mt_instance_id: Option<String>) -> Self {
        self.mt_instance_id = mt_instance_id;
        self
    }
}

/// Host-supplied persistence trait for session credentials and registration checkpoints.
pub trait SessionStore: Send + Sync {
    fn load(&self) -> Result<Option<SessionRecord>, StoreError>;
    fn save(&self, record: &SessionRecord) -> Result<(), StoreError>;
}

/// In-memory store for tests and ephemeral probes.
#[derive(Debug, Default)]
pub struct MemoryStore {
    inner: Mutex<Option<SessionRecord>>,
}

impl SessionStore for MemoryStore {
    fn load(&self) -> Result<Option<SessionRecord>, StoreError> {
        Ok(self.inner.lock().unwrap().clone())
    }

    fn save(&self, record: &SessionRecord) -> Result<(), StoreError> {
        *self.inner.lock().unwrap() = Some(record.clone());
        Ok(())
    }
}
