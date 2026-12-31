use super::*;
use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// Waits for something another task does.
pub(in super::super) async fn until(what: &str, done: impl Fn() -> bool) {
    for _ in 0..3000 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("{what}: not within 30 seconds");
}

/// Sends a request from another program's side; its status and the answer.
pub(in super::super) async fn ask(method: &'static str, url: String, body: Option<Value>, origin: bool) -> (u16, String) {
    let ask = move || {
        let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).build().into();
        let mut request = ureq::http::Request::builder().method(method).uri(&url);
        if origin {
            request = request.header("Origin", "https://evil.example");
        }
        let body = body.map(|b| b.to_string()).unwrap_or_default();
        let request = request.body(body).unwrap();
        let mut reply = agent.run(request).unwrap();
        (reply.status().as_u16(), reply.body_mut().read_to_string().unwrap())
    };
    tokio::task::spawn_blocking(ask).await.unwrap()
}

/// How a server is doing, as the API says it.
pub(in super::super) fn state<S: Stand>(local: &Local<S>) -> (bool, Option<String>) {
    let status = local.status(true);
    (status["listening"] == true, status["reason"].as_str().map(str::to_string))
}

/// Starts it with checks that follow each other fast.
pub(in super::super) fn start<S: Stand>(local: &mut Local<S>, stand: S) {
    local.start(stand, Duration::from_millis(50));
}

/// A maker's server that says back what it was asked.
#[derive(Default)]
struct Echo {
    maker_runs: Arc<AtomicBool>,
    found: Arc<Mutex<Option<SocketAddr>>>,
    asked: Arc<AtomicUsize>,
    expired: Arc<AtomicUsize>,
}

impl Stand for Echo {
    const NAME: &'static str = "Echo";
    const MAX_BODY: usize = 100;

    fn away(&self, _own: Option<SocketAddr>) -> Option<Why> {
        self.maker_runs.load(Ordering::Relaxed).then(|| Why::new("maker", "Echo's software is running"))
    }

    fn listen(&self) -> Result<std::net::TcpListener, Why> {
        std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(|e| Why::new("other", e.to_string()))
    }

    fn announce(&self, own: SocketAddr) -> Result<(), Why> {
        *lock(&self.found) = Some(own);
        Ok(())
    }

    fn withdraw(&self) {
        *lock(&self.found) = None;
    }

    fn answer(&self, method: &str, path: &str, body: &[u8], sender: &Sender) -> Reply {
        self.asked.fetch_add(1, Ordering::Relaxed);
        // Windows says who asks: this very program.
        assert_eq!(sender.pid, cfg!(windows).then(std::process::id));
        assert_eq!(sender.exe.is_empty(), !cfg!(windows));
        Reply { status: 418, body: format!("{method} {path} {}", String::from_utf8_lossy(body)) }
    }

    fn expire(&self) {
        self.expired.fetch_add(1, Ordering::Relaxed);
    }

    fn clear(&self) {
        self.asked.store(0, Ordering::Relaxed);
    }

    fn playing(&self) -> usize {
        self.asked.load(Ordering::Relaxed)
    }
}

#[tokio::test]
async fn it_steps_aside_for_the_makers_own() {
    let echo = Echo::default();
    let (runs, found, expired) = (Arc::clone(&echo.maker_runs), Arc::clone(&echo.found), Arc::clone(&echo.expired));
    runs.store(true, Ordering::Relaxed);
    let mut local = Local::default();
    assert_eq!(local.status(false), json!({ "enabled": false, "listening": false, "error": null, "reason": null, "clients": 0 }));
    start(&mut local, echo);
    until("the maker's software is seen", || state(&local) == (false, Some("maker".into()))).await;
    assert_eq!(local.status(true)["error"], "Echo's software is running");
    assert_eq!(*lock(&found), None);
    // It ends: Candela takes its place.
    runs.store(false, Ordering::Relaxed);
    until("listening", || state(&local) == (true, None)).await;
    let own = lock(&found).unwrap();
    let reply = ask("PUT", format!("http://{own}/a/b?c"), Some(json!({ "x": 1 })), false).await;
    assert_eq!(reply, (418, r#"PUT /a/b {"x":1}"#.to_string()));
    until("games that are gone are looked for", || expired.load(Ordering::Relaxed) > 0).await;
    assert_eq!(local.status(true)["clients"], 1);
    // And back.
    runs.store(true, Ordering::Relaxed);
    until("stepped aside", || state(&local) == (false, Some("maker".into()))).await;
    assert_eq!((*lock(&found), local.status(true)["clients"].clone()), (None, json!(0)));
    assert!(tokio::net::TcpStream::connect(own).await.is_err(), "nothing answers any more");
    runs.store(false, Ordering::Relaxed);
    until("listening again", || state(&local).0).await;
    local.stop();
    assert_eq!(*lock(&found), None, "at once");
    assert_eq!(state(&local), (false, None));
    // The next waits for the last.
    start(&mut local, Echo::default());
    until("listening once more", || state(&local).0).await;
    local.stop();
}

#[tokio::test]
async fn only_programs_on_this_pc_and_no_web_pages() {
    let echo = Echo::default();
    let (found, asked) = (Arc::clone(&echo.found), Arc::clone(&echo.asked));
    let mut local = Local::default();
    start(&mut local, echo);
    until("listening", || state(&local).0).await;
    let own = lock(&found).unwrap();
    assert!(own.ip().is_loopback());
    assert_eq!(ask("POST", format!("http://{own}/"), None, true).await.0, 403, "a web page");
    assert_eq!(ask("POST", format!("http://{own}/"), Some(json!("x".repeat(200))), false).await.0, 413, "too large");
    assert_eq!(asked.load(Ordering::Relaxed), 0);
    // Another name for this PC, as a web page would need one.
    let other = {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let mut s = tokio::net::TcpStream::connect(own).await.unwrap();
        s.write_all(b"GET / HTTP/1.1\r\nHost: evil.example\r\nConnection: close\r\n\r\n").await.unwrap();
        let mut reply = String::new();
        s.read_to_string(&mut reply).await.unwrap();
        reply
    };
    assert!(other.starts_with("HTTP/1.1 403"), "{other}");
    let found = tokio::task::spawn_blocking(move || answers(own)).await.unwrap();
    assert!(found);
    local.stop();
    until("closed", || std::net::TcpStream::connect(own).is_err()).await;
    assert!(!tokio::task::spawn_blocking(move || answers(own)).await.unwrap());
    assert!(!answers("192.0.2.1:80".parse().unwrap()), "never asks another computer");
}
