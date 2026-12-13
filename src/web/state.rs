//! The window as browsers are shown it: every server, its sessions, tabs and
//! panes with where they lie, what is on show, and the questions waiting.
use serde_json::{Map, Value, json};

use super::{catalog, events, hosts::Server, hub::Hub};
use crate::model::{Activity, Border, Float, Pane, Session, Tab, Wait};

/// All of the state message but its type and revision.
pub(super) fn state(hub: &Hub) -> Map<String, Value> {
    let server = &hub.servers[hub.current];
    let view = &server.view;
    let session = view.session();
    let tab = session.and(view.current_tab());
    let active = json!({
        "host": server.key,
        "session": session.map(|session| &session.id),
        "tab": tab.map(|tab| &tab.id),
        "pane": tab.and(hub.focus.as_ref()),
    });
    let peek = hub.peek.as_ref().map(|(host, pane)| json!({"host": host, "pane": pane}));
    let hosts: Vec<Value> =
        hub.servers.iter().enumerate().map(|(at, s)| host(hub, at, s)).collect();
    let mut state = Map::new();
    state.insert("active".into(), active);
    state.insert("peek".into(), peek.into());
    state.insert("sizeOwner".into(), hub.size_owner.into());
    state.insert("hosts".into(), hosts.into());
    state.insert("questions".into(), hub.questions.iter().map(events::question).collect());
    state.insert("theme".into(), catalog::theme(hub.theme.as_ref()));
    state.insert("keymap".into(), catalog::keymap(hub.servers[0].view.keymap.as_deref()));
    state
}

fn host(hub: &Hub, at: usize, server: &Server) -> Value {
    let view = &server.view;
    let sessions: Vec<Value> = view.sessions.iter().map(|s| session(hub, &server.key, s)).collect();
    json!({
        "id": server.key,
        "label": server.host.label,
        "editable": at > 0 && server.host.source.is_empty(),
        "connected": view.connected,
        "status": view.status,
        "selectedSession": view.selected_session,
        "selectedTab": view.selected_session.as_ref().and(view.selected_tab.as_ref()),
        "sessions": sessions,
    })
}

fn session(hub: &Hub, key: &str, session: &Session) -> Value {
    let tabs: Vec<Value> = session.tabs.iter().map(|t| tab(hub, key, t)).collect();
    json!({"id": session.id, "name": session.name, "active": session.active, "tabs": tabs})
}

fn tab(hub: &Hub, key: &str, tab: &Tab) -> Value {
    let panes = |panes: &[Pane]| panes.iter().map(|p| pane(hub, key, p)).collect::<Vec<_>>();
    json!({
        "id": tab.id,
        "name": tab.name(),
        "label": tab.label,
        "focus": tab.focus,
        "zoomed": tab.zoomed,
        "idle": tab.idle(),
        "panes": panes(&tab.panes),
        "hidden": panes(&tab.hidden),
        "borders": tab.borders.iter().map(border).collect::<Vec<_>>(),
        "floats": tab.floats.iter().map(float).collect::<Vec<_>>(),
    })
}

fn pane(hub: &Hub, key: &str, pane: &Pane) -> Value {
    let rang = hub.rung.contains(&(key.to_owned(), pane.id.clone()));
    let activity =
        if rang && pane.activity < Activity::Rang { Activity::Rang } else { pane.activity };
    json!({
        "id": pane.id,
        "title": pane.title,
        "label": pane.label,
        "program": pane.program.name(),
        "agent": pane.program.agent(),
        "activity": activity_name(activity),
        "message": pane.message,
        "task": pane.task,
        "progress": pane.along(),
        "status": pane.status,
        "owner": pane.owner,
        "idle": pane.idle,
        "rect": [pane.x, pane.y, pane.width, pane.height],
        "float": pane.float,
    })
}

pub(super) fn activity_name(activity: Activity) -> &'static str {
    match activity {
        Activity::Idle => "idle",
        Activity::Working => "working",
        Activity::Rang => "rang",
        Activity::Done => "done",
        Activity::Error => "error",
        Activity::Blocked(Wait::Input) => "input",
        Activity::Blocked(Wait::Question) => "question",
        Activity::Blocked(Wait::SignIn) => "sign_in",
        Activity::Blocked(Wait::Approval) => "approval",
    }
}

fn border(border: &Border) -> Value {
    json!({
        "before": border.before,
        "after": border.after,
        "upright": border.upright,
        "room": border.room,
        "at": border.at,
        "float": border.float,
    })
}

fn float(float: &Float) -> Value {
    json!({"id": float.id, "bounds": float.bounds, "away": float.away})
}
