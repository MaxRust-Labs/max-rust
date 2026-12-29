use std::future::Future;
use std::pin::Pin;

use max_transport_native::{
    Endpoint, GenericPacketReader, GenericPacketWriter, ProxyConfig, TcpTlsTransport,
    TransportError, TrustConfig,
};
use tokio::io::{AsyncRead, AsyncWrite};
use tracing::warn;

pub type BoxedReader = GenericPacketReader<Box<dyn AsyncRead + Send + Unpin>>;
pub type BoxedWriter = GenericPacketWriter<Box<dyn AsyncWrite + Send + Unpin>>;

/// Type-erased full-duplex framed packet transport (`TcpTlsTransport` or `tokio::io::duplex`).
pub struct BoxedTransport {
    pub reader: BoxedReader,
    pub writer: BoxedWriter,
}

impl BoxedTransport {
    pub fn from_io<S>(stream: S) -> Self
    where
        S: AsyncRead + AsyncWrite + Send + Unpin + 'static,
    {
        let (read_half, write_half) = tokio::io::split(stream);
        Self::from_halves(read_half, write_half)
    }

    pub fn from_halves<R, W>(reader: R, writer: W) -> Self
    where
        R: AsyncRead + Send + Unpin + 'static,
        W: AsyncWrite + Send + Unpin + 'static,
    {
        Self {
            reader: GenericPacketReader::new(Box::new(reader)),
            writer: GenericPacketWriter::new(Box::new(writer)),
        }
    }

    pub fn from_tcp_tls(transport: TcpTlsTransport) -> Self {
        let (read_half, write_half) = transport.into_io_split();
        Self::from_halves(read_half, write_half)
    }
}

/// Async transport connector abstraction allowing `MockServer` (`tokio::io::duplex`) in tests.
pub trait TransportConnector: Send + Sync + 'static {
    fn connect(
        &self,
    ) -> Pin<Box<dyn Future<Output = Result<BoxedTransport, TransportError>> + Send + '_>>;
}

/// Default production connector establishing TCP+TLS connections to `api2.oneme.ru:443`
/// with optional proxy tunneling and sequential endpoint failover.
#[derive(Debug, Clone)]
pub struct NativeTlsConnector {
    pub endpoint: Endpoint,
    pub fallback_endpoints: Vec<Endpoint>,
    pub trust: TrustConfig,
    pub proxy: Option<ProxyConfig>,
}

impl NativeTlsConnector {
    pub fn new(endpoint: Endpoint, trust: TrustConfig) -> Self {
        Self {
            endpoint,
            fallback_endpoints: Vec::new(),
            trust,
            proxy: None,
        }
    }

    pub fn with_fallback_endpoints(mut self, fallback_endpoints: Vec<Endpoint>) -> Self {
        self.fallback_endpoints = fallback_endpoints;
        self
    }

    pub fn with_proxy(mut self, proxy: Option<ProxyConfig>) -> Self {
        self.proxy = proxy;
        self
    }

    pub fn endpoints(&self) -> impl Iterator<Item = &Endpoint> {
        std::iter::once(&self.endpoint).chain(self.fallback_endpoints.iter())
    }
}

impl TransportConnector for NativeTlsConnector {
    fn connect(
        &self,
    ) -> Pin<Box<dyn Future<Output = Result<BoxedTransport, TransportError>> + Send + '_>> {
        let endpoints: Vec<Endpoint> = self.endpoints().cloned().collect();
        let trust = self.trust.clone();
        let proxy = self.proxy.clone();
        Box::pin(async move {
            let mut last_err = None;
            for (idx, ep) in endpoints.iter().enumerate() {
                match TcpTlsTransport::connect_with_proxy(ep.clone(), &trust, proxy.as_ref()).await
                {
                    Ok(transport) => return Ok(BoxedTransport::from_tcp_tls(transport)),
                    Err(err) => {
                        if idx + 1 < endpoints.len() {
                            warn!(
                                host = %ep.host,
                                port = ep.port,
                                error = %err,
                                "endpoint connection failed, trying fallback endpoint"
                            );
                        }
                        last_err = Some(err);
                    }
                }
            }
            Err(last_err.unwrap_or_else(|| {
                TransportError::Io(std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    "no endpoints configured",
                ))
            }))
        })
    }
}

// ---------------------------------------------------------------------------
// 0.100.0 · RuntimeDependencyMap & PortableEnv abstractions (PORT-01..05)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EnvCapability {
    Timers,
    TaskRunner,
    Randomness,
    Network,
    Filesystem,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutionModel {
    SingleThreaded,
    MultiThreaded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FsPolicy {
    Enabled,
    Disabled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvUnsupportedError {
    pub capability: EnvCapability,
    pub reason: String,
}

impl std::fmt::Display for EnvUnsupportedError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "unsupported capability {:?}: {}",
            self.capability, self.reason
        )
    }
}

impl std::error::Error for EnvUnsupportedError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrateDependencyProfile {
    pub crate_name: &'static str,
    pub uses_timers: bool,
    pub uses_task_runner: bool,
    pub uses_rng: bool,
    pub uses_network: bool,
    pub uses_filesystem: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeDependencyMap {
    pub crates: Vec<CrateDependencyProfile>,
}

impl RuntimeDependencyMap {
    /// Programmatically auditable map of runtime/OS dependencies across all 5 workspace crates.
    pub fn workspace_audit() -> Self {
        Self {
            crates: vec![
                CrateDependencyProfile {
                    crate_name: "max-proto",
                    uses_timers: false,
                    uses_task_runner: false,
                    uses_rng: false,
                    uses_network: false,
                    uses_filesystem: false,
                },
                CrateDependencyProfile {
                    crate_name: "max-integrity",
                    uses_timers: false,
                    uses_task_runner: false,
                    uses_rng: false,
                    uses_network: false,
                    uses_filesystem: false,
                },
                CrateDependencyProfile {
                    crate_name: "max-core",
                    uses_timers: false,
                    uses_task_runner: false,
                    uses_rng: false,
                    uses_network: false,
                    uses_filesystem: false,
                },
                CrateDependencyProfile {
                    crate_name: "max-transport-native",
                    uses_timers: true,
                    uses_task_runner: true,
                    uses_rng: false,
                    uses_network: true,
                    uses_filesystem: false,
                },
                CrateDependencyProfile {
                    crate_name: "max-client",
                    uses_timers: true,
                    uses_task_runner: true,
                    uses_rng: true,
                    uses_network: true,
                    uses_filesystem: true,
                },
            ],
        }
    }

    pub fn profile(&self, crate_name: &str) -> Option<&CrateDependencyProfile> {
        self.crates.iter().find(|c| c.crate_name == crate_name)
    }
}

pub trait PortableTimer {
    fn now_ms(&self) -> i64;
    fn advance_or_sleep_ms(&mut self, duration_ms: u64);
}

pub trait PortableRng {
    fn next_u64(&mut self) -> u64;
}

pub trait PortableTaskRunner {
    fn execution_model(&self) -> ExecutionModel;
    fn spawn_token(&mut self, label: &str) -> u64;
    fn cancel_token(&mut self, token: u64) -> bool;
    fn is_cancelled(&self, token: u64) -> bool;
}

pub trait PortableEnv: PortableTimer + PortableRng + PortableTaskRunner {
    fn fs_policy(&self) -> FsPolicy;

    fn ensure_capability(&self, cap: EnvCapability) -> Result<(), EnvUnsupportedError> {
        if cap == EnvCapability::Filesystem && self.fs_policy() == FsPolicy::Disabled {
            return Err(EnvUnsupportedError {
                capability: cap,
                reason: "filesystem access disabled by FsPolicy::Disabled".to_owned(),
            });
        }
        Ok(())
    }
}

#[derive(Debug)]
pub struct NativePortableEnv {
    fs_policy: FsPolicy,
    offset_ms: i64,
    next_id: u64,
    cancelled: std::collections::BTreeSet<u64>,
    rng_state: u64,
}

impl NativePortableEnv {
    pub fn new(fs_policy: FsPolicy) -> Self {
        let seed = max_core::Clock::now_millis(&max_core::SystemClock) as u64;
        Self {
            fs_policy,
            offset_ms: 0,
            next_id: 1,
            cancelled: std::collections::BTreeSet::new(),
            rng_state: seed ^ 0x9E37_79B9_7F4A_7C15,
        }
    }
}

impl PortableTimer for NativePortableEnv {
    fn now_ms(&self) -> i64 {
        max_core::Clock::now_millis(&max_core::SystemClock).saturating_add(self.offset_ms)
    }

    fn advance_or_sleep_ms(&mut self, duration_ms: u64) {
        self.offset_ms = self.offset_ms.saturating_add(duration_ms as i64);
    }
}

impl PortableRng for NativePortableEnv {
    fn next_u64(&mut self) -> u64 {
        let mut x = self.rng_state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng_state = x;
        x
    }
}

impl PortableTaskRunner for NativePortableEnv {
    fn execution_model(&self) -> ExecutionModel {
        ExecutionModel::MultiThreaded
    }

    fn spawn_token(&mut self, _label: &str) -> u64 {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        id
    }

    fn cancel_token(&mut self, token: u64) -> bool {
        self.cancelled.insert(token)
    }

    fn is_cancelled(&self, token: u64) -> bool {
        self.cancelled.contains(&token)
    }
}

impl PortableEnv for NativePortableEnv {
    fn fs_policy(&self) -> FsPolicy {
        self.fs_policy
    }
}

#[derive(Debug)]
pub struct TestPortableEnv {
    now_ms: i64,
    fs_policy: FsPolicy,
    rng_state: u64,
    next_id: u64,
    cancelled: std::collections::BTreeSet<u64>,
}

impl TestPortableEnv {
    pub fn new(start_ms: i64, seed: u64, fs_policy: FsPolicy) -> Self {
        Self {
            now_ms: start_ms,
            fs_policy,
            rng_state: seed.max(1),
            next_id: 1,
            cancelled: std::collections::BTreeSet::new(),
        }
    }
}

impl PortableTimer for TestPortableEnv {
    fn now_ms(&self) -> i64 {
        self.now_ms
    }

    fn advance_or_sleep_ms(&mut self, duration_ms: u64) {
        self.now_ms = self.now_ms.saturating_add(duration_ms as i64);
    }
}

impl PortableRng for TestPortableEnv {
    fn next_u64(&mut self) -> u64 {
        self.rng_state = self
            .rng_state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        self.rng_state
    }
}

impl PortableTaskRunner for TestPortableEnv {
    fn execution_model(&self) -> ExecutionModel {
        ExecutionModel::SingleThreaded
    }

    fn spawn_token(&mut self, _label: &str) -> u64 {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        id
    }

    fn cancel_token(&mut self, token: u64) -> bool {
        self.cancelled.insert(token)
    }

    fn is_cancelled(&self, token: u64) -> bool {
        self.cancelled.contains(&token)
    }
}

impl PortableEnv for TestPortableEnv {
    fn fs_policy(&self) -> FsPolicy {
        self.fs_policy
    }
}

/// Shared cancel-and-restart scenario executable identically on `NativePortableEnv` and `TestPortableEnv`.
pub fn run_portable_cancel_restart_scenario<E: PortableEnv>(
    env: &mut E,
) -> Result<(u64, u64), EnvUnsupportedError> {
    let t0 = env.now_ms();
    let tok1 = env.spawn_token("sync-1");
    env.advance_or_sleep_ms(250);
    let cancelled_ok = env.cancel_token(tok1);
    let r1 = env.next_u64();
    let tok2 = env.spawn_token("sync-2");
    if !cancelled_ok || env.now_ms() < t0 + 250 || !env.is_cancelled(tok1) || env.is_cancelled(tok2)
    {
        return Err(EnvUnsupportedError {
            capability: EnvCapability::TaskRunner,
            reason: "cancel/restart invariant violated".to_owned(),
        });
    }
    Ok((tok2, r1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn port_01_05_audit_fs_policy_and_dual_env_cancel_restart() {
        let map = RuntimeDependencyMap::workspace_audit();
        let proto = map.profile("max-proto").unwrap();
        let core = map.profile("max-core").unwrap();
        assert!(!proto.uses_network && !proto.uses_filesystem && !proto.uses_task_runner);
        assert!(!core.uses_network && !core.uses_filesystem && !core.uses_task_runner);

        let mut test_env = TestPortableEnv::new(1_000, 42, FsPolicy::Disabled);
        assert_eq!(test_env.execution_model(), ExecutionModel::SingleThreaded);
        assert!(test_env
            .ensure_capability(EnvCapability::Filesystem)
            .is_err());
        let (t2_test, _) = run_portable_cancel_restart_scenario(&mut test_env).unwrap();
        assert_eq!(t2_test, 2);

        let mut native_env = NativePortableEnv::new(FsPolicy::Enabled);
        assert_eq!(native_env.execution_model(), ExecutionModel::MultiThreaded);
        assert!(native_env
            .ensure_capability(EnvCapability::Filesystem)
            .is_ok());
        let (t2_native, _) = run_portable_cancel_restart_scenario(&mut native_env).unwrap();
        assert_eq!(t2_native, 2);
    }
}
