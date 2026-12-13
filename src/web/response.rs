//! What the listener answers with: a status, the headers every answer carries,
//! and a body whose length is said. Every answer closes its connection.
use std::{sync::Arc, time::Duration};

use serde_json::{Value, json};
use tokio::{
    io::{AsyncWrite, AsyncWriteExt},
    time::timeout,
};

use super::{
    decode::{Code, Failure},
    reach::Route,
};
use crate::terminal::Picture;

/// How long writing an answer may take before the peer is given up on.
pub(super) const WRITE: Duration = Duration::from_secs(10);

pub(super) const JSON: &str = "application/json; charset=utf-8";

pub(super) enum Body {
    Empty,
    Owned(Vec<u8>),
    Shared(Arc<str>),
    Static(&'static [u8]),
    /// A picture's pixels, sent as the terminal keeps them.
    Picture(Arc<Picture>),
}

impl Body {
    fn bytes(&self) -> &[u8] {
        match self {
            Self::Empty => &[],
            Self::Owned(bytes) => bytes,
            Self::Shared(text) => text.as_bytes(),
            Self::Static(bytes) => bytes,
            Self::Picture(picture) => &picture.rgba,
        }
    }
}

pub(super) struct Reply {
    pub status: u16,
    kind: Option<&'static str>,
    headers: Vec<(&'static str, String)>,
    pub body: Body,
    cache: &'static str,
}

impl Reply {
    pub(super) fn new(status: u16, kind: Option<&'static str>, body: Body) -> Self {
        Self { status, kind, headers: Vec::new(), body, cache: "no-store" }
    }

    pub(super) fn json(status: u16, value: &Value) -> Self {
        Self::new(status, Some(JSON), Body::Owned(value.to_string().into_bytes()))
    }

    pub(super) fn failure(failure: &Failure) -> Self {
        let error = json!({"error": {"code": failure.code.name(), "message": failure.message}});
        Self::json(status(failure.code), &error)
    }

    pub(super) fn header(mut self, name: &'static str, value: String) -> Self {
        self.headers.push((name, value));
        self
    }

    /// Public content any browser may keep, once it has asked whether it changed.
    pub(super) fn public(mut self) -> Self {
        self.cache = "no-cache";
        self
    }

    pub(super) fn head(&self) -> String {
        let mut head = format!("HTTP/1.1 {} {}\r\n", self.status, reason(self.status));
        let mut line = |name: &str, value: &str| head.push_str(&format!("{name}: {value}\r\n"));
        line("Content-Length", &self.body.bytes().len().to_string());
        line("Connection", "close");
        if let Some(kind) = self.kind {
            line("Content-Type", kind);
        }
        line("Cache-Control", self.cache);
        line("X-Content-Type-Options", "nosniff");
        line("Referrer-Policy", "no-referrer");
        line("Cross-Origin-Resource-Policy", "same-origin");
        for (name, value) in &self.headers {
            line(name, value);
        }
        head.push_str("\r\n");
        head
    }

    /// Write it all and close, within the deadline. False if the peer did not take it.
    pub(super) async fn write(self, stream: &mut (impl AsyncWrite + Unpin)) -> bool {
        let written = timeout(WRITE, async {
            stream.write_all(self.head().as_bytes()).await?;
            stream.write_all(self.body.bytes()).await?;
            stream.shutdown().await
        });
        matches!(written.await, Ok(Ok(())))
    }
}

pub(super) fn status(code: Code) -> u16 {
    match code {
        Code::BadRequest => 400,
        Code::Unauthorized => 401,
        Code::NotFound => 404,
        Code::NotReady | Code::Disconnected | Code::Conflict => 409,
        Code::TooLarge => 413,
        Code::Busy => 503,
        Code::Internal => 500,
    }
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        202 => "Accepted",
        303 => "See Other",
        400 => "Bad Request",
        401 => "Unauthorized",
        404 => "Not Found",
        409 => "Conflict",
        413 => "Payload Too Large",
        503 => "Service Unavailable",
        _ => "Internal Server Error",
    }
}

/// The policy the page runs under, which lets it reach its own socket at `authority`,
/// and ask whether the bridge answers at each of its other `routes`. A policy has
/// no way to name an IPv6 address, so those are left for the page to go to unasked.
pub(super) fn policy(authority: &str, routes: &[Route]) -> String {
    let named = routes.iter().filter(|route| !route.origin.contains('['));
    let others: String = named.map(|route| format!(" {}", route.origin)).collect();
    // At an IPv6 address the socket is left to 'self', which names it there too.
    let socket = match authority.starts_with('[') {
        true => String::new(),
        false => format!(" ws://{authority} wss://{authority}"),
    };
    format!(
        "default-src 'self'; base-uri 'none'; object-src 'none'; frame-ancestors 'none'; \
         form-action 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
         connect-src 'self'{socket}{others}; img-src 'self' blob:; \
         font-src 'self'; worker-src 'self'"
    )
}
