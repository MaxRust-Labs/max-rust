use std::sync::Arc;
use std::time::Duration;

use max_proto::{Packet, PacketHeader, ProtoError, HEADER_LEN};
use rustls::pki_types::{CertificateDer, ServerName};
use rustls::{ClientConfig, RootCertStore};
use thiserror::Error;
use tokio::io::{AsyncReadExt, AsyncWriteExt, ReadHalf, WriteHalf};
use tokio::net::TcpStream;
use tokio_rustls::client::TlsStream;
use tokio_rustls::TlsConnector;
use tracing::debug;

use crate::proxy::{connect_tcp_through_proxy, ProxyConfig};

pub const DEFAULT_HOST: &str = "api2.oneme.ru";
pub const DEFAULT_PORT: u16 = 443;

#[derive(Debug, Error)]
pub enum TransportError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("TLS configuration error: {0}")]
    TlsConfig(String),

    #[error("invalid server DNS name '{0}'")]
    InvalidServerName(String),

    #[error("connection timed out after {0:?}")]
    Timeout(Duration),

    #[error("protocol framing error: {0}")]
    Proto(#[from] ProtoError),

    #[error("proxy error: {0}")]
    Proxy(String),
}

#[derive(Debug, Clone)]
pub struct Endpoint {
    pub host: String,
    pub port: u16,
    pub connect_timeout: Duration,
}

impl Default for Endpoint {
    fn default() -> Self {
        Self {
            host: DEFAULT_HOST.to_owned(),
            port: DEFAULT_PORT,
            connect_timeout: Duration::from_secs(15),
        }
    }
}

const RUSSIAN_TRUSTED_ROOTS_DER: &[&[u8]] = &[
    include_bytes!("../certs/ministry_of_digital_root.der"),
    include_bytes!("../certs/ministry_of_digital_sub.der"),
    include_bytes!("../certs/ministry_of_digital_sub_2024.der"),
    include_bytes!("../certs/rootca_ssl_rsa2022.der"),
];

/// Host-supplied TLS trust configuration (modeled on `whatsapp-rust` 0.8.0).
#[derive(Debug, Clone)]
pub struct TrustConfig {
    /// Include the Russian Trusted Root CA certificates used by `*.oneme.ru` (enabled by default).
    pub include_russian_trusted_roots: bool,
    /// Optional extra DER-encoded root CA certificates.
    pub extra_der_roots: Vec<Vec<u8>>,
}

impl Default for TrustConfig {
    fn default() -> Self {
        Self {
            include_russian_trusted_roots: true,
            extra_der_roots: Vec::new(),
        }
    }
}

impl TrustConfig {
    pub fn build_client_config(&self) -> Result<Arc<ClientConfig>, TransportError> {
        let mut root_store = RootCertStore::from_iter(
            webpki_roots::TLS_SERVER_ROOTS.iter().cloned(),
        );
        if self.include_russian_trusted_roots {
            for der in RUSSIAN_TRUSTED_ROOTS_DER {
                root_store
                    .add(CertificateDer::from(*der))
                    .map_err(|e| TransportError::TlsConfig(e.to_string()))?;
            }
        }
        for der in &self.extra_der_roots {
            root_store
                .add(CertificateDer::from(der.clone()))
                .map_err(|e| TransportError::TlsConfig(e.to_string()))?;
        }

        #[allow(deprecated)]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let config = ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|e| TransportError::TlsConfig(e.to_string()))?
            .with_root_certificates(root_store)
            .with_no_client_auth();

        Ok(Arc::new(config))
    }
}

/// Framed async TCP+TLS transport speaking the MAX mobile binary wire protocol.
pub struct TcpTlsTransport {
    stream: TlsStream<TcpStream>,
    endpoint: Endpoint,
}

impl TcpTlsTransport {
    pub async fn connect(
        endpoint: Endpoint,
        trust: &TrustConfig,
    ) -> Result<Self, TransportError> {
        Self::connect_with_proxy(endpoint, trust, None).await
    }

    pub async fn connect_with_proxy(
        endpoint: Endpoint,
        trust: &TrustConfig,
        proxy: Option<&ProxyConfig>,
    ) -> Result<Self, TransportError> {
        let tls_config = trust.build_client_config()?;
        let connector = TlsConnector::from(tls_config);
        let server_name = ServerName::try_from(endpoint.host.clone())
            .map_err(|_| TransportError::InvalidServerName(endpoint.host.clone()))?;

        let addr = format!("{}:{}", endpoint.host, endpoint.port);
        let tcp = if let Some(proxy_cfg) = proxy {
            connect_tcp_through_proxy(&endpoint, proxy_cfg).await?
        } else {
            debug!(%addr, "connecting TCP");
            let tcp = tokio::time::timeout(endpoint.connect_timeout, TcpStream::connect(&addr))
                .await
                .map_err(|_| TransportError::Timeout(endpoint.connect_timeout))??;
            tcp.set_nodelay(true)?;
            tcp
        };

        debug!(host = %endpoint.host, "starting TLS handshake");
        let stream = tokio::time::timeout(
            endpoint.connect_timeout,
            connector.connect(server_name, tcp),
        )
        .await
        .map_err(|_| TransportError::Timeout(endpoint.connect_timeout))??;

        debug!(%addr, "TLS connected");
        Ok(Self { stream, endpoint })
    }

    pub fn endpoint(&self) -> &Endpoint {
        &self.endpoint
    }

    pub async fn send_packet(&mut self, packet: &Packet) -> Result<(), TransportError> {
        write_packet_to(&mut self.stream, packet).await
    }

    pub async fn recv_packet(&mut self) -> Result<Packet, TransportError> {
        read_packet_from(&mut self.stream).await
    }

    /// Split the TLS stream into concurrent reader and writer halves for full-duplex operation.
    pub fn into_split(self) -> (PacketReader, PacketWriter) {
        let (read_half, write_half) = tokio::io::split(self.stream);
        (
            PacketReader::new(read_half),
            PacketWriter::new(write_half),
        )
    }

    /// Split into raw `tokio::io` read/write halves for wrapping in custom or type-erased readers.
    pub fn into_io_split(
        self,
    ) -> (
        ReadHalf<TlsStream<TcpStream>>,
        WriteHalf<TlsStream<TcpStream>>,
    ) {
        tokio::io::split(self.stream)
    }

    pub async fn close(mut self) -> Result<(), TransportError> {
        self.stream.shutdown().await?;
        Ok(())
    }
}

/// Generic reader half over any `AsyncRead + Unpin` stream (TCP+TLS, `tokio::io::duplex`, etc.).
pub struct GenericPacketReader<R> {
    stream: R,
}

impl<R: AsyncReadExt + Unpin> GenericPacketReader<R> {
    pub fn new(stream: R) -> Self {
        Self { stream }
    }

    pub async fn recv_packet(&mut self) -> Result<Packet, TransportError> {
        read_packet_from(&mut self.stream).await
    }
}

/// Generic writer half over any `AsyncWrite + Unpin` stream.
pub struct GenericPacketWriter<W> {
    stream: W,
}

impl<W: AsyncWriteExt + Unpin> GenericPacketWriter<W> {
    pub fn new(stream: W) -> Self {
        Self { stream }
    }

    pub async fn send_packet(&mut self, packet: &Packet) -> Result<(), TransportError> {
        write_packet_to(&mut self.stream, packet).await
    }

    pub async fn shutdown(&mut self) -> Result<(), TransportError> {
        self.stream.shutdown().await?;
        Ok(())
    }
}

/// Read half of a split `TcpTlsTransport`.
pub type PacketReader = GenericPacketReader<ReadHalf<TlsStream<TcpStream>>>;

/// Write half of a split `TcpTlsTransport`.
pub type PacketWriter = GenericPacketWriter<WriteHalf<TlsStream<TcpStream>>>;

pub async fn write_packet_to<W: AsyncWriteExt + Unpin>(
    writer: &mut W,
    packet: &Packet,
) -> Result<(), TransportError> {
    let wire = packet.encode()?;
    debug!(
        seq = packet.seq,
        opcode = %packet.opcode_enum(),
        cmd = ?packet.cmd,
        wire_bytes = wire.len(),
        raw_bytes = packet.payload.len(),
        "sending packet"
    );
    writer.write_all(&wire).await?;
    writer.flush().await?;
    Ok(())
}

pub async fn read_packet_from<R: AsyncReadExt + Unpin>(
    reader: &mut R,
) -> Result<Packet, TransportError> {
    let mut hdr_buf = [0u8; HEADER_LEN];
    reader.read_exact(&mut hdr_buf).await?;
    let header = PacketHeader::decode(&hdr_buf)?;

    let mut wire_payload = vec![0u8; header.payload_len as usize];
    if !wire_payload.is_empty() {
        reader.read_exact(&mut wire_payload).await?;
    }
    let packet = Packet::decode_body(header, &wire_payload)?;
    debug!(
        seq = packet.seq,
        opcode = %packet.opcode_enum(),
        cmd = ?packet.cmd,
        cof = header.cof,
        wire_bytes = header.payload_len,
        raw_bytes = packet.payload.len(),
        "received packet"
    );
    Ok(packet)
}
