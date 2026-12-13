//! The servers the window shows, home first and then those home lists, each
//! by a key no browser can mistake for another: and which of them is on show,
//! which pane has the keyboard, and which one is looked at from elsewhere.
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use url::Url;

use super::{
    decode::{Failure, Result},
    hub::Hub,
};
use crate::{
    backend::Client,
    model::{Action, Host, View},
    terminal::{Mark, Notify, Request},
    ui::commands,
};

pub(super) struct Server {
    /// What browsers know it by: `home`, or `h` and a number never given before.
    pub key: String,
    pub host: Host,
    pub client: Client,
    /// It has changed since its last snapshot.
    pub dirty: Arc<AtomicBool>,
    /// Its last snapshot, less what was told once.
    pub view: View,
}

/// What home goes by: this computer, or the machine its endpoint names.
pub(super) fn home_label(endpoint: &str) -> String {
    if endpoint.starts_with("unix:") || endpoint.starts_with('/') {
        return "This Computer".into();
    }
    let named = Url::parse(endpoint).ok().and_then(|url| url.host_str().map(str::to_owned));
    let named = named.unwrap_or_else(|| endpoint.split(':').next().unwrap_or_default().to_owned());
    let kept: String =
        named.chars().filter(|c| c.is_alphanumeric() || ".-".contains(*c)).take(64).collect();
    if kept.is_empty() { "Home".into() } else { kept }
}

impl Hub {
    /// Connect to a server: its wakes mark it, and wake the hub, without waiting.
    pub(super) fn connect(&self, host: Host, key: String, home: bool) -> Server {
        let dirty = Arc::new(AtomicBool::new(true));
        let (marked, bell) = (dirty.clone(), self.bell.clone());
        let wake: Notify = Arc::new(move || {
            marked.store(true, Ordering::Release);
            bell.notify_one();
        });
        let herald = if home { self.herald.clone() } else { self.herald.of(&host.label) };
        let keymap = home.then(commands::request);
        let client =
            Client::spawn(host.endpoints.clone(), wake, herald, keymap, self.colors.clone());
        self.bell.notify_one();
        Server { key, host, client, dirty, view: View::default() }
    }

    /// Have a server's snapshot taken on the hub's next pass.
    pub(super) fn wake(&self, index: usize) {
        self.servers[index].dirty.store(true, Ordering::Release);
        self.bell.notify_one();
    }
}

/// Which of the old connections each listed host keeps, each at most once:
/// one with the same label and endpoints in the same order.
pub(super) fn reuse(old: &[(String, Vec<String>)], listed: &[Host]) -> Vec<Option<usize>> {
    let mut taken = vec![false; old.len()];
    let mut kept = |host: &Host| {
        let same = |(at, (label, endpoints)): &(usize, &(String, Vec<String>))| {
            !taken[*at] && *label == host.label && *endpoints == host.endpoints
        };
        let at = old.iter().enumerate().find(same)?.0;
        taken[at] = true;
        Some(at)
    };
    listed.iter().map(&mut kept).collect()
}

/// Follow home's list of other servers as it changes: what is looked at and
/// selected ends where it was, connections that still fit are kept, new
/// ones are made, and the server on show stays on show while it is listed.
pub(super) fn listed(hub: &mut Hub, view: &View) {
    if !view.connected || view.hosts == hub.listed {
        return;
    }
    unpeek(hub);
    if let Some(focus) = &hub.focus
        && let Ok(terminal) = hub.servers[hub.current].client.terminal(focus)
    {
        terminal.ask(Request::Mark(Mark::End));
    }
    let current = &hub.servers[hub.current];
    let (current_id, current_key) = (current.host.id.clone(), current.key.clone());
    let mut old: Vec<Option<Server>> = hub.servers.drain(1..).map(Some).collect();
    let pairs: Vec<_> =
        old.iter().flatten().map(|s| (s.host.label.clone(), s.host.endpoints.clone())).collect();
    for (host, reused) in view.hosts.iter().zip(reuse(&pairs, &view.hosts)) {
        let server = match reused.and_then(|at| old[at].take()) {
            Some(mut server) => {
                server.host = host.clone();
                server
            }
            None => {
                hub.next_key += 1;
                hub.connect(host.clone(), format!("h{}", hub.next_key), false)
            }
        };
        hub.servers.push(server);
    }
    for server in old.into_iter().flatten() {
        purge(hub, &server.key);
        drop(tokio::task::spawn_blocking(move || drop(server)));
    }
    let by_id = |s: &Server| !current_id.is_empty() && s.host.id == current_id && s.key != "home";
    let found = hub.servers.iter().position(by_id).or_else(|| hub.index(&current_key).ok());
    if found != Some(hub.current) {
        hub.focus = None;
    }
    hub.current = found.unwrap_or(0);
    hub.listed = view.hosts.clone();
}

/// Forget all that was kept for a connection that is gone.
pub(super) fn purge(hub: &mut Hub, key: &str) {
    hub.questions.retain(|pending| pending.host != key);
    hub.copying.remove(key);
    hub.rung.retain(|(host, _)| host != key);
}

/// Show another server, beginning with what it is to show. The server left
/// keeps its programs running, and nothing of it stays looked at.
pub(super) fn switch(hub: &mut Hub, to: usize, first: Action) -> Result<()> {
    hub.send(to, first)?;
    if to != hub.current {
        let from = hub.current;
        hub.servers[from].client.leave();
        unpeek(hub);
        hub.focus = None;
        hub.current = to;
        hub.wake(from);
        hub.wake(to);
    }
    Ok(())
}

/// Show a pane of a server's, whatever tab it is in, with the keyboard.
pub(super) fn reveal(hub: &mut Hub, index: usize, pane: &str) -> Result<()> {
    let place = hub.servers[index].client.place(pane);
    let (session, tab) = place.ok_or_else(|| Failure::missing("pane"))?;
    switch(hub, index, Action::SelectTab { session, tab })?;
    hub.send(index, Action::Reveal { pane: pane.to_owned() })?;
    focus(hub, index, pane);
    unpeek(hub);
    Ok(())
}

/// Give a pane of the server on show the keyboard here, and hear its bell no more.
pub(super) fn focus(hub: &mut Hub, index: usize, pane: &str) {
    hub.focus = Some(pane.to_owned());
    let key = hub.servers[index].key.clone();
    hub.rung.remove(&(key, pane.to_owned()));
    hub.wake(index);
}

/// Look at a pane of a server's from wherever the window is.
pub(super) fn peek(hub: &mut Hub, index: usize, pane: String) {
    if hub.peek.as_ref().is_some_and(|(host, _)| *host != hub.servers[index].key) {
        unpeek(hub);
    }
    hub.servers[index].client.peek(Some(&pane));
    hub.peek = Some((hub.servers[index].key.clone(), pane));
    hub.wake(index);
}

pub(super) fn unpeek(hub: &mut Hub) {
    if let Some((host, _)) = hub.peek.take()
        && let Ok(index) = hub.index(&host)
    {
        hub.servers[index].client.peek(None);
        hub.wake(index);
    }
}

/// Keep the keyboard on a pane of the tab on show: where it was while that
/// is there, or else the tab's own front pane.
pub(super) fn refocus(hub: &mut Hub) {
    let Some(tab) = hub.servers[hub.current].view.current_tab() else {
        hub.focus = None;
        return;
    };
    let kept =
        hub.focus.as_ref().is_some_and(|focus| tab.panes.iter().any(|pane| pane.id == *focus));
    if !kept {
        hub.focus = tab.front().map(|pane| pane.id.clone());
    }
}
