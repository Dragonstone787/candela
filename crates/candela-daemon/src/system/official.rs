//! Installing a dependency with its maker's own installer: PawnIO's setup from its
//! GitHub releases, Microsoft's WebView2 bootstrapper from Microsoft's download
//! server. Candela runs a file only when its size and SHA-256 are exactly one of
//! the pins in `installers.txt` and Windows' signature check names the expected
//! signer, so a newer upstream version waits for a Candela release that pins it.
//! The folder it is saved in and how it starts: `official_win.rs`. The facts and
//! the reasons: `docs/research/dependency-installers.md`.
//!
//! The rules, the checks and the messages are plain code, tested everywhere; so is
//! the download (the tests serve files locally).

// Installing runs on Windows only; the rest is tested everywhere.
#![cfg_attr(not(windows), allow(dead_code))]

use super::install::Report;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::sync::OnceLock;

/// The pinned installers.
const PINS: &str = include_str!("installers.txt");
/// The largest installer a pin may name.
const MAX_SIZE: u64 = 64 << 20;

/// What Windows' signature check must name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Signer {
    /// The signing certificate's common name and organization.
    pub common_name: &'static str,
    pub organization: &'static str,
    /// The roots its chain may end in, by common name.
    pub roots: &'static [&'static str],
}

/// The signer Windows' signature check found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    pub common_name: String,
    pub organization: String,
    /// The common name of the root the chain ends in.
    pub root: String,
}

/// A dependency's maker's own installer.
#[derive(Debug, PartialEq, Eq)]
pub struct Official {
    /// The dependency (`deps.rs`).
    pub id: &'static str,
    /// Whose installer it is, in messages ("PawnIO's").
    pub maker: &'static str,
    /// Where it comes from, in messages ("GitHub").
    pub source: &'static str,
    /// The name it is saved under.
    pub file: &'static str,
    /// The hosts its pins may download from.
    pub hosts: &'static [&'static str],
    /// Its fixed arguments for a silent install.
    pub args: &'static [&'static str],
    pub signer: Signer,
    /// It needs administrator rights: without them Windows asks.
    pub needs_admin: bool,
}

/// PawnIO's setup, which needs administrator rights (`requireAdministrator`).
/// Signed by namazso through GLOBALTRUST, a root in Microsoft's root program.
pub static PAWNIO: Official = Official {
    id: "pawnio",
    maker: "PawnIO's",
    source: "GitHub",
    file: "PawnIO_setup.exe",
    hosts: &["github.com"],
    args: &["-install", "-silent"],
    signer: Signer {
        common_name: "namazso.eu",
        organization: "namazso",
        roots: &["GLOBALTRUST 2015"],
    },
    needs_admin: true,
};

/// Microsoft's WebView2 bootstrapper (`asInvoker`): with administrator rights it
/// installs the runtime for all users, without them for this Windows account.
pub static WEBVIEW2: Official = Official {
    id: "webview2",
    maker: "Microsoft's",
    source: "Microsoft",
    file: "MicrosoftEdgeWebview2Setup.exe",
    hosts: &["msedge.sf.dl.delivery.mp.microsoft.com"],
    args: &["/silent", "/install"],
    signer: Signer {
        common_name: "Microsoft Corporation",
        organization: "Microsoft Corporation",
        roots: &["Microsoft Root Certificate Authority 2011", "Microsoft Root Certificate Authority 2010"],
    },
    needs_admin: false,
};

/// The maker's own installer of dependency `id`, when Candela knows one.
pub fn official(id: &str) -> Option<&'static Official> {
    [&PAWNIO, &WEBVIEW2].into_iter().find(|o| o.id == id)
}

/// One pinned installer: a line of `installers.txt`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pin {
    /// The dependency it installs.
    pub id: String,
    /// The installer's version, as its maker names it.
    pub version: String,
    /// Its exact size in bytes.
    pub size: u64,
    pub sha256: [u8; 32],
    /// Where it is downloaded from: HTTPS, on a host of its maker.
    pub url: String,
    /// The address's host.
    pub host: String,
}

/// The host of a plain HTTPS address (no user name, no port but 443), in lower
/// case; `None` for anything else.
pub fn https_host(url: &str) -> Option<String> {
    let uri: ureq::http::Uri = url.parse().ok()?;
    let authority = uri.authority()?;
    if uri.scheme_str() != Some("https")
        || authority.as_str().contains('@')
        || uri.port_u16().is_some_and(|p| p != 443)
        || authority.host().is_empty()
    {
        return None;
    }
    Some(authority.host().to_ascii_lowercase())
}

/// 64 hex digits as the bytes of a SHA-256.
pub fn parse_sha256(text: &str) -> Option<[u8; 32]> {
    if text.len() != 64 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(out)
}

/// Bytes in lower-case hex.
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Reads a pin list: one installer per line, `id version bytes sha256 url`; empty
/// lines and lines starting with `#` are skipped. Each line must name a known
/// dependency, a size of at most 64 MB, a SHA-256 in hex and an HTTPS address on
/// one of its maker's hosts; anything else refuses the whole list.
pub fn parse_pins(text: &str) -> Result<Vec<Pin>, String> {
    let mut pins = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let at = |what: String| format!("line {}: {what}", i + 1);
        let fields: Vec<&str> = line.split_whitespace().collect();
        let [id, version, size, sha256, url] = fields[..] else {
            return Err(at(format!(
                "{} fields where there should be 5 (id, version, bytes, sha256, url)",
                fields.len()
            )));
        };
        let spec = official(id).ok_or_else(|| at(format!("Candela knows no installer for {id:?}")))?;
        if !version.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_')) {
            return Err(at(format!("{version:?} isn't a version")));
        }
        let size = size
            .parse::<u64>()
            .ok()
            .filter(|s| (1..=MAX_SIZE).contains(s))
            .ok_or_else(|| at(format!("{size:?} isn't a size from 1 to {MAX_SIZE} bytes")))?;
        let sha256 = parse_sha256(sha256).ok_or_else(|| at(format!("{sha256:?} isn't a SHA-256 (64 hex digits)")))?;
        let host = https_host(url).ok_or_else(|| at(format!("{url:?} isn't a plain HTTPS address")))?;
        if !spec.hosts.contains(&host.as_str()) {
            return Err(at(format!("{host} isn't where {id} comes from ({})", spec.hosts.join(", "))));
        }
        pins.push(Pin {
            id: id.to_string(),
            version: version.to_string(),
            size,
            sha256,
            url: url.to_string(),
            host,
        });
    }
    Ok(pins)
}

/// The pinned installers that come with Candela (a test makes sure they read).
pub fn pins() -> &'static [Pin] {
    static PARSED: OnceLock<Vec<Pin>> = OnceLock::new();
    PARSED.get_or_init(|| {
        parse_pins(PINS).unwrap_or_else(|e| {
            tracing::error!("installers.txt: {e}");
            Vec::new()
        })
    })
}

/// The pins of dependency `id`, in the order they are tried.
pub fn pins_of(id: &str) -> Vec<&'static Pin> {
    pins().iter().filter(|p| p.id == id).collect()
}

/// Why a file isn't the pinned one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mismatch {
    /// It has another size (bytes).
    Size(u64),
    /// More bytes came than the pin has.
    TooLong,
    /// The right size, but another SHA-256 (hex).
    Hash(String),
}

impl Mismatch {
    /// In words, compared with `pin`. Hashes only by their start, to keep the
    /// page's sentence short; the log has them whole.
    pub fn text(&self, pin: &Pin) -> String {
        match self {
            Mismatch::Size(n) => format!("it has {n} bytes, the pinned file {}", pin.size),
            Mismatch::TooLong => format!("it is longer than the pinned file's {} bytes", pin.size),
            Mismatch::Hash(h) => format!(
                "its SHA-256 begins {}, the pinned file's {}",
                h.get(..12).unwrap_or(h),
                &hex(&pin.sha256)[..12]
            ),
        }
    }
}

/// Checks a file against its pin as its bytes come in.
pub struct Check<'a> {
    pin: &'a Pin,
    hasher: Sha256,
    received: u64,
}

impl<'a> Check<'a> {
    pub fn new(pin: &'a Pin) -> Self {
        Check {
            pin,
            hasher: Sha256::new(),
            received: 0,
        }
    }

    /// Takes the next bytes; refuses as soon as there are more than the pin's size.
    pub fn update(&mut self, bytes: &[u8]) -> Result<(), Mismatch> {
        self.received += bytes.len() as u64;
        if self.received > self.pin.size {
            return Err(Mismatch::TooLong);
        }
        self.hasher.update(bytes);
        Ok(())
    }

    /// The bytes so far.
    pub fn received(&self) -> u64 {
        self.received
    }

    /// Whether it was all of the pinned file.
    pub fn finish(self) -> Result<(), Mismatch> {
        if self.received != self.pin.size {
            return Err(Mismatch::Size(self.received));
        }
        let got: [u8; 32] = self.hasher.finalize().into();
        if got != self.pin.sha256 {
            let got = hex(&got);
            tracing::warn!(
                "{} {}: the download's SHA-256 is {got}, the pinned file's {}",
                self.pin.id,
                self.pin.version,
                hex(&self.pin.sha256)
            );
            return Err(Mismatch::Hash(got));
        }
        Ok(())
    }
}

/// Reads all of `file` and checks it against `pin`: the copy that is about to run.
pub fn check_file(mut file: impl Read, pin: &Pin) -> Result<(), DirectError> {
    let mut check = Check::new(pin);
    let mut buf = vec![0u8; 64 << 10];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| DirectError::Prepare(format!("the download couldn't be read back ({e})")))?;
        if n == 0 {
            break;
        }
        check.update(&buf[..n]).map_err(|m| DirectError::Mismatch(m.text(pin)))?;
    }
    check.finish().map_err(|m| DirectError::Mismatch(m.text(pin)))
}

/// Whether Windows' signature check found the expected signer.
pub fn check_signer(seen: &Seen, want: &Signer) -> Result<(), String> {
    if seen.common_name != want.common_name || seen.organization != want.organization {
        return Err(format!(
            "it is signed by {:?} ({:?}), not by {} ({})",
            seen.common_name, seen.organization, want.common_name, want.organization
        ));
    }
    if !want.roots.contains(&seen.root.as_str()) {
        return Err(format!(
            "its signature leads to the root {:?}, not to {}",
            seen.root,
            want.roots.join(" or ")
        ));
    }
    Ok(())
}

/// The answers of Windows' signature check (WinVerifyTrust) that Candela tells
/// apart, from `winerror.h`.
pub mod trust_codes {
    pub const SUBJECT_FORM_UNKNOWN: u32 = 0x800B_0003;
    pub const SUBJECT_NOT_TRUSTED: u32 = 0x800B_0004;
    pub const NO_SIGNATURE: u32 = 0x800B_0100;
    pub const EXPIRED: u32 = 0x800B_0101;
    pub const UNTRUSTED_ROOT: u32 = 0x800B_0109;
    pub const CHAINING: u32 = 0x800B_010A;
    pub const REVOKED: u32 = 0x800B_010C;
    pub const UNTRUSTED_TEST_ROOT: u32 = 0x800B_010D;
    pub const REVOCATION_FAILURE: u32 = 0x800B_010E;
    pub const WRONG_USAGE: u32 = 0x800B_0110;
    pub const EXPLICIT_DISTRUST: u32 = 0x800B_0111;
    pub const CERT_SIGNATURE: u32 = 0x8009_6004;
    pub const TIME_STAMP: u32 = 0x8009_6005;
    pub const BAD_DIGEST: u32 = 0x8009_6010;
    pub const NO_REVOCATION_CHECK: u32 = 0x8009_2012;
    pub const REVOCATION_OFFLINE: u32 = 0x8009_2013;
    pub const SECURITY_SETTINGS: u32 = 0x8009_2026;
}

/// What Windows' signature check answered: `Ok(true)` trusted; `Ok(false)`
/// trusted, but whether a certificate was revoked couldn't be checked (offline, or
/// a proxy in the way), which is accepted because the file's SHA-256 is pinned;
/// `Err` why the file is refused.
pub fn trust(code: u32) -> Result<bool, String> {
    use trust_codes::*;
    let why = match code {
        0 => return Ok(true),
        REVOCATION_FAILURE | REVOCATION_OFFLINE | NO_REVOCATION_CHECK => return Ok(false),
        NO_SIGNATURE => "it has no signature",
        BAD_DIGEST => "its signature doesn't match its content",
        UNTRUSTED_ROOT | UNTRUSTED_TEST_ROOT => "its signature leads to a root Windows doesn't trust",
        CHAINING => "Windows couldn't follow its certificates to a trusted root",
        EXPIRED => "its certificate wasn't valid when it was signed",
        REVOKED => "its certificate was revoked",
        EXPLICIT_DISTRUST => "its certificate is marked as untrusted on this PC",
        SUBJECT_NOT_TRUSTED => "Windows doesn't trust its signature",
        SECURITY_SETTINGS => "this PC's security settings refuse it",
        WRONG_USAGE => "its certificate isn't one for signing programs",
        CERT_SIGNATURE | TIME_STAMP => "its signature or its time stamp doesn't verify",
        SUBJECT_FORM_UNKNOWN => "Windows can't check a signature of this kind of file",
        other => return Err(format!("Windows' signature check refused it (0x{other:08X})")),
    };
    Err(why.to_string())
}

/// How the direct way failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DirectError {
    /// The folder or the file for the download couldn't be made or written.
    Prepare(String),
    /// The download failed.
    Download(String),
    /// The download isn't the pinned file.
    Mismatch(String),
    /// Windows' signature check, or the signer, refused it.
    Refused(String),
    /// The Windows prompt was declined.
    Declined,
    /// The installer didn't start, or it ran and failed (a whole sentence).
    Failed(String),
}

impl DirectError {
    /// Nothing ran and nothing looked wrong with the file, so another way may
    /// try: the folder couldn't be made, the download failed, or what came isn't
    /// the pinned file. Never after a refused signature, a declined prompt, or an
    /// installer that ran.
    pub fn may_fall_back(&self) -> bool {
        matches!(self, DirectError::Prepare(_) | DirectError::Download(_) | DirectError::Mismatch(_))
    }

    /// In a sentence or two.
    pub fn text(&self) -> String {
        match self {
            DirectError::Prepare(e) => format!("Candela couldn't prepare a safe place for the installer: {e}."),
            DirectError::Download(e) => format!("The download failed: {e}."),
            DirectError::Mismatch(e) => format!(
                "The download isn't the file Candela expects ({e}), so Candela didn't run it. The file may have \
                 changed upstream; a Candela update will know the new one."
            ),
            DirectError::Refused(e) => format!("Candela didn't run the download: {e}."),
            DirectError::Declined => "The Windows prompt was declined, so nothing was installed.".to_string(),
            DirectError::Failed(e) => e.clone(),
        }
    }
}

/// How an installer's exit code ended: `Ok` with what to add (a restart), or
/// `Err` with why it failed.
pub type Ended = Result<Option<String>, String>;

/// What the maker's installer's exit `code` means. `update`: an older version is
/// installed. `windows`: Windows' own words for the code, when it has some.
pub fn ended(spec: &Official, code: u32, update: bool, windows: Option<&str>) -> Ended {
    let said = windows.map(|w| format!(": {}", w.trim().trim_end_matches('.'))).unwrap_or_default();
    let reinstall = if update {
        " If it fails again, uninstall PawnIO under Installed apps, restart Windows and install it again."
    } else {
        ""
    };
    match (spec.id, code) {
        (_, 0) => Ok(None),
        // PawnIO 2.2.0 and later end with Win32 error codes.
        ("pawnio", 3010) => Ok(Some("Restart Windows to finish.".to_string())),
        ("pawnio", 1072 | 1061) => Err(format!(
            "PawnIO's setup couldn't replace the driver while a program has it open. Restart Windows, then try \
             again.{reinstall}"
        )),
        ("pawnio", 1223) => Err("The installation was cancelled.".to_string()),
        ("pawnio", other) => Err(format!("PawnIO's setup stopped with code {other}{said}.{reinstall}")),
        // Microsoft's updater ends with HRESULTs; winget's manifest counts these two as success.
        ("webview2", 0x8004_0828) => Ok(Some(
            "Microsoft's installer says it was there already. If the app still can't use it, repair it under \
             Installed apps → Microsoft Edge WebView2 Runtime → Modify."
                .to_string(),
        )),
        ("webview2", 0x8004_090D) => Ok(None),
        ("webview2", 0x8004_0810) => Err("The installation was cancelled.".to_string()),
        ("webview2", 0x8004_0C01 | 0x8007_0057) => {
            Err(format!("Microsoft's installer refused its arguments (0x{code:08X})."))
        }
        (_, other) => Err(format!("{} installer stopped with code 0x{other:08X}{said}.", spec.maker)),
    }
}

/// The message of a finished direct install.
pub fn done_text(spec: &Official, pin: &Pin, update: bool, admin: bool, note: Option<&str>) -> String {
    // Without administrator rights Microsoft's bootstrapper installs for this account.
    let whom = if !spec.needs_admin && !admin { " for this Windows account" } else { "" };
    let note = note.map(|n| format!(" {n}")).unwrap_or_default();
    format!(
        "{}{whom} with {} own installer {}, downloaded from {}.{note}",
        if update { "Updated" } else { "Installed" },
        spec.maker,
        pin.version,
        spec.source
    )
}

/// The HTTPS client for the makers' installers: HTTPS only, redirects included.
pub fn agent() -> ureq::Agent {
    crate::update::agent_config().https_only(true).build().into()
}

/// Downloads `pin` into `to`, checking it on the way: refused as soon as more
/// bytes come than the pin has, and at the end unless its size and SHA-256 are
/// the pin's. `progress` gets the bytes so far.
pub fn download(agent: &ureq::Agent, pin: &Pin, to: &mut dyn Write, progress: &dyn Fn(u64)) -> Result<(), DirectError> {
    let resp = agent
        .get(&pin.url)
        .header("Accept", "application/octet-stream")
        .call()
        .map_err(|e| DirectError::Download(format!("{} ({e})", pin.host)))?;
    let status = resp.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(DirectError::Download(format!("{} answered HTTP {status}", pin.host)));
    }
    if let Some(n) = resp.body().content_length()
        && n != pin.size
    {
        return Err(DirectError::Mismatch(Mismatch::Size(n).text(pin)));
    }
    let mut reader = resp.into_body().into_with_config().limit(pin.size + 1).reader();
    let mut check = Check::new(pin);
    let mut buf = vec![0u8; 64 << 10];
    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|e| DirectError::Download(format!("{} ({e})", pin.host)))?;
        if n == 0 {
            break;
        }
        check.update(&buf[..n]).map_err(|m| DirectError::Mismatch(m.text(pin)))?;
        to.write_all(&buf[..n])
            .map_err(|e| DirectError::Prepare(format!("the download couldn't be saved ({e})")))?;
        progress(check.received());
    }
    to.flush()
        .map_err(|e| DirectError::Prepare(format!("the download couldn't be saved ({e})")))?;
    check.finish().map_err(|m| DirectError::Mismatch(m.text(pin)))
}

/// The command line of an installer: its path in quotes, then its fixed
/// arguments, which are plain words (no spaces, no quotes), so nothing needs
/// escaping.
pub fn command_line(program: &str, args: &[&str]) -> String {
    let mut line = format!("\"{program}\"");
    for arg in args {
        line.push(' ');
        line.push_str(arg);
    }
    line
}

/// What the page says while the download runs.
pub fn downloading_text(spec: &Official, pin: &Pin, received: u64) -> String {
    let percent = (received.saturating_mul(100) / pin.size.max(1)).min(100);
    format!("Downloading {} installer {} from {}… {percent}%", spec.maker, pin.version, spec.source)
}

/// Installs dependency `spec` (`what`, for messages) with its maker's own
/// installer: the pins in turn until one downloads as pinned, then the checks and
/// the run. With administrator rights (`admin`) it runs from a folder only
/// administrators can change; without them, an installer that needs them starts
/// through the Windows prompt (see `official_win.rs`).
#[cfg(windows)]
pub fn install(spec: &'static Official, what: &str, update: bool, admin: bool, report: &Report) -> Result<String, DirectError> {
    use super::install::{Method, Step};
    use super::official_win::Place;
    let pins = pins_of(spec.id);
    let agent = agent();
    let mut last = DirectError::Download(format!("Candela has no pinned installer of {what}"));
    for (i, pin) in pins.iter().enumerate() {
        report.step(Method::Direct, Step::Downloading, downloading_text(spec, pin, 0));
        let mut place = Place::new(spec.file, admin)?;
        let fraction = |n: u64| n as f32 / pin.size.max(1) as f32;
        let got = download(&agent, pin, place.writer()?, &|n| {
            report.progress(fraction(n), downloading_text(spec, pin, n));
        });
        match got {
            Ok(()) => {}
            // An older pin may still be served.
            Err(e) if e.may_fall_back() && i + 1 < pins.len() => {
                tracing::warn!("installing {what}: {} {}", pin.url, e.text());
                last = e;
                continue;
            }
            Err(e) => return Err(e),
        }
        report.step(
            Method::Direct,
            Step::Checking,
            "Checking the download: its size, its SHA-256 and Windows' signature check.",
        );
        let ready = place.check(pin, &spec.signer)?;
        let elevate = spec.needs_admin && !admin;
        if elevate {
            report.step(
                Method::Direct,
                Step::Prompt,
                format!(
                    "Waiting for the Windows prompt: confirm it to install {what}. It may wait in the taskbar."
                ),
            );
        } else {
            report.step(Method::Direct, Step::Installing, format!("Installing {what}…"));
        }
        let code = ready.run(spec.args, elevate, || {
            report.step(Method::Direct, Step::Installing, format!("Installing {what}…"));
        })?;
        let windows = super::official_win::error_text(code);
        return match ended(spec, code, update, windows.as_deref()) {
            Ok(note) => Ok(done_text(spec, pin, update, admin, note.as_deref())),
            Err(e) => Err(DirectError::Failed(e)),
        };
    }
    Err(last)
}

#[cfg(not(windows))]
pub fn install(_spec: &'static Official, _what: &str, _update: bool, _admin: bool, _report: &Report) -> Result<String, DirectError> {
    Err(DirectError::Prepare("installing is possible on Windows only".into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::deps::{PAWNIO_MIN, version_below};

    const LINE: &str = "pawnio 2.2.0 3410960 1f519a22e47187f70a1379a48ca604981c4fcf694f4e65b734aaa74a9fba3032 \
                        https://github.com/namazso/PawnIO.Setup/releases/download/2.2.0/PawnIO_setup.exe";

    /// A pin of `body` at `url` (any address: the download tests serve it locally).
    fn pin_of(body: &[u8], url: &str) -> Pin {
        Pin {
            id: "pawnio".into(),
            version: "9.9.9".into(),
            size: body.len() as u64,
            sha256: Sha256::digest(body).into(),
            url: url.into(),
            host: "127.0.0.1".into(),
        }
    }

    #[test]
    fn the_pins_that_come_with_candela_read() {
        let parsed = parse_pins(PINS).unwrap();
        assert_eq!(parsed, pins());
        for id in ["pawnio", "webview2"] {
            let first = pins_of(id)[0];
            assert!(first.url.starts_with("https://") && first.size > 0, "{first:?}");
        }
        // An update must not install a PawnIO that the System page calls outdated.
        for pin in pins_of("pawnio") {
            assert_eq!(version_below(&pin.version, &PAWNIO_MIN), Some(false), "{pin:?}");
            assert_eq!(pin.host, "github.com");
        }
        let webview2 = pins_of("webview2")[0];
        assert_eq!(webview2.host, "msedge.sf.dl.delivery.mp.microsoft.com");
        assert!(pins_of("lhm").is_empty());
    }

    #[test]
    fn a_pin_line_must_be_exact() {
        let ok = parse_pins(&format!("# comment\n\n  {LINE}  \n")).unwrap();
        assert_eq!(ok.len(), 1);
        assert_eq!(ok[0].url, "https://github.com/namazso/PawnIO.Setup/releases/download/2.2.0/PawnIO_setup.exe");
        let bad = |line: &str| parse_pins(line).unwrap_err();
        let fields: Vec<&str> = LINE.split_whitespace().collect();
        let with = |i: usize, v: &str| {
            let mut f = fields.clone();
            f[i] = v;
            f.join(" ")
        };
        assert!(bad(&fields[..4].join(" ")).contains("4 fields"));
        assert!(bad(&format!("{LINE} extra")).contains("6 fields"));
        assert!(bad(&with(0, "lhm")).contains("no installer for \"lhm\""));
        assert!(bad(&with(1, "2.2.0;rm")).contains("isn't a version"));
        assert!(bad(&with(2, "0")).contains("isn't a size"));
        assert!(bad(&with(2, "-5")).contains("isn't a size"));
        assert!(bad(&with(2, &(MAX_SIZE + 1).to_string())).contains("isn't a size"));
        assert!(bad(&with(3, "1f519a22")).contains("isn't a SHA-256"));
        // `from_str_radix` alone would take "+f" as a hex byte.
        assert!(bad(&with(3, &format!("+f{}", &fields[3][2..]))).contains("isn't a SHA-256"));
        for url in [
            "http://github.com/namazso/PawnIO.Setup/releases/download/2.2.0/PawnIO_setup.exe",
            "https://user@github.com/x/PawnIO_setup.exe",
            "https://github.com:8443/x/PawnIO_setup.exe",
            "github.com/x/PawnIO_setup.exe",
        ] {
            assert!(bad(&with(4, url)).contains("plain HTTPS"), "{url}");
        }
        // Each maker's own hosts only.
        assert!(bad(&with(4, "https://example.com/PawnIO_setup.exe")).contains("isn't where pawnio comes from"));
        assert!(bad(&with(4, "https://github.com.example.com/PawnIO_setup.exe")).contains("isn't where"));
        let webview = with(0, "webview2");
        assert!(bad(&webview).contains("isn't where webview2 comes from"));
        // One bad line refuses the whole list.
        assert!(parse_pins(&format!("{LINE}\n{}", with(2, "x"))).unwrap_err().starts_with("line 2:"));
    }

    #[test]
    fn hosts_are_plain_https() {
        assert_eq!(https_host("https://GitHub.com/a").as_deref(), Some("github.com"));
        assert_eq!(https_host("https://github.com:443/a").as_deref(), Some("github.com"));
        assert_eq!(https_host("https://github.com@evil.example/a"), None);
        assert_eq!(https_host("ftp://github.com/a"), None);
        assert_eq!(https_host("not a url"), None);
    }

    #[test]
    fn only_the_pinned_bytes_pass() {
        let body = b"the maker's installer".to_vec();
        let pin = pin_of(&body, "https://github.com/x");
        assert_eq!(check_file(&body[..], &pin), Ok(()));
        // Bytes in pieces, as a download brings them.
        let mut check = Check::new(&pin);
        for part in body.chunks(5) {
            check.update(part).unwrap();
        }
        assert_eq!(check.received(), body.len() as u64);
        assert_eq!(check.finish(), Ok(()));
        // Another byte of the same length: the hash.
        let mut other = body.clone();
        other[3] ^= 1;
        let e = check_file(&other[..], &pin).unwrap_err();
        assert!(matches!(&e, DirectError::Mismatch(t) if t.contains("SHA-256")), "{e:?}");
        assert!(e.may_fall_back());
        // The page's sentence has only the start of each hash.
        let pinned = hex(&pin.sha256);
        assert!(e.text().contains(&format!("the pinned file's {}", &pinned[..12])), "{e:?}");
        assert!(!e.text().contains(&pinned), "{e:?}");
        // Shorter, and longer (refused before the rest is read).
        let e = check_file(&body[..body.len() - 1], &pin).unwrap_err();
        assert!(matches!(&e, DirectError::Mismatch(t) if t.contains(&format!("has {} bytes", body.len() - 1))), "{e:?}");
        let mut longer = Check::new(&pin);
        longer.update(&body).unwrap();
        assert_eq!(longer.update(b"!"), Err(Mismatch::TooLong));
        assert!(DirectError::Mismatch(Mismatch::TooLong.text(&pin)).text().contains("didn't run it"));
    }

    #[test]
    fn the_signer_must_be_the_maker() {
        let seen = Seen {
            common_name: "namazso.eu".into(),
            organization: "namazso".into(),
            root: "GLOBALTRUST 2015".into(),
        };
        assert_eq!(check_signer(&seen, &PAWNIO.signer), Ok(()));
        let other_name = Seen { common_name: "namazso.eu.example".into(), ..seen.clone() };
        assert!(check_signer(&other_name, &PAWNIO.signer).unwrap_err().contains("not by namazso.eu"));
        let other_org = Seen { organization: "Someone".into(), ..seen.clone() };
        assert!(check_signer(&other_org, &PAWNIO.signer).is_err());
        let other_root = Seen { root: "Some Other Root".into(), ..seen.clone() };
        assert!(check_signer(&other_root, &PAWNIO.signer).unwrap_err().contains("GLOBALTRUST 2015"));
        // Microsoft's own certificate doesn't pass for PawnIO, nor PawnIO's for Microsoft.
        let microsoft = Seen {
            common_name: "Microsoft Corporation".into(),
            organization: "Microsoft Corporation".into(),
            root: "Microsoft Root Certificate Authority 2011".into(),
        };
        assert!(check_signer(&microsoft, &PAWNIO.signer).is_err());
        assert_eq!(check_signer(&microsoft, &WEBVIEW2.signer), Ok(()));
        assert!(check_signer(&seen, &WEBVIEW2.signer).is_err());
        assert!(check_signer(&Seen::default(), &WEBVIEW2.signer).is_err());
    }

    #[test]
    fn windows_signature_answers_in_words() {
        assert_eq!(trust(0), Ok(true));
        // Revocation not checkable: accepted, the hash is pinned.
        assert_eq!(trust(trust_codes::REVOCATION_OFFLINE), Ok(false));
        assert_eq!(trust(trust_codes::REVOCATION_FAILURE), Ok(false));
        assert!(trust(trust_codes::NO_SIGNATURE).unwrap_err().contains("no signature"));
        assert!(trust(trust_codes::REVOKED).unwrap_err().contains("revoked"));
        assert!(trust(trust_codes::UNTRUSTED_ROOT).unwrap_err().contains("doesn't trust"));
        assert!(trust(trust_codes::BAD_DIGEST).unwrap_err().contains("doesn't match"));
        assert!(trust(0x8000_4005).unwrap_err().contains("0x80004005"));
        let refused = DirectError::Refused(trust(trust_codes::REVOKED).unwrap_err());
        assert!(!refused.may_fall_back(), "a refused signature is never worked around");
        assert!(refused.text().starts_with("Candela didn't run the download"));
    }

    #[test]
    fn only_failures_before_anything_ran_may_fall_back() {
        assert!(DirectError::Prepare("x".into()).may_fall_back());
        assert!(DirectError::Download("x".into()).may_fall_back());
        assert!(DirectError::Mismatch("x".into()).may_fall_back());
        assert!(!DirectError::Refused("x".into()).may_fall_back());
        assert!(!DirectError::Declined.may_fall_back());
        assert!(!DirectError::Failed("x".into()).may_fall_back());
        assert!(DirectError::Declined.text().contains("declined"));
    }

    #[test]
    fn exit_codes_in_words() {
        assert_eq!(ended(&PAWNIO, 0, false, None), Ok(None));
        assert_eq!(ended(&PAWNIO, 3010, false, None), Ok(Some("Restart Windows to finish.".into())));
        let busy = ended(&PAWNIO, 1072, false, None).unwrap_err();
        assert!(busy.contains("Restart Windows, then try again") && !busy.contains("uninstall"), "{busy}");
        assert!(ended(&PAWNIO, 1061, true, None).unwrap_err().contains("uninstall PawnIO"));
        let other = ended(&PAWNIO, 5, false, Some("Access is denied.")).unwrap_err();
        assert_eq!(other, "PawnIO's setup stopped with code 5: Access is denied.");
        assert_eq!(ended(&WEBVIEW2, 0, false, None), Ok(None));
        assert!(ended(&WEBVIEW2, 0x8004_0828, false, None).unwrap().unwrap().contains("there already"));
        assert_eq!(ended(&WEBVIEW2, 0x8004_090D, false, None), Ok(None));
        assert!(ended(&WEBVIEW2, 0x8004_0810, false, None).unwrap_err().contains("cancelled"));
        assert!(ended(&WEBVIEW2, 0x8007_0057, false, None).unwrap_err().contains("arguments"));
        assert_eq!(
            ended(&WEBVIEW2, 0x8000_FFFF, false, None).unwrap_err(),
            "Microsoft's installer stopped with code 0x8000FFFF."
        );
    }

    #[test]
    fn installers_get_a_fixed_command_line() {
        for spec in [&PAWNIO, &WEBVIEW2] {
            for arg in spec.args {
                assert!(!arg.is_empty() && !arg.contains(char::is_whitespace) && !arg.contains('"'), "{arg}");
            }
        }
        assert_eq!(
            command_line(r"C:\ProgramData\candela-install-00ff\PawnIO_setup.exe", PAWNIO.args),
            r#""C:\ProgramData\candela-install-00ff\PawnIO_setup.exe" -install -silent"#
        );
        assert_eq!(command_line("a.exe", &[]), "\"a.exe\"");
    }

    #[test]
    fn the_finished_message_names_the_way() {
        let pin = pins_of("pawnio")[0];
        assert_eq!(
            done_text(&PAWNIO, pin, false, false, None),
            "Installed with PawnIO's own installer 2.2.0, downloaded from GitHub."
        );
        assert_eq!(
            done_text(&PAWNIO, pin, true, true, Some("Restart Windows to finish.")),
            "Updated with PawnIO's own installer 2.2.0, downloaded from GitHub. Restart Windows to finish."
        );
        let wv = pins_of("webview2")[0];
        assert!(done_text(&WEBVIEW2, wv, false, false, None).starts_with("Installed for this Windows account with Microsoft's own installer"));
        assert!(done_text(&WEBVIEW2, wv, false, true, None).starts_with("Installed with Microsoft's own installer"));
        assert_eq!(downloading_text(&PAWNIO, pin, pin.size / 2), "Downloading PawnIO's installer 2.2.0 from GitHub… 50%");
    }

    /// Serves `responses`, one per connection, on a local address (plain HTTP: the
    /// real client takes HTTPS only).
    fn serve(responses: Vec<Vec<u8>>) -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = format!("http://{}/PawnIO_setup.exe", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for resp in responses {
                let (mut s, _) = listener.accept().unwrap();
                let mut buf = [0u8; 4096];
                let _ = s.read(&mut buf);
                let _ = s.write_all(&resp);
            }
        });
        addr
    }

    fn file(status: &str, body: &[u8]) -> Vec<u8> {
        let mut out = format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .into_bytes();
        out.extend_from_slice(body);
        out
    }

    #[test]
    fn a_download_is_checked_as_it_comes() {
        let body: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
        let mut wrong = body.clone();
        wrong[100_000] ^= 0xFF;
        let longer = [body.as_slice(), b"more"].concat();
        let url = serve(vec![
            file("200 OK", &body),
            file("200 OK", &wrong),
            file("200 OK", &longer),
            file("404 Not Found", b"gone"),
        ]);
        let pin = pin_of(&body, &url);
        // The real client refuses plain HTTP.
        let mut sink = Vec::new();
        let e = download(&agent(), &pin, &mut sink, &|_| {}).unwrap_err();
        assert!(matches!(e, DirectError::Download(_)), "{e:?}");
        let local: ureq::Agent = crate::update::agent_config().build().into();
        let seen = std::cell::Cell::new(0u64);
        let mut sink = Vec::new();
        download(&local, &pin, &mut sink, &|n| seen.set(n)).unwrap();
        assert_eq!((sink, seen.get()), (body.clone(), body.len() as u64));
        let e = download(&local, &pin, &mut Vec::new(), &|_| {}).unwrap_err();
        assert!(matches!(&e, DirectError::Mismatch(t) if t.contains("SHA-256")), "{e:?}");
        // The server's length already says it isn't the file.
        let e = download(&local, &pin, &mut Vec::new(), &|_| {}).unwrap_err();
        assert!(matches!(&e, DirectError::Mismatch(t) if t.contains("bytes")), "{e:?}");
        let e = download(&local, &pin, &mut Vec::new(), &|_| {}).unwrap_err();
        assert_eq!(e, DirectError::Download("127.0.0.1 answered HTTP 404".into()));
        assert!(e.may_fall_back());
    }
}
