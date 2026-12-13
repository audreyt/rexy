//! Who may use the bridge: whoever holds its secret, by cookie or by bearer
//! token, asking from the bridge's own page where a browser asks.
use std::{
    collections::VecDeque,
    hint::black_box,
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

use url::Url;

use super::{
    decode::{Code, Failure, Result},
    http::Head,
    pair,
};

pub(super) const COOKIE: &str = "rexy_session";
const MOST: usize = 64;
/// How long a pass keeps, which is how long a page can be away from its other address.
const PASS_LIFE: Duration = Duration::from_secs(30 * 24 * 60 * 60);
/// The most passes kept at once: the oldest goes when another is drawn.
const PASSES: usize = 16;

/// Passes a paired page carries to another of the bridge's addresses, where its
/// cookie is not sent. Each pairs one browser once, as the secret would.
#[derive(Default)]
pub(super) struct Passes(Mutex<VecDeque<(Secret, Instant)>>);

impl Passes {
    pub(super) fn issue(&self, now: Instant) -> anyhow::Result<String> {
        let pass = pair::token()?;
        let text = pass.text().to_owned();
        let mut held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        held.retain(|(_, drawn)| now.duration_since(*drawn) < PASS_LIFE);
        if held.len() == PASSES {
            held.pop_front();
        }
        held.push_back((pass, now));
        Ok(text)
    }

    /// Whether `candidate` is a pass still kept, which it is then no longer.
    pub(super) fn redeem(&self, candidate: &str, now: Instant) -> bool {
        let mut held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        held.retain(|(_, drawn)| now.duration_since(*drawn) < PASS_LIFE);
        let found = held.iter().position(|(pass, _)| pass.matches(candidate));
        found.and_then(|at| held.remove(at)).is_some()
    }
}

/// The secret a browser pairs with. It is never shown but on the pairing line.
pub(super) struct Secret {
    text: String,
    /// Its length, then its bytes, then zeros: as every candidate is packed.
    packed: [u8; MOST + 1],
}

impl Secret {
    pub(super) fn new(text: String) -> anyhow::Result<Self> {
        anyhow::ensure!(valid(&text), "A token is 1 to 64 of the characters A-Z a-z 0-9 . _ ~ -");
        Ok(Self { packed: pack(text.as_bytes()), text })
    }

    pub(super) fn text(&self) -> &str {
        &self.text
    }

    /// Whether a candidate is the secret. Every byte of both is compared, and
    /// the length with them, so that how long it takes tells nothing of either.
    pub(super) fn matches(&self, candidate: &str) -> bool {
        if !valid(candidate) {
            return false;
        }
        let given = pack(candidate.as_bytes());
        let mut differ = 0u8;
        for (ours, theirs) in self.packed.iter().zip(&given) {
            differ |= black_box(ours ^ theirs);
        }
        black_box(differ) == 0
    }

    pub(super) fn cookie(&self) -> String {
        format!("{COOKIE}={}; HttpOnly; SameSite=Strict; Path=/", self.text)
    }
}

/// Whether a token could be a secret at all, which says nothing of this one.
pub(super) fn valid(token: &str) -> bool {
    let allowed = |b: u8| b.is_ascii_alphanumeric() || b"._~-".contains(&b);
    (1..=MOST).contains(&token.len()) && token.bytes().all(allowed)
}

fn pack(bytes: &[u8]) -> [u8; MOST + 1] {
    let mut packed = [0; MOST + 1];
    packed[0] = bytes.len() as u8;
    packed[1..=bytes.len()].copy_from_slice(bytes);
    packed
}

fn denied() -> Failure {
    Failure::new(Code::Unauthorized, "Pair this browser with the bridge first")
}

/// How a request showed it holds the secret.
pub(super) struct Proof {
    pub bearer: bool,
}

/// The request's credentials, each of which must be the secret: a malformed
/// one fails the request rather than leaving it to another.
pub(super) fn check(head: &Head, secret: &Secret) -> Result<Proof> {
    let cookie = head.field("cookie").map_err(|_| denied())?.map(cookie).transpose()?.flatten();
    let bearer = match head.field("authorization").map_err(|_| denied())? {
        Some(value) => Some(bearer(value).ok_or_else(denied)?),
        None => None,
    };
    let given = [cookie, bearer];
    let fine = given.iter().flatten().fold(true, |fine, token| secret.matches(token) & fine);
    match given.iter().any(Option::is_some) && fine {
        true => Ok(Proof { bearer: bearer.is_some() }),
        false => Err(denied()),
    }
}

/// The session cookie among a Cookie field's, by its exact name: given twice,
/// or not as a token could be, it is no credential.
pub(super) fn cookie(field: &str) -> Result<Option<&str>> {
    let mut found = None;
    for pair in field.split(';').map(|pair| pair.trim_matches([' ', '\t'])) {
        match pair.split_once('=') {
            Some((COOKIE, value)) if found.is_none() && valid(value) => found = Some(value),
            Some((COOKIE, _)) => return Err(denied()),
            _ => {}
        }
    }
    Ok(found)
}

fn bearer(value: &str) -> Option<&str> {
    let (scheme, token) = value.split_once(' ')?;
    (scheme.eq_ignore_ascii_case("bearer") && valid(token)).then_some(token)
}

/// The Host a request names, if it is one authority and no more: a name or an
/// address, with a port or without.
pub(super) fn authority(head: &Head) -> Result<&str> {
    let host = head.field("host")?.unwrap_or_default();
    let fine = host.bytes().all(|b| b.is_ascii_alphanumeric() || b"-.:[]".contains(&b));
    let url = Url::parse(&format!("http://{host}/")).ok().filter(|_| fine);
    match url {
        Some(url) if url.host().is_some() && url.path() == "/" => Ok(host),
        _ => Err(Failure::bad("Malformed Host")),
    }
}

/// Whether a request comes from the bridge's own page, as its Origin says. One
/// that is `needed` must say. Behind a proxy on this machine that ends TLS the
/// page may be HTTPS.
pub(super) fn same_origin(head: &Head, loopback: bool, needed: bool) -> Result<()> {
    let host = authority(head)?;
    if head.field("sec-fetch-site")? == Some("cross-site") {
        return Err(denied());
    }
    let Some(origin) = head.field("origin")? else {
        return if needed { Err(denied()) } else { Ok(()) };
    };
    let given = Url::parse(origin).ok().filter(|url| url.path() == "/" && url.query().is_none());
    let given = given.ok_or_else(denied)?.origin();
    let ours = |scheme: &str| Url::parse(&format!("{scheme}://{host}/")).map(|url| url.origin());
    let http = ours("http").is_ok_and(|ours| ours == given);
    let https = loopback && ours("https").is_ok_and(|ours| ours == given);
    if http || https { Ok(()) } else { Err(denied()) }
}
