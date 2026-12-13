use super::*;
use std::{net::SocketAddr, time::Instant};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};

pub(super) const TOKEN: &str = "pixel-fold.secret_~1";

/// A bridge on loopback whose home is a socket nobody listens on.
pub(super) async fn bridge() -> (SocketAddr, Arc<Shared>) {
    let options = Options {
        listen: "127.0.0.1:0".parse().unwrap(),
        token: None,
        endpoint: "unix:/nonexistent/rexy-web-test.sock".into(),
        session: None,
        qr: false,
    };
    let secret = auth::Secret::new(TOKEN.into()).unwrap();
    let (runner, shared) = hub::start(&options, secret, watch::channel(None).1);
    tokio::spawn(runner.run());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let serving = shared.clone();
    tokio::spawn(async move {
        let slots = Arc::new(Semaphore::new(CONNECTIONS));
        loop {
            let (stream, peer) = listener.accept().await.unwrap();
            let slot = slots.clone().acquire_owned().await.unwrap();
            tokio::spawn(routes::serve(stream, peer, serving.clone(), slot));
        }
    });
    (address, shared)
}

/// The status, head and body of the answer to one raw request.
pub(super) async fn exchange(address: SocketAddr, request: &str) -> (u16, String, Vec<u8>) {
    let mut stream = TcpStream::connect(address).await.unwrap();
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).await.unwrap();
    let end = answer.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
    let head = String::from_utf8(answer[..end].to_vec()).unwrap();
    (head[9..12].parse().unwrap(), head, answer[end..].to_vec())
}

pub(super) fn get(path: &str, extra: &str) -> String {
    format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\n{extra}\r\n")
}

fn head(text: &str) -> decode::Result<http::Head> {
    http::parse(text.as_bytes(), Vec::new())
}

#[test]
fn malformed_heads_are_refused() {
    let bad = [
        "GET / HTTP/1.1\nHost: a\r\n\r\n",
        "GET / HTTP/1.1\r\nHost: a\r\nX: a\rb\r\n\r\n",
        "GET http://a/ HTTP/1.1\r\nHost: a\r\n\r\n",
        "GET /#x HTTP/1.1\r\nHost: a\r\n\r\n",
        "GET / HTTP/1.0\r\nHost: a\r\n\r\n",
        "GET / HTTP/1.1\r\n\r\n",
        "GET / HTTP/1.1\r\nHost: a\r\nHost: b\r\n\r\n",
        "GET / HTTP/1.1\r\nHost: u@a\r\n\r\n",
        "GET / HTTP/1.1\r\nHost: a\r\n folded\r\n\r\n",
        "GET / HTTP/1.1\r\nHost: a\r\nBad : x\r\n\r\n",
        "GET /%zz HTTP/1.1\r\nHost: a\r\n\r\n",
        "GET /%ff HTTP/1.1\r\nHost: a\r\n\r\n",
        "POST /api/auth HTTP/1.1\r\nHost: a\r\n\r\n",
        "POST / HTTP/1.1\r\nHost: a\r\nContent-Length: 1\r\nContent-Length: 1\r\n\r\n",
        "POST / HTTP/1.1\r\nHost: a\r\nContent-Length: -1\r\n\r\n",
        "POST / HTTP/1.1\r\nHost: a\r\nContent-Length: 1\r\nTransfer-Encoding: chunked\r\n\r\n",
        "GET / HTTP/1.1\r\nHost: a\r\nExpect: 100-continue\r\n\r\n",
    ];
    for text in bad {
        assert_eq!(head(text).err().map(|f| f.code), Some(decode::Code::BadRequest), "{text:?}");
    }
    let huge =
        head("POST / HTTP/1.1\r\nHost: a\r\nContent-Length: 99999999999999999999999\r\n\r\n");
    assert_eq!(huge.unwrap().length, Some(u64::MAX));
}

#[tokio::test]
async fn what_follows_the_head_is_kept() {
    let (mut near, mut far) = tokio::io::duplex(64);
    far.write_all(b"GET /ws?x HTTP/1.1\r\nhost:  a \r\n\r\nFRAME").await.unwrap();
    let head = http::read_head(&mut near).await.unwrap();
    assert_eq!((head.path.as_str(), head.query.as_deref()), ("/ws", Some("x")));
    assert_eq!((head.field("host").unwrap(), head.tail.as_slice()), (Some("a"), &b"FRAME"[..]));
}

#[test]
fn secrets_compare_every_byte_and_the_length() {
    let secret = auth::Secret::new(TOKEN.into()).unwrap();
    assert!(secret.matches(TOKEN));
    for wrong in [
        "xixel-fold.secret_~1",
        "pixel-fold.secret_~2",
        "pixel-fold.secret_~",
        "pixel-fold.secret_~12",
        "",
    ] {
        assert!(!secret.matches(wrong), "{wrong}");
    }
    assert!(auth::Secret::new("has space".into()).is_err());
    assert!(auth::Secret::new("a".repeat(65)).is_err());
}

#[test]
fn passes_pair_once_and_lapse() {
    let (passes, now) = (auth::Passes::default(), Instant::now());
    let pass = passes.issue(now).unwrap();
    assert!(!passes.redeem(TOKEN, now));
    assert!(passes.redeem(&pass, now) && !passes.redeem(&pass, now));
    let old = passes.issue(now).unwrap();
    assert!(!passes.redeem(&old, now + Duration::from_secs(31 * 24 * 60 * 60)));
    let first = passes.issue(now).unwrap();
    for _ in 0..16 {
        passes.issue(now).unwrap();
    }
    assert!(!passes.redeem(&first, now));
}

#[test]
fn the_page_may_ask_whether_the_bridge_answers_at_its_other_routes() {
    let routes = [
        reach::Route { kind: "lan", origin: "http://192.168.0.20:7420".into() },
        reach::Route { kind: "warp", origin: "http://[2606:4700:cf1:1000::2]:7420".into() },
    ];
    let policy = response::policy("192.168.0.10:7420", &routes);
    assert!(policy.contains(
        "connect-src 'self' ws://192.168.0.10:7420 wss://192.168.0.10:7420 http://192.168.0.20:7420;"
    ));
    let policy = response::policy("[2606:4700:cf1:1000::2]:7420", &routes);
    assert!(policy.contains("connect-src 'self' http://192.168.0.20:7420;"));
}

#[test]
fn only_the_exact_cookie_counts_and_never_twice() {
    assert_eq!(auth::cookie("a=1; rexy_session=abc;b=2").unwrap(), Some("abc"));
    assert_eq!(auth::cookie("xrexy_session=abc; rexy_sessions=d").unwrap(), None);
    assert!(auth::cookie("rexy_session=a; rexy_session=a").is_err());
    assert!(auth::cookie("rexy_session=\"a\"").is_err());
}

#[tokio::test]
async fn protected_routes_want_credentials_before_anything_else() {
    let (address, _) = bridge().await;
    let upload = "POST /api/upload?host=home HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 999999999\r\n\r\n";
    for request in [get("/api/state", ""), get("/ws", ""), get("/api/nothing", ""), upload.into()] {
        let (status, _, body) = exchange(address, &request).await;
        assert_eq!(status, 401, "{request}");
        let error: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(error["error"]["code"], "unauthorized");
    }
    let wrong = get("/api/state", "Authorization: Bearer nope\r\n");
    assert_eq!(exchange(address, &wrong).await.0, 401);
}

#[tokio::test]
async fn state_is_the_state_message_and_never_cached() {
    let (address, _) = bridge().await;
    let request = get("/api/state", &format!("Authorization: Bearer {TOKEN}\r\n"));
    let (status, head, body) = exchange(address, &request).await;
    assert_eq!(status, 200);
    assert!(head.contains("Cache-Control: no-store\r\n") && head.contains("Connection: close\r\n"));
    let state: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        (state["type"].as_str(), state["hosts"][0]["id"].as_str()),
        (Some("state"), Some("home"))
    );
    let cross =
        get("/api/state", &format!("Cookie: rexy_session={TOKEN}\r\nOrigin: http://evil.test\r\n"));
    assert_eq!(exchange(address, &cross).await.0, 401);
    let same =
        get("/api/state", &format!("Cookie: rexy_session={TOKEN}\r\nOrigin: http://127.0.0.1\r\n"));
    assert_eq!(exchange(address, &same).await.0, 200);
}

#[tokio::test]
async fn sizes_are_checked_against_the_route() {
    let (address, _) = bridge().await;
    let bearer = format!("Authorization: Bearer {TOKEN}\r\n");
    let over = format!(
        "POST /api/upload?host=home&pane=p&name=a HTTP/1.1\r\nHost: 127.0.0.1\r\n{bearer}Content-Length: 16777217\r\n\r\n"
    );
    assert_eq!(exchange(address, &over).await.0, 413);
    let action = format!(
        "POST /api/action HTTP/1.1\r\nHost: 127.0.0.1\r\n{bearer}Content-Length: 65537\r\n\r\n"
    );
    assert_eq!(exchange(address, &action).await.0, 413);
    assert_eq!(
        exchange(address, &get("/api/state", &format!("{bearer}Content-Length: 2\r\n"))).await.0,
        400
    );
}

#[tokio::test]
async fn pairing_trades_the_token_for_a_cookie() {
    let (address, _) = bridge().await;
    let body = format!(r#"{{"token":"{TOKEN}"}}"#);
    let post = |body: &str| {
        let length = body.len();
        format!(
            "POST /api/auth HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json; charset=UTF-8\r\nContent-Length: {length}\r\n\r\n{body}"
        )
    };
    let (status, head, _) = exchange(address, &post(&body)).await;
    assert_eq!(status, 200);
    assert!(head.contains(&format!(
        "Set-Cookie: rexy_session={TOKEN}; HttpOnly; SameSite=Strict; Path=/\r\n"
    )));
    assert_eq!(exchange(address, &post(r#"{"token":"wrong"}"#)).await.0, 401);
    assert_eq!(exchange(address, &post(r#"{"token":1}"#)).await.0, 400);
    assert_eq!(exchange(address, &post(r#"{"token":"a","more":1}"#)).await.0, 400);
}

#[tokio::test]
async fn a_paired_page_hands_another_address_a_pass_that_pairs_once() {
    let (address, _) = bridge().await;
    let bearer = format!("Authorization: Bearer {TOKEN}\r\n");
    let handoff = |extra: &str| {
        format!("POST /api/handoff HTTP/1.1\r\nHost: 127.0.0.1\r\n{extra}Content-Length: 0\r\n\r\n")
    };
    assert_eq!(exchange(address, &handoff("")).await.0, 401);
    let (status, _, body) = exchange(address, &handoff(&bearer)).await;
    assert_eq!(status, 200);
    let answer: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let pass = answer["pass"].as_str().unwrap();
    assert_eq!(pass.len(), 43);
    let pair = |body: String| {
        let length = body.len();
        format!(
            "POST /api/auth HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {length}\r\n\r\n{body}"
        )
    };
    let redeem = pair(format!(r#"{{"pass":"{pass}"}}"#));
    let (status, head, _) = exchange(address, &redeem).await;
    assert_eq!(status, 200);
    assert!(head.contains(&format!("Set-Cookie: rexy_session={TOKEN}; ")));
    assert_eq!(exchange(address, &redeem).await.0, 401);
    assert_eq!(exchange(address, &pair(format!(r#"{{"pass":"{TOKEN}"}}"#))).await.0, 401);
    let (status, _, body) = exchange(address, &get("/api/routes", &bearer)).await;
    assert_eq!((status, body.as_slice()), (200, &br#"{"routes":[]}"#[..]));
}

#[tokio::test]
async fn the_pairing_link_works_once() {
    let (address, _) = bridge().await;
    let link = get(&format!("/?token={TOKEN}&posture=cover&theme=sepia&x=1"), "");
    let (status, head, body) = exchange(address, &link).await;
    assert_eq!((status, body.len()), (303, 0));
    assert!(
        head.contains("Location: /?posture=cover\r\n")
            && head.contains("Set-Cookie: rexy_session=")
    );
    assert_eq!(exchange(address, &link).await.0, 401);
}

#[tokio::test]
async fn files_are_served_from_the_list_alone() {
    let (address, _) = bridge().await;
    let (status, head, _) = exchange(address, &get("/?posture=cover", "")).await;
    assert_eq!(status, 200);
    assert!(head.contains("Cache-Control: no-cache\r\n"));
    assert!(head.contains("connect-src 'self' ws://127.0.0.1 wss://127.0.0.1;"));
    for (path, status) in [
        ("/missing.js", 404),
        ("/sw.js?v=2", 400),
        ("//sw.js", 404),
        ("/%73w.js", 404),
        ("/%zz", 400),
    ] {
        assert_eq!(exchange(address, &get(path, "")).await.0, status, "{path}");
    }
    assert_eq!(
        exchange(address, "PUT / HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 0\r\n\r\n").await.0,
        404
    );
}

#[tokio::test]
async fn a_socket_needs_its_own_origin_and_a_proper_upgrade() {
    let (address, _) = bridge().await;
    let cookie = format!("Cookie: rexy_session={TOKEN}\r\n");
    let upgrade =
        "Connection: keep-alive, Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\n";
    let key = "Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n";
    assert_eq!(exchange(address, &get("/ws", &format!("{cookie}{upgrade}{key}"))).await.0, 401);
    let origin = "Origin: http://127.0.0.1\r\n";
    let short = "Sec-WebSocket-Key: c2hvcnQ=\r\n";
    assert_eq!(
        exchange(address, &get("/ws", &format!("{cookie}{origin}{upgrade}{short}"))).await.0,
        400
    );
    let mut stream = TcpStream::connect(address).await.unwrap();
    stream
        .write_all(get("/ws", &format!("{cookie}{origin}{upgrade}{key}")).as_bytes())
        .await
        .unwrap();
    let mut answer = [0; 129];
    let read = stream.read(&mut answer).await.unwrap();
    let answer = String::from_utf8_lossy(&answer[..read]);
    assert!(answer.starts_with("HTTP/1.1 101 Switching Protocols\r\n"), "{answer}");
    assert!(answer.contains("Sec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=\r\n"));
}
