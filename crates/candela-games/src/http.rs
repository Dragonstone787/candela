//! A small HTTP GET client for local game APIs, with timeouts and size limits.

use serde_json::Value;
use std::fmt;
use std::io::ErrorKind;
use std::time::Duration;

/// Longest wait for a connection. A listening game accepts in milliseconds
/// (the kernel completes the handshake); longer means nothing listens.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(1);

/// Largest response body read, in bytes.
pub(crate) const MAX_BODY: u64 = 8 << 20;

/// Why a request failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum FetchError {
    /// Nothing accepted the connection: the game is not running. Also a
    /// connection that is not set up in time: Windows retries a refused
    /// connection for about two seconds instead of failing at once.
    Refused,
    /// No answer in time.
    Timeout,
    /// An HTTP error status.
    Status(u16),
    /// The body is not JSON.
    BadJson(String),
    /// Anything else (reset connections, bad addresses, ...).
    Other(String),
}

impl fmt::Display for FetchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FetchError::Refused => f.write_str("connection refused"),
            FetchError::Timeout => f.write_str("no answer in time"),
            FetchError::Status(s) => write!(f, "HTTP status {s}"),
            FetchError::BadJson(e) => write!(f, "not valid JSON: {e}"),
            FetchError::Other(e) => f.write_str(e),
        }
    }
}

/// An HTTP agent for local APIs: a timeout for the whole request, no proxies
/// (local addresses must never go through one), keep-alive connections.
pub(crate) fn agent(timeout: Duration) -> ureq::Agent {
    agent_with(timeout, 3)
}

/// [`agent`] that follows no redirects: a redirect is answered like an HTTP
/// error, so requests only ever reach the address asked for.
pub(crate) fn agent_without_redirects(timeout: Duration) -> ureq::Agent {
    agent_with(timeout, 0)
}

fn agent_with(timeout: Duration, redirects: u32) -> ureq::Agent {
    builder(timeout, redirects).build().into()
}

fn builder(timeout: Duration, redirects: u32) -> ureq::config::ConfigBuilder<ureq::typestate::AgentScope> {
    ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        // Shorter than the whole request, so a connect that never completes is
        // told apart from a game that hangs after accepting.
        .timeout_connect(Some((timeout / 2).min(CONNECT_TIMEOUT)))
        .http_status_as_error(false)
        .proxy(None)
        .max_redirects(redirects)
        .user_agent("candela")
}

/// GETs `url` and parses the body as JSON.
pub(crate) fn get_json(agent: &ureq::Agent, url: &str) -> Result<Value, FetchError> {
    let response = agent.get(url).call().map_err(map_error)?;
    let status = response.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(FetchError::Status(status));
    }
    let bytes = response
        .into_body()
        .with_config()
        .limit(MAX_BODY)
        .read_to_vec()
        .map_err(map_error)?;
    serde_json::from_slice(&bytes).map_err(|e| FetchError::BadJson(e.to_string()))
}

fn map_error(e: ureq::Error) -> FetchError {
    match e {
        ureq::Error::Io(io) => match io.kind() {
            ErrorKind::ConnectionRefused => FetchError::Refused,
            ErrorKind::TimedOut | ErrorKind::WouldBlock => FetchError::Timeout,
            _ => FetchError::Other(io.to_string()),
        },
        ureq::Error::Timeout(ureq::Timeout::Connect) => FetchError::Refused,
        ureq::Error::Timeout(_) => FetchError::Timeout,
        ureq::Error::HostNotFound => FetchError::Other("host not found".into()),
        ureq::Error::BadUri(u) => FetchError::Other(format!("bad address: {u}")),
        ureq::Error::BodyExceedsLimit(_) => {
            FetchError::Other(format!("response larger than {} MiB", MAX_BODY >> 20))
        }
        other => FetchError::Other(other.to_string()),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::{SocketAddr, TcpListener, TcpStream};
    use std::sync::{Arc, Mutex};
    use std::thread::JoinHandle;

    /// A tiny HTTP server for tests: answers every request with the response the
    /// handler returns for its path (status and body), closing each connection.
    pub(crate) struct TestServer {
        pub addr: SocketAddr,
        stop: Arc<Mutex<bool>>,
        thread: Option<JoinHandle<()>>,
    }

    impl TestServer {
        pub(crate) fn start(handler: impl Fn(&str) -> (u16, String) + Send + 'static) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            listener.set_nonblocking(true).unwrap();
            let addr = listener.local_addr().unwrap();
            let stop = Arc::new(Mutex::new(false));
            let stop2 = Arc::clone(&stop);
            let thread = std::thread::spawn(move || {
                while !*stop2.lock().unwrap() {
                    match listener.accept() {
                        Ok((s, _)) => serve(s, &handler),
                        Err(_) => std::thread::sleep(Duration::from_millis(2)),
                    }
                }
            });
            Self {
                addr,
                stop,
                thread: Some(thread),
            }
        }

        pub(crate) fn url(&self, path: &str) -> String {
            format!("http://{}{}", self.addr, path)
        }
    }

    impl Drop for TestServer {
        fn drop(&mut self) {
            *self.stop.lock().unwrap() = true;
            if let Some(t) = self.thread.take() {
                let _ = t.join();
            }
        }
    }

    fn serve(stream: TcpStream, handler: &impl Fn(&str) -> (u16, String)) {
        stream.set_nonblocking(false).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut request_line = String::new();
        if reader.read_line(&mut request_line).is_err() {
            return;
        }
        loop {
            let mut line = String::new();
            match reader.read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) if line == "\r\n" => break,
                Ok(_) => {}
            }
        }
        let path = request_line.split_whitespace().nth(1).unwrap_or("/").to_string();
        let (status, body) = handler(&path);
        let mut s = stream;
        // A redirect's body is where it goes.
        let location = if (300..400).contains(&status) { format!("Location: {body}\r\n") } else { String::new() };
        let _ = write!(
            s,
            "HTTP/1.1 {status} X\r\n{location}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = s.flush();
    }

    #[test]
    fn json_is_fetched() {
        let server = TestServer::start(|path| match path {
            "/ok" => (200, r#"{"valid": true, "n": 3}"#.into()),
            "/missing" => (404, "{}".into()),
            _ => (200, "not json".into()),
        });
        let a = agent(Duration::from_secs(2));
        assert_eq!(get_json(&a, &server.url("/ok")).unwrap()["n"], 3);
        assert_eq!(get_json(&a, &server.url("/missing")), Err(FetchError::Status(404)));
        assert!(matches!(get_json(&a, &server.url("/text")), Err(FetchError::BadJson(_))));
    }

    #[test]
    fn redirects_can_be_refused() {
        let target = TestServer::start(|_| (200, r#"{"valid": true}"#.into()));
        let to = target.url("/map_info.json");
        let server = TestServer::start(move |_| (301, to.clone()));
        let url = server.url("/map_info.json");
        assert_eq!(get_json(&agent(Duration::from_secs(2)), &url).unwrap()["valid"], true);
        let refused = get_json(&agent_without_redirects(Duration::from_secs(2)), &url);
        assert_eq!(refused, Err(FetchError::Status(301)), "never sent elsewhere");
    }

    #[test]
    fn closed_ports_are_refused() {
        // Bind and release a port so nothing listens there.
        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let a = agent(Duration::from_secs(2));
        assert_eq!(get_json(&a, &format!("http://127.0.0.1:{port}/")), Err(FetchError::Refused));
    }

    #[test]
    fn silent_servers_time_out() {
        // Accepts connections but never answers.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let a = agent(Duration::from_millis(200));
        let started = std::time::Instant::now();
        let r = get_json(&a, &format!("http://{addr}/"));
        assert_eq!(r, Err(FetchError::Timeout));
        assert!(started.elapsed() < Duration::from_secs(2));
        drop(listener);
    }

    #[test]
    fn errors_read_well() {
        assert_eq!(FetchError::Refused.to_string(), "connection refused");
        assert_eq!(FetchError::Status(404).to_string(), "HTTP status 404");
        assert!(FetchError::BadJson("x".into()).to_string().contains("not valid JSON"));
    }
}
