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
