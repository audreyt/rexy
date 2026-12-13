//! One HTTP/1.1 request per connection, read within bounds: its head up to the
//! blank line, and then exactly the body it declares. What was read past the
//! head is kept, for the body or for a socket that takes the connection over.
use std::{borrow::Cow, time::Duration};

use percent_encoding::percent_decode_str;
use tokio::{
    io::{AsyncRead, AsyncReadExt},
    time::timeout,
};

use super::decode::{Failure, Result};

const CHUNK: usize = 4096;
pub(super) const HEAD_BYTES: usize = 16_384;
const FIELDS: usize = 64;
const TARGET: usize = 4096;
const HEAD_TIME: Duration = Duration::from_secs(5);
/// Fields a request may give once at most.
const SINGLE: [&str; 10] = [
    "host",
    "content-length",
    "content-type",
    "authorization",
    "cookie",
    "origin",
    "upgrade",
    "sec-websocket-key",
    "sec-websocket-version",
    "sec-fetch-site",
];

pub(super) struct Head {
    pub method: String,
    /// The path as it was sent, its escapes undecoded.
    pub path: String,
    pub query: Option<String>,
    fields: Vec<(String, String)>,
    /// What Content-Length says, or the most there is where it says more.
    pub length: Option<u64>,
    /// What came after the head.
    pub tail: Vec<u8>,
}

impl Head {
    /// The value of a field by its name in lower case, which may be given once.
    pub(super) fn field(&self, name: &str) -> Result<Option<&str>> {
        let mut found = self.fields.iter().filter(|(given, _)| given == name);
        let first = found.next().map(|(_, value)| value.as_str());
        match found.next() {
            Some(_) => Err(Failure::bad(format!("The {name} field is repeated"))),
            None => Ok(first),
        }
    }

    /// Whether any field's name begins so, as Fetch Metadata's do.
    pub(super) fn has(&self, prefix: &str) -> bool {
        self.fields.iter().any(|(name, _)| name.starts_with(prefix))
    }
}

pub(super) async fn read_head(stream: &mut (impl AsyncRead + Unpin)) -> Result<Head> {
    let read = async {
        let mut buffer = Vec::new();
        let mut chunk = [0; CHUNK];
        loop {
            let read = stream.read(&mut chunk).await;
            let read = read.map_err(|_| Failure::bad("The request could not be read"))?;
            if read == 0 {
                return Err(Failure::bad("The request ended early"));
            }
            let searched = buffer.len().saturating_sub(3);
            buffer.extend_from_slice(&chunk[..read]);
            let blank = buffer[searched..].windows(4).position(|w| w == b"\r\n\r\n");
            if let Some(end) = blank.map(|at| searched + at + 4).filter(|end| *end <= HEAD_BYTES) {
                let tail = buffer.split_off(end);
                return parse(&buffer, tail);
            }
            if buffer.len() >= HEAD_BYTES {
                return Err(Failure::bad("The request head is too long"));
            }
        }
    };
    let late = |_| Err(Failure::bad("The request head took too long"));
    timeout(HEAD_TIME, read).await.unwrap_or_else(late)
}

/// A head, ending with its blank line, and what was read after it.
pub(super) fn parse(head: &[u8], tail: Vec<u8>) -> Result<Head> {
    let malformed = || Failure::bad("Malformed request head");
    let text = std::str::from_utf8(head).map_err(|_| malformed())?;
    let mut lines = text.strip_suffix("\r\n\r\n").ok_or_else(malformed)?.split("\r\n");
    let request = lines.next().ok_or_else(malformed)?;
    let mut fields = Vec::new();
    for line in lines {
        // Left in a line split at each CRLF, a CR or an LF is a bare one.
        let control = line.bytes().any(|b| (b < 0x20 && b != b'\t') || b == 0x7f);
        if control || line.starts_with([' ', '\t']) || fields.len() == FIELDS {
            return Err(malformed());
        }
        let (name, value) = line.split_once(':').ok_or_else(malformed)?;
        if !token(name) {
            return Err(malformed());
        }
        fields.push((name.to_ascii_lowercase(), value.trim_matches([' ', '\t']).to_owned()));
    }
    let (method, path, query) = request_line(request).ok_or_else(malformed)?;
    decoded(path)?;
    if let Some(query) = query {
        escaped(query)?;
    }
    let (method, path, query) = (method.to_owned(), path.to_owned(), query.map(str::to_owned));
    let mut head = Head { method, path, query, fields, length: None, tail };
    for name in SINGLE {
        head.field(name)?;
    }
    let host = head.field("host")?.filter(|host| !host.is_empty() && !host.contains('@'));
    host.ok_or_else(|| Failure::bad("Expected one Host without credentials"))?;
    let framing = ["transfer-encoding", "expect", "content-encoding"];
    if head.fields.iter().any(|(name, _)| framing.contains(&name.as_str())) {
        return Err(Failure::bad("Unsupported framing"));
    }
    head.length = head.field("content-length")?.map(decimal).transpose()?;
    if head.method == "POST" && head.length.is_none() {
        return Err(Failure::bad("A POST must give its Content-Length"));
    }
    Ok(head)
}

/// `METHOD SP /path[?query] SP HTTP/1.1`, in visible ASCII.
fn request_line(line: &str) -> Option<(&str, &str, Option<&str>)> {
    if line.bytes().any(|b| !(0x20..0x7f).contains(&b)) {
        return None;
    }
    let mut parts = line.split(' ');
    let (method, target, version) = (parts.next()?, parts.next()?, parts.next()?);
    let fine = parts.next().is_none() && token(method) && version == "HTTP/1.1";
    let target = target.strip_prefix('/').filter(|_| fine && target.len() <= TARGET)?;
    if target.contains('#') {
        return None;
    }
    let path = &line[method.len() + 1..][..target.len() + 1];
    match path.split_once('?') {
        Some((path, query)) => Some((method, path, Some(query))),
        None => Some((method, path, None)),
    }
}

fn token(word: &str) -> bool {
    let tchar = |b: u8| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b);
    !word.is_empty() && word.bytes().all(tchar)
}

fn decimal(value: &str) -> Result<u64> {
    if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
        return Err(Failure::bad("Malformed Content-Length"));
    }
    // All digits, so only a number too large to hold fails: more than any limit.
    Ok(value.parse().unwrap_or(u64::MAX))
}

/// Every `%` begins an escape of two hex digits.
fn escaped(raw: &str) -> Result<()> {
    let bytes = raw.as_bytes();
    let bad = (0..bytes.len()).filter(|at| bytes[*at] == b'%').any(|at| {
        let hex = bytes.get(at + 1..at + 3);
        !hex.is_some_and(|hex| hex.iter().all(u8::is_ascii_hexdigit))
    });
    if bad { Err(Failure::bad("Malformed escape")) } else { Ok(()) }
}

/// Text with its escapes decoded once, which must then be UTF-8.
pub(super) fn decoded(raw: &str) -> Result<String> {
    escaped(raw)?;
    let text = percent_decode_str(raw).decode_utf8();
    text.map(Cow::into_owned).map_err(|_| Failure::bad("Escapes that are not UTF-8"))
}

/// Exactly `length` bytes of body, beginning with those read with the head.
pub(super) async fn body(
    stream: &mut (impl AsyncRead + Unpin),
    head: &mut Head,
    length: usize,
    limit: Duration,
) -> Result<Vec<u8>> {
    let mut body = std::mem::take(&mut head.tail);
    if body.len() > length {
        return Err(Failure::bad("Bytes follow the body"));
    }
    body.reserve_exact(length - body.len());
    let read = async {
        let mut chunk = [0; CHUNK];
        while body.len() < length {
            let want = (length - body.len()).min(CHUNK);
            let read = stream.read(&mut chunk[..want]).await;
            match read.map_err(|_| Failure::bad("The body could not be read"))? {
                0 => return Err(Failure::bad("The body ended early")),
                read => body.extend_from_slice(&chunk[..read]),
            }
        }
        Ok(())
    };
    timeout(limit, read).await.unwrap_or_else(|_| Err(Failure::bad("The body took too long")))?;
    Ok(body)
}
