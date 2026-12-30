//! A tiny HTTP endpoint for the devices' state:
//!
//! - `GET /` a readable summary of every device;
//! - `GET /state` every device's state as JSON;
//! - `GET /state/<busid or device name>` one device's state as JSON;
//! - `GET /do/<busid or device name>/<what>` tells a device something a test wants of
//!   it, that its answers get lost, say.

use crate::server::Server;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::time::Instant;

pub fn run(server: Arc<Server>, listener: TcpListener) {
    for stream in listener.incoming().flatten() {
        let server = Arc::clone(&server);
        std::thread::spawn(move || {
            let _ = answer(&server, stream);
        });
    }
}

/// Status, content type and body for `path`.
pub fn route(server: &Server, path: &str) -> (u16, &'static str, String) {
    let now = Instant::now();
    let path = path.split('?').next().unwrap_or("");
    match path.trim_end_matches('/') {
        "" => {
            let mut s = String::new();
            for slot in &server.slots {
                let attached = slot.attached.load(std::sync::atomic::Ordering::SeqCst);
                s += &format!(
                    "{} {} ({:04x}:{:04x}){}\n",
                    slot.busid,
                    slot.kind.id,
                    slot.kind.spec.vid,
                    slot.kind.spec.pid,
                    if attached { ", attached" } else { "" }
                );
                s += &slot.dev.lock().unwrap().summary(now);
            }
            (200, "text/plain; charset=utf-8", s)
        }
        "/state" => {
            let all: Vec<Value> = server.slots.iter().map(|s| s.state(now)).collect();
            (
                200,
                "application/json",
                json!({ "devices": all }).to_string(),
            )
        }
        p if p.starts_with("/state/") => {
            let name = &p["/state/".len()..];
            match server
                .slots
                .iter()
                .find(|s| s.busid == name || s.kind.id == name)
            {
                Some(slot) => (200, "application/json", slot.state(now).to_string()),
                None => (404, "text/plain", format!("no device {name}\n")),
            }
        }
        p if p.starts_with("/do/") => {
            let (name, what) = p["/do/".len()..].split_once('/').unwrap_or_default();
            let mut slots = server.slots.iter();
            match slots.find(|s| s.busid == name || s.kind.id == name) {
                Some(slot) => match slot.tell(what) {
                    Ok(()) => {
                        server.log.event(Some(slot), what);
                        (200, "text/plain", "ok\n".into())
                    }
                    Err(e) => (400, "text/plain; charset=utf-8", format!("{e}\n")),
                },
                None => (404, "text/plain", format!("no device {name}\n")),
            }
        }
        _ => (404, "text/plain", "not found\n".into()),
    }
}

fn answer(server: &Server, stream: TcpStream) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    // Skip the headers.
    let mut h = String::new();
    while reader.read_line(&mut h)? > 2 {
        h.clear();
    }
    let mut parts = line.split_whitespace();
    let (method, path) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    let (status, ctype, body) = if method == "GET" {
        route(server, path)
    } else {
        (405, "text/plain", "only GET\n".into())
    };
    let mut w = stream;
    write!(
        w,
        "HTTP/1.1 {status} {}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        if status == 200 { "OK" } else { "Error" },
        body.len()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::kind;
    use crate::server::{Log, Slot};

    #[test]
    fn routes() {
        let server = Server {
            slots: vec![
                Arc::new(Slot::new(kind("lighting-node-pro").unwrap(), 0, 0)),
                Arc::new(Slot::new(kind("commander-pro").unwrap(), 1, 0)),
                Arc::new(Slot::new(kind("coreliquid-s360").unwrap(), 2, 0)),
            ],
            log: Log::new(None, false),
        };
        let (s, _, text) = route(&server, "/");
        assert_eq!(s, 200);
        assert!(text.contains("1-2 commander-pro (1b1c:0c10)"));
        let (_, _, all) = route(&server, "/state");
        let v: Value = serde_json::from_str(&all).unwrap();
        assert_eq!(v["devices"][1]["state"]["fans"][2]["kind"], "3-pin");
        let (s, _, one) = route(&server, "/state/commander-pro");
        assert_eq!(s, 200);
        assert_eq!(serde_json::from_str::<Value>(&one).unwrap()["busid"], "1-2");
        assert_eq!(route(&server, "/state/1-1").0, 200);
        assert_eq!(route(&server, "/state/nope").0, 404);
        assert_eq!(route(&server, "/do/1-3/lose-2").0, 200);
        assert_eq!(route(&server, "/do/1-3/dance").0, 400);
        assert_eq!(route(&server, "/do/1-1/lose-2").0, 400);
        assert_eq!(route(&server, "/do/nope/quiet").0, 404);
    }
}
