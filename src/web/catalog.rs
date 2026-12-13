//! What a browser may do and by which keys, and the colours terminals are
//! given: home's keymap and the Ghostty theme, as browsers are shown them.
//! Nothing of either passes through unread.
use serde_json::{Value, json};

use super::decode::is_id;
use crate::ui::commands::{self, COMMANDS};

/// The theme with its colours checked: each `#rrggbb` or null, the palette
/// sorted by index. Null where there is no colour at all.
pub(super) fn theme(theme: Option<&Value>) -> Value {
    let Some(theme) = theme else {
        return Value::Null;
    };
    let hex = |value: &Value| value.as_str().filter(|color| hexed(color)).map(str::to_owned);
    let (background, foreground, cursor) =
        (hex(&theme["background"]), hex(&theme["foreground"]), hex(&theme["cursor"]));
    let entry = |value: &Value| {
        let (index, color) = value.as_str()?.split_once('=')?;
        let index: u8 = index.parse().ok().filter(|_| index.bytes().all(|b| b.is_ascii_digit()))?;
        hexed(color).then(|| (index, format!("{index}={color}")))
    };
    let mut palette: Vec<(u8, String)> = items(&theme["palette"]).filter_map(entry).collect();
    palette.sort_by_key(|(index, _)| *index);
    palette.dedup_by_key(|(index, _)| *index);
    if background.is_none() && foreground.is_none() && cursor.is_none() && palette.is_empty() {
        return Value::Null;
    }
    let palette: Vec<String> = palette.into_iter().map(|(_, entry)| entry).collect();
    json!({"background": background, "foreground": foreground, "cursor": cursor, "palette": palette})
}

fn hexed(color: &str) -> bool {
    let digits = color.strip_prefix('#');
    digits.is_some_and(|digits| digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn items(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

fn names(value: &Value) -> Vec<String> {
    items(value).filter_map(Value::as_str).map(str::to_owned).collect()
}

/// Home's keymap, or before it answers the keys this client asks it with.
/// The commands are those of this client's a browser can do too.
pub(super) fn keymap(reply: Option<&Value>) -> Value {
    let command = |(name, title, repeats): &commands::Command| json!({"name": name, "title": title, "repeats": repeats});
    let browsers = COMMANDS.iter().filter(|(name, ..)| *name != commands::REMOTE);
    let commands: Vec<Value> = browsers.map(command).collect();
    let (actions, bindings, modes) = match reply {
        Some(reply) => {
            let bindings: Vec<Value> = items(&reply["bindings"]).filter_map(binding).collect();
            let modes: Vec<Value> = items(&reply["modes"]).filter_map(mode).collect();
            (items(&reply["actions"]).filter_map(action).collect(), bindings, modes)
        }
        None => own(),
    };
    json!({"commands": commands, "actions": actions, "bindings": bindings, "modes": modes})
}

/// This client's own bindings, tried last first as a server lists them, and
/// the modes they name.
fn own() -> (Vec<Value>, Vec<Value>, Vec<Value>) {
    let defaults = commands::request();
    let mut bindings: Vec<Value> =
        items(&defaults["defaults"][0]["bindings"]).filter_map(binding).collect();
    bindings.reverse();
    let mut named: Vec<String> =
        bindings.iter().filter_map(|b| b["mode"].as_str().map(str::to_owned)).collect();
    named.sort();
    named.dedup();
    let modes =
        named.into_iter().map(|name| json!({"name": name, "exclusive": false, "blocked": []}));
    (Vec::new(), bindings, modes.collect())
}

fn action(action: &Value) -> Option<Value> {
    let name = action["name"].as_str().filter(|name| is_id(name))?;
    let title = action["title"].as_str().unwrap_or_default();
    Some(json!({"name": name, "title": title, "repeats": action["repeats"] == true}))
}

fn binding(bound: &Value) -> Option<Value> {
    let keys = names(&bound["keys"]);
    let args = if bound["args"].is_object() { bound["args"].clone() } else { Value::Null };
    let name = commands::named(bound["action"].as_str()?, &args);
    let mode = bound["mode"].as_str().filter(|mode| is_id(mode));
    (!keys.is_empty() && is_id(&name))
        .then(|| json!({"keys": keys, "mode": mode, "action": name, "args": args}))
}

fn mode(mode: &Value) -> Option<Value> {
    let name = mode["name"].as_str().filter(|name| is_id(name))?;
    let blocked: Vec<Vec<String>> = items(&mode["blocked"]).map(names).collect();
    Some(json!({"name": name, "exclusive": mode["exclusive"] == true, "blocked": blocked}))
}

/// The names of the server's own actions home offers, which a browser may
/// have done: not this client's, which a browser does itself.
pub(super) fn served(reply: Option<&Value>) -> impl Iterator<Item = &str> {
    let actions = reply.into_iter().flat_map(|reply| items(&reply["actions"]));
    let theirs = actions.filter(|action| action["kind"] != "client");
    theirs.filter_map(|action| action["name"].as_str())
}
