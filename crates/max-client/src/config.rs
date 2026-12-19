use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use max_core::{Clock, IntegrityBaseline, MemoryStore, SessionRecord, SessionStore, SystemClock};
use max_proto::payload::{DevicePreset, UserAgent, MAX_APP_VERSION, MAX_BUILD_NUMBER};
use max_transport_native::{Endpoint, ProxyConfig, TrustConfig, DEFAULT_HOST, DEFAULT_PORT};

use crate::error::ClientError;
use crate::runtime::spawn_client;
use crate::transport::{NativeTlsConnector, TransportConnector};
use crate::MaxClient;

#[cfg(feature = "json-store")]
use crate::store::JsonFileStore;
#[cfg(feature = "sqlite")]
use crate::store::SqliteStore;

/// Bounded in-memory working sets. Persistent history is never evicted by this policy.
#[derive(Clone, Copy, Debug, Default)]
pub enum ResourceProfile {
    Compact,
    #[default]
    Standard,
    Desktop,
}

impl ResourceProfile {
    pub(crate) fn capacity(self) -> usize {
        match self {
            Self::Compact => 128,
            Self::Standard => 512,
            Self::Desktop => 2048,
        }
    }
}

/// Runtime configuration for `MaxClient`.
///
/// Privacy note (`P02`): this SDK never emits `MSG_TYPING` or `CHAT_MARK` automatically on
/// incoming messages; callers must invoke `messages().typing(...)` and `messages().mark_read(...)`
/// explicitly. Mandatory protocol ACKs for `NOTIF_MESSAGE` are separate from read receipts.
pub struct ClientConfig {
    pub endpoint: Endpoint,
    pub fallback_endpoints: Vec<Endpoint>,
    pub proxy: Option<ProxyConfig>,
    pub trust: TrustConfig,
    pub store: Arc<dyn SessionStore>,
    #[cfg(feature = "sqlite")]
    pub sqlite: Option<SqliteStore>,
    pub device_preset: DevicePreset,
    pub user_agent: Option<UserAgent>,
    pub device_id: Option<String>,
    pub mt_instance_id: Option<String>,
    pub integrity: Option<IntegrityBaseline>,
    pub apk_path: Option<PathBuf>,
    pub connector: Option<Arc<dyn TransportConnector>>,
    pub request_timeout: Duration,
    pub keepalive_interval: Duration,
    pub auto_reconnect: bool,
    pub resource_profile: ResourceProfile,
    pub max_reconnect_attempts: Option<usize>,
    pub reconnect_backoff: Vec<Duration>,
    pub preserve_deleted_messages: bool,
}

impl Default for ClientConfig {
    fn default() -> Self {
        Self {
            endpoint: Endpoint {
                host: DEFAULT_HOST.to_owned(),
                port: DEFAULT_PORT,
                connect_timeout: Duration::from_secs(15),
            },
            fallback_endpoints: Vec::new(),
            proxy: None,
            trust: TrustConfig::default(),
            store: Arc::new(MemoryStore::default()),
            #[cfg(feature = "sqlite")]
            sqlite: None,
            device_preset: DevicePreset::Pixel8,
            user_agent: None,
            device_id: None,
            mt_instance_id: None,
            integrity: None,
            apk_path: None,
            connector: None,
            request_timeout: Duration::from_secs(20),
            keepalive_interval: Duration::from_secs(25),
            auto_reconnect: true,
            resource_profile: ResourceProfile::default(),
            max_reconnect_attempts: None,
            reconnect_backoff: vec![
                Duration::from_secs(1),
                Duration::from_secs(2),
                Duration::from_secs(5),
                Duration::from_secs(10),
            ],
            preserve_deleted_messages: false,
        }
    }
}

/// Fluent builder for creating and connecting a `MaxClient`.
pub struct MaxClientBuilder {
    config: ClientConfig,
    #[cfg(feature = "sqlite")]
    sqlite_path: Option<PathBuf>,
}

impl MaxClientBuilder {
    pub fn new() -> Self {
        Self {
            config: ClientConfig::default(),
            #[cfg(feature = "sqlite")]
            sqlite_path: None,
        }
    }

    pub fn endpoint(mut self, host: impl Into<String>, port: u16) -> Self {
        self.config.endpoint.host = host.into();
        self.config.endpoint.port = port;
        self
    }

    pub fn fallback_endpoint(mut self, host: impl Into<String>, port: u16) -> Self {
        self.config.fallback_endpoints.push(Endpoint {
            host: host.into(),
            port,
            connect_timeout: self.config.endpoint.connect_timeout,
        });
        self
    }

    pub fn fallback_endpoints(mut self, endpoints: Vec<Endpoint>) -> Self {
        self.config.fallback_endpoints = endpoints;
        self
    }

    #[cfg(feature = "proxy")]
    pub fn proxy(mut self, proxy: ProxyConfig) -> Self {
        self.config.proxy = Some(proxy);
        self
    }

    #[cfg(feature = "proxy")]
    pub fn proxy_url(mut self, url: &str) -> Result<Self, ClientError> {
        let proxy = ProxyConfig::from_url(url)?;
        self.config.proxy = Some(proxy);
        Ok(self)
    }

    pub fn connect_timeout(mut self, timeout: Duration) -> Self {
        self.config.endpoint.connect_timeout = timeout;
        self
    }

    pub fn trust(mut self, trust: TrustConfig) -> Self {
        self.config.trust = trust;
        self
    }

    pub fn store<S: SessionStore + 'static>(mut self, store: S) -> Self {
        self.config.store = Arc::new(store);
        self
    }

    pub fn store_arc(mut self, store: Arc<dyn SessionStore>) -> Self {
        self.config.store = store;
        self
    }

    #[cfg(feature = "json-store")]
    pub fn json_store(mut self, path: impl Into<PathBuf>) -> Self {
        self.config.store = Arc::new(JsonFileStore::new(path));
        self
    }

    #[cfg(feature = "sqlite")]
    pub fn sqlite_store(mut self, store: SqliteStore) -> Self {
        self.config.store = Arc::new(store.clone());
        self.config.sqlite = Some(store);
        self.sqlite_path = None;
        self
    }

    #[cfg(feature = "sqlite")]
    pub fn sqlite_path(mut self, path: impl Into<PathBuf>) -> Self {
        self.sqlite_path = Some(path.into());
        self
    }

    pub fn device_preset(mut self, preset: DevicePreset) -> Self {
        self.config.device_preset = preset;
        self
    }

    /// Override the full `UserAgent` fingerprint sent in `SESSION_INIT (6)`.
    pub fn user_agent(mut self, user_agent: UserAgent) -> Self {
        self.config.user_agent = Some(user_agent);
        self
    }

    /// Override the `deviceId` sent in `SESSION_INIT (6)` (persisted into `SessionRecord`).
    pub fn device_id(mut self, device_id: impl Into<String>) -> Self {
        let id = device_id.into();
        if !id.trim().is_empty() {
            self.config.device_id = Some(id);
        }
        self
    }

    /// Override `mt_instanceid` sent in `SESSION_INIT (6)` (persisted into `SessionRecord`).
    pub fn mt_instance_id(mut self, mt_instance_id: impl Into<String>) -> Self {
        let id = mt_instance_id.into();
        if !id.trim().is_empty() {
            self.config.mt_instance_id = Some(id);
        }
        self
    }

    pub fn integrity(mut self, baseline: IntegrityBaseline) -> Self {
        self.config.integrity = Some(baseline);
        self
    }

    pub fn apk_integrity(mut self, apk_path: impl Into<PathBuf>) -> Self {
        self.config.apk_path = Some(apk_path.into());
        self
    }

    pub fn connector<C: TransportConnector>(mut self, connector: C) -> Self {
        self.config.connector = Some(Arc::new(connector));
        self
    }

    pub fn connector_arc(mut self, connector: Arc<dyn TransportConnector>) -> Self {
        self.config.connector = Some(connector);
        self
    }

    pub fn request_timeout(mut self, timeout: Duration) -> Self {
        self.config.request_timeout = timeout;
        self
    }

    pub fn keepalive_interval(mut self, interval: Duration) -> Self {
        self.config.keepalive_interval = interval;
        self
    }

    pub fn auto_reconnect(mut self, enabled: bool) -> Self {
        self.config.auto_reconnect = enabled;
        self
    }

    pub fn preserve_deleted_messages(mut self, enabled: bool) -> Self {
        self.config.preserve_deleted_messages = enabled;
        self
    }

    /// Select per-chat confirmed message and channel capacities.
    pub fn resource_profile(mut self, profile: ResourceProfile) -> Self {
        self.config.resource_profile = profile;
        self
    }

    /// Limit consecutive automatic retries. Zero disables them until a fresh connect.
    pub fn max_reconnect_attempts(mut self, limit: usize) -> Self {
        self.config.max_reconnect_attempts = Some(limit);
        self
    }

    pub fn reconnect_backoff(mut self, delays: Vec<Duration>) -> Self {
        if !delays.is_empty() {
            self.config.reconnect_backoff = delays;
        }
        self
    }

    async fn build_session_and_connector(
        mut self,
    ) -> Result<(ClientConfig, SessionRecord, Arc<dyn TransportConnector>), ClientError> {
        #[cfg(feature = "sqlite")]
        if self.config.sqlite.is_none() {
            if let Some(path) = self.sqlite_path.take() {
                let sqlite = SqliteStore::open(path).await?;
                self.config.store = Arc::new(sqlite.clone());
                self.config.sqlite = Some(sqlite);
            }
        }

        let clock = SystemClock;
        let explicit_user_agent = self.config.user_agent.is_some();
        let (mut record, mut dirty) = match self.config.store.load()? {
            Some(rec) => (rec, false),
            None => {
                let ua = self
                    .config
                    .user_agent
                    .clone()
                    .unwrap_or_else(|| UserAgent::from_preset(self.config.device_preset));
                let rec = SessionRecord::with_user_agent(ua, clock.now_millis());
                (rec, true)
            }
        };

        if let Some(custom_ua) = self.config.user_agent.clone() {
            if record.user_agent != custom_ua {
                record.user_agent = custom_ua;
                dirty = true;
            }
        }
        if let Some(custom_device_id) = self.config.device_id.clone() {
            if record.device_id != custom_device_id {
                record.device_id = custom_device_id;
                dirty = true;
            }
        }
        if let Some(custom_mt_id) = self.config.mt_instance_id.clone() {
            if record.mt_instance_id.as_deref() != Some(custom_mt_id.as_str()) {
                record.mt_instance_id = Some(custom_mt_id);
                dirty = true;
            }
        }

        if !explicit_user_agent
            && self.config.integrity.is_none()
            && self.config.apk_path.is_none()
            && max_proto::payload::LEGACY_MOBILE_VERSIONS
                .contains(&record.user_agent.app_version.as_str())
        {
            record.user_agent = record
                .user_agent
                .with_app_version(MAX_APP_VERSION, MAX_BUILD_NUMBER);
            dirty = true;
        }

        if dirty {
            self.config.store.save(&record)?;
        }

        if self.config.integrity.is_none() {
            if let Some(apk_path) = &self.config.apk_path {
                let abi = &record.user_agent.arch;
                let baseline = IntegrityBaseline::from_apk(apk_path, abi).map_err(|e| {
                    ClientError::InvalidArgument(format!("APK integrity error: {e}"))
                })?;
                self.config.integrity = Some(baseline);
            }
        }

        let connector = self.config.connector.clone().unwrap_or_else(|| {
            Arc::new(
                NativeTlsConnector::new(self.config.endpoint.clone(), self.config.trust.clone())
                    .with_fallback_endpoints(self.config.fallback_endpoints.clone())
                    .with_proxy(self.config.proxy.clone()),
            )
        });

        Ok((self.config, record, connector))
    }

    /// Connect, perform `SESSION_INIT (6)` and `LOGIN (19)` using the stored `login_token`.
    pub async fn connect(self) -> Result<MaxClient, ClientError> {
        let (config, record, connector) = self.build_session_and_connector().await?;
        if record.login_token.is_none() {
            return Err(ClientError::NotLoggedIn);
        }
        spawn_client(config, record, connector, true).await
    }

    /// Connect and complete `SESSION_INIT (6)`, stopping at `SessionState::Ready` so
    /// interactive SMS/2FA/registration flows (`client.auth()`) can proceed.
    pub async fn connect_for_auth(self) -> Result<MaxClient, ClientError> {
        let (config, record, connector) = self.build_session_and_connector().await?;
        spawn_client(config, record, connector, false).await
    }
}

impl Default for MaxClientBuilder {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn legacy_sessions_migrate_once_and_explicit_configuration_wins() {
        assert_eq!(MAX_APP_VERSION, max_integrity::LATEST_MAX_VERSION);
        for version in max_proto::payload::LEGACY_MOBILE_VERSIONS {
            let store = Arc::new(MemoryStore::default());
            let mut record = SessionRecord::new_random(123);
            record.login_token = Some("fixture".into());
            record.user_agent = record.user_agent.with_app_version(*version, 1);
            store.save(&record).unwrap();
            let baseline = IntegrityBaseline::for_app_version(version, "arm64-v8a").unwrap();
            let (_, pinned, _) = MaxClientBuilder::new()
                .store_arc(store.clone())
                .integrity(baseline)
                .build_session_and_connector()
                .await
                .unwrap();
            assert_eq!(pinned.user_agent.app_version, *version);
            assert_eq!(store.load().unwrap().unwrap().user_agent.build_number, 1);
            for _ in 0..2 {
                MaxClientBuilder::new()
                    .store_arc(store.clone())
                    .build_session_and_connector()
                    .await
                    .unwrap();
                let saved = store.load().unwrap().unwrap();
                assert_eq!(saved.user_agent.app_version, MAX_APP_VERSION);
                assert_eq!(saved.user_agent.build_number, MAX_BUILD_NUMBER);
                assert_eq!(saved.login_token.as_deref(), Some("fixture"));
            }
        }
    }

    #[tokio::test]
    async fn custom_user_agent_and_device_ids_apply_and_persist() {
        let store = Arc::new(MemoryStore::default());
        let custom_ua = UserAgent::default()
            .with_device_name("HONOR BRP-NX1")
            .with_os_version("Android 16")
            .with_screen("480dpi 480dpi 1264x2780")
            .with_locale("en")
            .with_device_locale("en")
            .with_timezone("Europe/Berlin");

        let (_, record, _) = MaxClientBuilder::new()
            .store_arc(store.clone())
            .user_agent(custom_ua.clone())
            .device_id("0123456789abcdef")
            .mt_instance_id("custom-mt-instance")
            .build_session_and_connector()
            .await
            .unwrap();

        assert_eq!(record.user_agent, custom_ua);
        assert_eq!(record.device_id, "0123456789abcdef");
        assert_eq!(record.mt_instance_id.as_deref(), Some("custom-mt-instance"));
        assert_eq!(store.load().unwrap().unwrap().user_agent, custom_ua);

        // Explicit UserAgent with older app_version is not overwritten by legacy migration.
        let legacy_custom = UserAgent::default()
            .with_device_name("Custom Phone")
            .with_app_version("26.44.1", 6954);
        let (_, updated, _) = MaxClientBuilder::new()
            .store_arc(store.clone())
            .user_agent(legacy_custom.clone())
            .build_session_and_connector()
            .await
            .unwrap();
        assert_eq!(updated.user_agent, legacy_custom);
        assert_eq!(updated.device_id, "0123456789abcdef");
    }
}
