use anyhow::{Context, Result, bail, ensure};
use netdev::{Interface, interface::types::InterfaceType};
use std::net::IpAddr;

#[cfg(target_os = "linux")]
#[path = "direct/linux.rs"]
mod platform;

#[cfg(target_os = "macos")]
#[path = "direct/macos.rs"]
mod platform;

#[cfg(windows)]
#[path = "direct/windows.rs"]
mod platform;

#[cfg(test)]
mod tests;

#[derive(Clone, Debug)]
pub struct Direct {
    pub name: String,
    pub index: u32,
    pub source: IpAddr,
    pub dns: Vec<IpAddr>,
}

#[derive(Clone, Copy)]
struct Scope<'a> {
    name: &'a str,
    index: u32,
    source: Option<IpAddr>,
}

struct Route {
    index: u32,
    source: Option<IpAddr>,
}

impl Direct {
    pub fn select(interface: Option<&str>, ipv6: bool) -> Result<Self> {
        Self::toward(interface, lookup_destination(ipv6))
    }

    pub fn toward(interface: Option<&str>, destination: IpAddr) -> Result<Self> {
        let interfaces = netdev::get_interfaces();
        let ipv6 = destination.is_ipv6();
        let mut candidates = Vec::new();
        for device in &interfaces {
            if interface.is_some_and(|name| !interface_matches(device, name)) {
                continue;
            }
            if device.index == 0
                || !device.is_up()
                || !supports_link_type(device.if_type)
                || !platform::supports(device)?
            {
                continue;
            }
            let Some(fallback) = local_addresses(device, ipv6).next() else {
                continue;
            };
            let route = platform::route(
                destination,
                Some(Scope {
                    name: &device.name,
                    index: device.index,
                    source: None,
                }),
            )
            .ok()
            .filter(|route| route.index == device.index);
            let source = route
                .as_ref()
                .and_then(|route| route.source)
                .filter(|address| local_addresses(device, ipv6).any(|local| local == *address))
                .unwrap_or(fallback);
            candidates.push((device, source, route.is_some()));
        }
        let (device, source, _) = match interface {
            Some(name) => {
                ensure!(
                    candidates.len() <= 1,
                    "Interface name {name:?} matches multiple adapters"
                );
                candidates
                    .pop()
                    .with_context(|| format!("No usable direct interface named {name:?}"))?
            }
            None => {
                let default_index = platform::route(destination, None)
                    .ok()
                    .map(|route| route.index);
                let choices: Vec<_> = candidates
                    .iter()
                    .map(|(device, _, routable)| (device.index, *routable))
                    .collect();
                let index = choose_index(default_index, &choices)?;
                candidates
                    .into_iter()
                    .find(|(device, _, _)| device.index == index)
                    .context("The selected interface is unavailable")?
            }
        };

        let dns = filter_dns(platform::dns(device), ipv6);
        Ok(Self {
            name: device.name.clone(),
            index: device.index,
            source,
            dns,
        })
    }

    pub fn verify(&self, dest: IpAddr) -> Result<()> {
        ensure!(
            self.source.is_ipv6() == dest.is_ipv6(),
            "Destination address and direct interface use different IP families"
        );
        ensure!(
            !dest.is_loopback() && !dest.is_unspecified() && !dest.is_multicast(),
            "Destination {dest} does not use a direct interface"
        );
        let route = platform::route(
            dest,
            Some(Scope {
                name: &self.name,
                index: self.index,
                source: Some(self.source),
            }),
        )
        .with_context(|| format!("No scoped route to {dest} via {}", self.name))?;
        check_route(self.index, self.source, dest, route.index)
    }
}

fn lookup_destination(ipv6: bool) -> IpAddr {
    // These addresses are used only for kernel route lookups.
    if ipv6 {
        std::net::Ipv6Addr::new(0x2606, 0x4700, 0x4700, 0, 0, 0, 0, 0x1111).into()
    } else {
        std::net::Ipv4Addr::new(1, 1, 1, 1).into()
    }
}

fn interface_matches(interface: &Interface, name: &str) -> bool {
    if cfg!(windows) {
        interface.name.eq_ignore_ascii_case(name)
            || interface
                .friendly_name
                .as_deref()
                .is_some_and(|alias| alias.eq_ignore_ascii_case(name))
    } else {
        interface.name == name
    }
}

fn local_addresses(interface: &Interface, ipv6: bool) -> impl Iterator<Item = IpAddr> + '_ {
    let ipv4 = interface
        .ipv4
        .iter()
        .filter(move |_| !ipv6)
        .map(|network| IpAddr::V4(network.addr()));
    let ipv6 = interface
        .ipv6
        .iter()
        .enumerate()
        .filter(move |(index, network)| {
            ipv6 && !network.addr().is_unicast_link_local()
                && interface
                    .ipv6_addr_flags
                    .get(*index)
                    .is_none_or(|flags| !flags.tentative)
        })
        .map(|(_, network)| IpAddr::V6(network.addr()));
    ipv4.chain(ipv6).filter(|address| {
        !address.is_loopback() && !address.is_multicast() && !address.is_unspecified()
    })
}

fn supports_link_type(kind: InterfaceType) -> bool {
    matches!(
        kind,
        InterfaceType::Ethernet
            | InterfaceType::Ethernet3Megabit
            | InterfaceType::FastEthernetT
            | InterfaceType::FastEthernetFx
            | InterfaceType::GigabitEthernet
            | InterfaceType::Wireless80211
            | InterfaceType::Wman
            | InterfaceType::Wwan
            | InterfaceType::Wwanpp
            | InterfaceType::Wwanpp2
    )
}

fn choose_index(default: Option<u32>, candidates: &[(u32, bool)]) -> Result<u32> {
    if let Some(default) = default
        && candidates
            .iter()
            .any(|&(index, routable)| index == default && routable)
    {
        return Ok(default);
    }
    let direct: Vec<_> = candidates
        .iter()
        .filter_map(|&(index, routable)| routable.then_some(index))
        .collect();
    match direct.as_slice() {
        [index] => Ok(*index),
        [] if default.is_none() && candidates.len() == 1 => Ok(candidates[0].0),
        [] => bail!("No direct network interface with a usable route"),
        _ => bail!("Multiple direct interfaces are available. Select one with --interface."),
    }
}

fn check_route(expected: u32, source: IpAddr, dest: IpAddr, actual: u32) -> Result<()> {
    ensure!(
        expected == actual && source.is_ipv6() == dest.is_ipv6(),
        "Route to {dest} does not use the selected direct interface"
    );
    Ok(())
}

fn filter_dns(addresses: Vec<IpAddr>, ipv6: bool) -> Vec<IpAddr> {
    let mut result = Vec::new();
    for address in addresses {
        if address.is_ipv6() == ipv6
            && !address.is_loopback()
            && !address.is_unspecified()
            && !address.is_multicast()
            && !result.contains(&address)
        {
            result.push(address);
        }
    }
    result
}

#[cfg(unix)]
fn interface_index(name: &str) -> Result<u32> {
    use std::ffi::{CString, c_char, c_uint};

    unsafe extern "C" {
        fn if_nametoindex(ifname: *const c_char) -> c_uint;
    }

    let name = CString::new(name).context("Invalid network interface name")?;
    // The string is null-terminated and lives through the lookup.
    let index = unsafe { if_nametoindex(name.as_ptr()) };
    ensure!(index != 0, "The network interface no longer exists");
    Ok(index)
}
