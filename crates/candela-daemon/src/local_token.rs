//! The local token: what a program on this PC shows to use the service's API.
//!
//! The service runs with administrator rights on Windows and listens on
//! 127.0.0.1, which every account and every program on the PC can reach. So a
//! request to the API from this PC needs a token only this account's programs can
//! read: 256 random bits as hex, kept in `local-token.txt` in the account's local
//! app-data Candela folder (see `local_token_file.rs`; mode 0600 on Unix, an access
//! list of the account alone on Windows). The token stays the same across restarts
//! (the file is read at start and written again, which also puts its protection
//! back), so a browser's cookie keeps working; Settings › Connections makes a new one
//! (`POST /api/local/rotate`), which signs every browser and script out.
//!
//! A browser never holds the token, in an address or in a cookie: a program that
//! has it asks for a one-time ticket (`POST /api/local/ticket`), valid for 10
//! seconds and once, and opens `/local?ticket=…`, which sets a session cookie and
//! goes on to the website. The session is `<id>.<mac>`: an id (the day it was made,
//! then random) and HMAC-SHA256 with the token as the key of `candela-local-session:`
//! and the id, as hex. It is good for this service's cookie only (never as Bearer),
//! keeps no state in the service, so it outlasts a restart with the same token, and
//! ends with the token: a new token signs every browser out. It also ends
//! [`SESSION_IDLE`] after it was made; a browser that uses it gets a new one each
//! day, so only a sign-in left unused that long ends. Whoever has a session
//! can't learn the token from it. The rule itself, what stays open without the
//! token and why, is in `web/local_auth.rs`.
//!
//! A browser's cookie goes to every port of this PC, so a server on another port
//! could take it and send requests of its own with it. The session is therefore
//! only half: the ticket's sign-in also gives the page a key ([`LocalToken::page_key`],
//! `<id>.<mac>` as well, with its own context), which the page keeps in its own
//! storage, separate for each port, and sends with each request. Sessions made
//! before pages had a key (signed with [`OLDER_SESSION_CONTEXT`]) are good only to
//! trade for a key and a session of today ([`LocalToken::older_session_age`]): a page
//! that was open during the update signs in again by itself. Nothing makes them any
//! more, so they are all gone [`SESSION_IDLE`] days after.
//!
//! `--open-local-api` (demo, development and test runs) leaves the API open to
//! every program on this PC, as before the token: the state starts open, and only
//! `main` sets a token. Nothing in the API can open it again.
//!
//! Candela's own commands that ask the running service (`candela open`, `theme
//! reset`, `gpu-stock`, `report`) read the token from the file too ([`own_token`]),
//! and send it only right after the service proved, for a fresh nonce, that it is the one
//! the instance file names ([`crate::instance::running`], asked just before their
//! one request): a program that took the port after the service ended never gets
//! it.

use crate::instance_file;
use crate::local_token_file;
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How long a ticket can be used: the program that asked opens its link at once.
pub const TICKET_LIFE: Duration = Duration::from_secs(10);
/// What a session's message starts with, so it can't stand for anything else the
/// token may one day sign.
const SESSION_CONTEXT: &str = "candela-local-session-2:";
/// What the sessions made before pages had a key were signed with.
const OLDER_SESSION_CONTEXT: &str = "candela-local-session:";
/// What a page's key's message starts with.
const PAGE_CONTEXT: &str = "candela-local-page:";
/// How long a browser session lasts without use, in days.
pub const SESSION_IDLE: u32 = 30;
/// Tickets kept at once: the oldest goes first (the tray app and `candela open`
/// use theirs within a second).
const MAX_TICKETS: usize = 32;

/// The service's side: the token (none while the local API is open), its file,
/// and the tickets not used yet.
#[derive(Default)]
pub struct LocalToken {
    inner: Mutex<Inner>,
    /// Held by [`LocalToken::rotate`] while it writes the file and takes the new token,
    /// without `inner`: requests are checked meanwhile, and two rotations keep their order.
    rotating: Mutex<()>,
}

#[derive(Default)]
struct Inner {
    token: Option<String>,
    file: Option<PathBuf>,
    tickets: Vec<(String, Instant)>,
}

impl LocalToken {
    /// Open: every program on this PC may use the API (`--open-local-api`, tests).
    pub fn open() -> Self {
        Self::default()
    }

    /// From now on requests from this PC need `token`, kept in `file` (none: in
    /// memory only, when the file can't be written).
    pub fn require(&self, token: String, file: Option<PathBuf>) {
        let mut inner = crate::state::lock(&self.inner);
        inner.token = Some(token);
        inner.file = file;
        inner.tickets.clear();
    }

    /// Whether the local API is open (no token needed).
    pub fn is_open(&self) -> bool {
        crate::state::lock(&self.inner).token.is_none()
    }

    /// A new browser session for the cookie a ticket sets (see the module notes);
    /// `None` while open, or without random numbers for its id.
    pub fn session(&self) -> Option<String> {
        let token = crate::state::lock(&self.inner).token.clone()?;
        new_session(&token)
    }

    /// For `cookie`, a session made before today that still counts, a new one of
    /// today, signed with the same token that took the old one (so a new token in the
    /// meantime leaves one that is refused too).
    pub fn renewed(&self, cookie: &str, today: u32) -> Option<String> {
        let inner = crate::state::lock(&self.inner);
        let token = inner.token.as_deref()?;
        let age = cookie_age(token, cookie, today)?;
        (age > 0).then(|| new_session(token)).flatten()
    }

    /// Whether `cookie` is a session of the current token, compared in a time that
    /// doesn't depend on where they differ, and less than [`SESSION_IDLE`] days old.
    /// The token itself is none.
    pub fn accepts_session(&self, cookie: &str) -> bool {
        self.session_age(cookie, today()).is_some()
    }

    /// How many days ago `cookie` was made on `today`, if it is a session of the
    /// current token that still counts (see [`LocalToken::accepts_session`]).
    pub fn session_age(&self, cookie: &str, today: u32) -> Option<u32> {
        let inner = crate::state::lock(&self.inner);
        cookie_age(inner.token.as_deref()?, cookie, today)
    }

    /// How many days ago `cookie` was made, if it is a session of the current token
    /// from before pages had a key, that still counts: good only to trade for a key
    /// (see the module notes).
    pub fn older_session_age(&self, cookie: &str, today: u32) -> Option<u32> {
        let inner = crate::state::lock(&self.inner);
        age_in(OLDER_SESSION_CONTEXT, inner.token.as_deref()?, cookie, today)
    }

    /// A new key for a page signed in with a session (see the module notes); `None`
    /// while open, or without random numbers.
    pub fn page_key(&self) -> Option<String> {
        let token = crate::state::lock(&self.inner).token.clone()?;
        let mut id = [0u8; 12];
        getrandom::fill(&mut id).inspect_err(|e| tracing::warn!("no random numbers for a page's key: {e}")).ok()?;
        Some(page_key_of(&token, &instance_file::hex(&id)))
    }

    /// Whether `key` is a page's key of the current token, compared in a time that
    /// doesn't depend on where they differ.
    pub fn accepts_page_key(&self, key: &str) -> bool {
        let inner = crate::state::lock(&self.inner);
        let Some(token) = inner.token.as_deref() else {
            return false;
        };
        let key = key.trim();
        key.split_once('.')
            .filter(|(id, mac)| is_hex(id, 24) && is_hex(mac, 64))
            .is_some_and(|(id, _)| same(page_key_of(token, id).as_bytes(), key.as_bytes()))
    }

    /// Where the token is kept.
    pub fn file(&self) -> Option<PathBuf> {
        crate::state::lock(&self.inner).file.clone()
    }

    /// Whether `presented` is the token, compared in a time that doesn't depend on
    /// where they differ. Nothing is while the API is open (it needs nothing).
    pub fn accepts(&self, presented: &str) -> bool {
        let inner = crate::state::lock(&self.inner);
        inner.token.as_deref().is_some_and(|t| same(t.as_bytes(), presented.trim().as_bytes()))
    }

    /// A new token, written to the file first: browsers and scripts with the old
    /// one must sign in again, and tickets not used yet are void. The old token
    /// stays when the new one can't be written. `Ok(None)` while open.
    pub fn rotate(&self) -> io::Result<Option<String>> {
        let file = {
            let inner = crate::state::lock(&self.inner);
            if inner.token.is_none() {
                return Ok(None);
            }
            inner.file.clone()
        };
        let token = new_token()?;
        let _one = crate::state::lock(&self.rotating);
        if let Some(file) = &file {
            write(file, &token)?;
        }
        let mut inner = crate::state::lock(&self.inner);
        inner.token = Some(token.clone());
        inner.tickets.clear();
        Ok(Some(token))
    }

    /// Holds up a rotation before it writes, as a slow disk does.
    #[cfg(test)]
    fn slow_disk(&self) -> std::sync::MutexGuard<'_, ()> {
        crate::state::lock(&self.rotating)
    }

    /// A one-time ticket, valid for [`TICKET_LIFE`].
    pub fn ticket(&self) -> io::Result<String> {
        self.ticket_at(Instant::now())
    }

    pub(crate) fn ticket_at(&self, now: Instant) -> io::Result<String> {
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes).map_err(|e| io::Error::other(format!("no random numbers for a ticket: {e}")))?;
        let ticket = instance_file::hex(&bytes);
        let mut inner = crate::state::lock(&self.inner);
        inner.tickets.retain(|(_, made)| now.saturating_duration_since(*made) < TICKET_LIFE);
        if inner.tickets.len() >= MAX_TICKETS {
            inner.tickets.remove(0);
        }
        inner.tickets.push((ticket.clone(), now));
        Ok(ticket)
    }

    /// Uses a ticket up: whether it was one, made less than [`TICKET_LIFE`] ago and
    /// not used before.
    pub fn redeem(&self, ticket: &str) -> bool {
        self.redeem_at(ticket, Instant::now())
    }

    pub(crate) fn redeem_at(&self, ticket: &str, now: Instant) -> bool {
        let mut inner = crate::state::lock(&self.inner);
        inner.tickets.retain(|(_, made)| now.saturating_duration_since(*made) < TICKET_LIFE);
        let found = inner.tickets.iter().position(|(t, _)| same(t.as_bytes(), ticket.as_bytes()));
        found.map(|i| inner.tickets.remove(i)).is_some()
    }
}

/// How many days ago `cookie`, a session of `token`, was made on `today`, if it
/// still counts (see [`LocalToken::accepts_session`]).
fn cookie_age(token: &str, cookie: &str, today: u32) -> Option<u32> {
    age_in(SESSION_CONTEXT, token, cookie, today)
}

/// As [`cookie_age`], for sessions signed with `context`.
fn age_in(context: &str, token: &str, cookie: &str, today: u32) -> Option<u32> {
    let cookie = cookie.trim();
    let (id, mac) = cookie.split_once('.')?;
    if !is_hex(id, 32) || !is_hex(mac, 64) {
        return None;
    }
    let age = today.checked_sub(u32::from_str_radix(&id[..8], 16).ok()?).filter(|age| *age < SESSION_IDLE)?;
    same(signed(context, token, id).as_bytes(), cookie.as_bytes()).then_some(age)
}

/// Whether `s` is `len` lowercase hex digits.
fn is_hex(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// `<id>.<mac>`: HMAC-SHA256 with `token` as the key of `context` and `id`, as hex.
fn signed(context: &str, token: &str, id: &str) -> String {
    let mac = instance_file::hmac_sha256(token.as_bytes(), format!("{context}{id}").as_bytes());
    format!("{id}.{}", instance_file::hex(&mac))
}

/// The page's key `id` of `token` (see the module notes).
pub fn page_key_of(token: &str, id: &str) -> String {
    signed(PAGE_CONTEXT, token, id)
}

/// A session `id` of `token` as they were made before pages had a key.
#[cfg(test)]
pub fn older_session_of(token: &str, id: &str) -> String {
    signed(OLDER_SESSION_CONTEXT, token, id)
}

/// A new session of `token`, made today, with a random id; `None` without random
/// numbers.
pub fn new_session(token: &str) -> Option<String> {
    let mut id = [0u8; 12];
    getrandom::fill(&mut id)
        .inspect_err(|e| tracing::warn!("no random numbers for a browser session: {e}"))
        .ok()?;
    Some(session_of(token, &session_id(today(), &instance_file::hex(&id))))
}

/// A session's id: the day it was made, then 24 random hex digits.
pub fn session_id(day: u32, random: &str) -> String {
    format!("{day:08x}{random}")
}

/// Days since 1970, the clock of the sessions.
pub fn today() -> u32 {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    u32::try_from(secs / 86_400).unwrap_or(u32::MAX)
}

/// The session `id` of `token` (see the module notes): `<id>.<mac>`.
pub fn session_of(token: &str, id: &str) -> String {
    signed(SESSION_CONTEXT, token, id)
}

/// Compares in a time that doesn't depend on where the two differ.
fn same(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() || a.is_empty() {
        return false;
    }
    let diff = a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y));
    std::hint::black_box(diff) == 0
}

/// 256 random bits from the system's random source, as hex.
fn new_token() -> io::Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| io::Error::other(format!("no random numbers for a token: {e}")))?;
    Ok(instance_file::hex(&bytes))
}

/// A token for a run whose token no program can read (no folder to keep it in, no
/// random numbers): the API stays closed to this PC rather than open.
pub fn unknown() -> String {
    new_token().unwrap_or_else(|_| instance_file::nonce() + &instance_file::nonce())
}

/// Writes the token file: whole or not at all, only the account may read it, never
/// through a link while the service has administrator rights (see
/// `candela_games::files`).
fn write(file: &Path, token: &str) -> io::Result<()> {
    candela_games::files::write_private(file, format!("{token}\n").as_bytes())
}

/// The token for the account whose local app data is `local_data`: the one in its
/// file, or a new one when there is none (or it can't be read). The file is
/// written either way, so its protection is the account's alone again. When it
/// can't be written, the token works for this run only (logged): the account's
/// programs can't read it then.
pub fn load(local_data: &Path) -> (String, Option<PathBuf>) {
    let file = local_token_file::path(local_data);
    let kept = candela_games::files::read_text(&file, 4096)
        .ok()
        .and_then(|text| local_token_file::parse(&text));
    let token = match kept {
        Some(token) => token,
        None => match new_token() {
            Ok(token) => token,
            Err(e) => {
                tracing::error!("{e}: programs on this PC can't use Candela's API in this run");
                return (unknown(), None);
            }
        },
    };
    match write(&file, &token) {
        Ok(()) => (token, Some(file)),
        Err(e) => {
            tracing::warn!(
                "cannot write the local token to {}: {e}; programs on this PC can't sign in to Candela in this run",
                file.display()
            );
            (token, None)
        }
    }
}

/// The token this account's programs show, from its file; `None` when it can't
/// be read (no service has made one yet, or another account's file).
pub fn own_token() -> Option<String> {
    local_token_file::read(&crate::instance::local_data()?).ok()
}

/// `Authorization: Bearer <token>` and its line end for a request Candela's own
/// commands write by hand; nothing when there is no token to show. Only for a
/// request sent right after [`crate::instance::running`] found the service.
pub fn auth_line() -> String {
    own_token().map(|t| local_token_file::header_line(&t)).unwrap_or_default()
}

/// The address that opens the website at `addr` signed in: a ticket's
/// `/local?ticket=…`, asked for with this account's token. Only for an `addr`
/// that [`crate::instance::running`] has just found. Without a token or a
/// ticket (an older service), the website's own address: it then says how to sign
/// in.
pub fn signed_in_url(addr: SocketAddr) -> String {
    let base = crate::desktop::ui_url(&addr.to_string());
    match own_token().and_then(|token| ask_ticket(addr, &token)) {
        Some(ticket) => format!("{base}local?ticket={ticket}"),
        None => base,
    }
}

/// `POST /api/local/ticket` at `addr` with `token`: the ticket.
fn ask_ticket(addr: SocketAddr, token: &str) -> Option<String> {
    let timeout = Duration::from_secs(3);
    let mut stream = TcpStream::connect_timeout(&addr, timeout).ok()?;
    stream.set_read_timeout(Some(timeout)).ok()?;
    stream.set_write_timeout(Some(timeout)).ok()?;
    let host = match addr {
        SocketAddr::V6(a) => format!("[{}]:{}", a.ip(), a.port()),
        a => a.to_string(),
    };
    let request = format!(
        "POST /api/local/ticket HTTP/1.0\r\nHost: {host}\r\nUser-Agent: candela/{}\r\n{}Content-Length: 0\r\nConnection: close\r\n\r\n",
        env!("CARGO_PKG_VERSION"),
        local_token_file::header_line(token),
    );
    stream.write_all(request.as_bytes()).ok()?;
    let mut reply = Vec::new();
    let _ = stream.take(1 << 16).read_to_end(&mut reply);
    let text = String::from_utf8_lossy(&reply);
    let (head, body) = text.split_once("\r\n\r\n")?;
    let status_line = head.lines().next()?;
    if !(status_line.starts_with("HTTP/1.") && status_line.contains(" 200 ")) {
        return None;
    }
    let v: serde_json::Value = serde_json::from_str(body).ok()?;
    let ticket = v.get("ticket")?.as_str()?;
    ticket.bytes().all(|b| b.is_ascii_hexdigit()).then(|| ticket.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("candela-local-token-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Made once, then the same at every start; only the account may read it.
    #[test]
    fn the_token_is_made_once_and_kept() {
        let local = temp_dir("kept");
        let (first, file) = load(&local);
        assert!(local_token_file::valid(&first) && first.len() == 64, "{first}");
        assert_eq!(file.as_deref(), Some(local_token_file::path(&local).as_path()));
        assert_eq!(local_token_file::read(&local).unwrap(), first);
        // The next start (a restart, an update) keeps it.
        let (again, _) = load(&local);
        assert_eq!(again, first);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let path = local_token_file::path(&local);
            let mode = || std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(), 0o600);
            // Opened up by something else: the next start makes it the account's
            // alone again, with the same token.
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
            assert_eq!(load(&local).0, first);
            assert_eq!(mode(), 0o600);
        }
        // A damaged file: a new token.
        std::fs::write(local_token_file::path(&local), "damaged").unwrap();
        let (fresh, _) = load(&local);
        assert_ne!(fresh, first);
        assert_eq!(local_token_file::read(&local).unwrap(), fresh);
        let _ = std::fs::remove_dir_all(&local);
    }

    #[test]
    fn a_new_token_replaces_the_old_one_in_the_file() {
        let local = temp_dir("rotate");
        let (token, file) = load(&local);
        let state = LocalToken::open();
        assert!(state.is_open() && !state.accepts(&token) && !state.accepts(""));
        assert_eq!(state.rotate().unwrap(), None, "nothing to change while open");
        state.require(token.clone(), file);
        assert!(!state.is_open() && state.accepts(&token) && state.accepts(&format!(" {token} ")));
        assert!(!state.accepts(&token[1..]) && !state.accepts(""));
        let ticket = state.ticket().unwrap();
        let new = state.rotate().unwrap().unwrap();
        assert_ne!(new, token);
        assert!(state.accepts(&new) && !state.accepts(&token));
        let id = session_id(today(), &"1".repeat(24));
        assert!(!state.accepts_session(&session_of(&token, &id)), "sessions of the old token end");
        assert!(state.accepts_session(&session_of(&new, &id)));
        assert_eq!(local_token_file::read(&local).unwrap(), new);
        assert!(!state.redeem(&ticket), "tickets made before are void");
        let _ = std::fs::remove_dir_all(&local);
    }

    /// While a new token is written, requests are checked against the old one: none
    /// waits for the disk.
    #[test]
    fn requests_are_checked_while_a_new_token_is_written() {
        let local = temp_dir("rotate-slow");
        let (token, file) = load(&local);
        let state = std::sync::Arc::new(LocalToken::open());
        state.require(token.clone(), file);
        let disk = state.slow_disk();
        let other = std::sync::Arc::clone(&state);
        let rotation = std::thread::spawn(move || other.rotate().unwrap().unwrap());
        let (tx, rx) = std::sync::mpsc::channel();
        let other = std::sync::Arc::clone(&state);
        let old = token.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            let _ = tx.send(other.accepts(&old));
        });
        let checked = rx.recv_timeout(Duration::from_secs(30));
        drop(disk);
        let new = rotation.join().unwrap();
        assert_eq!(checked, Ok(true));
        assert!(state.accepts(&new) && !state.accepts(&token));
        assert_eq!(local_token_file::read(&local).unwrap(), new);
        let _ = std::fs::remove_dir_all(&local);
    }

    #[test]
    fn a_session_ends_after_a_month_without_use() {
        let token = "ab".repeat(32);
        let state = LocalToken::open();
        state.require(token.clone(), None);
        let made = |day: u32| session_of(&token, &session_id(day, &"2".repeat(24)));
        let today = 20_000;
        assert_eq!(state.session_age(&made(today), today), Some(0));
        assert_eq!(state.session_age(&made(today - 29), today), Some(29));
        assert_eq!(state.session_age(&made(today - SESSION_IDLE), today), None, "a month unused");
        assert_eq!(state.session_age(&made(today + 1), today), None, "not made yet");
        assert!(state.accepts_session(&state.session().unwrap()), "a new one is today's");
        // Renewed with the token that took it: none for today's, and none once the
        // token changed.
        assert_eq!(state.renewed(&made(today), today), None);
        let renewed = state.renewed(&made(today - 3), today).unwrap();
        assert!(renewed.starts_with(&session_id(super::today(), "")) && state.accepts_session(&renewed));
        state.require("cd".repeat(32), None);
        assert_eq!(state.renewed(&made(today - 3), today), None);
    }

    #[test]
    fn a_page_key_and_an_older_session_are_their_own_and_end_with_the_token() {
        let token = "ab".repeat(32);
        let state = LocalToken::open();
        assert_eq!(state.page_key(), None, "none while open");
        state.require(token.clone(), None);
        let key = state.page_key().unwrap();
        assert!(state.accepts_page_key(&key) && !state.accepts_page_key(&key[1..]) && !state.accepts_page_key(""));
        assert!(!state.accepts_session(&key) && !key.contains(&token), "a key is no session");
        let id = session_id(20_000, &"3".repeat(24));
        let older = older_session_of(&token, &id);
        assert_eq!(state.older_session_age(&older, 20_002), Some(2));
        assert_eq!(state.session_age(&older, 20_002), None, "an older session alone isn't enough");
        assert_eq!(state.older_session_age(&session_of(&token, &id), 20_002), None);
        assert_eq!(state.older_session_age(&older, 20_000 + SESSION_IDLE), None, "a month after");
        state.require("cd".repeat(32), None);
        assert!(!state.accepts_page_key(&key));
        assert_eq!(state.older_session_age(&older, 20_002), None);
    }

    #[test]
    fn a_session_is_not_the_token_and_ends_with_it() {
        let token = "ab".repeat(32);
        let state = LocalToken::open();
        assert_eq!(state.session(), None, "no sessions while open");
        state.require(token.clone(), None);
        let session = state.session().unwrap();
        let (id, mac) = session.split_once('.').unwrap();
        assert_eq!((id.len(), mac.len()), (32, 64));
        assert!(!session.contains(&token));
        assert_ne!(session, state.session().unwrap(), "each its own id");
        assert!(state.accepts_session(&session) && state.accepts_session(&format!(" {session} ")));
        // Not the token's: the token itself, a session as Bearer, a changed one.
        assert!(!state.accepts_session(&token) && !state.accepts(&session));
        let mut forged = session.clone().into_bytes();
        let last = forged.len() - 1;
        forged[last] = if forged[last] == b'0' { b'1' } else { b'0' };
        assert!(!state.accepts_session(std::str::from_utf8(&forged).unwrap()));
        assert!(!state.accepts_session(&format!("{}.{mac}", "0".repeat(32))));
        assert!(!state.accepts_session(&session.to_uppercase()) && !state.accepts_session("") && !state.accepts_session("."));
        // The same token after a restart: the session still holds.
        let restarted = LocalToken::open();
        restarted.require(token.clone(), None);
        assert!(restarted.accepts_session(&session));
        // Another token (a new one, or another account's service): out.
        let other = LocalToken::open();
        other.require("cd".repeat(32), None);
        assert!(!other.accepts_session(&session));
    }

    #[test]
    fn a_ticket_works_once_and_not_for_long() {
        let state = LocalToken::open();
        state.require("ab".repeat(32), None);
        let start = Instant::now();
        let a = state.ticket_at(start).unwrap();
        let b = state.ticket_at(start).unwrap();
        assert_ne!(a, b);
        assert_eq!(a.len(), 32);
        assert!(state.redeem_at(&a, start + Duration::from_secs(1)));
        assert!(!state.redeem_at(&a, start + Duration::from_secs(2)), "once only");
        assert!(!state.redeem_at(&b, start + TICKET_LIFE), "expired");
        assert!(!state.redeem_at("", start) && !state.redeem_at("00", start));
        // Many tickets: the oldest goes.
        let first = state.ticket_at(start).unwrap();
        for _ in 0..MAX_TICKETS {
            state.ticket_at(start).unwrap();
        }
        assert!(!state.redeem_at(&first, start));
    }
}
