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

impl LocalAddress {
    /// Name-based hint only. In particular a generic bridge can be a real LAN.
    pub fn is_lan_interface(&self) -> bool {
        interface_kind(&self.interface) == InterfaceKind::Other
    }
}

/// The IPv4 address other machines on the LAN are most likely to reach.
pub fn detect_lan_ipv4() -> Option<Ipv4Addr> {
    addresses().ok()?.into_iter().find_map(|a| match a.ip {
        IpAddr::V4(ip) if a.is_lan_interface() => Some(ip),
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

/// Some proxies use the RFC 2544 benchmarking range for a local tunnel.
fn is_benchmark_address(ip: IpAddr) -> bool {
    matches!(ip, IpAddr::V4(ip) if ip.octets()[0] == 198 && ip.octets()[1] & 0xfe == 18)
}

#[derive(PartialEq, Eq)]
enum InterfaceKind {
    Other,
    Tunnel,
    GuestNetwork,
}

// Names are hints. In particular, a generic bridge can be the host's LAN.
fn interface_kind(interface: &str) -> InterfaceKind {
    let name = interface.to_ascii_lowercase();
    let starts = |prefixes: &[&str]| prefixes.iter().any(|prefix| name.starts_with(prefix));
    let contains = |parts: &[&str]| parts.iter().any(|part| name.contains(part));
    if starts(&[
        "utun",
        "tun",
        "tap",
        "wg",
        "ppp",
        "ipsec",
        "tailscale",
        "zt",
    ]) || name == "meta"
        || contains(&["clash", "mihomo", "wintun", "sing-box", "singbox"])
    {
        InterfaceKind::Tunnel
    } else if starts(&["docker", "virbr", "vmnet", "vboxnet"])
        || name == "bridge100"
        || name
            .strip_prefix("br-")
            .is_some_and(|id| id.len() == 12 && id.bytes().all(|b| b.is_ascii_hexdigit()))
        || (name.starts_with("veth") && !name.starts_with("vethernet"))
        || contains(&[
            "vethernet (wsl",
            "vethernet (default switch",
            "vmware network adapter",
            "virtualbox host-only",
        ])
    {
        InterfaceKind::GuestNetwork
    } else {
        InterfaceKind::Other
    }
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
    addresses.retain(|a| {
        usable(a.ip)
            && !(is_benchmark_address(a.ip)
                && interface_kind(&a.interface) == InterfaceKind::Tunnel)
    });
    // If only virtual adapters remain, prefer the route over guessing which one is shared.
    addresses.sort_by_cached_key(|a| {
        (
            interface_kind(&a.interface) != InterfaceKind::Other,
            Some(a.ip) != preferred.map(IpAddr::V4),
            a.ip.is_ipv6(),
            a.ip,
            a.interface.clone(),
        )
    });
    // A tunnel and another interface can share an IP but sort into separate groups.
    let mut seen = std::collections::HashSet::new();
    addresses.retain(|a| seen.insert(a.ip));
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
        assert!(!is_benchmark_address("198.20.0.1".parse().expect("IP")));
        assert!(!is_benchmark_address("198.17.255.255".parse().expect("IP")));
        assert_eq!(wildcard(result[0].ip).to_string(), "0.0.0.0");
        assert_eq!(wildcard(result[2].ip).to_string(), "::");
    }

    #[test]
    fn keeps_lab_networks_and_offers_each_ip_only_on_its_best_ranked_interface() {
        let addresses = [
            ("wg0", "10.0.0.2"),
            ("en1", "10.0.0.2"),
            ("en2", "10.0.0.4"),
            ("metal0", "198.19.0.2"),
            ("utun4", "198.18.0.1"),
        ]
        .map(|(name, ip)| LocalAddress {
            interface: name.into(),
            ip: ip.parse().expect("fixture IP"),
        });
        let result = ordered(addresses.into(), None);
        assert_eq!(
            result
                .iter()
                .map(|a| a.interface.as_str())
                .collect::<Vec<_>>(),
            ["en1", "en2", "metal0"]
        );
    }

    #[test]
    fn ranks_the_lan_before_guest_adapters_without_demoting_external_bridges() {
        let addr = |name: &str, ip: &str| LocalAddress {
            interface: name.into(),
            ip: ip.parse().expect("fixture IP"),
        };
        let vpn = || addr("wg0", "100.64.0.9");
        let route = Some("100.64.0.9".parse().expect("fixture route"));
        for guest in [
            "docker0",
            "br-1057abc9023e",
            "veth123",
            "virbr0",
            "VMnet8",
            "vboxnet0",
            "bridge100",
            "vEthernet (WSL)",
            "vEthernet (Default Switch)",
            "VMware Network Adapter VMnet8",
            "VirtualBox Host-Only Ethernet Adapter",
        ] {
            let bridge = || addr(guest, "10.0.0.1");
            for lan in [
                "Wi-Fi",
                "br0",
                "br-lan",
                "vmbr0",
                "bridge0",
                "bridge1",
                "vEthernet (External)",
            ] {
                let result = ordered(vec![vpn(), bridge(), addr(lan, "192.168.0.7")], route);
                assert_eq!(result[0].interface, lan, "{guest}");
            }
            assert_eq!(ordered(vec![bridge(), vpn()], route), [vpn(), bridge()]);
        }
    }
}
