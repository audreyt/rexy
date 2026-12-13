//! What one snapshot tells once: calls to pass between servers, what this
//! window is asked to do, questions for the user, failures, bells and copied
//! text. Each is handled here as it arrives, then the rest of the view kept.
use std::sync::Arc;

use serde_json::{Value, json};

use super::{commands, hosts, hub::Hub};
use crate::{
    model::{Action, Called, Question, View},
    terminal::Copied,
};

/// A question one of the servers is waiting on an answer to.
pub(super) struct Pending {
    pub host: String,
    pub question: Arc<Question>,
}

pub(super) fn toast(host: Option<&str>, pane: Option<&str>, level: &str, message: &str) -> String {
    let toast =
        json!({"type": "toast", "host": host, "pane": pane, "level": level, "message": message});
    toast.to_string()
}

pub(super) fn copied(host: &str, pane: &str, source: &str, text: &str) -> String {
    json!({"type": "copied", "host": host, "pane": pane, "source": source, "text": text})
        .to_string()
}

pub(super) fn absorb(hub: &mut Hub, index: usize, mut view: View) {
    let key = hub.servers[index].key.clone();
    let current = index == hub.current;
    relay(hub, index);
    for asked in std::mem::take(&mut view.asked) {
        commands::asked(hub, index, &view, asked);
    }
    for question in view.questions.drain(..) {
        let known = hub.questions.iter().any(|p| p.host == key && p.question.call == question.call);
        if !known {
            hub.questions.push(Pending { host: key.clone(), question });
        }
    }
    for call in view.settled.drain(..) {
        hub.questions.retain(|pending| pending.host != key || pending.question.call != call);
    }
    if let Some(error) = view.error.take() {
        hub.notice(toast(Some(&key), None, "error", &error));
    }
    for pane in view.rang.drain() {
        hub.notice(toast(Some(&key), Some(&pane), "info", "Bell"));
        if !(current && hub.focus.as_ref() == Some(&pane)) {
            hub.rung.insert((key.clone(), pane));
        }
    }
    if let Some(made) = view.made.take().filter(|_| current) {
        hub.focus = Some(made);
    }
    if let Some((pane, text)) = view.copied.take()
        && current
        && hub.focus.as_ref() == Some(&pane)
    {
        hub.notice(copied(&key, &pane, "program", &text));
    }
    if let Some(text) = view.output.take()
        && let Some(pane) = hub.copying.remove(&key)
    {
        hub.notice(copied(&key, &pane, "all", text.trim_end()));
    }
    // Where a path is, and a file to open: the browser asks after neither.
    (view.found, view.opened) = (None, None);
    if !view.connected {
        hosts::purge(hub, &key);
    }
    if index == 0 {
        hosts::listed(hub, &view);
    }
    if index == hub.current {
        shown(hub, index, &view);
    }
    hub.servers[index].view = view;
    if index == hub.current {
        hosts::refocus(hub);
    }
    drain_copies(hub, index);
}

/// Have the server on show show a session, if it shows none: home the one it
/// was asked to show first, once, where there is that one.
fn shown(hub: &mut Hub, index: usize, view: &View) {
    let Some(first) = view.unshown() else {
        return;
    };
    let requested = (index == 0).then(|| hub.requested.take()).flatten();
    let action = match requested {
        Some(id) if view.sessions.iter().any(|session| session.id == id) => {
            Action::SelectSession(id)
        }
        Some(_) => {
            hub.notice(toast(
                Some("home"),
                None,
                "warning",
                "Session ID not found. Opening as usual.",
            ));
            first
        }
        None => first,
    };
    if let Err(failure) = hub.send(index, action) {
        hub.notice(toast(Some(&hub.servers[index].key), None, "error", &failure.message));
    }
}

/// Pass on calls: those home's actions make on another server, and what came
/// of them back to home. A call to no server is refused, and only home calls.
fn relay(hub: &mut Hub, index: usize) {
    let (calls, called) = hub.servers[index].client.relays();
    let mut back = if index > 0 { called } else { Vec::new() };
    for call in calls.into_iter().filter(|_| index == 0) {
        let server = hub.servers.iter().skip(1).find(|server| server.host.label == call.server);
        let sent = match server {
            Some(server) => server.client.try_send(Action::Call(call.clone())),
            None => Err(format!("No server is called {}", call.server)),
        };
        if let Err(message) = sent {
            back.push(Called { call: call.call, answer: Err(["refused".into(), message]) });
        }
    }
    for called in back {
        if let Err(error) = hub.send(0, Action::Called(called)) {
            hub.notice(toast(Some("home"), None, "error", &error.message));
        }
    }
}

/// Hand on what the terminals on show have copied, and one looked at from
/// elsewhere, and one all of whose output is being copied.
fn drain_copies(hub: &mut Hub, index: usize) {
    let server = &hub.servers[index];
    let mut panes: Vec<&str> = Vec::new();
    if index == hub.current
        && let Some(tab) = server.view.current_tab()
    {
        panes.extend(tab.panes.iter().map(|pane| pane.id.as_str()));
    }
    let peeked = hub.peek.as_ref().filter(|(host, _)| *host == server.key);
    panes.extend(peeked.map(|(_, pane)| pane.as_str()));
    panes.extend(hub.copying.get(&server.key).map(String::as_str));
    panes.dedup();
    let mut notices = Vec::new();
    for pane in panes {
        let Ok(terminal) = server.client.terminal(pane) else {
            continue;
        };
        for copy in terminal.copied() {
            let (source, text) = match &copy {
                Copied::Clipboard(text) => ("clipboard", text),
                Copied::Selection(text) => ("selection", text),
            };
            notices.push(copied(&server.key, pane, source, text));
        }
    }
    notices.into_iter().for_each(|notice| hub.notice(notice));
}

/// A question as browsers are shown it.
pub(super) fn question(pending: &Pending) -> Value {
    let question = &pending.question;
    let choice = |choice: &crate::model::Choice| {
        json!({
            "id": choice.id, "title": choice.title, "under": choice.under,
            "detail": choice.detail, "chosen": choice.chosen, "icon": choice.icon,
        })
    };
    let choices =
        question.choices.as_ref().map(|choices| choices.iter().map(choice).collect::<Vec<_>>());
    json!({
        "host": pending.host, "call": question.call, "title": question.title,
        "hint": question.hint, "value": question.value, "confirm": question.confirm,
        "choices": choices, "several": question.several, "other": question.other,
    })
}
