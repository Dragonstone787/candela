//! Signed releases: a release's `SHA256SUMS` comes with `SHA256SUMS.minisig`, a
//! minisign signature made with the project's release key, which only the release
//! workflow holds. Its public half is built into the program
//! (`crates/candela-daemon/release-signing.pub`), so whoever can change a release's
//! files on GitHub still can't make the updater install them: the checksums the
//! package is checked against are only trusted when the signature is the key's.
//!
//! The signature's trusted comment (signed too) must name the release's tag, so an
//! old release's signed checksums can't be passed off as a newer release's, which
//! would install an old version in its place. The release workflow signs with
//! `minisign -S -m SHA256SUMS -t "Candela v<version> SHA256SUMS"`.
//!
//! A second key pair, the spare one, counts as well. Its secret half is kept offline
//! in another place and signs nothing as long as the first is there. Should that get
//! lost or stolen, the next release is signed with the spare one and brings a new pair
//! in its place: without it, every installation would refuse all further updates.
//!
//! A build without the key (an empty file: forks, local builds) checks the
//! checksums only, as before signatures existed, and says so in the update status.

use minisign_verify::{PublicKey, Signature};

/// The release key: the public key file `minisign -G` writes (its comment line,
/// then the key), or the key line alone. Empty: this build has none.
const RELEASE_KEY: &str = include_str!("../../release-signing.pub");
/// The release key and the spare one after it.
const BOTH_KEYS: &str = concat!(include_str!("../../release-signing.pub"), "\n", include_str!("../../release-signing-spare.pub"));

/// The signature file's name, next to `SHA256SUMS`.
pub const SIGNATURE: &str = "SHA256SUMS.minisig";
/// Largest signature file accepted.
pub const MAX_SIGNATURE: u64 = 4096;

/// This build's release keys, if it has any: the one releases are signed with and the
/// spare one. Without the first, the spare one doesn't count either.
pub fn release_key() -> Option<&'static str> {
    (!RELEASE_KEY.trim().is_empty()).then_some(BOTH_KEYS.trim())
}

/// What the update status says about signatures in a build without the key.
pub const UNSIGNED_NOTE: &str = "Updates are not signed: this build of Candela has no release key, so a \
     download is only checked against the SHA-256 checksum published with it.";

/// Reads public keys: minisign's files one after the other, or their key lines alone.
fn public_keys(text: &str) -> Result<Vec<PublicKey>, String> {
    let keys = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("untrusted comment:"))
        .map(PublicKey::from_base64)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("the release key built into Candela is not valid ({e})"))?;
    if keys.is_empty() { Err("the release key is empty".into()) } else { Ok(keys) }
}

/// Checks that `signature` (a `.minisig` file) is a signature of `data` by one of `keys`
/// and that its trusted comment names release `tag`.
pub fn verify(keys: &str, data: &[u8], signature: &str, tag: &str) -> Result<(), String> {
    let keys = public_keys(keys)?;
    let sig = Signature::decode(signature.trim_start_matches('\u{feff}')).map_err(|e| {
        format!("{SIGNATURE} of {tag} is not a minisign signature ({e}), so it is not installed")
    })?;
    // Both of minisign's forms are Ed25519 signatures by the key: of the file's
    // BLAKE2b hash (today's default) or of the file itself (older signers), which
    // for a small checksum list is just as strong. Taking both means a release
    // signed with an older tool doesn't stop every installation's updates.
    if !keys.iter().any(|key| key.verify(data, &sig, true).is_ok()) {
        return Err(format!("{SIGNATURE} of {tag} is not signed with Candela's release key, so it is not installed"));
    }
    if !names_tag(sig.trusted_comment(), tag) {
        return Err(format!(
            "the signature of {tag}'s checksums was made for another release (\"{}\"), so it is not installed",
            sig.trusted_comment()
        ));
    }
    Ok(())
}

/// Whether `comment` names `tag` as a word of its own (`Candela v0.2.0 SHA256SUMS`
/// names `v0.2.0`, but not `v0.2.0-beta.1` or `v0.2`).
fn names_tag(comment: &str, tag: &str) -> bool {
    let word = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+' | '_');
    comment.split(|c: char| !word(c)).any(|w| w == tag)
}

#[cfg(test)]
pub mod test_key {
    //! A minisign key made for one test run, to sign test releases with.

    use base64::Engine;
    use base64::engine::general_purpose::STANDARD;
    use blake2::{Blake2b512, Digest};
    use ring::rand::SystemRandom;
    use ring::signature::{Ed25519KeyPair, KeyPair};

    pub struct TestKey {
        pair: Ed25519KeyPair,
        id: [u8; 8],
    }

    impl TestKey {
        pub fn new() -> Self {
            let rng = SystemRandom::new();
            let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).unwrap();
            let pair = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
            let mut id = [0u8; 8];
            ring::rand::SecureRandom::fill(&rng, &mut id).unwrap();
            Self { pair, id }
        }

        /// The public key file, as `minisign -G` writes it.
        pub fn public(&self) -> String {
            let mut bin = b"Ed".to_vec();
            bin.extend_from_slice(&self.id);
            bin.extend_from_slice(self.pair.public_key().as_ref());
            format!(
                "untrusted comment: minisign public key {:016X}\n{}\n",
                u64::from_le_bytes(self.id),
                STANDARD.encode(bin)
            )
        }

        /// A signature file of `data` with trusted comment `comment`, as `minisign
        /// -S` writes it (the hashed form).
        pub fn sign(&self, data: &[u8], comment: &str) -> String {
            let hash = Blake2b512::digest(data);
            let sig = self.pair.sign(&hash);
            let mut bin = b"ED".to_vec();
            bin.extend_from_slice(&self.id);
            bin.extend_from_slice(sig.as_ref());
            let mut global = sig.as_ref().to_vec();
            global.extend_from_slice(comment.as_bytes());
            format!(
                "untrusted comment: signature from minisign secret key\n{}\ntrusted comment: {comment}\n{}\n",
                STANDARD.encode(bin),
                STANDARD.encode(self.pair.sign(&global))
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::test_key::TestKey;
    use super::*;

    const SUMS: &[u8] = b"0123  candela-windows-x64.zip\n";

    /// A key this build can't read would make it refuse every update.
    #[test]
    fn the_release_key_built_in_can_be_used() {
        if let Some(keys) = release_key() {
            assert_eq!(public_keys(keys).unwrap().len(), 2, "the release key and the spare one");
            let (first, spare) = (RELEASE_KEY.trim(), include_str!("../../release-signing-spare.pub").trim());
            assert_ne!(first.lines().last(), spare.lines().last(), "the spare key is another one");
        }
    }

    #[test]
    fn the_spare_key_signs_as_well_as_the_first_and_no_third_one() {
        let (first, spare, third) = (TestKey::new(), TestKey::new(), TestKey::new());
        let keys = format!("{}\n{}", first.public(), spare.public());
        for key in [&first, &spare] {
            let sig = key.sign(SUMS, "Candela v0.2.0 SHA256SUMS");
            verify(&keys, SUMS, &sig, "v0.2.0").unwrap();
            assert!(verify(&keys, b"0123  other.zip\n", &sig, "v0.2.0").is_err(), "changed checksums");
            assert!(verify(&keys, SUMS, &sig, "v0.3.0").unwrap_err().contains("another release"));
        }
        let err = verify(&keys, SUMS, &third.sign(SUMS, "Candela v0.2.0 SHA256SUMS"), "v0.2.0").unwrap_err();
        assert!(err.contains("not signed with Candela's release key"), "{err}");
    }

    #[test]
    fn a_release_signed_with_the_key_passes() {
        let key = TestKey::new();
        let sig = key.sign(SUMS, "Candela v0.2.0 SHA256SUMS");
        verify(&key.public(), SUMS, &sig, "v0.2.0").unwrap();
        // The key line alone works too, and so does a file saved with a BOM.
        let line = key.public().lines().nth(1).unwrap().to_string();
        verify(&line, SUMS, &format!("\u{feff}{sig}"), "v0.2.0").unwrap();
    }

    #[test]
    fn anything_else_is_refused() {
        let key = TestKey::new();
        let sig = key.sign(SUMS, "Candela v0.2.0 SHA256SUMS");
        let err = verify(&key.public(), b"0123  other.zip\n", &sig, "v0.2.0").unwrap_err();
        assert!(
            err.contains("not signed with Candela's release key"),
            "changed checksums: {err}"
        );
        let other = TestKey::new();
        let err = verify(&other.public(), SUMS, &sig, "v0.2.0").unwrap_err();
        assert!(
            err.contains("not signed with Candela's release key"),
            "another key: {err}"
        );
        let err = verify(&key.public(), SUMS, "not a signature", "v0.2.0").unwrap_err();
        assert!(err.contains("not a minisign signature"), "{err}");
        // An older release's signed checksums under a newer tag.
        let err = verify(&key.public(), SUMS, &sig, "v0.3.0").unwrap_err();
        assert!(err.contains("another release"), "{err}");
        assert!(verify("", SUMS, &sig, "v0.2.0").is_err(), "no key");
    }

    #[test]
    fn the_trusted_comment_must_name_the_tag_exactly() {
        assert!(names_tag("Candela v0.2.0 SHA256SUMS", "v0.2.0"));
        assert!(names_tag(
            "timestamp:1765216800\tfile:SHA256SUMS\ttag:v0.2.0-beta.1",
            "v0.2.0-beta.1"
        ));
        assert!(!names_tag("Candela v0.2.0-beta.1 SHA256SUMS", "v0.2.0"));
        assert!(!names_tag("Candela v0.2.0 SHA256SUMS", "v0.2"));
        assert!(!names_tag("Candela v0.2.01", "v0.2.0"));
    }

    #[test]
    fn this_build_says_whether_it_has_a_key() {
        // The repository's file is empty until a key is made (scripts/make-signing-key.sh).
        if let Some(key) = release_key() {
            public_keys(key).expect("release-signing.pub holds a valid minisign public key");
        }
    }
}
