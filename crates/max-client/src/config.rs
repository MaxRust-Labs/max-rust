use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use max_core::{Clock, IntegrityBaseline, MemoryStore, SessionRecord, SessionStore, SystemClock};
use max_proto::payload::{DevicePreset, MAX_APP_VERSION, MAX_BUILD_NUMBER};
use max_transport_native::{Endpoint, ProxyConfig, TrustConfig, DEFAULT_HOST, DEFAULT_PORT};

use crate::error::ClientError;
use crate::runtime::spawn_client;
use crate::transport::{NativeTlsConnector, TransportConnector};
use crate::MaxClient;

#[cfg(feature = "json-store")]
use crate::store::JsonFileStore;
#[cfg(feature = "sqlite")]
use crate::store::SqliteStore;

/// Runtime configuration for `MaxClient`.
pub struct ClientConfig {
    pub endpoint: Endpoint,
    pub fallback_endpoints: Vec<Endpoint>,
    pub proxy: Option<ProxyConfig>,
    pub trust: TrustConfig,
    pub store: Arc<dyn SessionStore>,
    #[cfg(feature = "sqlite")]
    pub sqlite: Option<SqliteStore>,
    pub device_preset: DevicePreset,
    pub integrity: Option<IntegrityBaseline>,
    pub apk_path: Option<PathBuf>,
    pub connector: Option<Arc<dyn TransportConnector>>,
    pub request_timeout: Duration,
    pub keepalive_interval: Duration,
    pub auto_reconnect: bool,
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
            integrity: None,
            apk_path: None,
            connector: None,
            request_timeout: Duration::from_secs(20),
            keepalive_interval: Duration::from_secs(25),
            auto_reconnect: true,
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
        let mut record = match self.config.store.load()? {
            Some(rec) => rec,
            None => {
                let rec = SessionRecord::with_preset(self.config.device_preset, clock.now_millis());
                self.config.store.save(&rec)?;
                rec
            }
        };

        if self.config.integrity.is_none()
            && self.config.apk_path.is_none()
            && matches!(
                record.user_agent.app_version.as_str(),
                "26.43.0" | "26.44.0" | "26.44.1"
            )
        {
            record.user_agent = record
                .user_agent
                .with_app_version(MAX_APP_VERSION, MAX_BUILD_NUMBER);
            self.config.store.save(&record)?;
        }

        if self.config.integrity.is_none() {
            if let Some(apk_path) = &self.config.apk_path {
                let abi = &record.user_agent.arch;
                let baseline = IntegrityBaseline::from_apk(apk_path, abi)
                    .map_err(|e| ClientError::InvalidArgument(format!("APK integrity error: {e}")))?;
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
