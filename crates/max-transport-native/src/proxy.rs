use std::fmt;
use std::net::{IpAddr, SocketAddr};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tracing::debug;

use crate::tls::{Endpoint, TransportError};

/// Outbound proxy configuration for tunneling `TcpTlsTransport` connections.
#[derive(Clone, PartialEq, Eq)]
pub enum ProxyConfig {
    Socks5 {
        addr: String,
        username: Option<String>,
        password: Option<String>,
    },
    HttpConnect {
        addr: String,
        username: Option<String>,
        password: Option<String>,
    },
}

impl fmt::Debug for ProxyConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Socks5 {
                addr,
                username,
                password,
            } => f
                .debug_struct("Socks5")
                .field("addr", addr)
                .field("username", &username.as_ref().map(|_| "[REDACTED]"))
                .field("password", &password.as_ref().map(|_| "[REDACTED]"))
                .finish(),
            Self::HttpConnect {
                addr,
                username,
                password,
            } => f
                .debug_struct("HttpConnect")
                .field("addr", addr)
                .field("username", &username.as_ref().map(|_| "[REDACTED]"))
                .field("password", &password.as_ref().map(|_| "[REDACTED]"))
                .finish(),
        }
    }
}

impl ProxyConfig {
    pub fn socks5(addr: impl Into<String>) -> Self {
        Self::Socks5 {
            addr: addr.into(),
            username: None,
            password: None,
        }
    }

    pub fn http_connect(addr: impl Into<String>) -> Self {
        Self::HttpConnect {
            addr: addr.into(),
            username: None,
            password: None,
        }
    }

    /// Parse a proxy URL (`socks5://[user:pass@]host[:port]` or `http://[user:pass@]host[:port]`).
    pub fn from_url(raw: &str) -> Result<Self, TransportError> {
        let trimmed = raw.trim();
        let (is_socks5, rest, default_port) = if let Some(r) = trimmed.strip_prefix("socks5://") {
            (true, r, 1080u16)
        } else if let Some(r) = trimmed.strip_prefix("socks5h://") {
            (true, r, 1080u16)
        } else if let Some(r) = trimmed.strip_prefix("http://") {
            (false, r, 8080u16)
        } else {
            return Err(TransportError::Proxy(
                "unsupported proxy URL scheme (expected socks5://, socks5h://, or http://)"
                    .to_owned(),
            ));
        };

        let authority = rest.split('/').next().unwrap_or(rest);
        let (userinfo, hostport) = match authority.rsplit_once('@') {
            Some((u, h)) => (Some(u), h),
            None => (None, authority),
        };

        let (username, password) = match userinfo {
            Some(ui) if !ui.is_empty() => match ui.split_once(':') {
                Some((u, p)) => (Some(u.to_owned()), Some(p.to_owned())),
                None => (Some(ui.to_owned()), None),
            },
            _ => (None, None),
        };

        let addr = normalize_host_port(hostport, default_port)?;
        if is_socks5 {
            Ok(Self::Socks5 {
                addr,
                username,
                password,
            })
        } else {
            Ok(Self::HttpConnect {
                addr,
                username,
                password,
            })
        }
    }

    pub fn addr(&self) -> &str {
        match self {
            Self::Socks5 { addr, .. } | Self::HttpConnect { addr, .. } => addr,
        }
    }
}

fn normalize_host_port(hostport: &str, default_port: u16) -> Result<String, TransportError> {
    if hostport.is_empty() {
        return Err(TransportError::Proxy("proxy host is empty".to_owned()));
    }
    if hostport.starts_with('[') {
        if hostport.parse::<SocketAddr>().is_ok() {
            return Ok(hostport.to_owned());
        }
        if let Some(stripped) = hostport.strip_suffix(']') {
            return Ok(format!("{stripped}]:{default_port}"));
        }
        return Err(TransportError::Proxy(
            "invalid IPv6 proxy address".to_owned(),
        ));
    }
    if hostport.contains(':') {
        Ok(hostport.to_owned())
    } else {
        Ok(format!("{hostport}:{default_port}"))
    }
}

/// Establish a TCP connection to `endpoint` tunneled through `proxy`.
pub async fn connect_tcp_through_proxy(
    endpoint: &Endpoint,
    proxy: &ProxyConfig,
) -> Result<TcpStream, TransportError> {
    let fut = async {
        debug!(proxy = ?proxy, target_host = %endpoint.host, target_port = endpoint.port, "connecting via proxy");
        let mut stream = TcpStream::connect(proxy.addr()).await?;
        stream.set_nodelay(true)?;
        match proxy {
            ProxyConfig::Socks5 {
                username, password, ..
            } => {
                socks5_handshake(
                    &mut stream,
                    &endpoint.host,
                    endpoint.port,
                    username.as_deref(),
                    password.as_deref(),
                )
                .await?;
            }
            ProxyConfig::HttpConnect {
                username, password, ..
            } => {
                http_connect_handshake(
                    &mut stream,
                    &endpoint.host,
                    endpoint.port,
                    username.as_deref(),
                    password.as_deref(),
                )
                .await?;
            }
        }
        Ok::<TcpStream, TransportError>(stream)
    };

    tokio::time::timeout(endpoint.connect_timeout, fut)
        .await
        .map_err(|_| TransportError::Timeout(endpoint.connect_timeout))?
}

async fn socks5_handshake(
    stream: &mut TcpStream,
    host: &str,
    port: u16,
    username: Option<&str>,
    password: Option<&str>,
) -> Result<(), TransportError> {
    let has_auth = username.is_some();
    if has_auth {
        stream.write_all(&[0x05, 0x02, 0x00, 0x02]).await?;
    } else {
        stream.write_all(&[0x05, 0x01, 0x00]).await?;
    }
    stream.flush().await?;

    let mut method_reply = [0u8; 2];
    stream.read_exact(&mut method_reply).await?;
    if method_reply[0] != 0x05 {
        return Err(TransportError::Proxy(format!(
            "unexpected SOCKS version {}",
            method_reply[0]
        )));
    }
    match method_reply[1] {
        0x00 => {}
        0x02 => {
            let user = username.unwrap_or("");
            let pass = password.unwrap_or("");
            if user.len() > 255 || pass.len() > 255 {
                return Err(TransportError::Proxy(
                    "SOCKS5 credentials exceed 255 bytes".to_owned(),
                ));
            }
            let mut auth_req = Vec::with_capacity(3 + user.len() + pass.len());
            auth_req.push(0x01);
            auth_req.push(user.len() as u8);
            auth_req.extend_from_slice(user.as_bytes());
            auth_req.push(pass.len() as u8);
            auth_req.extend_from_slice(pass.as_bytes());
            stream.write_all(&auth_req).await?;
            stream.flush().await?;

            let mut auth_reply = [0u8; 2];
            stream.read_exact(&mut auth_reply).await?;
            if auth_reply[1] != 0x00 {
                return Err(TransportError::Proxy(
                    "SOCKS5 username/password authentication rejected".to_owned(),
                ));
            }
        }
        0xFF => {
            return Err(TransportError::Proxy(
                "SOCKS5 server rejected all offered authentication methods".to_owned(),
            ));
        }
        other => {
            return Err(TransportError::Proxy(format!(
                "unsupported SOCKS5 authentication method {other:#x}"
            )));
        }
    }

    let mut req = Vec::with_capacity(7 + host.len());
    req.extend_from_slice(&[0x05, 0x01, 0x00]);
    if let Ok(ip) = host.parse::<IpAddr>() {
        match ip {
            IpAddr::V4(v4) => {
                req.push(0x01);
                req.extend_from_slice(&v4.octets());
            }
            IpAddr::V6(v6) => {
                req.push(0x04);
                req.extend_from_slice(&v6.octets());
            }
        }
    } else {
        if host.len() > 255 {
            return Err(TransportError::Proxy(
                "target hostname exceeds 255 bytes for SOCKS5".to_owned(),
            ));
        }
        req.push(0x03);
        req.push(host.len() as u8);
        req.extend_from_slice(host.as_bytes());
    }
    req.extend_from_slice(&port.to_be_bytes());

    stream.write_all(&req).await?;
    stream.flush().await?;

    let mut hdr = [0u8; 4];
    stream.read_exact(&mut hdr).await?;
    if hdr[0] != 0x05 {
        return Err(TransportError::Proxy(format!(
            "unexpected SOCKS5 reply version {}",
            hdr[0]
        )));
    }
    if hdr[1] != 0x00 {
        return Err(TransportError::Proxy(format!(
            "SOCKS5 CONNECT failed with code {:#x}",
            hdr[1]
        )));
    }

    let addr_len = match hdr[3] {
        0x01 => 4usize,
        0x04 => 16usize,
        0x03 => {
            let mut len_buf = [0u8; 1];
            stream.read_exact(&mut len_buf).await?;
            len_buf[0] as usize
        }
        atyp => {
            return Err(TransportError::Proxy(format!(
                "unknown SOCKS5 bound address type {atyp:#x}"
            )));
        }
    };
    let mut discard = vec![0u8; addr_len + 2];
    stream.read_exact(&mut discard).await?;
    Ok(())
}

async fn http_connect_handshake(
    stream: &mut TcpStream,
    host: &str,
    port: u16,
    username: Option<&str>,
    password: Option<&str>,
) -> Result<(), TransportError> {
    let target = if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    };

    let mut req = format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n");
    if let Some(user) = username {
        let creds = format!("{user}:{}", password.unwrap_or(""));
        let encoded = encode_base64(creds.as_bytes());
        req.push_str(&format!("Proxy-Authorization: Basic {encoded}\r\n"));
    }
    req.push_str("\r\n");

    stream.write_all(req.as_bytes()).await?;
    stream.flush().await?;

    // Read byte-by-byte until `\r\n\r\n` so we never over-read subsequent TLS bytes.
    let mut buf = Vec::with_capacity(256);
    let mut b = [0u8; 1];
    loop {
        stream.read_exact(&mut b).await?;
        buf.push(b[0]);
        if buf.ends_with(b"\r\n\r\n") {
            break;
        }
        if buf.len() >= 8192 {
            return Err(TransportError::Proxy(
                "HTTP CONNECT response header exceeded 8 KiB".to_owned(),
            ));
        }
    }

    let header_str = String::from_utf8_lossy(&buf);
    let status_line = header_str.lines().next().unwrap_or("");
    let code = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|c| c.parse::<u16>().ok())
        .ok_or_else(|| {
            TransportError::Proxy("malformed HTTP CONNECT response status line".to_owned())
        })?;
    if !(200..300).contains(&code) {
        return Err(TransportError::Proxy(format!(
            "HTTP CONNECT rejected with status {code}"
        )));
    }
    Ok(())
}

fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

/// Strip an optional port suffix while preserving unbracketed IPv6 literals and CIDRs.
fn strip_host_port(raw: &str) -> &str {
    let trimmed = raw.trim();
    if trimmed.contains('/') {
        return trimmed;
    }
    if let Some(rest) = trimmed.strip_prefix('[') {
        if let Some(end) = rest.find(']') {
            return &rest[..end];
        }
        return rest.trim_end_matches(']');
    }
    if let Some(idx) = trimmed.rfind(':') {
        if trimmed.find(':') == Some(idx) {
            return &trimmed[..idx];
        }
    }
    trimmed
}

/// Normalize a single `bypass_hosts` rule into lowercase canonical form.
///
/// Rejects empty rules, comma-joined lists, bare `.`, and bare `*.` wildcards.
/// Supports exact domains, `*.example.org` / `.example.org` subdomain rules,
/// IPv4/IPv6 addresses (optionally bracketed and with ports), CIDRs, and `*`.
pub fn normalize_bypass_pattern(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains(',') || trimmed.chars().any(char::is_whitespace) {
        return None;
    }
    if trimmed == "*" {
        return Some("*".to_owned());
    }
    let without_port = strip_host_port(trimmed);
    let stripped = without_port
        .strip_prefix("*.")
        .or_else(|| without_port.strip_prefix('.'))
        .unwrap_or(without_port)
        .trim_end_matches('.')
        .trim();
    if stripped.is_empty() || stripped == "*" || stripped.starts_with('.') {
        return None;
    }
    if let Some((addr, prefix)) = stripped.split_once('/') {
        let parsed_ip = addr.trim().parse::<IpAddr>().ok()?;
        let bits = prefix.trim().parse::<u32>().ok()?;
        let max_bits = match parsed_ip {
            IpAddr::V4(_) => 32,
            IpAddr::V6(_) => 128,
        };
        if bits > max_bits {
            return None;
        }
        return Some(format!("{parsed_ip}/{bits}"));
    }
    Some(stripped.to_ascii_lowercase())
}

fn matches_cidr(target_ip: IpAddr, cidr: &str) -> bool {
    let Some((addr_str, prefix_str)) = cidr.split_once('/') else {
        return false;
    };
    let Ok(net_ip) = addr_str.trim().parse::<IpAddr>() else {
        return false;
    };
    let Ok(prefix) = prefix_str.trim().parse::<u32>() else {
        return false;
    };
    match (target_ip, net_ip) {
        (IpAddr::V4(t), IpAddr::V4(n)) if prefix <= 32 => {
            let mask = if prefix == 0 {
                0u32
            } else {
                !0u32 << (32 - prefix)
            };
            (u32::from(t) & mask) == (u32::from(n) & mask)
        }
        (IpAddr::V6(t), IpAddr::V6(n)) if prefix <= 128 => {
            let mask = if prefix == 0 {
                0u128
            } else {
                !0u128 << (128 - prefix)
            };
            (u128::from(t) & mask) == (u128::from(n) & mask)
        }
        _ => false,
    }
}

/// Normalized proxy bypass list shared across TCP/TLS, WebSocket, and auxiliary HTTP requests
/// (`NET-01`, `NET-04`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProxyBypassPolicy {
    patterns: Vec<String>,
}

impl ProxyBypassPolicy {
    pub fn from_raw<I, S>(entries: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut patterns = Vec::new();
        for entry in entries {
            if let Some(norm) = normalize_bypass_pattern(entry.as_ref()) {
                if !patterns.contains(&norm) {
                    patterns.push(norm);
                }
            }
        }
        Self { patterns }
    }

    pub fn patterns(&self) -> &[String] {
        &self.patterns
    }

    pub fn is_empty(&self) -> bool {
        self.patterns.is_empty()
    }

    pub fn bypasses_all(&self) -> bool {
        self.patterns.iter().any(|p| p == "*")
    }

    /// Check whether `target_host` (domain, IPv4, IPv6, optionally bracketed with `:port`)
    /// should bypass the proxy.
    pub fn should_bypass(&self, target_host: &str) -> bool {
        let target = strip_host_port(target_host)
            .trim_end_matches('.')
            .to_ascii_lowercase();
        if target.is_empty() {
            return false;
        }
        let target_ip = target.parse::<IpAddr>().ok();

        for pattern in &self.patterns {
            if pattern == "*" {
                return true;
            }
            if target == *pattern {
                return true;
            }
            if let Some(ip) = target_ip {
                if let Ok(pat_ip) = pattern.parse::<IpAddr>() {
                    if ip == pat_ip {
                        return true;
                    }
                }
                if matches_cidr(ip, pattern) {
                    return true;
                }
            }
            if target.ends_with(&format!(".{pattern}")) {
                return true;
            }
        }
        false
    }

    /// Format normalized entries as a comma-separated `NO_PROXY` list for auxiliary HTTP clients.
    pub fn no_proxy_csv(&self) -> Option<String> {
        (!self.patterns.is_empty()).then(|| self.patterns.join(","))
    }
}

/// Explicit routing mode keeping `ProxyConfig` backwards-compatible (`NET-02`, `SEC-02`).
#[derive(Clone, Default, PartialEq, Eq)]
pub enum ProxyMode {
    #[default]
    Direct,
    Proxy(ProxyConfig),
    /// Fail-closed mode engaged when proxy configuration is invalid; blocks all outbound TCP
    /// connections instead of silently falling back to a direct IP (`SEC-02`).
    Blackhole {
        reason: String,
    },
}

impl fmt::Debug for ProxyMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Direct => f.write_str("Direct"),
            Self::Proxy(cfg) => f.debug_tuple("Proxy").field(cfg).finish(),
            Self::Blackhole { reason } => {
                f.debug_struct("Blackhole").field("reason", reason).finish()
            }
        }
    }
}

/// Outcome of evaluating a [`ProxyRoutePolicy`] for a given target host or URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RouteDecision<'a> {
    Direct,
    ViaProxy(&'a ProxyConfig),
    /// Outbound connection blocked by fail-closed blackhole policy (`SEC-02`).
    Blocked(&'a str),
}

/// Shared routing policy applied consistently to TCP/TLS, WebSocket, and auxiliary HTTP requests.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProxyRoutePolicy {
    pub mode: ProxyMode,
    pub bypass: ProxyBypassPolicy,
}

impl ProxyRoutePolicy {
    pub fn direct() -> Self {
        Self {
            mode: ProxyMode::Direct,
            bypass: ProxyBypassPolicy::default(),
        }
    }

    pub fn via_proxy(proxy: ProxyConfig, bypass: ProxyBypassPolicy) -> Self {
        Self {
            mode: ProxyMode::Proxy(proxy),
            bypass,
        }
    }

    /// Fail-closed blackhole policy: rejects every outbound connection (`SEC-02`).
    pub fn blackhole(reason: impl Into<String>) -> Self {
        Self {
            mode: ProxyMode::Blackhole {
                reason: reason.into(),
            },
            bypass: ProxyBypassPolicy::default(),
        }
    }

    /// Parse a proxy URL into a policy, entering [`ProxyMode::Blackhole`] if invalid so no
    /// connection silently falls back to direct IP (`SEC-02`).
    pub fn from_proxy_url_fail_closed(raw: &str, bypass: ProxyBypassPolicy) -> Self {
        match ProxyConfig::from_url(raw) {
            Ok(cfg) => Self::via_proxy(cfg, bypass),
            Err(err) => Self::blackhole(format!("invalid proxy configuration: {err}")),
        }
    }

    pub fn resolve(&self, target_host_or_hostport: &str) -> RouteDecision<'_> {
        match &self.mode {
            ProxyMode::Direct => RouteDecision::Direct,
            ProxyMode::Blackhole { reason } => RouteDecision::Blocked(reason.as_str()),
            ProxyMode::Proxy(cfg) => {
                if self.bypass.should_bypass(target_host_or_hostport) {
                    RouteDecision::Direct
                } else {
                    RouteDecision::ViaProxy(cfg)
                }
            }
        }
    }

    /// Resolve routing for an `http://`, `https://`, `ws://`, or `wss://` URL using the same
    /// proxy and bypass rules as TCP/TLS (`NET-04`).
    pub fn resolve_url(&self, raw_url: &str) -> Result<RouteDecision<'_>, TransportError> {
        let host = extract_url_host(raw_url)?;
        Ok(self.resolve(host))
    }
}

/// Extract the host portion (without scheme, path, query, fragment, userinfo, or port)
/// from an `http(s)://` or `ws(s)://` URL.
pub(crate) fn extract_url_host(raw_url: &str) -> Result<&str, TransportError> {
    let trimmed = raw_url.trim();
    let rest = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .or_else(|| trimmed.strip_prefix("wss://"))
        .or_else(|| trimmed.strip_prefix("ws://"))
        .ok_or_else(|| {
            TransportError::Proxy(
                "unsupported URL scheme (expected http://, https://, ws://, or wss://)".to_owned(),
            )
        })?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let hostport = authority.rsplit_once('@').map_or(authority, |(_, hp)| hp);
    let host = strip_host_port(hostport);
    if host.is_empty() {
        return Err(TransportError::Proxy("URL host is empty".to_owned()));
    }
    Ok(host)
}

/// Establish a TCP stream to `endpoint` honoring explicit `Direct` mode and `bypass_hosts`.
pub async fn connect_tcp_with_policy(
    endpoint: &Endpoint,
    policy: &ProxyRoutePolicy,
) -> Result<TcpStream, TransportError> {
    match policy.resolve(&endpoint.host) {
        RouteDecision::Direct => {
            let addr = if endpoint.host.contains(':') && !endpoint.host.starts_with('[') {
                format!("[{}]:{}", endpoint.host, endpoint.port)
            } else {
                format!("{}:{}", endpoint.host, endpoint.port)
            };
            let stream = tokio::time::timeout(endpoint.connect_timeout, TcpStream::connect(addr))
                .await
                .map_err(|_| TransportError::Timeout(endpoint.connect_timeout))??;
            stream.set_nodelay(true)?;
            Ok(stream)
        }
        RouteDecision::ViaProxy(cfg) => connect_tcp_through_proxy(endpoint, cfg).await,
        RouteDecision::Blocked(reason) => Err(TransportError::Proxy(format!(
            "connection blocked by fail-closed blackhole policy: {reason}"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    #[test]
    fn proxy_url_parsing_and_debug_redaction() {
        let p = ProxyConfig::from_url("socks5://alice:secret123@127.0.0.1:1080").unwrap();
        assert_eq!(
            p,
            ProxyConfig::Socks5 {
                addr: "127.0.0.1:1080".into(),
                username: Some("alice".into()),
                password: Some("secret123".into()),
            }
        );
        let dbg = format!("{p:?}");
        assert!(!dbg.contains("alice"));
        assert!(!dbg.contains("secret123"));
        assert!(dbg.contains("[REDACTED]"));

        let h = ProxyConfig::from_url("http://proxy.local").unwrap();
        assert_eq!(
            h,
            ProxyConfig::HttpConnect {
                addr: "proxy.local:8080".into(),
                username: None,
                password: None,
            }
        );
    }

    #[tokio::test]
    async fn invalid_proxy_url_enters_fail_closed_blackhole_without_direct_connect() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let policy = ProxyRoutePolicy::from_proxy_url_fail_closed(
            "ftp://invalid-proxy.example:21",
            ProxyBypassPolicy::from_raw(["127.0.0.1", "*"]),
        );
        assert!(matches!(policy.mode, ProxyMode::Blackhole { .. }));
        assert!(matches!(
            policy.resolve("127.0.0.1"),
            RouteDecision::Blocked(_)
        ));
        let endpoint = Endpoint {
            host: "127.0.0.1".to_owned(),
            port: addr.port(),
            connect_timeout: std::time::Duration::from_millis(200),
        };
        let err = connect_tcp_with_policy(&endpoint, &policy).await;
        assert!(err.is_err());

        // Listener must never receive a direct connection attempt.
        let accept_res =
            tokio::time::timeout(std::time::Duration::from_millis(80), listener.accept()).await;
        assert!(
            accept_res.is_err(),
            "blackhole must not fall back to direct TCP"
        );

        // Explicit Direct mode remains available.
        let direct = ProxyRoutePolicy::direct();
        assert_eq!(direct.resolve("127.0.0.1"), RouteDecision::Direct);
        let stream = connect_tcp_with_policy(&endpoint, &direct).await;
        assert!(stream.is_ok());
    }

    #[tokio::test]
    async fn socks5_handshake_with_auth_succeeds_over_local_tcp_mock() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut greet = [0u8; 4];
            sock.read_exact(&mut greet).await.unwrap();
            assert_eq!(greet, [0x05, 0x02, 0x00, 0x02]);
            sock.write_all(&[0x05, 0x02]).await.unwrap();

            // Username/password subnegotiation
            let mut hdr = [0u8; 2];
            sock.read_exact(&mut hdr).await.unwrap();
            assert_eq!(hdr[0], 0x01);
            let mut ubuf = vec![0u8; hdr[1] as usize];
            sock.read_exact(&mut ubuf).await.unwrap();
            assert_eq!(ubuf, b"user1");
            let mut plen = [0u8; 1];
            sock.read_exact(&mut plen).await.unwrap();
            let mut pbuf = vec![0u8; plen[0] as usize];
            sock.read_exact(&mut pbuf).await.unwrap();
            assert_eq!(pbuf, b"pass1");
            sock.write_all(&[0x01, 0x00]).await.unwrap();

            // CONNECT request
            let mut chdr = [0u8; 4];
            sock.read_exact(&mut chdr).await.unwrap();
            assert_eq!(chdr[0..3], [0x05, 0x01, 0x00]);
            assert_eq!(chdr[3], 0x03);
            let mut dlen = [0u8; 1];
            sock.read_exact(&mut dlen).await.unwrap();
            let mut domain = vec![0u8; dlen[0] as usize + 2];
            sock.read_exact(&mut domain).await.unwrap();
            assert_eq!(&domain[..dlen[0] as usize], b"api2.oneme.ru");
            assert_eq!(
                u16::from_be_bytes([domain[dlen[0] as usize], domain[dlen[0] as usize + 1]]),
                443
            );

            sock.write_all(&[0x05, 0x00, 0x00, 0x01, 127, 0, 0, 1, 0, 0])
                .await
                .unwrap();

            // Echo one byte through tunnel
            let mut ping = [0u8; 4];
            sock.read_exact(&mut ping).await.unwrap();
            assert_eq!(&ping, b"PING");
            sock.write_all(b"PONG").await.unwrap();
        });

        let endpoint = Endpoint::default();
        let proxy = ProxyConfig::Socks5 {
            addr: addr.to_string(),
            username: Some("user1".into()),
            password: Some("pass1".into()),
        };
        let mut stream = connect_tcp_through_proxy(&endpoint, &proxy).await.unwrap();
        stream.write_all(b"PING").await.unwrap();
        let mut resp = [0u8; 4];
        stream.read_exact(&mut resp).await.unwrap();
        assert_eq!(&resp, b"PONG");
        server.await.unwrap();
    }

    #[tokio::test]
    async fn http_connect_handshake_succeeds_over_local_tcp_mock() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = Vec::new();
            let mut b = [0u8; 1];
            loop {
                sock.read_exact(&mut b).await.unwrap();
                buf.push(b[0]);
                if buf.ends_with(b"\r\n\r\n") {
                    break;
                }
            }
            let req = String::from_utf8(buf).unwrap();
            assert!(req.starts_with("CONNECT api2.oneme.ru:443 HTTP/1.1\r\n"));
            assert!(req.contains("Proxy-Authorization: Basic dTE6cDE=\r\n"));
            sock.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
                .await
                .unwrap();

            let mut msg = [0u8; 3];
            sock.read_exact(&mut msg).await.unwrap();
            assert_eq!(&msg, b"TLS");
            sock.write_all(b"ACK").await.unwrap();
        });

        let endpoint = Endpoint::default();
        let proxy = ProxyConfig::HttpConnect {
            addr: addr.to_string(),
            username: Some("u1".into()),
            password: Some("p1".into()),
        };
        let mut stream = connect_tcp_through_proxy(&endpoint, &proxy).await.unwrap();
        stream.write_all(b"TLS").await.unwrap();
        let mut resp = [0u8; 3];
        stream.read_exact(&mut resp).await.unwrap();
        assert_eq!(&resp, b"ACK");
        server.await.unwrap();
    }

    #[derive(Default)]
    struct CapturingVisitor {
        out: String,
    }

    impl tracing::field::Visit for CapturingVisitor {
        fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn fmt::Debug) {
            use fmt::Write as _;
            let _ = write!(&mut self.out, "{}={value:?} ", field.name());
        }

        fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
            use fmt::Write as _;
            let _ = write!(&mut self.out, "{}={value} ", field.name());
        }
    }

    struct CapturingSubscriber {
        events: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    }

    impl tracing::Subscriber for CapturingSubscriber {
        fn enabled(&self, _metadata: &tracing::Metadata<'_>) -> bool {
            true
        }

        fn new_span(&self, _span: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }

        fn record(&self, _span: &tracing::span::Id, _values: &tracing::span::Record<'_>) {}

        fn record_follows_from(&self, _span: &tracing::span::Id, _follows: &tracing::span::Id) {}

        fn event(&self, event: &tracing::Event<'_>) {
            let mut visitor = CapturingVisitor::default();
            event.record(&mut visitor);
            self.events.lock().unwrap().push(visitor.out);
        }

        fn enter(&self, _span: &tracing::span::Id) {}
        fn exit(&self, _span: &tracing::span::Id) {}
    }

    #[tokio::test]
    async fn p04_proxy_errors_debug_and_tracing_never_leak_credentials() {
        const CANARY_USER: &str = "canary_proxy_user_9f2a";
        const CANARY_PASS: &str = "canary_proxy_pass_7b4c";

        for raw in [
            format!("ftp://{CANARY_USER}:{CANARY_PASS}@127.0.0.1:1080"),
            format!("socks5://{CANARY_USER}:{CANARY_PASS}@"),
            format!("http://{CANARY_USER}:{CANARY_PASS}@[::1"),
        ] {
            let err = ProxyConfig::from_url(&raw).unwrap_err();
            let disp = format!("{err}");
            let dbg = format!("{err:?}");
            assert!(!disp.contains(CANARY_USER), "Display leaked user: {disp}");
            assert!(!disp.contains(CANARY_PASS), "Display leaked pass: {disp}");
            assert!(!dbg.contains(CANARY_USER), "Debug leaked user: {dbg}");
            assert!(!dbg.contains(CANARY_PASS), "Debug leaked pass: {dbg}");
        }

        let socks = ProxyConfig::Socks5 {
            addr: "127.0.0.1:1080".into(),
            username: Some(CANARY_USER.into()),
            password: Some(CANARY_PASS.into()),
        };
        let http = ProxyConfig::HttpConnect {
            addr: "127.0.0.1:8080".into(),
            username: Some(CANARY_USER.into()),
            password: Some(CANARY_PASS.into()),
        };
        for cfg in [&socks, &http] {
            let dbg = format!("{cfg:?}");
            assert!(
                !dbg.contains(CANARY_USER),
                "ProxyConfig Debug leaked user: {dbg}"
            );
            assert!(
                !dbg.contains(CANARY_PASS),
                "ProxyConfig Debug leaked pass: {dbg}"
            );
            assert!(dbg.contains("[REDACTED]"));
        }

        // Capture tracing events across both SOCKS5 and HTTP CONNECT auth rejection paths.
        let socks_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let socks_addr = socks_listener.local_addr().unwrap();
        let socks_server = tokio::spawn(async move {
            let (mut sock, _) = socks_listener.accept().await.unwrap();
            let mut greet = [0u8; 4];
            sock.read_exact(&mut greet).await.unwrap();
            sock.write_all(&[0x05, 0x02]).await.unwrap();
            let mut hdr = [0u8; 2];
            sock.read_exact(&mut hdr).await.unwrap();
            let mut rest = vec![0u8; hdr[1] as usize];
            sock.read_exact(&mut rest).await.unwrap();
            let mut plen = [0u8; 1];
            sock.read_exact(&mut plen).await.unwrap();
            let mut pbuf = vec![0u8; plen[0] as usize];
            sock.read_exact(&mut pbuf).await.unwrap();
            sock.write_all(&[0x01, 0x01]).await.unwrap(); // auth rejected
        });

        let http_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let http_addr = http_listener.local_addr().unwrap();
        let http_server = tokio::spawn(async move {
            let (mut sock, _) = http_listener.accept().await.unwrap();
            let mut buf = Vec::new();
            let mut b = [0u8; 1];
            loop {
                sock.read_exact(&mut b).await.unwrap();
                buf.push(b[0]);
                if buf.ends_with(b"\r\n\r\n") {
                    break;
                }
            }
            let reply =
                format!("HTTP/1.1 407 Proxy Auth Failed {CANARY_USER}:{CANARY_PASS}\r\n\r\n");
            sock.write_all(reply.as_bytes()).await.unwrap();
        });

        let events = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let subscriber = CapturingSubscriber {
            events: std::sync::Arc::clone(&events),
        };
        let _guard = tracing::subscriber::set_default(subscriber);
        tracing::debug!("control_event_marker");

        let endpoint = Endpoint::default();
        let s_err = connect_tcp_through_proxy(
            &endpoint,
            &ProxyConfig::Socks5 {
                addr: socks_addr.to_string(),
                username: Some(CANARY_USER.into()),
                password: Some(CANARY_PASS.into()),
            },
        )
        .await
        .unwrap_err();
        let h_err = connect_tcp_through_proxy(
            &endpoint,
            &ProxyConfig::HttpConnect {
                addr: http_addr.to_string(),
                username: Some(CANARY_USER.into()),
                password: Some(CANARY_PASS.into()),
            },
        )
        .await
        .unwrap_err();

        socks_server.await.unwrap();
        http_server.await.unwrap();

        for err in [s_err, h_err] {
            let disp = format!("{err}");
            let dbg = format!("{err:?}");
            assert!(
                !disp.contains(CANARY_USER),
                "err Display leaked user: {disp}"
            );
            assert!(
                !disp.contains(CANARY_PASS),
                "err Display leaked pass: {disp}"
            );
            assert!(!dbg.contains(CANARY_USER), "err Debug leaked user: {dbg}");
            assert!(!dbg.contains(CANARY_PASS), "err Debug leaked pass: {dbg}");
        }

        let captured = events.lock().unwrap().clone();
        assert!(
            captured.iter().any(|e| e.contains("control_event_marker")),
            "control tracing event was not captured"
        );
        assert!(
            captured.iter().any(|e| e.contains("connecting via proxy")),
            "expected proxy debug event was not captured"
        );
        for ev in &captured {
            assert!(!ev.contains(CANARY_USER), "tracing leaked user: {ev}");
            assert!(!ev.contains(CANARY_PASS), "tracing leaked pass: {ev}");
        }
    }

    #[test]
    fn rel_330_bypass_normalization_matching_direct_and_redaction() {
        // Malformed/empty rules are ignored cleanly.
        let bypass = ProxyBypassPolicy::from_raw([
            "",
            "   ",
            "a.example,b.example",
            "*.",
            ".",
            "*.oneme.ru",
            ".internal.local:8443",
            "api.exact.test:443",
            "[::1]:8080",
            "10.0.0.0/8",
            "2001:db8::/32",
            "192.0.2.99/99", // invalid CIDR prefix -> ignored
        ]);
        assert_eq!(
            bypass.patterns(),
            &[
                "oneme.ru",
                "internal.local",
                "api.exact.test",
                "::1",
                "10.0.0.0/8",
                "2001:db8::/32",
            ]
        );

        // Exact & wildcard matches.
        assert!(bypass.should_bypass("oneme.ru"));
        assert!(bypass.should_bypass("api.oneme.ru:443"));
        assert!(bypass.should_bypass("sub.api.ONEME.RU"));
        // Wildcard false-positive protection.
        assert!(!bypass.should_bypass("notoneme.ru"));
        assert!(!bypass.should_bypass("evil-oneme.ru"));
        assert!(!bypass.should_bypass(""));

        // Leading-dot, IPv6/port, and CIDR rules.
        assert!(bypass.should_bypass("svc.internal.local"));
        assert!(bypass.should_bypass("api.exact.test"));
        assert!(bypass.should_bypass("[::1]:443"));
        assert!(bypass.should_bypass("::1"));
        assert!(bypass.should_bypass("10.42.0.7:443"));
        assert!(!bypass.should_bypass("11.0.0.1"));
        assert!(bypass.should_bypass("2001:db8::1"));
        assert!(!bypass.should_bypass("2001:db9::1"));

        // Bypass-all wildcard.
        let all = ProxyBypassPolicy::from_raw(["*"]);
        assert!(all.bypasses_all());
        assert!(all.should_bypass("anything.example.org"));

        // Empty bypass list never bypasses.
        let empty = ProxyBypassPolicy::default();
        assert!(empty.is_empty());
        assert!(!empty.should_bypass("api.oneme.ru"));
        assert_eq!(empty.no_proxy_csv(), None);

        // Explicit Direct mode always routes directly regardless of bypass rules.
        let direct = ProxyRoutePolicy::direct();
        assert_eq!(
            direct.resolve("external.example.org"),
            RouteDecision::Direct
        );
        assert_eq!(
            direct.resolve_url("wss://api.oneme.ru/websocket").unwrap(),
            RouteDecision::Direct
        );

        // Shared policy across TCP, WS, and auxiliary HTTP URLs (`NET-04`).
        let proxy = ProxyConfig::Socks5 {
            addr: "127.0.0.1:1080".into(),
            username: Some("canary_u_330".into()),
            password: Some("canary_p_330".into()),
        };
        let policy = ProxyRoutePolicy::via_proxy(proxy.clone(), bypass);
        assert_eq!(policy.resolve("api.oneme.ru"), RouteDecision::Direct);
        assert_eq!(
            policy.resolve_url("wss://api.oneme.ru/websocket").unwrap(),
            RouteDecision::Direct
        );
        assert_eq!(
            policy.resolve_url("https://api.oneme.ru/upload").unwrap(),
            RouteDecision::Direct
        );
        assert_eq!(
            policy.resolve_url("wss://ws.external.test/socket").unwrap(),
            RouteDecision::ViaProxy(&proxy)
        );
        assert_eq!(
            policy
                .resolve_url("https://cdn.external.test/file")
                .unwrap(),
            RouteDecision::ViaProxy(&proxy)
        );
        assert!(policy.resolve_url("ftp://example.org").is_err());

        // Debug redaction is preserved on ProxyMode and ProxyRoutePolicy (`NET-02`).
        let dbg = format!("{policy:?}");
        assert!(!dbg.contains("canary_u_330"));
        assert!(!dbg.contains("canary_p_330"));
        assert!(dbg.contains("[REDACTED]"));
    }
}
