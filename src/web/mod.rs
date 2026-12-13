//! A browser's way into the same Rex sessions as this window would show: one
//! HTTP listener for the page, its socket and a small API, behind one secret.
//! One hub is the only reader of the backend's snapshots, and every browser
//! mirrors what it publishes.
mod actions;
mod assets;
mod auth;
mod catalog;
mod commands;
mod decode;
mod events;
mod frame;
mod hosts;
mod http;
mod hub;
mod input;
mod layout;
mod matrix;
mod media;
mod pair;
mod publish;
mod qr;
mod reach;
mod requests;
mod response;
mod routes;
mod socket;
mod state;

use std::{
    net::SocketAddr,
    sync::{Arc, atomic::AtomicBool},
    time::Duration,
};

use anyhow::{Context, Result};
use tokio::{
    net::TcpListener,
    sync::{Semaphore, mpsc, watch},
};

/// The most one uploaded file may be.
pub const MAX_UPLOAD_BYTES: usize = 16 * 1024 * 1024;
/// The most one socket message or one action may be.
const MAX_MESSAGE_BYTES: usize = 65_536;
const CONNECTIONS: usize = 64;
const PEERS: usize = 16;
const BODIES: usize = 4;

/// How `rexy serve` was asked to run. The token, where one was given, is the
/// only secret a browser can pair with.
pub struct Options {
    pub listen: SocketAddr,
    pub token: Option<String>,
    pub endpoint: String,
    pub session: Option<String>,
    pub qr: bool,
}

/// What every connection shares: the secret, the hub's queue and the last
/// thing it published.
struct Shared {
    secret: auth::Secret,
    hub: mpsc::Sender<hub::Command>,
    latest: watch::Receiver<Arc<publish::Bundle>>,
    /// The pairing link has been opened once, which is all it may be.
    exchanged: AtomicBool,
    uploads: media::Ledger,
    bodies: Arc<Semaphore>,
    peers: Arc<Semaphore>,
    /// The bridge's addresses on the home network and on WARP.
    routes: Vec<reach::Route>,
    /// What a page carries to another of those addresses to pair there.
    passes: auth::Passes,
}

impl Shared {
    fn new(
        secret: auth::Secret,
        hub: mpsc::Sender<hub::Command>,
        latest: watch::Receiver<Arc<publish::Bundle>>,
        routes: Vec<reach::Route>,
    ) -> Self {
        Self {
            secret,
            hub,
            latest,
            exchanged: AtomicBool::new(false),
            uploads: media::Ledger::default(),
            bodies: Arc::new(Semaphore::new(BODIES)),
            peers: Arc::new(Semaphore::new(PEERS)),
            routes,
            passes: auth::Passes::default(),
        }
    }
}

/// Listen, say how to pair, and serve until the process is stopped. The Rex
/// sessions run on whatever becomes of it.
pub fn serve(options: Options) -> Result<()> {
    let secret = match options.token.clone() {
        Some(token) => auth::Secret::new(token)?,
        None => pair::token()?,
    };
    let runtime = tokio::runtime::Builder::new_current_thread().enable_io().enable_time().build();
    runtime.context("Cannot start the web runtime")?.block_on(run(options, secret))
}

async fn run(options: Options, secret: auth::Secret) -> Result<()> {
    let listener = TcpListener::bind(options.listen).await;
    let listener = listener.with_context(|| format!("Cannot listen on {}", options.listen))?;
    let options = Options { listen: listener.local_addr()?, ..options };
    let (hub, shared) = hub::start(&options, secret, crate::ghostty::theme());
    pair::announce(options.listen, &shared.secret, options.qr, &shared.routes)?;
    tokio::spawn(hub.run());
    let slots = Arc::new(Semaphore::new(CONNECTIONS));
    loop {
        let slot = slots.clone().acquire_owned().await?;
        match listener.accept().await {
            Ok((stream, peer)) => match stream.set_nodelay(true) {
                Ok(()) => drop(tokio::spawn(routes::serve(stream, peer, shared.clone(), slot))),
                Err(error) => eprintln!("Cannot set up a connection: {error}"),
            },
            Err(error) => {
                eprintln!("Cannot accept a connection: {error}");
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/web_http.rs"]
mod web_http;

#[cfg(test)]
#[path = "../../tests/unit/web_pair.rs"]
mod web_pair;

#[cfg(test)]
#[path = "../../tests/unit/web_protocol.rs"]
mod web_protocol;

#[cfg(test)]
#[path = "../../tests/unit/web_hub.rs"]
mod web_hub;

#[cfg(test)]
#[path = "../../tests/unit/web_media.rs"]
mod web_media;

#[cfg(test)]
#[path = "../../tests/unit/web_frame.rs"]
mod web_frame;

#[cfg(test)]
#[path = "../../tests/unit/web_reach.rs"]
mod web_reach;
