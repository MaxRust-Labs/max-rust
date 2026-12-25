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
        let mut root_store =
            RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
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
    pub async fn connect(endpoint: Endpoint, trust: &TrustConfig) -> Result<Self, TransportError> {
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
        (PacketReader::new(read_half), PacketWriter::new(write_half))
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

const SCRATCH_RETAIN_CAP: usize = 64 * 1024;

/// Generic reader half over any `AsyncRead + Unpin` stream (TCP+TLS, `tokio::io::duplex`, etc.).
pub struct GenericPacketReader<R> {
    stream: R,
    scratch: Vec<u8>,
}

impl<R: AsyncReadExt + Unpin> GenericPacketReader<R> {
    pub fn new(stream: R) -> Self {
        Self {
            stream,
            scratch: Vec::new(),
        }
    }

    pub async fn recv_packet(&mut self) -> Result<Packet, TransportError> {
        read_packet_into_scratch(&mut self.stream, &mut self.scratch).await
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
    let mut scratch = Vec::new();
    read_packet_into_scratch(reader, &mut scratch).await
}

async fn read_packet_into_scratch<R: AsyncReadExt + Unpin>(
    reader: &mut R,
    scratch: &mut Vec<u8>,
) -> Result<Packet, TransportError> {
    let mut hdr_buf = [0u8; HEADER_LEN];
    reader.read_exact(&mut hdr_buf).await?;
    let header = PacketHeader::decode(&hdr_buf)?;
    let len = header.payload_len as usize;

    let packet = if header.cof == 0 {
        // Avoid the extra `wire_payload.to_vec()` copy for uncompressed frames (WIREPERF-02).
        let mut payload = vec![0u8; len];
        if len > 0 {
            reader.read_exact(&mut payload).await?;
        }
        Packet {
            ver: header.ver,
            cmd: header.cmd,
            seq: header.seq,
            opcode: header.opcode,
            payload,
        }
    } else {
        scratch.resize(len, 0);
        let res = if len > 0 {
            reader.read_exact(&mut scratch[..len]).await
        } else {
            Ok(0)
        };
        if let Err(e) = res {
            shrink_scratch(scratch);
            return Err(e.into());
        }
        let decoded = Packet::decode_body(header, &scratch[..len]);
        shrink_scratch(scratch);
        decoded?
    };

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

fn shrink_scratch(scratch: &mut Vec<u8>) {
    scratch.clear();
    if scratch.capacity() > SCRATCH_RETAIN_CAP {
        scratch.shrink_to(SCRATCH_RETAIN_CAP);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use max_proto::{PacketCmd, PROTOCOL_VERSION};

    #[tokio::test]
    async fn rel560_reader_reuses_scratch_shrinks_after_large_frame_and_preserves_errors() {
        let (mut writer, reader) = tokio::io::duplex(256 * 1024);
        let mut pkt_reader = GenericPacketReader::new(reader);

        // Uncompressed frame (`cof == 0`) with zero double-copy.
        let raw_pkt = Packet {
            ver: PROTOCOL_VERSION,
            cmd: PacketCmd::ResponseOk,
            seq: 1,
            opcode: 19,
            payload: b"hello".to_vec(),
        };
        let raw_wire = raw_pkt.encode_uncompressed().unwrap();

        // Large incompressible-ish LZ4 frame exceeding SCRATCH_RETAIN_CAP.
        let mut big_payload = Vec::with_capacity(96 * 1024);
        let mut x: u32 = 0x1234_5678;
        for _ in 0..(96 * 1024) {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            big_payload.push((x >> 24) as u8);
        }
        let big_pkt = Packet {
            ver: PROTOCOL_VERSION,
            cmd: PacketCmd::ResponseOk,
            seq: 2,
            opcode: 49,
            payload: big_payload.clone(),
        };
        let big_wire = big_pkt.encode().unwrap();

        // Small compressed frame afterwards.
        let small_lz4 = Packet {
            ver: PROTOCOL_VERSION,
            cmd: PacketCmd::ResponseOk,
            seq: 3,
            opcode: 49,
            payload: vec![b'A'; 512],
        };
        let small_wire = small_lz4.encode().unwrap();

        let writer_task = tokio::spawn(async move {
            // Write raw packet fragmented 1 byte at a time.
            for chunk in raw_wire.chunks(1) {
                writer.write_all(chunk).await.unwrap();
            }
            writer.write_all(&big_wire).await.unwrap();
            writer.write_all(&small_wire).await.unwrap();
            // Truncated frame header/body to verify error equivalence.
            writer
                .write_all(&[10, 0, 0, 4, 0, 19, 0, 0, 0, 5, 1, 2])
                .await
                .unwrap();
        });

        let got_raw = pkt_reader.recv_packet().await.unwrap();
        assert_eq!(got_raw.payload, b"hello");
        assert_eq!(pkt_reader.scratch.capacity(), 0);

        let got_big = pkt_reader.recv_packet().await.unwrap();
        assert_eq!(got_big.payload, big_payload);
        assert!(pkt_reader.scratch.capacity() <= SCRATCH_RETAIN_CAP);

        let got_small = pkt_reader.recv_packet().await.unwrap();
        assert_eq!(got_small.payload, vec![b'A'; 512]);
        assert!(pkt_reader.scratch.capacity() <= SCRATCH_RETAIN_CAP);

        let err = pkt_reader.recv_packet().await;
        assert!(err.is_err());

        writer_task.await.unwrap();
    }
}
