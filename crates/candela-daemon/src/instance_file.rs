//! The instance file, `instance.json` in the account's local app-data Candela
//! folder (`%LOCALAPPDATA%\candela` on Windows): where this account's Candela
//! service listens (127.0.0.1:7733 unless another program, such as another Windows
//! account's Candela, has that port: then the next free one), its process, an id
//! chosen at random when it started, and a secret chosen at random too.
//!
//! The id alone proves nothing: `GET /api/status` gives it to anyone who asks. The
//! secret never leaves the file, which only the account can read (mode 0600 on
//! Unix, an access list of the account alone on Windows). So a client that read the
//! file sends a fresh random `nonce` with `GET /api/status?nonce=…`, and the
//! service answers with `proof`: HMAC-SHA256 with the secret as the key (its text)
//! of `candela-status:` and the nonce, as hex. Only the service that wrote the file
//! can give it, not another account's that took the port since, nor some other
//! program. A file without a secret was written by a version older than the
//! secret; only the account can write the file, so its id is trusted as before.
//!
//! The service writes it (`instance.rs`); the tray app reads it. Both include this
//! file (it uses the standard library, serde_json and sha2 only).

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

/// The file's name in the Candela folder.
pub const FILE: &str = "instance.json";

/// What the proof's message starts with, so it can't stand for anything else the
/// secret may one day sign.
const PROOF_CONTEXT: &str = "candela-status:";

/// The file for the account whose local app data is `local_data`.
pub fn path(local_data: &Path) -> PathBuf {
    local_data.join("candela").join(FILE)
}

/// What the file says about the running service.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Instance {
    /// Chosen at random when the service started.
    pub id: String,
    pub pid: u32,
    /// Where it listens (an address to connect to: never a wildcard).
    pub addr: SocketAddr,
    /// Chosen at random when the service started; `None` in the file of a version
    /// older than it.
    pub secret: Option<String>,
}

impl Instance {
    /// The file's text.
    pub fn to_json(&self) -> String {
        let mut doc = json!({
            "id": self.id,
            "pid": self.pid,
            "addr": self.addr.to_string(),
            "port": self.addr.port(),
        });
        if let Some(secret) = &self.secret {
            doc["secret"] = json!(secret);
        }
        serde_json::to_string_pretty(&doc).unwrap_or_default()
    }

    /// Reads the file's text; `None` unless it names an id, a process and an address
    /// (and, if it has a secret, one that is text).
    pub fn parse(text: &str) -> Option<Self> {
        let v: Value = serde_json::from_str(text).ok()?;
        let id = v.get("id")?.as_str()?.trim();
        if id.is_empty() {
            return None;
        }
        let addr: SocketAddr = v.get("addr")?.as_str()?.parse().ok()?;
        if addr.ip().is_unspecified() || addr.port() == 0 {
            return None;
        }
        let secret = match v.get("secret") {
            None => None,
            Some(s) => Some(s.as_str().map(str::trim).filter(|s| !s.is_empty())?.to_string()),
        };
        Some(Self {
            id: id.to_string(),
            pid: u32::try_from(v.get("pid")?.as_u64()?).ok()?,
            addr,
            secret,
        })
    }

    /// Whether a `GET /api/status?nonce=<nonce>` answer comes from this instance: it
    /// has the id, and the proof of the secret for that nonce (when the file has a
    /// secret; see the module notes).
    pub fn answered_by(&self, status: &Value, nonce: &str) -> bool {
        if status.get("instance").and_then(Value::as_str) != Some(self.id.as_str()) {
            return false;
        }
        match &self.secret {
            Some(secret) => status
                .get("proof")
                .and_then(Value::as_str)
                .is_some_and(|p| same(p, &proof(secret, nonce))),
            None => true,
        }
    }
}

/// A fresh nonce for `GET /api/status?nonce=…`: 128 random bits as hex. Every
/// `RandomState` has hash keys of its own, seeded from the system's random
/// source, so its hashes can't be guessed.
pub fn nonce() -> String {
    use std::hash::{BuildHasher, Hasher, RandomState};
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    (0..2u8)
        .map(|half| {
            let mut h = RandomState::new().build_hasher();
            h.write_u8(half);
            h.write_u128(nanos);
            format!("{:016x}", h.finish())
        })
        .collect()
}

/// Whether `nonce` is one the service answers: 16 to 128 hex digits.
pub fn valid_nonce(nonce: &str) -> bool {
    (16..=128).contains(&nonce.len()) && nonce.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The proof of `secret` for `nonce` (see the module notes), as 64 hex digits.
pub fn proof(secret: &str, nonce: &str) -> String {
    hex(&hmac_sha256(secret.as_bytes(), format!("{PROOF_CONTEXT}{nonce}").as_bytes()))
}

/// Bytes as lowercase hex.
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// HMAC-SHA256 (RFC 2104) of `message` with `key` (the proof's, and the local
/// session's in `local_token.rs`).
pub fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    const BLOCK: usize = 64;
    let mut block = [0u8; BLOCK];
    if key.len() > BLOCK {
        block[..32].copy_from_slice(Sha256::digest(key).as_slice());
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let pad = |with: u8| block.map(|b| b ^ with);
    let inner = Sha256::new().chain_update(pad(0x36)).chain_update(message).finalize();
    let outer = Sha256::new().chain_update(pad(0x5c)).chain_update(inner.as_slice()).finalize();
    let mut mac = [0u8; 32];
    mac.copy_from_slice(outer.as_slice());
    mac
}

/// Whether two proofs are the same, in a time that doesn't depend on where they
/// differ.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

/// The file in `local_data`, when it can be read.
pub fn read(local_data: &Path) -> Option<Instance> {
    Instance::parse(&std::fs::read_to_string(path(local_data)).ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &str = "0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c4b5a69788796a5b4c3d2e1f0";

    fn sample() -> Instance {
        Instance {
            id: "4f1c2a9b8e7d6c5b4f1c2a9b8e7d6c5b".into(),
            pid: 4242,
            addr: SocketAddr::from(([127, 0, 0, 1], 7734)),
            secret: Some(SECRET.into()),
        }
    }

    #[test]
    fn the_file_reads_back_as_written() {
        let text = sample().to_json();
        assert_eq!(Instance::parse(&text), Some(sample()));
        let v: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(v["port"], 7734);
        assert_eq!(v["addr"], "127.0.0.1:7734");
        assert_eq!(v["secret"], SECRET);
        // The file of a version older than the secret.
        let old = Instance { secret: None, ..sample() };
        assert!(!old.to_json().contains("secret"));
        assert_eq!(Instance::parse(&old.to_json()), Some(old));
    }

    #[test]
    fn a_damaged_or_odd_file_is_no_instance() {
        for text in [
            "",
            "{}",
            "not json",
            r#"{"id": "", "pid": 1, "addr": "127.0.0.1:7733"}"#,
            r#"{"id": "x", "pid": -1, "addr": "127.0.0.1:7733"}"#,
            r#"{"id": "x", "pid": 1, "addr": "nowhere"}"#,
            r#"{"id": "x", "pid": 1, "addr": "0.0.0.0:7733"}"#,
            r#"{"id": "x", "pid": 1, "addr": "127.0.0.1:0"}"#,
            r#"{"id": "x", "pid": 1}"#,
            r#"{"id": "x", "pid": 1, "addr": "127.0.0.1:7733", "secret": 5}"#,
            r#"{"id": "x", "pid": 1, "addr": "127.0.0.1:7733", "secret": " "}"#,
        ] {
            assert_eq!(Instance::parse(text), None, "{text}");
        }
    }

    #[test]
    fn only_the_instance_itself_is_trusted() {
        let me = sample();
        let nonce = nonce();
        let answer = |id: &str, proof: Option<String>| json!({ "uptime_s": 3, "instance": id, "proof": proof });
        assert!(me.answered_by(&answer(&me.id, Some(super::proof(SECRET, &nonce))), &nonce));
        // The id alone proves nothing: anyone can read it from the service.
        assert!(!me.answered_by(&answer(&me.id, None), &nonce));
        assert!(!me.answered_by(&json!({ "uptime_s": 3, "instance": me.id }), &nonce));
        // A proof for another nonce (one seen before), or of another secret.
        assert!(!me.answered_by(&answer(&me.id, Some(super::proof(SECRET, "00112233445566778899"))), &nonce));
        assert!(!me.answered_by(&answer(&me.id, Some(super::proof("another", &nonce))), &nonce));
        assert!(!me.answered_by(&answer(&me.id, Some(super::proof(SECRET, &nonce).to_uppercase())), &nonce));
        // Another account's service on the port, an older one without ids, or
        // another program.
        assert!(!me.answered_by(&answer("0123", Some(super::proof(SECRET, &nonce))), &nonce));
        assert!(!me.answered_by(&json!({ "uptime_s": 3 }), &nonce));
        assert!(!me.answered_by(&Value::Null, &nonce));
        // The file of a version older than the secret: its id, as before.
        let old = Instance { secret: None, ..sample() };
        assert!(old.answered_by(&json!({ "uptime_s": 3, "instance": old.id }), &nonce));
        assert!(!old.answered_by(&json!({ "uptime_s": 3, "instance": "0123" }), &nonce));
    }

    /// HMAC-SHA256 as RFC 4231 has it (test cases 1, 2 and 6: a short key, a short
    /// key and message, a key longer than a block), and the proof built on it.
    #[test]
    fn the_proof_is_hmac_sha256() {
        let mac = |key: &[u8], message: &[u8]| hex(&hmac_sha256(key, message));
        assert_eq!(
            mac(&[0x0b; 20], b"Hi There"),
            "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
        );
        assert_eq!(
            mac(b"Jefe", b"what do ya want for nothing?"),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
        assert_eq!(
            mac(&[0xaa; 131], b"Test Using Larger Than Block-Size Key - Hash Key First"),
            "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54"
        );
        assert_eq!(proof(SECRET, "0011"), mac(SECRET.as_bytes(), b"candela-status:0011"));
        assert_eq!(proof(SECRET, "0011").len(), 64);
        assert_ne!(proof(SECRET, "0011"), proof(SECRET, "0012"));
        assert!(same("abc", "abc") && !same("abc", "abd") && !same("abc", "abcd"));
    }

    #[test]
    fn nonces_are_fresh_hex() {
        let (a, b) = (nonce(), nonce());
        assert_ne!(a, b);
        assert_eq!(a.len(), 32);
        assert!(valid_nonce(&a));
        assert!(valid_nonce(&"aB0".repeat(6)) && valid_nonce(&"f".repeat(128)));
        for bad in ["", "0123", &"f".repeat(15), &"f".repeat(129), "0123456789abcdefg", "0123456789abcdef 0"] {
            assert!(!valid_nonce(bad), "{bad}");
        }
    }

    #[test]
    fn the_file_is_in_the_candela_folder() {
        let dir = std::env::temp_dir().join(format!("candela-instance-{}", std::process::id()));
        assert_eq!(path(&dir), dir.join("candela").join("instance.json"));
        assert_eq!(read(&dir), None);
        std::fs::create_dir_all(dir.join("candela")).unwrap();
        std::fs::write(path(&dir), sample().to_json()).unwrap();
        assert_eq!(read(&dir), Some(sample()));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
