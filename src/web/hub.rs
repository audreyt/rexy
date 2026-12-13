//! The one reader of the backend. It keeps the window every browser shares,
//! does what they ask in the order asked, takes a snapshot of each server
//! that has changed, and publishes what came of it.
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, atomic::Ordering},
};

use serde_json::Value;
use tokio::sync::{Notify, broadcast, mpsc, oneshot};

use super::{
    Options, Shared, actions,
    auth::Secret,
    decode::{self, Body, Code, Failure, Result},
    events::{self, Pending},
    hosts::{self, Server},
    input, media,
    publish::{self, Bundle, Event, Publisher},
    requests,
};
use crate::{
    ghostty::Theme,
    model::{Action, Host},
    notify::{Herald, Note},
};

const QUEUE: usize = 256;

pub(super) enum Command {
    Join(oneshot::Sender<Joined>),
    Leave(u64),
    /// A browser takes over sizing the terminals.
    TakeSize(u64, oneshot::Sender<()>),
    Dispatch {
        peer: Option<u64>,
        command: decode::Command,
        reply: oneshot::Sender<Result<()>>,
    },
    Upload {
        upload: media::Upload,
        reply: oneshot::Sender<Result<()>>,
    },
}

/// A browser's place among the others, taken at one moment: its number, all
/// there was to see, and what changes after.
pub(super) struct Joined {
    pub peer: u64,
    pub bundle: Arc<Bundle>,
    pub events: broadcast::Receiver<Event>,
}

pub(super) struct Hub {
    pub(super) servers: Vec<Server>,
    pub(super) current: usize,
    pub(super) focus: Option<String>,
    /// The pane looked at from elsewhere, by its server's key.
    pub(super) peek: Option<(String, String)>,
    pub(super) questions: Vec<Pending>,
    /// For each server, the pane all of whose output is being copied.
    pub(super) copying: HashMap<String, String>,
    /// Panes whose bells have rung since they last had the keyboard.
    pub(super) rung: HashSet<(String, String)>,
    /// The session home is to show first, once.
    pub(super) requested: Option<String>,
    pub(super) listed: Vec<Host>,
    pub(super) theme: Option<Value>,
    pub(super) peers: Vec<u64>,
    pub(super) size_owner: Option<u64>,
    pub(super) publisher: Publisher,
    pub(super) next_key: u64,
    pub(super) herald: Herald,
    pub(super) colors: Theme,
    pub(super) bell: Arc<Notify>,
    next_peer: u64,
}

/// The hub with what it is told by, to run once spawned.
pub(super) struct Runner {
    pub hub: Hub,
    commands: mpsc::Receiver<Command>,
    notes: flume::Receiver<Note>,
}

impl Runner {
    pub(super) async fn run(self) {
        self.hub.run(self.commands, self.notes).await;
    }
}

/// Connect to home and make the hub.
pub(super) fn start(options: &Options, secret: Secret, mut colors: Theme) -> (Runner, Arc<Shared>) {
    let (herald, notes) = Herald::new();
    let (publisher, latest) = Publisher::new();
    let (sender, commands) = mpsc::channel(QUEUE);
    let theme = colors.borrow_and_update().clone();
    let mut hub = Hub {
        servers: Vec::new(),
        current: 0,
        focus: None,
        peek: None,
        questions: Vec::new(),
        copying: HashMap::new(),
        rung: HashSet::new(),
        requested: options.session.clone(),
        listed: Vec::new(),
        theme,
        peers: Vec::new(),
        size_owner: None,
        publisher,
        next_key: 0,
        herald,
        colors,
        bell: Arc::new(Notify::new()),
        next_peer: 0,
    };
    let label = hosts::home_label(&options.endpoint);
    let home = Host { endpoints: vec![options.endpoint.clone()], label, ..Host::default() };
    let home = hub.connect(home, "home".into(), true);
    hub.servers.push(home);
    hub.publish();
    let routes = super::reach::routes(options.listen, &super::reach::interfaces());
    (Runner { hub, commands, notes }, Arc::new(Shared::new(secret, sender, latest, routes)))
}

/// Ask the hub, and wait for its answer. A full queue is busy.
pub(super) async fn ask<T>(
    hub: &mpsc::Sender<Command>,
    command: impl FnOnce(oneshot::Sender<T>) -> Command,
) -> Result<T> {
    let (reply, answer) = oneshot::channel();
    hub.try_send(command(reply)).map_err(|error| match error {
        mpsc::error::TrySendError::Full(_) => Failure::new(Code::Busy, "The bridge is busy"),
        mpsc::error::TrySendError::Closed(_) => {
            Failure::new(Code::Internal, "The bridge has stopped")
        }
    })?;
    answer.await.map_err(|_| Failure::new(Code::Internal, "The bridge has stopped"))
}

/// Give an answer to whoever asked. One who has gone, with its connection,
/// leaves what it asked done all the same.
fn answer<T>(reply: oneshot::Sender<T>, value: T) {
    reply.send(value).ok();
}

impl Hub {
    async fn run(mut self, mut commands: mpsc::Receiver<Command>, notes: flume::Receiver<Note>) {
        let (bell, mut colors) = (self.bell.clone(), self.colors.clone());
        let mut watching = true;
        loop {
            self.drain();
            self.publish();
            tokio::select! {
                () = bell.notified() => {}
                command = commands.recv() => match command {
                    Some(command) => self.handle(command),
                    None => return,
                },
                changed = colors.changed(), if watching => match changed {
                    Ok(()) => {
                        // A theme that has gone leaves the last one there was.
                        if let Some(theme) = colors.borrow_and_update().clone() {
                            self.theme = Some(theme);
                        }
                    }
                    Err(_) => watching = false,
                },
                Ok(note) = notes.recv_async() => {
                    let message = crate::model::line(&note.summary, &note.body);
                    self.notice(events::toast(None, None, "info", &message));
                }
            }
        }
    }

    /// Take a snapshot of each server marked since its last, in order: the
    /// mark is cleared first, so what changes meanwhile is left for next time.
    fn drain(&mut self) {
        let mut index = 0;
        while index < self.servers.len() {
            if self.servers[index].dirty.swap(false, Ordering::AcqRel) {
                let view = self.servers[index].client.snapshot();
                events::absorb(self, index, view);
            }
            index += 1;
        }
    }

    pub(super) fn publish(&mut self) {
        let cut = publish::cut(self);
        self.publisher.publish(cut);
    }

    fn handle(&mut self, command: Command) {
        match command {
            Command::Join(reply) => {
                self.next_peer += 1;
                let peer = self.next_peer;
                self.peers.push(peer);
                self.size_owner.get_or_insert(peer);
                self.publish();
                let (bundle, events) = (self.publisher.latest(), self.publisher.subscribe());
                answer(reply, Joined { peer, bundle, events });
            }
            Command::Leave(peer) => {
                self.peers.retain(|given| *given != peer);
                if self.size_owner == Some(peer) {
                    self.size_owner = self.peers.first().copied();
                }
            }
            Command::TakeSize(peer, reply) => {
                if self.peers.contains(&peer) {
                    self.size_owner = Some(peer);
                }
                self.publish();
                answer(reply, ());
            }
            Command::Dispatch { peer, command, reply } => {
                answer(reply, self.dispatch(peer, command))
            }
            Command::Upload { upload, reply } => answer(reply, media::deliver(self, upload)),
        }
    }

    fn dispatch(&mut self, peer: Option<u64>, command: decode::Command) -> Result<()> {
        let index = self.index(&command.host)?;
        match command.body {
            Body::Input { pane, stroke } => input::send(self, index, pane, stroke),
            Body::Resize { pane, size } => {
                if peer.is_none() || peer != self.size_owner {
                    return Err(Failure::conflict("Another browser sizes the terminals"));
                }
                let view = &self.servers[index].view;
                view.find(&pane).ok_or_else(|| Failure::missing("pane"))?;
                let shown =
                    view.current_tab().is_some_and(|tab| tab.panes.iter().any(|p| p.id == pane));
                if index != self.current || !shown {
                    return Err(Failure::conflict("Only a pane on show is sized"));
                }
                self.send(index, Action::Resize { pane, size })
            }
            Body::Action(op) => actions::dispatch(self, index, op),
            Body::Request { pane, request } => requests::ask(&self.servers[index], &pane, request),
        }
    }

    pub(super) fn index(&self, key: &str) -> Result<usize> {
        self.servers
            .iter()
            .position(|server| server.key == key)
            .ok_or_else(|| Failure::missing("host"))
    }

    /// Hand a server an action, as its queue takes it: not that it is done.
    pub(super) fn send(&self, index: usize, action: Action) -> Result<()> {
        self.servers[index].client.try_send(action).map_err(Failure::refused)
    }

    pub(super) fn notice(&self, text: String) {
        self.publisher.notice(text);
    }
}
