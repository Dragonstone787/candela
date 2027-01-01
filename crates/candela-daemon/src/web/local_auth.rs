//! Signing in programs on this PC. The service may run with administrator rights,
//! and every account and program on the PC can reach 127.0.0.1, so a request to the
//! API from this PC needs the local token (`local_token.rs`) as `Authorization:
//! Bearer <token>` (scripts, Candela's own programs), or a browser session made
//! from it in the cookie `candela_local_<port>` (HttpOnly, SameSite=Strict, Path=/).
//! The cookie never holds the token: it holds `<id>.<mac>`, the MAC of a random id
//! with the token as its key, which the service checks against the current token
//! (so it outlasts a restart, and a new token ends it). A session is no token:
//! as Bearer it is refused. Both are compared in constant time. WebSocket upgrades
//! (`/api/live`) count as requests to the API. Without either the answer is 401
//! with `"local": true`, and the website says how to sign in.
//!
//! A browser gets its session from a one-time ticket: a program that has the token
//! asks `POST /api/local/ticket` for one and opens `/local?ticket=…`, which sets
//! the cookie and goes on to the website (the address's `#/route`, if any, stays).
//!
//! The cookie is only half. Browsers send it to every port of this PC, so a server
//! on another one (another account's, one in a container or behind a forwarded
//! port) could take it and send its own requests with it. The page that `/local`
//! opens also gets a key (`local_token::LocalToken::page_key`) and keeps it in its
//! own storage, which is separate for each port. It sends the key as the header
//! `X-Candela-Key`, as the WebSocket subprotocol `candela-key.<key>` (with
//! `candela`, which the service answers with), and in the address as `candela_key`
//! where a link can carry no header (a download). A cookie without the key is good
//! only for the website's files and a few pictures that hold nothing private
//! ([`picture`]). The token as Bearer needs nothing else, for every route and for
//! `/api/live`. A session from before pages had a key trades itself for a key and a
//! new session (`POST /api/local/key`), so a page that was open during the update
//! goes on by itself.
//! A ticket works once and for 10 seconds. On a PC that several accounts use, the
//! link is in the browser's command line while it starts (`candela open`, the tray
//! app's "open in the browser"), where the other accounts' programs can read it in
//! that moment; whoever opens it first gets a browser session, never the token, and
//! the browser it was meant for is then not signed in and says so.
//!
//! Requests from other computers are the pairing code's (`pairing.rs`, which comes
//! first): the local token never counts for them.
//!
//! Open without the token, from this PC:
//! - the website's files (everything outside `/api/`): a browser must load the
//!   page that says how to sign in; they hold nothing private;
//! - `/local`: it takes a ticket, which only a holder of the token (or of a
//!   session) can get, and gives a session, never the token;
//! - `/pair` and `POST /api/pair`: pairing for other computers, which needs the
//!   pairing code;
//! - adapter pushes (`/api/adapters/{id}/push`): games' state integrations send
//!   them from a URL in the game's own files, which can carry no header; each push
//!   needs its adapter's own token, and only takes game state in;
//! - `GET /api/status`, reduced to what finds and proves the instance (the
//!   version, `uptime_s`, the instance id, the proof for a `nonce`, and
//!   `signed_in: false`): the tray app, `candela open`, Setup, the updater's trial
//!   and the Stream Deck plugin look for the service with it before they have
//!   anything else, and the website learns from it that it must sign in. With the
//!   token it is the whole status.
//!
//! `--open-local-api` leaves the API open to this PC as before (a WARN at start);
//! it is a start option only.

use super::pairing::{bearer, cookie_value, is_push};
use super::{ApiError, ApiResult, Peer, St, from_this_pc, on_this_pc};
use crate::state::AppState;
use axum::extract::{ConnectInfo, Query, Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::Next;
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;
use std::net::SocketAddr;
use std::sync::Arc;

/// How long a browser keeps its session: as long as the service takes it unused
/// (see `local_token::SESSION_IDLE`); each day it is used it gets a new one.
const COOKIE_MAX_AGE: u32 = crate::local_token::SESSION_IDLE * 24 * 3600;

/// A request the API may answer in full: from this PC with the token (or while
/// the local API is open), or from another computer past the pairing check.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SignedIn;

pub(super) fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/local", get(view))
        .route("/api/local/ticket", post(ticket))
        .route("/api/local/rotate", post(rotate))
        .route("/api/local/key", post(trade))
        .route("/local", get(sign_in))
}

/// The header a page sends its key in.
pub(crate) const KEY_HEADER: &str = "x-candela-key";
/// The WebSocket subprotocol the website asks for, which the service answers with.
pub(crate) const LIVE_PROTOCOL: &str = "candela";
/// What the WebSocket subprotocol that carries the page's key starts with.
const KEY_PROTOCOL: &str = "candela-key.";
/// The address's parameter that carries the page's key where a link can carry no header.
const KEY_PARAM: &str = "candela_key";

/// How a request from this PC signs in (see the module notes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Access {
    /// The token as Bearer, or a session with its page's key: the whole API.
    Full,
    /// A session alone: the website's files and the pictures of [`picture`].
    Half,
    /// A session from before pages had a key: only to trade for one.
    Older,
    /// Nothing that counts.
    Out,
}

/// How `req` signs in with `local`'s token. A Bearer value that is no token (a
/// pairing code, a session) doesn't hide the cookie; a wrong token does.
fn access(req: &Request, local: &crate::local_token::LocalToken) -> Access {
    let headers = req.headers();
    if let Some(token) = bearer(headers).filter(|b| crate::local_token_file::valid(b)) {
        return if local.accepts(&token) { Access::Full } else { Access::Out };
    }
    let Some(cookie) = cookie_value(headers, &cookie_name(headers)) else {
        return Access::Out;
    };
    if local.accepts_session(&cookie) {
        let get = req.method() == axum::http::Method::GET;
        if page_key(req).is_some_and(|key| local.accepts_page_key(&key)) || get && picture(req.uri().path()) {
            Access::Full
        } else {
            Access::Half
        }
    } else if local.older_session_age(&cookie, crate::local_token::today()).is_some() {
        Access::Older
    } else {
        Access::Out
    }
}

/// The page's key a request carries: the header, the WebSocket subprotocol, or (a
/// GET's link) the address's parameter.
fn page_key(req: &Request) -> Option<String> {
    let headers = req.headers();
    let header = headers.get(KEY_HEADER).and_then(|v| v.to_str().ok()).map(str::to_string);
    let protocol = || {
        headers
            .get_all(header::SEC_WEBSOCKET_PROTOCOL)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|v| v.split(','))
            .find_map(|p| p.trim().strip_prefix(KEY_PROTOCOL).map(str::to_string))
    };
    let param = || {
        (req.method() == axum::http::Method::GET)
            .then(|| req.uri().query())
            .flatten()
            .and_then(|q| q.split('&').find_map(|pair| pair.strip_prefix(KEY_PARAM)?.strip_prefix('=')))
            .map(str::to_string)
    };
    header.or_else(protocol).or_else(param)
}

/// Pictures a page shows as `<img>`, which can carry no header: those of the
/// makers' packages, games' and programs' icons and art. Nothing private: what a
/// cookie alone may still read.
fn picture(path: &str) -> bool {
    let under = |prefix: &str| path.strip_prefix(prefix).is_some_and(|rest| !rest.is_empty());
    (path.starts_with("/api/makers/") && path.split('/').nth(4) == Some("files"))
        || under("/api/games/icons/")
        || under("/api/games/art/")
        || under("/api/programs/icons/")
        || path.strip_prefix("/api/audio/apps/").is_some_and(|rest| rest.ends_with("/icon") && rest.len() > "/icon".len())
}

/// Whether `path` stays open to this PC without the token (see the module's
/// description; `/api/status` answers in part).
fn open(path: &str) -> bool {
    let api = path == "/api" || path.starts_with("/api/");
    !api || path == "/api/pair" || path == "/api/status" || is_push(path)
}

/// Lets a request from this PC to the API through only with the local token (see
/// the module's description), and marks those the API may answer in full.
pub(super) async fn middleware(State(s): St, mut req: Request, next: Next) -> Response {
    let here = req
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .is_some_and(|ConnectInfo(addr)| on_this_pc(addr));
    let path = req.uri().path().to_string();
    let access = if !here || s.local_token.is_open() { Access::Full } else { access(&req, &s.local_token) };
    if access == Access::Older && path == "/api/local/key" {
        req.extensions_mut().insert(OlderSession);
        return next.run(req).await;
    }
    if access == Access::Full {
        // A browser's session made on an earlier day: today's in its place, so only
        // one left unused for a month ends.
        // Made before the request runs, so a new token meanwhile ends this one too.
        let renewed = (here && bearer(req.headers()).is_none())
            .then(|| cookie_value(req.headers(), &cookie_name(req.headers())))
            .flatten()
            .and_then(|old| s.local_token.renewed(&old, crate::local_token::today()))
            .and_then(|session| cookie(req.headers(), &session).parse::<header::HeaderValue>().ok());
        req.extensions_mut().insert(SignedIn);
        let mut response = next.run(req).await;
        // An answer that sets the cookie itself (a new token) keeps its own.
        if let Some(value) = renewed
            && !response.headers().contains_key(header::SET_COOKIE)
        {
            response.headers_mut().insert(header::SET_COOKIE, value);
        }
        return response;
    }
    if open(&path) {
        return next.run(req).await;
    }
    if bearer(req.headers()).is_some() {
        // A script with a wrong or old token; written once in a while.
        static LOG: super::RateLimit = super::RateLimit::new(std::time::Duration::from_secs(60));
        if let Some(skipped) = LOG.pass() {
            tracing::info!("refused {path:?}: a wrong local token came from this PC{}", super::and_more(skipped));
        }
    }
    let body = Json(json!({
        "error": "sign in to Candela on this PC first: open Candela from its tray icon or run `candela open`; scripts send the token `candela token` prints as `Authorization: Bearer <token>`",
        "local": true,
    }));
    (
        StatusCode::UNAUTHORIZED,
        [(header::WWW_AUTHENTICATE, "Bearer realm=\"Candela\"")],
        body,
    )
        .into_response()
}

/// A request with a session from before pages had a key, let through to trade it.
#[derive(Clone, Copy, Debug)]
struct OlderSession;

/// The cookie's name, with the service's port: browsers keep cookies per host, not
/// per port, and two services on one PC (two accounts') each have their own token.
fn cookie_name(headers: &HeaderMap) -> String {
    format!(
        "candela_local_{}",
        crate::request_checks::host_port(headers).unwrap_or(80)
    )
}

/// The cookie that signs a browser in with `session` (never the token): only for
/// this service's requests (not for scripts on the page, nor sent from other
/// sites).
fn cookie(headers: &HeaderMap, session: &str) -> String {
    format!(
        "{}={session}; Path=/; Max-Age={COOKIE_MAX_AGE}; HttpOnly; SameSite=Strict",
        cookie_name(headers)
    )
}

/// `GET /api/local`: whether the local API is open (`--open-local-api`), and the
/// file that has the token. From this PC only.
async fn view(State(s): St, peer: Option<Peer>) -> ApiResult {
    from_this_pc(peer)?;
    Ok(Json(json!({
        "open": s.local_token.is_open(),
        "file": s.local_token.file().map(|f| f.display().to_string()),
    })))
}

/// `POST /api/local/ticket` (with the token, or a browser's session): a one-time
/// ticket for `/local?ticket=…`, valid for 10 seconds. From this PC only.
async fn ticket(State(s): St, peer: Option<Peer>) -> ApiResult {
    from_this_pc(peer)?;
    let ticket = s.local_token.ticket().map_err(ApiError::internal)?;
    Ok(Json(json!({
        "ticket": ticket,
        "link": format!("/local?ticket={ticket}"),
        "expires_s": crate::local_token::TICKET_LIFE.as_secs(),
    })))
}

/// `POST /api/local/rotate` (with the token): a new token. Every browser and
/// script signed in with the old one must sign in again; the browser that asked
/// gets a session of the new one. From this PC only.
async fn rotate(State(s): St, peer: Option<Peer>, headers: HeaderMap) -> Response {
    if let Err(e) = from_this_pc(peer) {
        return e.into_response();
    }
    match s.local_token.rotate() {
        Ok(Some(token)) => {
            // This PC's pages' live connections end too: they open again with the new session.
            s.live_ends[1].fetch_add(1, std::sync::atomic::Ordering::AcqRel);
            tracing::info!("a new local token: browsers and scripts on this PC sign in again");
            let file = s.local_token.file().map(|f| f.display().to_string());
            // The page that asked keeps working: a key of the new token with its new session.
            let key = s.local_token.page_key();
            let body = Json(json!({ "ok": true, "file": file, "key": key }));
            match crate::local_token::new_session(&token) {
                Some(session) => ([(header::SET_COOKIE, cookie(&headers, &session))], body).into_response(),
                None => body.into_response(),
            }
        }
        Ok(None) => ApiError(
            StatusCode::CONFLICT,
            "the local API is open in this run (--open-local-api): there is no token to change".into(),
        )
        .into_response(),
        Err(e) => ApiError::internal(format!("cannot make a new local token: {e}")).into_response(),
    }
}

/// `POST /api/local/key`: a page's key. With a session from before pages had a key
/// (see the module notes), also a session of today in the cookie, in place of that
/// one; with the token, or a session and its key, a key alone. A session alone gets
/// none: the middleware refuses it. From this PC only.
async fn trade(State(s): St, peer: Option<Peer>, headers: HeaderMap, older: Option<axum::Extension<OlderSession>>) -> Response {
    if let Err(e) = from_this_pc(peer) {
        return e.into_response();
    }
    let Some(key) = s.local_token.page_key() else {
        return ApiError::bad("the local API is open in this run (--open-local-api): pages need no key").into_response();
    };
    let body = Json(json!({ "key": key }));
    match older.and_then(|_| s.local_token.session()) {
        Some(session) => {
            tracing::info!("a page signed in before pages had a key got one");
            ([(header::SET_COOKIE, cookie(&headers, &session))], body).into_response()
        }
        None => body.into_response(),
    }
}

#[derive(Deserialize)]
struct SignInQuery {
    ticket: String,
}

/// `GET /local?ticket=…`: signs the browser that opens it in (a session in the
/// cookie, see the module notes) and goes
/// on to the website, the route in the address's `#…` too (browsers keep it across
/// the redirect). A ticket that is wrong, used or expired goes on without the
/// cookie: the website then says how to sign in. From this PC only.
async fn sign_in(State(s): St, peer: Option<Peer>, headers: HeaderMap, Query(q): Query<SignInQuery>) -> Response {
    if let Err(e) = from_this_pc(peer) {
        return e.into_response();
    }
    let to_site = [(header::LOCATION, "/".to_string()), (header::CACHE_CONTROL, "no-store".to_string())];
    if !s.local_token.redeem(&q.ticket) {
        tracing::info!("a sign-in link with a wrong or used ticket was opened");
        return (StatusCode::SEE_OTHER, to_site).into_response();
    }
    match s.local_token.session().zip(s.local_token.page_key()) {
        Some((session, key)) => (
            [(header::SET_COOKIE, cookie(&headers, &session)), (header::CACHE_CONTROL, "no-store".to_string())],
            Html(key_page(&key)),
        )
            .into_response(),
        None => (StatusCode::SEE_OTHER, to_site).into_response(),
    }
}

/// Where the page's key is kept in the browser (`web/js/lib/page-key.js`).
pub(crate) const KEY_STORE: &str = "candela.pageKey";

/// The page `/local` answers with: it keeps the page's `key` in the browser's storage
/// of this address and goes on to the website, the route in the address's `#…` too.
/// The key is hex and a dot: nothing in it can end the script.
fn key_page(key: &str) -> String {
    format!(
        "<!doctype html><meta charset=\"utf-8\"><title>Candela</title>\
         <script>try{{localStorage.setItem(\"{KEY_STORE}\",\"{key}\")}}catch(e){{}}location.replace(\"/\"+location.hash)</script>"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_open_list_is_short() {
        for path in ["/", "/index.html", "/js/main.js", "/local", "/pair", "/apix", "/api/pair", "/api/status", "/api/adapters/cs2/push"] {
            assert!(open(path), "{path}");
        }
        for path in [
            "/api",
            "/api/",
            "/api/devices",
            "/api/live",
            "/api/local/ticket",
            "/api/local/rotate",
            "/api/pairing",
            "/api/status/x",
            "/api/adapters/cs2",
            "/api/adapters/a/b/push",
        ] {
            assert!(!open(path), "{path}");
        }
    }

    /// A request from this PC with `headers` (name, value) to `uri`.
    fn req(method: &str, uri: &str, headers: &[(&str, String)]) -> Request {
        let mut b = Request::builder().method(method).uri(uri).header(header::HOST, "127.0.0.1:7733");
        for (k, v) in headers {
            b = b.header(*k, v.as_str());
        }
        b.body(axum::body::Body::empty()).unwrap()
    }

    #[test]
    fn the_token_alone_or_a_session_with_its_pages_key() {
        let token = "ab".repeat(32);
        let local = crate::local_token::LocalToken::open();
        local.require(token.clone(), None);
        let session = local.session().unwrap();
        let key = local.page_key().unwrap();
        let jar = format!("candela_pairing_7733=CODE; candela_local_7734=WRONG; candela_local_7733={session}");
        let cookie = ("cookie", jar.clone());
        assert_eq!(access(&req("GET", "/api/devices", &[]), &local), Access::Out);
        assert_eq!(access(&req("GET", "/api/devices", std::slice::from_ref(&cookie)), &local), Access::Half, "the cookie is half");
        let with_key = [cookie.clone(), ("x-candela-key", key.clone())];
        assert_eq!(access(&req("POST", "/api/devices", &with_key), &local), Access::Full);
        let live = [cookie.clone(), ("sec-websocket-protocol", format!("candela, candela-key.{key}"))];
        assert_eq!(access(&req("GET", "/api/live", &live), &local), Access::Full);
        let link = format!("/api/setup/backups/a.candela-setup?x=1&candela_key={key}");
        assert_eq!(access(&req("GET", &link, std::slice::from_ref(&cookie)), &local), Access::Full);
        assert_eq!(access(&req("POST", &link, std::slice::from_ref(&cookie)), &local), Access::Half, "in the address for links only");
        // Another token's key, or the session as key: half.
        let other = format!("{}.{}", &key[..24], "0".repeat(64));
        assert_eq!(access(&req("GET", "/api/devices", &[cookie.clone(), ("x-candela-key", other)]), &local), Access::Half);
        assert_eq!(access(&req("GET", "/api/devices", &[cookie.clone(), ("x-candela-key", session.clone())]), &local), Access::Half);
        // A key without the session: nothing.
        assert_eq!(access(&req("GET", "/api/devices", &[("x-candela-key", key.clone())]), &local), Access::Out);
        // Pictures a page shows as <img>: with the cookie alone.
        for path in ["/api/games/icons/x", "/api/games/art/x/hero", "/api/programs/icons/steam/1", "/api/audio/apps/a.exe/icon?v=1", "/api/makers/m/files/a.png"] {
            assert_eq!(access(&req("GET", path, std::slice::from_ref(&cookie)), &local), Access::Full, "{path}");
            assert_eq!(access(&req("DELETE", path, std::slice::from_ref(&cookie)), &local), Access::Half, "{path}");
        }
        for path in ["/api/lcd/pictures/x", "/api/makers/m", "/api/games/icons/", "/api/audio/apps/icon", "/api/micfx/test-recording/a.wav"] {
            assert_eq!(access(&req("GET", path, std::slice::from_ref(&cookie)), &local), Access::Half, "{path}");
        }
        // The token as Bearer: alone; a pairing code or a session as Bearer doesn't hide the cookie.
        let bearer = |b: String| ("authorization", b);
        assert_eq!(access(&req("GET", "/api/devices", &[bearer(format!("Bearer {token}"))]), &local), Access::Full);
        for b in ["Bearer ABCD-EFGH".to_string(), format!("Bearer {session}")] {
            assert_eq!(access(&req("GET", "/api/devices", &[bearer(b.clone()), with_key[0].clone(), with_key[1].clone()]), &local), Access::Full);
            assert_eq!(access(&req("GET", "/api/devices", &[bearer(b)]), &local), Access::Out);
        }
        // A wrong token does.
        assert_eq!(access(&req("GET", "/api/devices", &[bearer(format!("bearer {}", "cd".repeat(32))), with_key[0].clone(), with_key[1].clone()]), &local), Access::Out);
        // The token in the cookie is no session.
        assert_eq!(access(&req("GET", "/api/devices", &[("cookie", format!("candela_local_7733={token}"))]), &local), Access::Out);
        // A session from before pages had a key: only to trade.
        let id = crate::local_token::session_id(crate::local_token::today(), &"4".repeat(24));
        let older = format!("candela_local_7733={}", crate::local_token::older_session_of(&token, &id));
        assert_eq!(access(&req("GET", "/api/devices", &[("cookie", older), ("x-candela-key", key)]), &local), Access::Older);
        let mut h = HeaderMap::new();
        h.insert(header::HOST, "127.0.0.1:7733".parse().unwrap());
        assert!(super::cookie(&h, &session).starts_with(&format!("candela_local_7733={session}; Path=/;")));
        assert!(super::cookie(&h, &session).ends_with("HttpOnly; SameSite=Strict"));
    }

    #[test]
    fn the_sign_in_page_keeps_the_key_and_goes_on() {
        let page = key_page("00ff.ab");
        assert!(page.contains("localStorage.setItem(\"candela.pageKey\",\"00ff.ab\")"), "{page}");
        assert!(page.contains("location.replace(\"/\"+location.hash)"), "{page}");
    }
}
