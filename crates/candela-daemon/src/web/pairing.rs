//! Pairing browsers and tools on other computers. While the service listens on the
//! network (`bind` beyond 127.0.0.1, or this PC's Tailscale address, `tailscale.rs`),
//! a request to the API from another computer
//! needs the pairing code Settings shows on this PC: in the cookie that `POST
//! /api/pair` (or the link `/pair?code=…`) sets, or as `Authorization: Bearer
//! <code>` (scripts and tools). This PC never needs the pairing code: its programs
//! sign in with the local token instead (`local_auth.rs`, which comes after this
//! check), and the local token never counts from another computer.
//!
//! Open to anyone: the website itself (everything outside `/api/`), so a browser can
//! ask for the code; `POST /api/pair`; and adapter pushes (`/api/adapters/{id}/push`),
//! which carry their adapter's own token. The Host and Origin checks in
//! `request_checks.rs` apply before this, as for every request.

use super::{ApiError, ApiJson, ApiResult, Peer, St, from_this_pc, lock, on_this_pc};
use crate::state::AppState;
use axum::extract::{ConnectInfo, Query, Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::sync::Arc;

/// Crockford's base 32: no I, L, O or U, so a code read off the screen is typed right.
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
/// Characters in a code: 20 of 5 random bits each.
const CODE_LEN: usize = 20;
/// How long a browser stays paired (a year, so in practice until the code changes).
const COOKIE_MAX_AGE: u32 = 365 * 24 * 3600;

pub(super) fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/pairing", get(view))
        .route("/api/pairing/rotate", post(rotate))
        .route("/api/pair", post(pair))
        .route("/pair", get(pair_link))
}

/// Lets a request to the API from another computer through only with the pairing
/// code (see the module's description).
pub(super) async fn middleware(State(s): St, req: Request, next: Next) -> Response {
    let path = req.uri().path();
    let open = !path.starts_with("/api/") || path == "/api/pair" || is_push(path);
    let here = req
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .is_some_and(|ConnectInfo(addr)| on_this_pc(addr));
    if open || here || presented(req.headers()).is_some_and(|code| accepted(&s, &code)) {
        return next.run(req).await;
    }
    let body = Json(json!({
        "error": "pair this browser with Candela first: enter the pairing code shown in Settings on the PC it runs on",
        "pairing": true,
    }));
    (
        StatusCode::UNAUTHORIZED,
        [(header::WWW_AUTHENTICATE, "Bearer realm=\"Candela\"")],
        body,
    )
        .into_response()
}

/// `/api/adapters/{id}/push`.
pub(super) fn is_push(path: &str) -> bool {
    path.strip_prefix("/api/adapters/")
        .and_then(|rest| rest.strip_suffix("/push"))
        .is_some_and(|id| !id.is_empty() && !id.contains('/'))
}

/// `GET /api/pairing`: the pairing code (made the first time), and whether the
/// service listens beyond this PC now, where other computers need it: with `bind`
/// (`lan`), on this PC's Tailscale address (`tailscale`), either (`reachable`).
/// From this PC only.
async fn view(State(s): St, peer: Option<Peer>) -> ApiResult {
    from_this_pc(peer)?;
    let (code, made) = {
        let mut cfg = lock(&s.config);
        match cfg.pairing_code.clone() {
            Some(code) => (code, false),
            None => {
                let code = new_code()?;
                cfg.pairing_code = Some(code.clone());
                (code, true)
            }
        }
    };
    if made {
        s.save_config();
    }
    Ok(Json(answer(&s, &code).await))
}

/// `POST /api/pairing/rotate`: a new pairing code. Browsers and tools paired with the
/// old one must pair again. From this PC only.
async fn rotate(State(s): St, peer: Option<Peer>) -> ApiResult {
    from_this_pc(peer)?;
    let code = new_code()?;
    lock(&s.config).pairing_code = Some(code.clone());
    s.save_config();
    // Live connections opened with the old code end too.
    s.live_ends[0].fetch_add(1, std::sync::atomic::Ordering::AcqRel);
    tracing::info!("a new pairing code: other computers must pair again");
    Ok(Json(answer(&s, &code).await))
}

async fn answer(s: &AppState, code: &str) -> Value {
    let bind = {
        let cfg = lock(&s.config);
        s.overrides.bind(&cfg)
    };
    let (tailscale, through_tailscale) = super::tailscale::view(s).await;
    let lan = on_network(&bind);
    json!({
        "code": shown(normalized(code).as_str()),
        "reachable": lan || through_tailscale,
        "lan": lan,
        "bind": bind,
        "tailscale": tailscale,
        // Opened on the other computer, after this PC's address, it pairs that browser.
        "link": format!("/pair?code={}", shown(normalized(code).as_str())),
    })
}

/// Whether the service listens beyond this PC with `bind`.
fn on_network(bind: &str) -> bool {
    match bind.parse::<SocketAddr>() {
        Ok(addr) => !on_this_pc(&addr),
        Err(_) => !bind.trim().to_ascii_lowercase().starts_with("localhost"),
    }
}

#[derive(Deserialize)]
struct PairBody {
    code: String,
}

/// `POST /api/pair` with `{"code": "…"}`: pairs this browser (a cookie) when the
/// code is right; 401 when it isn't.
async fn pair(
    State(s): St,
    peer: Option<Peer>,
    headers: HeaderMap,
    ApiJson(body): ApiJson<PairBody>,
) -> Response {
    if !accepted(&s, &body.code) {
        return wrong_code(peer);
    }
    let cookie = cookie(&headers, &normalized(&body.code));
    ([(header::SET_COOKIE, cookie)], Json(json!({ "ok": true }))).into_response()
}

#[derive(Deserialize)]
struct PairQuery {
    code: String,
}

/// `GET /pair?code=…`, the link Settings shows: pairs the browser that opens it and
/// goes on to the website.
async fn pair_link(
    State(s): St,
    peer: Option<Peer>,
    headers: HeaderMap,
    Query(q): Query<PairQuery>,
) -> Response {
    if !accepted(&s, &q.code) {
        return wrong_code(peer);
    }
    let cookie = cookie(&headers, &normalized(&q.code));
    (
        StatusCode::SEE_OTHER,
        [
            (header::SET_COOKIE, cookie),
            (header::LOCATION, "/".to_string()),
        ],
    )
        .into_response()
}

fn wrong_code(peer: Option<Peer>) -> Response {
    // Anyone on the network can cause this line, so it is written once in a while.
    static LOG: super::RateLimit = super::RateLimit::new(std::time::Duration::from_secs(60));
    if let Some(skipped) = LOG.pass() {
        let from = peer.map_or_else(|| "?".to_string(), |p| p.0.0.ip().to_string());
        tracing::info!("a wrong pairing code came from {from}{}", super::and_more(skipped));
    }
    ApiError(
        StatusCode::UNAUTHORIZED,
        "that isn't the pairing code: copy it again from Settings on the PC Candela runs on".into(),
    )
    .into_response()
}

/// The cookie that pairs a browser: only for this service's requests (not for
/// scripts on the page, nor sent from other sites).
fn cookie(headers: &HeaderMap, code: &str) -> String {
    format!(
        "{}={code}; Path=/; Max-Age={COOKIE_MAX_AGE}; HttpOnly; SameSite=Strict",
        cookie_name(headers)
    )
}

/// The cookie's name, with the service's port: browsers keep cookies per host, not
/// per port, and two services on one PC each have their own code.
fn cookie_name(headers: &HeaderMap) -> String {
    format!(
        "candela_pairing_{}",
        crate::request_checks::host_port(headers).unwrap_or(80)
    )
}

/// The code a request carries: `Authorization: Bearer <code>`, else the cookie.
fn presented(headers: &HeaderMap) -> Option<String> {
    bearer(headers).or_else(|| cookie_value(headers, &cookie_name(headers)))
}

/// What `Authorization: Bearer <value>` carries (the scheme in any case).
pub(super) fn bearer(headers: &HeaderMap) -> Option<String> {
    headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().split_once(' '))
        .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer"))
        .map(|(_, value)| value.trim().to_string())
}

/// The value of the cookie `name` a request carries.
pub(super) fn cookie_value(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .find_map(|pair| {
            let (k, v) = pair.trim().split_once('=')?;
            (k == name).then(|| v.trim().to_string())
        })
}

/// Whether `typed` is the pairing code (there is none until Settings shows it).
fn accepted(s: &AppState, typed: &str) -> bool {
    let code = lock(&s.config).pairing_code.clone();
    code.is_some_and(|code| same(normalized(typed).as_bytes(), normalized(&code).as_bytes()))
}

/// Compares in a time that doesn't depend on where the two differ.
fn same(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() || a.is_empty() {
        return false;
    }
    let diff = a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y));
    std::hint::black_box(diff) == 0
}

/// A new code from the system's random numbers.
fn new_code() -> Result<String, ApiError> {
    let mut bytes = [0u8; CODE_LEN];
    getrandom::fill(&mut bytes)
        .map_err(|e| ApiError::internal(format!("no random numbers for a pairing code: {e}")))?;
    Ok(bytes
        .iter()
        .map(|b| char::from(ALPHABET[usize::from(b & 31)]))
        .collect())
}

/// A code as typed: case, spaces and dashes don't matter, and I, L and O read as
/// 1, 1 and 0.
fn normalized(typed: &str) -> String {
    typed
        .chars()
        .filter(|c| !matches!(c, '-' | ' '))
        .map(|c| match c.to_ascii_uppercase() {
            'I' | 'L' => '1',
            'O' => '0',
            c => c,
        })
        .collect()
}

/// A code in groups of four, as people read it: `ABCD-EFGH-JKMN-PQRS-TVWX`.
fn shown(code: &str) -> String {
    code.as_bytes()
        .chunks(4)
        .map(String::from_utf8_lossy)
        .collect::<Vec<_>>()
        .join("-")
}

/// Tests: a request from another computer gets a paired browser's `Authorization`
/// (a pairing code is made if there is none yet), so only the checks for this PC
/// can refuse it; one from this PC is left as it is.
#[cfg(test)]
pub(crate) fn pair_for_test(state: &crate::state::AppState, req: &mut axum::http::Request<axum::body::Body>) {
    let lan = req
        .extensions()
        .get::<axum::extract::ConnectInfo<std::net::SocketAddr>>()
        .is_some_and(|c| !c.0.ip().is_loopback());
    if lan {
        let code = crate::state::lock(&state.config)
            .pairing_code
            .get_or_insert_with(|| "TESTCODE0123456789AB".into())
            .clone();
        req.headers_mut().insert(
            axum::http::header::AUTHORIZATION,
            format!("Bearer {code}").parse().expect("a header value"),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_random_and_typed_loosely() {
        let (a, b) = (new_code().unwrap(), new_code().unwrap());
        assert_ne!(a, b);
        assert_eq!(a.len(), CODE_LEN);
        assert!(a.bytes().all(|c| ALPHABET.contains(&c)), "{a}");
        assert_eq!(shown("ABCD0123EFGH4567JKMN"), "ABCD-0123-EFGH-4567-JKMN");
        assert_eq!(
            normalized(" abcd-0123-efgh-4567-jkmn "),
            "ABCD0123EFGH4567JKMN"
        );
        assert_eq!(normalized("iLoO"), "1100");
        assert!(
            same(b"ABC", b"ABC")
                && !same(b"ABC", b"ABD")
                && !same(b"ABC", b"AB")
                && !same(b"", b"")
        );
    }

    #[test]
    fn the_code_comes_from_the_bearer_header_or_this_services_cookie() {
        let mut h = HeaderMap::new();
        h.insert(header::HOST, "192.168.1.20:7733".parse().unwrap());
        h.insert(
            header::COOKIE,
            "other=1; candela_pairing_7734=WRONG; candela_pairing_7733=ABCD"
                .parse()
                .unwrap(),
        );
        assert_eq!(presented(&h).as_deref(), Some("ABCD"));
        h.insert(header::AUTHORIZATION, "bearer  EFGH ".parse().unwrap());
        assert_eq!(presented(&h).as_deref(), Some("EFGH"));
        h.insert(header::AUTHORIZATION, "Basic xyz".parse().unwrap());
        assert_eq!(
            presented(&h).as_deref(),
            Some("ABCD"),
            "other schemes are no code"
        );
        assert!(
            is_push("/api/adapters/cs2/push")
                && !is_push("/api/adapters/push")
                && !is_push("/api/adapters/a/b/push")
        );
        assert!(
            on_network("0.0.0.0:7733")
                && on_network("192.168.1.20:7733")
                && on_network("[::]:7733")
        );
        assert!(
            !on_network("127.0.0.1:7733")
                && !on_network("[::1]:7733")
                && !on_network("localhost:7733")
        );
    }
}

