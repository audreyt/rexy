//! Where a phone can reach the bridge from: its addresses on the home network
//! and on the Cloudflare WARP mesh, each an origin the page can move to. The
//! page tries the home network first and falls back to WARP away from it.
use std::{
    ffi::CStr,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
};

use serde_json::{Value, json};

use super::pair;

/// The /64 Cloudflare gives each WARP device an address from.
const MESH: [u16; 4] = [0x2606, 0x4700, 0x0cf1, 0x1000];
/// Interfaces that carry no home network: container bridges and their ends.
const VIRTUAL: [&str; 7] = ["docker", "br-", "veth", "virbr", "cni", "podman", "lxc"];

/// One way to the bridge, on the home network or on WARP.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Route {
    pub kind: &'static str,
    pub origin: String,
}

impl Route {
    pub(super) fn json(&self) -> Value {
        json!({"kind": self.kind, "origin": self.origin})
    }
}

/// Which way an address of the interface `name` is: a private IPv4 address of
/// a real interface is on the home network, and one in WARP's range is on WARP.
pub(super) fn kind(name: &str, ip: IpAddr) -> Option<&'static str> {
    match ip {
        IpAddr::V4(ip) if ip.is_private() && !VIRTUAL.iter().any(|v| name.starts_with(v)) => {
            Some("lan")
        }
        IpAddr::V6(ip) if ip.segments()[..4] == MESH => Some("warp"),
        _ => None,
    }
}

/// The ways to a listener bound at `bound`, among this machine's addresses,
/// the home network's first. A listener on `[::]` takes IPv4 as well.
pub(super) fn routes(bound: SocketAddr, interfaces: &[(String, IpAddr)]) -> Vec<Route> {
    let wildcard = bound.ip().is_unspecified();
    let serves = |ip: &IpAddr| match wildcard {
        true => bound.is_ipv6() || ip.is_ipv4(),
        false => *ip == bound.ip(),
    };
    let mut found: Vec<Route> = Vec::new();
    for (name, ip) in interfaces.iter().filter(|(_, ip)| serves(ip)) {
        let Some(kind) = kind(name, *ip) else { continue };
        let route =
            Route { kind, origin: format!("http://{}", pair::authority(*ip, bound.port())) };
        if !found.contains(&route) {
            found.push(route);
        }
    }
    found.sort_by_key(|route| route.kind != "lan");
    found
}

/// This machine's interfaces and their addresses, as `getifaddrs` lists them.
pub(super) fn interfaces() -> Vec<(String, IpAddr)> {
    let mut list = std::ptr::null_mut();
    // SAFETY: getifaddrs fills `list` with a list that freeifaddrs releases below.
    if unsafe { libc::getifaddrs(&mut list) } != 0 {
        return Vec::new();
    }
    let mut found = Vec::new();
    let mut at = list;
    while !at.is_null() {
        // SAFETY: `at` is a node of the list getifaddrs gave, alive until it is freed.
        let entry = unsafe { &*at };
        if let Some(ip) = address(entry.ifa_addr) {
            // SAFETY: every node's name is a C string that lives as long as the node.
            let name = unsafe { CStr::from_ptr(entry.ifa_name) };
            found.push((name.to_string_lossy().into_owned(), ip));
        }
        at = entry.ifa_next;
    }
    // SAFETY: `list` came from getifaddrs and is freed once, after its last use.
    unsafe { libc::freeifaddrs(list) };
    found
}

/// The IP address a socket address of an interface holds, if it is one.
fn address(socket: *const libc::sockaddr) -> Option<IpAddr> {
    if socket.is_null() {
        return None;
    }
    // SAFETY: getifaddrs gives addresses that are valid for their family's struct.
    unsafe {
        match i32::from((*socket).sa_family) {
            libc::AF_INET => {
                let ip = (*socket.cast::<libc::sockaddr_in>()).sin_addr.s_addr;
                Some(IpAddr::V4(Ipv4Addr::from(u32::from_be(ip))))
            }
            libc::AF_INET6 => {
                let ip = (*socket.cast::<libc::sockaddr_in6>()).sin6_addr.s6_addr;
                Some(IpAddr::V6(Ipv6Addr::from(ip)))
            }
            _ => None,
        }
    }
}
