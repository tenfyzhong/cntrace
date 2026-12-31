use super::{Route, Scope, interface_index};
use anyhow::{Context, Result, bail, ensure};
use netdev::Interface;
use serde::Deserialize;
use std::net::IpAddr;
use std::process::Command;

#[derive(Deserialize)]
struct KernelRoute {
    dev: String,
    #[serde(default)]
    prefsrc: Option<IpAddr>,
    #[serde(rename = "type", default)]
    route_type: Option<String>,
}

#[derive(Deserialize)]
struct KernelLink {
    ifindex: u32,
    link_type: String,
    #[serde(default)]
    linkinfo: Option<KernelLinkInfo>,
}

#[derive(Deserialize)]
struct KernelLinkInfo {
    info_kind: String,
}

pub(super) fn supports(interface: &Interface) -> Result<bool> {
    let bytes = read_ip(&["-j", "-d", "link", "show", "dev", &interface.name])?;
    let links: Vec<KernelLink> = serde_json::from_slice(&bytes)?;
    let [link] = links.as_slice() else {
        return Ok(false);
    };
    Ok(link.ifindex == interface.index
        && is_ethernet(
            &link.link_type,
            link.linkinfo.as_ref().map(|kind| kind.info_kind.as_str()),
        ))
}

fn is_ethernet(link_type: &str, kind: Option<&str>) -> bool {
    link_type == "ether" && matches!(kind, None | Some("veth"))
}

pub(super) fn route(destination: IpAddr, scope: Option<Scope<'_>>) -> Result<Route> {
    let destination_text = destination.to_string();
    let source_text = scope
        .and_then(|scope| scope.source)
        .map(|ip| ip.to_string());
    let family = if destination.is_ipv4() { "-4" } else { "-6" };
    let mut arguments = vec!["-j", family, "route", "get", &destination_text];
    if let Some(source) = source_text.as_deref() {
        arguments.extend(["from", source]);
    }
    if let Some(scope) = scope {
        arguments.extend(["oif", scope.name]);
    }
    let bytes = read_ip(&arguments)?;
    let record = parse_route(&bytes)?;
    let index = interface_index(&record.dev)?;
    if let Some(scope) = scope {
        ensure!(
            index == scope.index,
            "Kernel returned a different interface"
        );
    }
    Ok(Route {
        index,
        source: record.prefsrc,
    })
}

fn parse_route(bytes: &[u8]) -> Result<KernelRoute> {
    let routes: Vec<KernelRoute> = serde_json::from_slice(bytes)?;
    let [route] = routes.try_into().map_err(|_: Vec<_>| {
        anyhow::anyhow!("Destination did not resolve to exactly one kernel route")
    })?;
    ensure!(
        route
            .route_type
            .as_deref()
            .is_none_or(|kind| kind == "unicast"),
        "Destination did not resolve to a unicast route"
    );
    Ok(route)
}

fn read_ip(arguments: &[&str]) -> Result<Vec<u8>> {
    let output = Command::new("ip")
        .args(arguments)
        .env("LC_ALL", "C")
        .output()
        .context("Could not invoke ip. Install the iproute2 package.")?;
    if !output.status.success() {
        bail!(
            "ip command failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(output.stdout)
}

pub(super) fn dns(interface: &Interface) -> Vec<IpAddr> {
    if let Some(text) = query_text("resolvectl", &["dns", &interface.name]) {
        let values = parse_resolvectl(&text);
        if !values.is_empty() {
            return values;
        }
    }
    if let Some(text) = query_text(
        "nmcli",
        &["-g", "IP4.DNS,IP6.DNS", "device", "show", &interface.name],
    ) {
        let values: Vec<IpAddr> = text.lines().flat_map(parse_addresses).collect();
        if !values.is_empty() {
            return values;
        }
    }

    // A global resolver is usable only when the unscoped route agrees with the
    // selected interface. The caller additionally checks the bound route.
    std::fs::read_to_string("/etc/resolv.conf")
        .map(|contents| parse_resolv_conf(&contents))
        .unwrap_or_default()
        .into_iter()
        .filter(|address| {
            !address.is_loopback()
                && route(*address, None).is_ok_and(|route| route.index == interface.index)
        })
        .collect()
}

fn query_text(program: &str, arguments: &[&str]) -> Option<String> {
    let output = Command::new(program)
        .args(arguments)
        .env("LC_ALL", "C")
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

fn parse_resolvectl(contents: &str) -> Vec<IpAddr> {
    contents
        .lines()
        .filter_map(|line| {
            line.trim()
                .strip_prefix("Link ")?
                .split_once("):")
                .map(|(_, values)| values)
        })
        .flat_map(parse_addresses)
        .collect()
}

fn parse_resolv_conf(contents: &str) -> Vec<IpAddr> {
    contents
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            (words.next()? == "nameserver")
                .then(|| words.next())
                .flatten()
        })
        .flat_map(parse_addresses)
        .collect()
}

fn parse_addresses(text: &str) -> impl Iterator<Item = IpAddr> + '_ {
    text.split_whitespace().filter_map(|field| {
        let (value, _) = field.split_once(['%', '#']).unwrap_or((field, ""));
        value.replace("\\:", ":").parse().ok()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_tun_and_tap_even_with_an_ethernet_shape() {
        assert!(is_ethernet("ether", None));
        assert!(is_ethernet("ether", Some("veth")));
        for kind in ["tun", "wireguard", "vxlan", "gretap", "bridge", "dummy"] {
            assert!(!is_ethernet("ether", Some(kind)), "{kind}");
        }
        assert!(!is_ethernet("none", None));
    }

    #[test]
    fn reads_a_single_unicast_route_with_source() {
        let route = parse_route(
            br#"[{"dst":"1.1.1.1","gateway":"192.168.1.1","dev":"eth0","prefsrc":"192.168.1.5"}]"#,
        )
        .unwrap();
        assert_eq!(route.dev, "eth0");
        assert_eq!(route.prefsrc.unwrap().to_string(), "192.168.1.5");
        assert!(parse_route(br#"[{"type":"local","dev":"lo"}]"#).is_err());
        assert!(parse_route(br#"[{"dev":"eth0"},{"dev":"tun0"}]"#).is_err());
    }

    #[test]
    fn scoped_systemd_and_resolver_file_syntax() {
        assert_eq!(
            parse_resolvectl("Link 2 (eth0): 192.168.1.1 fe80::1%eth0#dns-name\n"),
            ["192.168.1.1", "fe80::1"].map(|ip| ip.parse::<IpAddr>().unwrap())
        );
        assert_eq!(
            parse_resolv_conf("search lan\nnameserver 10.1.0.1 # system DNS\n"),
            vec!["10.1.0.1".parse::<IpAddr>().unwrap()]
        );
    }
}
