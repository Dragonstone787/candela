//! Asking a running Candela service to stop, the way the tray app's "Quit Candela"
//! does: `POST /api/shutdown`, after which the service hands every device back and
//! ends. One plain HTTP request per connection on this machine; no `Origin` header,
//! so the service's checks against other web pages let it through, as for curl.
//! The service also wants the account's local token (`local_token_file.rs`) as
//! `Authorization: Bearer`. Setup sends it only right after the service at that
//! address proved, for a fresh nonce, that it is the one this account's instance
//! file names (`GET /api/status?nonce=…`, see `instance_file.rs`): never to a
//! program that took the port after the service ended. Without the token (no proof,
//! another account's service, or a version older than the token, which needs none)
//! the request goes without it, the answer of a service that wants it is 401, and
//! Setup goes on to end whatever still runs from the folder.
//!
//! Before that Setup asks whether a screen's memory is being written (`GET
//! /api/lcd/firmware`, which versions before the stop's answer have too): the stop
//! then waits for the write, and Setup waits as long ([`writing`], [`shutdown`]).

use crate::instance_file::{self, Instance};
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

/// Requests on this machine are answered in milliseconds; this only bounds a hang.
const TIMEOUT: Duration = Duration::from_secs(3);

/// `host:port` for a `Host` header (`[v6]:port` for IPv6).
fn authority(addr: SocketAddr) -> String {
    match addr {
        SocketAddr::V6(a) => format!("[{}]:{}", a.ip(), a.port()),
        a => a.to_string(),
    }
}

/// Sends one request (signed in with `token`, when given) and returns the status
/// code and body.
fn request(addr: SocketAddr, method: &str, path: &str, token: Option<&str>) -> io::Result<(u16, String)> {
    let mut stream = TcpStream::connect_timeout(&addr, TIMEOUT)?;
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    let length = if method == "GET" {
        ""
    } else {
        "Content-Length: 0\r\n"
    };
    let auth = token.map(crate::local_token_file::header_line).unwrap_or_default();
    let head = format!(
        "{method} {path} HTTP/1.1\r\nHost: {}\r\nUser-Agent: candela-setup/{}\r\nAccept: application/json\r\n\
         {auth}{length}Connection: close\r\n\r\n",
        authority(addr),
        env!("CANDELA_VERSION"),
    );
    stream.write_all(head.as_bytes())?;
    let mut raw = Vec::new();
    stream.take(1 << 20).read_to_end(&mut raw)?;
    let text = String::from_utf8_lossy(&raw);
    let status = text
        .strip_prefix("HTTP/1.")
        .and_then(|rest| rest.get(2..))
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|code| code.parse().ok())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "not an HTTP response"))?;
    let body = text
        .split_once("\r\n\r\n")
        .map_or("", |(_, b)| b)
        .to_string();
    Ok((status, body))
}

/// Whether the program listening at `addr` is a Candela service (its status answer,
/// which needs no token).
pub fn is_candela(addr: SocketAddr) -> bool {
    request(addr, "GET", "/api/status", None)
        .is_ok_and(|(status, body)| status == 200 && body.contains("\"uptime_s\""))
}

/// Whether the service at `addr` is the one `instance` names: its id, and the
/// proof of the file's secret for a fresh nonce. A file without a secret (a version
/// older than the token) proves nothing here.
pub fn proves(addr: SocketAddr, instance: &Instance) -> bool {
    if instance.secret.is_none() {
        return false;
    }
    let nonce = instance_file::nonce();
    request(addr, "GET", &format!("/api/status?nonce={nonce}"), None).is_ok_and(|(status, body)| {
        status == 200
            && serde_json::from_str(&body).is_ok_and(|v: serde_json::Value| instance.answered_by(&v, &nonce))
    })
}

/// What a service is writing to a device now, which stopping it would cut off.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Writing {
    /// A screen's memory, or anything else the stop waits for (`flash_busy`).
    pub memory: bool,
    /// A manufacturer's package's firmware (`firmware_busy`): Setup and the
    /// uninstaller stop nothing then.
    pub firmware: bool,
}

/// What the service at `addr` is writing now (`GET /api/lcd/firmware`): its
/// `flash_busy` and `firmware_busy`, or in versions without them, whether a screen's
/// firmware update runs. `None` when it doesn't answer so. Signed in as [`shutdown`].
pub fn writing(addr: SocketAddr, own: Option<(&Instance, &str)>) -> Option<Writing> {
    let token = own.filter(|(instance, _)| proves(addr, instance)).map(|(_, token)| token);
    let (status, body) = request(addr, "GET", "/api/lcd/firmware", token).ok()?;
    let v: serde_json::Value = serde_json::from_str(&body).ok().filter(|_| status == 200)?;
    let busy = v.get("flash_busy").and_then(serde_json::Value::as_bool);
    Some(Writing {
        memory: busy.unwrap_or_else(|| v["job"]["state"] == "running"),
        firmware: v["firmware_busy"] == true,
    })
}

/// Asks the service at `addr` to stop. With `own` (this account's instance file and
/// local token), signed in with the token, but only when the service there has
/// just proved it is that instance ([`proves`]); otherwise without it. Returns how
/// long the stop waits for a screen's memory first, when the answer says one is
/// being written (`flash_busy`, `flash_wait_s`).
pub fn shutdown(addr: SocketAddr, own: Option<(&Instance, &str)>) -> Result<Option<Duration>, String> {
    let token = own.filter(|(instance, _)| proves(addr, instance)).map(|(_, token)| token);
    match request(addr, "POST", "/api/shutdown", token) {
        Ok((status, body)) if (200..300).contains(&status) => {
            let v: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
            let wait = v["flash_wait_s"].as_u64().map(Duration::from_secs);
            Ok(wait.filter(|_| v["flash_busy"] == true))
        }
        Ok((status, body)) => Err(format!(
            "Candela at {} answered {status}: {}",
            authority(addr),
            body.trim()
        )),
        Err(e) => Err(format!(
            "Candela at {} does not answer: {e}",
            authority(addr)
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::mpsc;
    use std::thread;

    /// Answers each of `answers` in turn; sends back each request's first line.
    fn serve(answers: Vec<&'static str>) -> (SocketAddr, mpsc::Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            for answer in answers {
                let (mut conn, _) = listener.accept().unwrap();
                let mut got = Vec::new();
                let mut buf = [0u8; 1024];
                while !got.windows(4).any(|w| w == b"\r\n\r\n") {
                    let n = conn.read(&mut buf).unwrap();
                    if n == 0 {
                        break;
                    }
                    got.extend_from_slice(&buf[..n]);
                }
                conn.write_all(answer.as_bytes()).unwrap();
                let text = String::from_utf8(got).unwrap();
                tx.send(text).unwrap();
            }
        });
        (addr, rx)
    }

    #[test]
    fn a_candela_service_is_recognised_and_asked_to_stop() {
        let (addr, rx) = serve(vec![
            "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\n\r\n{\"version\":\"0.1.8\",\"uptime_s\":12}",
            "HTTP/1.1 200 OK\r\ncontent-length: 11\r\n\r\n{\"ok\":true}",
        ]);
        assert!(is_candela(addr));
        let req = rx.recv().unwrap();
        assert!(req.starts_with("GET /api/status HTTP/1.1\r\n"), "{req}");
        assert!(req.contains(&format!("\r\nHost: {addr}\r\n")), "{req}");
        assert!(!req.to_ascii_lowercase().contains("origin:"), "{req}");
        assert!(!req.contains("Authorization"), "{req}");
        shutdown(addr, None).unwrap();
        let req = rx.recv().unwrap();
        assert!(req.starts_with("POST /api/shutdown HTTP/1.1\r\n"), "{req}");
        assert!(req.contains("Content-Length: 0\r\n"), "{req}");
        assert!(!req.contains("Authorization"), "{req}");
    }

    const SECRET: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";

    /// A service that answers a status with `status(nonce)` and anything else with
    /// `{"ok":true}`, and sends each request's head back.
    fn serve_proving(count: usize, status: fn(&str) -> String) -> (SocketAddr, mpsc::Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            for _ in 0..count {
                let (mut conn, _) = listener.accept().unwrap();
                let mut got = Vec::new();
                let mut buf = [0u8; 1024];
                while !got.windows(4).any(|w| w == b"\r\n\r\n") {
                    let n = conn.read(&mut buf).unwrap();
                    if n == 0 {
                        break;
                    }
                    got.extend_from_slice(&buf[..n]);
                }
                let text = String::from_utf8(got).unwrap();
                let body = match text.split_once("GET /api/status?nonce=") {
                    Some((_, rest)) => status(rest.split(' ').next().unwrap()),
                    None => "{\"ok\":true}".to_string(),
                };
                let answer = format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\n\r\n{body}", body.len());
                conn.write_all(answer.as_bytes()).unwrap();
                tx.send(text).unwrap();
            }
        });
        (addr, rx)
    }

    #[test]
    fn the_token_goes_only_right_after_a_fresh_proof() {
        let token = "00ff".repeat(16);
        let instance = |addr: SocketAddr| Instance { id: "mine".into(), pid: 7, addr, secret: Some(SECRET.into()) };
        // The service proves it: the shutdown carries the token.
        let (addr, rx) = serve_proving(2, |nonce| {
            format!("{{\"version\":\"0.1.20\",\"uptime_s\":1,\"instance\":\"mine\",\"proof\":\"{}\"}}", instance_file::proof(SECRET, nonce))
        });
        shutdown(addr, Some((&instance(addr), &token))).unwrap();
        let proof = rx.recv().unwrap();
        assert!(proof.starts_with("GET /api/status?nonce=") && !proof.contains("Authorization"), "{proof}");
        let req = rx.recv().unwrap();
        assert!(req.starts_with("POST /api/shutdown HTTP/1.1\r\n"), "{req}");
        assert!(req.contains(&format!("\r\nAuthorization: Bearer {token}\r\n")), "{req}");
        // A wrong proof, none, or another id (a program that took the port): no token.
        for status in [
            (|_: &str| "{\"version\":\"0.1.20\",\"uptime_s\":1,\"instance\":\"mine\",\"proof\":\"00\"}".to_string()) as fn(&str) -> String,
            |_| "{\"version\":\"0.1.20\",\"uptime_s\":1,\"instance\":\"mine\"}".to_string(),
            |nonce| format!("{{\"version\":\"0.1.20\",\"uptime_s\":1,\"instance\":\"theirs\",\"proof\":\"{}\"}}", instance_file::proof(SECRET, nonce)),
        ] {
            let (addr, rx) = serve_proving(2, status);
            let _ = shutdown(addr, Some((&instance(addr), &token)));
            assert!(rx.recv().unwrap().starts_with("GET /api/status?nonce="));
            assert!(!rx.recv().unwrap().contains("Authorization"));
        }
        // An instance file without a secret proves nothing: no token, and no proof asked.
        let (addr, rx) = serve_proving(1, |_| String::new());
        let old = Instance { secret: None, ..instance(addr) };
        shutdown(addr, Some((&old, &token))).unwrap();
        let req = rx.recv().unwrap();
        assert!(req.starts_with("POST /api/shutdown ") && !req.contains("Authorization"), "{req}");
    }

    /// Setup learns that a screen's memory is being written, from versions with the
    /// field and from older ones (their firmware update), and how long the stop waits.
    #[test]
    fn a_screens_memory_being_written_is_asked_and_told() {
        let (addr, rx) = serve(vec![
            "HTTP/1.1 200 OK\r\n\r\n{\"panels\":[],\"job\":null,\"flash_busy\":true}",
            "HTTP/1.1 200 OK\r\n\r\n{\"panels\":[],\"job\":{\"id\":1,\"state\":\"running\"}}",
            "HTTP/1.1 200 OK\r\n\r\n{\"panels\":[],\"job\":{\"id\":1,\"state\":\"done\"}}",
            "HTTP/1.1 401 Unauthorized\r\n\r\n{\"error\":\"sign in\"}",
            "HTTP/1.1 200 OK\r\n\r\n{\"ok\":true,\"flash_busy\":true,\"flash_wait_s\":300}",
            "HTTP/1.1 200 OK\r\n\r\n{\"ok\":true,\"flash_busy\":false,\"flash_wait_s\":0}",
            "HTTP/1.1 200 OK\r\n\r\n{\"ok\":true}",
        ]);
        let memory = Some(Writing { memory: true, firmware: false });
        assert_eq!(writing(addr, None), memory);
        assert!(rx.recv().unwrap().starts_with("GET /api/lcd/firmware HTTP/1.1\r\n"));
        assert_eq!(writing(addr, None), memory, "an older version's update");
        assert_eq!(writing(addr, None), Some(Writing::default()));
        assert_eq!(writing(addr, None), None, "no answer to go by");
        assert_eq!(shutdown(addr, None), Ok(Some(Duration::from_secs(300))));
        assert_eq!(shutdown(addr, None), Ok(None));
        assert_eq!(shutdown(addr, None), Ok(None), "an older version says nothing");
    }

    /// Setup learns that a manufacturer's device gets new firmware, which it doesn't cut
    /// off, and how long the service would wait for it.
    #[test]
    fn a_packages_firmware_being_written_is_asked_and_told() {
        let (addr, _rx) = serve(vec![
            "HTTP/1.1 200 OK\r\n\r\n{\"panels\":[],\"job\":null,\"flash_busy\":true,\"firmware_busy\":true}",
            "HTTP/1.1 200 OK\r\n\r\n{\"panels\":[],\"job\":null,\"flash_busy\":true,\"firmware_busy\":false}",
            "HTTP/1.1 200 OK\r\n\r\n{\"ok\":true,\"flash_busy\":true,\"flash_wait_s\":1980,\"firmware_busy\":true}",
        ]);
        assert_eq!(writing(addr, None), Some(Writing { memory: true, firmware: true }));
        assert_eq!(writing(addr, None), Some(Writing { memory: true, firmware: false }), "a screen's memory");
        assert_eq!(shutdown(addr, None), Ok(Some(Duration::from_secs(1980))), "the package's own limit");
    }

    #[test]
    fn other_programs_and_refusals_are_told_apart() {
        let (addr, _rx) = serve(vec![
            "HTTP/1.1 200 OK\r\n\r\n<html>another program</html>",
            "HTTP/1.1 403 Forbidden\r\n\r\n{\"error\":\"no\"}",
            "SSH-2.0-OpenSSH\r\n\r\n",
        ]);
        assert!(!is_candela(addr));
        assert!(shutdown(addr, None).unwrap_err().contains("403"));
        assert!(shutdown(addr, None).unwrap_err().contains("does not answer"));
        // Nothing listening.
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let closed = SocketAddr::from(([127, 0, 0, 1], port));
        assert!(!is_candela(closed));
        assert!(shutdown(closed, None).is_err());
    }
}
