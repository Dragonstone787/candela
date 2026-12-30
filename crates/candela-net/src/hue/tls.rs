//! HTTPS to a Hue bridge, checked the bridge's own way: a bridge's certificate
//! names no address, so the usual check against the web's roots and the host name
//! can't work. Candela accepts a certificate only
//!
//! - signed by one of Signify's Hue roots (`hue_ca.pem`, nothing else, not the
//!   system's or the web's roots), with the bridge's id as its common name; or
//! - for a bridge that isn't Philips' (diyHue and others, which sign their own),
//!   the very certificate it showed when the user paired it, by its SHA-256.
//!
//! Hyperion.ng does the same in spirit (`ProviderRestApi::handleSslError`, and
//! `LedDevicePhilipsHueBridge::configureSsl` in `LedDevicePhilipsHue.cpp`, commit
//! 6155c37e5c, MIT, see `mod.rs` for the licence): it accepts Signify's roots and
//! the system's, lets a host name mismatch pass when the common name contains the
//! bridge id, and trusts the first self-signed certificate it sees of a bridge
//! whose id doesn't start with a Philips prefix. Candela leaves out the system's
//! roots, wants the whole common name, and pins only while the user pairs.
//!
//! The connection itself is ureq's own TCP connector chained to a rustls client
//! with this verifier, through ureq's `unversioned` transport API (which may
//! change in ureq's minor versions: `Cargo.lock` holds ureq at 3.6, and a change
//! there fails the build rather than the check).
//! Verification stays on for every other host: this agent only ever talks to one
//! bridge.

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{
    CertificateError, ClientConfig, ClientConnection, DigitallySignedStruct, RootCertStore,
    SignatureScheme, StreamOwned,
};
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use ureq::unversioned::resolver::DefaultResolver;
use ureq::unversioned::transport::{
    Buffers, ConnectionDetails, Connector, Either, LazyBuffers, NextTimeout, TcpConnector,
    Transport, TransportAdapter,
};

/// Signify's roots for bridge certificates, from Hyperion.ng's
/// `resources/ssl/philips_hue_ca.pem`.
const HUE_ROOTS: &[u8] = include_bytes!("hue_ca.pem");

/// The first six hex digits of Philips Hue bridges' ids (their MAC's maker part),
/// as Hyperion.ng lists them (`DEV_DATA_MAC_PREFIXES`).
const PHILIPS_PREFIXES: [&str; 3] = ["001788", "ECB5FA", "C42996"];

/// Whether a bridge id is a Philips one: such a bridge must show Signify's
/// certificate.
pub fn is_philips(bridge_id: &str) -> bool {
    let id = bridge_id.trim().to_ascii_uppercase();
    PHILIPS_PREFIXES.iter().any(|p| id.starts_with(p))
}

/// How Candela recognises a bridge's certificate, as the settings keep it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trust {
    /// Signed by Signify, with the bridge's id as its common name.
    Signify,
    /// The certificate the bridge showed when the user paired it, its SHA-256 in
    /// hex: a bridge that isn't Philips'.
    Pinned(String),
}

/// What a connection's certificate has to be.
#[derive(Clone, Debug)]
pub(crate) enum Expect {
    /// Signed by the roots, with this bridge id as its common name.
    Signify(String),
    /// Exactly this certificate (SHA-256).
    Pinned([u8; 32]),
    /// Anything, noted in [`Seen`]: only for reading a bridge's public details
    /// while the user pairs it, before Candela knows which bridge it is. Nothing
    /// secret goes out on such a connection.
    Learn(Arc<Mutex<Option<Seen>>>),
}

impl Expect {
    pub(crate) fn from_trust(trust: &Trust, bridge_id: &str) -> Result<Self, String> {
        match trust {
            Trust::Signify => Ok(Expect::Signify(bridge_id.to_string())),
            Trust::Pinned(hex) => from_hex(hex)
                .map(Expect::Pinned)
                .ok_or_else(|| "the saved certificate isn't valid: pair the bridge again".into()),
        }
    }
}

/// The certificate a bridge showed.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Seen {
    /// Signed by the roots Candela trusts.
    pub signed: bool,
    pub common_name: Option<String>,
    pub sha256: [u8; 32],
}

impl Seen {
    /// How to recognise the bridge `bridge_id` (as its `/api/config` says) from now
    /// on, or why Candela won't.
    pub(crate) fn trust(&self, bridge_id: &str) -> Result<Trust, String> {
        let named = self
            .common_name
            .as_deref()
            .is_some_and(|cn| cn.trim().eq_ignore_ascii_case(bridge_id.trim()));
        if self.signed {
            return if named {
                Ok(Trust::Signify)
            } else {
                Err(format!(
                    "the bridge's certificate is Signify's, but not for bridge {bridge_id}: something else answers at this address"
                ))
            };
        }
        if is_philips(bridge_id) {
            return Err(
                "this Philips Hue bridge shows a certificate Signify didn't sign: update its software in the Hue app, then pair it again"
                    .into(),
            );
        }
        Ok(Trust::Pinned(to_hex(&self.sha256)))
    }
}

/// Signify's roots.
pub(crate) fn hue_roots() -> Arc<RootCertStore> {
    let mut roots = RootCertStore::empty();
    let certs = CertificateDer::pem_slice_iter(HUE_ROOTS).filter_map(Result::ok);
    let (_added, ignored) = roots.add_parsable_certificates(certs);
    debug_assert_eq!(ignored, 0);
    Arc::new(roots)
}

#[allow(deprecated)]
pub(crate) fn crypto() -> CryptoProvider {
    rustls::crypto::ring::default_provider()
}

pub(crate) fn sha256(provider: &CryptoProvider, data: &[u8]) -> Option<[u8; 32]> {
    provider
        .cipher_suites
        .iter()
        .filter_map(|s| s.tls13())
        .map(|s| s.common.hash_provider)
        .find(|h| h.algorithm() == rustls::crypto::hash::HashAlgorithm::SHA256)
        .and_then(|h| <[u8; 32]>::try_from(h.hash(data).as_ref()).ok())
}

pub(crate) fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub(crate) fn from_hex<const N: usize>(hex: &str) -> Option<[u8; N]> {
    let hex = hex.trim().as_bytes();
    // Digits only: `from_str_radix` would take a sign too.
    if hex.len() != N * 2 || !hex.iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    let mut out = [0u8; N];
    for (i, pair) in hex.chunks(2).enumerate() {
        let s = std::str::from_utf8(pair).ok()?;
        out[i] = u8::from_str_radix(s, 16).ok()?;
    }
    Some(out)
}

/// One DER element: its tag, its contents, and what follows it.
fn der(input: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (&tag, rest) = input.split_first()?;
    let (&first, rest) = rest.split_first()?;
    let (len, rest) = if first < 0x80 {
        (usize::from(first), rest)
    } else {
        let n = usize::from(first & 0x7f);
        if n == 0 || n > 4 || rest.len() < n {
            return None;
        }
        let len = rest[..n]
            .iter()
            .fold(0usize, |a, b| (a << 8) | usize::from(*b));
        (len, &rest[n..])
    };
    (rest.len() >= len).then(|| (tag, &rest[..len], &rest[len..]))
}

/// The common name in a certificate's subject (DER), when it is a string.
/// webpki doesn't look at common names, and a bridge's certificate names the
/// bridge only there.
pub(crate) fn common_name(cert: &[u8]) -> Option<String> {
    const SEQUENCE: u8 = 0x30;
    const SET: u8 = 0x31;
    const OID: u8 = 0x06;
    // 2.5.4.3, commonName.
    const CN: [u8; 3] = [0x55, 0x04, 0x03];
    let (SEQUENCE, cert, _) = der(cert)? else {
        return None;
    };
    let (SEQUENCE, mut tbs, _) = der(cert)? else {
        return None;
    };
    // The version, when there is one ([0]).
    if let (0xA0, _, rest) = der(tbs)? {
        tbs = rest;
    }
    // The serial number, the signature's algorithm, the issuer and the validity.
    for _ in 0..4 {
        tbs = der(tbs)?.2;
    }
    let (SEQUENCE, mut names, _) = der(tbs)? else {
        return None;
    };
    while !names.is_empty() {
        let (SET, mut set, rest) = der(names)? else {
            return None;
        };
        names = rest;
        while !set.is_empty() {
            let (SEQUENCE, pair, rest) = der(set)? else {
                return None;
            };
            set = rest;
            let (tag, oid, value) = der(pair)?;
            if tag == OID && oid == CN {
                let (tag, text, _) = der(value)?;
                // UTF8String, PrintableString, TeletexString, IA5String.
                return matches!(tag, 0x0C | 0x13 | 0x14 | 0x16)
                    .then(|| std::str::from_utf8(text).ok().map(str::to_string))
                    .flatten();
            }
        }
    }
    None
}

#[derive(Debug)]
struct BridgeVerifier {
    expect: Expect,
    roots: Arc<RootCertStore>,
    provider: Arc<CryptoProvider>,
}

impl BridgeVerifier {
    fn signed(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        now: UnixTime,
    ) -> Result<(), rustls::Error> {
        let parsed = rustls::server::ParsedCertificate::try_from(end_entity)?;
        rustls::client::verify_server_cert_signed_by_trust_anchor(
            &parsed,
            &self.roots,
            intermediates,
            now,
            self.provider.signature_verification_algorithms.all,
        )
    }
}

impl ServerCertVerifier for BridgeVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let digest = sha256(&self.provider, end_entity.as_ref())
            .ok_or(rustls::Error::General("no SHA-256".into()))?;
        match &self.expect {
            Expect::Signify(id) => {
                self.signed(end_entity, intermediates, now)?;
                let cn = common_name(end_entity.as_ref());
                if cn.is_some_and(|cn| cn.trim().eq_ignore_ascii_case(id.trim())) {
                    Ok(ServerCertVerified::assertion())
                } else {
                    Err(rustls::Error::InvalidCertificate(
                        CertificateError::NotValidForName,
                    ))
                }
            }
            Expect::Pinned(pin) => {
                if digest == *pin {
                    Ok(ServerCertVerified::assertion())
                } else {
                    Err(rustls::Error::InvalidCertificate(
                        CertificateError::ApplicationVerificationFailure,
                    ))
                }
            }
            Expect::Learn(seen) => {
                let signed = self.signed(end_entity, intermediates, now).is_ok();
                *seen.lock().unwrap_or_else(|e| e.into_inner()) = Some(Seen {
                    signed,
                    common_name: common_name(end_entity.as_ref()),
                    sha256: digest,
                });
                Ok(ServerCertVerified::assertion())
            }
        }
    }

    // The bridge proves it holds the certificate's key either way.
    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

/// Wraps ureq's TCP connections to the bridge in rustls with [`BridgeVerifier`].
#[derive(Debug)]
struct BridgeTls {
    config: Arc<ClientConfig>,
}

impl<In: Transport> Connector<In> for BridgeTls {
    type Out = Either<In, BridgeTransport>;

    fn connect(
        &self,
        details: &ConnectionDetails,
        chained: Option<In>,
    ) -> Result<Option<Self::Out>, ureq::Error> {
        let Some(transport) = chained else {
            return Ok(None);
        };
        if !details.needs_tls() || transport.is_tls() {
            return Ok(Some(Either::A(transport)));
        }
        let host = details
            .uri
            .host()
            .unwrap_or_default()
            .trim_start_matches('[')
            .trim_end_matches(']');
        let name = ServerName::try_from(host.to_string())
            .map_err(|_| ureq::Error::Tls("the bridge's address isn't a host name"))?;
        let mut conn = ClientConnection::new(Arc::clone(&self.config), name)?;
        let mut sock = TransportAdapter::new(transport.boxed(), details.current_time.clone());
        sock.set_timeout(details.timeout);
        conn.complete_io(&mut sock)?;
        Ok(Some(Either::B(BridgeTransport {
            buffers: LazyBuffers::new(
                details.config.input_buffer_size(),
                details.config.output_buffer_size(),
            ),
            stream: StreamOwned { conn, sock },
        })))
    }
}

struct BridgeTransport {
    buffers: LazyBuffers,
    stream: StreamOwned<ClientConnection, TransportAdapter>,
}

impl std::fmt::Debug for BridgeTransport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BridgeTransport").finish()
    }
}

impl Transport for BridgeTransport {
    fn buffers(&mut self) -> &mut dyn Buffers {
        &mut self.buffers
    }

    fn transmit_output(&mut self, amount: usize, timeout: NextTimeout) -> Result<(), ureq::Error> {
        self.stream.get_mut().set_timeout(timeout);
        let output = &self.buffers.output()[..amount];
        self.stream.write_all(output)?;
        Ok(())
    }

    fn await_input(&mut self, timeout: NextTimeout) -> Result<bool, ureq::Error> {
        self.stream.get_mut().set_timeout(timeout);
        let input = self.buffers.input_append_buf();
        let amount = self.stream.read(input)?;
        self.buffers.input_appended(amount);
        Ok(amount > 0)
    }

    fn is_open(&mut self) -> bool {
        self.stream.get_mut().get_mut().is_open()
    }

    fn is_tls(&self) -> bool {
        true
    }
}

/// An HTTPS agent for one bridge: certificates checked as `expect` says against
/// `roots` (Signify's, but for tests), `timeout` for a whole request, and
/// otherwise as `http::agent` (no proxy, no redirects).
pub(crate) fn agent(
    expect: Expect,
    roots: Arc<RootCertStore>,
    timeout: Duration,
) -> Result<ureq::Agent, String> {
    let provider = Arc::new(crypto());
    let verifier = Arc::new(BridgeVerifier {
        expect,
        roots,
        provider: Arc::clone(&provider),
    });
    let mut config = ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(rustls::ALL_VERSIONS)
        .map_err(|e| format!("TLS: {e}"))?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth();
    // A bridge has one certificate, whatever it is called.
    config.enable_sni = false;
    let connector = TcpConnector::default().chain(BridgeTls {
        config: Arc::new(config),
    });
    Ok(ureq::Agent::with_parts(
        crate::http::config(timeout),
        connector,
        DefaultResolver::default(),
    ))
}

/// Whether a failed request failed on the bridge's certificate.
pub(crate) fn is_certificate_error(e: &crate::http::HttpError) -> bool {
    matches!(e, crate::http::HttpError::Unreachable(m) if m.contains("certificate"))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use proptest::prelude::*;
    use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};

    /// A certificate and its key, for a stand-in bridge.
    pub(crate) struct TestCert {
        pub der: CertificateDer<'static>,
        pub key: Vec<u8>,
    }

    impl TestCert {
        pub(crate) fn key(&self) -> PrivateKeyDer<'static> {
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(self.key.clone()))
        }
    }

    fn params(cn: &str, ca: bool) -> rcgen::CertificateParams {
        let mut p = rcgen::CertificateParams::new(Vec::<String>::new()).unwrap();
        p.distinguished_name = rcgen::DistinguishedName::new();
        p.distinguished_name.push(rcgen::DnType::CommonName, cn);
        if ca {
            p.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        }
        p
    }

    /// A root standing in for Signify's, and certificates it signs.
    pub(crate) struct TestRoot {
        pub der: CertificateDer<'static>,
        issuer: rcgen::Issuer<'static, rcgen::KeyPair>,
    }

    impl TestRoot {
        pub(crate) fn new(name: &str) -> Self {
            let key = rcgen::KeyPair::generate().unwrap();
            let p = params(name, true);
            let der = p.self_signed(&key).unwrap().der().clone();
            Self {
                der,
                issuer: rcgen::Issuer::new(p, key),
            }
        }

        pub(crate) fn store(&self) -> Arc<RootCertStore> {
            let mut roots = RootCertStore::empty();
            roots.add(self.der.clone()).unwrap();
            Arc::new(roots)
        }

        pub(crate) fn sign(&self, cn: &str) -> TestCert {
            let key = rcgen::KeyPair::generate().unwrap();
            let der = params(cn, false)
                .signed_by(&key, &self.issuer)
                .unwrap()
                .der()
                .clone();
            TestCert {
                der,
                key: key.serialize_der(),
            }
        }
    }

    /// A certificate that signs itself (a diyHue bridge's).
    pub(crate) fn self_signed(cn: &str) -> TestCert {
        let key = rcgen::KeyPair::generate().unwrap();
        let der = params(cn, false).self_signed(&key).unwrap().der().clone();
        TestCert {
            der,
            key: key.serialize_der(),
        }
    }

    fn verifier(expect: Expect, roots: Arc<RootCertStore>) -> BridgeVerifier {
        BridgeVerifier {
            expect,
            roots,
            provider: Arc::new(crypto()),
        }
    }

    fn check(v: &BridgeVerifier, cert: &TestCert) -> Result<ServerCertVerified, rustls::Error> {
        let name = ServerName::try_from("192.0.2.1").unwrap();
        v.verify_server_cert(&cert.der, &[], &name, &[], UnixTime::now())
    }

    #[test]
    fn signifys_roots_are_built_in() {
        assert_eq!(hue_roots().len(), 2);
    }

    #[test]
    fn a_signed_certificate_must_name_the_bridge() {
        let root = TestRoot::new("Test Hue root");
        let bridge = root.sign("001788fffe23bfc2");
        let v = verifier(Expect::Signify("001788FFFE23BFC2".into()), root.store());
        assert!(check(&v, &bridge).is_ok());
        // Another bridge's certificate, though signed.
        let other = root.sign("001788fffe000001");
        assert!(check(&v, &other).is_err());
        // The right name, signed by someone else.
        let stranger = TestRoot::new("Someone").sign("001788fffe23bfc2");
        assert!(check(&v, &stranger).is_err());
        assert!(check(&v, &self_signed("001788fffe23bfc2")).is_err());
        // Signify's real roots don't vouch for the test root's certificates.
        let real = verifier(Expect::Signify("001788FFFE23BFC2".into()), hue_roots());
        assert!(check(&real, &bridge).is_err());
    }

    #[test]
    fn a_pinned_certificate_must_be_the_same_one() {
        let diy = self_signed("diyhue");
        let pin = sha256(&crypto(), diy.der.as_ref()).unwrap();
        let v = verifier(Expect::Pinned(pin), hue_roots());
        assert!(check(&v, &diy).is_ok());
        assert!(check(&v, &self_signed("diyhue")).is_err());
    }

    #[test]
    fn learning_notes_what_the_bridge_shows_and_decides_the_trust() {
        let root = TestRoot::new("Test Hue root");
        let seen = Arc::new(Mutex::new(None));
        let v = verifier(Expect::Learn(Arc::clone(&seen)), root.store());
        let bridge = root.sign("ecb5fafffe010203");
        assert!(check(&v, &bridge).is_ok());
        let s = seen.lock().unwrap().clone().unwrap();
        assert!(s.signed);
        assert_eq!(s.common_name.as_deref(), Some("ecb5fafffe010203"));
        assert_eq!(s.trust("ECB5FAFFFE010203"), Ok(Trust::Signify));
        assert!(s.trust("ECB5FAFFFE999999").is_err());
        // Self-signed: pinned for a bridge that isn't Philips', refused for one that is.
        let diy = self_signed("whatever");
        assert!(check(&v, &diy).is_ok());
        let s = seen.lock().unwrap().clone().unwrap();
        assert!(!s.signed);
        assert_eq!(
            s.trust("AABBCCFFFE000001"),
            Ok(Trust::Pinned(to_hex(&s.sha256)))
        );
        assert!(s.trust("001788FFFE000001").unwrap_err().contains("Signify"));
        // A pin reads back.
        let Trust::Pinned(hex) = s.trust("AABBCCFFFE000001").unwrap() else {
            unreachable!()
        };
        assert!(matches!(
            Expect::from_trust(&Trust::Pinned(hex), "x"),
            Ok(Expect::Pinned(p)) if p == s.sha256
        ));
        assert!(Expect::from_trust(&Trust::Pinned("zz".into()), "x").is_err());
    }

    #[test]
    fn philips_ids_are_known_by_their_start() {
        assert!(is_philips("001788fffe23bfc2"));
        assert!(is_philips("C42996FFFE000000"));
        assert!(!is_philips("AABBCCFFFE000001"));
        assert!(!is_philips(""));
    }

    #[test]
    fn hex_round_trips() {
        let bytes: [u8; 4] = [0, 1, 0xab, 0xff];
        assert_eq!(to_hex(&bytes), "0001abff");
        assert_eq!(from_hex::<4>("0001ABFF"), Some(bytes));
        assert_eq!(from_hex::<4>("0001abf"), None);
        assert_eq!(from_hex::<2>("+1ab"), None);
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(48))]

        #[test]
        fn the_common_name_is_found(cn in "[A-Za-z0-9 ._-]{1,40}") {
            let cert = self_signed(&cn);
            prop_assert_eq!(common_name(cert.der.as_ref()), Some(cn));
        }

        #[test]
        fn any_bytes_are_safe(bytes in proptest::collection::vec(any::<u8>(), 0..300)) {
            let _ = common_name(&bytes);
        }

        #[test]
        fn cut_certificates_are_safe(cut in 0usize..400) {
            let cert = self_signed("001788fffe23bfc2");
            let der = cert.der.as_ref();
            let _ = common_name(&der[..cut.min(der.len())]);
        }
    }
}
