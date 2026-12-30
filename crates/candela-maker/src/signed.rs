//! Signed files: a package, and the public list of manufacturers.
//!
//! Text lines, then the contents:
//!
//! ```text
//! CANDELA-SIGNED-1
//! <the public key, as minisign writes it: RW…>
//! <the four lines of a minisign signature of the contents>
//! <the contents>
//! ```
//!
//! The signature is an ordinary minisign one (Ed25519 over the BLAKE2b hash), so a
//! manufacturer may sign with minisign itself or with a key in a hardware module. Its
//! trusted comment, signed too, says what the file is ([`Signed::comment`]).
//!
//! The key in the file says only which key signed it, not that it is the right one:
//! whoever reads a file has to compare [`Signed::key`] with the key it expects.

use minisign_verify::{PublicKey, Signature};

const MAGIC: &str = "CANDELA-SIGNED-1";
/// The longest line before the contents.
const MAX_LINE: usize = 1024;

/// A signed file whose signature fits the key in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Signed<'a> {
    /// The key's line: 56 characters beginning with `RW`.
    pub key: &'a str,
    /// The signature's trusted comment.
    pub comment: &'a str,
    pub contents: &'a [u8],
}

/// Takes the next line off `rest`.
fn line<'a>(rest: &mut &'a [u8]) -> Result<&'a str, String> {
    let end = rest.iter().take(MAX_LINE).position(|&b| b == b'\n').ok_or("not a signed file of Candela's")?;
    let line = std::str::from_utf8(&rest[..end]).map_err(|_| "not a signed file of Candela's")?;
    *rest = &rest[end + 1..];
    Ok(line.trim_end_matches('\r'))
}

/// Checks a key's line: an Ed25519 key in minisign's form.
pub fn check_key(key: &str) -> Result<(), String> {
    read_key(key).map(|_| ())
}

fn read_key(key: &str) -> Result<PublicKey, String> {
    // Written in one way only: the service compares keys as text.
    if !key.bytes().all(|b| b.is_ascii_alphanumeric() || b"+/=".contains(&b)) {
        return Err("the key isn't a minisign public key".into());
    }
    PublicKey::from_base64(key).map_err(|e| format!("the key isn't a minisign public key ({e})"))
}

/// Reads a signed file. Nothing of the contents is looked at before their signature
/// fits.
pub fn read(file: &[u8]) -> Result<Signed<'_>, String> {
    let mut rest = file;
    if line(&mut rest)? != MAGIC {
        return Err("not a signed file of Candela's".into());
    }
    let key = line(&mut rest)?;
    let lines = [line(&mut rest)?, line(&mut rest)?, line(&mut rest)?, line(&mut rest)?];
    let public = read_key(key)?;
    let signature =
        Signature::decode(&lines.join("\n")).map_err(|e| format!("its signature can't be read ({e})"))?;
    public.verify(rest, &signature, false).map_err(|e| format!("its signature doesn't fit ({e})"))?;
    let comment = lines[2].strip_prefix("trusted comment: ").ok_or("its signature has no trusted comment")?;
    Ok(Signed { key, comment, contents: rest })
}

/// A signed file from its parts: a key's line, a `.minisig` file and the contents.
/// Checked as [`read`] checks it.
pub fn join(key: &str, signature: &str, contents: &[u8]) -> Result<Vec<u8>, String> {
    let lines: Vec<&str> = signature.lines().map(str::trim_end).filter(|l| !l.is_empty()).collect();
    if lines.len() != 4 {
        return Err("a minisign signature has four lines".into());
    }
    let mut file = format!("{MAGIC}\n{}\n{}\n", key.trim(), lines.join("\n")).into_bytes();
    file.extend_from_slice(contents);
    read(&file)?;
    Ok(file)
}

/// The short form of a key for people to compare: its key number, as minisign shows
/// it.
pub fn key_number(key: &str) -> String {
    use base64::Engine;
    let bytes = base64::engine::general_purpose::STANDARD.decode(key).unwrap_or_default();
    let number: String = bytes.get(2..10).unwrap_or_default().iter().rev().map(|b| format!("{b:02X}")).collect();
    // In groups of four.
    number.as_bytes().chunks(4).map(|c| String::from_utf8_lossy(c).into_owned()).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sign::SecretKey;

    #[test]
    fn a_signed_file_is_read_and_a_changed_one_isnt() {
        let key = SecretKey::new().unwrap();
        let file = key.seal(b"the contents\nwith lines", "a test 1").unwrap();
        let signed = read(&file).unwrap();
        assert_eq!((signed.key, signed.comment), (key.public().as_str(), "a test 1"));
        assert_eq!(signed.contents, b"the contents\nwith lines");
        // Every single byte changed is noticed: in the contents, the signature, the
        // comment and the key.
        for i in 0..file.len() {
            let mut bad = file.clone();
            bad[i] ^= 1;
            // (The untrusted comment is for people and isn't signed.)
            if let Ok(s) = read(&bad) {
                let line = file[..i].iter().filter(|&&b| b == b'\n').count();
                assert_eq!(line, 2, "byte {i}");
                assert_eq!((s.key, s.contents), (signed.key, signed.contents));
            }
        }
        assert!(read(&file[..file.len() - 1]).is_err());
        assert!(read(b"").is_err() && read(b"PK\x03\x04").is_err());
    }

    #[test]
    fn another_key_in_the_file_doesnt_fit_its_signature() {
        let (a, b) = (SecretKey::new().unwrap(), SecretKey::new().unwrap());
        let file = String::from_utf8(a.seal(b"x", "c").unwrap()).unwrap();
        assert!(read(file.replace(&a.public(), &b.public()).as_bytes()).is_err());
    }

    #[test]
    fn a_file_is_joined_from_minisigns_parts() {
        let key = SecretKey::new().unwrap();
        let sig = key.signature(b"zip", "candela-maker example 1.0.0");
        let file = join(&key.public(), &sig, b"zip").unwrap();
        assert_eq!(read(&file).unwrap().contents, b"zip");
        assert!(join(&key.public(), &sig, b"zap").is_err());
        assert_eq!(key_number(&key.public()).len(), 19, "four groups of four");
    }
}
