//! A pack's signature: whether the pack is as it was exported, and whether the one who
//! made it also made packs added earlier.
//!
//! Each PC has a key of its own (Ed25519, `pack_key` in the configuration, made with the
//! first pack). `signature.json` in the pack has the public key and the signature of a
//! list of every other file's SHA-256, length and name, so a file changed, added, left
//! out or renamed shows. Nobody vouches for a key: whoever changes a pack can leave the
//! signature out, or sign it as their own. The first shows as a pack without a
//! signature. For the second Candela remembers the makers of the packs added
//! (`pack_makers`), and says when a name comes with another key.

use crate::lcd::pictures::valid_id;
use crate::state::{AppState, lock};
use crate::themes::package::Package;
use ring::signature::{ED25519, Ed25519KeyPair, KeyPair, UnparsedPublicKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// The signature's file in the pack.
pub const FILE: &str = "signature.json";
const MAX_FILE: u64 = 4 << 10;
/// Most makers remembered.
const MAX_MAKERS: usize = 64;

/// Who made a pack that was added (`pack_makers`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Maker {
    /// The public key, in hexadecimal digits.
    pub key: String,
    /// The name in their pack; empty when they gave none.
    #[serde(default)]
    pub author: String,
}

/// `signature.json`.
#[derive(Serialize, Deserialize)]
struct File {
    /// The public key, in hexadecimal digits.
    by: String,
    signature: String,
}

/// What a pack's signature says.
#[derive(Clone, Debug, PartialEq)]
pub enum Signed {
    /// It has none.
    No,
    /// The pack isn't what was signed.
    Changed,
    /// As the holder of this key exported it.
    By(String),
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    let plain = s.len().is_multiple_of(2) && s.bytes().all(|b| b.is_ascii_hexdigit());
    plain.then(|| (0..s.len()).step_by(2).filter_map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect())
}

/// Whether a pack Candela made can have a file of this name.
fn belongs(name: &str) -> bool {
    let picture = |n: &str| n.split_once('.').is_some_and(|(id, kind)| valid_id(id) && matches!(kind, "png" | "jpg" | "gif"));
    name == "pack.json" || name.strip_prefix("pictures/").is_some_and(picture)
}

/// What is signed: the pack's format, then the files in the order of their names, which
/// [`belongs`] keeps to one line each.
fn listing(mut files: Vec<(&str, &[u8])>, format: u64) -> String {
    files.sort_unstable();
    let mut out = format!("candela-pack {format}\n");
    for (name, bytes) in files {
        out += &format!("{} {} {name}\n", hex(&Sha256::digest(bytes)), bytes.len());
    }
    out
}

fn pair(secret: &str) -> Option<Ed25519KeyPair> {
    Ed25519KeyPair::from_seed_unchecked(&unhex(secret)?).ok()
}

/// This PC's key pair, made when there is none yet.
fn own(state: &AppState) -> Result<Ed25519KeyPair, String> {
    let kept = lock(&state.config).pack_key.clone();
    if let Some(pair) = kept.as_deref().and_then(pair) {
        return Ok(pair);
    }
    let mut seed = [0u8; 32];
    getrandom::fill(&mut seed).map_err(|e| format!("no random numbers for a key: {e}"))?;
    let pair = Ed25519KeyPair::from_seed_unchecked(&seed).map_err(|e| e.to_string())?;
    lock(&state.config).pack_key = Some(hex(&seed));
    state.save_config();
    Ok(pair)
}

/// `signature.json` for a pack of these files in that format, and the key's [`code`].
pub fn sign(state: &AppState, files: &[(&str, &[u8])], format: u64) -> Result<(Vec<u8>, String), String> {
    let pair = own(state)?;
    let by = hex(pair.public_key().as_ref());
    let code = code(&by);
    let file = File { by, signature: hex(pair.sign(listing(files.to_vec(), format).as_bytes()).as_ref()) };
    Ok((serde_json::to_vec_pretty(&file).map_err(|e| e.to_string())?, code))
}

/// Checks the signature of a pack in that format (as its `pack.json` says), reading every
/// file in it, each at most `limit` bytes.
pub fn check(package: &mut Package, limit: u64, format: u64) -> Result<Signed, String> {
    if !package.has(FILE) {
        return Ok(Signed::No);
    }
    let text = package.read_text(FILE, MAX_FILE, FILE)?;
    let Ok(file) = serde_json::from_str::<File>(&text) else {
        return Ok(Signed::Changed);
    };
    let names: Vec<String> = package.paths().filter(|p| *p != FILE).map(String::from).collect();
    // Candela signs no other files. A name with a line break in it could pass for two of
    // the listing's lines.
    if !names.iter().all(|n| belongs(n)) {
        return Ok(Signed::Changed);
    }
    let mut files = Vec::new();
    for name in &names {
        files.push((name.as_str(), package.read(name, limit, name)?));
    }
    let list = listing(files.iter().map(|(n, b)| (*n, b.as_slice())).collect(), format);
    let good = unhex(&file.by).zip(unhex(&file.signature)).is_some_and(|(key, signature)| {
        UnparsedPublicKey::new(&ED25519, key).verify(list.as_bytes(), &signature).is_ok()
    });
    Ok(if good { Signed::By(file.by.to_ascii_lowercase()) } else { Signed::Changed })
}

/// A key in short, for two people to compare: `7F3A-91C2-04BE-11D0`.
pub fn code(key: &str) -> String {
    let digits = hex(&Sha256::digest(key.as_bytes())[..8]).to_ascii_uppercase();
    let parts: Vec<&str> = (0..4).map(|i| &digits[i * 4..i * 4 + 4]).collect();
    parts.join("-")
}

/// Who the maker of a pack by `author` is to this PC.
#[derive(Clone, Debug, PartialEq)]
pub enum Known {
    /// This PC.
    Own,
    /// Packs of theirs were added before, under this name (which may be none).
    Before(String),
    /// Packs of theirs were added before, but under this name and not the pack's.
    Renamed(String),
    /// Packs by somebody of the same name were added before, and theirs had another key.
    OtherKey,
    New,
}

pub fn known(state: &AppState, key: &str, author: &str) -> Known {
    let cfg = lock(&state.config);
    let own = cfg.pack_key.as_deref().and_then(pair).is_some_and(|p| hex(p.public_key().as_ref()) == key);
    if own {
        return Known::Own;
    }
    // Whether packs by that name were added that somebody else signed.
    let named = || !author.is_empty() && cfg.pack_makers.iter().any(|m| m.key != key && m.author.to_lowercase() == author.to_lowercase());
    if let Some(m) = cfg.pack_makers.iter().find(|m| m.key == key) {
        // Their key under somebody else's name: the key alone would vouch for a name it
        // never had. A pack without a name claims nothing.
        return if author.is_empty() || m.author.to_lowercase() == author.to_lowercase() {
            Known::Before(m.author.clone())
        } else if m.author.is_empty() {
            if named() { Known::OtherKey } else { Known::Before(String::new()) }
        } else {
            Known::Renamed(m.author.clone())
        };
    }
    if named() { Known::OtherKey } else { Known::New }
}

/// Remembers who made a pack that was added; the oldest go when there are too many.
pub fn remember(state: &AppState, key: &str, author: &str) {
    if known(state, key, author) == Known::Own {
        return;
    }
    {
        let mut cfg = lock(&state.config);
        if cfg.pack_makers.iter().any(|m| m.key == key) {
            return;
        }
        cfg.pack_makers.push(Maker { key: key.to_string(), author: author.to_string() });
        let over = cfg.pack_makers.len().saturating_sub(MAX_MAKERS);
        cfg.pack_makers.drain(..over);
    }
    state.save_config();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_listing_names_every_file_whatever_their_order() {
        let a = listing(vec![("pictures/b.png", b"2"), ("pack.json", b"1")], 1);
        assert_eq!(a, listing(vec![("pack.json", b"1"), ("pictures/b.png", b"2")], 1));
        assert!(a.starts_with("candela-pack 1\n6b86b273ff34fce19d6b804eff5a3f5747ada4eaa22f1d49c01e52ddb7875b4b 1 pack.json\n"), "{a}");
        assert_ne!(a, listing(vec![("pack.json", b"1")], 1));
        // A pack can't pass for one of another format.
        assert!(listing(vec![("pack.json", b"1")], 2).starts_with("candela-pack 2\n"));
    }

    #[test]
    fn a_code_is_short_and_a_keys_own() {
        let c = code("00ff");
        assert!(c.len() == 19 && c.split('-').all(|p| p.len() == 4) && c != code("00fe"), "{c}");
        assert_eq!((unhex("0aFF"), unhex("0a1"), unhex("é1")), (Some(vec![10, 255]), None, None));
    }
}
