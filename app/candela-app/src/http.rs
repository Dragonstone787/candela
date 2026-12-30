//! A minimal HTTP/1.1 client for the service's API on this machine: one request
//! per connection with small JSON bodies ([`request`]), or many on a connection kept
//! open, for the dashboard windows' pictures ([`Connection`]). (No TLS and no proxies
//! are ever involved, so the standard library's sockets are all it needs.)
//!
//! Requests carry no `Origin` header, so the service's checks against other web
//! pages let them through, as they do for curl and scripts. The service's API
//! wants the local token too (`Authorization: Bearer`, see `api.rs`).

use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

/// The largest answer read (the API's answers here are a few kilobytes).
const MAX_RESPONSE: u64 = 4 << 20;
/// The largest on a kept connection: a picture of 2560 × 1600 pixels is a few megabytes.
const MAX_KEPT: usize = 32 << 20;

/// How long a connection may take. On this machine the system makes one in under a
/// millisecond, also to a program that is busy; but Windows tries a port nobody
/// listens on for two seconds before it says so, and the app would wait that long,
/// more than once, before it starts the service.
const CONNECT: Duration = Duration::from_millis(300);

/// An answer: status code and body.
#[derive(Debug, PartialEq)]
pub struct Response {
    pub status: u16,
    pub body: Vec<u8>,
}

/// Sends one request and reads the whole answer. `body` is sent as JSON; `token`,
/// the local token, as `Authorization: Bearer`.
pub fn request(
    addr: SocketAddr,
    method: &str,
    path: &str,
    body: Option<&[u8]>,
    token: Option<&str>,
    timeout: Duration,
) -> io::Result<Response> {
    let mut stream = TcpStream::connect_timeout(&addr, timeout.min(CONNECT))?;
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(timeout))?;
    let mut head = head_of(addr, method, path, token);
    head.push_str("Accept: application/json\r\nConnection: close\r\n");
    match body {
        Some(b) => head.push_str(&format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n",
            b.len()
        )),
        None if method != "GET" && method != "HEAD" => head.push_str("Content-Length: 0\r\n"),
        None => {}
    }
    head.push_str("\r\n");
    let mut out = head.into_bytes();
    out.extend_from_slice(body.unwrap_or_default());
    stream.write_all(&out)?;
    let mut raw = Vec::new();
    stream.take(MAX_RESPONSE).read_to_end(&mut raw)?;
    parse_response(&raw)
}

/// A request's first lines, signed in with `token`; its other headers follow.
fn head_of(addr: SocketAddr, method: &str, path: &str, token: Option<&str>) -> String {
    let mut head = format!(
        "{method} {path} HTTP/1.1\r\nHost: {}\r\nUser-Agent: candela-app/{}\r\n",
        crate::config::authority(addr),
        env!("CANDELA_VERSION"),
    );
    if let Some(token) = token {
        head.push_str(&crate::local_token_file::header_line(token));
    }
    head
}

fn invalid(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.to_string())
}

/// An answer on a kept connection.
#[derive(Debug, PartialEq)]
pub struct Answer {
    pub status: u16,
    pub etag: Option<String>,
    pub body: Vec<u8>,
}

/// A connection for one request after the other. After an error it is of no more use:
/// an answer may still be on its way.
#[derive(Debug)]
pub struct Connection {
    stream: TcpStream,
    addr: SocketAddr,
    /// The service said it closes the connection after its last answer.
    over: bool,
}

impl Connection {
    /// `timeout`: how long the service may take over each answer.
    pub fn open(addr: SocketAddr, timeout: Duration) -> io::Result<Self> {
        let stream = TcpStream::connect_timeout(&addr, timeout.min(CONNECT))?;
        stream.set_read_timeout(Some(timeout))?;
        stream.set_write_timeout(Some(timeout))?;
        Ok(Self { stream, addr, over: false })
    }

    /// Whether another request can go out on it, as far as the service has said.
    pub fn usable(&self) -> bool {
        !self.over
    }

    /// `GET path`, signed in with `token`; 304 while what is there still has `etag`.
    pub fn get(&mut self, path: &str, token: Option<&str>, etag: Option<&str>) -> io::Result<Answer> {
        let mut head = head_of(self.addr, "GET", path, token);
        if let Some(etag) = etag {
            head.push_str(&format!("If-None-Match: {etag}\r\n"));
        }
        head.push_str("\r\n");
        self.stream.write_all(head.as_bytes())?;
        self.read_answer()
    }

    fn read_answer(&mut self) -> io::Result<Answer> {
        let mut raw = Vec::new();
        let head = loop {
            if let Some(head) = Head::find(&raw)? {
                break head;
            }
            self.read_more(&mut raw)?;
        };
        self.over = head.closes;
        let mut body = raw.split_off(head.len);
        if matches!(head.status, 204 | 304) {
            body.clear();
        } else if head.chunked {
            // (Only one answer is ever on its way: the last chunk ends what there is.)
            while !body.ends_with(b"0\r\n\r\n") || dechunk(&body).is_err() {
                self.read_more(&mut body)?;
            }
            body = dechunk(&body)?;
        } else if let Some(length) = head.length {
            if length > MAX_KEPT {
                return Err(invalid("the answer is too long"));
            }
            let have = body.len();
            if have > length {
                return Err(invalid("more came than was asked for"));
            }
            body.resize(length, 0);
            self.stream.read_exact(&mut body[have..])?;
        } else {
            // Its end is the connection's.
            self.over = true;
            (&self.stream).take(MAX_KEPT as u64).read_to_end(&mut body)?;
        }
        Ok(Answer { status: head.status, etag: head.etag, body })
    }

    fn read_more(&mut self, into: &mut Vec<u8>) -> io::Result<()> {
        let mut part = [0; 4096];
        match self.stream.read(&mut part)? {
            0 => Err(io::ErrorKind::UnexpectedEof.into()),
            _ if into.len() > MAX_KEPT => Err(invalid("the answer is too long")),
            n => {
                into.extend_from_slice(&part[..n]);
                Ok(())
            }
        }
    }
}

/// What an answer's first lines say.
struct Head {
    /// Its length, with the empty line after it.
    len: usize,
    status: u16,
    /// The body's length, where it is given.
    length: Option<usize>,
    chunked: bool,
    etag: Option<String>,
    /// The connection closes after it.
    closes: bool,
}

impl Head {
    /// The head at the start of `raw`; `None` while it isn't all there.
    fn find(raw: &[u8]) -> io::Result<Option<Self>> {
        match raw.windows(4).position(|w| w == b"\r\n\r\n") {
            Some(end) => Self::parse(&raw[..end], end + 4).map(Some),
            None => Ok(None),
        }
    }

    fn parse(head: &[u8], len: usize) -> io::Result<Self> {
        let head = std::str::from_utf8(head).map_err(|_| invalid("unreadable HTTP header"))?;
        let mut lines = head.split("\r\n");
        let status_line = lines.next().unwrap_or_default();
        let mut parts = status_line.split_whitespace();
        let version = parts.next().unwrap_or_default();
        if !version.starts_with("HTTP/1.") {
            return Err(invalid("not an HTTP response"));
        }
        let status: u16 = parts
            .next()
            .and_then(|s| s.parse().ok())
            .ok_or_else(|| invalid("no status code"))?;
        let mut head = Self { len, status, length: None, chunked: false, etag: None, closes: version == "HTTP/1.0" };
        for line in lines {
            let Some((name, value)) = line.split_once(':') else {
                continue;
            };
            let value = value.trim();
            if name.eq_ignore_ascii_case("content-length") {
                let length = value.parse().map_err(|_| invalid("bad Content-Length"))?;
                head.length = Some(length);
            } else if name.eq_ignore_ascii_case("transfer-encoding") {
                head.chunked = value.to_ascii_lowercase().contains("chunked");
            } else if name.eq_ignore_ascii_case("etag") {
                head.etag = Some(value.to_string());
            } else if name.eq_ignore_ascii_case("connection") {
                head.closes = value.eq_ignore_ascii_case("close");
            }
        }
        Ok(head)
    }
}

/// Parses a complete response (the server closed the connection after it).
pub fn parse_response(raw: &[u8]) -> io::Result<Response> {
    let head = Head::find(raw)?.ok_or_else(|| invalid("incomplete HTTP response"))?;
    let rest = &raw[head.len..];
    let body = if head.chunked {
        dechunk(rest)?
    } else if let Some(n) = head.length {
        if rest.len() < n {
            return Err(invalid("the response ended early"));
        }
        rest[..n].to_vec()
    } else {
        rest.to_vec()
    };
    Ok(Response { status: head.status, body })
}

/// Decodes a `Transfer-Encoding: chunked` body.
fn dechunk(mut data: &[u8]) -> io::Result<Vec<u8>> {
    let mut out = Vec::new();
    loop {
        let line_end = data
            .windows(2)
            .position(|w| w == b"\r\n")
            .ok_or_else(|| invalid("bad chunk"))?;
        let size_text = std::str::from_utf8(&data[..line_end]).map_err(|_| invalid("bad chunk"))?;
        let size_hex = size_text.split(';').next().unwrap_or_default().trim();
        let size = usize::from_str_radix(size_hex, 16).map_err(|_| invalid("bad chunk size"))?;
        data = &data[line_end + 2..];
        if size == 0 {
            return Ok(out);
        }
        if data.len() < size + 2 {
            return Err(invalid("the response ended early"));
        }
        out.extend_from_slice(&data[..size]);
        data = &data[size + 2..];
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::mpsc;
    use std::thread;

    /// A one-shot server: answers the first request with `answer` and returns the
    /// request it received.
    pub fn serve_once(answer: &'static [u8]) -> (SocketAddr, mpsc::Receiver<String>) {
        serve(vec![answer])
    }

    /// A server that answers one request after the other with `answers`, one
    /// connection each, and returns the requests it received.
    pub fn serve(answers: Vec<&'static [u8]>) -> (SocketAddr, mpsc::Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            for answer in answers {
                let (mut conn, _) = listener.accept().unwrap();
                conn.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
                let mut got = Vec::new();
                let mut buf = [0u8; 4096];
                // Read the head, then as much body as Content-Length says.
                loop {
                    let n = conn.read(&mut buf).unwrap();
                    got.extend_from_slice(&buf[..n]);
                    let text = String::from_utf8_lossy(&got).to_string();
                    if let Some(end) = text.find("\r\n\r\n") {
                        let length = text
                            .lines()
                            .find_map(|l| l.strip_prefix("Content-Length: "))
                            .map_or(0, |v| v.trim().parse::<usize>().unwrap());
                        if got.len() >= end + 4 + length {
                            break;
                        }
                    }
                    if n == 0 {
                        break;
                    }
                }
                conn.write_all(answer).unwrap();
                if tx.send(String::from_utf8(got).unwrap()).is_err() {
                    return;
                }
            }
        });
        (addr, rx)
    }

    #[test]
    fn get_with_content_length() {
        let (addr, rx) = serve_once(
            b"HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: 11\r\n\r\n{\"ok\":true}",
        );
        let r = request(addr, "GET", "/api/status", None, None, Duration::from_secs(5)).unwrap();
        assert_eq!(r.status, 200);
        assert_eq!(r.body, b"{\"ok\":true}");
        let req = rx.recv().unwrap();
        assert!(req.starts_with("GET /api/status HTTP/1.1\r\n"), "{req}");
        assert!(req.contains(&format!("\r\nHost: {addr}\r\n")), "{req}");
        assert!(!req.contains("Content-Length"), "{req}");
        assert!(!req.to_ascii_lowercase().contains("origin:"), "{req}");
        assert!(!req.contains("Authorization"), "no token: {req}");
    }

    #[test]
    fn patch_sends_a_json_body() {
        let (addr, rx) = serve_once(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}");
        let body = br#"{"brightness":0.5}"#;
        let r = request(
            addr,
            "PATCH",
            "/api/settings",
            Some(body),
            Some("00ff00ff00ff00ff00ff00ff00ff00ff"),
            Duration::from_secs(5),
        )
        .unwrap();
        assert_eq!(
            r,
            Response {
                status: 200,
                body: b"{}".to_vec()
            }
        );
        let req = rx.recv().unwrap();
        assert!(req.starts_with("PATCH /api/settings HTTP/1.1\r\n"), "{req}");
        assert!(req.contains("Content-Type: application/json\r\n"), "{req}");
        assert!(req.contains("Content-Length: 18\r\n"), "{req}");
        assert!(req.contains("\r\nAuthorization: Bearer 00ff00ff00ff00ff00ff00ff00ff00ff\r\n"), "{req}");
        assert!(req.ends_with("\r\n\r\n{\"brightness\":0.5}"), "{req}");
    }

    #[test]
    fn post_without_body_sends_zero_length() {
        let (addr, rx) = serve_once(b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\n\r\n");
        let r = request(addr, "POST", "/api/x", None, None, Duration::from_secs(5)).unwrap();
        assert_eq!(r.status, 404);
        assert!(rx.recv().unwrap().contains("Content-Length: 0\r\n"));
    }

    #[test]
    fn chunked_and_unframed_bodies() {
        let r = parse_response(
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4\r\n{\"a\"\r\n3;x=y\r\n:1}\r\n0\r\n\r\n",
        )
        .unwrap();
        assert_eq!(r.body, b"{\"a\":1}");
        let r = parse_response(b"HTTP/1.0 500 Oops\r\n\r\nbody until close").unwrap();
        assert_eq!(
            (r.status, r.body.as_slice()),
            (500, &b"body until close"[..])
        );
        assert!(parse_response(b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nshort").is_err());
        assert!(parse_response(b"SSH-2.0-OpenSSH\r\n\r\n").is_err());
        assert!(parse_response(b"HTTP/1.1 200 OK\r\n").is_err());
    }

    /// A server that keeps its connections open: `answers` go out one per request, all
    /// on the first connection; what it was asked is sent on.
    pub fn serve_kept(answers: Vec<Vec<u8>>) -> (SocketAddr, mpsc::Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let (mut conn, _) = listener.accept().unwrap();
            for answer in answers {
                let mut got = Vec::new();
                let mut byte = [0; 1];
                while !got.ends_with(b"\r\n\r\n") {
                    if conn.read(&mut byte).unwrap_or(0) == 0 {
                        return;
                    }
                    got.push(byte[0]);
                }
                let _ = tx.send(String::from_utf8(got).unwrap());
                // In two parts, as a long one comes.
                let (first, rest) = answer.split_at(answer.len() / 2);
                conn.write_all(first).unwrap();
                thread::sleep(Duration::from_millis(5));
                conn.write_all(rest).unwrap();
            }
        });
        (addr, rx)
    }

    #[test]
    fn a_kept_connection_takes_one_request_after_the_other() {
        let picture: Vec<u8> = (0..20_000u32).map(|i| i as u8).collect();
        let mut first = b"HTTP/1.1 200 OK\r\nETag: \"7\"\r\ncontent-length: 20000\r\n\r\n".to_vec();
        first.extend(&picture);
        let (addr, rx) = serve_kept(vec![
            first,
            // (What a 304 says of the length is the picture's it stands for.)
            b"HTTP/1.1 304 Not Modified\r\netag: \"7\"\r\nContent-Length: 20000\r\n\r\n".to_vec(),
            b"HTTP/1.1 204 No Content\r\n\r\n".to_vec(),
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4\r\n{\"a\"\r\n3\r\n:1}\r\n0\r\n\r\n".to_vec(),
            b"HTTP/1.1 404 Not Found\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}".to_vec(),
        ]);
        let mut c = Connection::open(addr, Duration::from_secs(5)).unwrap();
        let token = "00ff00ff00ff00ff00ff00ff00ff00ff";
        assert_eq!(c.get("/p", Some(token), None).unwrap(), Answer { status: 200, etag: Some("\"7\"".into()), body: picture });
        let nothing = |status, etag: Option<&str>| Answer { status, etag: etag.map(str::to_string), body: Vec::new() };
        assert_eq!(c.get("/p", Some(token), Some("\"7\"")).unwrap(), nothing(304, Some("\"7\"")));
        assert_eq!(c.get("/p", None, None).unwrap(), nothing(204, None));
        assert_eq!(c.get("/s", None, None).unwrap().body, b"{\"a\":1}");
        assert!(c.usable());
        assert_eq!(c.get("/p", None, None).unwrap().status, 404);
        assert!(!c.usable(), "the service said it closes it");

        let asked: Vec<String> = rx.iter().take(3).collect();
        assert!(asked[0].starts_with("GET /p HTTP/1.1\r\n") && !asked[0].contains("If-None-Match"), "{}", asked[0]);
        assert!(asked[0].contains(&format!("\r\nHost: {addr}\r\n")) && !asked[0].contains("Connection: close"), "{}", asked[0]);
        assert!(asked[1].contains("\r\nIf-None-Match: \"7\"\r\n") && asked[1].contains(&format!("Bearer {token}\r\n")), "{}", asked[1]);
        assert!(!asked[2].contains("Authorization"), "{}", asked[2]);
    }

    #[test]
    fn a_kept_connection_that_breaks_is_an_error() {
        let short = b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nshort".to_vec();
        let endless = b"HTTP/1.1 200 OK\r\nContent-Length: 99999999999\r\n\r\n".to_vec();
        for answer in [short, endless, b"HTTP/1.1 200 OK\r\n".to_vec(), b"SSH-2.0-OpenSSH\r\n\r\n".to_vec()] {
            let (addr, _rx) = serve_kept(vec![answer]);
            assert!(Connection::open(addr, Duration::from_secs(5)).unwrap().get("/", None, None).is_err());
        }
        // One without a length ends with its connection.
        let (addr, _rx) = serve_kept(vec![b"HTTP/1.1 200 OK\r\n\r\nall there is".to_vec()]);
        let mut c = Connection::open(addr, Duration::from_secs(5)).unwrap();
        assert_eq!(c.get("/", None, None).unwrap().body, b"all there is");
        assert!(!c.usable());
    }

    #[test]
    fn nothing_listening_is_an_error() {
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let addr = SocketAddr::from(([127, 0, 0, 1], port));
        let asked = std::time::Instant::now();
        assert!(request(addr, "GET", "/", None, None, Duration::from_secs(5)).is_err());
        // Windows alone would take two seconds.
        assert!(asked.elapsed() < Duration::from_millis(1500), "{:?}", asked.elapsed());
    }
}
