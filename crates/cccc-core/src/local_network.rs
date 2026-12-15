//! Local interface suggestions, not remote reachability checks or discovery traffic.
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, UdpSocket};

/// Whether a URL names a loopback address without resolving DNS.
pub fn is_loopback_url(url: &url::Url) -> bool {
    match url.host() {
        Some(url::Host::Domain(host)) => {
            host.trim_end_matches('.').eq_ignore_ascii_case("localhost")
        }
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => {
            ip.is_loopback() || ip.to_ipv4_mapped().is_some_and(|ip| ip.is_loopback())
        }
        None => false,
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct LocalAddress {
    pub interface: String,
    pub ip: IpAddr,
}

/// The IPv4 address other machines on the LAN are most likely to reach.
pub fn detect_lan_ipv4() -> Option<Ipv4Addr> {
    addresses().ok()?.into_iter().find_map(|a| match a.ip {
        IpAddr::V4(ip) if !is_tunnel(&a.interface) => Some(ip),
        _ => None,
    })
}

/// The source address of the default route. With a proxy's TUN mode on (Clash Verge,
/// Surge, sing-box) this is the tunnel's own address, so it only breaks ties.
fn default_route_ipv4() -> Option<Ipv4Addr> {
    // UDP connect asks the OS to select a route; no datagram is sent.
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((Ipv4Addr::new(8, 8, 8, 8), 80)).ok()?;
    match socket.local_addr().ok()?.ip() {
        IpAddr::V4(ip) if usable(ip.into()) => Some(ip),
        _ => None,
    }
}

/// 198.18.0.0/15 is reserved for benchmarking (RFC 2544); proxy TUN modes take their
/// interface and fake-IP addresses from it, which no other machine can reach.
fn is_proxy_tunnel_address(ip: IpAddr) -> bool {
    matches!(ip, IpAddr::V4(ip) if ip.octets()[0] == 198 && ip.octets()[1] & 0xfe == 18)
}

/// Virtual interfaces (VPNs, proxy TUN modes, PPP links). Their addresses are still
/// offered, as a VPN may be the only shared network, but after physical interfaces.
fn is_tunnel(interface: &str) -> bool {
    let name = interface.to_ascii_lowercase();
    [
        "utun",
        "tun",
        "tap",
        "wg",
        "ppp",
        "ipsec",
        "tailscale",
        "zt",
    ]
    .iter()
    .any(|prefix| name.starts_with(prefix))
        || ["clash", "mihomo", "meta", "wintun", "sing-box", "singbox"]
            .iter()
            .any(|part| name.contains(part))
}

fn usable(ip: IpAddr) -> bool {
    if ip.is_loopback() || ip.is_unspecified() || ip.is_multicast() {
        return false;
    }
    match ip {
        IpAddr::V4(ip) => !ip.is_link_local() && !ip.is_broadcast(),
        // A link-local IPv6 scope ID is local to each machine and cannot be shared.
        IpAddr::V6(ip) => !ip.is_unicast_link_local() && ip.to_ipv4_mapped().is_none(),
    }
}

fn ordered(mut addresses: Vec<LocalAddress>, preferred: Option<Ipv4Addr>) -> Vec<LocalAddress> {
    addresses.retain(|a| usable(a.ip) && !is_proxy_tunnel_address(a.ip));
    addresses.sort_by_key(|a| {
        (
            is_tunnel(&a.interface),
            Some(a.ip) != preferred.map(IpAddr::V4),
            a.ip.is_ipv6(),
            a.ip,
            a.interface.clone(),
        )
    });
    addresses.dedup_by_key(|a| a.ip);
    addresses
}

pub fn addresses() -> std::io::Result<Vec<LocalAddress>> {
    let addresses = if_addrs::get_if_addrs()?
        .into_iter()
        .filter(|a| a.is_oper_up())
        .map(|a| LocalAddress {
            ip: a.ip(),
            interface: a.name,
        })
        .collect();
    Ok(ordered(addresses, default_route_ipv4()))
}

pub fn wildcard(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V4(_) => Ipv4Addr::UNSPECIFIED.into(),
        IpAddr::V6(_) => Ipv6Addr::UNSPECIFIED.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_urls_are_decided_from_the_parsed_host_without_dns() {
        for raw in [
            "http://127.0.0.1:8848",
            "http://127.0.0.2",
            "http://[::1]",
            "http://[::ffff:127.0.0.1]",
            "http://localhost",
            "http://LOCALHOST",
            "http://localhost.",
        ] {
            assert!(
                is_loopback_url(&url::Url::parse(raw).expect("URL")),
                "{raw}"
            );
        }
        for raw in [
            "http://example.com",
            "http://127.0.0.1.nip.io",
            "http://localhost.example.com",
            "http://0.0.0.0",
            "http://[::]",
        ] {
            assert!(
                !is_loopback_url(&url::Url::parse(raw).expect("URL")),
                "{raw}"
            );
        }
    }

    #[test]
    fn local_addresses_keep_vpn_and_ipv6_but_exclude_unshareable_addresses() {
        let ips = [
            "127.0.0.1",
            "::1",
            "0.0.0.0",
            "::",
            "ff02::1",
            "224.0.0.1",
            "169.254.2.1",
            "fe90::1",
            "::ffff:127.0.0.1",
            "255.255.255.255",
            "192.168.1.9",
            "100.64.0.9",
            "fd00::9",
            "192.168.1.9",
        ];
        let result = ordered(
            ips.iter()
                .map(|ip| LocalAddress {
                    interface: "ethernet".into(),
                    ip: ip.parse().expect("fixture IP"),
                })
                .collect(),
            Some("192.168.1.9".parse().expect("preferred IP")),
        );
        assert_eq!(
            result.iter().map(|a| a.ip.to_string()).collect::<Vec<_>>(),
            ["192.168.1.9", "100.64.0.9", "fd00::9"]
        );
        assert!(ordered(Vec::new(), None).is_empty());
        // Clash Verge's TUN takes the default route: its address is never offered, and the
        // physical LAN address leads even though the route prefers a tunnel.
        let tun = ordered(
            [
                ("utun4", "198.18.0.1"),
                ("utun5", "100.64.0.9"),
                ("en7", "172.30.79.9"),
                ("Meta", "198.19.0.1"),
            ]
            .iter()
            .map(|(interface, ip)| LocalAddress {
                interface: (*interface).into(),
                ip: ip.parse().expect("fixture IP"),
            })
            .collect(),
            Some("198.18.0.1".parse().expect("route IP")),
        );
        assert_eq!(
            tun.iter().map(|a| a.ip.to_string()).collect::<Vec<_>>(),
            ["172.30.79.9", "100.64.0.9"]
        );
        assert!(!is_proxy_tunnel_address("198.20.0.1".parse().expect("IP")));
        assert!(!is_proxy_tunnel_address(
            "198.17.255.255".parse().expect("IP")
        ));
        assert_eq!(wildcard(result[0].ip).to_string(), "0.0.0.0");
        assert_eq!(wildcard(result[2].ip).to_string(), "::");
    }
}
