//! Asking the running service from the command line: which one to ask, and one request to
//! it. For `candela do`, `candela gpu-stock` and `candela theme reset`.

use crate::config::Config;
use serde_json::Value;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::time::Duration;

/// A service that runs.
pub struct Service {
    pub addr: SocketAddr,
    /// The header line that signs in to it, or nothing.
    auth: String,
}

/// Why a request brought nothing.
#[derive(Debug, PartialEq)]
pub enum Failed {
    /// Nothing usable came back.
    NoAnswer(String),
    /// The service said no: why.
    Refused(String),
}

impl Service {
    /// The service with the settings file `config`, or at `bind`: without either this
    /// account's own, wherever its instance file says it listens, once it has proved that
    /// it is that one. Only that one is sent the local token (see `local_token.rs`);
    /// another has to run with `--open-local-api` to take a request. `saved` reads the
    /// address in the settings file. `None`: none answers.
    pub fn find(config: Option<&Path>, bind: Option<&str>, saved: impl FnOnce() -> String) -> Option<Service> {
        if bind.is_none() && config.is_none_or(|p| p == Config::default_path()) {
            let addr = crate::instance::running(&crate::instance::local_data()?)?;
            return Some(Service { addr, auth: crate::local_token::auth_line() });
        }
        let bind = bind.map_or_else(saved, str::to_string);
        let addr = crate::desktop::connect_addr(&bind).filter(|_| crate::desktop::service_running(&bind))?;
        Some(Service { addr, auth: String::new() })
    }

    #[cfg(test)]
    pub fn at(addr: SocketAddr, auth: &str) -> Service {
        Service { addr, auth: auth.to_string() }
    }

    /// One request, answered with JSON (or nothing, which is `null`) within `timeout`.
    pub fn ask(&self, method: &str, path: &str, body: Option<&Value>, timeout: Duration) -> Result<Value, Failed> {
        let addr = self.addr;
        let lost = |e: std::io::Error| Failed::NoAnswer(format!("the service at {addr} didn't answer: {e}"));
        let mut stream = TcpStream::connect_timeout(&addr, timeout.min(Duration::from_secs(5))).map_err(lost)?;
        stream.set_read_timeout(Some(timeout)).map_err(lost)?;
        stream.set_write_timeout(Some(timeout)).map_err(lost)?;
        let host = match addr {
            SocketAddr::V6(a) => format!("[{}]:{}", a.ip(), a.port()),
            a => a.to_string(),
        };
        let (kind, text) = body.map_or(("", String::new()), |b| ("Content-Type: application/json\r\n", b.to_string()));
        let request = format!(
            "{method} {path} HTTP/1.0\r\nHost: {host}\r\nUser-Agent: candela/{}\r\n{}{kind}Content-Length: {}\r\nConnection: close\r\n\r\n{text}",
            env!("CARGO_PKG_VERSION"),
            self.auth,
            text.len(),
        );
        stream.write_all(request.as_bytes()).map_err(lost)?;
        let mut reply = Vec::new();
        stream.take(1 << 20).read_to_end(&mut reply).map_err(lost)?;
        let text = String::from_utf8_lossy(&reply);
        let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
        let status = head.lines().next().unwrap_or_default();
        let answer: Value = serde_json::from_str(body).unwrap_or(Value::Null);
        if status.starts_with("HTTP/1.") && status.split(' ').nth(1).is_some_and(|c| c.starts_with('2')) {
            return Ok(answer);
        }
        let why = answer.get("error").and_then(Value::as_str).unwrap_or(status);
        Err(Failed::Refused(why.to_string()))
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use serde_json::json;

    /// Listens for one request, answers it with `reply`, and hands the request over.
    pub fn answer(reply: &'static str) -> (SocketAddr, std::sync::mpsc::Receiver<String>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut got = Vec::new();
            let mut part = [0; 4096];
            let whole = |got: &[u8]| {
                let text = String::from_utf8_lossy(got).to_string();
                let (head, body) = text.split_once("\r\n\r\n")?;
                let length = head.lines().find_map(|l| l.strip_prefix("Content-Length: "))?;
                (body.len() >= length.parse().ok()?).then_some(text.clone())
            };
            let request = loop {
                let n = s.read(&mut part).unwrap();
                got.extend_from_slice(&part[..n]);
                if let Some(text) = whole(&got) {
                    break text;
                }
                assert!(n > 0, "the request ended early");
            };
            s.write_all(reply.as_bytes()).unwrap();
            let _ = tx.send(request);
        });
        (addr, rx)
    }

    const SOON: Duration = Duration::from_secs(5);

    #[test]
    fn a_request_is_signed_in_and_its_answer_read() {
        let (addr, seen) = answer("HTTP/1.1 200 OK\r\nContent-Length: 11\r\n\r\n{\"ok\":true}");
        let service = Service::at(addr, "Authorization: Bearer abc\r\n");
        assert_eq!(service.ask("POST", "/api/quick", Some(&json!({ "action": "gpu_stock" })), SOON), Ok(json!({ "ok": true })));
        let request = seen.recv_timeout(SOON).unwrap();
        assert!(request.starts_with("POST /api/quick HTTP/1.0\r\n"), "{request}");
        for part in ["Authorization: Bearer abc\r\n", "Content-Type: application/json\r\n", "\r\n\r\n{\"action\":\"gpu_stock\"}"] {
            assert!(request.contains(part), "{request}");
        }
        let (addr, seen) = answer("HTTP/1.1 204 No Content\r\n\r\n");
        assert_eq!(Service::at(addr, "").ask("GET", "/api/quick", None, SOON), Ok(Value::Null));
        assert!(!seen.recv_timeout(SOON).unwrap().contains("Content-Type"));
    }

    #[test]
    fn a_refusal_says_why_and_so_does_no_answer() {
        let (addr, _) = answer("HTTP/1.1 403 Forbidden\r\nContent-Length: 27\r\n\r\n{\"error\":\"from this PC only\"}");
        assert_eq!(Service::at(addr, "").ask("GET", "/api/x", None, SOON), Err(Failed::Refused("from this PC only".into())));
        let (addr, _) = answer("HTTP/1.1 500 Internal Server Error\r\n\r\n");
        assert_eq!(Service::at(addr, "").ask("GET", "/api/x", None, SOON), Err(Failed::Refused("HTTP/1.1 500 Internal Server Error".into())));
        // Nobody listens there any more.
        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        assert!(matches!(Service::at(free, "").ask("GET", "/api/x", None, SOON), Err(Failed::NoAnswer(_))));
    }
}
