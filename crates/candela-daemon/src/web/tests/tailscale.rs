//! The second listener on this PC's Tailscale address, over real sockets. The
//! pretended Tailscale addresses are loopback ones (127.0.0.2, 127.0.0.3), and the
//! connections to them are pretended to come from another device: nothing here
//! listens beyond this PC.
#![cfg(any(target_os = "linux", windows))]

use super::{FORBIDDEN, OK, TestApp};
use crate::state::lock;
use crate::tailscale::Found;
use axum::http::StatusCode;
use serde_json::{Value, json};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

const A: IpAddr = IpAddr::V4(Ipv4Addr::new(127, 0, 0, 2));
const B: IpAddr = IpAddr::V4(Ipv4Addr::new(127, 0, 0, 3));
/// The device in the Tailscale network the connections seem to come from.
const DEVICE: IpAddr = IpAddr::V4(Ipv4Addr::new(100, 64, 0, 9));
const TOKEN: &str = "5f0c1d2e3a4b59687786a5b4c3d2e1f05f0c1d2e3a4b59687786a5b4c3d2e1f0";
const GRACE: Duration = Duration::from_millis(300);

fn at(addresses: &[IpAddr]) -> Found {
    Found { installed: true, addresses: addresses.to_vec() }
}

/// The whole service on a loopback port, signing in with [`TOKEN`].
struct Served {
    app: TestApp,
    main: SocketAddr,
    stop: Arc<tokio::sync::Notify>,
    server: tokio::task::JoinHandle<std::io::Result<()>>,
}

impl Served {
    async fn start(name: &str, found: Found) -> Self {
        let app = TestApp::new(name);
        app.state.local_token.require(TOKEN.into(), None);
        app.state.tailscale.pretend(found);
        *lock(&app.state.tailscale.pretend_peer) = Some(DEVICE);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let main = listener.local_addr().unwrap();
        let stop = Arc::new(tokio::sync::Notify::new());
        let told = Arc::clone(&stop);
        let server = tokio::spawn(crate::web::serve_service(
            listener,
            Arc::clone(&app.state),
            async move { told.notified().await },
            GRACE,
        ));
        Self { app, main, stop, server }
    }

    fn on(&self, ip: IpAddr) -> SocketAddr {
        SocketAddr::new(ip, self.main.port())
    }

    /// A request of this PC's, to the main listener.
    async fn here(&self, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
        ask(self.main, method, uri, &format!("Authorization: Bearer {TOKEN}\r\n"), body).await.expect("the main listener answers")
    }

    async fn switch(&self, on: bool) {
        let (status, v) = self.here("PATCH", "/api/settings", Some(json!({ "tailscale": on }))).await;
        assert_eq!((status, &v["restart_required"]), (OK, &json!(false)), "{v}");
    }

    async fn pairing(&self) -> Value {
        let (status, v) = self.here("GET", "/api/pairing", None).await;
        assert_eq!(status, OK, "{v}");
        v
    }

    /// Waits until the listener followed by itself, without being asked.
    async fn until(&self, what: &str, ip: IpAddr, open: bool) {
        let deadline = Instant::now() + Duration::from_secs(30);
        while TcpStream::connect(self.on(ip)).await.is_ok() != open {
            assert!(Instant::now() < deadline, "{what}");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}

/// One request on a connection of its own; `None` when it can't be opened or ends
/// without an answer.
async fn ask(to: SocketAddr, method: &str, uri: &str, headers: &str, body: Option<Value>) -> Option<(StatusCode, Value)> {
    let mut tcp = TcpStream::connect(to).await.ok()?;
    let body = body.map(|b| b.to_string()).unwrap_or_default();
    let host = if headers.contains("Host:") { String::new() } else { format!("Host: {to}\r\n") };
    let text = format!(
        "{method} {uri} HTTP/1.1\r\n{host}{headers}Connection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    tcp.write_all(text.as_bytes()).await.ok()?;
    let mut reply = Vec::new();
    tokio::time::timeout(Duration::from_secs(30), tcp.read_to_end(&mut reply)).await.expect("an answer").ok()?;
    let reply = String::from_utf8_lossy(&reply);
    let (head, body) = reply.split_once("\r\n\r\n")?;
    let status = head.split(' ').nth(1)?.parse().ok()?;
    Some((status, serde_json::from_str(body).unwrap_or(Value::Null)))
}

/// Whether a connection ends (closed or reset) soon.
async fn ends(tcp: &mut TcpStream) -> bool {
    let mut rest = Vec::new();
    tokio::time::timeout(Duration::from_secs(2), tcp.read_to_end(&mut rest)).await.is_ok()
}

/// A live socket, past its handshake.
async fn live(to: SocketAddr, headers: &str) -> TcpStream {
    let mut tcp = TcpStream::connect(to).await.unwrap();
    let ask = format!(
        "GET /api/live HTTP/1.1\r\nHost: {to}\r\n{headers}Connection: Upgrade\r\nUpgrade: websocket\r\n\
         Sec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n"
    );
    tcp.write_all(ask.as_bytes()).await.unwrap();
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        head.push(tcp.read_u8().await.unwrap());
    }
    assert!(head.starts_with(b"HTTP/1.1 101"), "{}", String::from_utf8_lossy(&head));
    tcp
}

#[tokio::test(flavor = "multi_thread")]
async fn it_opens_and_closes_with_the_setting() {
    let s = Served::start("tailscale-switch", at(&[A])).await;
    // Off by default: Tailscale is there, nothing listens on its address.
    let v = s.pairing().await;
    assert_eq!(v["tailscale"], json!({ "installed": true, "on": false, "connected": true, "state": "off", "address": null, "bind": null, "error": null }));
    assert_eq!((&v["reachable"], &v["lan"]), (&json!(false), &json!(false)));
    assert!(TcpStream::connect(s.on(A)).await.is_err());

    // On: at once, with the main listener's port.
    s.switch(true).await;
    let v = s.pairing().await;
    assert_eq!(
        v["tailscale"],
        json!({ "installed": true, "on": true, "connected": true, "state": "listening", "address": "127.0.0.2", "bind": s.on(A).to_string(), "error": null })
    );
    assert_eq!((&v["reachable"], &v["lan"]), (&json!(true), &json!(false)));
    assert_eq!(s.here("GET", "/api/settings", None).await.1["tailscale"], true);

    // Its connections are other computers': the pairing code, nothing else.
    let code = format!("Authorization: Bearer {}\r\n", v["code"].as_str().unwrap());
    let token = format!("Authorization: Bearer {TOKEN}\r\n");
    for headers in ["", token.as_str()] {
        let (status, v) = ask(s.on(A), "GET", "/api/status", headers, None).await.unwrap();
        assert_eq!((status, &v["pairing"]), (StatusCode::UNAUTHORIZED, &json!(true)), "{v}");
    }
    let (status, v) = ask(s.on(A), "GET", "/api/status", &code, None).await.unwrap();
    assert_eq!((status, &v["this_pc"]), (OK, &json!(false)), "{v}");
    for (method, uri, body) in [
        ("GET", "/api/pairing", None),
        ("PATCH", "/api/settings", Some(json!({ "tailscale": false }))),
        ("PATCH", "/api/settings", Some(json!({ "bind": "0.0.0.0:7733" }))),
        ("POST", "/api/shutdown", None),
        ("POST", "/api/local/ticket", None),
    ] {
        assert_eq!(ask(s.on(A), method, uri, &code, body).await.unwrap().0, FORBIDDEN, "{method} {uri}");
    }
    assert!(lock(&s.app.state.config).tailscale);
    // A name (MagicDNS) is refused as everywhere.
    let named = format!("Host: my-pc.tail1234.ts.net:{}\r\n{code}", s.main.port());
    assert_eq!(ask(s.on(A), "GET", "/api/status", &named, None).await.unwrap().0, FORBIDDEN);

    // Off: closed at once, a live socket and a silent connection with it.
    let mut socket = live(s.on(A), &code).await;
    let mut silent = TcpStream::connect(s.on(A)).await.unwrap();
    let mut own = live(s.main, &token).await;
    s.switch(false).await;
    assert!(TcpStream::connect(s.on(A)).await.is_err());
    assert!(ends(&mut socket).await && ends(&mut silent).await);
    assert!(!ends(&mut own).await, "this PC's own connection stays");
    assert_eq!(s.pairing().await["reachable"], false);
    // And on again, on the same address.
    s.switch(true).await;
    assert_eq!(s.pairing().await["tailscale"]["state"], "listening");
}

#[tokio::test(flavor = "multi_thread")]
async fn it_follows_tailscale() {
    let s = Served::start("tailscale-follow", at(&[])).await;
    s.switch(true).await;
    let v = s.pairing().await;
    assert_eq!((&v["tailscale"]["state"], &v["tailscale"]["connected"], &v["reachable"]), (&json!("not_connected"), &json!(false), &json!(false)));
    let ts = &s.app.state.tailscale;
    // It connects, gets another address, disconnects: followed without being asked.
    ts.pretend(at(&[A]));
    s.until("listening once connected", A, true).await;
    let mut old = live(s.on(A), &format!("Authorization: Bearer {}\r\n", v["code"].as_str().unwrap())).await;
    ts.pretend(at(&[B]));
    s.until("the new address", B, true).await;
    assert!(TcpStream::connect(s.on(A)).await.is_err());
    assert!(ends(&mut old).await, "the old address's connections end");
    ts.pretend(at(&[]));
    s.until("closed when it disconnects", B, false).await;
    // A look that panics counts as finding nothing.
    ts.pretend(at(&[A]));
    s.until("back", A, true).await;
    ts.pretend_with(|| panic!("a look that fails (this panic is the test's)"));
    s.until("closed when it can't be looked at", A, false).await;
    assert_eq!(s.here("GET", "/api/status", None).await.0, OK);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_port_already_used_there_stops_nothing_else() {
    let s = Served::start("tailscale-taken", at(&[A])).await;
    let other = std::net::TcpListener::bind(s.on(A)).unwrap();
    s.switch(true).await;
    let v = s.pairing().await;
    assert_eq!((&v["tailscale"]["state"], &v["reachable"]), (&json!("failed"), &json!(false)));
    let error = v["tailscale"]["error"].as_str().unwrap();
    assert!(error.contains(&format!("port {}", s.main.port())) && !error.contains("127.0.0.2"), "{error}");
    // Free again: taken without being asked.
    drop(other);
    s.until("listening once the port is free", A, true).await;
    let deadline = Instant::now() + Duration::from_secs(30);
    while s.pairing().await["tailscale"]["state"] != "listening" {
        assert!(Instant::now() < deadline);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_service_stops_within_its_grace_with_devices_connected() {
    let s = Served::start("tailscale-stop", at(&[A])).await;
    s.switch(true).await;
    let code = format!("Authorization: Bearer {}\r\n", s.pairing().await["code"].as_str().unwrap());
    let mut socket = live(s.on(A), &code).await;
    let mut silent = TcpStream::connect(s.on(A)).await.unwrap();
    let (main, a) = (s.main, s.on(A));
    let asked = Instant::now();
    s.stop.notify_one();
    tokio::time::timeout(Duration::from_secs(30), s.server).await.expect("stopped").unwrap().unwrap();
    assert!(asked.elapsed() < GRACE * 5, "{:?}", asked.elapsed());
    assert!(ends(&mut socket).await && ends(&mut silent).await);
    // The next start (an update's) finds both free.
    drop(std::net::TcpListener::bind(main).unwrap());
    drop(std::net::TcpListener::bind(a).unwrap());
}

/// `tailscale serve`, or another proxy on this PC, asks from loopback: refused
/// without the local token, whatever it passes on.
#[tokio::test]
async fn a_proxy_on_this_pc_gets_nothing_without_the_local_token() {
    let app = TestApp::new("tailscale-proxy");
    app.state.local_token.require(TOKEN.into(), None);
    let auth = format!("Bearer {}", app.pairing_code());
    for (host, status) in [("100.101.102.103:7733", StatusCode::UNAUTHORIZED), ("my-pc.tail1234.ts.net", FORBIDDEN)] {
        let headers = [("host", host), ("authorization", auth.as_str())];
        for uri in ["/api/devices", "/api/pairing"] {
            assert_eq!(app.call("GET", uri, None, &headers).await.0, status, "{host} {uri}");
        }
    }
}
