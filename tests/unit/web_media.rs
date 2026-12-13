use super::{
    decode::Code,
    media::{self, Ledger},
    response::{Body, Reply},
    web_http::{TOKEN, bridge, exchange},
};
use crate::terminal::Picture;
use std::sync::Arc;
use tokio::io::AsyncReadExt;

const MIB: usize = 1024 * 1024;

#[test]
fn the_ledger_holds_room_twice_while_reading_and_once_while_queued() {
    let ledger = Ledger::default();
    let first = ledger.reserve(16 * MIB).unwrap();
    assert!(ledger.reserve(16 * MIB).is_some(), "two at 16 MiB fit in 64");
    let second = ledger.reserve(16 * MIB).unwrap();
    assert!(ledger.reserve(1).is_none(), "the budget is spent");
    let bytes: Arc<[u8]> = vec![0; 16 * MIB].into();
    ledger.keep(first, &bytes);
    let third = ledger.reserve(8 * MIB).unwrap();
    assert!(ledger.reserve(1).is_none(), "16 queued, 32 and 16 held");
    drop((second, third));
    assert!(ledger.reserve(24 * MIB).is_some());
    assert!(ledger.reserve(24 * MIB + 1).is_none(), "queued bytes still count");
    drop(bytes);
    assert!(ledger.reserve(32 * MIB).is_some(), "let go, they count no more");
}

#[test]
fn files_go_by_the_name_of_their_kind() {
    let cases = [
        ("Photo.PNG", "upload.png"),
        ("a.b.jpeg", "upload.jpg"),
        ("x.JPG", "upload.jpg"),
        ("notes.md", "upload.md"),
        ("data.csv", "upload.csv"),
        ("bundle.zip", "upload.zip"),
        ("README", "upload.bin"),
        ("tar.gz", "upload.bin"),
        ("台灣.txt", "upload.txt"),
    ];
    for (name, named) in cases {
        assert_eq!(media::named(name), named, "{name}");
    }
    for bad in ["", ".", "..", "a/b", "a\\b", "a\u{7f}", "nul\0", &"x".repeat(256)] {
        assert!(!media::basename(bad), "{bad:?}");
    }
    assert!(media::basename("..hidden") && media::basename(&"x".repeat(255)));
}

#[tokio::test]
async fn picture_paths_are_three_plain_parts_and_a_canonical_id() {
    let (_, shared) = bridge().await;
    let code = |path: &str| media::picture(path, &shared).err().map(|failure| failure.code);
    assert_eq!(code("/api/picture/home/p1/5"), Some(Code::NotFound));
    assert_eq!(code("/api/picture/home/p1/0"), Some(Code::NotFound));
    for bad in [
        "/api/picture/home/p1/05",
        "/api/picture/home/p1/-5",
        "/api/picture/home/p1/18446744073709551616",
        "/api/picture/home/p%2F1/5",
        "/api/picture/home/%2E%2E/5",
        "/api/picture/home/p1",
        "/api/picture/home/p1/5/6",
        "/api/picture/home//5",
        "/api/picture/elsewhere/p1/5",
    ] {
        assert_eq!(code(bad), Some(Code::BadRequest), "{bad}");
    }
}

#[tokio::test]
async fn a_picture_is_sent_as_its_own_pixels_and_nothing_more() {
    let rgba: Vec<u8> = (0..24).collect();
    let picture = Arc::new(Picture { id: 9, size: [3, 2], rgba: rgba.clone() });
    let reply = Reply::new(200, Some("application/octet-stream"), Body::Picture(picture));
    let reply = reply.header("X-Rexy-Width", "3".into()).header("X-Rexy-Height", "2".into());
    let (mut near, mut far) = tokio::io::duplex(4096);
    assert!(reply.write(&mut near).await);
    drop(near);
    let mut sent = Vec::new();
    far.read_to_end(&mut sent).await.unwrap();
    let end = sent.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
    let head = String::from_utf8_lossy(&sent[..end]);
    assert!(head.contains("Content-Length: 24\r\n") && head.contains("X-Rexy-Width: 3\r\n"));
    assert_eq!(&sent[end..], rgba.as_slice());
}

#[tokio::test]
async fn uploads_name_a_pane_that_is_there_and_say_what_they_are() {
    let (address, _) = bridge().await;
    let upload = |query: &str, kind: &str| {
        format!(
            "POST /api/upload?{query} HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {TOKEN}\r\n\
             Content-Type: {kind}\r\nContent-Length: 3\r\n\r\nabc"
        )
    };
    let octets = "application/octet-stream";
    assert_eq!(exchange(address, &upload("host=home&pane=p1&name=a.png", octets)).await.0, 404);
    assert_eq!(
        exchange(address, &upload("host=home&pane=p1&name=a.png", "text/plain")).await.0,
        400
    );
    for query in [
        "host=home&pane=p1&name=..",
        "host=home&pane=p1&name=a%2Fb",
        "host=home&pane=p1",
        "host=home&pane=p1&name=a&name=b",
        "host=home&pane=p1&name=a&extra=1",
        "host=home&pane=p1&name=a&token=x",
    ] {
        assert_eq!(exchange(address, &upload(query, octets)).await.0, 400, "{query}");
    }
}
