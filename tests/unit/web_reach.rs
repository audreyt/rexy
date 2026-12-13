use std::net::IpAddr;

use super::reach::{self, Route};

fn ip(text: &str) -> IpAddr {
    text.parse().unwrap()
}

/// A hub's interfaces: two LAN links, container bridges,
/// and WARP with the IPv4 address its split tunnel leaves unrouted.
fn interfaces() -> Vec<(String, IpAddr)> {
    [
        ("lo", "127.0.0.1"),
        ("eth0", "192.168.0.10"),
        ("docker0", "172.17.0.1"),
        ("br-0123456789ab", "172.18.0.1"),
        ("CloudflareWARP", "100.96.0.2"),
        ("CloudflareWARP", "2606:4700:cf1:1000::2"),
        ("wlan0", "192.168.0.20"),
        ("wlan0", "fe80::1"),
        ("eth0", "2001:db8::5"),
    ]
    .into_iter()
    .map(|(name, at)| (name.to_owned(), ip(at)))
    .collect()
}

#[test]
fn a_dual_stack_listener_is_reached_over_the_lan_first_and_then_warp() {
    let routes = reach::routes("[::]:7420".parse().unwrap(), &interfaces());
    let found: Vec<(&str, &str)> = routes.iter().map(|r| (r.kind, r.origin.as_str())).collect();
    assert_eq!(
        found,
        [
            ("lan", "http://192.168.0.10:7420"),
            ("lan", "http://192.168.0.20:7420"),
            ("warp", "http://[2606:4700:cf1:1000::2]:7420"),
        ]
    );
}

#[test]
fn a_listener_offers_only_the_routes_it_serves() {
    let v4 = reach::routes("0.0.0.0:7420".parse().unwrap(), &interfaces());
    assert_eq!(v4.iter().map(|r| r.kind).collect::<Vec<_>>(), ["lan", "lan"]);
    let one = reach::routes("[2606:4700:cf1:1000::2]:9000".parse().unwrap(), &interfaces());
    assert_eq!(one, [Route { kind: "warp", origin: "http://[2606:4700:cf1:1000::2]:9000".into() }]);
    assert!(reach::routes("127.0.0.1:7420".parse().unwrap(), &interfaces()).is_empty());
}

#[test]
fn container_bridges_and_warp_ipv4_are_no_route() {
    assert_eq!(reach::kind("docker0", ip("172.17.0.1")), None);
    assert_eq!(reach::kind("veth12", ip("10.0.0.2")), None);
    assert_eq!(reach::kind("CloudflareWARP", ip("100.96.0.2")), None);
    assert_eq!(reach::kind("en0", ip("10.0.0.2")), Some("lan"));
    assert_eq!(reach::kind("utun4", ip("2606:4700:cf1:1000::1")), Some("warp"));
    assert_eq!(reach::kind("en0", ip("2606:4700:cf1:1001::1")), None);
}

#[test]
fn this_machine_lists_its_loopback_address() {
    assert!(reach::interfaces().iter().any(|(_, ip)| ip.is_loopback()));
}
