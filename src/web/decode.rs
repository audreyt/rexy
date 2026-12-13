//! Exact readers for the JSON the bridge accepts: every field required, no key
//! more, numbers checked before they are narrowed. And the six messages a
//! browser may send, of which HTTP takes one.
use serde_json::{Map, Value};

use super::{actions, input, requests};
use crate::{model::Size, terminal::Request};

/// Why something asked of the bridge was not done, as browsers are told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Code {
    BadRequest,
    Unauthorized,
    NotFound,
    NotReady,
    Disconnected,
    Conflict,
    TooLarge,
    Busy,
    Internal,
}

impl Code {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::BadRequest => "bad_request",
            Self::Unauthorized => "unauthorized",
            Self::NotFound => "not_found",
            Self::NotReady => "not_ready",
            Self::Disconnected => "disconnected",
            Self::Conflict => "conflict",
            Self::TooLarge => "too_large",
            Self::Busy => "busy",
            Self::Internal => "internal",
        }
    }
}

#[derive(Debug, PartialEq)]
pub(super) struct Failure {
    pub code: Code,
    pub message: String,
}

impl Failure {
    pub(super) fn new(code: Code, message: impl Into<String>) -> Self {
        Self { code, message: message.into() }
    }

    pub(super) fn bad(message: impl Into<String>) -> Self {
        Self::new(Code::BadRequest, message)
    }

    pub(super) fn missing(what: &str) -> Self {
        Self::new(Code::NotFound, format!("No such {what}"))
    }

    pub(super) fn conflict(message: impl Into<String>) -> Self {
        Self::new(Code::Conflict, message)
    }

    /// What `Client::try_send` refused with, in its own words.
    pub(super) fn refused(error: String) -> Self {
        let gone = error.starts_with("Disconnected") || error.contains("closed");
        Self::new(if gone { Code::Disconnected } else { Code::Busy }, error)
    }
}

pub(super) type Result<T> = std::result::Result<T, Failure>;

/// The largest integer JavaScript holds exactly.
pub(super) const MAX_SAFE: u64 = (1 << 53) - 1;

/// An object with exactly these keys, each of them there.
pub(super) fn object<'a>(value: &'a Value, keys: &[&str]) -> Result<&'a Map<String, Value>> {
    let map = value.as_object().ok_or_else(|| Failure::bad("Expected an object"))?;
    let known = map.keys().all(|key| keys.contains(&key.as_str()));
    if map.len() != keys.len() || !known {
        return Err(Failure::bad(format!("Expected exactly the fields {}", keys.join(", "))));
    }
    Ok(map)
}

/// The string naming which shape an object is, under `field`.
pub(super) fn tag<'a>(value: &'a Value, field: &str) -> Result<&'a str> {
    value.get(field).and_then(Value::as_str).ok_or_else(|| Failure::bad(format!("Missing {field}")))
}

pub(super) fn text(value: &Value) -> Result<String> {
    value.as_str().map(str::to_owned).ok_or_else(|| Failure::bad("Expected a string"))
}

/// An opaque name: not empty, at most 512 bytes, with no control characters.
pub(super) fn id(value: &Value) -> Result<String> {
    let id = text(value)?;
    match is_id(&id) {
        true => Ok(id),
        false => Err(Failure::bad("Malformed ID")),
    }
}

pub(super) fn is_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 512 && !id.chars().any(char::is_control)
}

/// Null, or what `read` reads.
pub(super) fn optional<T>(value: &Value, read: impl Fn(&Value) -> Result<T>) -> Result<Option<T>> {
    match value {
        Value::Null => Ok(None),
        value => read(value).map(Some),
    }
}

pub(super) fn flag(value: &Value) -> Result<bool> {
    value.as_bool().ok_or_else(|| Failure::bad("Expected a boolean"))
}

/// An integer from `least` to `most`, never a number with a fraction.
pub(super) fn whole(value: &Value, least: i64, most: i64) -> Result<i64> {
    let number = value.as_i64().filter(|n| (least..=most).contains(n));
    number.ok_or_else(|| Failure::bad(format!("Expected an integer from {least} to {most}")))
}

pub(super) fn safe(value: &Value) -> Result<u64> {
    let number = value.as_u64().filter(|n| *n <= MAX_SAFE);
    number.ok_or_else(|| Failure::bad("Expected a safe integer"))
}

/// A request's number, which its browser chose: positive and safe.
pub(super) fn rid(value: &Value) -> Result<u64> {
    safe(value).and_then(|n| if n > 0 { Ok(n) } else { Err(Failure::bad("Expected a request ID")) })
}

pub(super) fn number(value: &Value) -> Result<f64> {
    let number = value.as_f64().filter(|n| n.is_finite());
    number.ok_or_else(|| Failure::bad("Expected a finite number"))
}

/// A fixed number of finite numbers.
pub(super) fn numbers<const N: usize>(value: &Value) -> Result<[f64; N]> {
    let items = value.as_array().filter(|items| items.len() == N);
    let items = items.ok_or_else(|| Failure::bad(format!("Expected {N} numbers")))?;
    let mut numbers = [0.0; N];
    for (number, item) in numbers.iter_mut().zip(items) {
        *number = self::number(item)?;
    }
    Ok(numbers)
}

/// The key a connection goes by: `home`, or `h` and a number.
pub(super) fn host(value: &Value) -> Result<String> {
    let host = text(value)?;
    match is_host(&host) {
        true => Ok(host),
        false => Err(Failure::bad("Malformed host")),
    }
}

pub(super) fn is_host(host: &str) -> bool {
    let number = host.strip_prefix('h').filter(|n| !n.starts_with('0') && !n.is_empty());
    host == "home" || number.is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()))
}

/// One of these words.
pub(super) fn literal(value: &Value, words: &[&'static str]) -> Result<&'static str> {
    let word = value.as_str().and_then(|given| words.iter().find(|word| **word == given));
    word.copied().ok_or_else(|| Failure::bad(format!("Expected one of {}", words.join(", "))))
}

/// How much of a browser's connection a subscription follows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Scope {
    Active,
    Tab,
}

pub(super) enum Inbound {
    Subscribe { id: u64, scope: Scope, take: bool },
    Ping { id: u64 },
    Command(Command),
}

/// Something for a host to do, which HTTP and sockets ask alike.
pub(super) struct Command {
    pub id: u64,
    pub host: String,
    pub body: Body,
}

pub(super) enum Body {
    Input { pane: String, stroke: input::Stroke },
    Resize { pane: String, size: Size },
    Action(actions::Op),
    Request { pane: String, request: Request },
}

/// One message from a socket. A failure carries the request's ID where it had a good one.
pub(super) fn inbound(text: &str) -> std::result::Result<Inbound, (Option<u64>, Failure)> {
    let value: Value =
        serde_json::from_str(text).map_err(|_| (None, Failure::bad("Malformed JSON")))?;
    let id = value.get("id").and_then(|id| rid(id).ok());
    message(&value).map_err(|failure| (id, failure))
}

fn message(value: &Value) -> Result<Inbound> {
    Ok(match tag(value, "type")? {
        "subscribe" => {
            let fields = object(value, &["type", "id", "scope", "takeSize"])?;
            let scope = match literal(&fields["scope"], &["active", "tab"])? {
                "active" => Scope::Active,
                _ => Scope::Tab,
            };
            Inbound::Subscribe { id: rid(&fields["id"])?, scope, take: flag(&fields["takeSize"])? }
        }
        "ping" => Inbound::Ping { id: rid(&object(value, &["type", "id"])?["id"])? },
        _ => Inbound::Command(command(value)?),
    })
}

fn command(value: &Value) -> Result<Command> {
    let (fields, body) = match tag(value, "type")? {
        "input" => {
            let fields = object(value, &["type", "id", "host", "pane", "input"])?;
            let stroke = input::stroke(&fields["input"])?;
            (fields, Body::Input { pane: id(&fields["pane"])?, stroke })
        }
        "resize" => {
            let keys = ["type", "id", "host", "pane", "cols", "rows", "cellWidth", "cellHeight"];
            let fields = object(value, &keys)?;
            (fields, Body::Resize { pane: id(&fields["pane"])?, size: input::size(fields)? })
        }
        "action" => {
            let fields = object(value, &["type", "id", "host", "action"])?;
            (fields, Body::Action(actions::op(&fields["action"])?))
        }
        "terminal_request" => {
            let fields = object(value, &["type", "id", "host", "pane", "request"])?;
            let request = requests::request(&fields["request"])?;
            (fields, Body::Request { pane: id(&fields["pane"])?, request })
        }
        _ => return Err(Failure::bad("Unknown message type")),
    };
    Ok(Command { id: rid(&fields["id"])?, host: host(&fields["host"])?, body })
}

/// What `POST /api/action` takes: one action message, and nothing else.
pub(super) fn action(body: &[u8]) -> Result<Command> {
    let value: Value = serde_json::from_slice(body).map_err(|_| Failure::bad("Malformed JSON"))?;
    match tag(&value, "type")? {
        "action" => command(&value),
        _ => Err(Failure::bad("Expected an action message")),
    }
}
