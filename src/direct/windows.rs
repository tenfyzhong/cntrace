use super::{Route, Scope};
use anyhow::{Context, Result, ensure};
use netdev::Interface;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::ptr;
use windows_sys::Win32::Foundation::NO_ERROR;
use windows_sys::Win32::NetworkManagement::IpHelper::{
    GetBestInterfaceEx, GetBestRoute2, GetIfEntry2, MIB_IF_ROW2, MIB_IPFORWARD_ROW2,
};
use windows_sys::Win32::NetworkManagement::Ndis::TUNNEL_TYPE_NONE;
use windows_sys::Win32::Networking::WinSock::{
    AF_INET, AF_INET6, IN_ADDR, IN_ADDR_0, IN6_ADDR, IN6_ADDR_0, SOCKADDR_IN, SOCKADDR_IN6,
    SOCKADDR_IN6_0, SOCKADDR_INET,
};

pub(super) fn supports(interface: &Interface) -> Result<bool> {
    let mut row = MIB_IF_ROW2 {
        InterfaceIndex: interface.index,
        ..Default::default()
    };
    // Passing the initialized interface index instructs Windows to populate the row.
    check_status(unsafe { GetIfEntry2(&mut row) })?;
    let flags = row.InterfaceAndOperStatusFlags._bitfield;
    // HardwareInterface, FilterInterface, and EndPointInterface are bits 0, 1, and 7.
    let hardware = flags & 1 != 0;
    let filter_or_endpoint = flags & 0x82 != 0;
    let end = row
        .Description
        .iter()
        .position(|value| *value == 0)
        .unwrap_or(row.Description.len());
    let description = String::from_utf16_lossy(&row.Description[..end]);
    Ok(row.TunnelType == TUNNEL_TYPE_NONE
        && !filter_or_endpoint
        && usable_driver(hardware, &description))
}

fn usable_driver(hardware: bool, description: &str) -> bool {
    let description = description.to_ascii_lowercase();
    if [
        "tunnel",
        "vpn",
        "wintun",
        "wireguard",
        "tap-windows",
        "tailscale",
    ]
    .iter()
    .any(|name| description.contains(name))
    {
        return false;
    }
    // These adapters can be the genuine uplink of a guest VM.
    hardware
        || [
            "hyper-v network adapter",
            "vmxnet",
            "virtio ethernet",
            "amazon elastic network adapter",
            "aws pv network device",
            "google virtual ethernet",
        ]
        .iter()
        .any(|name| description.contains(name))
}

pub(super) fn route(destination: IpAddr, scope: Option<Scope<'_>>) -> Result<Route> {
    let index = match scope {
        Some(scope) => scope.index,
        None => best_index(destination)?,
    };
    let target = to_sockaddr(destination, index);
    let source = scope
        .and_then(|scope| scope.source)
        .map(|source| to_sockaddr(source, index));
    let mut route = MIB_IPFORWARD_ROW2::default();
    let mut best_source = SOCKADDR_INET::default();
    // The addresses and output pointers remain valid for the call. The interface
    // index constrains the lookup on both IPv4 and IPv6.
    check_status(unsafe {
        GetBestRoute2(
            ptr::null(),
            index,
            source.as_ref().map_or(ptr::null(), ptr::from_ref),
            &target,
            0,
            &mut route,
            &mut best_source,
        )
    })?;
    ensure!(!route.Loopback, "Destination resolves to a loopback route");
    if let Some(scope) = scope {
        ensure!(
            route.InterfaceIndex == scope.index,
            "Kernel returned a different interface than {}",
            scope.name
        );
    }
    Ok(Route {
        index: route.InterfaceIndex,
        source: from_sockaddr(&best_source),
    })
}

pub(super) fn dns(interface: &Interface) -> Vec<IpAddr> {
    interface.dns_servers.clone()
}

fn best_index(destination: IpAddr) -> Result<u32> {
    let target = to_sockaddr(destination, 0);
    let mut index = 0;
    // SOCKADDR_INET is a tagged IPv4 or IPv6 sockaddr, as required by IP Helper.
    check_status(unsafe { GetBestInterfaceEx(ptr::from_ref(&target).cast(), &mut index) })?;
    ensure!(index != 0, "Windows returned no outgoing interface");
    Ok(index)
}

fn to_sockaddr(address: IpAddr, index: u32) -> SOCKADDR_INET {
    match address {
        IpAddr::V4(address) => SOCKADDR_INET {
            Ipv4: SOCKADDR_IN {
                sin_family: AF_INET,
                sin_addr: IN_ADDR {
                    S_un: IN_ADDR_0 {
                        S_addr: u32::from_ne_bytes(address.octets()),
                    },
                },
                ..Default::default()
            },
        },
        IpAddr::V6(address) => SOCKADDR_INET {
            Ipv6: SOCKADDR_IN6 {
                sin6_family: AF_INET6,
                sin6_addr: IN6_ADDR {
                    u: IN6_ADDR_0 {
                        Byte: address.octets(),
                    },
                },
                Anonymous: SOCKADDR_IN6_0 {
                    sin6_scope_id: if address.is_unicast_link_local() {
                        index
                    } else {
                        0
                    },
                },
                ..Default::default()
            },
        },
    }
}

fn from_sockaddr(address: &SOCKADDR_INET) -> Option<IpAddr> {
    // Each concrete address begins with the common tag. The matching field was
    // initialized by the address constructor or IP Helper.
    unsafe {
        match address.si_family {
            AF_INET => Some(Ipv4Addr::from(address.Ipv4.sin_addr.S_un.S_addr.to_ne_bytes()).into()),
            AF_INET6 => Some(Ipv6Addr::from(address.Ipv6.sin6_addr.u.Byte).into()),
            _ => None,
        }
    }
}

fn check_status(status: u32) -> Result<()> {
    if status == NO_ERROR {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(status as i32))
            .context("Windows IP Helper route or interface lookup failed")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_tunnel_drivers_and_keeps_guest_network_drivers() {
        assert!(!usable_driver(true, "TAP-Windows Adapter V9"));
        assert!(!usable_driver(true, "WireGuard Tunnel"));
        assert!(!usable_driver(false, "Unknown pseudo adapter"));
        assert!(usable_driver(false, "Microsoft Hyper-V Network Adapter"));
        assert!(usable_driver(false, "Red Hat VirtIO Ethernet Adapter"));
        assert!(usable_driver(true, "Intel Ethernet Connection"));
    }

    #[test]
    fn round_trips_addresses_using_the_network_octets() {
        for input in ["192.168.1.42", "2606:4700:4700::1111", "fe80::1"] {
            let address: IpAddr = input.parse().unwrap();
            assert_eq!(from_sockaddr(&to_sockaddr(address, 2)), Some(address));
        }
    }
}
