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
use axum::response::{IntoResponse, Response};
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
        .route("/local", get(sign_in))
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
    let path = req.uri().path();
    let signed_in = !here || s.local_token.is_open() || signs_in(req.headers(), &s.local_token);
    if signed_in {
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
    if open(path) {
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

/// Whether a request carries the token as `Authorization: Bearer <token>`, or else
/// a session of it in this service's cookie. A Bearer value that is no token (a
/// pairing code, a session) doesn't hide the cookie; a wrong token does.
fn signs_in(headers: &HeaderMap, local: &crate::local_token::LocalToken) -> bool {
    match bearer(headers).filter(|b| crate::local_token_file::valid(b)) {
        Some(token) => local.accepts(&token),
        None => cookie_value(headers, &cookie_name(headers)).is_some_and(|c| local.accepts_session(&c)),
    }
}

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
            let body = Json(json!({ "ok": true, "file": file }));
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
    match s.local_token.session() {
        Some(session) => (StatusCode::SEE_OTHER, [(header::SET_COOKIE, cookie(&headers, &session))], to_site).into_response(),
        None => (StatusCode::SEE_OTHER, to_site).into_response(),
    }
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

    #[test]
    fn the_token_as_bearer_or_a_session_in_this_services_cookie() {
        let token = "ab".repeat(32);
        let local = crate::local_token::LocalToken::open();
        local.require(token.clone(), None);
        let session = local.session().unwrap();
        let mut h = HeaderMap::new();
        h.insert(header::HOST, "127.0.0.1:7733".parse().unwrap());
        assert!(!signs_in(&h, &local));
        h.insert(
            header::COOKIE,
            format!("candela_pairing_7733=CODE; candela_local_7734=WRONG; candela_local_7733={session}").parse().unwrap(),
        );
        assert!(signs_in(&h, &local));
        // A pairing code or a session as Bearer (no token) doesn't hide the cookie.
        for b in ["Bearer ABCD-EFGH".to_string(), format!("Bearer {session}")] {
            h.insert(header::AUTHORIZATION, b.parse().unwrap());
            assert!(signs_in(&h, &local));
        }
        // A wrong token does.
        h.insert(header::AUTHORIZATION, format!("bearer {}", "cd".repeat(32)).parse().unwrap());
        assert!(!signs_in(&h, &local));
        h.insert(header::AUTHORIZATION, format!("bearer {token}").parse().unwrap());
        assert!(signs_in(&h, &local));
        // The token in the cookie is no session; a session as Bearer is no token.
        let mut h = HeaderMap::new();
        h.insert(header::HOST, "127.0.0.1:7733".parse().unwrap());
        h.insert(header::COOKIE, format!("candela_local_7733={token}").parse().unwrap());
        assert!(!signs_in(&h, &local));
        let mut h = HeaderMap::new();
        h.insert(header::AUTHORIZATION, format!("Bearer {session}").parse().unwrap());
        assert!(!signs_in(&h, &local));
        let mut h = HeaderMap::new();
        h.insert(header::HOST, "127.0.0.1:7733".parse().unwrap());
        assert!(cookie(&h, &session).starts_with(&format!("candela_local_7733={session}; Path=/;")));
        assert!(cookie(&h, &session).ends_with("HttpOnly; SameSite=Strict"));
    }
}
