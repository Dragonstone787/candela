//! Making keys and signatures: the kit for manufacturers and the tests. The service
//! never signs anything.

use crate::signed;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use blake2::{Blake2b512, Digest};
use ring::rand::{SecureRandom, SystemRandom};
use ring::signature::{Ed25519KeyPair, KeyPair};

/// What the secret key's file begins with.
const COMMENT: &str = "Candela maker secret key: keep it to yourself, and keep a copy offline";

/// A manufacturer's secret key.
pub struct SecretKey {
    pair: Ed25519KeyPair,
    number: [u8; 8],
    pkcs8: Vec<u8>,
}

impl SecretKey {
    pub fn new() -> Result<Self, String> {
        let rng = SystemRandom::new();
        let failed = |_| "this PC gave no random numbers".to_string();
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).map_err(failed)?;
        let mut number = [0u8; 8];
        rng.fill(&mut number).map_err(failed)?;
        Self::from_parts(number, pkcs8.as_ref().to_vec())
    }

    fn from_parts(number: [u8; 8], pkcs8: Vec<u8>) -> Result<Self, String> {
        let pair = Ed25519KeyPair::from_pkcs8(&pkcs8).map_err(|_| "not a secret key of candela-maker's")?;
        Ok(Self { pair, number, pkcs8 })
    }

    /// The secret key's file.
    pub fn to_file(&self) -> String {
        let bytes: Vec<u8> = self.number.iter().chain(&self.pkcs8).copied().collect();
        format!("{COMMENT}\n{}\n", STANDARD.encode(bytes))
    }

    pub fn from_file(text: &str) -> Result<Self, String> {
        let bad = || "not a secret key of candela-maker's".to_string();
        let line = text.lines().map(str::trim).filter(|l| !l.is_empty()).nth(1).ok_or_else(bad)?;
        let bytes = STANDARD.decode(line).map_err(|_| bad())?;
        let (number, pkcs8) = bytes.split_first_chunk::<8>().ok_or_else(bad)?;
        Self::from_parts(*number, pkcs8.to_vec())
    }

    /// The public key's line.
    pub fn public(&self) -> String {
        let mut bytes = b"Ed".to_vec();
        bytes.extend_from_slice(&self.number);
        bytes.extend_from_slice(self.pair.public_key().as_ref());
        STANDARD.encode(bytes)
    }

    /// A `.minisig` file of `data` with the trusted comment `comment`.
    pub fn signature(&self, data: &[u8], comment: &str) -> String {
        let signature = self.pair.sign(&Blake2b512::digest(data));
        let mut bytes = b"ED".to_vec();
        bytes.extend_from_slice(&self.number);
        bytes.extend_from_slice(signature.as_ref());
        let global: Vec<u8> = signature.as_ref().iter().chain(comment.as_bytes()).copied().collect();
        format!(
            "untrusted comment: signature from candela-maker\n{}\ntrusted comment: {comment}\n{}\n",
            STANDARD.encode(bytes),
            STANDARD.encode(self.pair.sign(&global))
        )
    }

    /// `contents` as a signed file ([`signed`]).
    pub fn seal(&self, contents: &[u8], comment: &str) -> Result<Vec<u8>, String> {
        signed::join(&self.public(), &self.signature(contents, comment), contents)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_survives_its_file() {
        let key = SecretKey::new().unwrap();
        let again = SecretKey::from_file(&key.to_file()).unwrap();
        assert_eq!(key.public(), again.public());
        let file = again.seal(b"x", "c").unwrap();
        assert_eq!(signed::read(&file).unwrap().key, key.public());
        assert!(key.public().starts_with("RW"), "an Ed25519 key as minisign writes it");
        assert!(SecretKey::from_file("hello").is_err());
        assert!(SecretKey::from_file("hello\nAAAA").is_err());
    }
}
