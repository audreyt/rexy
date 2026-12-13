//! How a browser is told to pair: the address the listener can be reached
//! at, a secret drawn for this run, and the link with both, written out and
//! drawn as a code to scan in half-block characters.
use std::{
    io::{IsTerminal, Write},
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket},
};

use anyhow::{Result, anyhow};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};

use super::{
    auth::Secret,
    matrix::{SIZE, Symbol},
    qr,
    reach::Route,
};

/// The light margin around a code that a scanner needs.
const QUIET: usize = 4;

/// A secret of 32 random bytes, which is 43 characters as a token.
pub(super) fn token() -> Result<Secret> {
    let mut bytes = [0; 32];
    let random = rustls::crypto::ring::default_provider().secure_random;
    random.fill(&mut bytes).map_err(|_| anyhow!("Cannot draw a random token"))?;
    Secret::new(URL_SAFE_NO_PAD.encode(bytes))
}

/// An address and port as a URL has them, IPv6 in brackets and with no scope.
pub(super) fn authority(ip: IpAddr, port: u16) -> String {
    match ip {
        IpAddr::V4(ip) => format!("{ip}:{port}"),
        IpAddr::V6(ip) => format!("[{ip}]:{port}"),
    }
}

/// Where a browser can reach the listener: where it is bound, or bound to
/// every address, the one this machine's route out leaves from. True when
/// that could not be found and loopback stands in for it.
pub(super) fn advertised(bound: SocketAddr) -> (String, bool) {
    let ip = bound.ip();
    if !ip.is_unspecified() {
        return (authority(ip, bound.port()), false);
    }
    // Connecting a UDP socket sends nothing, but chooses the address it is from.
    let (any, away, loopback): (&str, &str, IpAddr) = match ip {
        IpAddr::V4(_) => ("0.0.0.0:0", "192.0.2.1:9", Ipv4Addr::LOCALHOST.into()),
        IpAddr::V6(_) => ("[::]:0", "[2001:db8::1]:9", Ipv6Addr::LOCALHOST.into()),
    };
    let routed = UdpSocket::bind(any).and_then(|socket| {
        socket.connect(away)?;
        socket.local_addr()
    });
    match routed.map(|local| local.ip()).ok().filter(|ip| !ip.is_unspecified()) {
        Some(ip) => (authority(ip, bound.port()), false),
        None => (authority(loopback, bound.port()), true),
    }
}

/// The link that pairs a browser.
pub(super) fn link(authority: &str, secret: &Secret) -> String {
    format!("http://{authority}/#token={}", secret.text())
}

/// Say where the listener is and how to pair with it, over each of its routes
/// too, with the code unless it is not wanted. The secret is written nowhere else.
pub(super) fn announce(
    bound: SocketAddr,
    secret: &Secret,
    drawn: bool,
    routes: &[Route],
) -> Result<()> {
    let (authority, guessed) = advertised(bound);
    let link = link(&authority, secret);
    let mut out = std::io::stdout().lock();
    writeln!(out, "Listening on http://{authority}/")?;
    writeln!(out, "Pair: {link}")?;
    for route in routes {
        let over = if route.kind == "lan" { "LAN" } else { "WARP" };
        writeln!(out, "Pair over {over}: {}/#token={}", route.origin, secret.text())?;
    }
    if drawn {
        let terminal = out.is_terminal();
        for line in rows(&qr::encode(link.as_bytes())?) {
            match terminal {
                true => writeln!(out, "\x1b[30;107m{line}\x1b[0m")?,
                false => writeln!(out, "{line}")?,
            }
        }
    }
    out.flush()?;
    if guessed {
        eprintln!(
            "No address of this machine was found: in the link, put one a phone can reach \
             in place of {authority}, or forward the port to the phone's own localhost."
        );
    }
    Ok(())
}

/// The code with its margin, two rows of modules to a line of text: the upper
/// in a cell's top half and the lower in its bottom half, dark as ink.
pub(super) fn rows(symbol: &Symbol) -> Vec<String> {
    let width = SIZE + 2 * QUIET;
    let dark = |x: usize, y: usize| {
        let (x, y) = (x.wrapping_sub(QUIET), y.wrapping_sub(QUIET));
        x < SIZE && y < SIZE && symbol.dark[y][x]
    };
    let cell = |x: usize, y: usize| match (dark(x, y), dark(x, y + 1)) {
        (false, false) => ' ',
        (true, false) => '▀',
        (false, true) => '▄',
        (true, true) => '█',
    };
    (0..width).step_by(2).map(|y| (0..width).map(|x| cell(x, y)).collect()).collect()
}
