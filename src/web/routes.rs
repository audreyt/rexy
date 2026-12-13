//! Which answer a request gets. What lies under `/api/` or is `/ws` is
//! protected, known by its path alone: its credentials are checked before
//! anything else of it is read, then its origin, then its size.
use std::{
    net::SocketAddr,
    sync::{Arc, atomic::Ordering},
    time::{Duration, Instant},
};

use serde_json::{Value, json};
use tokio::{net::TcpStream, sync::OwnedSemaphorePermit};

use super::{
    MAX_MESSAGE_BYTES, MAX_UPLOAD_BYTES, Shared, assets, auth,
    decode::{self, Code, Failure, Result},
    http::{self, Head},
    hub::{self, Command},
    media,
    response::{self, Body, JSON, Reply},
    socket,
};

const JSON_TIME: Duration = Duration::from_secs(10);
const PAIR_BYTES: u64 = 4096;
const POSTURES: [&str; 4] = ["cover", "unfolded", "tabletop", "desktop"];
const THEMES: [&str; 3] = ["dark", "amoled", "light"];

enum Flow {
    Reply(Reply),
    /// A socket to take the connection over, with its accept key and its slot.
    Upgrade(Head, String, OwnedSemaphorePermit),
}

pub(super) async fn serve(
    mut stream: TcpStream,
    peer: SocketAddr,
    shared: Arc<Shared>,
    _slot: OwnedSemaphorePermit,
) {
    // A listener on [::] meets IPv4 peers as mapped IPv6 addresses.
    let loopback = peer.ip().to_canonical().is_loopback();
    let flow = match http::read_head(&mut stream).await {
        Ok(head) => route(&mut stream, head, &shared, loopback).await,
        Err(failure) => Err(failure),
    };
    let reply = match flow {
        Ok(Flow::Upgrade(head, accept, slot)) => {
            return socket::run(stream, head, accept, shared, slot).await;
        }
        Ok(Flow::Reply(reply)) => reply,
        Err(failure) => Reply::failure(&failure),
    };
    // The connection closes either way: one that would not take its answer is done with.
    reply.write(&mut stream).await;
}

async fn route(
    stream: &mut TcpStream,
    head: Head,
    shared: &Shared,
    loopback: bool,
) -> Result<Flow> {
    let authority = auth::authority(&head)?.to_owned();
    let path = head.path.as_str();
    if path == "/ws" || (path.starts_with("/api/") && path != "/api/auth") {
        return guarded(stream, head, shared, loopback).await;
    }
    public(stream, head, shared, (&authority, loopback)).await.map(Flow::Reply)
}

async fn guarded(
    stream: &mut TcpStream,
    mut head: Head,
    shared: &Shared,
    loopback: bool,
) -> Result<Flow> {
    let proof = auth::check(&head, &shared.secret)?;
    let socket = head.path == "/ws";
    let needed = (socket && !proof.bearer) || (head.method == "POST" && head.has("sec-fetch-"));
    auth::same_origin(&head, loopback, needed)?;
    let cap = match (head.method.as_str(), head.path.as_str()) {
        ("POST", "/api/action") => MAX_MESSAGE_BYTES,
        ("GET", _) | ("POST", "/api/handoff") => 0,
        _ => MAX_UPLOAD_BYTES,
    };
    sized(&head, cap)?;
    let reply = match (head.method.as_str(), head.path.as_str()) {
        ("GET", "/api/state") => {
            bare(&head)?;
            Reply::new(200, Some(JSON), Body::Shared(shared.latest.borrow().state.clone()))
        }
        ("GET", "/api/routes") => {
            bare(&head)?;
            let routes: Vec<Value> = shared.routes.iter().map(|route| route.json()).collect();
            Reply::json(200, &json!({"routes": routes}))
        }
        ("POST", "/api/handoff") => {
            bare(&head)?;
            let pass = shared.passes.issue(Instant::now());
            let pass = pass.map_err(|_| Failure::new(Code::Internal, "Cannot draw a pass"))?;
            Reply::json(200, &json!({"pass": pass}))
        }
        ("POST", "/api/action") => action(stream, &mut head, shared).await?,
        ("POST", "/api/upload") => media::upload(stream, &mut head, shared).await?,
        ("GET", "/ws") => {
            if head.query.is_some() {
                return Err(Failure::bad("The socket takes no query"));
            }
            let accept = socket::accept(&head)?;
            let slot = shared.peers.clone().try_acquire_owned();
            let slot =
                slot.map_err(|_| Failure::new(Code::Busy, "Too many browsers are connected"))?;
            return Ok(Flow::Upgrade(head, accept, slot));
        }
        ("GET", path) if path.starts_with("/api/picture/") => {
            bare(&head)?;
            media::picture(path, shared)?
        }
        _ => return Err(Failure::missing("route")),
    };
    Ok(Flow::Reply(reply))
}

/// Whether a request's declared body fits what its route takes: a GET none.
fn sized(head: &Head, cap: usize) -> Result<()> {
    let declared = head.length.unwrap_or(0);
    let too_large = || Failure::new(Code::TooLarge, "The request is too large");
    match head.method.as_str() {
        "GET" if declared > MAX_UPLOAD_BYTES as u64 => Err(too_large()),
        "GET" if declared > 0 => Err(Failure::bad("A GET carries no body")),
        _ if declared > cap as u64 => Err(too_large()),
        _ => Ok(()),
    }
}

/// No query, and nothing sent after the head.
fn bare(head: &Head) -> Result<()> {
    match head.query.is_none() && head.tail.is_empty() {
        true => Ok(()),
        false => Err(Failure::bad("Expected no query and no body")),
    }
}

/// Whether a body is of this media type, which for JSON may say it is UTF-8.
pub(super) fn media_type(head: &Head, base: &str) -> Result<()> {
    let given = head.field("content-type")?.unwrap_or_default();
    let mut parts = given.split(';').map(|part| part.trim_matches([' ', '\t']));
    let based = parts.next().is_some_and(|given| given.eq_ignore_ascii_case(base));
    let charset = |part: &str| base.ends_with("json") && part.eq_ignore_ascii_case("charset=utf-8");
    let fine = based && parts.next().is_none_or(|part| charset(part) && parts.next().is_none());
    if fine { Ok(()) } else { Err(Failure::bad("Unsupported media type")) }
}

/// The values of exactly these query keys, each given once.
pub(super) fn query(raw: Option<&str>, keys: &[&str]) -> Result<Vec<String>> {
    let pairs = pairs(raw.unwrap_or_default())?;
    let known = pairs.iter().all(|(key, _)| keys.contains(&key.as_str()));
    if pairs.len() != keys.len() || !known {
        return Err(Failure::bad(format!("Expected the query keys {}", keys.join(", "))));
    }
    let value = |key: &&str| pairs.iter().find(|(given, _)| given == key).map(|(_, v)| v.clone());
    Ok(keys.iter().filter_map(value).collect())
}

/// Each key and value of a query decoded once, where no key is repeated.
fn pairs(raw: &str) -> Result<Vec<(String, String)>> {
    let mut pairs: Vec<(String, String)> = Vec::new();
    for pair in raw.split('&') {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        let (key, value) = (http::decoded(key)?, http::decoded(value)?);
        if pairs.iter().any(|(given, _)| *given == key) {
            return Err(Failure::bad("A query key is repeated"));
        }
        pairs.push((key, value));
    }
    Ok(pairs)
}

async fn action(stream: &mut TcpStream, head: &mut Head, shared: &Shared) -> Result<Reply> {
    media_type(head, "application/json")?;
    if head.query.is_some() {
        return Err(Failure::bad("Actions take no query"));
    }
    let length = head.length.unwrap_or(0) as usize;
    let command = decode::action(&http::body(stream, head, length, JSON_TIME).await?)?;
    let id = command.id;
    hub::ask(&shared.hub, |reply| Command::Dispatch { peer: None, command, reply }).await??;
    Ok(Reply::json(202, &json!({"ok": true, "id": id})))
}

async fn public(
    stream: &mut TcpStream,
    mut head: Head,
    shared: &Shared,
    (authority, loopback): (&str, bool),
) -> Result<Reply> {
    if (head.method.as_str(), head.path.as_str()) == ("POST", "/api/auth") {
        return pair(stream, &mut head, shared, loopback).await;
    }
    if head.method != "GET" {
        return Err(Failure::missing("route"));
    }
    sized(&head, 0)?;
    if !head.tail.is_empty() {
        return Err(Failure::bad("Bytes follow the request"));
    }
    match (head.path.as_str(), head.query.as_deref()) {
        ("/", Some(query)) => {
            if let Some(reply) = bootstrap(query, shared)? {
                return Ok(reply);
            }
        }
        (_, Some(_)) => return Err(Failure::bad("Files take no query")),
        _ => {}
    }
    let (kind, bytes) = assets::get(&head.path).ok_or_else(|| Failure::missing("file"))?;
    let reply = Reply::new(200, Some(kind), Body::Static(bytes)).public();
    match kind.starts_with("text/html") {
        true => {
            let policy = response::policy(authority, &shared.routes);
            Ok(reply.header("Content-Security-Policy", policy))
        }
        false => Ok(reply),
    }
}

/// The pairing link, opened once: it trades its token for the session cookie,
/// keeping only what the page is to look like. A page with no token is the page.
fn bootstrap(query: &str, shared: &Shared) -> Result<Option<Reply>> {
    let Ok(pairs) = pairs(query) else {
        return Ok(None);
    };
    let Some((_, token)) = pairs.iter().find(|(key, _)| key == "token") else {
        return Ok(None);
    };
    let used = || shared.exchanged.swap(true, Ordering::AcqRel);
    if !shared.secret.matches(token) || used() {
        return Err(Failure::new(Code::Unauthorized, "That pairing link cannot be used"));
    }
    let kept = |key: &str, values: &[&str]| {
        let value =
            pairs.iter().find(|(given, value)| given == key && values.contains(&value.as_str()));
        value.map(|(_, value)| format!("{key}={value}"))
    };
    let kept: Vec<String> =
        [kept("posture", &POSTURES), kept("theme", &THEMES)].into_iter().flatten().collect();
    let location = if kept.is_empty() { "/".to_owned() } else { format!("/?{}", kept.join("&")) };
    let reply = Reply::new(303, None, Body::Empty).header("Location", location);
    Ok(Some(reply.header("Set-Cookie", shared.secret.cookie())))
}

async fn pair(
    stream: &mut TcpStream,
    head: &mut Head,
    shared: &Shared,
    loopback: bool,
) -> Result<Reply> {
    auth::same_origin(head, loopback, head.has("sec-fetch-"))?;
    media_type(head, "application/json")?;
    if head.query.is_some() {
        return Err(Failure::bad("Pairing takes no query"));
    }
    let length = head.length.unwrap_or(0);
    if length > PAIR_BYTES {
        return Err(Failure::new(Code::TooLarge, "The request is too large"));
    }
    let body = http::body(stream, head, length as usize, JSON_TIME).await?;
    let value: Value = serde_json::from_slice(&body).map_err(|_| Failure::bad("Malformed JSON"))?;
    // A page that came from another of the bridge's addresses pairs with its pass.
    if let Ok(fields) = decode::object(&value, &["pass"]) {
        if !shared.passes.redeem(&decode::text(&fields["pass"])?, Instant::now()) {
            return Err(Failure::new(Code::Unauthorized, "That pass has been used or has expired"));
        }
    } else {
        let token = decode::text(&decode::object(&value, &["token"])?["token"])?;
        if !shared.secret.matches(&token) {
            return Err(Failure::new(Code::Unauthorized, "That is not the bridge's token"));
        }
    }
    Ok(Reply::json(200, &json!({"ok": true})).header("Set-Cookie", shared.secret.cookie()))
}
