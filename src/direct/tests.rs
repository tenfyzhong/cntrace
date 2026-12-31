use super::*;
use netdev::interface::types::InterfaceType;

#[test]
fn selects_the_normal_route_before_other_eligible_uplinks() {
    assert_eq!(choose_index(Some(7), &[(6, true), (7, true)]).unwrap(), 7);
}

#[test]
fn bypasses_a_tunnel_only_when_exactly_one_direct_uplink_is_viable() {
    assert_eq!(choose_index(Some(7), &[(6, true), (8, false)]).unwrap(), 6);
    assert!(choose_index(Some(7), &[(6, true), (8, true)]).is_err());
    assert!(choose_index(Some(7), &[(6, false), (8, false)]).is_err());
}

#[test]
fn permits_a_single_local_interface_without_an_internet_default() {
    assert_eq!(choose_index(None, &[(6, false)]).unwrap(), 6);
    assert!(choose_index(Some(7), &[(6, false)]).is_err());
}

#[test]
fn excludes_tunnels_and_ambiguous_types_without_requiring_physical_hardware() {
    for kind in [
        InterfaceType::Tunnel,
        InterfaceType::ProprietaryVirtual,
        InterfaceType::Unknown,
        InterfaceType::Loopback,
        InterfaceType::Bridge,
        InterfaceType::Ppp,
    ] {
        assert!(!supports_link_type(kind), "{kind:?}");
    }
    assert!(supports_link_type(InterfaceType::Ethernet));
    assert!(supports_link_type(InterfaceType::Wireless80211));
}

#[test]
fn keeps_dns_in_the_interface_address_family_and_removes_stub_resolvers() {
    let addresses = [
        "127.0.0.53",
        "0.0.0.0",
        "192.168.1.1",
        "192.168.1.1",
        "fe80::1",
        "::1",
        "ff02::1",
    ]
    .map(|address| address.parse().unwrap());
    assert_eq!(filter_dns(addresses.to_vec(), false), vec![addresses[2]]);
    assert_eq!(filter_dns(addresses.to_vec(), true), vec![addresses[4]]);
}

#[test]
fn accepts_only_the_requested_interface_and_family() {
    let source = "192.168.1.1".parse().unwrap();
    assert!(check_route(7, source, "192.168.1.2".parse().unwrap(), 7).is_ok());
    assert!(check_route(7, source, "192.168.1.2".parse().unwrap(), 8).is_err());
    assert!(check_route(7, source, "2606:4700:4700::1111".parse().unwrap(), 7).is_err());
}

#[test]
#[ignore = "requires a configured direct IPv4 interface"]
fn validates_a_real_system_route_without_sending_a_probe() {
    let uplink = Direct::select(None, false).expect("a working direct IPv4 interface");
    let destination = "1.1.1.1".parse().unwrap();
    uplink.verify(destination).unwrap();
    for server in uplink.dns {
        assert!(!server.is_loopback());
    }
}
