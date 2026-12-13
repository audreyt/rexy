//! A browser's socket: the upgrade, checked after its credentials, and then
//! one ordered conversation, the hub's news out and the browser's asking in.
use std::sync::Arc;

use base64::{Engine, engine::general_purpose::STANDARD};
use futures_util::{SinkExt, StreamExt};
use serde_json::json;
use tokio::{
    io::AsyncWriteExt,
    net::TcpStream,
    sync::{OwnedSemaphorePermit, broadcast::error::RecvError},
    time::timeout,
};
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{
        Error as WsError, Message,
        handshake::derive_accept_key,
        protocol::{CloseFrame, Role, WebSocketConfig, frame::coding::CloseCode},
    },
};

use super::{
    MAX_MESSAGE_BYTES, MAX_UPLOAD_BYTES, Shared,
    decode::{self, Failure, Inbound, Result},
    events::toast,
    http::Head,
    hub::{self, Command},
    publish::{Bundle, Event, Mirror},
    response::WRITE,
};

/// The accept key for a request that asks to be a WebSocket as RFC 6455 has it.
pub(super) fn accept(head: &Head) -> Result<String> {
    let connection = head.field("connection")?.unwrap_or_default();
    let upgrading = connection
        .split(',')
        .any(|token| token.trim_matches([' ', '\t']).eq_ignore_ascii_case("upgrade"));
    let websocket =
        head.field("upgrade")?.is_some_and(|upgrade| upgrade.eq_ignore_ascii_case("websocket"));
    let version = head.field("sec-websocket-version")? == Some("13");
    let key = head.field("sec-websocket-key")?.unwrap_or_default();
    let keyed = STANDARD.decode(key).is_ok_and(|decoded| decoded.len() == 16);
    match upgrading && websocket && version && keyed {
        true => Ok(derive_accept_key(key.as_bytes())),
        false => Err(Failure::bad("Not a WebSocket upgrade")),
    }
}

pub(super) fn hello(peer: u64, pong: Option<u64>) -> String {
    let limits = (MAX_UPLOAD_BYTES, MAX_MESSAGE_BYTES);
    let hello = json!({
        "type": "hello", "version": 1, "peer": peer, "pong": pong,
        "maxUploadBytes": limits.0, "maxMessageBytes": limits.1,
    });
    hello.to_string()
}

pub(super) fn error(id: Option<u64>, failure: &Failure) -> String {
    json!({"type": "error", "id": id, "code": failure.code.name(), "message": failure.message})
        .to_string()
}

/// Switch protocols, keeping what the browser sent past its request, and
/// talk until either side ends it.
pub(super) async fn run(
    mut stream: TcpStream,
    head: Head,
    accept: String,
    shared: Arc<Shared>,
    _slot: OwnedSemaphorePermit,
) {
    let switching = format!(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
         Sec-WebSocket-Accept: {accept}\r\n\r\n"
    );
    if !matches!(timeout(WRITE, stream.write_all(switching.as_bytes())).await, Ok(Ok(()))) {
        return;
    }
    let limit = Some(MAX_MESSAGE_BYTES);
    let config = WebSocketConfig::default().max_message_size(limit).max_frame_size(limit);
    let socket =
        WebSocketStream::from_partially_read(stream, head.tail, Role::Server, Some(config)).await;
    let Ok(joined) = hub::ask(&shared.hub, Command::Join).await else {
        return;
    };
    let mut peer = Peer {
        socket,
        shared: &shared,
        id: joined.peer,
        events: joined.events,
        mirror: Mirror::new(),
    };
    if let Err(End::Close(code)) = peer.serve(&joined.bundle).await {
        let frame = CloseFrame { code, reason: "".into() };
        // A peer that will not hear it closed is closed all the same.
        timeout(WRITE, peer.socket.close(Some(frame))).await.ok();
    }
    // A hub that has stopped has no peer to forget.
    shared.hub.send(Command::Leave(peer.id)).await.ok();
}

enum End {
    /// The connection is gone, or would not take what was written.
    Quiet,
    Close(CloseCode),
}

struct Peer<'a> {
    socket: WebSocketStream<TcpStream>,
    shared: &'a Shared,
    id: u64,
    events: tokio::sync::broadcast::Receiver<Event>,
    mirror: Mirror,
}

impl Peer<'_> {
    async fn serve(&mut self, bundle: &Bundle) -> std::result::Result<(), End> {
        self.send(hello(self.id, None)).await?;
        self.bring(bundle, true).await?;
        loop {
            tokio::select! {
                incoming = self.socket.next() => match incoming {
                    Some(Ok(Message::Text(text))) => self.receive(text.as_str()).await?,
                    Some(Ok(Message::Binary(_))) => return Err(End::Close(CloseCode::Unsupported)),
                    Some(Ok(Message::Close(_))) | None => return self.flush().await,
                    Some(Ok(_)) => self.flush().await?,
                    Some(Err(error)) => return Err(closing(&error)),
                },
                event = self.events.recv() => match event {
                    Ok(Event::Wake) => self.refresh(false).await?,
                    Ok(Event::Notice(text)) => self.send(text.to_string()).await?,
                    Err(RecvError::Lagged(_)) => {
                        self.send(toast(None, None, "warning", "Updates skipped; view refreshed")).await?;
                        self.refresh(true).await?;
                    }
                    Err(RecvError::Closed) => return Ok(()),
                },
            }
        }
    }

    async fn receive(&mut self, text: &str) -> std::result::Result<(), End> {
        let failure = match decode::inbound(text) {
            Err((id, failure)) => Some((id, failure)),
            Ok(Inbound::Ping { id }) => return self.send(hello(self.id, Some(id))).await,
            Ok(Inbound::Subscribe { id, scope, take }) => {
                self.mirror.scope = scope;
                let peer = self.id;
                let taken = match take {
                    true => {
                        hub::ask(&self.shared.hub, |reply| Command::TakeSize(peer, reply)).await
                    }
                    false => Ok(()),
                };
                match taken {
                    Ok(()) => return self.refresh(true).await,
                    Err(failure) => Some((Some(id), failure)),
                }
            }
            Ok(Inbound::Command(command)) => {
                let (id, peer) = (command.id, Some(self.id));
                let asked =
                    hub::ask(&self.shared.hub, |reply| Command::Dispatch { peer, command, reply });
                asked.await.and_then(|done| done).err().map(|failure| (Some(id), failure))
            }
        };
        match failure {
            Some((id, failure)) => self.send(error(id, &failure)).await,
            None => Ok(()),
        }
    }

    async fn refresh(&mut self, full: bool) -> std::result::Result<(), End> {
        let bundle = self.shared.latest.borrow().clone();
        self.bring(&bundle, full).await
    }

    async fn bring(&mut self, bundle: &Bundle, full: bool) -> std::result::Result<(), End> {
        let messages =
            self.mirror.update(bundle, full).await.map_err(|_| End::Close(CloseCode::Error))?;
        for message in messages {
            self.send(message.to_string()).await?;
        }
        Ok(())
    }

    async fn send(&mut self, text: String) -> std::result::Result<(), End> {
        match timeout(WRITE, self.socket.send(Message::Text(text.into()))).await {
            Ok(Ok(())) => Ok(()),
            _ => Err(End::Quiet),
        }
    }

    /// Send what the socket owes of itself: a pong, or the close echoed.
    async fn flush(&mut self) -> std::result::Result<(), End> {
        match timeout(WRITE, self.socket.flush()).await {
            Ok(Ok(()) | Err(WsError::ConnectionClosed)) => Ok(()),
            _ => Err(End::Quiet),
        }
    }
}

fn closing(error: &WsError) -> End {
    match error {
        WsError::Utf8(_) => End::Close(CloseCode::Invalid),
        WsError::Capacity(_) => End::Close(CloseCode::Size),
        WsError::Protocol(_) => End::Close(CloseCode::Protocol),
        _ => End::Quiet,
    }
}
