//! The actions a browser may ask of a host, by HTTP or by its socket alike:
//! each read exactly, checked against the window as it stands, and handed
//! to the host's server, or done here where it is the window's own.
use serde_json::Value;

use super::{
    commands::{self, Perform},
    decode::{Failure, Result, host, id, object, optional, tag, text},
    hosts,
    hub::Hub,
    layout,
};
use crate::model::{Action, Answer, Edit, Host, Session, Tab, View};

pub(super) enum Op {
    SelectSession(String),
    SelectTab { session: String, tab: String },
    CreateSession(Option<String>),
    CreateTab(String),
    Focus(String),
    Reveal(String),
    Zoom(String),
    ClosePane(String),
    CopyAll(String),
    Peek(Option<String>),
    Layout(layout::Op),
    Edit { session: String, tab: Option<String>, edit: Edit },
    PutHost { target: Option<String>, label: String, endpoints: Vec<String> },
    RemoveHost(String),
    Perform(Perform),
    Answer { call: String, answer: Answer },
    Reconnect,
}

pub(super) fn op(value: &Value) -> Result<Op> {
    let fields = |keys: &[&str]| object(value, keys);
    Ok(match tag(value, "op")? {
        "select_session" => Op::SelectSession(id(&fields(&["op", "session"])?["session"])?),
        "select_tab" => {
            let fields = fields(&["op", "session", "tab"])?;
            Op::SelectTab { session: id(&fields["session"])?, tab: id(&fields["tab"])? }
        }
        "create_session" => Op::CreateSession(optional(&fields(&["op", "name"])?["name"], text)?),
        "create_tab" => Op::CreateTab(id(&fields(&["op", "session"])?["session"])?),
        name @ ("focus" | "reveal" | "zoom" | "close_pane" | "copy_all") => {
            let pane = id(&fields(&["op", "pane"])?["pane"])?;
            match name {
                "focus" => Op::Focus(pane),
                "reveal" => Op::Reveal(pane),
                "zoom" => Op::Zoom(pane),
                "close_pane" => Op::ClosePane(pane),
                _ => Op::CopyAll(pane),
            }
        }
        "peek" => Op::Peek(optional(&fields(&["op", "pane"])?["pane"], id)?),
        "edit" => {
            let fields = fields(&["op", "session", "tab", "edit"])?;
            let (session, tab) = (id(&fields["session"])?, optional(&fields["tab"], id)?);
            Op::Edit { session, tab, edit: edit(&fields["edit"])? }
        }
        "put_host" => {
            let fields = fields(&["op", "target", "label", "endpoints"])?;
            let endpoints =
                fields["endpoints"].as_array().filter(|list| (1..=16).contains(&list.len()));
            let endpoints = endpoints.ok_or_else(|| Failure::bad("Expected 1 to 16 endpoints"))?;
            let endpoints = endpoints.iter().map(id).collect::<Result<_>>()?;
            let (target, label) = (optional(&fields["target"], host)?, id(&fields["label"])?);
            Op::PutHost { target, label, endpoints }
        }
        "remove_host" => Op::RemoveHost(host(&fields(&["op", "target"])?["target"])?),
        "perform" => Op::Perform(commands::perform_op(value)?),
        "answer" => {
            let fields = fields(&["op", "call", "answer"])?;
            Op::Answer {
                call: id(&fields["call"])?,
                answer: commands::answer_op(&fields["answer"])?,
            }
        }
        "reconnect" => fields(&["op"]).map(|_| Op::Reconnect)?,
        name => Op::Layout(layout::op(name, value)?),
    })
}

fn edit(value: &Value) -> Result<Edit> {
    match tag(value, "kind")? {
        "rename" => {
            let name = text(&object(value, &["kind", "name"])?["name"])?;
            match name.len() <= 256 {
                true => Ok(Edit::Rename(name)),
                false => Err(Failure::bad("That name is too long")),
            }
        }
        "move_before" => {
            Ok(Edit::MoveBefore(optional(&object(value, &["kind", "before"])?["before"], id)?))
        }
        "close" => object(value, &["kind"]).map(|_| Edit::Close),
        _ => Err(Failure::bad("Unknown edit")),
    }
}

/// Only the server on show: another that is there is a conflict.
pub(super) fn current(hub: &Hub, index: usize) -> Result<()> {
    match index == hub.current {
        true => Ok(()),
        false => Err(Failure::conflict("That host is not on show")),
    }
}

pub(super) fn session_of<'a>(view: &'a View, session: &str) -> Result<&'a Session> {
    view.sessions
        .iter()
        .find(|given| given.id == session)
        .ok_or_else(|| Failure::missing("session"))
}

pub(super) fn tab_of<'a>(view: &'a View, session: &str, tab: &str) -> Result<&'a Tab> {
    let tabs = &session_of(view, session)?.tabs;
    tabs.iter().find(|given| given.id == tab).ok_or_else(|| Failure::missing("tab"))
}

/// The tab on show, which has the pane on show in it.
pub(super) fn shown<'a>(hub: &'a Hub, index: usize, pane: &str) -> Result<&'a Tab> {
    current(hub, index)?;
    let view = &hub.servers[index].view;
    view.find(pane).ok_or_else(|| Failure::missing("pane"))?;
    let tab = view.current_tab().filter(|tab| tab.panes.iter().any(|given| given.id == pane));
    tab.ok_or_else(|| Failure::conflict("That pane is not on show"))
}

pub(super) fn dispatch(hub: &mut Hub, index: usize, op: Op) -> Result<()> {
    let view = &hub.servers[index].view;
    let exists = |pane: &str| view.find(pane).map(drop).ok_or_else(|| Failure::missing("pane"));
    match op {
        Op::SelectSession(session) => {
            session_of(view, &session)?;
            hosts::switch(hub, index, Action::SelectSession(session))
        }
        Op::SelectTab { session, tab } => {
            tab_of(view, &session, &tab)?;
            hosts::switch(hub, index, Action::SelectTab { session, tab })
        }
        Op::CreateSession(name) => hosts::switch(hub, index, Action::CreateSession(name)),
        Op::CreateTab(session) => {
            session_of(view, &session)?;
            current(hub, index)?;
            if view.selected_session.as_ref() != Some(&session) {
                return Err(Failure::conflict("That session is not on show"));
            }
            hub.send(index, Action::CreateTab(session))
        }
        Op::Focus(pane) => {
            shown(hub, index, &pane)?;
            hub.send(index, Action::FocusPane { pane: pane.clone() })?;
            hosts::focus(hub, index, &pane);
            Ok(())
        }
        Op::Reveal(pane) => hosts::reveal(hub, index, &pane),
        Op::Peek(Some(pane)) => {
            exists(&pane)?;
            hosts::peek(hub, index, pane);
            Ok(())
        }
        Op::Peek(None) => {
            if hub.peek.as_ref().is_some_and(|(host, _)| *host == hub.servers[index].key) {
                hosts::unpeek(hub);
            }
            Ok(())
        }
        Op::Zoom(pane) | Op::ClosePane(pane) if exists(&pane).is_err() => {
            Err(Failure::missing("pane"))
        }
        Op::Zoom(pane) => current(hub, index).and_then(|()| hub.send(index, Action::Zoom { pane })),
        Op::ClosePane(pane) => {
            current(hub, index).and_then(|()| hub.send(index, Action::ClosePane { pane }))
        }
        Op::CopyAll(pane) => {
            exists(&pane)?;
            let key = hub.servers[index].key.clone();
            if hub.copying.contains_key(&key) {
                return Err(Failure::conflict("All of a pane is being copied already"));
            }
            hub.send(index, Action::CopyAll { pane: pane.clone() })?;
            hub.copying.insert(key, pane);
            Ok(())
        }
        Op::Layout(op) => layout::dispatch(hub, index, op),
        Op::Edit { session, tab, edit } => {
            let siblings: Vec<&str> = match &tab {
                Some(tab) => {
                    tab_of(view, &session, tab)?;
                    session_of(view, &session)?.tabs.iter().map(|tab| tab.id.as_str()).collect()
                }
                None => {
                    session_of(view, &session)?;
                    view.sessions.iter().map(|session| session.id.as_str()).collect()
                }
            };
            if let Edit::MoveBefore(Some(before)) = &edit
                && !siblings.contains(&before.as_str())
            {
                return Err(Failure::missing("place to move it before"));
            }
            hub.send(index, Action::Edit { session, tab, edit })
        }
        Op::PutHost { target, label, endpoints } => {
            let id = match target {
                Some(target) => editable(hub, index, &target)?,
                None => home(index)?,
            };
            hub.send(0, Action::PutHost(Host { id, label, endpoints, source: String::new() }))
        }
        Op::RemoveHost(target) => {
            let id = editable(hub, index, &target)?;
            hub.send(0, Action::RemoveHost(id))
        }
        Op::Perform(perform) => commands::perform(hub, index, perform),
        Op::Answer { call, answer } => commands::answer(hub, index, &call, answer),
        Op::Reconnect => hub.send(index, Action::Reconnect),
    }
}

fn home(index: usize) -> Result<String> {
    match index {
        0 => Ok(String::new()),
        _ => Err(Failure::bad("Hosts are changed through home")),
    }
}

/// The underlying ID of a host home's list keeps itself, which it may change.
fn editable(hub: &Hub, index: usize, target: &str) -> Result<String> {
    home(index)?;
    let server = &hub.servers[hub.index(target)?];
    let fixed = server.key == "home" || !server.host.source.is_empty() || server.host.id.is_empty();
    match fixed {
        true => Err(Failure::conflict("That host cannot be changed here")),
        false => Ok(server.host.id.clone()),
    }
}
