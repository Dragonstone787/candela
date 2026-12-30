//! Fields the website reads instead of matching English text: the version in the
//! live status message, and a device's battery.

use super::TestApp;
use crate::state::Live;
use serde_json::Value;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

#[tokio::test]
async fn the_live_status_names_the_version() {
    let app = TestApp::new("live-version");
    let s = Arc::clone(&app.state);
    let mut rx = s.live.subscribe();
    // The status goes out once a second while a page is connected.
    s.live_clients.fetch_add(1, Ordering::Relaxed);
    let render = crate::render::spawn(Arc::clone(&s)).unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    let status = loop {
        assert!(Instant::now() < deadline, "no status message");
        match rx.try_recv() {
            Ok(Live::Text(text)) => {
                let v: Value = serde_json::from_str(&text).unwrap();
                if v["type"] == "status" {
                    break v;
                }
            }
            Ok(_) => {}
            Err(_) => std::thread::sleep(Duration::from_millis(10)),
        }
    };
    assert_eq!(status["version"], env!("CARGO_PKG_VERSION"));
    s.shutdown.store(true, Ordering::SeqCst);
    render.join().unwrap();
}

#[tokio::test]
async fn devices_without_a_battery_say_so() {
    let app = TestApp::new("battery");
    app.wait_state("virtual:hub", "running").await;
    let hub = app.device("virtual:hub").await;
    assert!(hub.get("battery").is_some_and(Value::is_null), "{hub}");
}

/// The next message the service sends on a WebSocket: its opcode and payload
/// (frames from the server aren't masked).
async fn next_frame(tcp: &mut tokio::net::TcpStream) -> (u8, Vec<u8>) {
    use tokio::io::AsyncReadExt;
    let mut head = [0u8; 2];
    tcp.read_exact(&mut head).await.unwrap();
    let len = match head[1] & 0x7f {
        126 => {
            let mut b = [0u8; 2];
            tcp.read_exact(&mut b).await.unwrap();
            usize::from(u16::from_be_bytes(b))
        }
        127 => {
            let mut b = [0u8; 8];
            tcp.read_exact(&mut b).await.unwrap();
            usize::try_from(u64::from_be_bytes(b)).unwrap()
        }
        n => usize::from(n),
    };
    let mut payload = vec![0u8; len];
    tcp.read_exact(&mut payload).await.unwrap();
    (head[0] & 0x0f, payload)
}

/// The website on a port of its own, until the task is aborted.
async fn serve(app: &TestApp) -> (std::net::SocketAddr, tokio::task::JoinHandle<std::io::Result<()>>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let router = crate::web::router(Arc::clone(&app.state));
    let server = tokio::spawn(crate::web::serve(listener, router, std::future::pending(), Duration::from_millis(100)));
    (addr, server)
}

/// A live connection to it, opened.
async fn live_socket(addr: std::net::SocketAddr) -> tokio::net::TcpStream {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut tcp = tokio::net::TcpStream::connect(addr).await.unwrap();
    let ask = format!(
        "GET /api/live HTTP/1.1\r\nHost: {addr}\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n\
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

/// Sends the service a short text message (a client's are masked; here with zeros).
async fn say(tcp: &mut tokio::net::TcpStream, text: &str) {
    use tokio::io::AsyncWriteExt;
    let len = u8::try_from(text.len()).unwrap();
    assert!(len < 126);
    let mut message = vec![0x81, 0x80 | len, 0, 0, 0, 0];
    message.extend_from_slice(text.as_bytes());
    tcp.write_all(&message).await.unwrap();
}

/// Most pages show no LEDs: they say so, and the service sends them none, and makes
/// none once no page wants them. The layout's number comes with the status.
#[tokio::test(flavor = "multi_thread")]
async fn a_page_without_leds_is_sent_no_colours() {
    let app = TestApp::new("live-leds");
    let s = Arc::clone(&app.state);
    let (addr, server) = serve(&app).await;
    let render = crate::render::spawn(Arc::clone(&s)).unwrap();
    /// What comes within `span`: how many frames of LEDs, and the last status.
    async fn heard(tcp: &mut tokio::net::TcpStream, span: Duration) -> (usize, Value) {
        let (until, mut frames, mut status) = (tokio::time::Instant::now() + span, 0, Value::Null);
        while let Ok((op, payload)) = tokio::time::timeout_at(until, next_frame(tcp)).await {
            match op {
                2 if payload[0] == 1 => frames += 1,
                1 => {
                    let v: Value = serde_json::from_slice(&payload).unwrap();
                    status = if v["type"] == "status" { v } else { status };
                }
                _ => {}
            }
        }
        (frames, status)
    }
    let wanted = || s.live_leds.load(Ordering::SeqCst);
    let mut page = live_socket(addr).await;
    let mut other = live_socket(addr).await;
    let long = Duration::from_millis(1500);
    let (frames, _) = heard(&mut page, long).await;
    assert!(frames > 0, "without a word the colours come");

    say(&mut page, r#"{"type":"leds","on":false}"#).await;
    // Said twice, it counts once.
    say(&mut page, r#"{"type":"leds","on":false}"#).await;
    heard(&mut page, Duration::from_millis(300)).await;
    assert_eq!(wanted(), 1, "the other page's");
    let (frames, status) = heard(&mut page, long).await;
    assert_eq!(frames, 0);
    assert_eq!(status["layout_gen"], s.layout_gen.load(Ordering::SeqCst));
    let (frames, _) = heard(&mut other, long).await;
    assert!(frames > 0, "the other page still gets them");

    drop(other);
    say(&mut page, r#"{"type":"leds","on":true}"#).await;
    let (frames, _) = heard(&mut page, long).await;
    assert!(frames > 0, "again, as asked");
    assert_eq!(wanted(), 1);
    drop(page);
    let gone = Instant::now() + Duration::from_secs(30);
    while wanted() > 0 {
        assert!(Instant::now() < gone, "a closed page wants nothing");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    s.shutdown.store(true, Ordering::SeqCst);
    render.join().unwrap();
    server.abort();
}

/// A page takes a live socket that stays quiet for 5 s as stalled and connects
/// again. A healthy one is never that quiet: while nothing else goes out (here no
/// render loop runs at all), a heartbeat does, and only then.
#[tokio::test(flavor = "multi_thread")]
async fn a_quiet_live_socket_still_hears_a_heartbeat() {
    let app = TestApp::new("live-heartbeat");
    let s = Arc::clone(&app.state);
    let (addr, server) = serve(&app).await;
    let mut tcp = live_socket(addr).await;
    let heartbeat = (1u8, br#"{"type":"heartbeat"}"#.to_vec());
    let wait = Duration::from_secs(5);

    let quiet = Instant::now();
    let first = tokio::time::timeout(wait, next_frame(&mut tcp)).await.expect("no heartbeat");
    assert_eq!(first, heartbeat);
    assert!(quiet.elapsed() >= Duration::from_millis(250), "{:?}", quiet.elapsed());

    // While status messages go out, no heartbeat comes between them.
    let busy = Arc::clone(&s);
    let sender = tokio::spawn(async move {
        for _ in 0..10 {
            let _ = busy.live.send(Live::Text(Arc::new(r#"{"type":"status"}"#.into())));
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    });
    for _ in 0..10 {
        let (op, text) = tokio::time::timeout(wait, next_frame(&mut tcp)).await.expect("no status");
        assert_eq!((op, String::from_utf8(text).unwrap()), (1, r#"{"type":"status"}"#.to_string()));
    }
    sender.await.unwrap();
    // Quiet again: the heartbeat is back.
    let next = tokio::time::timeout(wait, next_frame(&mut tcp)).await.expect("no heartbeat");
    assert_eq!(next, heartbeat);
    server.abort();
}

/// "New code" ends the live connections of other computers, and a new local token
/// those of this PC's pages: each only its own.
#[tokio::test(flavor = "multi_thread")]
async fn a_new_code_ends_the_live_connections_it_let_in() {
    use tokio::io::AsyncReadExt;
    let app = TestApp::new("live-ends");
    let s = Arc::clone(&app.state);
    let (addr, server) = serve(&app).await;
    let mut page = live_socket(addr).await;
    let (status, v) = app.call("POST", "/api/pairing/rotate", None, &[]).await;
    assert!(status.is_success(), "{v}");
    assert_eq!(s.live_ends[0].load(Ordering::SeqCst), 1, "other computers' connections end");
    // This PC's page goes on: it hears its heartbeats.
    for _ in 0..3 {
        let heard = tokio::time::timeout(Duration::from_secs(5), next_frame(&mut page)).await.expect("no heartbeat");
        assert_eq!(heard.0, 1);
    }
    s.live_ends[1].fetch_add(1, Ordering::SeqCst);
    let mut rest = Vec::new();
    let ended = tokio::time::timeout(Duration::from_secs(5), page.read_to_end(&mut rest)).await;
    assert!(ended.is_ok(), "a new local token ends this PC's connection");
    server.abort();
}
