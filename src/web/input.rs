//! What a browser types, points and resizes, checked and turned into the
//! actions a pane's server takes. Nothing here is a raw byte for the terminal.
use serde_json::{Map, Value};

use super::{
    decode::{Code, Failure, Result, flag, literal, object, optional, tag, text, whole},
    hub::Hub,
};
use crate::model::{Action, SHIFT, Size};

pub(super) enum Stroke {
    Text(String),
    Paste(String),
    Key {
        key: String,
        code: String,
        modifiers: u8,
        pressed: bool,
        repeat: bool,
        served: Option<Vec<String>>,
    },
    Mouse {
        kind: &'static str,
        x: u16,
        y: u16,
        button: Option<&'static str>,
        modifiers: u8,
    },
    Wheel {
        x: u16,
        y: u16,
        lines: i32,
    },
    Focus(bool),
}

pub(super) fn stroke(value: &Value) -> Result<Stroke> {
    let cell = |value: &Value| whole(value, 0, i64::from(u16::MAX)).map(|n| n as u16);
    let modifiers = |value: &Value| whole(value, 0, 15).map(|n| n as u8);
    Ok(match tag(value, "kind")? {
        kind @ ("text" | "paste") => {
            let text = text(&object(value, &["kind", "text"])?["text"])?;
            match (text.is_empty(), kind) {
                (true, _) => return Err(Failure::bad("Nothing to type")),
                (false, "text") => Stroke::Text(text),
                (false, _) => Stroke::Paste(text),
            }
        }
        "key" => {
            let keys = ["kind", "key", "code", "modifiers", "pressed", "repeat", "served"];
            let fields = object(value, &keys)?;
            let code = text(&fields["code"])?;
            let (pressed, repeat) = (flag(&fields["pressed"])?, flag(&fields["repeat"])?);
            if !key_code(&code) || (repeat && !pressed) {
                return Err(Failure::bad("Malformed key"));
            }
            let key = text(&fields["key"])?;
            let served = optional(&fields["served"], served)?;
            let modifiers = modifiers(&fields["modifiers"])?;
            Stroke::Key { key, code, modifiers, pressed, repeat, served }
        }
        "mouse" => {
            let fields = object(value, &["kind", "event", "x", "y", "button", "modifiers"])?;
            let kind = literal(&fields["event"], &["press", "release", "motion"])?;
            let button = optional(&fields["button"], |b| literal(b, &["left", "middle", "right"]))?;
            if button.is_none() && kind != "motion" {
                return Err(Failure::bad("A press or a release is of a button"));
            }
            let (x, y) = (cell(&fields["x"])?, cell(&fields["y"])?);
            Stroke::Mouse { kind, x, y, button, modifiers: modifiers(&fields["modifiers"])? }
        }
        "wheel" => {
            let fields = object(value, &["kind", "x", "y", "lines"])?;
            let lines = whole(&fields["lines"], -1, 1).ok().filter(|lines| *lines != 0);
            let lines = lines.ok_or_else(|| Failure::bad("A wheel moves one line up or down"))?;
            Stroke::Wheel { x: cell(&fields["x"])?, y: cell(&fields["y"])?, lines: lines as i32 }
        }
        "focus" => Stroke::Focus(flag(&object(value, &["kind", "gained"])?["gained"])?),
        _ => return Err(Failure::bad("Unknown input kind")),
    })
}

/// The keys of a sequence a forwarded key ends, as Rex spells them.
fn served(value: &Value) -> Result<Vec<String>> {
    let keys = value.as_array().filter(|keys| keys.len() <= 16);
    let keys = keys.ok_or_else(|| Failure::bad("Expected at most 16 keys"))?;
    let key = |key: &Value| text(key).ok().filter(|key| key.len() <= 128);
    keys.iter().map(|k| key(k).ok_or_else(|| Failure::bad("Malformed served key"))).collect()
}

/// Whether a physical key's code is one Rex knows, as `key_c` or `arrow_left`.
pub(super) fn key_code(code: &str) -> bool {
    const NAMED: [&str; 30] = [
        "arrow_down",
        "arrow_left",
        "arrow_right",
        "arrow_up",
        "escape",
        "tab",
        "backspace",
        "enter",
        "space",
        "insert",
        "delete",
        "home",
        "end",
        "page_up",
        "page_down",
        "copy",
        "cut",
        "paste",
        "semicolon",
        "comma",
        "backslash",
        "slash",
        "bracket_left",
        "bracket_right",
        "backquote",
        "minus",
        "period",
        "equal",
        "quote",
        "intl_backslash",
    ];
    let one = |rest: Option<&str>, low: u8, high: u8| matches!(rest.map(str::as_bytes), Some([byte]) if (low..=high).contains(byte));
    let function = code.strip_prefix('f').is_some_and(|number| {
        let digits = !number.is_empty() && number.len() <= 2 && !number.starts_with('0');
        digits
            && number.bytes().all(|b| b.is_ascii_digit())
            && number.parse().is_ok_and(|n: u8| n <= 25)
    });
    let sided = code.rsplit_once('_').is_some_and(|(key, side)| {
        matches!(key, "shift" | "control" | "alt" | "meta") && matches!(side, "left" | "right")
    });
    NAMED.contains(&code)
        || one(code.strip_prefix("digit_"), b'0', b'9')
        || one(code.strip_prefix("key_"), b'a', b'z')
        || function
        || sided
}

pub(super) fn size(fields: &Map<String, Value>) -> Result<Size> {
    let side = |key: &str| whole(&fields[key], 1, i64::from(u16::MAX)).map(|n| n as u16);
    Ok(Size {
        cols: whole(&fields["cols"], 2, 1000)? as u16,
        rows: whole(&fields["rows"], 1, 1000)? as u16,
        cell_width: side("cellWidth")?,
        cell_height: side("cellHeight")?,
    })
}

/// The action a stroke comes to, in a pane whose screen is so many columns
/// and rows, and tracks the mouse or not.
pub(super) fn action(
    pane: String,
    stroke: Stroke,
    screen: Option<(u16, u16, bool)>,
) -> Result<Action> {
    let within = |x: u16, y: u16| match screen {
        Some((cols, rows, tracking)) if x < cols && y < rows => Ok(tracking),
        Some(_) => Err(Failure::bad("That is outside the screen")),
        None => Err(Failure::new(Code::NotReady, "The pane has no screen yet")),
    };
    Ok(match stroke {
        Stroke::Text(text) => Action::Text { pane, text },
        Stroke::Paste(text) => Action::Paste { pane, text },
        Stroke::Key { key, code, modifiers, pressed, repeat, served } => {
            Action::Key { pane, key, code, modifiers, pressed, repeat, served }
        }
        Stroke::Mouse { kind, x, y, button, modifiers } => {
            let tracking = within(x, y)?;
            let modifiers = if tracking { modifiers & !SHIFT } else { modifiers };
            Action::Mouse { pane, kind, x, y, button, modifiers }
        }
        Stroke::Wheel { x, y, lines } => {
            within(x, y)?;
            Action::Wheel { pane, x, y, lines }
        }
        Stroke::Focus(gained) => Action::Focus { pane, gained },
    })
}

/// Send a stroke to a pane on show, or the one looked at from elsewhere.
pub(super) fn send(hub: &mut Hub, index: usize, pane: String, stroke: Stroke) -> Result<()> {
    let server = &hub.servers[index];
    let shown = index == hub.current
        && server.view.current_tab().is_some_and(|tab| tab.panes.iter().any(|p| p.id == pane));
    let peeked =
        hub.peek.as_ref().is_some_and(|(host, peeked)| *host == server.key && *peeked == pane);
    let (_, _, found) = server.view.find(&pane).ok_or_else(|| Failure::missing("pane"))?;
    if !shown && !peeked {
        return Err(Failure::conflict("That pane is not on show"));
    }
    let screen = found.frame.as_ref().map(|frame| (frame.cols, frame.rows, frame.mouse_tracking));
    hub.send(index, action(pane, stroke, screen)?)
}
