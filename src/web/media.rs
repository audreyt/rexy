//! Bytes either way: files a browser hands a pane, kept in memory within a
//! budget until the backend has sent them, and pictures a pane shows, sent
//! as the terminal keeps their pixels.
use std::{
    sync::{Arc, Mutex, MutexGuard, PoisonError, Weak},
    time::Duration,
};

use serde_json::json;
use tokio::net::TcpStream;

use super::{
    Shared,
    decode::{Code, Failure, Result, is_host, is_id},
    http::{self, Head},
    hub::{self, Command, Hub},
    response::{Body, Reply},
    routes,
};
use crate::{model::Action, upload::File};

const BUDGET: usize = 64 * 1024 * 1024;
const UPLOAD_TIME: Duration = Duration::from_secs(60);

/// A file for a pane, by the name its kind gives it.
pub(super) struct Upload {
    pub host: String,
    pub pane: String,
    pub name: &'static str,
    pub bytes: Arc<[u8]>,
}

/// What the uploads in memory take: those being read, counted twice for the
/// copy that hands them on, and those handed on and not yet let go.
#[derive(Default)]
pub(super) struct Ledger {
    book: Mutex<Book>,
}

#[derive(Default)]
struct Book {
    reserved: usize,
    queued: Vec<(Weak<[u8]>, usize)>,
}

/// Room held in the ledger, given back when it is dropped.
pub(super) struct Hold<'a> {
    ledger: &'a Ledger,
    bytes: usize,
}

impl Ledger {
    fn book(&self) -> MutexGuard<'_, Book> {
        self.book.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Room for a body of so many bytes, if there is that much left.
    pub(super) fn reserve(&self, bytes: usize) -> Option<Hold<'_>> {
        let mut book = self.book();
        book.queued.retain(|(held, _)| held.strong_count() > 0);
        let used = book.reserved + book.queued.iter().map(|(_, bytes)| bytes).sum::<usize>();
        let wanted = 2 * bytes;
        (used + wanted <= BUDGET).then(|| {
            book.reserved += wanted;
            Hold { ledger: self, bytes: wanted }
        })
    }

    /// Count bytes handed on for as long as anything holds them.
    pub(super) fn keep(&self, hold: Hold<'_>, bytes: &Arc<[u8]>) {
        self.book().queued.push((Arc::downgrade(bytes), bytes.len()));
        drop(hold);
    }
}

impl Drop for Hold<'_> {
    fn drop(&mut self) {
        self.ledger.book().reserved -= self.bytes;
    }
}

/// A file's own name, which names nothing else: no path, no control.
pub(super) fn basename(name: &str) -> bool {
    let plain = !name.chars().any(|c| c.is_control() || c == '/' || c == '\\');
    (1..=255).contains(&name.len()) && plain && name != "." && name != ".."
}

/// The name a file goes to the pane by, of its kind alone.
pub(super) fn named(name: &str) -> &'static str {
    let extension = name.rsplit_once('.').map(|(_, extension)| extension.to_ascii_lowercase());
    match extension.as_deref() {
        Some("png") => "upload.png",
        Some("jpg" | "jpeg") => "upload.jpg",
        Some("webp") => "upload.webp",
        Some("pdf") => "upload.pdf",
        Some("txt") => "upload.txt",
        Some("md") => "upload.md",
        Some("json") => "upload.json",
        Some("csv") => "upload.csv",
        Some("zip") => "upload.zip",
        _ => "upload.bin",
    }
}

/// `POST /api/upload`: one file's bytes for a pane, its size already within
/// the limit. Admitted is not delivered: the pane is told later, or an error.
pub(super) async fn upload(
    stream: &mut TcpStream,
    head: &mut Head,
    shared: &Shared,
) -> Result<Reply> {
    routes::media_type(head, "application/octet-stream")?;
    let query = routes::query(head.query.as_deref(), &["host", "pane", "name"])?;
    let [host, pane, name] =
        <[String; 3]>::try_from(query).map_err(|_| Failure::bad("Malformed query"))?;
    if !is_host(&host) || !is_id(&pane) || !basename(&name) {
        return Err(Failure::bad("Malformed host, pane or name"));
    }
    if !shared.latest.borrow().panes.contains(&(host.clone(), pane.clone())) {
        return Err(Failure::missing("pane"));
    }
    let busy = || Failure::new(Code::Busy, "Too much is being uploaded");
    let _slot = shared.bodies.try_acquire().map_err(|_| busy())?;
    let length = head.length.unwrap_or(0) as usize;
    let hold = shared.uploads.reserve(length).ok_or_else(busy)?;
    let bytes: Arc<[u8]> = http::body(stream, head, length, UPLOAD_TIME).await?.into();
    shared.uploads.keep(hold, &bytes);
    let label = named(&name);
    let upload = Upload { host: host.clone(), pane: pane.clone(), name: label, bytes };
    hub::ask(&shared.hub, |reply| Command::Upload { upload, reply }).await??;
    let accepted = json!({"ok": true, "host": host, "pane": pane, "name": label, "bytes": length});
    Ok(Reply::json(202, &accepted))
}

/// Hand a file to its pane, wherever the pane is, if it is still there.
pub(super) fn deliver(hub: &Hub, upload: Upload) -> Result<()> {
    let index = hub.index(&upload.host)?;
    hub.servers[index].view.find(&upload.pane).ok_or_else(|| Failure::missing("pane"))?;
    let files = vec![File::Pasted(upload.name, upload.bytes)];
    hub.send(index, Action::Upload { pane: upload.pane, files })
}

/// `GET /api/picture/:host/:pane/:id`: a picture the pane's screen shows now.
pub(super) fn picture(path: &str, shared: &Shared) -> Result<Reply> {
    let malformed = || Failure::bad("Malformed picture path");
    let parts: Vec<&str> =
        path.strip_prefix("/api/picture/").ok_or_else(malformed)?.split('/').collect();
    let decoded = parts.iter().map(|part| http::decoded(part)).collect::<Result<Vec<_>>>()?;
    let segment = |part: &String| basename(part) && is_id(part);
    let [host, pane, id] = <[String; 3]>::try_from(decoded).map_err(|_| malformed())?;
    let canonical = !id.is_empty()
        && id.bytes().all(|b| b.is_ascii_digit())
        && (id == "0" || !id.starts_with('0'));
    if ![&host, &pane, &id].into_iter().all(segment) || !is_host(&host) || !canonical {
        return Err(malformed());
    }
    let id: u64 = id.parse().map_err(|_| malformed())?;
    let shot = shared.latest.borrow().shots.get(&(host, pane)).cloned();
    let frame =
        shot.and_then(|shot| shot.frame.clone()).ok_or_else(|| Failure::missing("picture"))?;
    let placed = frame.pictures.iter().find(|placed| placed.picture.id == id);
    let picture = placed.ok_or_else(|| Failure::missing("picture"))?.picture.clone();
    let [width, height] = picture.size;
    if width.checked_mul(height).and_then(|pixels| pixels.checked_mul(4))
        != Some(picture.rgba.len())
    {
        return Err(Failure::new(Code::Internal, "The picture is not the size it says"));
    }
    let reply = Reply::new(200, Some("application/octet-stream"), Body::Picture(picture));
    Ok(reply.header("X-Rexy-Width", width.to_string()).header("X-Rexy-Height", height.to_string()))
}
