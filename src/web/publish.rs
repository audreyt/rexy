//! What the hub publishes and how each browser follows it. One bundle holds
//! the latest state and screens, shared by all: browsers are woken to read
//! it, and each sends on only what changed for what it watches.
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, OnceLock},
};

use serde_json::{Map, Value};
use tokio::sync::{broadcast, watch};

use super::{
    decode::{Code, Failure, Result, Scope},
    frame,
    hub::Hub,
    state,
};
use crate::terminal::Frame;

const EVENTS: usize = 64;

/// A pane by its server's key and its own ID.
pub(super) type Target = (String, String);

/// A pane's screen as published, numbered each time it changes.
pub(super) struct Shot {
    pub seq: u64,
    pub frame: Option<Arc<Frame>>,
    /// Its JSON, made once for every browser that sends it.
    screen: OnceLock<Arc<str>>,
}

impl Shot {
    fn screen(&self) -> Arc<str> {
        let encode = || match &self.frame {
            Some(frame) => frame::screen(frame).to_string().into(),
            None => "null".into(),
        };
        self.screen.get_or_init(encode).clone()
    }
}

pub(super) struct Bundle {
    pub rev: u64,
    /// The whole state message.
    pub state: Arc<str>,
    /// The server on show, and the pane of it with the keyboard.
    pub host: String,
    pub active: Option<Target>,
    pub tab: Vec<Target>,
    pub peek: Option<Target>,
    pub shots: HashMap<Target, Arc<Shot>>,
    /// Every pane of every server, on show or not.
    pub panes: HashSet<Target>,
}

#[derive(Clone)]
pub(super) enum Event {
    /// There is a new bundle.
    Wake,
    /// A message for every browser, once.
    Notice(Arc<str>),
}

pub(super) struct Cut {
    body: Map<String, Value>,
    host: String,
    active: Option<Target>,
    tab: Vec<Target>,
    peek: Option<Target>,
    frames: Vec<(Target, Option<Arc<Frame>>)>,
    panes: HashSet<Target>,
}

/// All that is to be published, as the hub has it now.
pub(super) fn cut(hub: &Hub) -> Cut {
    let server = &hub.servers[hub.current];
    let key = &server.key;
    let target = |pane: &str| (key.clone(), pane.to_owned());
    let panes = server.view.current_tab().map(|tab| tab.panes.as_slice()).unwrap_or_default();
    let mut frames: Vec<_> =
        panes.iter().map(|pane| (target(&pane.id), pane.frame.clone())).collect();
    if let Some((host, pane)) = &hub.peek
        && let Ok(index) = hub.index(host)
        && let Some((_, _, peeked)) = hub.servers[index].view.find(pane)
    {
        frames.push(((host.clone(), pane.clone()), peeked.frame.clone()));
    }
    let every = |server: &super::hosts::Server| {
        let tabs = server.view.every_tab().flat_map(|(_, tab)| tab.every());
        tabs.map(|pane| (server.key.clone(), pane.id.clone())).collect::<Vec<_>>()
    };
    Cut {
        body: state::state(hub),
        host: key.clone(),
        active: hub.focus.as_deref().map(target),
        tab: panes.iter().map(|pane| target(&pane.id)).collect(),
        peek: hub.peek.clone(),
        frames,
        panes: hub.servers.iter().flat_map(every).collect(),
    }
}

pub(super) struct Publisher {
    latest: watch::Sender<Arc<Bundle>>,
    events: broadcast::Sender<Event>,
    /// The last state published, without its revision.
    said: String,
    rev: u64,
    seq: u64,
    shots: HashMap<Target, Arc<Shot>>,
}

impl Publisher {
    pub(super) fn new() -> (Self, watch::Receiver<Arc<Bundle>>) {
        let empty = Bundle {
            rev: 0,
            state: "{}".into(),
            host: "home".into(),
            active: None,
            tab: Vec::new(),
            peek: None,
            shots: HashMap::new(),
            panes: HashSet::new(),
        };
        let (latest, receiver) = watch::channel(Arc::new(empty));
        let events = broadcast::channel(EVENTS).0;
        (
            Self { latest, events, said: String::new(), rev: 0, seq: 0, shots: HashMap::new() },
            receiver,
        )
    }

    /// Publish what changed, if anything did: a new revision for a new state,
    /// and the next number for a screen that is not the one it was.
    pub(super) fn publish(&mut self, cut: Cut) {
        let Cut { body, host, active, tab, peek, frames, panes } = cut;
        let said = Value::Object(body).to_string();
        let mut changed = said != self.said;
        if changed {
            self.rev += 1;
            self.said = said;
        }
        let mut shots = HashMap::new();
        for (target, frame) in frames {
            let kept = self.shots.get(&target).filter(|shot| same(&shot.frame, &frame)).cloned();
            let shot = kept.unwrap_or_else(|| {
                changed = true;
                let unseen = frame.is_none() && !self.shots.contains_key(&target);
                let seq = if unseen { 0 } else { self.seq + 1 };
                self.seq = self.seq.max(seq);
                Arc::new(Shot { seq, frame, screen: OnceLock::new() })
            });
            shots.insert(target, shot);
        }
        changed |= shots.len() != self.shots.len();
        if !changed {
            return;
        }
        self.shots = shots.clone();
        let state = format!(r#"{{"type":"state","rev":{},{}"#, self.rev, &self.said[1..]);
        let rev = self.rev;
        let bundle = Bundle { rev, state: state.into(), host, active, tab, peek, shots, panes };
        self.latest.send_replace(Arc::new(bundle));
        // With no browser there is nobody to wake.
        self.events.send(Event::Wake).ok();
    }

    pub(super) fn latest(&self) -> Arc<Bundle> {
        self.latest.borrow().clone()
    }

    pub(super) fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.events.subscribe()
    }

    pub(super) fn notice(&self, text: String) {
        // With no browser there is nobody to tell.
        self.events.send(Event::Notice(text.into())).ok();
    }
}

fn same(old: &Option<Arc<Frame>>, new: &Option<Arc<Frame>>) -> bool {
    match (old, new) {
        (Some(old), Some(new)) => Arc::ptr_eq(old, new),
        (None, None) => true,
        _ => false,
    }
}

/// What one browser has been sent, so that it is sent only what changes.
pub(super) struct Mirror {
    pub scope: Scope,
    rev: Option<u64>,
    seen: HashMap<Target, u64>,
    /// It was told there is no pane on show.
    vacant: bool,
}

impl Mirror {
    pub(super) fn new() -> Self {
        Self { scope: Scope::Tab, rev: None, seen: HashMap::new(), vacant: false }
    }

    /// The panes whose screens it watches: the one with the keyboard first,
    /// the rest of its tab where it watches the tab, and the one looked at.
    pub(super) fn targets(&self, bundle: &Bundle) -> Vec<Target> {
        let tab = bundle.tab.iter().filter(|_| self.scope == Scope::Tab);
        let mut targets: Vec<Target> = Vec::new();
        for target in bundle.active.iter().chain(tab).chain(&bundle.peek) {
            if !targets.contains(target) {
                targets.push(target.clone());
            }
        }
        targets
    }

    /// The messages that bring it up to a bundle: the state if it changed and
    /// then the screens, all of them when `full`.
    pub(super) async fn update(&mut self, bundle: &Bundle, full: bool) -> Result<Vec<Arc<str>>> {
        let mut messages = Vec::new();
        let fresh = full || self.rev != Some(bundle.rev);
        if fresh {
            messages.push(bundle.state.clone());
            self.rev = Some(bundle.rev);
        }
        if full {
            self.seen.clear();
        }
        let targets = self.targets(bundle);
        self.seen.retain(|target, _| targets.contains(target));
        match &bundle.active {
            None if full || !self.vacant => {
                messages.push(message(bundle.rev, &bundle.host, None, 0, "null").into());
                self.vacant = true;
            }
            None => {}
            Some(_) => self.vacant = false,
        }
        for target in targets {
            let Some(shot) = bundle.shots.get(&target) else {
                continue;
            };
            if self.seen.get(&target) != Some(&shot.seq) {
                let screen = screen(shot).await?;
                messages.push(
                    message(bundle.rev, &target.0, Some(&target.1), shot.seq, &screen).into(),
                );
                self.seen.insert(target, shot.seq);
            }
        }
        Ok(messages)
    }
}

/// A screen's JSON, encoded off the reactor the first time it is wanted.
async fn screen(shot: &Arc<Shot>) -> Result<Arc<str>> {
    if let Some(screen) = shot.screen.get() {
        return Ok(screen.clone());
    }
    let shot = shot.clone();
    let encoded = tokio::task::spawn_blocking(move || shot.screen()).await;
    encoded.map_err(|_| Failure::new(Code::Internal, "A screen could not be encoded"))
}

fn message(rev: u64, host: &str, pane: Option<&str>, seq: u64, screen: &str) -> String {
    let (host, pane) = (Value::from(host), pane.map_or(Value::Null, Value::from));
    format!(
        r#"{{"type":"frame","rev":{rev},"host":{host},"pane":{pane},"seq":{seq},"screen":{screen}}}"#
    )
}
