//! How a browser rearranges the tab on show: splitting and moving panes,
//! dragging borders, and floating layers over the layout or back into it.
use serde_json::Value;

use super::{
    actions::{current, shown, tab_of},
    decode::{Failure, Result, id, literal, numbers, object, optional, safe},
    hosts,
    hub::Hub,
};
use crate::model::{Action, Border, Float, Pane};

pub(super) enum Op {
    Split { pane: String, toward: [f32; 2] },
    Move { pane: String, toward: [f32; 2] },
    FocusDirection { pane: String, toward: [f32; 2] },
    ResizeDirection { pane: String, toward: [f32; 2] },
    MovePane { pane: String, tab: Option<String> },
    Balance { session: String, tab: String },
    NewFloat { session: String, tab: String },
    Divide { session: String, tab: String, border: usize, ratio: f32 },
    ToggleFloat(String),
    ToggleFloats(String),
    Place { session: String, tab: String, layer: String, bounds: [f32; 4] },
}

/// A step one way along x or y.
pub(super) fn toward(value: &Value) -> Result<[f32; 2]> {
    Ok(match literal(value, &["left", "right", "up", "down"])? {
        "left" => [-1.0, 0.0],
        "right" => [1.0, 0.0],
        "up" => [0.0, -1.0],
        _ => [0.0, 1.0],
    })
}

pub(super) fn op(name: &str, value: &Value) -> Result<Op> {
    let fields = |keys: &[&str]| object(value, keys);
    let tab = |keys: &[&str]| {
        let fields = fields(keys)?;
        Ok::<_, Failure>((fields, id(&fields["session"])?, id(&fields["tab"])?))
    };
    Ok(match name {
        "split" | "move" | "focus_direction" | "resize_direction" => {
            let fields = fields(&["op", "pane", "direction"])?;
            let (pane, toward) = (id(&fields["pane"])?, toward(&fields["direction"])?);
            match name {
                "split" => Op::Split { pane, toward },
                "move" => Op::Move { pane, toward },
                "focus_direction" => Op::FocusDirection { pane, toward },
                _ => Op::ResizeDirection { pane, toward },
            }
        }
        "move_pane" => {
            let fields = fields(&["op", "pane", "tab"])?;
            Op::MovePane { pane: id(&fields["pane"])?, tab: optional(&fields["tab"], id)? }
        }
        "balance" => {
            tab(&["op", "session", "tab"]).map(|(_, session, tab)| Op::Balance { session, tab })?
        }
        "new_float" => {
            tab(&["op", "session", "tab"]).map(|(_, session, tab)| Op::NewFloat { session, tab })?
        }
        "divide" => {
            let (fields, session, tab) = tab(&["op", "session", "tab", "border", "ratio"])?;
            let border = usize::try_from(safe(&fields["border"])?).unwrap_or(usize::MAX);
            let ratio = super::decode::number(&fields["ratio"])?;
            if !(f64::from(Border::LEAST)..=f64::from(Border::MOST)).contains(&ratio) {
                return Err(Failure::bad("A border goes from 5% to 95% of its room"));
            }
            Op::Divide { session, tab, border, ratio: ratio as f32 }
        }
        "toggle_float" => Op::ToggleFloat(id(&fields(&["op", "pane"])?["pane"])?),
        "toggle_floats" => Op::ToggleFloats(id(&fields(&["op", "pane"])?["pane"])?),
        "place" => {
            let (fields, session, tab) = tab(&["op", "session", "tab", "layer", "bounds"])?;
            let [x, y, width, height] = numbers::<4>(&fields["bounds"])?;
            let least = f64::from(Border::LEAST);
            let inside = x >= 0.0 && y >= 0.0 && x + width <= 1.0 && y + height <= 1.0;
            if !inside || width < least || height < least {
                return Err(Failure::bad("A layer lies within its tab, and is not too small"));
            }
            let bounds = [x as f32, y as f32, width as f32, height as f32];
            Op::Place { session, tab, layer: id(&fields["layer"])?, bounds }
        }
        _ => return Err(Failure::bad("Unknown action")),
    })
}

pub(super) fn dispatch(hub: &mut Hub, index: usize, op: Op) -> Result<()> {
    let nothing = || Failure::conflict("There is nothing that way");
    let action = match op {
        Op::Split { pane, toward } => {
            shown(hub, index, &pane)?;
            Action::Split { pane, toward }
        }
        Op::Move { pane, toward } => {
            let with =
                shown(hub, index, &pane)?.beside(&pane, toward).ok_or_else(nothing)?.id.clone();
            Action::Swap { pane, with }
        }
        Op::FocusDirection { pane, toward } => {
            let with =
                shown(hub, index, &pane)?.beside(&pane, toward).ok_or_else(nothing)?.id.clone();
            hub.send(index, Action::FocusPane { pane: with.clone() })?;
            hosts::focus(hub, index, &with);
            return Ok(());
        }
        Op::ResizeDirection { pane, toward } => {
            let division = shown(hub, index, &pane)?.nudged(&pane, toward).ok_or_else(nothing)?;
            Action::Divide(vec![division])
        }
        Op::MovePane { pane, tab } => {
            current(hub, index)?;
            let view = &hub.servers[index].view;
            let (session, _, _) = view.find(&pane).ok_or_else(|| Failure::missing("pane"))?;
            if let Some(tab) = &tab
                && !session.tabs.iter().any(|given| given.id == *tab)
            {
                let elsewhere = view.every_tab().any(|(_, given)| given.id == *tab);
                return Err(if elsewhere {
                    Failure::conflict("A pane moves only within its session")
                } else {
                    Failure::missing("tab")
                });
            }
            Action::MovePane { pane, tab }
        }
        Op::Balance { session, tab } => {
            current(hub, index)?;
            let divisions = tab_of(&hub.servers[index].view, &session, &tab)?.balanced();
            if divisions.is_empty() {
                return Err(Failure::conflict("The panes are as even as they go"));
            }
            Action::Divide(divisions)
        }
        Op::NewFloat { session, tab } => {
            current(hub, index)?;
            let bounds =
                Float::first(tab_of(&hub.servers[index].view, &session, &tab)?.floats.len());
            Action::NewFloat { session, tab, bounds }
        }
        Op::Divide { session, tab, border, ratio } => {
            current(hub, index)?;
            let tab = tab_of(&hub.servers[index].view, &session, &tab)?;
            let border = tab.borders.get(border).ok_or_else(|| Failure::missing("border"))?;
            Action::Divide(vec![border.moved(ratio)])
        }
        Op::ToggleFloat(pane) => floated(hub, index, &pane)?,
        Op::ToggleFloats(pane) => layers(hub, index, &pane)?,
        Op::Place { session, tab, layer, bounds } => {
            current(hub, index)?;
            let floats = &tab_of(&hub.servers[index].view, &session, &tab)?.floats;
            if !floats.iter().any(|float| float.id == layer) {
                return Err(Failure::missing("layer"));
            }
            Action::Place { session, layer, bounds }
        }
    };
    hub.send(index, action)
}

fn selected(hub: &Hub, index: usize) -> Result<String> {
    let session = hub.servers[index].view.selected_session.clone();
    session.ok_or_else(|| Failure::conflict("No session is on show"))
}

/// A pane of the layout floats over it, but for the last one there. One that
/// floats goes back into it beside the largest pane there, or with none there
/// is given all of the tab.
fn floated(hub: &Hub, index: usize, pane: &str) -> Result<Action> {
    let tab = shown(hub, index, pane)?;
    let held =
        tab.every().find(|given| given.id == pane).ok_or_else(|| Failure::missing("pane"))?;
    let room = |pane: &&Pane| pane.width * pane.height;
    let largest = tab.tiled().min_by(|a, b| room(b).total_cmp(&room(a)));
    Ok(match (&held.float, largest) {
        (None, _) if tab.tiled().nth(1).is_none() => {
            return Err(Failure::conflict("It is the last pane of the layout"));
        }
        (None, _) => {
            Action::Float { pane: pane.to_owned(), bounds: Float::first(tab.floats.len()) }
        }
        (Some(_), Some(beside)) => {
            Action::Dock { pane: pane.to_owned(), beside: beside.id.clone() }
        }
        (Some(layer), None) => Action::Place {
            session: selected(hub, index)?,
            layer: layer.clone(),
            bounds: [0.0, 0.0, 1.0, 1.0],
        },
    })
}

/// With no layer, a new one. From a pane that floats, the layers on show are
/// put away, where that leaves a pane on show; from another, those put away
/// come back for the pane in front of the frontmost.
fn layers(hub: &Hub, index: usize, pane: &str) -> Result<Action> {
    let tab = shown(hub, index, pane)?;
    let session = selected(hub, index)?;
    if tab.floats.is_empty() {
        return Ok(Action::NewFloat { session, tab: tab.id.clone(), bounds: Float::first(0) });
    }
    let ids =
        |away: bool| tab.floats.iter().filter(|f| f.away == away).map(|f| f.id.clone()).collect();
    let floating = tab.panes.iter().any(|given| given.id == pane && given.float.is_some());
    if floating {
        tab.tiled().next().ok_or_else(|| Failure::conflict("That would leave no pane on show"))?;
        return Ok(Action::Stow { session, layers: ids(false), back: None });
    }
    let front = tab.floats.last().and_then(|front| tab.fore(front));
    let held = front.ok_or_else(|| Failure::conflict("No layer has a pane to bring back"))?;
    Ok(Action::Stow { session, layers: ids(true), back: Some(held.id.clone()) })
}
