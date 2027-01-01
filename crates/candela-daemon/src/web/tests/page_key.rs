//! The second half of a browser's sign-in (`local_auth.rs`): the token as Bearer
//! needs nothing else, the live connection takes a client that asks for no
//! subprotocol as before, and the ticket's sign-in hands the page its key.

use super::TestApp;
use axum::http::StatusCode;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const TOKEN: &str = "7a0c1d2e3a4b59687786a5b4c3d2e1f05f0c1d2e3a4b59687786a5b4c3d2e1f0";

/// The service as it runs (not `--open-local-api`), on a port of its own.
async fn served(name: &str) -> (TestApp, std::net::SocketAddr, tokio::task::JoinHandle<std::io::Result<()>>) {
    let app = TestApp::new(name);
    app.state.local_token.require(TOKEN.into(), None);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let router = crate::web::router(Arc::clone(&app.state));
    let server = tokio::spawn(crate::web::serve(listener, router, std::future::pending(), Duration::from_millis(100)));
    (app, addr, server)
}

/// Sends one request with `headers` (lines without their end) and returns the
/// answer's head and body; the connection closes after it.
async fn ask(addr: std::net::SocketAddr, method: &str, uri: &str, headers: &[String]) -> (String, String) {
    let mut tcp = tokio::net::TcpStream::connect(addr).await.unwrap();
    let mut req = format!("{method} {uri} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nContent-Length: 0\r\n");
    for h in headers {
        req.push_str(h);
        req.push_str("\r\n");
    }
    req.push_str("\r\n");
    tcp.write_all(req.as_bytes()).await.unwrap();
    let mut all = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(10), tcp.read_to_end(&mut all)).await;
    let all = String::from_utf8_lossy(&all).into_owned();
    let (head, body) = all.split_once("\r\n\r\n").unwrap_or((&all, ""));
    (head.to_string(), body.to_string())
}

/// Opens the live connection with `headers` and returns the head of the answer.
async fn upgrade(addr: std::net::SocketAddr, headers: &[String]) -> String {
    let mut tcp = tokio::net::TcpStream::connect(addr).await.unwrap();
    let mut req = format!(
        "GET /api/live HTTP/1.1\r\nHost: {addr}\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n\
         Sec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n"
    );
    for h in headers {
        req.push_str(h);
        req.push_str("\r\n");
    }
    req.push_str("\r\n");
    tcp.write_all(req.as_bytes()).await.unwrap();
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        match tokio::time::timeout(Duration::from_secs(10), tcp.read_u8()).await {
            Ok(Ok(b)) => head.push(b),
            _ => break,
        }
    }
    String::from_utf8_lossy(&head).into_owned()
}

/// A header's value in an answer's head, by its name in any case.
fn header_of<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    head.lines().find_map(|l| {
        let (k, v) = l.split_once(':')?;
        k.trim().eq_ignore_ascii_case(name).then(|| v.trim())
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn the_token_as_bearer_is_enough_by_itself_for_every_route_and_the_live_connection() {
    let (_app, addr, server) = served("key-bearer").await;
    let bearer = format!("Authorization: Bearer {TOKEN}");
    for (method, uri) in [("GET", "/api/devices"), ("GET", "/api/settings"), ("POST", "/api/local/ticket"), ("GET", "/api/local")] {
        let (head, body) = ask(addr, method, uri, std::slice::from_ref(&bearer)).await;
        assert!(head.starts_with("HTTP/1.1 200"), "{method} {uri}: {head}\n{body}");
    }
    let head = upgrade(addr, std::slice::from_ref(&bearer)).await;
    assert!(head.starts_with("HTTP/1.1 101"), "{head}");
    server.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_live_connection_asks_no_subprotocol_of_a_client_that_offers_none() {
    let (app, addr, server) = served("key-live").await;
    let bearer = format!("Authorization: Bearer {TOKEN}");
    let head = upgrade(addr, std::slice::from_ref(&bearer)).await;
    assert!(head.starts_with("HTTP/1.1 101"), "{head}");
    assert_eq!(header_of(&head, "sec-websocket-protocol"), None, "{head}");
    // The website offers `candela` with its key, and gets `candela` back.
    let session = app.state.local_token.session().unwrap();
    let key = app.state.local_token.page_key().unwrap();
    let cookie = format!("Cookie: candela_local_{}={session}", addr.port());
    let website = [cookie.clone(), format!("Sec-WebSocket-Protocol: candela, candela-key.{key}")];
    let head = upgrade(addr, &website).await;
    assert!(head.starts_with("HTTP/1.1 101"), "{head}");
    assert_eq!(header_of(&head, "sec-websocket-protocol"), Some("candela"), "{head}");
    // The cookie alone, with `candela` but no key: refused.
    let head = upgrade(addr, &[cookie, "Sec-WebSocket-Protocol: candela".into()]).await;
    assert!(head.starts_with("HTTP/1.1 401"), "{head}");
    server.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_tickets_sign_in_hands_the_page_its_key() {
    let (app, addr, server) = served("key-ticket").await;
    let (_, body) = ask(addr, "POST", "/api/local/ticket", &[format!("Authorization: Bearer {TOKEN}")]).await;
    let ticket: serde_json::Value = serde_json::from_str(&body).unwrap();
    let link = ticket["link"].as_str().unwrap();
    // The tray app's "Open the website" opens `/local?ticket=…#/fans`: the browser
    // keeps the `#…` for the page, which takes it on.
    let (head, page) = ask(addr, "GET", link, &[]).await;
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert!(header_of(&head, "content-type").is_some_and(|t| t.starts_with("text/html")), "{head}");
    assert_eq!(header_of(&head, "cache-control"), Some("no-store"));
    assert!(page.contains("location.replace(\"/\"+location.hash)"), "{page}");
    let csp = header_of(&head, "content-security-policy").unwrap();
    assert!(csp.contains("'sha256-"), "its script is allowed by its hash: {csp}");
    let cookie = header_of(&head, "set-cookie").unwrap().split(';').next().unwrap().to_string();
    let at = page.find("\"candela.pageKey\",\"").unwrap() + "\"candela.pageKey\",\"".len();
    let key = page[at..].split('"').next().unwrap().to_string();
    assert!(app.state.local_token.accepts_page_key(&key), "{key}");
    // With both halves the page loads more than files; with the cookie alone it doesn't.
    let (head, _) = ask(addr, "GET", "/api/devices", &[format!("Cookie: {cookie}"), format!("X-Candela-Key: {key}")]).await;
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    let (head, body) = ask(addr, "GET", "/api/devices", &[format!("Cookie: {cookie}")]).await;
    assert!(head.starts_with("HTTP/1.1 401") && body.contains("\"local\":true"), "{head}\n{body}");
    let (head, _) = ask(addr, "GET", "/", &[format!("Cookie: {cookie}")]).await;
    assert!(head.starts_with("HTTP/1.1 200"), "the website's files: {head}");
    server.abort();
}

/// A page signed in before pages had a key, open while Candela was updated, trades
/// its session for a key and a new session once; a session with a key can't get
/// another key, so neither can whoever took that cookie.
#[tokio::test(flavor = "multi_thread")]
async fn a_page_signed_in_before_the_update_gets_its_key_by_itself() {
    let (app, addr, server) = served("key-older").await;
    let id = crate::local_token::session_id(crate::local_token::today(), "445566778899aabbccddeeff");
    let older = format!("Cookie: candela_local_{}={}", addr.port(), crate::local_token::older_session_of(TOKEN, &id));
    let (head, _) = ask(addr, "GET", "/api/devices", std::slice::from_ref(&older)).await;
    assert!(head.starts_with("HTTP/1.1 401"), "{head}");
    let (head, body) = ask(addr, "POST", "/api/local/key", std::slice::from_ref(&older)).await;
    assert!(head.starts_with("HTTP/1.1 200"), "{head}\n{body}");
    let key = serde_json::from_str::<serde_json::Value>(&body).unwrap()["key"].as_str().unwrap().to_string();
    let cookie = header_of(&head, "set-cookie").unwrap().split(';').next().unwrap().to_string();
    let session = cookie.split_once('=').unwrap().1;
    assert!(app.state.local_token.accepts_session(session) && app.state.local_token.accepts_page_key(&key));
    let (head, _) = ask(addr, "GET", "/api/devices", &[format!("Cookie: {cookie}"), format!("X-Candela-Key: {key}")]).await;
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    // The new session alone gets no key.
    let (head, _) = ask(addr, "POST", "/api/local/key", &[format!("Cookie: {cookie}")]).await;
    assert!(head.starts_with("HTTP/1.1 401"), "{head}");
    assert_eq!(StatusCode::UNAUTHORIZED.as_u16(), 401);
    server.abort();
}
