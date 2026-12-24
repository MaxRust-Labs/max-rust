//! SSRF-safe IP and DNS resolution guards (`SEC-06`).
//!
//! Blocks loopback, private, link-local, CGNAT, multicast, unspecified, documentation,
//! and reserved IPv4/IPv6 ranges (including IPv4-mapped IPv6 addresses) on every DNS hop
//! and redirect unless explicitly matched by an opt-in CIDR allowlist.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs};

use crate::proxy::extract_url_host;
use crate::tls::TransportError;

/// Opt-in CIDR allowlist entry for [`SsrfSafeResolver`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CidrAllowRule {
    network: IpAddr,
    prefix_len: u8,
}

impl CidrAllowRule {
    /// Parse a CIDR string such as `"10.0.0.0/8"` or `"127.0.0.1/32"` or `"::1/128"`.
    pub fn parse(cidr: &str) -> Option<Self> {
        let (addr_s, prefix_s) = cidr.trim().split_once('/')?;
        let network: IpAddr = addr_s.trim().parse().ok()?;
        let prefix_len: u8 = prefix_s.trim().parse().ok()?;
        let max_len = match network {
            IpAddr::V4(_) => 32,
            IpAddr::V6(_) => 128,
        };
        if prefix_len > max_len {
            return None;
        }
        Some(Self {
            network,
            prefix_len,
        })
    }

    pub fn matches(&self, ip: IpAddr) -> bool {
        match (ip, self.network) {
            (IpAddr::V4(t), IpAddr::V4(n)) => {
                let mask = if self.prefix_len == 0 {
                    0u32
                } else {
                    !0u32 << (32 - self.prefix_len)
                };
                (u32::from(t) & mask) == (u32::from(n) & mask)
            }
            (IpAddr::V6(t), IpAddr::V6(n)) => {
                let mask = if self.prefix_len == 0 {
                    0u128
                } else {
                    !0u128 << (128 - self.prefix_len)
                };
                (u128::from(t) & mask) == (u128::from(n) & mask)
            }
            _ => false,
        }
    }
}

/// Returns `true` if `ip` belongs to a non-public/unsafe range (private, loopback,
/// link-local, CGNAT, unspecified, multicast, documentation, or reserved).
pub fn is_non_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_non_public_ipv4(v4),
        IpAddr::V6(v6) => is_non_public_ipv6(v6),
    }
}

fn is_non_public_ipv4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    ip.is_unspecified() // 0.0.0.0
        || o[0] == 0 // 0.0.0.0/8 ("this network")
        || ip.is_loopback() // 127.0.0.0/8
        || ip.is_private() // 10/8, 172.16/12, 192.168/16
        || ip.is_link_local() // 169.254.0.0/16
        || ip.is_multicast() // 224.0.0.0/4
        || ip.is_broadcast() // 255.255.255.255
        || (o[0] == 100 && (64..=127).contains(&o[1])) // CGNAT 100.64.0.0/10
        || (o[0] == 192 && o[1] == 0 && o[2] == 0) // IETF protocol 192.0.0.0/24
        || (o[0] == 192 && o[1] == 0 && o[2] == 2) // TEST-NET-1
        || (o[0] == 198 && (o[1] == 18 || o[1] == 19)) // Benchmarking 198.18.0.0/15
        || (o[0] == 198 && o[1] == 51 && o[2] == 100) // TEST-NET-2
        || (o[0] == 203 && o[1] == 0 && o[2] == 113) // TEST-NET-3
        || o[0] >= 240 // Reserved 240.0.0.0/4
}

fn is_non_public_ipv6(ip: Ipv6Addr) -> bool {
    if let Some(mapped) = ip.to_ipv4_mapped() {
        return is_non_public_ipv4(mapped);
    }
    let segs = ip.segments();
    ip.is_unspecified() // ::
        || ip.is_loopback() // ::1
        || ip.is_multicast() // ff00::/8
        || (segs[0] & 0xfe00) == 0xfc00 // Unique local fc00::/7
        || (segs[0] & 0xffc0) == 0xfe80 // Link-local fe80::/10
        || (segs[0] == 0x2001 && segs[1] == 0x0db8) // Documentation 2001:db8::/32
        || (segs[0] == 0x2001 && segs[1] == 0x0000) // Teredo
        || segs[0] == 0x0100 // Discard prefix 0100::/64
}

/// DNS and IP validator blocking SSRF targets on every hop and redirect (`SEC-06`).
#[derive(Debug, Clone, Default)]
pub struct SsrfSafeResolver {
    allowlist: Vec<CidrAllowRule>,
}

impl SsrfSafeResolver {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_allowlist(allowlist: Vec<CidrAllowRule>) -> Self {
        Self { allowlist }
    }

    pub fn allow_cidr(mut self, cidr: &str) -> Result<Self, TransportError> {
        let rule = CidrAllowRule::parse(cidr)
            .ok_or_else(|| TransportError::Proxy(format!("invalid CIDR allowlist rule: {cidr}")))?;
        self.allowlist.push(rule);
        Ok(self)
    }

    /// Returns `true` when `ip` is permitted by this resolver.
    pub fn is_ip_allowed(&self, ip: IpAddr) -> bool {
        if !is_non_public_ip(ip) {
            return true;
        }
        self.allowlist.iter().any(|rule| rule.matches(ip))
    }

    /// Validate every address returned by a DNS lookup hop. If any IP is blocked, fails closed.
    pub fn validate_addrs(&self, addrs: &[SocketAddr]) -> Result<Vec<SocketAddr>, TransportError> {
        if addrs.is_empty() {
            return Err(TransportError::Proxy(
                "DNS returned no addresses".to_owned(),
            ));
        }
        for addr in addrs {
            if !self.is_ip_allowed(addr.ip()) {
                return Err(TransportError::Proxy(format!(
                    "SSRF guard blocked non-public address {}",
                    addr.ip()
                )));
            }
        }
        Ok(addrs.to_vec())
    }

    /// Validate a redirect/request URL using a caller-supplied DNS lookup callback so every hop
    /// can be verified independently (defending against DNS rebinding).
    pub fn validate_url_hop<F>(
        &self,
        url: &str,
        lookup: F,
    ) -> Result<Vec<SocketAddr>, TransportError>
    where
        F: FnOnce(&str) -> Result<Vec<SocketAddr>, TransportError>,
    {
        let host = extract_url_host(url)?;
        if let Ok(ip) = host.parse::<IpAddr>() {
            return self.validate_addrs(&[SocketAddr::new(ip, 0)]);
        }
        let addrs = lookup(host)?;
        self.validate_addrs(&addrs)
    }

    /// Resolve `host:port` using the system resolver and validate every returned address.
    pub fn resolve_host(&self, host: &str, port: u16) -> Result<Vec<SocketAddr>, TransportError> {
        if let Ok(ip) = host.parse::<IpAddr>() {
            return self.validate_addrs(&[SocketAddr::new(ip, port)]);
        }
        let addrs: Vec<SocketAddr> = (host, port)
            .to_socket_addrs()
            .map_err(|e| TransportError::Proxy(format!("DNS resolution failed: {e}")))?
            .collect();
        self.validate_addrs(&addrs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn blocks_private_loopback_link_local_cgnat_reserved_and_v4_mapped() {
        let resolver = SsrfSafeResolver::new();
        for blocked in [
            "0.0.0.0",
            "10.0.0.1",
            "100.64.0.1",
            "100.127.255.254",
            "127.0.0.1",
            "169.254.169.254",
            "172.16.0.1",
            "192.168.1.1",
            "198.18.0.1",
            "203.0.113.5",
            "224.0.0.1",
            "240.0.0.1",
            "255.255.255.255",
            "::",
            "::1",
            "::ffff:127.0.0.1",
            "::ffff:10.0.0.5",
            "fc00::1",
            "fd12:3456::1",
            "fe80::1",
            "ff02::1",
            "2001:db8::1",
        ] {
            let ip: IpAddr = blocked.parse().unwrap();
            assert!(
                !resolver.is_ip_allowed(ip),
                "expected {blocked} to be blocked"
            );
        }

        for public in [
            "1.1.1.1",
            "8.8.8.8",
            "93.184.216.34",
            "2606:4700:4700::1111",
        ] {
            let ip: IpAddr = public.parse().unwrap();
            assert!(
                resolver.is_ip_allowed(ip),
                "expected {public} to be allowed"
            );
        }
    }

    #[test]
    fn blocks_dns_rebinding_across_hops_and_supports_opt_in_allowlist() {
        let resolver = SsrfSafeResolver::new();
        let hop = Cell::new(0);
        let lookup = |_host: &str| {
            let n = hop.get();
            hop.set(n + 1);
            if n == 0 {
                Ok(vec!["93.184.216.34:443".parse().unwrap()])
            } else {
                Ok(vec!["127.0.0.1:443".parse().unwrap()])
            }
        };

        assert!(resolver
            .validate_url_hop("https://rebind.example/a", lookup)
            .is_ok());
        assert!(resolver
            .validate_url_hop("https://rebind.example/b", lookup)
            .is_err());

        let allowed = SsrfSafeResolver::new().allow_cidr("127.0.0.1/32").unwrap();
        assert!(allowed.is_ip_allowed("127.0.0.1".parse().unwrap()));
        assert!(!allowed.is_ip_allowed("10.0.0.1".parse().unwrap()));
    }
}
