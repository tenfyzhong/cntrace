use super::{Route, Scope, interface_index};
use anyhow::{Context, Result, bail, ensure};
use netdev::Interface;
use std::net::IpAddr;
use std::process::Command;

pub(super) fn supports(interface: &Interface) -> Result<bool> {
    // macOS registers Ethernet and Wi-Fi devices under BSD en names.
    // Tunnel, bridge, AWDL, and other pseudo devices have separate names.
    Ok(interface.name.strip_prefix("en").is_some_and(|suffix| {
        !suffix.is_empty() && suffix.bytes().all(|byte| byte.is_ascii_digit())
    }))
}

pub(super) fn route(destination: IpAddr, scope: Option<Scope<'_>>) -> Result<Route> {
    let family = if destination.is_ipv4() {
        "-inet"
    } else {
        "-inet6"
    };
    let mut command = Command::new("/sbin/route");
    command.args(["-n", "get", family]);
    if let Some(scope) = scope {
        ensure!(
            scope
                .source
                .is_none_or(|source| source.is_ipv6() == destination.is_ipv6()),
            "Source and destination use different address families"
        );
        command.args(["-ifscope", scope.name]);
    }
    let destination = match (destination, scope) {
        (IpAddr::V6(address), Some(scope)) if address.is_unicast_link_local() => {
            format!("{address}%{}", scope.name)
        }
        _ => destination.to_string(),
    };
    let output = command
        .arg(destination)
        .env("LC_ALL", "C")
        .output()
        .context("Could not invoke the macOS route utility")?;
    if !output.status.success() {
        bail!(
            "route command failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }

    let text = String::from_utf8_lossy(&output.stdout);
    let index = interface_index(parse_interface(&text)?)?;
    if let Some(scope) = scope {
        ensure!(
            index == scope.index,
            "Kernel returned a different interface"
        );
    }
    Ok(Route {
        index,
        source: None,
    })
}

fn parse_interface(contents: &str) -> Result<&str> {
    let field = |label: &str| {
        contents
            .lines()
            .find_map(|line| line.trim().strip_prefix(label).map(str::trim))
    };
    let flags = field("flags:").context("Kernel route has no flags")?;
    let has_flag = |target: &str| {
        flags
            .trim_matches(['<', '>'])
            .split(',')
            .any(|flag| flag == target)
    };
    ensure!(
        has_flag("UP") && !["REJECT", "BLACKHOLE", "LOCAL"].into_iter().any(has_flag),
        "Destination did not resolve to a usable unicast route"
    );
    field("interface:").context("Kernel route has no interface")
}

pub(super) fn dns(interface: &Interface) -> Vec<IpAddr> {
    let output = Command::new("/usr/sbin/scutil")
        .arg("--dns")
        .env("LC_ALL", "C")
        .output();
    if let Ok(output) = output
        && output.status.success()
    {
        return parse_dns(&String::from_utf8_lossy(&output.stdout), interface.index);
    }
    Vec::new()
}

fn parse_dns(contents: &str, index: u32) -> Vec<IpAddr> {
    contents
        .split("resolver #")
        .filter_map(|resolver| {
            let mut lines = resolver.lines().map(str::trim);
            let resolver_index = lines.find_map(|line| {
                line.strip_prefix("if_index")?
                    .trim_start()
                    .strip_prefix(':')?
                    .split_whitespace()
                    .next()?
                    .parse::<u32>()
                    .ok()
            })?;
            (resolver_index == index).then_some(resolver)
        })
        .filter(|resolver| {
            !resolver
                .lines()
                .any(|line| line.trim_start().starts_with("flags") && line.contains("Supplemental"))
        })
        .flat_map(|resolver| {
            resolver.lines().filter_map(|line| {
                let field = line.trim().strip_prefix("nameserver[")?;
                let (_, value) = field.split_once(':')?;
                value.trim().split('%').next()?.parse().ok()
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_the_reported_scoped_interface() {
        assert_eq!(
            parse_interface("gateway: 192.168.1.1\n interface: en0\n flags: <UP,IFSCOPE>\n")
                .unwrap(),
            "en0"
        );
        assert!(parse_interface("interface: en0\nflags: <UP,REJECT>\n").is_err());
        assert!(parse_interface("interface: en0\nflags: <UP,LOCAL>\n").is_err());
    }

    #[test]
    fn uses_only_matching_non_supplemental_resolvers() {
        let output = "resolver #1\n nameserver[0] : 127.0.0.1\n flags : Supplemental\n\n\
                      resolver #2\n if_index : 14 (en0)\n nameserver[0] : 192.168.1.1\n\n\
                      resolver #3\n nameserver[0] : 172.22.1.1\n if_index : 22 (utun5)\n\n\
                      resolver #4\n nameserver[0] : fe80::1%en0\n if_index : 14 (en0)\n\n\
                      resolver #5\n nameserver[0] : 10.0.0.1\n if_index : 14 (en0)\n flags : Supplemental";
        assert_eq!(
            parse_dns(output, 14),
            ["192.168.1.1", "fe80::1"].map(|ip| ip.parse::<IpAddr>().unwrap())
        );
        assert!(parse_dns(output, 99).is_empty());
    }
}
