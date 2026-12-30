//! The connection to the broker: TCP, or TLS over it (rustls with ring, no
//! OpenSSL: the web's root certificates and, when set, the broker's own
//! certificate authority), with time limits on everything, so a slow or gone
//! broker holds up only this link's own thread.

use super::packet::{self, Packet};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, ServerName};
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long connecting (and the TLS handshake) may take.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// How long one read waits: the link's thread looks around this often.
pub const READ_SLICE: Duration = Duration::from_millis(200);
/// A write the broker doesn't take in this long ends the connection.
const WRITE_TIMEOUT: Duration = Duration::from_secs(5);

trait Stream: Read + Write + Send {}
impl<T: Read + Write + Send> Stream for T {}

/// An open connection.
pub struct Conn {
    stream: Box<dyn Stream>,
    /// Bytes read that aren't a whole packet yet.
    inbuf: Vec<u8>,
    pub last_sent: Instant,
    pub last_heard: Instant,
}

/// TLS: `ca_file` is a PEM file with the certificate authority of a broker
/// that has its own, trusted besides the web's.
pub struct Tls<'a> {
    pub ca_file: Option<&'a Path>,
}

impl Conn {
    /// Connects to `host:port`, over TLS when asked.
    pub fn open(host: &str, port: u16, tls: Option<Tls>) -> Result<Self, String> {
        let addrs = (host, port)
            .to_socket_addrs()
            .map_err(|e| format!("cannot find {host:?}: {e}"))?;
        let mut last = None;
        let mut tcp = None;
        for addr in addrs {
            match TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT) {
                Ok(s) => {
                    tcp = Some(s);
                    break;
                }
                Err(e) => last = Some(e),
            }
        }
        let tcp = tcp.ok_or_else(|| match last {
            Some(e) => format!("cannot reach {host:?}, port {port}: {e}"),
            None => format!("cannot find {host:?}"),
        })?;
        let _ = tcp.set_nodelay(true);
        tcp.set_read_timeout(Some(READ_SLICE))
            .and_then(|()| tcp.set_write_timeout(Some(WRITE_TIMEOUT)))
            .map_err(|e| e.to_string())?;
        let stream: Box<dyn Stream> = match tls {
            None => Box::new(tcp),
            Some(t) => Box::new(tls_stream(tcp, host, t.ca_file)?),
        };
        let now = Instant::now();
        Ok(Self {
            stream,
            inbuf: Vec::new(),
            last_sent: now,
            last_heard: now,
        })
    }

    pub fn send(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.stream
            .write_all(bytes)
            .and_then(|()| self.stream.flush())
            .map_err(|e| format!("cannot send to the broker: {e}"))?;
        self.last_sent = Instant::now();
        Ok(())
    }

    /// Waits up to [`READ_SLICE`] for the broker; returns the whole packets that
    /// came.
    pub fn poll(&mut self) -> Result<Vec<Packet>, String> {
        let mut chunk = [0u8; 4096];
        match self.stream.read(&mut chunk) {
            Ok(0) => return Err("the broker closed the connection".into()),
            Ok(n) => {
                self.inbuf.extend_from_slice(&chunk[..n]);
                self.last_heard = Instant::now();
            }
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted) => {}
            Err(e) => return Err(format!("the connection to the broker broke: {e}")),
        }
        let mut out = Vec::new();
        while let Some(p) = packet::read(&mut self.inbuf)? {
            out.push(p);
        }
        Ok(out)
    }
}

/// The certificates a broker may show: the web's root certificates (a broker
/// with a public certificate) and those in `ca_file` (one with its own
/// certificate authority, as Mosquitto set up by hand often has).
fn roots(ca_file: Option<&Path>) -> Result<RootCertStore, String> {
    let mut roots = RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    if let Some(path) = ca_file {
        let pem = std::fs::read(path)
            .map_err(|e| format!("cannot read the certificate authority file {}: {e}", path.display()))?;
        let mut added = 0;
        for cert in CertificateDer::pem_slice_iter(&pem) {
            let cert = cert.map_err(|e| format!("{}: not a PEM certificate ({e})", path.display()))?;
            roots
                .add(cert)
                .map_err(|e| format!("{}: {e}", path.display()))?;
            added += 1;
        }
        if added == 0 {
            return Err(format!("{} holds no certificate", path.display()));
        }
    }
    Ok(roots)
}

/// TLS over `tcp`, the handshake done (so a certificate that can't be trusted is
/// said at once).
fn tls_stream(
    mut tcp: TcpStream,
    host: &str,
    ca_file: Option<&Path>,
) -> Result<StreamOwned<ClientConnection, TcpStream>, String> {
    let config = ClientConfig::builder_with_provider(Arc::new(crate::update::crypto_provider()))
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .with_root_certificates(roots(ca_file)?)
        .with_no_client_auth();
    let name = ServerName::try_from(host.to_string())
        .map_err(|_| format!("{host:?} is not a name TLS can check"))?;
    let mut conn = ClientConnection::new(Arc::new(config), name).map_err(|e| e.to_string())?;
    let deadline = Instant::now() + CONNECT_TIMEOUT;
    while conn.is_handshaking() {
        match conn.complete_io(&mut tcp) {
            Ok(_) => {}
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) && Instant::now() < deadline => {}
            Err(e) => {
                let hint = if e.to_string().contains("certificate") {
                    " (a broker with its own certificate authority needs its CA file)"
                } else {
                    ""
                };
                return Err(format!("TLS with the broker failed: {e}{hint}"));
            }
        }
    }
    Ok(StreamOwned::new(conn, tcp))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ca_file_must_hold_certificates() {
        let dir = std::env::temp_dir().join(format!("candela-mqtt-ca-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let empty = dir.join("empty.pem");
        std::fs::write(&empty, "nothing here\n").unwrap();
        assert!(roots(Some(&empty)).unwrap_err().contains("holds no certificate"));
        assert!(roots(Some(&dir.join("missing.pem"))).unwrap_err().contains("cannot read"));
        // The web's roots alone.
        assert!(!roots(None).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn nobody_listening_is_said_quickly() {
        // A port nothing listens on (bound, then closed).
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let started = Instant::now();
        let err = Conn::open("127.0.0.1", port, None).err().unwrap();
        assert!(err.contains(r#"cannot reach "127.0.0.1""#), "{err}");
        assert!(started.elapsed() < CONNECT_TIMEOUT);
    }
}
