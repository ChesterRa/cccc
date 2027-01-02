//! Addresses to offer for copying or scanning, not a reachability test.
use cccc_core::local_network::{self, LocalAddress};
use serde_json::{Value, json};
use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;
use url::{Host, Url};

type Candidates = Result<Vec<Value>, &'static str>;

pub(super) async fn apply(remote: &mut Value) {
    let (entries, reason) = match candidates(remote).await {
        Ok(entries) => (entries, None),
        Err(reason) => (Vec::new(), Some(reason)),
    };
    let diagnostics = &mut remote["diagnostics"];
    diagnostics["phone_entries"] = Value::Array(entries);
    diagnostics["phone_entry_reason"] = json!(reason);
}

async fn candidates(remote: &Value) -> Candidates {
    let provider = remote["provider"].as_str().unwrap_or("off");
    // Only membership knows whether the account is online.
    if provider == "reach" {
        return Err("use_membership");
    }
    let diagnostics = &remote["diagnostics"];
    if diagnostics["live_runtime_matches_binding"] != true {
        return Err("binding_mismatch");
    }
    if provider == "off" {
        return Err("local_only");
    }
    if remote["status"] != "running" {
        return Err("not_running");
    }
    if let Some(raw) = remote["config"]["web_public_url"]
        .as_str()
        .filter(|s| !s.is_empty())
    {
        let url = public_entry(raw).ok_or("invalid_public_url")?;
        return Ok(vec![json!({"url":url, "interface":null})]);
    }

    let is_tailnet = provider == "tailscale";
    let unavailable = if is_tailnet {
        "tailscale_unconfirmed"
    } else {
        "no_lan_address"
    };
    let bind = diagnostics["live_runtime_host"]
        .as_str()
        .and_then(|host| host.parse::<Ipv4Addr>().ok())
        .ok_or(unavailable)?;
    if bind.is_loopback() {
        return Err("local_only");
    }
    let port = diagnostics["live_runtime_port"]
        .as_u64()
        .and_then(|port| u16::try_from(port).ok())
        .filter(|&port| port != 0)
        .ok_or("not_running")?;

    if diagnostics["running_in_wsl"] == true {
        let mode = probe("wslinfo", &["--networking-mode"]).await;
        require_mirrored(mode.as_deref())?;
    }
    let tailnet = if is_tailnet {
        let ip = probe("tailscale", &["ip", "-4"])
            .await
            .and_then(|ip| ip.parse::<Ipv4Addr>().ok())
            .ok_or(unavailable)?;
        Some(ip)
    } else {
        None
    };
    // addresses() returns only up interfaces and deduplicates by IP.
    let addresses = local_network::addresses().map_err(|_| unavailable)?;
    let entries = private_entries(addresses, bind, port, tailnet);
    if entries.is_empty() {
        Err(unavailable)
    } else {
        Ok(entries)
    }
}

fn private_entries(
    addresses: Vec<LocalAddress>,
    bind: Ipv4Addr,
    port: u16,
    tailnet: Option<Ipv4Addr>,
) -> Vec<Value> {
    let mut entries = Vec::new();
    for address in addresses {
        let IpAddr::V4(ip) = address.ip else { continue };
        if !bind.is_unspecified() && ip != bind {
            continue;
        }
        // Mirrored WSL can put a private /32 on lo. Checking the IP alone misses it.
        if matches!(address.interface.as_str(), "lo" | "lo0") {
            continue;
        }
        if let Some(assigned) = tailnet {
            if ip != assigned {
                continue;
            }
        } else if !ip.is_private() || !address.is_lan_interface() {
            continue;
        }
        entries
            .push(json!({"url":format!("http://{ip}:{port}/ui/"), "interface":address.interface}));
    }
    entries
}

fn require_mirrored(mode: Option<&str>) -> Result<(), &'static str> {
    match mode {
        Some(mode) if mode.eq_ignore_ascii_case("mirrored") => Ok(()),
        Some(mode) if mode.eq_ignore_ascii_case("nat") => Err("wsl_nat"),
        _ => Err("wsl_unknown"),
    }
}

async fn probe(program: &str, args: &[&str]) -> Option<String> {
    let output = cccc_runtime::capture_command(
        cccc_runtime::background_command(program).args(args),
        None,
        Duration::from_secs(2),
        1024,
    )
    .await
    .ok()?;
    if !output.status.success() || output.stdout_truncated {
        return None;
    }
    Some(std::str::from_utf8(&output.stdout).ok()?.trim().to_owned())
}

// Share only the Web entry point. Never encode credentials, a sign-in link
// or an arbitrary path from a manually configured URL in a public QR code.
fn public_entry(raw: &str) -> Option<String> {
    let mut url = Url::parse(raw).ok()?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || !matches!(url.path(), "/" | "/ui" | "/ui/")
        || url.port() == Some(0)
        || local_network::is_loopback_url(&url)
    {
        return None;
    }
    match url.host()? {
        Host::Domain(name)
            if name.contains('*') || name.trim_end_matches('.').ends_with(".localhost") =>
        {
            return None;
        }
        Host::Ipv4(ip) if ip.is_unspecified() => return None,
        Host::Ipv6(ip)
            if ip.is_unspecified() || ip.to_ipv4_mapped() == Some(Ipv4Addr::UNSPECIFIED) =>
        {
            return None;
        }
        _ => {}
    }
    url.set_path("/ui/");
    Some(url.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn addr(name: &str, ip: &str) -> LocalAddress {
        LocalAddress {
            interface: name.to_owned(),
            ip: ip.parse().expect("test IP"),
        }
    }

    #[test]
    fn phone_entries_offer_each_matching_lan_but_not_wsl_loopback_or_tunnels() {
        let addresses = || {
            vec![
                addr("lo", "10.255.255.254"),
                addr("lo0", "10.0.0.4"),
                addr("Wi-Fi", "192.168.1.7"),
                addr("eth0", "10.1.0.4"),
                addr("vEthernet (WSL)", "172.19.0.1"),
                addr("docker0", "172.17.0.1"),
                addr("wg0", "10.88.0.1"),
                addr("eth1", "100.88.0.1"),
                addr("eth2", "203.0.113.4"),
                addr("eth3", "fd00::2"),
            ]
        };
        let all = private_entries(addresses(), Ipv4Addr::UNSPECIFIED, 8042, None);
        assert_eq!(
            all,
            [
                json!({"interface":"Wi-Fi","url":"http://192.168.1.7:8042/ui/"}),
                json!({"interface":"eth0","url":"http://10.1.0.4:8042/ui/"}),
            ]
        );
        let bound = private_entries(
            addresses(),
            "10.1.0.4".parse().expect("bound IP"),
            8042,
            None,
        );
        assert_eq!(bound, all[1..]);
        assert!(
            private_entries(
                addresses(),
                "10.1.0.6".parse().expect("missing IP"),
                8042,
                None
            )
            .is_empty()
        );
    }

    #[test]
    fn phone_entries_require_tailnet_interface_and_listener_to_agree() {
        let addresses = || vec![addr("eth0", "100.80.0.1"), addr("tailscale0", "100.80.0.2")];
        let live = "100.80.0.2".parse().expect("tailnet IP");
        let other = "100.80.0.3".parse().expect("other IP");
        for bind in [Ipv4Addr::UNSPECIFIED, live] {
            assert_eq!(
                private_entries(addresses(), bind, 8848, Some(live)),
                [json!({"url":"http://100.80.0.2:8848/ui/","interface":"tailscale0"})]
            );
            assert!(private_entries(addresses(), bind, 8848, Some(other)).is_empty());
        }
        assert!(private_entries(addresses(), other, 8848, Some(live)).is_empty());
    }

    #[test]
    fn phone_entries_only_trust_mirrored_wsl() {
        assert_eq!(require_mirrored(Some("mirrored")), Ok(()));
        assert_eq!(require_mirrored(Some("NAT")), Err("wsl_nat"));
        for mode in [None, Some(""), Some("virtioproxy")] {
            assert_eq!(require_mirrored(mode), Err("wsl_unknown"));
        }
    }

    #[test]
    fn phone_entries_share_an_address_without_credentials_or_other_routes() {
        for raw in [
            "https://EXAMPLE.com",
            "https://example.com/ui",
            "https://example.com/ui/",
        ] {
            assert_eq!(
                public_entry(raw).as_deref(),
                Some("https://example.com/ui/")
            );
        }
        for raw in [
            "https://name@example.com",
            "https://name:pass@example.com",
            "https://example.com/?token=x",
            "https://example.com/ui/#login=x",
            "https://example.com/token/x",
            "file:///ui/",
            "http://0.0.0.0",
            "http://127.1",
            "http://localhost.",
            "http://test.localhost",
            "http://[::1]",
            "http://[::ffff:127.0.0.1]",
            "http://[::ffff:0.0.0.0]",
            "http://[::]",
            "http://*:8848",
        ] {
            assert!(public_entry(raw).is_none(), "{raw}");
        }
    }

    #[tokio::test]
    async fn phone_entries_never_fall_back_to_the_configured_endpoint() {
        let base = json!({"provider":"manual","status":"running","endpoint":"http://0.0.0.0:8848",
            "diagnostics":{"live_runtime_matches_binding":true,"live_runtime_host":"::","live_runtime_port":8848}});
        for (field, value, reason) in [
            ("/provider", json!("reach"), "use_membership"),
            ("/provider", json!("off"), "local_only"),
            ("/status", json!("stopped"), "not_running"),
            (
                "/diagnostics/live_runtime_matches_binding",
                json!(false),
                "binding_mismatch",
            ),
            (
                "/diagnostics/live_runtime_host",
                json!("::"),
                "no_lan_address",
            ),
            ("/provider", json!("tailscale"), "tailscale_unconfirmed"),
        ] {
            let mut remote = base.clone();
            *remote.pointer_mut(field).expect("field in fixture") = value;
            apply(&mut remote).await;
            assert_eq!(remote["diagnostics"]["phone_entries"], json!([]));
            assert_eq!(remote["diagnostics"]["phone_entry_reason"], reason);
            assert_eq!(remote["endpoint"], base["endpoint"]);
        }
    }
}
