//! Request checks that keep web pages from controlling the service.
//!
//! - The `Host` header must be `localhost` or an IP address (optionally with a
//!   port). A DNS-rebinding page reaches us under its own host name, so this
//!   stops it from reading or changing anything.
//! - Requests that change something (anything but `GET`, `HEAD`, `OPTIONS`) and
//!   WebSocket upgrades must come from our own origin when they carry an `Origin`
//!   header. This stops cross-site requests from other pages.
//! - Requests to the API (`/api/`), whatever their method, must not come from
//!   another site: browsers mark those `Sec-Fetch-Site: cross-site` (or
//!   `same-site` for another port of this host), and an `Origin` they carry must be
//!   ours. Some reads act too (`GET /api/audio/devices?inputs=true` opens the
//!   microphones, `GET /api/update/notes` asks GitHub), and a browser that lets
//!   public sites reach this PC would otherwise let any page start them. The
//!   website's own requests are `same-origin`, an address typed or opened by
//!   `candela open` is `none`; the website's files, `/pair` and `/local` stay open
//!   to links.
//!
//! Tools such as curl, scripts and game-state integrations send neither header and
//! pass these checks. They are not the only ones: a request to the API from another
//! computer then needs the pairing code (`web/pairing.rs`), and one from this PC the
//! local token (`web/local_auth.rs`), since any program or account on the PC can
//! reach the service. Script adapters can run programs, so these checks are what
//! keep a malicious web page (which never has the token, but whose requests a
//! signed-in browser would send with its cookie) from creating one.
//!
//! Every answer also carries headers that keep other pages from framing the
//! website and the website from loading anything but its own files
//! ([`security_headers`]).

use axum::body::Body;
use axum::extract::Request;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use base64::Engine;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// A host as written in a `Host` header or an origin.
#[derive(Debug, PartialEq)]
enum HostName {
    Ip(IpAddr),
    /// A lowercase DNS name.
    Name(String),
}

/// `host[:port]`.
#[derive(Debug, PartialEq)]
struct Authority {
    host: HostName,
    port: Option<u16>,
}

/// Parses `host`, `host:port`, `[v6]` or `[v6]:port`.
fn parse_authority(s: &str) -> Option<Authority> {
    if let Some(rest) = s.strip_prefix('[') {
        let (v6, after) = rest.split_once(']')?;
        let ip: Ipv6Addr = v6.parse().ok()?;
        let port = match after {
            "" => None,
            p => Some(parse_port(p.strip_prefix(':')?)?),
        };
        return Some(Authority {
            host: HostName::Ip(IpAddr::V6(ip)),
            port,
        });
    }
    let (host, port) = match s.split_once(':') {
        Some((h, p)) => (h, Some(parse_port(p)?)),
        None => (s, None),
    };
    if host.is_empty() {
        return None;
    }
    let host = match host.parse::<Ipv4Addr>() {
        Ok(ip) => HostName::Ip(IpAddr::V4(ip)),
        Err(_) => HostName::Name(host.to_ascii_lowercase()),
    };
    Some(Authority { host, port })
}

fn parse_port(p: &str) -> Option<u16> {
    if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    p.parse().ok()
}

/// A `Host` we serve: `localhost` or an IP address.
fn allowed_host(a: &Authority) -> bool {
    match &a.host {
        HostName::Ip(_) => true,
        HostName::Name(n) => n == "localhost",
    }
}

/// Whether `origin` (`scheme://host[:port]`) is the same host and port as `host`.
/// The service speaks plain HTTP, so a `Host` without a port means port 80.
fn same_origin(origin: &str, host: &Authority) -> bool {
    let Some((scheme, rest)) = origin.split_once("://") else {
        return false; // Includes "null" (sandboxed frames, file: pages).
    };
    let default_port = match scheme.to_ascii_lowercase().as_str() {
        "http" => 80,
        "https" => 443,
        _ => return false,
    };
    let authority = rest.split('/').next().unwrap_or_default();
    if authority.contains('@') {
        return false;
    }
    let Some(o) = parse_authority(authority) else {
        return false;
    };
    o.host == host.host && o.port.unwrap_or(default_port) == host.port.unwrap_or(80)
}

/// Whether a method may change something (everything but GET, HEAD and OPTIONS).
fn changes_state(method: &Method) -> bool {
    !matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS)
}

/// Whether `path` is the API's (`/api/...`).
fn is_api(path: &str) -> bool {
    path == "/api" || path.starts_with("/api/")
}

/// Whether a `Sec-Fetch-Site` value says another site sent the request: another
/// site altogether (`cross-site`) or another port or subdomain of this host
/// (`same-site`). `same-origin` (the website) and `none` (an address typed, a
/// bookmark) are ours.
fn from_another_site(fetch_site: &str) -> bool {
    let site = fetch_site.trim();
    site.eq_ignore_ascii_case("cross-site") || site.eq_ignore_ascii_case("same-site")
}

/// Why a request under another host name is refused.
const WRONG_HOST: &str = "the Host header must be localhost or an IP address";

/// The decision: `Err(reason)` when the request must be refused with 403.
/// `origin` is `Some` whenever the header is present, even if unreadable; so is
/// `fetch_site` (`Sec-Fetch-Site`).
pub fn check(
    method: &Method,
    path: &str,
    host: Option<&str>,
    origin: Option<&str>,
    fetch_site: Option<&str>,
    websocket: bool,
) -> Result<(), &'static str> {
    let host = host
        .and_then(|h| parse_authority(h.trim()))
        .filter(allowed_host)
        .ok_or(WRONG_HOST)?;
    let api = is_api(path);
    if api && fetch_site.is_some_and(from_another_site) {
        return Err("requests from other web pages are not allowed");
    }
    if (api || changes_state(method) || websocket)
        && let Some(origin) = origin
        && !same_origin(origin.trim(), &host)
    {
        return Err("requests from other web pages are not allowed");
    }
    Ok(())
}

/// The middleware around every route, WebSocket upgrades included.
pub async fn middleware(req: Request, next: Next) -> Response {
    let headers = req.headers();
    let host = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .or_else(|| req.uri().authority().map(|a| a.as_str()));
    // An unreadable Origin still counts as present (and fails the comparison).
    let origin = headers
        .get(header::ORIGIN)
        .map(|v| v.to_str().unwrap_or("\u{fffd}"));
    // Unreadable counts as another site's.
    let fetch_site = headers
        .get("sec-fetch-site")
        .map(|v| v.to_str().unwrap_or("cross-site"));
    let websocket = headers
        .get(header::UPGRADE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.eq_ignore_ascii_case("websocket"));
    match check(req.method(), req.uri().path(), host, origin, fetch_site, websocket) {
        Ok(()) => next.run(req).await,
        Err(reason) => {
            // Anyone may send these as often as they like: one line a minute.
            static LOG: crate::web::RateLimit = crate::web::RateLimit::new(std::time::Duration::from_secs(60));
            if let Some(skipped) = LOG.pass() {
                tracing::warn!(
                    "refused {} {}: {reason} (Host {:?}, Origin {:?}, Sec-Fetch-Site {:?}){}",
                    req.method(),
                    req.uri().path(),
                    host.unwrap_or("-"),
                    origin.unwrap_or("-"),
                    fetch_site.unwrap_or("-"),
                    crate::web::and_more(skipped)
                );
            }
            if reason == WRONG_HOST
                && matches!(*req.method(), Method::GET | Method::HEAD)
                && !is_api(req.uri().path())
                && let Some(asked) = req
                    .extensions()
                    .get::<axum::extract::ConnectInfo<crate::web::ConnAddrs>>()
                    .and_then(|c| c.0.asked())
            {
                return elsewhere(&asked, headers);
            }
            (
                StatusCode::FORBIDDEN,
                axum::Json(json!({ "error": reason })),
            )
                .into_response()
        }
    }
}

/// "Open Candela at", in the website's languages.
const OPEN_AT: crate::language::Text = [
    "Open Candela at",
    "Candela öffnen unter",
    "Ouvrir Candela à l’adresse",
    "Abre Candela en",
    "Abra o Candela em",
];

/// A page for a browser that asked for the website by a name (the PC's, a
/// shortcut's): the address that works, from the connection itself.
fn elsewhere(asked: &str, headers: &HeaderMap) -> Response {
    let lang = headers
        .get(header::ACCEPT_LANGUAGE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split([',', ';']).next())
        .map_or(crate::language::Lang::En, |tag| crate::language::Lang::of(tag.trim()));
    let page = format!(
        "<!doctype html><html lang=\"{}\"><meta charset=\"utf-8\"><title>Candela</title><p>{} <a href=\"http://{asked}/\">http://{asked}/</a></p></html>",
        lang.tag(),
        lang.of_text(&OPEN_AT)
    );
    (
        StatusCode::FORBIDDEN,
        [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
        page,
    )
        .into_response()
}

/// The port of the `Host` a request was sent to (80 when it names none), for a
/// host we serve.
pub fn host_port(headers: &HeaderMap) -> Option<u16> {
    let host = headers.get(header::HOST)?.to_str().ok()?;
    let authority = parse_authority(host.trim()).filter(allowed_host)?;
    Some(authority.port.unwrap_or(80))
}

/// The largest page whose inline scripts are hashed for its policy.
const MAX_PAGE: usize = 4 << 20;

/// Headers on every answer: a Content-Security-Policy that lets a page load only
/// the service's own scripts (inline ones by their hash), styles, images and
/// connections; no framing by other pages; no type sniffing; no referrer.
pub async fn security_headers(req: Request, next: Next) -> Response {
    let host = req
        .headers()
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .and_then(|h| parse_authority(h.trim()))
        .filter(allowed_host);
    let head = req.method() == Method::HEAD;
    let (mut parts, body) = next.run(req).await.into_parts();
    let html = parts
        .headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|t| t.trim_start().to_ascii_lowercase().starts_with("text/html"));
    let mut scripts = Vec::new();
    let body = if html && !head {
        match axum::body::to_bytes(body, MAX_PAGE).await {
            Ok(page) => {
                scripts = inline_script_hashes(&page);
                Body::from(page)
            }
            Err(e) => {
                tracing::warn!("cannot read a page to send: {e}");
                parts.status = StatusCode::INTERNAL_SERVER_ERROR;
                Body::empty()
            }
        }
    } else {
        body
    };
    let headers = &mut parts.headers;
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    headers.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    // A 304, or the answer to HEAD, would replace the policy the browser keeps with
    // the page it has (which matches that page's scripts) by one without them.
    if parts.status != StatusCode::NOT_MODIFIED
        && !head
        && let Ok(v) = HeaderValue::from_str(&policy(host.as_ref(), &scripts))
    {
        headers.insert(header::CONTENT_SECURITY_POLICY, v);
    }
    Response::from_parts(parts, body)
}

/// The Content-Security-Policy for a page sent to `host` with inline scripts of
/// these hashes. `connect-src 'self'` covers the live WebSocket in browsers that
/// follow CSP 3; `ws://<host>` names it for those that don't (an IPv6 address can't
/// be written in a policy, so there 'self' has to do).
fn policy(host: Option<&Authority>, scripts: &[String]) -> String {
    let mut script_src = String::from("'self'");
    for hash in scripts {
        script_src.push_str(&format!(" 'sha256-{hash}'"));
    }
    let port = |p: Option<u16>| p.map(|p| format!(":{p}")).unwrap_or_default();
    let ws = match host {
        Some(Authority { host: HostName::Name(name), port: p }) => format!(" ws://{name}{}", port(*p)),
        Some(Authority { host: HostName::Ip(IpAddr::V4(ip)), port: p }) => format!(" ws://{ip}{}", port(*p)),
        _ => String::new(),
    };
    format!(
        "default-src 'self'; script-src {script_src}; style-src 'self'; img-src 'self' data: blob:; \
         connect-src 'self'{ws}; object-src 'none'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'"
    )
}

/// The SHA-256 (base64) of each inline script of a page, as its policy allows them
/// (`<script src>` loads a file, which 'self' allows). The browser hashes a
/// script's text as it read the page, with every line break a single `\n`.
pub(crate) fn inline_script_hashes(page: &[u8]) -> Vec<String> {
    let text = String::from_utf8_lossy(page);
    // Lowercased ASCII keeps every byte where it was.
    let lower = text.to_ascii_lowercase();
    let mut hashes = Vec::new();
    let mut at = 0;
    while let Some(start) = lower[at..].find("<script").map(|i| at + i) {
        let Some(tag_end) = lower[start..].find('>').map(|i| start + i) else {
            break;
        };
        let attributes = &lower[start + "<script".len()..tag_end];
        let Some(close) = lower[tag_end..].find("</script").map(|i| tag_end + i) else {
            break;
        };
        // `<scripts>` would be no script.
        let script = attributes.is_empty() || attributes.starts_with(|c: char| c.is_ascii_whitespace() || c == '/');
        let src = attributes
            .split(|c: char| c.is_ascii_whitespace())
            .any(|a| a == "src" || a.starts_with("src="));
        if script && !src {
            let source = text[tag_end + 1..close].replace("\r\n", "\n").replace('\r', "\n");
            hashes.push(base64::engine::general_purpose::STANDARD.encode(Sha256::digest(source.as_bytes())));
        }
        at = close + "</script".len();
    }
    hashes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inline_scripts_are_allowed_by_their_hash() {
        let page = "<!doctype html><head>\n<script>\nlet a = 1;\n</script>\
            <script type=\"module\" src=\"/app.js\"></script><SCRIPT></SCRIPT>\
            <scripts>no</scripts><script data-src=x>b()</script></head>";
        let hashes = inline_script_hashes(page.as_bytes());
        let sha = |s: &str| base64::engine::general_purpose::STANDARD.encode(Sha256::digest(s.as_bytes()));
        // The empty script's hash is the well-known SHA-256 of nothing.
        assert_eq!(hashes, [sha("\nlet a = 1;\n"), "47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU=".into(), sha("b()")]);
        // A page saved with Windows line breaks hashes like the browser reads it.
        assert_eq!(inline_script_hashes(page.replace('\n', "\r\n").as_bytes()), hashes);
    }

    #[test]
    fn the_policy_names_the_live_socket_where_it_can() {
        let at = |h: &str| parse_authority(h);
        let p = policy(at("127.0.0.1:7733").as_ref(), &["abc".into()]);
        assert!(p.contains("script-src 'self' 'sha256-abc';"), "{p}");
        assert!(p.contains("connect-src 'self' ws://127.0.0.1:7733;"), "{p}");
        for directive in [
            "default-src 'self'",
            "style-src 'self';",
            "img-src 'self' data: blob:;",
            "frame-ancestors 'none'",
            "base-uri 'none'",
            "form-action 'self'",
        ] {
            assert!(p.contains(directive), "{directive} in {p}");
        }
        assert!(policy(at("localhost").as_ref(), &[]).contains("connect-src 'self' ws://localhost;"));
        assert!(policy(at("[::1]:7733").as_ref(), &[]).contains("connect-src 'self';"));
        assert!(policy(None, &[]).contains("script-src 'self';"));
        let mut h = HeaderMap::new();
        h.insert(header::HOST, "192.168.1.20:7734".parse().unwrap());
        assert_eq!(host_port(&h), Some(7734));
        h.insert(header::HOST, "localhost".parse().unwrap());
        assert_eq!(host_port(&h), Some(80));
        h.insert(header::HOST, "evil.example:7733".parse().unwrap());
        assert_eq!(host_port(&h), None);
    }

    #[tokio::test]
    async fn a_not_modified_answer_keeps_the_policy_the_browser_has() {
        use axum::routing::get;
        use tower::ServiceExt;
        let app = axum::Router::new()
            .route("/page", get(|| async { axum::response::Html("<p>x</p><script>go()</script>") }))
            .route("/same", get(|| async { StatusCode::NOT_MODIFIED }))
            .layer(axum::middleware::from_fn(security_headers));
        let call = |method: Method, uri: &str| {
            let req = Request::builder().method(method).uri(uri).header("host", "127.0.0.1:7733");
            app.clone().oneshot(req.body(Body::empty()).unwrap())
        };
        let page = call(Method::GET, "/page").await.unwrap();
        let csp = page.headers()[header::CONTENT_SECURITY_POLICY].to_str().unwrap().to_string();
        let hash = base64::engine::general_purpose::STANDARD.encode(Sha256::digest(b"go()"));
        assert!(csp.contains(&format!("script-src 'self' 'sha256-{hash}';")), "{csp}");
        let body = axum::body::to_bytes(page.into_body(), 1 << 10).await.unwrap();
        assert_eq!(&body[..], b"<p>x</p><script>go()</script>", "the page itself is unchanged");
        for (method, uri) in [(Method::GET, "/same"), (Method::HEAD, "/page")] {
            let resp = call(method.clone(), uri).await.unwrap();
            assert!(!resp.headers().contains_key(header::CONTENT_SECURITY_POLICY), "{method} {uri}");
            assert_eq!(resp.headers()[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
        }
    }

    /// A request for one of the website's files (not the API).
    fn ok(method: Method, host: Option<&str>, origin: Option<&str>) -> bool {
        check(&method, "/", host, origin, None, false).is_ok()
    }

    #[test]
    fn host_must_be_localhost_or_an_ip() {
        for host in [
            "localhost",
            "LOCALHOST:7733",
            "127.0.0.1",
            "127.0.0.1:7733",
            "192.168.1.20:7733",
            "[::1]",
            "[::1]:7733",
            "[fe80::1]:80",
        ] {
            assert!(
                ok(Method::GET, Some(host), None),
                "{host} should be allowed"
            );
        }
        for host in [
            "evil.example",
            "evil.example:7733",
            "localhost.evil.example:7733",
            "127.0.0.1.nip.io:7733",
            "localhost:",
            "localhost:x",
            "localhost:99999",
            "127.0.0.1:7733:1",
            "::1",
            "[::1",
            "[evil]:7733",
            "",
        ] {
            assert!(
                !ok(Method::GET, Some(host), None),
                "{host} should be refused"
            );
        }
        assert!(!ok(Method::GET, None, None), "a missing Host is refused");
    }

    #[test]
    fn changes_need_our_own_origin_when_one_is_sent() {
        let host = Some("127.0.0.1:7733");
        for m in [Method::POST, Method::PUT, Method::PATCH, Method::DELETE] {
            assert!(
                ok(m.clone(), host, None),
                "{m} without Origin (curl, scripts)"
            );
            assert!(
                ok(m.clone(), host, Some("http://127.0.0.1:7733")),
                "{m} same origin"
            );
            assert!(
                !ok(m.clone(), host, Some("http://evil.example")),
                "{m} cross-site"
            );
            assert!(
                !ok(m.clone(), host, Some("http://127.0.0.1:8080")),
                "{m} other port"
            );
            assert!(
                !ok(m.clone(), host, Some("http://localhost:7733")),
                "{m} other host name"
            );
            assert!(!ok(m.clone(), host, Some("null")), "{m} opaque origin");
            assert!(
                !ok(m.clone(), host, Some("\u{fffd}")),
                "{m} unreadable origin"
            );
        }
        // Reading the website's files is allowed from anywhere: without CORS headers
        // the page can't read the answer, and a rebinding page already fails the
        // Host check. The API is another matter (below).
        assert!(ok(Method::GET, host, Some("http://evil.example")));
    }

    #[test]
    fn the_api_refuses_other_sites_whatever_the_method() {
        let host = Some("127.0.0.1:7733");
        let call = |method: &Method, path: &str, origin: Option<&str>, site: Option<&str>| {
            check(method, path, host, origin, site, false).is_ok()
        };
        for m in [Method::GET, Method::HEAD, Method::OPTIONS, Method::POST, Method::DELETE] {
            // Another site, or another port of this host, as browsers mark them:
            // reads that act (the microphones, GitHub) are refused too.
            for site in ["cross-site", "same-site", "Cross-Site", " same-site "] {
                assert!(!call(&m, "/api/audio/devices", None, Some(site)), "{m} {site}");
                assert!(!call(&m, "/api/update/notes", Some("http://127.0.0.1:7733"), Some(site)), "{m} {site}");
            }
            // A foreign Origin, even on a read.
            for origin in ["https://evil.example", "http://127.0.0.1:8080", "http://localhost:7733", "null", "\u{fffd}"] {
                assert!(!call(&m, "/api/modules", Some(origin), None), "{m} from {origin}");
                assert!(!call(&m, "/api", Some(origin), Some("same-origin")), "{m} from {origin}");
            }
            // The website's own requests, an address typed in or opened by
            // `candela open`, and tools that send neither header.
            assert!(call(&m, "/api/status", None, Some("same-origin")), "{m} same-origin");
            assert!(call(&m, "/api/status", Some("http://127.0.0.1:7733"), Some("same-origin")), "{m} our origin");
            assert!(call(&m, "/api/status", None, Some("none")), "{m} typed in");
            assert!(call(&m, "/api/status", None, None), "{m} curl");
        }
        // The website's files and the pairing link stay open to links from other
        // sites (a read there acts on nothing).
        for path in ["/", "/js/main.js", "/v/0123456789abcdef/js/main.js", "/icon.svg", "/pair", "/apix", "/api-docs"] {
            assert!(call(&Method::GET, path, Some("https://evil.example"), Some("cross-site")), "{path}");
        }
        // Not without a Host we serve, as before.
        assert!(check(&Method::GET, "/api/status", Some("evil.example"), None, Some("same-origin"), false).is_err());
    }

    #[test]
    fn origin_ports_and_case() {
        assert!(ok(
            Method::POST,
            Some("localhost"),
            Some("http://localhost")
        ));
        assert!(ok(
            Method::POST,
            Some("localhost:80"),
            Some("http://LOCALHOST")
        ));
        assert!(ok(
            Method::POST,
            Some("LocalHost:7733"),
            Some("http://localhost:7733")
        ));
        assert!(!ok(
            Method::POST,
            Some("localhost"),
            Some("https://localhost")
        ));
        assert!(ok(
            Method::POST,
            Some("[::1]:7733"),
            Some("http://[0:0::1]:7733")
        ));
        assert!(!ok(
            Method::POST,
            Some("localhost:7733"),
            Some("http://user@localhost:7733")
        ));
        assert!(!ok(
            Method::POST,
            Some("localhost:7733"),
            Some("ftp://localhost:7733")
        ));
    }

    #[test]
    fn websocket_upgrades_check_the_origin() {
        let host = Some("localhost:7733");
        let live = |host: Option<&str>, origin: Option<&str>, site: Option<&str>| {
            check(&Method::GET, "/api/live", host, origin, site, true).is_ok()
        };
        assert!(!live(host, Some("http://evil.example"), None));
        assert!(live(host, Some("http://localhost:7733"), None));
        assert!(live(host, Some("http://localhost:7733"), Some("same-origin")));
        assert!(!live(host, Some("http://localhost:7733"), Some("cross-site")));
        assert!(live(host, None, None));
        assert!(!live(Some("evil.example:7733"), None, None));
        // A socket elsewhere than the API is checked by its Origin too.
        assert!(check(&Method::GET, "/socket", host, Some("http://evil.example"), None, true).is_err());
    }
}
