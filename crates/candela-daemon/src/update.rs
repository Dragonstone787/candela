//! Updates from the project's GitHub releases.
//!
//! A background thread looks at the releases a few seconds after start (so an
//! update installs before games are likely to run) and then every six hours, or
//! when asked from the website. A check that fails (no network yet after the PC
//! starts) is tried again after 1, 5, 15 and 60 minutes. A release is newer when its tag
//! (`v0.2.0`) is a higher version than this build, by semver's rules (`rc.10` comes
//! after `rc.9`). The stable channel takes releases; the beta channel also takes
//! pre-releases (betas, release candidates). Nightly builds
//! (`v0.1.18-nightly.20261211`) are never updates: the nightly channel is gone, and
//! settings that still name it mean the beta channel.
//! Installing one:
//!
//! 1. downloads this platform's package (`candela-windows-x64.zip`,
//!    `candela-linux-x64.zip`, `candela-macos-arm64.zip`, `candela-macos-x64.zip`)
//!    into `<program folder>/update/` through the GitHub
//!    API;
//! 2. checks its SHA-256: in a build with the release key (see `signature.rs`)
//!    against the release's `SHA256SUMS`, whose minisign signature must be the
//!    key's; without the key against the digest GitHub keeps for the asset or the
//!    release's `SHA256SUMS`. A package that can't be checked is not installed;
//! 3. unpacks it and runs the new program once (`candela --version`), so a build
//!    that can't even start on this PC is never swapped in;
//! 4. swaps the files in, writing down first what moves where (`journal.rs`): each
//!    current file is renamed to `<name>.old` (Windows allows renaming a running
//!    program, not replacing it), and everything is put back if any step fails; the
//!    download folder goes. The unpacked files, and the folder after the swap, are
//!    flushed to the disk first (`durable.rs`), so a power cut can't leave an
//!    empty program;
//! 5. restarts: the service shuts down as usual (devices handed back), then on
//!    Windows the old program, from its `.old` file, waits for this process to end,
//!    starts the new `candela.exe` with the same arguments and watches it; on Linux
//!    and macOS the process replaces itself (same PID, so a systemd service or a
//!    launchd agent keeps running).
//!
//! The new version is on trial until it answers its own status request (see
//! `trial.rs`): only then do the `*.old` files go. If it doesn't answer within a
//! minute, stops with an error or crashes, the old files are put back and the old
//! version runs again; the failed version is remembered, and not installed again
//! on its own. Automatic installs wait while a game runs (an integration reports
//! it, or a game's auto-profile is active).
//!
//! An older version is only ever installed because the user picked it from the list
//! (`GET /api/update/versions`, `versions.rs`), with the same checks and the same
//! trial. Before the restart, installing on its own is switched off, or the old
//! version would install the newest again at once; it comes back on when Candela goes
//! forward again. The user can also be asked later about a version or skip it
//! (`choice.rs`).
//!
//! Updates come from `updates.repo`, except while what gets installed runs with
//! administrator rights: the settings file is the user's, so any program running as
//! the user could name its own releases there and have them run with those rights.
//! Then only [`DEFAULT_REPO`] counts.
//!
//! Only administrators can change an installation for all users (`Program Files`).
//! While the service runs without administrator rights, it doesn't install updates
//! on its own there: the website's "Install with administrator rights" runs
//! `candela update --install` with them (Windows asks first), and the service then
//! restarts into the new version as after its own install. `candela update` is that
//! one-shot updater; it never starts or restarts anything itself.

pub(crate) mod choice;
mod confirm;
pub(crate) mod durable;
mod journal;
pub(crate) mod signature;
mod trial;
mod versions;

pub use trial::{HELPER_ARG as RESTART_HELPER_ARG, guard as trial_guard, pending as trial_pending, serving};

use crate::config::Config;
use crate::pre_release;
use crate::state::{AppState, lock};
use choice::{Choice, Choices, Later, WentBack};
use journal::{Journal, Phase};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::cmp::Ordering as Order;
use std::collections::{BTreeMap, HashMap};
use std::ffi::OsString;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The repository whose releases are the updates, unless the settings name another.
/// Builds can set `CANDELA_UPDATE_REPO`.
pub const DEFAULT_REPO: &str = match option_env!("CANDELA_UPDATE_REPO") {
    Some(r) => r,
    None => "Dragonstone787/candela",
};
pub(crate) const API: &str = "https://api.github.com";
/// The first check after start, and then how often.
const FIRST_CHECK: Duration = Duration::from_secs(5);
const CHECK_EVERY: Duration = Duration::from_secs(6 * 3600);
/// When a check that failed is tried again, one after the other; then every hour
/// until one works.
const RETRY_AFTER: [Duration; 4] = [
    Duration::from_secs(60),
    Duration::from_secs(5 * 60),
    Duration::from_secs(15 * 60),
    Duration::from_secs(3600),
];
/// How many releases a check reads first, and at most (GitHub gives up to 100 at once).
const FIRST_READ: usize = 20;
const LONGEST_READ: usize = 100;
/// Largest package accepted.
const MAX_PACKAGE: u64 = 256 << 20;
/// The checksum list of a release, `sha256sum` format.
const SUMS: &str = "SHA256SUMS";
/// The download and unpack folder inside the program folder: a name nobody else
/// uses, as the program folder may be everybody's (`~/.local/bin`).
const STAGING: &str = ".candela-update";
/// The program the package must contain.
const PROGRAM: &str = if cfg!(windows) { "candela.exe" } else { "candela" };
/// The files of this platform's package (`scripts/package-release.sh`), whose
/// copies (`<name>.old`) updates leave in the program folder.
const PACKAGE_FILES: &[&str] = if cfg!(windows) {
    &[
        "candela.exe",
        "candelaw.exe",
        "candela-app.exe",
        "WebView2Loader.dll",
        "WebView2Loader-LICENSE.txt",
        "uninstall.exe",
        "candela-chroma64.dll",
        "candela-chroma32.dll",
        "candela-logiled64.dll",
        "candela-logiled32.dll",
        "candela-lightfx64.dll",
        "candela-lightfx32.dll",
        "candela_apo.dll",
        "SmbusPIIX4.bin",
        "AMDFamily17.bin",
        "IntelMSR.bin",
        "LpcIO.bin",
        "Nvidia.bin",
        "PawnIO-Modules-COPYING.txt",
        "PawnIO-Modules-SOURCE.txt",
        "PawnIO-Modules-source.tar.gz",
        "x870e-lcd-patcher.exe",
        "x870e-lcd-patcher-COPYING.txt",
        "x870e-lcd-patcher-NOTICE.txt",
        "x870e-lcd-patcher-source.tar.gz",
        "THIRD-PARTY-LICENSES.txt",
        "LICENSE.txt",
        "NOTICE.txt",
        "README.txt",
    ]
} else {
    &["candela", "candelaw", "THIRD-PARTY-LICENSES.txt", "LICENSE.txt", "NOTICE.txt", "README.txt"]
};
/// Command-line options the updater adds when it restarts the service.
pub const WAIT_PID_ARG: &str = "--wait-pid";
pub const UPDATED_FROM_ARG: &str = "--updated-from";
/// `candela update`'s exit code when nothing is newer than this build. 0: a newer
/// version was found (and installed, with `--install`); 1: it failed; 2: wrong
/// arguments.
pub const EXIT_UP_TO_DATE: i32 = 3;
const EXIT_FAILED: i32 = 1;
const EXIT_USAGE: i32 = 2;
/// In the download folder: why `candela update --install` failed, for the service
/// that ran it with administrator rights and can't see its output.
const ERROR_FILE: &str = "error.txt";
/// Created and deleted at once to learn whether this process may change the
/// program folder. Named like an update's leftovers, so a copy that couldn't be
/// deleted goes with them.
const PROBE: &str = "write-test.old";

fn d_true() -> bool {
    true
}

fn d_repo() -> String {
    DEFAULT_REPO.to_string()
}

/// Which releases are updates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Channel {
    /// Releases only.
    #[default]
    Stable,
    /// Releases and GitHub pre-releases (betas, release candidates), not nightlies.
    /// `"nightly"`, the third channel older versions had, reads as this one.
    #[serde(alias = "nightly")]
    Beta,
}

/// The pre-release part of a nightly build's version (`0.1.18-nightly.20261211`):
/// old nightly builds, which no channel takes.
const NIGHTLY: &str = "nightly";

impl Channel {
    /// Whether pre-releases count.
    fn prereleases(self) -> bool {
        self != Self::Stable
    }

    /// Whether a release with this version is an update on this channel
    /// (`prerelease`: GitHub marks it as one).
    fn takes(self, version: &Version, prerelease: bool) -> bool {
        let nightly = version.pre.as_deref().is_some_and(|p| p.split('.').next() == Some(NIGHTLY));
        match self {
            Self::Stable => !prerelease && !nightly,
            Self::Beta => !nightly,
        }
    }
}

/// The `updates` settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "UpdateSettings")]
pub struct UpdateConfig {
    /// Look for new versions (a few seconds after start, then every six hours).
    pub check: bool,
    /// Install a new version without asking and restart, when no game is running.
    pub auto_install: bool,
    /// GitHub repository (`owner/name`) whose releases are the updates. Only read
    /// from the configuration file: the API refuses to change it, since it decides
    /// what code this program installs.
    pub repo: String,
    /// Releases only, or pre-releases too.
    pub channel: Channel,
}

/// The `updates` settings as they are read: also the switch older versions had
/// instead of the channel, `prerelease`, which decides the channel when it is there
/// (`true`: beta). Settings files of older versions have it, and so do changes
/// from websites of older versions; the settings are saved with `channel` only.
/// The GitHub token older versions kept here (`token`) is no longer read: the releases
/// are public. A file that has one still loads, and the token goes at the next save
/// (see `config/store.rs`).
#[derive(Deserialize)]
struct UpdateSettings {
    #[serde(default = "d_true")]
    check: bool,
    #[serde(default = "d_true")]
    auto_install: bool,
    #[serde(default = "d_repo")]
    repo: String,
    #[serde(default)]
    channel: Channel,
    #[serde(default)]
    prerelease: Option<bool>,
}

impl From<UpdateSettings> for UpdateConfig {
    fn from(s: UpdateSettings) -> Self {
        Self {
            check: s.check,
            auto_install: s.auto_install,
            repo: s.repo,
            channel: match s.prerelease {
                Some(true) => Channel::Beta,
                Some(false) => Channel::Stable,
                None => s.channel,
            },
        }
    }
}

impl Default for UpdateConfig {
    fn default() -> Self {
        serde_json::from_str("{}").expect("defaults are valid")
    }
}

impl UpdateConfig {
    /// The settings as the API shows them: the channel also as `prerelease` (beta),
    /// which websites of older versions use.
    pub fn view(&self) -> Value {
        serde_json::json!({
            "check": self.check,
            "auto_install": self.auto_install,
            "repo": self.repo,
            "channel": self.channel,
            "prerelease": self.channel.prereleases(),
        })
    }
}

/// A version such as `0.2.0` or `0.3.0-beta.1`, ordered by semver's rules:
/// pre-releases come before their release, and their parts compare as numbers
/// where they are numbers (`rc.9` < `rc.10`).
#[derive(Clone, Debug)]
pub struct Version {
    major: u64,
    minor: u64,
    patch: u64,
    pre: Option<String>,
}

impl Version {
    /// Parses `v1.2.3`, `1.2`, `1.2.3-rc.1` (build metadata after `+` is ignored).
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim().trim_start_matches(['v', 'V']);
        let s = s.split('+').next()?;
        let (core, pre) = match s.split_once('-') {
            Some((c, p)) if !p.is_empty() => (c, Some(p.to_string())),
            Some(_) => return None,
            None => (s, None),
        };
        let mut parts = core.split('.');
        let major = parts.next()?.parse().ok()?;
        let minor = parts.next().map_or(Some(0), |p| p.parse().ok())?;
        let patch = parts.next().map_or(Some(0), |p| p.parse().ok())?;
        if parts.next().is_some() {
            return None;
        }
        Some(Self { major, minor, patch, pre })
    }

    /// This build's version.
    pub fn current() -> Self {
        Self::parse(env!("CARGO_PKG_VERSION")).expect("the package version is valid")
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Order {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| match (&self.pre, &other.pre) {
                (None, None) => Order::Equal,
                (None, Some(_)) => Order::Greater,
                (Some(_), None) => Order::Less,
                (Some(a), Some(b)) => pre_release::compare(a, b),
            })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Order> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Version {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Order::Equal
    }
}

impl Eq for Version {}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        match &self.pre {
            Some(p) => write!(f, "-{p}"),
            None => Ok(()),
        }
    }
}

/// The package name for this platform, `None` where there is none.
pub fn package_name() -> Option<&'static str> {
    package_for(std::env::consts::OS, std::env::consts::ARCH)
}

/// The package of a system and processor (`scripts/package-release.sh`); macOS has
/// one for each processor, not one universal program, so each download is half
/// the size.
fn package_for(os: &str, arch: &str) -> Option<&'static str> {
    match (os, arch) {
        ("windows", "x86_64") => Some("candela-windows-x64.zip"),
        ("linux", "x86_64") => Some("candela-linux-x64.zip"),
        ("macos", "aarch64") => Some("candela-macos-arm64.zip"),
        ("macos", "x86_64") => Some("candela-macos-x64.zip"),
        _ => None,
    }
}

/// A file attached to a release.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Asset {
    pub name: String,
    /// The API address, which serves the file itself with `Accept: application/octet-stream`.
    url: String,
    pub size: u64,
    /// `sha256:<hex>`, when GitHub has it.
    digest: Option<String>,
}

/// A release that can be installed.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Release {
    pub version: String,
    pub tag: String,
    pub name: String,
    /// The release notes (Markdown).
    pub notes: String,
    /// The release page.
    pub url: String,
    pub published_at: Option<String>,
    pub prerelease: bool,
    /// Size of this platform's package in bytes.
    pub size: u64,
    #[serde(skip)]
    package: Asset,
    #[serde(skip)]
    sums: Option<Asset>,
    /// `SHA256SUMS.minisig`, the signature of `sums`.
    #[serde(skip)]
    sig: Option<Asset>,
}

/// One release's notes, for the website's "What's new" (`GET /api/update/notes`).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ReleaseNotes {
    pub version: String,
    pub name: String,
    /// The release notes (Markdown).
    pub notes: String,
    /// The release page.
    pub url: String,
    pub published_at: Option<String>,
}

/// The notes of one release from `GET /repos/{repo}/releases/tags/{tag}`.
fn notes_of(r: &Value) -> Option<ReleaseNotes> {
    let tag = r.get("tag_name")?.as_str()?;
    let version = Version::parse(tag)?;
    let text = |k: &str| r.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let name = Some(text("name")).filter(|n| !n.trim().is_empty());
    Some(ReleaseNotes {
        version: version.to_string(),
        name: name.unwrap_or_else(|| tag.to_string()),
        notes: text("body"),
        url: text("html_url"),
        published_at: r.get("published_at").and_then(Value::as_str).map(str::to_string),
    })
}

/// Notes fetched for a version, and when.
type FetchedNotes = (Instant, Result<ReleaseNotes, String>);

/// How long a failed notes request is remembered, so a page that asks again and
/// again doesn't use up GitHub's 60 requests an hour.
const NOTES_RETRY: Duration = Duration::from_secs(60);
/// How many versions' notes are remembered: the website asks for one or two (this
/// version's, the one just installed), so more than that only takes memory. The
/// oldest answer goes first.
const NOTES_KEPT: usize = 8;
/// How many versions' notes GitHub is asked for within [`NOTES_WINDOW`]: the
/// website's one or two and a little room. Past that the answer is "later", so a
/// page (or a paired computer) asking for version after version can't use up
/// GitHub's allowance.
const NOTES_ASKS: usize = 3;
const NOTES_WINDOW: Duration = Duration::from_secs(60);
/// What a request past [`NOTES_ASKS`] is told (the API answers 429 with it).
pub const NOTES_LATER: &str = "GitHub was asked for release notes a moment ago; try again in a minute";

/// Whether GitHub may be asked now, given when it was asked lately; counts this
/// time when it may.
fn may_ask_notes(asked: &mut Vec<Instant>, now: Instant) -> bool {
    asked.retain(|at| now.saturating_duration_since(*at) < NOTES_WINDOW);
    if asked.len() >= NOTES_ASKS {
        return false;
    }
    asked.push(now);
    true
}

/// A version asked for by `GET /api/update/notes`: semver's characters only
/// (digits, letters, `.`, `-` and `+`) and not too long, since it goes into the
/// address of a GitHub request.
fn notes_version(v: &str) -> Option<Version> {
    let v = v.trim();
    let plain = v.len() <= 64 && v.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'+'));
    if plain { Version::parse(v) } else { None }
}

/// Remembers the notes found for `key`, forgetting the oldest answer when
/// [`NOTES_KEPT`] are remembered already.
fn remember_notes(notes: &mut HashMap<String, FetchedNotes>, key: String, found: FetchedNotes) {
    if !notes.contains_key(&key)
        && notes.len() >= NOTES_KEPT
        && let Some(oldest) = notes.iter().min_by_key(|(_, (at, _))| *at).map(|(k, _)| k.clone())
    {
        notes.remove(&oldest);
    }
    notes.insert(key, found);
}

/// The notes of `version` (this build's when `None`), from the release on GitHub,
/// remembered for the rest of the run (the last [`NOTES_KEPT`] versions asked
/// for). Asked for by the website after an update ("See what's new"), when the
/// release that was installed is no longer `available`.
pub fn release_notes(state: &AppState, version: Option<&str>) -> Result<ReleaseNotes, String> {
    release_notes_from(state, version, API)
}

fn release_notes_from(state: &AppState, version: Option<&str>, api: &str) -> Result<ReleaseNotes, String> {
    let version = match version {
        Some(v) => notes_version(v).ok_or_else(|| format!("`{v}` is not a version"))?,
        None => Version::current(),
    };
    let key = version.to_string();
    // The release found by the last check has them already.
    if let Some(r) = state.updates.status().available.filter(|r| r.version == key) {
        return Ok(ReleaseNotes {
            version: r.version,
            name: r.name,
            notes: r.notes,
            url: r.url,
            published_at: r.published_at,
        });
    }
    if let Some((at, found)) = lock(&state.updates.notes).get(&key)
        && (found.is_ok() || at.elapsed() < NOTES_RETRY)
    {
        return found.clone();
    }
    if !may_ask_notes(&mut lock(&state.updates.notes_asked), Instant::now()) {
        return Err(NOTES_LATER.to_string());
    }
    let cfg = lock(&state.config).updates.clone();
    let repo = state.updates.status().repo;
    let repo = if repo.trim().is_empty() { cfg.repo.clone() } else { repo };
    let found = Client::new(api).release_notes(&repo, &version);
    remember_notes(&mut lock(&state.updates.notes), key, (Instant::now(), found.clone()));
    found
}

pub(crate) fn asset(v: &Value) -> Option<Asset> {
    Some(Asset {
        name: v.get("name")?.as_str()?.to_string(),
        url: v.get("url")?.as_str()?.to_string(),
        size: v.get("size").and_then(Value::as_u64).unwrap_or(0),
        digest: v.get("digest").and_then(Value::as_str).map(str::to_string),
    })
}

/// The newest installable release in a list from `GET /repos/{repo}/releases`:
/// not a draft, one the channel takes, with this platform's package.
fn newest(list: &Value, package: &str, channel: Channel) -> Option<(Version, Release)> {
    releases(list, package, channel).max_by(|a, b| a.0.cmp(&b.0))
}

/// The installable releases in such a list, in its order.
fn releases(list: &Value, package: &str, channel: Channel) -> impl Iterator<Item = (Version, Release)> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter(|r| !r.get("draft").and_then(Value::as_bool).unwrap_or(false))
        .filter_map(move |r| {
            let pre = r.get("prerelease").and_then(Value::as_bool).unwrap_or(false);
            let tag = r.get("tag_name")?.as_str()?;
            let version = Version::parse(tag)?;
            if !channel.takes(&version, pre) {
                return None;
            }
            let assets: Vec<Asset> = r
                .get("assets")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(asset)
                .collect();
            let package = assets.iter().find(|a| a.name == package)?.clone();
            let text = |k: &str| r.get(k).and_then(Value::as_str).unwrap_or("").to_string();
            let name = Some(text("name")).filter(|n| !n.trim().is_empty());
            Some((
                version.clone(),
                Release {
                    version: version.to_string(),
                    tag: tag.to_string(),
                    name: name.unwrap_or_else(|| tag.to_string()),
                    notes: text("body"),
                    url: text("html_url"),
                    published_at: r.get("published_at").and_then(Value::as_str).map(str::to_string),
                    prerelease: pre,
                    size: package.size,
                    sums: assets.iter().find(|a| a.name == SUMS).cloned(),
                    sig: assets.iter().find(|a| a.name == signature::SIGNATURE).cloned(),
                    package,
                },
            ))
        })
}

/// The TLS crypto for HTTPS: rustls with ring. rustls 0.23.48 deprecates ring's
/// provider because it lacks post-quantum key exchange; that's fine here (update
/// packages are also checked against their SHA-256, and against the release key's
/// signature where the build has the key), and ring keeps the build free of the
/// CMake and NASM that aws-lc needs when cross-compiling for Windows.
#[allow(deprecated)]
pub fn crypto_provider() -> rustls::crypto::CryptoProvider {
    rustls::crypto::ring::default_provider()
}

/// The settings of Candela's HTTPS client, for updates and for the makers'
/// installers (`system/official.rs`): rustls with ring and the web PKI roots,
/// timeouts for slow links, HTTP errors as answers, Candela's user agent, and no
/// credentials on redirects.
pub(crate) fn agent_config() -> ureq::config::ConfigBuilder<ureq::typestate::AgentScope> {
    let crypto = Arc::new(crypto_provider());
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::Rustls)
        .root_certs(ureq::tls::RootCerts::WebPki)
        .unversioned_rustls_crypto_provider(crypto)
        .build();
    ureq::Agent::config_builder()
        .tls_config(tls)
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .timeout_recv_body(Some(Duration::from_secs(600)))
        .http_status_as_error(false)
        // GitHub sends downloads on to its file servers: never with credentials of
        // any kind (Candela sends none today; a caller that did must not leak them).
        .redirect_auth_headers(ureq::config::RedirectAuthHeaders::Never)
        .user_agent(format!("candela/{}", env!("CARGO_PKG_VERSION")))
}

/// The GitHub API, as anybody reads it: without an account, so GitHub allows
/// [`HOURLY`] requests an hour from one internet connection.
pub(crate) struct Client {
    agent: ureq::Agent,
    api: String,
}

/// How many requests an hour GitHub allows without an account, for the whole
/// internet connection (other programs and PCs behind it count too).
const HOURLY: u32 = 60;
/// The longest Candela waits on GitHub's word that its allowance is used up: it
/// comes back within the hour.
const LONGEST_LIMIT_S: u64 = 3600;

/// Until when (Unix seconds) GitHub said its allowance is used up, by API address.
/// No request goes there before: each would be refused and only push that time on.
static LIMITED: Mutex<BTreeMap<String, u64>> = Mutex::new(BTreeMap::new());

/// What a request is told while GitHub's allowance is used up: `wait_s` seconds more,
/// when GitHub said so.
fn used_up(status: Option<u16>, wait_s: Option<u64>) -> String {
    let status = status.map(|s| format!(" ({s})")).unwrap_or_default();
    let when = match wait_s.map(|s| s.div_ceil(60).max(1)) {
        Some(1) => "it works again in a minute".to_string(),
        Some(m) => format!("it works again in {m} minutes"),
        None => "try again later".to_string(),
    };
    format!(
        "GitHub allows only {HOURLY} requests an hour from one internet connection, and they are used up{status}: {when}"
    )
}

impl Client {
    pub(crate) fn new(api: &str) -> Self {
        Self {
            agent: agent_config().build().into(),
            api: api.trim_end_matches('/').to_string(),
        }
    }

    /// GETs `url`, an address on the API's own host (GitHub's download redirects
    /// are followed from there).
    fn get(&self, url: &str, accept: &str) -> Result<ureq::http::Response<ureq::Body>, String> {
        self.get_from(url, accept, 0)
    }

    /// [`get`](Self::get) from byte `from` on (`Range`), when it isn't 0. GitHub may
    /// answer with all of it (200), the rest (206) or "not there" (416, passed on).
    fn get_from(&self, url: &str, accept: &str, from: u64) -> Result<ureq::http::Response<ureq::Body>, String> {
        if !same_origin(url, &self.api) {
            return Err(format!("GitHub's answer pointed somewhere else ({url}), so it isn't followed"));
        }
        let now = now_s();
        if let Some(until) = lock(&LIMITED).get(&self.api).copied().filter(|u| *u > now) {
            return Err(used_up(None, Some(until - now)));
        }
        let mut req = self
            .agent
            .get(url)
            .header("Accept", accept)
            .header("X-GitHub-Api-Version", "2022-11-28");
        if from > 0 {
            req = req.header("Range", format!("bytes={from}-"));
        }
        let resp = req.call().map_err(|e| format!("{e}"))?;
        let status = resp.status().as_u16();
        match status {
            200..=299 => Ok(resp),
            416 if from > 0 => Ok(resp),
            403 | 429 => {
                let number = |name: &str| {
                    let v = resp.headers().get(name)?.to_str().ok()?;
                    v.trim().parse::<u64>().ok()
                };
                let after = number("retry-after");
                if status == 403 && after.is_none() && number("x-ratelimit-remaining") != Some(0) {
                    return Err(format!("GitHub refused the request ({status})"));
                }
                let now = now_s();
                let until = after
                    .map(|s| now.saturating_add(s))
                    .or_else(|| number("x-ratelimit-reset"))
                    .filter(|u| *u > now)
                    .map(|u| u.min(now + LONGEST_LIMIT_S));
                if let Some(u) = until {
                    lock(&LIMITED).insert(self.api.clone(), u);
                }
                Err(used_up(Some(status), until.map(|u| u - now)))
            }
            404 => Err("GitHub couldn't find the releases (404)".into()),
            _ => Err(format!("GitHub answered HTTP {status}")),
        }
    }

    /// The newest installable release of `repo`, if any: among the last
    /// [`FIRST_READ`], or the last [`LONGEST_READ`] when none of those is on the
    /// channel (a stable release behind many betas).
    fn latest(&self, repo: &str, package: &str, channel: Channel) -> Result<Option<Release>, String> {
        let first = self.release_list(repo, FIRST_READ)?;
        if let Some((_, r)) = newest(&first, package, channel) {
            return Ok(Some(r));
        }
        if first.as_array().map_or(0, Vec::len) < FIRST_READ {
            return Ok(None);
        }
        Ok(newest(&self.release_list(repo, LONGEST_READ)?, package, channel).map(|(_, r)| r))
    }

    /// The versions of `repo` the user can choose from, newest first: at least
    /// [`versions::OLDEST`], and signed in a build with a release `key`.
    fn choosable(&self, repo: &str, package: &str, channel: Channel, key: Option<&str>) -> Result<Vec<Release>, String> {
        let list = self.release_list(repo, LONGEST_READ)?;
        let mut found: Vec<_> = releases(&list, package, channel)
            .filter(|(v, r)| versions::reachable(v) && (key.is_none() || r.sig.is_some()))
            .collect();
        found.sort_by(|a, b| b.0.cmp(&a.0));
        Ok(found.into_iter().map(|(_, r)| r).collect())
    }

    /// The last `n` releases of `repo`, as GitHub lists them.
    pub(crate) fn release_list(&self, repo: &str, n: usize) -> Result<Value, String> {
        let url = format!("{}/repos/{}/releases?per_page={n}", self.api, repo.trim());
        self.get(&url, "application/vnd.github+json")?
            .into_body()
            .with_config()
            .limit(16 << 20)
            .read_json()
            .map_err(|e| format!("the release list could not be read: {e}"))
    }

    /// The notes of `version`'s release in `repo`: its tag is `v<version>`, or the
    /// version alone in repositories that tag that way.
    fn release_notes(&self, repo: &str, version: &Version) -> Result<ReleaseNotes, String> {
        let mut last = String::new();
        for tag in [format!("v{version}"), version.to_string()] {
            match self.tagged(repo, &tag) {
                Ok(v) => return notes_of(&v).ok_or_else(|| "the release could not be read".to_string()),
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    /// Downloads an asset into `to`, reporting progress (0..=1), through `part`: what
    /// is there of it already (a download that broke off) is gone on with, the rest
    /// asked for with `Range`. What broke off this time stays in `part` for the next
    /// try. `true`: it went on with an earlier part, so a checksum that doesn't match
    /// may be the part's fault.
    fn download(&self, a: &Asset, part: &Path, to: &Path, progress: &dyn Fn(f32)) -> Result<bool, String> {
        let had = fs::metadata(part).map_or(0, |m| m.len());
        let resp = self.get_from(&a.url, "application/octet-stream", had)?;
        let (from, total) = match resp.status().as_u16() {
            206 => match go_on_from(resp.headers().get("content-range").and_then(|v| v.to_str().ok()), had) {
                Some(total) => (had, total),
                None if had == 0 => return Err(format!("{}: GitHub sent a part that wasn't asked for", a.name)),
                None => {
                    // Another part than asked for: all of it, anew.
                    drop(resp);
                    let _ = fs::remove_file(part);
                    return self.download(a, part, to, progress);
                }
            },
            416 if had > 0 => {
                // The part is no beginning of this file: all of it, anew.
                drop(resp);
                let _ = fs::remove_file(part);
                return self.download(a, part, to, progress);
            }
            _ => (0, resp.body().content_length().unwrap_or(a.size)),
        };
        let total = total.max(1);
        if total > MAX_PACKAGE {
            return Err(format!("{} is too large ({total} bytes)", a.name));
        }
        if from > 0 {
            tracing::info!("update download: going on with {:?} after {from} of {total} bytes", a.name);
        }
        let mut reader = resp
            .into_body()
            .into_with_config()
            .limit(MAX_PACKAGE - from)
            .reader();
        let mut file = if from > 0 {
            fs::OpenOptions::new().append(true).open(part)
        } else {
            fs::File::create(part)
        }
        .map_err(|e| format!("{}: {e}", part.display()))?;
        let mut buf = vec![0u8; 64 << 10];
        let mut done = from;
        let broke = loop {
            let n = match reader.read(&mut buf) {
                Ok(0) => break None,
                Ok(n) => n,
                Err(e) => break Some(format!("download failed: {e}")),
            };
            file.write_all(&buf[..n]).map_err(|e| format!("{}: {e}", part.display()))?;
            done += n as u64;
            progress((done as f32 / total as f32).min(1.0));
        };
        file.sync_all().map_err(|e| format!("{}: {e}", part.display()))?;
        drop(file);
        if let Some(e) = broke {
            return Err(e);
        }
        fs::rename(part, to).map_err(|e| format!("{}: {e}", to.display()))?;
        Ok(from > 0)
    }

    /// A small text file of a release (at most `limit` bytes).
    fn text(&self, a: &Asset, limit: u64) -> Result<String, String> {
        self.get(&a.url, "application/octet-stream")?
            .into_body()
            .with_config()
            .limit(limit)
            .read_to_string()
            .map_err(|e| format!("{} could not be read: {e}", a.name))
    }

    /// A file of a release, in memory: at most `limit` bytes.
    pub(crate) fn bytes(&self, a: &Asset, limit: u64) -> Result<Vec<u8>, String> {
        self.get(&a.url, "application/octet-stream")?
            .into_body()
            .with_config()
            .limit(limit)
            .read_to_vec()
            .map_err(|e| format!("{} could not be read: {e}", a.name))
    }

    /// The release tagged `tag` in `repo`, as GitHub describes it.
    pub(crate) fn tagged(&self, repo: &str, tag: &str) -> Result<Value, String> {
        let url = format!("{}/repos/{}/releases/tags/{tag}", self.api, repo.trim());
        self.get(&url, "application/vnd.github+json")?
            .into_body()
            .with_config()
            .limit(1 << 20)
            .read_json()
            .map_err(|e| format!("the release could not be read: {e}"))
    }

    /// The expected SHA-256 (hex) of the release's package. With a release `key`
    /// it comes from `SHA256SUMS`, and only when the release's signature of that
    /// file is the key's (GitHub's own digest, if any, must agree); without one from
    /// GitHub's digest, else `SHA256SUMS`.
    fn expected_sha256(&self, r: &Release, key: Option<&str>) -> Result<String, String> {
        let digest = r
            .package
            .digest
            .as_deref()
            .and_then(|d| d.strip_prefix("sha256:"))
            .map(str::to_ascii_lowercase);
        if key.is_none()
            && let Some(hex) = digest
        {
            return Ok(hex);
        }
        let sums = r.sums.as_ref().ok_or_else(|| {
            format!("release {} has no checksum for {}, so it is not installed", r.tag, r.package.name)
        })?;
        let text = self.text(sums, 1 << 20)?;
        if let Some(key) = key {
            let sig = r.sig.as_ref().ok_or_else(|| {
                format!("release {} is not signed (no {}), so it is not installed", r.tag, signature::SIGNATURE)
            })?;
            signature::verify(key, text.as_bytes(), &self.text(sig, signature::MAX_SIGNATURE)?, &r.tag)?;
        }
        let hex = sha256_in_sums(&text, &r.package.name)
            .ok_or_else(|| format!("{SUMS} of {} has no line for {}", r.tag, r.package.name))?;
        if digest.as_ref().is_some_and(|d| *d != hex) {
            return Err(format!(
                "GitHub's checksum of {} doesn't match the signed {SUMS}, so it is not installed",
                r.package.name
            ));
        }
        Ok(hex)
    }
}

/// Whether `url` has the same scheme, host and port as `api`, with no user name in
/// it: the only addresses Candela asks GitHub's answers to send it to. (A prefix test would let
/// `https://api.github.com.example.net/` or `https://api.github.com@example.net/` pass.)
fn same_origin(url: &str, api: &str) -> bool {
    use ureq::http::Uri;
    let (Ok(u), Ok(a)) = (url.parse::<Uri>(), api.parse::<Uri>()) else {
        return false;
    };
    let plain = |x: &Uri| x.authority().is_some_and(|au| !au.as_str().contains('@'));
    let host = |x: &Uri| x.host().map(str::to_ascii_lowercase);
    plain(&u)
        && plain(&a)
        && u.scheme_str() == a.scheme_str()
        && host(&u) == host(&a)
        && u.port_u16() == a.port_u16()
}

/// The hash for `name` in a `sha256sum` listing (`<hex>  <name>` or `<hex> *<name>`).
fn sha256_in_sums(text: &str, name: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let (hash, file) = line.trim().split_once(char::is_whitespace)?;
        let file = file.trim().trim_start_matches('*');
        (file == name && hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit()))
            .then(|| hash.to_ascii_lowercase())
    })
}

fn sha256_file(path: &Path) -> io::Result<String> {
    let mut file = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut part = vec![0; 64 * 1024];
    loop {
        match file.read(&mut part) {
            Ok(0) => break,
            Ok(n) => hasher.update(&part[..n]),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

/// Unpacks a package into `dir` (emptied first) and lists its files as (name in the
/// program folder, unpacked path). Only plain file names are taken, so nothing
/// lands outside the program folder; one top folder in the package is skipped, and
/// so are `.old` names and the update journal's, which are the updater's own.
fn unpack(zip: &Path, dir: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    let _ = fs::remove_dir_all(dir);
    fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let file = fs::File::open(zip).map_err(|e| format!("{}: {e}", zip.display()))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| format!("not a valid package: {e}"))?;
    let mut files = Vec::new();
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| format!("not a valid package: {e}"))?;
        if entry.is_dir() {
            continue;
        }
        let Some(path) = entry.enclosed_name() else {
            continue;
        };
        let parts: Vec<String> = path
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect();
        let name = match parts.as_slice() {
            [name] | [_, name] => name.clone(),
            _ => continue,
        };
        if name.is_empty()
            || name.ends_with(".old")
            || journal::is_journal(&name)
            || files.iter().any(|(n, _)| *n == name)
        {
            continue;
        }
        let out = dir.join(&name);
        let mut f = fs::File::create(&out).map_err(|e| format!("{}: {e}", out.display()))?;
        io::copy(&mut entry, &mut f).map_err(|e| format!("{}: {e}", out.display()))?;
        #[cfg(unix)]
        if name == PROGRAM || name == "candelaw" {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&out, fs::Permissions::from_mode(0o755));
        }
        // On the disk before it is swapped in (see `durable.rs`).
        durable::sync_file(&f, &out).map_err(|e| format!("{}: {e}", out.display()))?;
        files.push((name, out));
    }
    if !files.iter().any(|(n, _)| n == PROGRAM) {
        return Err(format!("the package has no {PROGRAM}"));
    }
    Ok(files)
}

/// Before `candela update --install` installs over what earlier updates left: a
/// swap cut short is undone, an update still on trial counts as confirmed (this
/// install replaces it), the record of a failed version stays; then `*.old` files
/// and the download folder go. Files still in use stay until the next start. Fails
/// when a swap cut short can't be undone: its `.old` files are still needed.
fn cleanup(dir: &Path) -> Result<(), String> {
    let found = journal::load(dir);
    if let Some(j) = &found {
        match j.phase {
            Phase::Swapping => {
                journal::roll_back(dir, j)
                    .map_err(|e| format!("the update to {} that was cut short can't be undone: {e}", j.to))?;
                journal::remove(dir);
            }
            Phase::Trial { .. } => journal::remove(dir),
            Phase::RolledBack { .. } => {}
        }
    }
    trial::remove_leftovers(dir, found.as_ref());
    Ok(())
}

/// At the service's start, before anything else (after waiting for the version an
/// update replaced): finishes or undoes what an earlier update left in the program
/// folder, and starts this version's trial if it is on one (see `trial.rs`).
/// `false`: the old version was put back and runs instead (on Windows it waits for
/// this process to end), so this process must not run the service.
pub fn starting() -> bool {
    match program_dir() {
        Some(dir) => trial::starting(&dir, service_args()),
        None => true,
    }
}

/// This process's arguments without those the updater, `candelaw` and a start after
/// a cancelled shutdown add for one run.
pub(crate) fn service_args() -> Vec<OsString> {
    let mut args = Vec::new();
    let mut it = std::env::args_os().skip(1);
    while let Some(a) = it.next() {
        // What candelaw and a restart add for one run only, values included.
        if a == WAIT_PID_ARG || a == UPDATED_FROM_ARG || a == "--after-crash" {
            it.next();
            continue;
        }
        if a == crate::session_events::AFTER_CANCELLED_END_ARG {
            continue;
        }
        args.push(a);
    }
    args
}

/// `candela --restart-after-update PID ARGS...`: the helper that starts an update's
/// new version on Windows and watches its trial (see `trial.rs`). Returns the exit
/// code.
pub fn restart_helper() -> i32 {
    let args: Vec<OsString> = std::env::args_os().skip(2).collect();
    trial::helper(&args)
}

/// The folder the running program is in.
pub fn program_dir() -> Option<PathBuf> {
    std::env::current_exe().ok()?.parent().map(Path::to_path_buf)
}

/// Whether the version in the program folder is being tried after an update (its
/// journal says so): should it end before it answered, the old one is put back.
pub fn on_trial() -> bool {
    program_dir().is_some_and(|dir| trial::recorded(&dir))
}

/// Whether this process runs with administrator rights (Windows; elsewhere never).
fn elevated() -> bool {
    crate::winctl::is_admin() == Some(true)
}

/// What this process may do to its program folder, which decides where updates
/// come from and who installs them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Rights {
    /// It runs with administrator rights.
    elevated: bool,
    /// Changing the folder takes administrator rights it lacks: an installation for
    /// all users (`Program Files`) run without them.
    needs_admin: bool,
}

impl Rights {
    /// This process's rights over its program folder `dir`.
    fn probe(dir: &Path, elevated: bool) -> Self {
        Self {
            elevated,
            needs_admin: !elevated && write_refused(dir),
        }
    }

    /// Whether updates are installed with administrator rights: by this process, or
    /// by `candela update --install` run with them. Then only [`DEFAULT_REPO`] counts.
    fn repo_locked(self) -> bool {
        self.elevated || self.needs_admin
    }

    /// The repository to take updates from. `updates.repo` is in the user's settings
    /// file, which any program running as the user can change: while what it names
    /// would be installed with administrator rights, such a program could have its
    /// own releases run with them.
    fn repo(self, configured: &str) -> &str {
        if self.repo_locked() { DEFAULT_REPO } else { configured.trim() }
    }
}

/// Whether the system refuses this process a new file in `dir` (Windows: Program
/// Files, to a program without administrator rights). The file is deleted at once.
/// Other failures (a full disk, a missing folder) are left for the install to
/// report, since administrator rights wouldn't help with them.
fn write_refused(dir: &Path) -> bool {
    let probe = dir.join(PROBE);
    match fs::OpenOptions::new().write(true).create(true).truncate(true).open(&probe) {
        Ok(file) => {
            drop(file);
            let _ = fs::remove_file(&probe);
            false
        }
        Err(e) => e.kind() == io::ErrorKind::PermissionDenied,
    }
}

/// What `needs_admin` means for program folder `dir`, for people.
fn needs_admin_note(dir: &Path) -> String {
    if cfg!(windows) {
        format!(
            "Only administrators can change Candela's folder ({}), so updates aren't installed on \
             their own. Install with administrator rights; Windows asks first.",
            dir.display()
        )
    } else {
        format!(
            "Only root can change Candela's folder ({}), so updates aren't installed on their own. \
             Run `sudo {} update --install`.",
            dir.display(),
            dir.join(PROGRAM).display()
        )
    }
}

/// What the service does after it has shut down for an update.
#[derive(Clone, Debug)]
pub struct Restart {
    /// The new program, at the old one's path.
    pub exe: PathBuf,
    /// This process's arguments, without the updater's own.
    pub args: Vec<OsString>,
    /// The version being replaced.
    pub from: String,
    /// The version being installed, when it goes on trial (see `trial.rs`).
    to: Option<String>,
    /// The old program at the name the update moved it to (`candela.exe.old`),
    /// which on Windows starts the new version and watches its trial.
    #[cfg_attr(not(windows), allow(dead_code))]
    helper: Option<PathBuf>,
    /// After an update: the new run is told the version it replaced.
    updated: bool,
}

impl Restart {
    /// A restart of this process into the program at its own path, `exe`, after an
    /// update whose journal is `journal`.
    fn of_this_process(exe: PathBuf, journal: Option<&Journal>) -> Self {
        let dir = exe.parent().map(Path::to_path_buf).unwrap_or_default();
        let trial = journal.filter(|j| matches!(j.phase, Phase::Trial { .. }));
        Self {
            args: service_args(),
            from: env!("CARGO_PKG_VERSION").to_string(),
            to: trial.map(|j| j.to.clone()),
            helper: trial.and_then(|j| j.aside_of(PROGRAM)).map(|aside| dir.join(aside)),
            exe,
            updated: true,
        }
    }

    /// The same program started again, no update (the settings file can be read
    /// again: see `config/store.rs`).
    pub fn again() -> io::Result<Self> {
        Ok(Self {
            exe: std::env::current_exe()?,
            args: service_args(),
            from: env!("CARGO_PKG_VERSION").to_string(),
            to: None,
            helper: None,
            updated: false,
        })
    }

    /// Whether it starts an update's new version.
    pub fn is_update(&self) -> bool {
        self.updated
    }

    /// Starts the new version (call after the shutdown). On Linux this replaces the
    /// process and only returns on failure. If the new version can't be started,
    /// the old files go back and this version starts again instead.
    pub fn run(self) -> io::Result<()> {
        let Err(e) = self.start_new() else {
            return Ok(());
        };
        if let (Some(dir), Some(to)) = (self.exe.parent(), self.to.as_deref())
            && trial::start_failed(dir, to, &self.args, &e)
        {
            // Windows: the old version waits for this process to end.
            return Ok(());
        }
        Err(e)
    }

    fn start_new(&self) -> io::Result<()> {
        let mut cmd = std::process::Command::new(&self.exe);
        cmd.args(&self.args);
        if self.updated {
            cmd.arg(UPDATED_FROM_ARG).arg(&self.from);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // The login task runs the service without a window: keep it that way.
            let flags = if self.args.iter().any(|a| a == "--background") {
                // CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP
                0x0800_0000 | 0x0000_0200
            } else {
                0
            };
            // The old program waits for this process, starts the new one and
            // watches it; without it, the new one waits for this process itself.
            if let Some(helper) = &self.helper {
                let mut watch = std::process::Command::new(helper);
                watch.arg(RESTART_HELPER_ARG).arg(std::process::id().to_string()).args(&self.args);
                match watch.creation_flags(flags).spawn() {
                    Ok(_) => return Ok(()),
                    Err(e) => tracing::warn!("{} could not be started ({e}); starting the new version", helper.display()),
                }
            }
            cmd.arg(WAIT_PID_ARG).arg(std::process::id().to_string());
            cmd.creation_flags(flags).spawn().map(|_| ())
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            Err(cmd.exec())
        }
        #[cfg(not(any(windows, unix)))]
        {
            cmd.spawn().map(|_| ())
        }
    }
}

/// Waits up to `timeout` for process `pid` to end (the version an update replaced).
pub fn wait_for_exit(pid: u32, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    while process_alive(pid) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Whether process `pid` runs (Windows: it can be opened and hasn't ended).
#[cfg(windows)]
pub(crate) fn process_alive(pid: u32) -> bool {
    use windows::Win32::Foundation::{CloseHandle, WAIT_TIMEOUT};
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
    // SAFETY: plain Win32 calls on a handle owned here and closed before returning.
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) else {
            return false;
        };
        let alive = WaitForSingleObject(handle, 0) == WAIT_TIMEOUT;
        let _ = CloseHandle(handle);
        alive
    }
}

/// Whether process `pid` runs.
#[cfg(not(windows))]
pub(crate) fn process_alive(pid: u32) -> bool {
    Path::new(&format!("/proc/{pid}")).exists()
}

/// Where the updater is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateState {
    #[default]
    Idle,
    Checking,
    /// Asks the user in a window of its own whether to go back to an older version
    /// (see [`may_go_back`]).
    Confirming,
    Downloading,
    Installing,
    /// Installed; the service is restarting into the new version.
    Restarting,
}

/// What the website shows.
#[derive(Clone, Debug, Default, Serialize)]
pub struct UpdateStatus {
    pub current: String,
    pub state: UpdateState,
    /// The newest release found, when it is newer than this build.
    pub available: Option<Release>,
    /// The version being installed, `available` or one the user picked.
    pub installing: Option<String>,
    /// Download progress, 0..=1.
    pub progress: Option<f32>,
    pub error: Option<String>,
    /// Seconds since 1970 of the last finished check.
    pub checked_at: Option<u64>,
    /// The version this run replaced, right after an update.
    pub updated_from: Option<String>,
    /// The package this platform uses (`None`: updates aren't built for it).
    pub package: Option<&'static str>,
    /// The repository updates come from.
    pub repo: String,
    /// `repo` is [`DEFAULT_REPO`] whatever `updates.repo` says, because updates are
    /// installed with administrator rights (see [`Rights::repo`]).
    pub repo_locked: bool,
    /// Only administrators can change the program folder and this process isn't
    /// one: updates aren't installed on their own, only with administrator rights
    /// when asked (`POST /api/update/install_admin`).
    pub needs_admin: bool,
    /// What `needs_admin` means here, in a sentence for people.
    pub note: Option<String>,
    /// Downloads must carry the release key's signature (see `signature.rs`);
    /// `false`: this build has no key and only checks the published checksums.
    pub signed: bool,
    /// Without the key, a sentence for people that says so.
    pub signing_note: Option<&'static str>,
    /// The last update that didn't work, after which this version came back: not
    /// installed again on its own (`POST /api/update/install` still installs it).
    pub rolled_back: Option<RolledBack>,
    /// What the user decided about `available`: then no page points it out, and it
    /// isn't installed on its own.
    pub choice: Option<Choice>,
    /// The version the user went back from to this one.
    pub went_back_from: Option<String>,
}

/// An update that was put back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RolledBack {
    /// The version that didn't work.
    pub version: String,
    /// What happened, for people.
    pub reason: String,
    /// The settings of that version had been put back: the backup made just before, which
    /// holds those of this one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settings_backup: Option<String>,
}

/// Requests from the website.
#[derive(Default)]
struct Requests {
    check: bool,
    install: bool,
    /// Install with administrator rights (`POST /api/update/install_admin`).
    admin_install: bool,
    /// Install this version instead of the newest.
    wanted: Option<Wanted>,
}

/// A version the user picked from the list.
#[derive(Clone, Debug)]
pub struct Wanted {
    release: Release,
    /// Put the settings of the newest backup made with that version back, too.
    settings: bool,
}

/// Why an install with administrator rights can't start now.
#[derive(Debug, PartialEq, Eq)]
pub struct Refusal {
    /// The updater is checking or installing already (otherwise the install isn't
    /// needed, or not possible here).
    pub busy: bool,
    pub message: String,
}

/// The updater's shared state.
pub struct Updater {
    status: Mutex<UpdateStatus>,
    requests: Mutex<Requests>,
    wake: Condvar,
    /// Logged that `updates.repo` is ignored (once per run).
    told_repo: AtomicBool,
    /// Logged that installing needs administrator rights (once per run).
    told_admin: AtomicBool,
    /// Release notes asked for by version, and when ([`release_notes`]).
    notes: Mutex<HashMap<String, FetchedNotes>>,
    /// When GitHub was asked for notes lately ([`may_ask_notes`]).
    notes_asked: Mutex<Vec<Instant>>,
    /// The versions to choose from, as last asked for ([`choosable`]).
    listed: Mutex<Option<Listed>>,
    /// What the user decided about updates (`choice.rs`).
    choices: Mutex<Choices>,
}

/// The versions GitHub listed for a repository and channel, and when.
struct Listed {
    at: Instant,
    repo: String,
    channel: Channel,
    found: Result<Vec<Release>, String>,
}

impl Updater {
    pub fn new(updated_from: Option<String>) -> Self {
        Self {
            status: Mutex::new(UpdateStatus {
                current: env!("CARGO_PKG_VERSION").to_string(),
                updated_from,
                package: package_name(),
                repo: DEFAULT_REPO.to_string(),
                signed: signature::release_key().is_some(),
                signing_note: signature::release_key().is_none().then_some(signature::UNSIGNED_NOTE),
                ..Default::default()
            }),
            requests: Mutex::new(Requests::default()),
            wake: Condvar::new(),
            told_repo: AtomicBool::new(false),
            told_admin: AtomicBool::new(false),
            notes: Mutex::new(HashMap::new()),
            notes_asked: Mutex::new(Vec::new()),
            listed: Mutex::new(None),
            choices: Mutex::new(Choices::default()),
        }
    }

    pub fn status(&self) -> UpdateStatus {
        let mut st = lock(&self.status).clone();
        let choices = lock(&self.choices);
        st.choice = st.available.as_ref().and_then(|r| choices.about(&r.version, now_s()));
        st.went_back_from = choices.went_back.as_ref().map(|w| w.from.clone());
        if matches!(st.state, UpdateState::Idle | UpdateState::Checking) {
            st.installing = None;
        }
        st
    }

    /// Records the version this run replaced (from the restart's command line).
    pub fn set_updated_from(&self, from: Option<String>) {
        lock(&self.status).updated_from = from;
    }

    /// Asks the updater thread to check now.
    pub fn request_check(&self) {
        lock(&self.requests).check = true;
        self.wake.notify_all();
    }

    /// Asks the updater thread to install `wanted`, or else the release it found
    /// (checking first when it hasn't found one yet).
    pub fn request_install(&self, wanted: Option<Wanted>) {
        let mut r = lock(&self.requests);
        r.install = true;
        r.check |= wanted.is_none() && lock(&self.status).available.is_none();
        r.wanted = wanted;
        drop(r);
        self.wake.notify_all();
    }

    /// Asks the updater thread to install with administrator rights: on Windows
    /// only, for a program folder that needs them, while the updater is idle. The
    /// status says `installing` from now on.
    fn request_admin_install(&self, windows: bool, rights: Rights, wanted: Option<Wanted>) -> Result<(), Refusal> {
        let refuse = |busy, message: &str| {
            Err(Refusal {
                busy,
                message: message.to_string(),
            })
        };
        if !windows {
            return refuse(
                false,
                "installing with administrator rights is for Windows; elsewhere run \
                 `sudo candela update --install`",
            );
        }
        if !rights.needs_admin {
            return refuse(
                false,
                if rights.elevated {
                    "Candela runs with administrator rights already, so Install does it"
                } else {
                    "Candela can change its own folder, so Install does it"
                },
            );
        }
        let mut r = lock(&self.requests);
        let mut st = lock(&self.status);
        if r.admin_install || st.state != UpdateState::Idle {
            return refuse(true, "the updater is busy; try again when it is done");
        }
        r.admin_install = true;
        st.installing = match &wanted {
            Some(w) => Some(w.release.version.clone()),
            None => st.available.as_ref().map(|r| r.version.clone()),
        };
        r.wanted = wanted;
        st.state = UpdateState::Installing;
        st.progress = None;
        st.error = None;
        drop(st);
        drop(r);
        self.wake.notify_all();
        Ok(())
    }

    /// Puts `rights` into the status (where updates come from, whether installing
    /// needs administrator rights) and logs what they change, once per run.
    fn show_rights(&self, rights: Rights, configured: &str, dir: Option<&Path>) {
        let repo = rights.repo(configured);
        if repo != configured.trim() && !self.told_repo.swap(true, Ordering::Relaxed) {
            let why = if rights.elevated {
                "Candela runs with administrator rights"
            } else {
                "only administrators can change Candela's folder"
            };
            tracing::info!(
                "updates come from {repo:?}, not from updates.repo ({:?}) in the configuration file: {why}",
                configured.trim()
            );
        }
        let note = dir.filter(|_| rights.needs_admin).map(needs_admin_note);
        if let Some(n) = &note
            && !self.told_admin.swap(true, Ordering::Relaxed)
        {
            tracing::info!("updates: {n}");
        }
        self.set(|s| {
            s.repo = repo.to_string();
            s.repo_locked = rights.repo_locked();
            s.needs_admin = rights.needs_admin;
            s.note = note;
        });
    }

    fn set(&self, f: impl FnOnce(&mut UpdateStatus)) {
        f(&mut lock(&self.status));
    }

    /// Waits until a request arrives or `timeout` passes.
    fn wait(&self, timeout: Duration) -> Requests {
        let r = lock(&self.requests);
        let (mut r, _) = self
            .wake
            .wait_timeout_while(r, timeout, |r| !r.check && !r.install && !r.admin_install)
            .unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut *r)
    }
}

/// `POST /api/update/install_admin`: asks the updater thread to install `wanted`, or
/// else the newest release, with administrator rights (see
/// [`Updater::request_admin_install`]).
pub fn request_admin_install(state: &AppState, wanted: Option<Wanted>) -> Result<(), Refusal> {
    let rights = program_dir().map_or_else(Rights::default, |dir| Rights::probe(&dir, elevated()));
    state.updates.request_admin_install(cfg!(windows), rights, wanted)
}

/// How long a list of versions is used before GitHub is asked again, and how long a
/// failure to get one is remembered.
const LIST_KEPT: Duration = Duration::from_secs(600);

/// The versions the user can choose from, newest first; GitHub is asked at most every
/// [`LIST_KEPT`] (after a failure, [`NOTES_RETRY`]).
fn choosable(state: &AppState, api: &str, key: Option<&str>) -> Result<Vec<Release>, String> {
    let package = package_name().ok_or("updates aren't built for this platform")?;
    let cfg = lock(&state.config).updates.clone();
    let repo = state.updates.status().repo;
    // One asker at a time: the others get its answer.
    let mut listed = lock(&state.updates.listed);
    if let Some(l) = listed.as_ref().filter(|l| l.repo == repo && l.channel == cfg.channel)
        && l.at.elapsed() < if l.found.is_ok() { LIST_KEPT } else { NOTES_RETRY }
    {
        return l.found.clone();
    }
    let found = Client::new(api).choosable(&repo, package, cfg.channel, key);
    *listed = Some(Listed {
        at: Instant::now(),
        repo,
        channel: cfg.channel,
        found: found.clone(),
    });
    found
}

/// `GET /api/update/versions`: what the user can choose from, newest first.
pub fn version_list(state: &AppState) -> Result<Vec<versions::Entry>, String> {
    let backups = crate::setup::backups::list(&crate::setup::backups::dir(state)).unwrap_or_default();
    let entry = |r: Release| versions::Entry {
        older: Version::parse(&r.version).is_some_and(|v| v < Version::current()),
        problems: Version::parse(&r.version).map(|v| versions::problems(&v)).unwrap_or_default(),
        settings_from: backups.iter().find(|b| b.candela == r.version).map(|b| b.made_s),
        version: r.version,
        name: r.name,
        url: r.url,
        published_at: r.published_at,
        prerelease: r.prerelease,
        size: r.size,
    };
    Ok(choosable(state, API, signature::release_key())?.into_iter().map(entry).collect())
}

/// The version the user picked (`POST /api/update/install` with `{"version": ...}`),
/// if the list has it and it isn't this one.
pub fn wanted(state: &AppState, version: &str, settings: bool) -> Result<Wanted, String> {
    wanted_from(choosable(state, API, signature::release_key())?, version, settings)
}

fn wanted_from(list: Vec<Release>, version: &str, settings: bool) -> Result<Wanted, String> {
    let asked = Version::parse(version).ok_or_else(|| format!("`{version}` is not a version"))?;
    if asked == Version::current() {
        return Err(format!("Candela {asked} is the version running"));
    }
    list.into_iter()
        .find(|r| Version::parse(&r.version).as_ref() == Some(&asked))
        .map(|release| Wanted { release, settings })
        .ok_or_else(|| format!("Candela {asked} is not in the list of versions"))
}

/// What the website asks for with `POST /api/update/choice`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Decide {
    Later,
    Skip,
    /// Offer it again.
    Offer,
}

/// Keeps what the user decided about `version`, which must be the one available.
pub fn decide(state: &AppState, version: &str, what: Decide) -> Result<(), String> {
    let available = state.updates.status().available.map(|r| r.version);
    if available.as_deref() != Some(version) {
        return Err(format!("Candela {version} is not the version available"));
    }
    change_choices(state, |c| {
        c.later = None;
        c.skip = None;
        match what {
            Decide::Later => {
                c.later = Some(Later {
                    version: version.to_string(),
                    until: now_s() + choice::LATER_S,
                })
            }
            Decide::Skip => c.skip = Some(version.to_string()),
            Decide::Offer => {}
        }
    })
}

/// Changes the choices and keeps them on the disk; they count for this run even when
/// that fails.
fn change_choices(state: &AppState, f: impl FnOnce(&mut Choices)) -> Result<(), String> {
    let mut choices = lock(&state.updates.choices);
    f(&mut choices);
    choices.save(&state.config_path)
}

/// Switches installing on its own on or off, and keeps that.
fn set_auto_install(state: &AppState, on: bool) {
    lock(&state.config).updates.auto_install = on;
    state.save_config();
}

/// At the service's start: what the user decided in earlier runs.
fn load_choices(state: &AppState) {
    let mut choices = Choices::load(&state.config_path);
    let before = choices.clone();
    let auto_again = choices.starting(&Version::current());
    if auto_again {
        tracing::info!("updates: installed on their own again, as before going back to an older version");
        set_auto_install(state, true);
    }
    if choices != before
        && let Err(e) = choices.save(&state.config_path)
    {
        tracing::warn!("updates: {e}");
    }
    *lock(&state.updates.choices) = choices;
}

/// After the user's older version `to` was put in place, before the restart into it:
/// the settings it had, if asked for, and Candela stays on it. An older version
/// doesn't know of these choices, only of `auto_install`.
fn stay_on(state: &Arc<AppState>, to: &Release, settings: bool) {
    let auto = lock(&state.config).updates.auto_install;
    let settings_before = match settings.then(|| crate::setup::restore_made_with(state, &to.version)) {
        Some(Ok(before)) => before,
        Some(Err(e)) => {
            tracing::warn!("the settings of Candela {:?} could not be put back: {e}", to.version);
            None
        }
        None => None,
    };
    let kept = change_choices(state, |c| {
        let earlier = c.went_back.take();
        *c = Choices {
            went_back: Some(WentBack {
                from: env!("CARGO_PKG_VERSION").to_string(),
                to: to.version.clone(),
                auto: auto || earlier.is_some_and(|w| w.auto),
                settings_before,
            }),
            ..Choices::default()
        };
    });
    if let Err(e) = kept {
        tracing::warn!("updates: {e}");
    }
    set_auto_install(state, false);
}

pub(crate) fn now_s() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Whether a game is being played now (automatic installs wait for it to end).
/// Auto-profile rules count only through their process: a rule that applies
/// because of the time of day is no game.
pub(crate) fn game_running(state: &AppState) -> bool {
    lock(&state.profile).game || lock(&state.games).values().any(|g| g.status.running)
}

/// Whether an update may restart the service now by itself: not during a game, and
/// not while a device's firmware or flash is being written, which the restart
/// would cut off.
pub(crate) fn quiet_enough(state: &AppState) -> bool {
    !game_running(state) && !state.flash_busy()
}

/// What an install asked for gets while a device's firmware or flash is written.
const INSTALL_AFTER_FLASH: &str =
    "a device's firmware is being updated: install this update when that has finished";

/// Starts the updater thread.
pub fn spawn(state: Arc<AppState>) {
    let spawned = std::thread::Builder::new()
        .name("updates".into())
        .spawn(move || run(&state, API));
    if let Err(e) = spawned {
        tracing::warn!("updates: cannot start: {e}");
    }
}

fn run(state: &Arc<AppState>, api: &str) {
    load_choices(state);
    let dir = program_dir();
    // At start and before each check: where updates come from, and whether
    // installing needs administrator rights.
    let rights_now = || {
        let elevated = elevated();
        let rights = dir.as_deref().map_or(
            Rights {
                elevated,
                needs_admin: false,
            },
            |d| Rights::probe(d, elevated),
        );
        let configured = lock(&state.config).updates.repo.clone();
        state.updates.show_rights(rights, &configured, dir.as_deref());
        rights
    };
    let mut rights = rights_now();
    let mut next_check = Instant::now() + FIRST_CHECK;
    let mut failures = 0;
    // A version whose automatic install failed isn't tried again on its own, nor
    // one that was put back because it didn't work.
    let rolled_back = dir.as_deref().and_then(|d| rolled_back_here(state, d));
    let mut failed = rolled_back.as_ref().map(|r| r.version.clone());
    // A version whose download failed is tried again on its own later (see
    // `FETCH_AGAIN_AFTER`).
    let mut fetch_failed: Option<FetchFailed> = None;
    state.updates.set(|s| s.rolled_back = rolled_back);
    while !state.shutdown.load(Ordering::Relaxed) {
        let req = state.updates.wait(Duration::from_secs(1));
        if state.shutdown.load(Ordering::Relaxed) {
            break;
        }
        if (req.install || req.admin_install) && state.flash_busy() {
            // Installing restarts the service: not in the middle of that.
            state.updates.set(|s| s.error = Some(INSTALL_AFTER_FLASH.into()));
            continue;
        }
        if req.admin_install {
            let to = match &req.wanted {
                Some(w) => Some(w.release.version.clone()),
                None => state.updates.status().available.map(|r| r.version),
            };
            crate::setup::backups::before_update(state, to.as_deref());
            admin_install(state, dir.as_deref(), req.wanted.as_ref(), run_with_admin_rights);
            continue;
        }
        let cfg = lock(&state.config).updates.clone();
        if cfg.auto_install && lock(&state.updates.choices).went_back.is_some() {
            // Switched on again by the user: Candela no longer stays where it is.
            if let Err(e) = change_choices(state, |c| c.went_back = None) {
                tracing::warn!("updates: {e}");
            }
        }
        let due = cfg.check && Instant::now() >= next_check;
        if req.check || due || (req.install && req.wanted.is_none() && state.updates.status().available.is_none()) {
            rights = rights_now();
            if check(state, &cfg, rights.repo(&cfg.repo), api) {
                failures = 0;
                next_check = Instant::now() + CHECK_EVERY;
            } else {
                next_check = Instant::now() + retry_after(failures);
                failures += 1;
            }
        }
        let status = state.updates.status();
        let settings = req.wanted.as_ref().is_some_and(|w| w.settings);
        let Some(release) = req.wanted.map(|w| w.release).or(status.available) else {
            continue;
        };
        if trial::pending() {
            // This version hasn't answered yet since an update installed it.
            if req.install {
                state.updates.set(|s| {
                    s.error = Some("the last update is still being confirmed: try again in a minute".into())
                });
            }
            continue;
        }
        if rights.needs_admin {
            // Installing shows a Windows prompt: only when asked for that, never on
            // its own.
            if req.install {
                state.updates.set(|s| s.error = Some(INSTALL_NEEDS_ADMIN.into()));
            }
            continue;
        }
        let auto = installs_by_itself(state, &cfg)
            && status.choice.is_none()
            && failed.as_deref() != Some(release.version.as_str())
            && FetchFailed::allows(fetch_failed.as_ref(), &release.version, Instant::now())
            && quiet_enough(state);
        if !(req.install || auto) {
            continue;
        }
        if let Err(e) = may_go_back(state, rights, &release, confirm::go_back) {
            state.updates.set(|s| {
                s.state = UpdateState::Idle;
                s.error = Some(e);
            });
            continue;
        }
        if let Err(Failed { fetching, why: e }) = install(state, api, &release, settings) {
            tracing::warn!("update to {} failed: {e}", release.version);
            if fetching {
                let f = FetchFailed::after(fetch_failed.take(), &release.version, Instant::now());
                tracing::info!("the download of {} is tried again in {} s", release.version, (f.again - Instant::now()).as_secs());
                fetch_failed = Some(f);
            } else {
                failed = Some(release.version.clone());
            }
            state.updates.set(|s| {
                s.state = UpdateState::Idle;
                s.progress = None;
                s.error = Some(e);
            });
        }
    }
}

/// Whether a newer release is installed without being asked for: with the setting on,
/// and never in a demo, which changes nothing on the PC. It would replace the program
/// in the folder it was started from.
fn installs_by_itself(state: &AppState, cfg: &UpdateConfig) -> bool {
    cfg.auto_install && !state.overrides.demo(&lock(&state.config))
}

/// Whether `release` may be installed over this version. An older one, while this
/// process has administrator rights, only once the user said so in a window that
/// belongs to this process: any program running as the user can send the request, and
/// Windows keeps programs without the rights from pressing that window's buttons. So
/// none of them gets an older version, with faults mended since, to run with them.
/// `ask` shows the window; `None`: there is none here.
fn may_go_back(state: &AppState, rights: Rights, release: &Release, ask: impl FnOnce(&AppState, &str) -> Option<bool>) -> Result<(), String> {
    if is_newer(release) || !rights.elevated {
        return Ok(());
    }
    state.updates.set(|s| {
        s.state = UpdateState::Confirming;
        s.error = None;
    });
    match ask(state, &release.version) {
        Some(true) => Ok(()),
        Some(false) => Err("going back wasn't confirmed, so nothing was installed".into()),
        None => Err(format!(
            "this Candela runs with administrator rights, so an older version is installed from a terminal: \
             candela update --install --to {}",
            release.version
        )),
    }
}

/// The update the program folder's journal records as put back, when this is the
/// version it went back to.
fn rolled_back(dir: &Path) -> Option<RolledBack> {
    let j = journal::load(dir)?;
    match j.phase {
        Phase::RolledBack { reason } if Version::parse(&j.from) == Some(Version::current()) => Some(RolledBack {
            version: j.to,
            reason,
            settings_backup: None,
        }),
        _ => None,
    }
}

/// [`rolled_back`], with the backup made before going back to that version, if one was.
fn rolled_back_here(state: &AppState, dir: &Path) -> Option<RolledBack> {
    let mut r = rolled_back(dir)?;
    let choices = lock(&state.updates.choices);
    let before = choices.settings_before.as_ref().filter(|b| Version::parse(&b.version) == Version::parse(&r.version));
    r.settings_backup = before.map(|b| b.backup.clone());
    Some(r)
}

/// What `POST /api/update/install` gets while only administrators can change the
/// program folder.
const INSTALL_NEEDS_ADMIN: &str = "only administrators can change Candela's folder: install this update \
     with administrator rights (POST /api/update/install_admin)";

/// Whether `release` is newer than this build.
fn is_newer(release: &Release) -> bool {
    Version::parse(&release.version).is_some_and(|v| v > Version::current())
}

/// The total size in a `Content-Range` answer that goes on at byte `from`
/// (`bytes <from>-<last>/<total>`), else `None`.
fn go_on_from(range: Option<&str>, from: u64) -> Option<u64> {
    let (span, total) = range?.trim().strip_prefix("bytes ")?.split_once('/')?;
    let (start, last) = span.split_once('-')?;
    let (start, last, total) = (start.parse::<u64>().ok()?, last.parse::<u64>().ok()?, total.parse::<u64>().ok()?);
    (start == from && last >= start && last < total).then_some(total)
}

/// Where a download that broke off waits for the next try, in the download folder:
/// named by its checksum, so only the same file is gone on with.
fn part_of(staging: &Path, sha256: &str) -> Option<PathBuf> {
    (sha256.len() == 64 && sha256.bytes().all(|b| b.is_ascii_hexdigit())).then(|| staging.join(format!("{sha256}.part")))
}

/// Why an install failed: while getting the package (`fetching`: the network, a
/// download that broke off, a file that doesn't match its checksum), or after.
#[derive(Debug)]
pub(crate) struct Failed {
    pub fetching: bool,
    pub why: String,
}

impl Failed {
    fn fetching(why: String) -> Self {
        Self { fetching: true, why }
    }
}

impl From<String> for Failed {
    fn from(why: String) -> Self {
        Self { fetching: false, why }
    }
}

impl From<&str> for Failed {
    fn from(why: &str) -> Self {
        why.to_string().into()
    }
}

/// When a download that failed is tried again on its own, after each failure in a
/// row; then once a day.
const FETCH_AGAIN_AFTER: [Duration; 3] = [
    Duration::from_secs(3600),
    Duration::from_secs(6 * 3600),
    Duration::from_secs(24 * 3600),
];

/// When to try a download again on its own after `failures` in a row (1 or more).
fn fetch_again_after(failures: usize) -> Duration {
    FETCH_AGAIN_AFTER[failures.saturating_sub(1).min(FETCH_AGAIN_AFTER.len() - 1)]
}

/// A version whose download failed: how often in a row, and when it is tried again.
struct FetchFailed {
    version: String,
    failures: usize,
    again: Instant,
}

impl FetchFailed {
    /// After one more failure of `version`'s download at `now`.
    fn after(last: Option<Self>, version: &str, now: Instant) -> Self {
        let failures = last.filter(|l| l.version == version).map_or(0, |l| l.failures) + 1;
        Self { version: version.to_string(), failures, again: now + fetch_again_after(failures) }
    }

    /// Whether `version` may be fetched on its own at `now`.
    fn allows(this: Option<&Self>, version: &str, now: Instant) -> bool {
        this.is_none_or(|f| f.version != version || now >= f.again)
    }
}

/// When to try again after `failures` checks in a row failed before this one.
fn retry_after(failures: usize) -> Duration {
    RETRY_AFTER[failures.min(RETRY_AFTER.len() - 1)]
}

/// Looks for a newer release. `false` when the check failed (no network, GitHub
/// not answering); a platform without updates counts as checked.
fn check(state: &AppState, cfg: &UpdateConfig, repo: &str, api: &str) -> bool {
    let Some(package) = package_name() else {
        state.updates.set(|s| s.error = Some("updates aren't built for this platform".into()));
        return true;
    };
    // The error the last check left, so the same one isn't logged at every retry
    // (a repository that doesn't exist fails the same way each time).
    let before = state.updates.status().error;
    state.updates.set(|s| {
        s.state = UpdateState::Checking;
        s.error = None;
    });
    let client = Client::new(api);
    let result = client.latest(repo, package, cfg.channel);
    let ok = result.is_ok();
    state.updates.set(|s| {
        s.state = UpdateState::Idle;
        s.checked_at = Some(now_s());
        match result {
            Ok(found) => {
                s.available = found.filter(is_newer);
                if let Some(r) = &s.available {
                    tracing::info!("update available: {} ({:?})", r.version, r.url);
                }
            }
            Err(e) => {
                if before.as_deref() == Some(e.as_str()) {
                    tracing::debug!("update check failed again: {e}");
                } else {
                    tracing::info!("update check failed: {e}");
                }
                s.error = Some(e);
            }
        }
    });
    ok
}

/// How far [`install_into`] is, for a progress display.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    /// Downloading the package (0..=1).
    Download(f32),
    /// The download matches its checksum: unpacking it and swapping the files in.
    Install,
}

/// What a download must pass before its files are swapped in.
struct Checks<'a> {
    /// The release key its checksums must be signed with (`None`: none in this build).
    key: Option<&'a str>,
    /// Runs the unpacked program once: its path, and the version it must say it is.
    program: &'a dyn Fn(&Path, &str) -> Result<(), String>,
}

impl Checks<'static> {
    /// This build's checks: its release key, and `candela --version`.
    fn release() -> Self {
        Self {
            key: signature::release_key(),
            program: &runs,
        }
    }
}

/// Runs the unpacked `program --version` (for at most 30 s) and checks that it says
/// it is `version`, so a build that can't start on this PC (a system library it
/// needs is missing, the processor lacks an instruction it uses) never replaces one
/// that works.
fn runs(program: &Path, version: &str) -> Result<(), String> {
    use std::process::Stdio;
    let mut cmd = std::process::Command::new(program);
    cmd.arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let fail = |why: String| format!("Candela {version} doesn't start on this PC ({why}), so it was not installed");
    let mut child = cmd.spawn().map_err(|e| fail(e.to_string()))?;
    let deadline = Instant::now() + Duration::from_secs(30);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(50)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(fail("it didn't answer `--version` within 30 s".into()));
            }
            Err(e) => return Err(fail(e.to_string())),
        }
    };
    let mut out = String::new();
    if let Some(stdout) = child.stdout.take() {
        let _ = stdout.take(4096).read_to_string(&mut out);
    }
    let said = out.trim().strip_prefix("candela ").and_then(Version::parse);
    if !status.success() {
        return Err(fail(format!("`--version` ended with {status}")));
    }
    if said.is_none() || said != Version::parse(version) {
        return Err(fail(format!("it says it is {:?}", out.trim())));
    }
    Ok(())
}

/// Downloads `release`'s package into `<dir>/update/`, checks its SHA-256 (and the
/// signature of the checksums, see [`Checks`]), unpacks it, runs the new program
/// once and swaps its files into `dir`: the work the service's updater and `candela
/// update --install` share. Nothing is swapped in unless every check passed. The
/// download folder goes afterwards, whatever happened: in an installation for all
/// users, a service without administrator rights couldn't delete it later. Returns
/// the swap's journal, still in phase swapping. `keep_part`: a download that broke
/// off stays there for the next try (the service, which can delete it again; the
/// one-shot updater with administrator rights starts afresh anyway).
fn install_into(
    client: &Client,
    release: &Release,
    dir: &Path,
    progress: Option<&dyn Fn(Step)>,
    checks: &Checks,
    keep_part: bool,
) -> Result<Journal, Failed> {
    let staging = dir.join(STAGING);
    let result = fetch_and_swap(client, release, dir, &staging, progress.unwrap_or(&|_| {}), checks);
    match &result {
        // What broke off stays for the next try; the rest goes.
        Err(f) if f.fetching && keep_part => clear_but_parts(&staging),
        _ => {
            let _ = fs::remove_dir_all(&staging);
        }
    }
    result
}

/// Empties the download folder but for downloads that broke off (`*.part`).
fn clear_but_parts(staging: &Path) {
    let Ok(entries) = fs::read_dir(staging) else {
        return;
    };
    for e in entries.flatten() {
        let path = e.path();
        if path.extension().is_some_and(|x| x == "part") && e.file_type().is_ok_and(|t| t.is_file()) {
            continue;
        }
        let _ = if e.file_type().is_ok_and(|t| t.is_dir()) { fs::remove_dir_all(&path) } else { fs::remove_file(&path) };
    }
    // Empty: it goes too.
    let _ = fs::remove_dir(staging);
}

fn fetch_and_swap(
    client: &Client,
    release: &Release,
    dir: &Path,
    staging: &Path,
    progress: &dyn Fn(Step),
    checks: &Checks,
) -> Result<Journal, Failed> {
    fs::create_dir_all(staging).map_err(|e| {
        format!(
            "Candela can't write to its folder {} ({e}): move it to a folder you own, or run \
             it as administrator",
            dir.display()
        )
    })?;
    progress(Step::Download(0.0));
    let zip = staging.join(&release.package.name);
    let expected = client.expected_sha256(release, checks.key).map_err(Failed::fetching)?;
    let part = part_of(staging, &expected).unwrap_or_else(|| staging.join("package.part"));
    // A part of another file (an older version) is of no more use.
    if let Ok(entries) = fs::read_dir(staging) {
        for e in entries.flatten() {
            if e.path().extension().is_some_and(|x| x == "part") && e.path() != part {
                let _ = fs::remove_file(e.path());
            }
        }
    }
    let fetch = || -> Result<(bool, String), Failed> {
        let continued = client.download(&release.package, &part, &zip, &|p| progress(Step::Download(p))).map_err(Failed::fetching)?;
        let got = sha256_file(&zip).map_err(|e| Failed::fetching(format!("{}: {e}", zip.display())))?;
        Ok((continued, got))
    };
    let (continued, mut got) = fetch()?;
    if got != expected && continued {
        // The checksum stays the judge: the part may have been the fault, so all of it anew.
        tracing::info!("update download: what was gone on with doesn't match its checksum, so it is fetched whole");
        let _ = fs::remove_file(&zip);
        let _ = fs::remove_file(&part);
        got = fetch()?.1;
    }
    if got != expected {
        let _ = fs::remove_file(&zip);
        return Err(Failed::fetching(format!("the download's SHA-256 does not match ({got}), so it was not installed")));
    }
    progress(Step::Install);
    let files = unpack(&zip, &staging.join("files"))?;
    if let Some((_, program)) = files.iter().find(|(n, _)| n == PROGRAM) {
        (checks.program)(program, &release.version)?;
    }
    let journal = journal::swap_in(&files, dir, env!("CARGO_PKG_VERSION"), &release.version)?;
    // The uninstaller deletes the files this list names (and nothing else), so a
    // file an update adds goes with Candela too. Without the list it still knows the
    // package's files of its own version: the safe direction, so only logged.
    if let Err(e) = crate::installed_files::record(dir, files.iter().map(|(n, _)| n.as_str()), candela_games::files::write) {
        tracing::warn!("the list of Candela's files in {}: {e}", dir.display());
    }
    Ok(journal)
}

/// Installs `release` into this program's folder, then has the service restart into
/// it, on trial: the old files stay until the new version answers (see `trial.rs`).
/// `settings`: with the settings an older version had.
fn install(state: &Arc<AppState>, api: &str, release: &Release, settings: bool) -> Result<(), Failed> {
    let dir = program_dir().ok_or("the program folder is unknown")?;
    // A backup of the whole setup first, in the backups folder beside the config.
    crate::setup::backups::before_update(state, Some(&release.version));
    let client = Client::new(api);
    let progress = |step: Step| {
        state.updates.set(|s| match step {
            Step::Download(p) => {
                s.state = UpdateState::Downloading;
                s.installing = Some(release.version.clone());
                s.progress = Some(p);
                s.error = None;
            }
            Step::Install => {
                s.state = UpdateState::Installing;
                s.progress = None;
            }
        });
    };
    let mut j = install_into(&client, release, &dir, Some(&progress), &Checks::release(), true)?;
    j.phase = Phase::Trial { starts: 0 };
    if let Err(e) = journal::save(&dir, &j) {
        // Without the journal a failing new version couldn't be put back.
        let undone = journal::roll_back(&dir, &j).map(|()| journal::remove(&dir));
        return Err(format!(
            "the update could not be written down ({e}), so it was {}",
            if undone.is_ok() { "undone" } else { "left for the next start to undo" }
        )
        .into());
    }
    tracing::info!("installed {}; restarting", release.version);
    if !is_newer(release) {
        stay_on(state, release, settings);
    }
    restart(state, &dir);
    Ok(())
}

/// After new files were swapped into `dir`: the service shuts down as usual, and the
/// new version starts in its place the way this one was started ([`Restart`]).
fn restart(state: &AppState, dir: &Path) {
    state.updates.set(|s| {
        s.state = UpdateState::Restarting;
        s.progress = None;
        s.error = None;
    });
    let journal = journal::load(dir);
    *lock(&state.restart) = Some(Restart::of_this_process(dir.join(PROGRAM), journal.as_ref()));
    state.shutdown.store(true, Ordering::SeqCst);
    state.shutdown_notify.notify_waiters();
    state.stop.notify_one();
}

/// How a program run with administrator rights ended. (Elsewhere than on Windows,
/// only the tests make the other answers.)
#[derive(Debug)]
#[cfg_attr(not(windows), allow(dead_code))]
enum Ran {
    Exited(u32),
    /// The Windows prompt was declined.
    Declined,
    /// It couldn't be started.
    Failed(String),
}

/// Runs `exe args` with administrator rights (Windows asks first) and waits for it.
fn run_with_admin_rights(exe: &Path, args: &str) -> Ran {
    #[cfg(windows)]
    {
        match crate::winctl::run_elevated(exe, args) {
            Ok(code) => Ran::Exited(code),
            Err(crate::winctl::Elevated::Declined) => Ran::Declined,
            Err(crate::winctl::Elevated::Failed(e)) => Ran::Failed(e),
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (exe, args);
        Ran::Failed("administrator rights are asked for this way on Windows only".into())
    }
}

/// The arguments of `candela update --install` run with administrator rights: with
/// the service's settings file (repository, channel), which the prompt's account
/// wouldn't find by itself when it is another one (an administrator answering for
/// a standard user). `to`: a version the user picked.
fn admin_install_args(config: &Path, to: Option<&str>) -> String {
    let to = to.map(|v| format!(" --to {}", windows_arg(v))).unwrap_or_default();
    format!("update --install{to} --config {}", windows_arg(&config.to_string_lossy()))
}

/// `arg` quoted for a Windows command line, so that the program reads it back as one
/// argument: backslashes count only before a quote, where they are doubled.
fn windows_arg(arg: &str) -> String {
    let mut out = String::from('"');
    let mut backslashes = 0;
    for c in arg.chars() {
        match c {
            '\\' => backslashes += 1,
            '"' => {
                out.extend(std::iter::repeat_n('\\', backslashes * 2 + 1));
                out.push('"');
                backslashes = 0;
            }
            _ => {
                out.extend(std::iter::repeat_n('\\', backslashes));
                out.push(c);
                backslashes = 0;
            }
        }
    }
    out.extend(std::iter::repeat_n('\\', backslashes * 2));
    out.push('"');
    out
}

/// Installs `wanted`, or else the newest release, with administrator rights, on the
/// updater thread:
/// `<dir>/candela.exe update --install` runs through `run` (Windows asks first).
/// Installed: the service restarts into the new version as after its own install.
/// Declined: the update stays available, with a message.
fn admin_install(state: &Arc<AppState>, dir: Option<&Path>, wanted: Option<&Wanted>, run: impl FnOnce(&Path, &str) -> Ran) {
    let Some(dir) = dir else {
        state.updates.set(|s| {
            s.state = UpdateState::Idle;
            s.error = Some("the program folder is unknown".into());
        });
        return;
    };
    state.updates.set(|s| {
        s.state = UpdateState::Installing;
        s.progress = None;
        s.error = None;
    });
    // File times can lag the clock a little; the run itself takes longer than that.
    let started = SystemTime::now()
        .checked_sub(Duration::from_secs(2))
        .unwrap_or(UNIX_EPOCH);
    // The run starts in the program folder, so a relative path would point elsewhere.
    let config = std::path::absolute(&state.config_path).unwrap_or_else(|_| state.config_path.clone());
    let args = admin_install_args(&config, wanted.map(|w| w.release.version.as_str()));
    let error = match run(&dir.join(PROGRAM), &args) {
        Ran::Exited(0) => {
            tracing::info!("update installed with administrator rights; restarting");
            if let Some(w) = wanted.filter(|w| !is_newer(&w.release)) {
                stay_on(state, &w.release, w.settings);
            }
            restart(state, dir);
            return;
        }
        Ran::Exited(code) if i32::try_from(code) == Ok(EXIT_UP_TO_DATE) => {
            // Nothing newer after all: the release went away since the check.
            state.updates.set(|s| {
                s.state = UpdateState::Idle;
                s.available = None;
                s.checked_at = Some(now_s());
            });
            return;
        }
        Ran::Declined => {
            "Windows asked for administrator rights and they were declined, so nothing was installed"
                .to_string()
        }
        Ran::Exited(code) => left_error(dir, started)
            .unwrap_or_else(|| format!("installing with administrator rights failed (exit code {code})")),
        Ran::Failed(e) => format!("installing with administrator rights could not start: {e}"),
    };
    tracing::warn!("update with administrator rights: {error}");
    state.updates.set(|s| {
        s.state = UpdateState::Idle;
        s.error = Some(error);
    });
}

/// Leaves why `candela update --install` failed in `dir`'s download folder, for the
/// service that ran it with administrator rights (it can't see the output).
fn leave_error(dir: &Path, error: &str) {
    let staging = dir.join(STAGING);
    if fs::create_dir_all(&staging).is_ok() {
        let _ = fs::write(staging.join(ERROR_FILE), error);
    }
}

/// Why a `candela update --install` started after `since` failed, if it left that in
/// `dir` (a folder only administrators can change, so the run with their rights
/// wrote it).
fn left_error(dir: &Path, since: SystemTime) -> Option<String> {
    let path = dir.join(STAGING).join(ERROR_FILE);
    if fs::metadata(&path).and_then(|m| m.modified()).ok()? < since {
        return None;
    }
    let mut text = Vec::new();
    fs::File::open(&path).ok()?.take(4096).read_to_end(&mut text).ok()?;
    Some(String::from_utf8_lossy(&text).trim().to_string()).filter(|t| !t.is_empty())
}

/// What `candela update` was asked to do.
#[derive(Debug, PartialEq, Eq)]
enum Command {
    /// Look for a newer version, or for version `to`; with `install`, install it.
    Run { install: bool, to: Option<String>, config: Option<PathBuf> },
    Help,
}

const COMMAND_USAGE: &str = "\
Usage: candela update [--install] [--to VERSION] [--config PATH]

Looks for a newer version of Candela in its GitHub releases (with administrator
rights: in Candela's own repository, whatever the settings say). Nothing is
started or restarted.

Options:
  --install       Also download it, check its SHA-256 (and its signature, in
                  builds with the release key) and that it starts, and put it
                  into this program's folder; the service uses it from its
                  next start
  --to VERSION    This version instead of the newest, also an older one (at
                  least 0.1.18). Turn off \"Install automatically\" in Settings
                  before going back, or Candela updates itself again
  --config PATH   Configuration file with the update settings (repository,
                  channel) (default: <config dir>/candela/config.json)

Exit code: 0 the version was found (and installed), 3 already up to date,
1 failed, 2 wrong arguments.
";

/// Reads `candela update`'s arguments (those after `update`).
fn parse_command(args: &[String]) -> Result<Command, String> {
    let mut install = false;
    let mut to = None;
    let mut config = None;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--install" => install = true,
            "--to" => to = Some(it.next().ok_or("--to needs a version")?.clone()),
            "--config" => config = Some(PathBuf::from(it.next().ok_or("--config needs a value")?)),
            "-h" | "--help" => return Ok(Command::Help),
            other => return Err(format!("unknown option {other}")),
        }
    }
    Ok(Command::Run { install, to, config })
}

/// `candela update [--install] [--to VERSION] [--config PATH]`: looks for a newer release and with
/// `--install` installs it into this program's folder as the service's updater
/// would, without starting or restarting anything. Prints one line (an error on
/// stderr) and returns the exit code.
pub fn command(args: &[String]) -> i32 {
    let (install, to, config) = match parse_command(args) {
        Ok(Command::Run { install, to, config }) => (install, to, config),
        Ok(Command::Help) => {
            print!("{COMMAND_USAGE}");
            return 0;
        }
        Err(e) => {
            eprintln!("error: {e}\n\n{COMMAND_USAGE}");
            return EXIT_USAGE;
        }
    };
    let Some(dir) = program_dir() else {
        eprintln!("error: the program folder is unknown");
        return EXIT_FAILED;
    };
    let result = load_settings(config.as_deref())
        .and_then(|cfg| one_shot(&cfg, &dir, Rights::probe(&dir, elevated()), API, install, to.as_deref(), &Checks::release()));
    match result {
        Ok(outcome) => {
            println!("{}", outcome.line(&dir));
            outcome.exit_code()
        }
        Err(e) => {
            if install && cfg!(windows) {
                leave_error(&dir, &e);
            }
            eprintln!("error: {e}");
            EXIT_FAILED
        }
    }
}

/// The update settings from the configuration file, found the way the service finds
/// it: `--config`, else the default path.
fn load_settings(path: Option<&Path>) -> Result<UpdateConfig, String> {
    let path = path.map_or_else(Config::default_path, Path::to_path_buf);
    if path.exists() && !path.is_file() {
        return Err(format!("{} is not a configuration file", path.display()));
    }
    Config::load(&path).map(|c| c.updates).map_err(|e| format!("{e:#}"))
}

/// What `candela update` found or did.
#[derive(Debug)]
enum Outcome {
    /// Nothing in `repo` is newer than this build.
    UpToDate { repo: String },
    /// `release` is newer or the one asked for (and installing it wasn't).
    Available { release: Release, repo: String },
    /// `release` was installed into the program folder.
    Installed { release: Release, repo: String },
}

impl Outcome {
    /// The line `candela update` prints.
    fn line(&self, dir: &Path) -> String {
        let current = env!("CARGO_PKG_VERSION");
        match self {
            Self::UpToDate { repo } => format!("Candela {current} is up to date (nothing newer in {repo})"),
            Self::Available { release, repo } => format!(
                "Candela {} is available from {repo} (this is {current}); `candela update --install` \
                 installs it",
                release.version
            ),
            Self::Installed { release, repo } => format!(
                "Candela {} from {repo} is installed in {} (was {current}); it runs from Candela's \
                 next start",
                release.version,
                dir.display()
            ),
        }
    }

    fn exit_code(&self) -> i32 {
        match self {
            Self::UpToDate { .. } => EXIT_UP_TO_DATE,
            Self::Available { .. } | Self::Installed { .. } => 0,
        }
    }
}

/// `candela update`'s work: the newest release of the repository `rights` allow, if
/// newer than this build, or version `to`; installed into `dir` when `install`.
fn one_shot(
    cfg: &UpdateConfig,
    dir: &Path,
    rights: Rights,
    api: &str,
    install: bool,
    to: Option<&str>,
    checks: &Checks,
) -> Result<Outcome, String> {
    if install && rights.needs_admin {
        return Err(if cfg!(windows) {
            format!("only administrators can change {}: run this again as administrator", dir.display())
        } else {
            format!("only root can change {}: run this again with sudo", dir.display())
        });
    }
    let package = package_name().ok_or("updates aren't built for this platform")?;
    let repo = rights.repo(&cfg.repo).to_string();
    let client = Client::new(api);
    let found = match to {
        // Whatever the channel: it was asked for by name.
        Some(v) => Some(wanted_from(client.choosable(&repo, package, Channel::Beta, checks.key)?, v, false)?.release),
        None => client.latest(&repo, package, cfg.channel)?.filter(is_newer),
    };
    let Some(release) = found else {
        return Ok(Outcome::UpToDate { repo });
    };
    if !install {
        return Ok(Outcome::Available { release, repo });
    }
    // Earlier updates' leftovers: in an installation for all users, a service
    // without administrator rights can't delete them.
    cleanup(dir)?;
    install_into(&client, &release, dir, None, checks, false).map_err(|f| f.why)?;
    // No trial: the service that runs next may lack the rights to put files back
    // (an installation for all users), so the journal only covered the swap.
    journal::remove(dir);
    // Gone on the disk too: after a power cut the journal would undo this install.
    let _ = durable::sync_dir(dir);
    // Installed apps: this run is still the old version, so name the new one. In an
    // installation for all users only this elevated run can change that entry.
    #[cfg(windows)]
    {
        crate::winctl::refresh_installed_version(&release.version);
        crate::desktop::remove_old_game_log_entries();
    }
    Ok(Outcome::Installed { release, repo })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("candela-update-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn versions_compare_like_semver() {
        let v = |s: &str| Version::parse(s).unwrap();
        assert!(v("v0.2.0") > v("0.1.9"));
        assert!(v("1.0") == v("1.0.0"));
        assert!(v("0.2.0") > v("0.2.0-beta.1"), "a release beats its pre-release");
        assert!(v("0.2.0-rc.2") > v("0.2.0-rc.1"));
        assert!(v("0.10.0") > v("0.9.9"));
        assert_eq!(v("V1.2.3+build.7").to_string(), "1.2.3");
        for bad in ["", "v", "1.2.3.4", "x.1", "1.2-"] {
            assert!(Version::parse(bad).is_none(), "{bad}");
        }
        assert_eq!(Version::current().to_string(), env!("CARGO_PKG_VERSION"));
    }

    #[test]
    fn pre_releases_compare_part_by_part() {
        let v = |s: &str| Version::parse(s).unwrap();
        assert!(v("0.2.0-rc.10") > v("0.2.0-rc.9"), "numbers as numbers");
        assert!(v("1.0.0-beta.11") > v("1.0.0-beta.2"));
        // semver.org's own example, in order.
        let order = [
            "1.0.0-alpha",
            "1.0.0-alpha.1",
            "1.0.0-alpha.beta",
            "1.0.0-beta",
            "1.0.0-beta.2",
            "1.0.0-beta.11",
            "1.0.0-rc.1",
            "1.0.0",
        ];
        for pair in order.windows(2) {
            assert!(v(pair[0]) < v(pair[1]), "{} < {}", pair[0], pair[1]);
            assert!(v(pair[1]) > v(pair[0]));
        }
        assert_eq!(v("1.0.0-rc.1").cmp(&v("v1.0.0-rc.1+build.5")), Order::Equal, "build metadata doesn't count");
        assert!(v("1.0.0-rc.1") == v("1.0.0-rc.1"));
        assert!(v("1.0.0-1") < v("1.0.0-a"), "numbers before words");
        assert!(v("1.0.0-99999999999999999999") > v("1.0.0-1"), "too big for a number: compared as a word");
    }

    fn release(tag: &str, draft: bool, pre: bool, assets: &[&str]) -> Value {
        json!({
            "tag_name": tag, "name": format!("Candela {tag}"), "body": "notes", "draft": draft,
            "prerelease": pre, "html_url": format!("https://github.com/o/r/releases/tag/{tag}"),
            "published_at": "2026-12-08T18:00:00Z",
            "assets": assets.iter().enumerate().map(|(i, n)| json!({
                "name": n, "size": 1000 + i, "url": format!("https://api.github.com/repos/o/r/releases/assets/{i}"),
                "digest": if *n == SUMS { Value::Null } else { json!("sha256:ABCD") },
            })).collect::<Vec<_>>(),
        })
    }

    #[test]
    fn the_newest_installable_release_is_chosen() {
        let pkg = "candela-windows-x64.zip";
        let list = json!([
            release("v0.3.0", true, false, &[pkg]),
            release("v0.2.1-beta.1", false, true, &[pkg]),
            release("v0.2.0", false, false, &[pkg, SUMS]),
            release("v0.1.5", false, false, &["candela-linux-x64.zip"]),
            release("not-a-version", false, false, &[pkg]),
        ]);
        let (v, r) = newest(&list, pkg, Channel::Stable).unwrap();
        assert_eq!(v.to_string(), "0.2.0", "no drafts, no pre-releases");
        assert_eq!(r.name, "Candela v0.2.0");
        assert_eq!(r.package.digest.as_deref(), Some("sha256:ABCD"));
        assert_eq!(r.sums.as_ref().unwrap().name, SUMS);
        assert_eq!(newest(&list, pkg, Channel::Beta).unwrap().0.to_string(), "0.2.1-beta.1");
        assert!(newest(&list, "candela-macos-arm64.zip", Channel::Stable).is_none());
        assert!(newest(&json!({"message": "Not Found"}), pkg, Channel::Stable).is_none());
    }

    #[test]
    fn no_channel_takes_old_nightlies() {
        let pkg = "candela-windows-x64.zip";
        let list = json!([
            release("v0.2.1-nightly.20261212", false, true, &[pkg]),
            release("v0.2.1-beta.1", false, true, &[pkg]),
            release("v0.2.0", false, false, &[pkg]),
        ]);
        let pick = |c| newest(&list, pkg, c).unwrap().0.to_string();
        assert_eq!(pick(Channel::Stable), "0.2.0");
        assert_eq!(pick(Channel::Beta), "0.2.1-beta.1");
        // A nightly someone forgot to mark as a pre-release stays off the stable channel.
        let unmarked = json!([release("v0.2.1-nightly.20261212", false, false, &[pkg]), release("v0.2.0", false, false, &[pkg])]);
        assert_eq!(newest(&unmarked, pkg, Channel::Stable).unwrap().0.to_string(), "0.2.0");
        // The release comes after its nightlies, and the next night's after the last.
        let v = |s| Version::parse(s).unwrap();
        assert!(v("0.2.1-nightly.20261212") < v("0.2.1"));
        assert!(v("0.2.1-nightly.20261212") < v("0.2.1-nightly.20261213"));
        assert!(v("0.2.0") < v("0.2.1-nightly.20261212"));
    }

    #[test]
    fn only_addresses_on_the_api_host_are_asked() {
        let api = "https://api.github.com";
        assert!(same_origin("https://api.github.com/repos/o/r/releases/assets/1", api));
        assert!(same_origin("https://API.github.com/repos/o/r", api));
        for other in [
            "https://api.github.com.example.net/repos/o/r",
            "https://api.github.com@example.net/repos/o/r",
            "https://user@api.github.com/repos/o/r",
            "http://api.github.com/repos/o/r",
            "https://api.github.com:8443/repos/o/r",
            "https://objects.githubusercontent.com/github-production-release-asset/1",
            "not a url",
        ] {
            assert!(!same_origin(other, api), "{other}");
        }
    }

    #[test]
    fn checksums_are_found_by_file_name() {
        let h = "a".repeat(64);
        let sums = format!("{h}  candela-windows-x64.zip\n{}  *candela.exe\n", "b".repeat(64));
        assert_eq!(sha256_in_sums(&sums, "candela-windows-x64.zip"), Some(h));
        assert_eq!(sha256_in_sums(&sums, "candela.exe"), Some("b".repeat(64)));
        assert_eq!(sha256_in_sums(&sums, "other.zip"), None);
        assert_eq!(sha256_in_sums("short  candela.exe", "candela.exe"), None);
    }

    /// A zip package with `files` (name, contents).
    fn package(path: &Path, files: &[(&str, &[u8])]) {
        let mut z = zip::ZipWriter::new(fs::File::create(path).unwrap());
        for (name, data) in files {
            z.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(data).unwrap();
        }
        z.finish().unwrap();
    }

    #[test]
    fn a_package_unpacks_only_plain_file_names() {
        let dir = temp_dir("unpack");
        let zip = dir.join("p.zip");
        package(&zip, &[
            (&format!("candela/{PROGRAM}"), b"new program"),
            ("candela/SmbusPIIX4.bin", b"module"),
            ("candela/deep/nested/file.txt", b"skipped"),
            ("../escape.txt", b"skipped"),
        ]);
        let files = unpack(&zip, &dir.join("files")).unwrap();
        let names: Vec<&str> = files.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, vec![PROGRAM, "SmbusPIIX4.bin"]);
        assert_eq!(fs::read(&files[0].1).unwrap(), b"new program");
        assert!(!dir.join("escape.txt").exists());

        package(&zip, &[("readme.txt", b"no program")]);
        assert!(unpack(&zip, &dir.join("files")).unwrap_err().contains(PROGRAM));
        assert_eq!(sha256_file(&zip).unwrap().len(), 64);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn files_are_swapped_in_and_put_back_on_failure() {
        let dir = temp_dir("swap");
        let staged = dir.join("staged");
        fs::create_dir_all(&staged).unwrap();
        fs::write(dir.join(PROGRAM), b"old program").unwrap();
        fs::write(staged.join(PROGRAM), b"new program").unwrap();
        fs::write(staged.join("extra.bin"), b"new file").unwrap();
        let files = vec![
            (PROGRAM.to_string(), staged.join(PROGRAM)),
            ("extra.bin".to_string(), staged.join("extra.bin")),
        ];
        let j = journal::swap_in(&files, &dir, "1.0.0", "2.0.0").unwrap();
        assert_eq!(j.aside_of(PROGRAM), Some(format!("{PROGRAM}.old").as_str()));
        assert_eq!(fs::read(dir.join(PROGRAM)).unwrap(), b"new program");
        assert_eq!(fs::read(dir.join(format!("{PROGRAM}.old"))).unwrap(), b"old program");
        assert_eq!(fs::read(dir.join("extra.bin")).unwrap(), b"new file");
        journal::remove(&dir);

        // A file that can't be moved in: everything is put back as it was.
        fs::write(staged.join(PROGRAM), b"newer program").unwrap();
        let files = vec![
            (PROGRAM.to_string(), staged.join(PROGRAM)),
            ("missing.bin".to_string(), staged.join("missing.bin")),
        ];
        assert!(journal::swap_in(&files, &dir, "2.0.0", "3.0.0").is_err());
        assert_eq!(fs::read(dir.join(PROGRAM)).unwrap(), b"new program");
        assert!(journal::load(&dir).is_none());

        cleanup(&dir).unwrap();
        assert!(!dir.join(format!("{PROGRAM}.old")).exists());
        assert!(dir.join(PROGRAM).exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_one_shot_updater_finishes_what_an_earlier_update_left() {
        let dir = temp_dir("one-shot-cleanup");
        let staged = dir.join("staged");
        fs::create_dir_all(&staged).unwrap();
        fs::write(dir.join(PROGRAM), b"old program").unwrap();
        fs::write(staged.join(PROGRAM), b"new program").unwrap();
        let files = vec![(PROGRAM.to_string(), staged.join(PROGRAM))];

        // A swap cut short is undone.
        journal::swap_in(&files, &dir, "1.0.0", "2.0.0").unwrap();
        cleanup(&dir).unwrap();
        assert_eq!(fs::read(dir.join(PROGRAM)).unwrap(), b"old program");
        assert!(journal::load(&dir).is_none());

        // An update on trial counts as confirmed.
        fs::write(staged.join(PROGRAM), b"new program").unwrap();
        let mut j = journal::swap_in(&files, &dir, "1.0.0", "2.0.0").unwrap();
        j.phase = Phase::Trial { starts: 1 };
        journal::save(&dir, &j).unwrap();
        cleanup(&dir).unwrap();
        assert_eq!(fs::read(dir.join(PROGRAM)).unwrap(), b"new program");
        assert!(journal::load(&dir).is_none() && !dir.join(format!("{PROGRAM}.old")).exists());

        // The record of a failed version stays.
        j.phase = Phase::RolledBack { reason: "it crashed".into() };
        journal::save(&dir, &j).unwrap();
        cleanup(&dir).unwrap();
        assert_eq!(journal::load(&dir), Some(j));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_leftover_still_in_use_gets_a_new_aside_name() {
        let dir = temp_dir("aside");
        let staged = dir.join("staged");
        fs::create_dir_all(&staged).unwrap();
        fs::write(dir.join(PROGRAM), b"program 2").unwrap();
        fs::write(staged.join(PROGRAM), b"program 3").unwrap();
        // The first update's leftover can't be deleted (here: a folder, as a file
        // a program still runs from would be on Windows, such as the tray app's).
        fs::create_dir_all(dir.join(format!("{PROGRAM}.old")).join("busy")).unwrap();
        let files = vec![(PROGRAM.to_string(), staged.join(PROGRAM))];
        let j = journal::swap_in(&files, &dir, "2.0.0", "3.0.0").unwrap();
        let aside = format!("{PROGRAM}.1.old");
        assert_eq!(j.aside_of(PROGRAM), Some(aside.as_str()));
        assert_eq!(fs::read(dir.join(PROGRAM)).unwrap(), b"program 3");
        assert_eq!(fs::read(dir.join(&aside)).unwrap(), b"program 2");
        journal::remove(&dir);
        cleanup(&dir).unwrap();
        assert!(!dir.join(&aside).exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn restart_arguments_drop_the_updaters_own() {
        let r = Restart::of_this_process(PathBuf::from("candela"), None);
        assert!(!r.args.iter().any(|a| a == WAIT_PID_ARG || a == UPDATED_FROM_ARG));
        assert_eq!(r.from, env!("CARGO_PKG_VERSION"));
        assert!(r.to.is_none() && r.helper.is_none(), "no trial without a journal");
    }

    #[test]
    fn an_update_on_trial_restarts_through_the_old_program() {
        let dir = PathBuf::from("/opt/candela");
        let mut j = Journal {
            from: "1.0.0".into(),
            to: "2.0.0".into(),
            phase: Phase::Trial { starts: 0 },
            files: vec![journal::Moved {
                name: PROGRAM.into(),
                aside: Some(format!("{PROGRAM}.1.old")),
            }],
        };
        let r = Restart::of_this_process(dir.join(PROGRAM), Some(&j));
        assert_eq!(r.to.as_deref(), Some("2.0.0"));
        assert_eq!(r.helper, Some(dir.join(format!("{PROGRAM}.1.old"))));
        // An install without a trial (`candela update --install`) restarts directly.
        j.phase = Phase::Swapping;
        let r = Restart::of_this_process(dir.join(PROGRAM), Some(&j));
        assert!(r.to.is_none() && r.helper.is_none());
    }

    #[test]
    fn a_token_older_versions_kept_is_read_past_and_never_shown() {
        let cfg: UpdateConfig = serde_json::from_value(json!({ "token": "github_pat_secret", "channel": "beta" })).unwrap();
        assert_eq!(cfg, UpdateConfig { channel: Channel::Beta, ..Default::default() });
        let view = cfg.view();
        assert!(!view.to_string().contains("token") && !view.to_string().contains("secret"), "{view}");
        assert!(!serde_json::to_string(&cfg).unwrap().contains("token"));
        assert_eq!(UpdateConfig::default().repo, DEFAULT_REPO);
        assert!(UpdateConfig::default().check && UpdateConfig::default().auto_install);
    }

    #[test]
    fn failed_checks_are_tried_again_sooner_than_the_next_regular_one() {
        let mins = |f| retry_after(f).as_secs() / 60;
        assert_eq!([0, 1, 2, 3, 4, 50].map(mins), [1, 5, 15, 60, 60, 60]);
        assert!(retry_after(usize::MAX) < CHECK_EVERY);
        assert!(FIRST_CHECK <= Duration::from_secs(10), "right after start");
    }

    #[test]
    fn the_channel_replaces_the_pre_release_switch() {
        let read = |v: Value| serde_json::from_value::<UpdateConfig>(v).unwrap().channel;
        assert_eq!(UpdateConfig::default().channel, Channel::Stable, "stable by default");
        assert_eq!(read(json!({ "channel": "beta" })), Channel::Beta);
        // The nightly channel is gone: settings that name it get betas.
        assert_eq!(read(json!({ "channel": "nightly" })), Channel::Beta);
        assert_eq!(read(json!({ "channel": "nightly", "prerelease": true })), Channel::Beta);
        // Settings files of older versions.
        assert_eq!(read(json!({ "prerelease": true })), Channel::Beta);
        assert_eq!(read(json!({ "prerelease": false })), Channel::Stable);
        // A change from an older website, merged into the settings, decides.
        assert_eq!(read(json!({ "channel": "stable", "prerelease": true })), Channel::Beta);
        assert_eq!(read(json!({ "channel": "beta", "prerelease": false })), Channel::Stable);
        assert!(serde_json::from_value::<UpdateConfig>(json!({ "channel": "weekly" })).is_err());

        // Saved with the channel only; shown with both.
        let beta = UpdateConfig { channel: Channel::Beta, ..Default::default() };
        let saved = serde_json::to_value(&beta).unwrap();
        assert_eq!(saved["channel"], "beta");
        assert!(saved.get("prerelease").is_none(), "{saved}");
        assert_eq!(serde_json::from_value::<UpdateConfig>(saved).unwrap(), beta, "reads back");
        let view = beta.view();
        assert_eq!((&view["channel"], &view["prerelease"]), (&json!("beta"), &json!(true)));
    }

    /// Serves one canned HTTP response per connection, made knowing the server's
    /// address (`http://127.0.0.1:<port>`), and records the requests.
    fn serve(
        responses: impl FnOnce(&str) -> Vec<Vec<u8>>,
    ) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = format!("http://{}", listener.local_addr().unwrap());
        let responses = responses(&addr);
        let handle = std::thread::spawn(move || {
            let mut seen = Vec::new();
            for resp in responses {
                let (mut s, _) = listener.accept().unwrap();
                let mut buf = [0u8; 4096];
                let n = s.read(&mut buf).unwrap();
                seen.push(String::from_utf8_lossy(&buf[..n]).into_owned());
                s.write_all(&resp).unwrap();
            }
            seen
        });
        (addr, handle)
    }

    fn http(status: &str, body: &str) -> Vec<u8> {
        format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .into_bytes()
    }

    /// A file download (the package).
    fn file(body: &[u8]) -> Vec<u8> {
        let mut out = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .into_bytes();
        out.extend_from_slice(body);
        out
    }

    #[test]
    fn release_notes_are_fetched_by_tag_and_remembered() {
        let dir = temp_dir("notes");
        let state = app_state(&dir);
        let release = json!({ "tag_name": "v0.1.18", "name": "", "body": "## New\n- things",
                              "html_url": "https://example.com/r", "published_at": null });
        // `v0.1.17` isn't tagged with a `v`: the second try finds it; then one for 0.1.18.
        let (api, server) = serve(|_| vec![
            http("404 Not Found", "{}"),
            http("200 OK", &json!({ "tag_name": "0.1.17", "name": "Candela 0.1.17", "body": "old" }).to_string()),
            http("200 OK", &release.to_string()),
        ]);
        let old = release_notes_from(&state, Some("0.1.17"), &api).unwrap();
        assert_eq!((old.version.as_str(), old.name.as_str(), old.notes.as_str()), ("0.1.17", "Candela 0.1.17", "old"));
        let new = release_notes_from(&state, Some("v0.1.18"), &api).unwrap();
        assert_eq!((new.name.as_str(), new.notes.as_str()), ("v0.1.18", "## New\n- things"), "the tag names a release without a name");
        // Asked again: from memory (the server answers no more requests).
        assert_eq!(release_notes_from(&state, Some("0.1.18"), &api).unwrap(), new);
        let seen = server.join().unwrap();
        assert!(seen[0].starts_with(&format!("GET /repos/{DEFAULT_REPO}/releases/tags/v0.1.17 ")), "{}", seen[0]);
        assert!(seen[1].starts_with(&format!("GET /repos/{DEFAULT_REPO}/releases/tags/0.1.17 ")), "{}", seen[1]);
        assert!(release_notes_from(&state, Some("latest"), &api).unwrap_err().contains("not a version"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn release_notes_are_asked_for_plain_versions_and_a_few_remembered() {
        // Nothing that could change where GitHub is asked, nor a key of any length.
        let long = format!("0.1.{}", "1".repeat(80));
        for v in [
            "0.1.18-x/../../../../other/private",
            "0.1.18-x?per_page=100",
            "0.1.18-x#y",
            "0.1.18-a b",
            "0.1.18-ü",
            long.as_str(),
            "latest",
            "",
        ] {
            assert!(notes_version(v).is_none(), "{v}");
        }
        for v in ["0.1.18", "v0.1.18", " 0.2.0-rc.1 ", "0.2.0-beta.2+build.5"] {
            assert!(notes_version(v).is_some(), "{v}");
        }
        let dir = temp_dir("notes-plain");
        let state = app_state(&dir);
        // Refused before anything is asked (nothing listens at that address).
        let e = release_notes_from(&state, Some("0.1.18-x/../../y"), "http://127.0.0.1:9").unwrap_err();
        assert!(e.contains("not a version"), "{e}");
        // The last few versions asked for are remembered, the oldest forgotten first.
        let mut notes = HashMap::new();
        let start = Instant::now();
        for i in 0..20u64 {
            let at = start + Duration::from_millis(i);
            remember_notes(&mut notes, format!("0.0.{i}"), (at, Err("not found".into())));
        }
        assert_eq!(notes.len(), NOTES_KEPT);
        assert!(notes.contains_key("0.0.19") && notes.contains_key("0.0.12") && !notes.contains_key("0.0.11"));
        // One asked for again is replaced, and nothing else goes.
        remember_notes(&mut notes, "0.0.12".into(), (start, Err("again".into())));
        assert_eq!(notes.len(), NOTES_KEPT);
        assert!(notes.contains_key("0.0.13"));
        // Version after version: GitHub is asked for a few, then nothing goes out
        // (nothing listens at that address, so an attempt fails another way).
        for i in 0..NOTES_ASKS {
            let e = release_notes_from(&state, Some(&format!("0.0.{i}")), "http://127.0.0.1:9").unwrap_err();
            assert_ne!(e, NOTES_LATER, "{i}");
        }
        assert_eq!(release_notes_from(&state, Some("0.0.99"), "http://127.0.0.1:9").unwrap_err(), NOTES_LATER);
        // A version asked for before still gets its remembered answer.
        assert_ne!(release_notes_from(&state, Some("0.0.0"), "http://127.0.0.1:9").unwrap_err(), NOTES_LATER);
        // A minute on, asking is possible again.
        let mut asked = vec![start; NOTES_ASKS];
        assert!(!may_ask_notes(&mut asked, start + Duration::from_secs(1)));
        assert!(may_ask_notes(&mut asked, start + NOTES_WINDOW));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_release_list_is_read_without_signing_in() {
        let list = json!([release("v99.0.0", false, false, &["candela-windows-x64.zip", "candela-linux-x64.zip"])]);
        let (api, server) = serve(|_| vec![http("200 OK", &list.to_string()), http("404 Not Found", "{}")]);
        let client = Client::new(&api);
        let found = client.latest("o/r", "candela-linux-x64.zip", Channel::Stable).unwrap().unwrap();
        assert_eq!(found.version, "99.0.0");
        let err = client.latest("o/missing", "candela-linux-x64.zip", Channel::Stable).unwrap_err();
        assert_eq!(err, "GitHub couldn't find the releases (404)");
        let seen = server.join().unwrap();
        assert!(seen[0].starts_with("GET /repos/o/r/releases?per_page=20 "), "{}", seen[0]);
        assert!(seen.iter().all(|r| !r.to_ascii_lowercase().contains("authorization")), "{seen:?}");
    }

    #[test]
    fn the_stable_channel_finds_a_release_behind_many_betas() {
        let pkg = "candela-linux-x64.zip";
        let betas: Vec<Value> = (0..FIRST_READ).map(|i| release(&format!("v2.0.0-beta.{}", FIRST_READ - i), false, true, &[pkg])).collect();
        let mut all = betas.clone();
        all.push(release("v1.9.0", false, false, &[pkg]));
        let (api, server) = serve(|_| vec![
            http("200 OK", &json!(betas).to_string()),
            http("200 OK", &json!(all).to_string()),
            // Beta finds its version among the first ones.
            http("200 OK", &json!(betas).to_string()),
            // Fewer than asked for: there are no more to read.
            http("200 OK", &json!(betas[..3]).to_string()),
        ]);
        let client = Client::new(&api);
        assert_eq!(client.latest("o/r", pkg, Channel::Stable).unwrap().unwrap().version, "1.9.0");
        assert_eq!(client.latest("o/r", pkg, Channel::Beta).unwrap().unwrap().version, format!("2.0.0-beta.{FIRST_READ}"));
        assert!(client.latest("o/r", pkg, Channel::Stable).unwrap().is_none());
        let seen = server.join().unwrap();
        assert!(seen[0].starts_with(&format!("GET /repos/o/r/releases?per_page={FIRST_READ} ")), "{}", seen[0]);
        assert!(seen[1].starts_with(&format!("GET /repos/o/r/releases?per_page={LONGEST_READ} ")), "{}", seen[1]);
        assert!(seen[2].contains(&format!("per_page={FIRST_READ} ")) && seen[3].contains(&format!("per_page={FIRST_READ} ")), "{seen:?}");
    }

    /// Without an account GitHub allows 60 requests an hour for the whole internet
    /// connection: once it says they are used up, nothing more is sent until it said.
    #[test]
    fn a_used_up_allowance_says_when_it_works_again_and_waits_for_it() {
        let reset = now_s() + 10 * 60 - 5;
        let limited = format!(
            "HTTP/1.1 403 Forbidden\r\nx-ratelimit-limit: 60\r\nx-ratelimit-remaining: 0\r\n\
             x-ratelimit-reset: {reset}\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}"
        );
        let (api, server) = serve(|_| vec![limited.into_bytes()]);
        let client = Client::new(&api);
        let err = client.latest("o/r", "pkg.zip", Channel::Stable).unwrap_err();
        assert_eq!(err, "GitHub allows only 60 requests an hour from one internet connection, and they are used up (403): it works again in 10 minutes");
        assert_eq!(server.join().unwrap().len(), 1);
        // The server is gone: an answer that isn't "refused to connect" was never asked for.
        let err = Client::new(&api).release_list("o/r", 20).unwrap_err();
        assert!(err.contains("used up") && err.contains("10 minutes"), "{err}");

        // 429 with Retry-After, and a 403 for another reason, which isn't the allowance.
        let (api, server) = serve(|_| vec![
            b"HTTP/1.1 429 Too Many Requests\r\nRetry-After: 30\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
        ]);
        let err = Client::new(&api).release_list("o/r", 20).unwrap_err();
        assert!(err.ends_with("used up (429): it works again in a minute"), "{err}");
        server.join().unwrap();
        let (api, server) = serve(|_| vec![http("403 Forbidden", "{}"), http("200 OK", "[]")]);
        assert_eq!(Client::new(&api).release_list("o/r", 20).unwrap_err(), "GitHub refused the request (403)");
        assert_eq!(Client::new(&api).release_list("o/r", 20).unwrap(), json!([]), "asked again at once");
        server.join().unwrap();
    }

    #[test]
    fn a_file_somewhere_else_than_the_api_is_not_fetched() {
        let (api, server) = serve(|_| vec![]);
        server.join().unwrap();
        let elsewhere = Asset { name: "pkg.zip".into(), url: "https://example.net/pkg.zip".into(), size: 1, digest: None };
        let err = Client::new(&api).bytes(&elsewhere, 10).unwrap_err();
        assert!(err.contains("isn't followed"), "{err}");
    }

    #[test]
    fn the_repository_is_fixed_while_updates_install_with_administrator_rights() {
        let user = Rights::default();
        assert_eq!(user.repo(" me/fork "), "me/fork", "without them the settings choose");
        assert!(!user.repo_locked());
        for rights in [
            Rights { elevated: true, needs_admin: false },
            Rights { elevated: false, needs_admin: true },
        ] {
            assert_eq!(rights.repo("evil/candela"), DEFAULT_REPO, "{rights:?}");
            assert!(rights.repo_locked(), "{rights:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_only_administrators_can_change_needs_their_rights() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("read-only");
        assert_eq!(Rights::probe(&dir, false), Rights::default(), "a folder of one's own");
        assert!(!dir.join(PROBE).exists(), "the probe is deleted again");
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o555)).unwrap();
        // root may write into a read-only folder: then there is nothing to test.
        let root = fs::write(dir.join("root-test"), b"").is_ok();
        if root {
            eprintln!("skipped: running as root");
        } else {
            let rights = Rights::probe(&dir, false);
            assert_eq!(rights, Rights { elevated: false, needs_admin: true });
            assert!(!Rights::probe(&dir, true).needs_admin, "administrators can change it");
            // `candela update --install` without the rights stops before downloading.
            let err = one_shot(&UpdateConfig::default(), &dir, rights, "http://127.0.0.1:9", true, None, &plain()).unwrap_err();
            assert!(err.contains("run this again"), "{err}");
        }
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_status_says_where_updates_come_from_and_who_installs_them() {
        let u = Updater::new(None);
        let st = serde_json::to_value(u.status()).unwrap();
        assert_eq!(st["repo"], DEFAULT_REPO);
        assert_eq!((&st["repo_locked"], &st["needs_admin"]), (&json!(false), &json!(false)));
        assert!(st["note"].is_null(), "{st}");

        let dir = Path::new("/opt/candela");
        u.show_rights(Rights::default(), "me/fork", Some(dir));
        let st = u.status();
        assert_eq!((st.repo.as_str(), st.repo_locked, st.needs_admin), ("me/fork", false, false));

        u.show_rights(Rights { elevated: true, needs_admin: false }, "me/fork", Some(dir));
        let st = u.status();
        assert_eq!((st.repo.as_str(), st.repo_locked, st.needs_admin), (DEFAULT_REPO, true, false));
        assert!(st.note.is_none());
        assert!(u.told_repo.load(Ordering::Relaxed), "the ignored repository is logged");

        u.show_rights(Rights { elevated: false, needs_admin: true }, "me/fork", Some(dir));
        let st = serde_json::to_value(u.status()).unwrap();
        assert_eq!((&st["repo"], &st["repo_locked"], &st["needs_admin"]), (&json!(DEFAULT_REPO), &json!(true), &json!(true)));
        assert!(st["note"].as_str().unwrap().contains("/opt/candela"), "{st}");
    }

    #[test]
    fn update_command_arguments() {
        let parse = |a: &[&str]| parse_command(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(parse(&[]), Ok(Command::Run { install: false, to: None, config: None }));
        assert_eq!(parse(&["--install"]), Ok(Command::Run { install: true, to: None, config: None }));
        assert_eq!(
            parse(&["--config", r"C:\Users\Ann Lee\config.json", "--install"]),
            Ok(Command::Run { install: true, to: None, config: Some(PathBuf::from(r"C:\Users\Ann Lee\config.json")) })
        );
        assert_eq!(parse(&["--install", "--help"]), Ok(Command::Help));
        assert_eq!(
            parse(&["--install", "--to", "0.1.18"]),
            Ok(Command::Run { install: true, to: Some("0.1.18".into()), config: None })
        );
        assert!(parse(&["--to"]).unwrap_err().contains("needs a version"));
        assert!(parse(&["--config"]).unwrap_err().contains("needs a value"));
        assert!(parse(&["--restart"]).unwrap_err().contains("unknown option --restart"));
        assert!(parse(&["now"]).is_err(), "nothing but options");
    }

    #[test]
    fn the_service_hands_its_settings_file_on_quoted_for_windows() {
        assert_eq!(
            admin_install_args(Path::new(r"C:\Users\Ann Lee\AppData\Roaming\candela\config.json"), None),
            r#"update --install --config "C:\Users\Ann Lee\AppData\Roaming\candela\config.json""#
        );
        assert_eq!(admin_install_args(Path::new("c.json"), Some("0.1.18")), r#"update --install --to "0.1.18" --config "c.json""#);
        assert_eq!(windows_arg(r"C:\folder\"), r#""C:\folder\\""#, "a closing quote isn't escaped");
        assert_eq!(windows_arg(r#"say "hi""#), r#""say \"hi\"""#);
        assert_eq!(windows_arg(r#"a\"b"#), r#""a\\\"b""#);
        assert_eq!(windows_arg(""), r#""""#);
    }

    #[test]
    fn requests_to_install_with_administrator_rights_are_checked() {
        let u = Updater::new(None);
        let needs = Rights { elevated: false, needs_admin: true };
        let r = u.request_admin_install(false, needs, None).unwrap_err();
        assert!(!r.busy && r.message.contains("sudo candela update --install"), "{r:?}");
        let r = u.request_admin_install(true, Rights::default(), None).unwrap_err();
        assert!(!r.busy && r.message.contains("Install does it"), "{r:?}");
        let r = u.request_admin_install(true, Rights { elevated: true, needs_admin: false }, None).unwrap_err();
        assert!(!r.busy && r.message.contains("already"), "{r:?}");
        assert_eq!(u.status().state, UpdateState::Idle);

        u.request_admin_install(true, needs, None).unwrap();
        assert_eq!(u.status().state, UpdateState::Installing, "shown at once");
        assert!(u.request_admin_install(true, needs, None).unwrap_err().busy, "not twice");
        let req = u.wait(Duration::ZERO);
        assert!(req.admin_install && !req.install && !req.check);
    }

    /// The service's state, with its settings file in `dir`.
    fn app_state(dir: &Path) -> Arc<AppState> {
        let overrides = crate::config::Overrides {
            no_hid: true,
            ..Default::default()
        };
        AppState::new(Config::default(), dir.join("config.json"), overrides)
    }

    #[test]
    fn a_demo_installs_nothing_by_itself() {
        let dir = temp_dir("demo-auto");
        let on = UpdateConfig::default();
        assert!(on.auto_install);
        let state = app_state(&dir);
        assert!(installs_by_itself(&state, &on));
        assert!(!installs_by_itself(&state, &UpdateConfig { auto_install: false, ..on.clone() }));
        lock(&state.config).demo = true;
        assert!(!installs_by_itself(&state, &on));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn automatic_installs_wait_for_a_panel_firmware_update() {
        use crate::lcd::firmware::JobState;
        let dir = temp_dir("flash-busy");
        let state = app_state(&dir);
        assert!(quiet_enough(&state));
        state.lcds.firmware.pretend(JobState::Running);
        assert!(!quiet_enough(&state), "the restart would cut the update off");
        state.lcds.firmware.pretend(JobState::Done);
        assert!(quiet_enough(&state));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn installs_with_administrator_rights_end_as_the_updater_says() {
        let dir = temp_dir("admin-install");
        let state = app_state(&dir);
        let (_, found) = newest(&json!([release("v99.0.0", false, false, &["pkg.zip"])]), "pkg.zip", Channel::Stable).unwrap();
        state.updates.set(|s| s.available = Some(found.clone()));

        // Declined: still available, with a message. The service's settings go along.
        let mut ran = None;
        admin_install(&state, Some(&dir), None, |exe, args| {
            ran = Some((exe.to_path_buf(), args.to_string()));
            Ran::Declined
        });
        let (exe, args) = ran.unwrap();
        assert_eq!(exe, dir.join(PROGRAM));
        assert_eq!(args, admin_install_args(&dir.join("config.json"), None));
        let st = state.updates.status();
        assert_eq!(st.state, UpdateState::Idle);
        assert!(st.available.is_some());
        assert!(st.error.as_deref().unwrap().contains("declined"), "{:?}", st.error);

        // Failed: the error the updater left, else the exit code.
        admin_install(&state, Some(&dir), None, |_, _| Ran::Exited(1));
        assert!(state.updates.status().error.unwrap().contains("exit code 1"));
        admin_install(&state, Some(&dir), None, |_, _| {
            leave_error(&dir, "GitHub refused the request (403)\n");
            Ran::Exited(1)
        });
        let st = state.updates.status();
        assert_eq!(st.error.as_deref(), Some("GitHub refused the request (403)"));
        admin_install(&state, Some(&dir), None, |_, _| Ran::Failed("no such file".into()));
        assert!(state.updates.status().error.unwrap().contains("could not start"));
        assert!(state.updates.status().available.is_some());
        assert!(!state.shutdown.load(Ordering::SeqCst) && lock(&state.restart).is_none());

        // Nothing newer after all.
        admin_install(&state, Some(&dir), None, |_, _| Ran::Exited(EXIT_UP_TO_DATE.unsigned_abs()));
        let st = state.updates.status();
        assert!(st.available.is_none() && st.error.is_none() && st.checked_at.is_some());
        assert_eq!(st.state, UpdateState::Idle);

        // Installed: the service restarts into the new version.
        state.updates.set(|s| s.available = Some(found.clone()));
        admin_install(&state, Some(&dir), None, |_, _| Ran::Exited(0));
        assert_eq!(state.updates.status().state, UpdateState::Restarting);
        assert!(state.shutdown.load(Ordering::SeqCst));
        assert_eq!(lock(&state.restart).as_ref().unwrap().exe, dir.join(PROGRAM));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failed_install_leaves_its_error_for_the_service() {
        let dir = temp_dir("left-error");
        assert_eq!(left_error(&dir, UNIX_EPOCH), None);
        leave_error(&dir, "  GitHub refused the request (403)\n");
        assert_eq!(left_error(&dir, UNIX_EPOCH).as_deref(), Some("GitHub refused the request (403)"));
        let later = SystemTime::now() + Duration::from_secs(60);
        assert_eq!(left_error(&dir, later), None, "one an earlier run left");
        cleanup(&dir).unwrap();
        assert_eq!(left_error(&dir, UNIX_EPOCH), None, "the next start deletes it");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn any_version_from_the_oldest_on_can_be_chosen() {
        let list = json!([
            release("v0.1.17", false, false, &["pkg.zip"]),
            release("v0.1.18", false, false, &["pkg.zip", signature::SIGNATURE]),
            release("v99.0.0", false, false, &["pkg.zip", signature::SIGNATURE]),
            release("v0.1.19-beta.2", false, true, &["pkg.zip"]),
            release("v0.1.19", true, false, &["pkg.zip"]),
            release("v0.1.20", false, false, &["other.zip"]),
        ])
        .to_string();
        let versions = |channel, key| {
            let list = list.clone();
            let (api, server) = serve(move |_| vec![http("200 OK", &list)]);
            let found = Client::new(&api).choosable("o/r", "pkg.zip", channel, key).unwrap();
            assert!(server.join().unwrap()[0].starts_with("GET /repos/o/r/releases?per_page=100 "));
            found
        };
        let names = |l: &[Release]| l.iter().map(|r| r.version.clone()).collect::<Vec<_>>();
        let all = versions(Channel::Beta, None);
        assert_eq!(names(&all), ["99.0.0", "0.1.19-beta.2", "0.1.18"], "newest first, no draft, nothing without a package");
        assert_eq!(names(&versions(Channel::Stable, None)), ["99.0.0", "0.1.18"]);
        assert_eq!(names(&versions(Channel::Beta, Some("key"))), ["99.0.0", "0.1.18"], "only signed ones");

        assert_eq!(wanted_from(all.clone(), "v0.1.18", true).unwrap().release.version, "0.1.18");
        assert!(wanted_from(all.clone(), "0.1.17", false).unwrap_err().contains("not in the list"));
        assert!(wanted_from(all.clone(), "latest", false).unwrap_err().contains("not a version"));
        assert!(wanted_from(all, env!("CARGO_PKG_VERSION"), false).unwrap_err().contains("is the version running"));
    }

    #[test]
    fn the_one_shot_updater_goes_back_only_when_asked() {
        let Some(pkg) = package_name() else {
            return;
        };
        let src = temp_dir("back-package");
        let zip = src.join(pkg);
        package(&zip, &[(&format!("candela/{PROGRAM}"), b"old program")]);
        let bytes = fs::read(&zip).unwrap();
        let digest = format!("sha256:{}", sha256_file(&zip).unwrap());
        let dir = temp_dir("back");
        fs::write(dir.join(PROGRAM), b"new program").unwrap();
        let cfg = UpdateConfig { repo: "o/r".into(), ..Default::default() };
        let run = |to: Option<&str>, more: Vec<Vec<u8>>| {
            let (api, server) = serve(|api| {
                let mut all = vec![http("200 OK", &served(api, "v0.1.18", pkg, bytes.len(), &digest))];
                all.extend(more);
                all
            });
            let done = one_shot(&cfg, &dir, Rights::default(), &api, true, to, &plain());
            server.join().unwrap();
            done
        };
        assert!(matches!(run(None, vec![]), Ok(Outcome::UpToDate { .. })));
        assert_eq!(fs::read(dir.join(PROGRAM)).unwrap(), b"new program");
        assert!(run(Some("0.1.17"), vec![]).unwrap_err().contains("not in the list"));
        assert!(matches!(run(Some("0.1.18"), vec![file(&bytes)]), Ok(Outcome::Installed { release, .. }) if release.version == "0.1.18"));
        assert_eq!(fs::read(dir.join(PROGRAM)).unwrap(), b"old program");
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&src);
    }

    /// Going back switches installing on its own off, or the older version would
    /// install the newest again at its start; and on again once that is over.
    #[test]
    fn candela_stays_where_the_user_took_it_back_to() {
        let dir = temp_dir("stay");
        let state = app_state(&dir);
        let (_, old) = newest(&json!([release("v0.1.18", false, false, &["pkg.zip"])]), "pkg.zip", Channel::Stable).unwrap();
        assert!(!is_newer(&old));
        assert!(lock(&state.config).updates.auto_install);
        // Without a backup made with 0.1.18 the settings stay as they are.
        stay_on(&state, &old, true);
        assert!(!lock(&state.config).updates.auto_install);
        assert_eq!(state.updates.status().went_back_from.as_deref(), Some(env!("CARGO_PKG_VERSION")));
        let kept = Choices::load(&state.config_path);
        assert_eq!(kept.went_back.as_ref().map(|w| (w.to.as_str(), w.auto)), Some(("0.1.18", true)));
        // Back again before it went forward: what was set at first still counts.
        stay_on(&state, &old, false);
        assert_eq!(Choices::load(&state.config_path), kept);
        // This version starts again (the older one didn't work, or the user went forward).
        load_choices(&state);
        assert!(lock(&state.config).updates.auto_install);
        assert_eq!(state.updates.status().went_back_from, None);
        assert_eq!(Choices::load(&state.config_path), Choices::default());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn with_administrator_rights_the_user_confirms_going_back() {
        let dir = temp_dir("may-go-back");
        let state = app_state(&dir);
        let of = |v: &str| {
            let list = json!([release(&format!("v{v}"), false, false, &["pkg.zip"])]);
            newest(&list, "pkg.zip", Channel::Stable).unwrap().1
        };
        let never = |_: &AppState, _: &str| -> Option<bool> { panic!("nothing to ask") };
        let (plain, elevated) = (Rights::default(), Rights { elevated: true, needs_admin: false });
        // Without the rights nobody gains any; a newer version is no way back.
        assert_eq!(may_go_back(&state, plain, &of("0.1.18"), never), Ok(()));
        assert_eq!(may_go_back(&state, elevated, &of("99.0.0"), never), Ok(()));
        let asked = |answer: Option<bool>| {
            may_go_back(&state, elevated, &of("0.1.18"), |s, v| {
                assert_eq!((s.updates.status().state, v), (UpdateState::Confirming, "0.1.18"));
                answer
            })
        };
        assert_eq!(asked(Some(true)), Ok(()));
        assert!(asked(Some(false)).unwrap_err().contains("nothing was installed"));
        assert!(asked(None).unwrap_err().contains("--to 0.1.18"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_settings_an_older_version_had_come_back_with_it() {
        let dir = temp_dir("stay-settings");
        let state = app_state(&dir);
        lock(&state.config).fps = 40.0;
        lock(&state.config).pairing_code = Some("OLDCODE0123456789ABC".into());
        // A backup made with 0.1.18, as before the update from it.
        let mut built = crate::setup::file::build(
            &state,
            &crate::setup::file::Options { secrets: true, why: crate::setup::file::Why::BeforeUpdate, update_to: None },
        )
        .unwrap();
        let contents = crate::setup::file::open(built.bytes.clone()).unwrap();
        built.manifest.candela = "0.1.18".into();
        let files = [("config.json".to_string(), contents.config().to_vec())];
        let bytes = crate::setup::file::zip(&built.manifest, &files).unwrap();
        crate::setup::backups::write(&crate::setup::backups::dir(&state), bytes, &built.manifest).unwrap();
        lock(&state.config).fps = 90.0;
        lock(&state.config).pairing_code = Some("NEWCODE0123456789ABC".into());

        let (_, old) = newest(&json!([release("v0.1.18", false, false, &["pkg.zip"])]), "pkg.zip", Channel::Stable).unwrap();
        stay_on(&state, &old, true);
        assert_eq!(lock(&state.config).fps, 40.0);
        assert_eq!(lock(&state.config).pairing_code.as_deref(), Some("NEWCODE0123456789ABC"), "a replaced code stays replaced");
        assert!(crate::setup::restore_made_with(&state, "0.1.19").unwrap_err().contains("no backup"));

        // 0.1.18 didn't work and this version came back: its note names the backup made
        // before going back, which holds the settings of this version.
        let before = Choices::load(&state.config_path).went_back.and_then(|w| w.settings_before).expect("the backup's name is kept");
        let list = crate::setup::backups::list(&crate::setup::backups::dir(&state)).unwrap();
        assert!(list.iter().any(|b| b.name == before && b.candela == env!("CARGO_PKG_VERSION")), "{before}");
        let program = dir.join("program");
        fs::create_dir_all(&program).unwrap();
        let j = Journal {
            from: env!("CARGO_PKG_VERSION").into(),
            to: "0.1.18".into(),
            phase: Phase::RolledBack { reason: "it crashed".into() },
            files: Vec::new(),
        };
        journal::save(&program, &j).unwrap();
        load_choices(&state);
        assert_eq!(rolled_back_here(&state, &program).and_then(|r| r.settings_backup), Some(before.clone()));
        load_choices(&state);
        assert_eq!(rolled_back_here(&state, &program).and_then(|r| r.settings_backup), Some(before), "also at the next start");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_user_can_put_a_version_off_or_skip_it() {
        let dir = temp_dir("decide");
        let state = app_state(&dir);
        let (_, found) = newest(&json!([release("v99.0.0", false, false, &["pkg.zip"])]), "pkg.zip", Channel::Stable).unwrap();
        assert!(decide(&state, "99.0.0", Decide::Skip).is_err(), "nothing is available");
        state.updates.set(|s| s.available = Some(found));
        assert!(decide(&state, "98.0.0", Decide::Skip).unwrap_err().contains("not the version available"));
        assert_eq!(state.updates.status().choice, None);
        decide(&state, "99.0.0", Decide::Later).unwrap();
        assert!(matches!(state.updates.status().choice, Some(Choice::Later { until }) if until > now_s()));
        decide(&state, "99.0.0", Decide::Skip).unwrap();
        assert_eq!(state.updates.status().choice, Some(Choice::Skip));
        load_choices(&state);
        assert_eq!(state.updates.status().choice, Some(Choice::Skip), "kept for the next start");
        decide(&state, "99.0.0", Decide::Offer).unwrap();
        assert_eq!(state.updates.status().choice, None);
        let _ = fs::remove_dir_all(&dir);
    }

    /// The new program "starts".
    fn starts(_: &Path, _: &str) -> Result<(), String> {
        Ok(())
    }

    /// The checks of a build without a release key, whose new programs start.
    fn plain() -> Checks<'static> {
        Checks {
            key: None,
            program: &starts,
        }
    }

    /// A release list with one release, `tag`, whose package `name` (`size` bytes,
    /// GitHub's `digest`) the test server `api` serves.
    fn served(api: &str, tag: &str, name: &str, size: usize, digest: &str) -> String {
        json!([{
            "tag_name": tag, "name": "", "body": "", "draft": false, "prerelease": false,
            "html_url": "https://github.com/o/r/releases", "published_at": null,
            "assets": [{ "name": name, "size": size, "digest": digest,
                         "url": format!("{api}/repos/o/r/releases/assets/7") }],
        }])
        .to_string()
    }

    /// A part of a download (`body`, bytes `from` on, of `total`).
    fn rest(body: &[u8], from: usize, total: usize) -> Vec<u8> {
        let mut out = format!(
            "HTTP/1.1 206 Partial Content\r\nContent-Type: application/octet-stream\r\nContent-Range: bytes {from}-{}/{total}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            total - 1,
            body.len()
        )
        .into_bytes();
        out.extend_from_slice(body);
        out
    }

    /// A test package and the release that serves it from `api`.
    fn release_served(api: &str, pkg: &str, bytes: &[u8], digest: &str) -> Release {
        let list: Value = serde_json::from_str(&served(api, "v99.0.0", pkg, bytes.len(), digest)).unwrap();
        newest(&list, pkg, Channel::Stable).unwrap().1
    }

    #[test]
    fn a_broken_download_goes_on_where_it_stopped() {
        let Some(pkg) = package_name() else {
            return;
        };
        let src = temp_dir("part-package");
        let zip = src.join(pkg);
        package(&zip, &[(&format!("candela/{PROGRAM}"), b"new program"), ("candela/extra.bin", &[7u8; 5000])]);
        let bytes = fs::read(&zip).unwrap();
        let sha = sha256_file(&zip).unwrap();
        let digest = format!("sha256:{sha}");
        let dir = temp_dir("part");
        fs::write(dir.join(PROGRAM), b"old program").unwrap();
        let half = bytes.len() / 2;

        // It breaks off halfway: what came stays, nothing is installed.
        let (api, server) = serve(|_| {
            let mut cut = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", bytes.len()).into_bytes();
            cut.extend_from_slice(&bytes[..half]);
            vec![cut]
        });
        let release = release_served(&api, pkg, &bytes, &digest);
        let err = install_into(&Client::new(&api), &release, &dir, None, &plain(), true).unwrap_err();
        assert!(err.fetching, "{}", err.why);
        server.join().unwrap();
        assert_eq!(fs::read(dir.join(PROGRAM)).unwrap(), b"old program");
        let part = dir.join(STAGING).join(format!("{sha}.part"));
        assert_eq!(fs::read(&part).unwrap(), &bytes[..half]);
        assert_eq!(fs::read_dir(dir.join(STAGING)).unwrap().count(), 1, "only the part stays");

        // The next try asks for the rest only.
        let (api, server) = serve(|_| vec![rest(&bytes[half..], half, bytes.len())]);
        let release = release_served(&api, pkg, &bytes, &digest);
        install_into(&Client::new(&api), &release, &dir, None, &plain(), true).unwrap();
        let seen = server.join().unwrap();
        assert!(seen[0].to_ascii_lowercase().contains(&format!("range: bytes={half}-")), "{}", seen[0]);
        assert_eq!(fs::read(dir.join(PROGRAM)).unwrap(), b"new program");
        assert!(!dir.join(STAGING).exists(), "the download folder goes");
        let _ = (fs::remove_dir_all(&dir), fs::remove_dir_all(&src));
    }

    #[test]
    fn a_continued_download_that_fails_its_checksum_is_fetched_whole() {
        let Some(pkg) = package_name() else {
            return;
        };
        let src = temp_dir("bad-part-package");
        let zip = src.join(pkg);
        package(&zip, &[(&format!("candela/{PROGRAM}"), b"new program")]);
        let bytes = fs::read(&zip).unwrap();
        let sha = sha256_file(&zip).unwrap();
        let digest = format!("sha256:{sha}");
        let dir = temp_dir("bad-part");
        fs::write(dir.join(PROGRAM), b"old program").unwrap();
        let staging = dir.join(STAGING);
        fs::create_dir_all(&staging).unwrap();
        // A part that went wrong (ten bytes of something else), and one of another version.
        fs::write(staging.join(format!("{sha}.part")), [0u8; 10]).unwrap();
        fs::write(staging.join(format!("{}.part", "a".repeat(64))), b"older").unwrap();
        let (api, server) = serve(|_| vec![rest(&bytes[10..], 10, bytes.len()), file(&bytes)]);
        let release = release_served(&api, pkg, &bytes, &digest);
        install_into(&Client::new(&api), &release, &dir, None, &plain(), true).unwrap();
        let seen = server.join().unwrap();
        assert!(seen[0].to_ascii_lowercase().contains("range: bytes=10-"), "{}", seen[0]);
        assert!(!seen[1].to_ascii_lowercase().contains("range:"), "fetched whole: {}", seen[1]);
        assert_eq!(fs::read(dir.join(PROGRAM)).unwrap(), b"new program");

        // A part the server doesn't have (416), or a whole answer (200): all of it anew.
        fs::write(dir.join(PROGRAM), b"old program").unwrap();
        fs::create_dir_all(&staging).unwrap();
        fs::write(staging.join(format!("{sha}.part")), vec![0u8; bytes.len() + 5]).unwrap();
        let (api, server) = serve(|_| vec![http("416 Range Not Satisfiable", ""), file(&bytes)]);
        let release = release_served(&api, pkg, &bytes, &digest);
        install_into(&Client::new(&api), &release, &dir, None, &plain(), true).unwrap();
        assert_eq!(server.join().unwrap().len(), 2);
        assert_eq!(fs::read(dir.join(PROGRAM)).unwrap(), b"new program");
        fs::write(dir.join(PROGRAM), b"old program").unwrap();
        fs::create_dir_all(&staging).unwrap();
        fs::write(staging.join(format!("{sha}.part")), [1u8; 3]).unwrap();
        let (api, server) = serve(|_| vec![file(&bytes)]);
        let release = release_served(&api, pkg, &bytes, &digest);
        install_into(&Client::new(&api), &release, &dir, None, &plain(), true).unwrap();
        server.join().unwrap();
        assert_eq!(fs::read(dir.join(PROGRAM)).unwrap(), b"new program");

        // A whole download that doesn't match isn't kept to go on with.
        fs::write(dir.join(PROGRAM), b"old program").unwrap();
        let wrong = format!("sha256:{}", "0".repeat(64));
        let (api, server) = serve(|_| vec![file(&bytes)]);
        let release = release_served(&api, pkg, &bytes, &wrong);
        let err = install_into(&Client::new(&api), &release, &dir, None, &plain(), true).unwrap_err();
        server.join().unwrap();
        assert!(err.fetching && err.why.contains("does not match"), "{}", err.why);
        assert!(!staging.exists(), "nothing kept");
        assert_eq!(fs::read(dir.join(PROGRAM)).unwrap(), b"old program");
        let _ = (fs::remove_dir_all(&dir), fs::remove_dir_all(&src));
    }

    #[test]
    fn a_failed_download_is_tried_again_after_one_six_and_twenty_four_hours() {
        let now = Instant::now();
        let h = |n: u64| Duration::from_secs(n * 3600);
        let first = FetchFailed::after(None, "1.2.0", now);
        assert_eq!((first.failures, first.again - now), (1, h(1)));
        assert!(!FetchFailed::allows(Some(&first), "1.2.0", now + h(1) - Duration::from_secs(1)));
        assert!(FetchFailed::allows(Some(&first), "1.2.0", now + h(1)));
        assert!(FetchFailed::allows(Some(&first), "1.3.0", now), "another version at once");
        assert!(FetchFailed::allows(None, "1.2.0", now));
        let second = FetchFailed::after(Some(first), "1.2.0", now);
        assert_eq!(second.again - now, h(6));
        let third = FetchFailed::after(Some(second), "1.2.0", now);
        assert_eq!(third.again - now, h(24));
        let fourth = FetchFailed::after(Some(third), "1.2.0", now);
        assert_eq!(fourth.again - now, h(24), "then once a day");
        let other = FetchFailed::after(Some(fourth), "1.3.0", now);
        assert_eq!(other.again - now, h(1), "a new version counts anew");
        assert_eq!(go_on_from(Some("bytes 10-99/100"), 10), Some(100));
        assert_eq!(go_on_from(Some("bytes 0-99/100"), 10), None);
        assert_eq!(go_on_from(Some("bytes 10-100/100"), 10), None);
        assert_eq!(go_on_from(None, 10), None);
    }

    #[test]
    fn the_one_shot_updater_installs_only_a_checked_package() {
        let Some(pkg) = package_name() else {
            return;
        };
        let src = temp_dir("one-shot-package");
        let zip = src.join(pkg);
        package(&zip, &[(&format!("candela/{PROGRAM}"), b"new program"), ("candela/extra.bin", b"extra")]);
        let bytes = fs::read(&zip).unwrap();
        let digest = format!("sha256:{}", sha256_file(&zip).unwrap());
        let dir = temp_dir("one-shot");
        fs::write(dir.join(PROGRAM), b"old program").unwrap();
        let cfg = UpdateConfig {
            repo: "o/r".into(),
            ..Default::default()
        };
        let user = Rights::default();

        // Without --install: only says so.
        let (api, server) = serve(|api| vec![http("200 OK", &served(api, "v99.0.0", pkg, bytes.len(), &digest))]);
        let found = one_shot(&cfg, &dir, user, &api, false, None, &plain()).unwrap();
        assert!(matches!(&found, Outcome::Available { release, repo } if release.version == "99.0.0" && repo == "o/r"));
        assert_eq!(found.exit_code(), 0);
        assert!(found.line(&dir).contains("99.0.0"));
        assert!(server.join().unwrap()[0].starts_with("GET /repos/o/r/releases?per_page=20 "));
        assert_eq!(fs::read(dir.join(PROGRAM)).unwrap(), b"old program");

        // A download that doesn't match its checksum is not installed.
        let wrong = format!("sha256:{}", "0".repeat(64));
        let (api, server) = serve(|api| vec![http("200 OK", &served(api, "v99.0.0", pkg, bytes.len(), &wrong)), file(&bytes)]);
        let err = one_shot(&cfg, &dir, user, &api, true, None, &plain()).unwrap_err();
        assert!(err.contains("does not match"), "{err}");
        server.join().unwrap();
        assert_eq!(fs::read(dir.join(PROGRAM)).unwrap(), b"old program");
        assert!(!dir.join("extra.bin").exists() && !dir.join(STAGING).exists());
        assert!(crate::installed_files::read(&dir).is_empty(), "nothing installed, nothing listed");

        // Nor one larger than any package should be.
        let (api, server) = serve(|api| {
            let huge = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", MAX_PACKAGE + 1);
            vec![http("200 OK", &served(api, "v99.0.0", pkg, bytes.len(), &digest)), huge.into_bytes()]
        });
        let err = one_shot(&cfg, &dir, user, &api, true, None, &plain()).unwrap_err();
        assert!(err.contains("too large"), "{err}");
        server.join().unwrap();
        assert_eq!(fs::read(dir.join(PROGRAM)).unwrap(), b"old program");

        // A checked one is swapped in.
        let (api, server) = serve(|api| vec![http("200 OK", &served(api, "v99.0.0", pkg, bytes.len(), &digest)), file(&bytes)]);
        let done = one_shot(&cfg, &dir, user, &api, true, None, &plain()).unwrap();
        assert!(matches!(&done, Outcome::Installed { release, .. } if release.version == "99.0.0"));
        assert_eq!(done.exit_code(), 0);
        let seen = server.join().unwrap();
        assert!(seen[1].starts_with("GET /repos/o/r/releases/assets/7 "), "{}", seen[1]);
        assert!(!seen[1].to_ascii_lowercase().contains("authorization"), "{}", seen[1]);
        assert_eq!(fs::read(dir.join(PROGRAM)).unwrap(), b"new program");
        assert_eq!(fs::read(dir.join(format!("{PROGRAM}.old"))).unwrap(), b"old program");
        assert_eq!(fs::read(dir.join("extra.bin")).unwrap(), b"extra");
        assert!(!dir.join(STAGING).exists(), "the download folder goes");
        assert!(journal::load(&dir).is_none(), "no trial for the one-shot updater");
        // The uninstaller's list names what the update brought, so it goes too.
        assert_eq!(
            crate::installed_files::read(&dir),
            [PROGRAM, "extra.bin", crate::installed_files::FILE]
        );

        // Nothing newer: its own exit code.
        let (api, server) = serve(|api| vec![http("200 OK", &served(api, "v0.0.1", pkg, bytes.len(), &digest))]);
        let none = one_shot(&cfg, &dir, user, &api, true, None, &plain()).unwrap();
        assert!(matches!(&none, Outcome::UpToDate { repo } if repo == "o/r"));
        assert_eq!(none.exit_code(), EXIT_UP_TO_DATE);
        assert!(none.line(&dir).contains("up to date"));
        server.join().unwrap();

        // With administrator rights, only Candela's own repository counts.
        let fork = UpdateConfig {
            repo: "evil/fork".into(),
            ..Default::default()
        };
        let admin = Rights { elevated: true, needs_admin: false };
        let (api, server) = serve(|_| vec![http("200 OK", "[]")]);
        let none = one_shot(&fork, &dir, admin, &api, true, None, &plain()).unwrap();
        assert!(matches!(&none, Outcome::UpToDate { repo } if repo == DEFAULT_REPO));
        let seen = server.join().unwrap();
        assert!(seen[0].starts_with(&format!("GET /repos/{DEFAULT_REPO}/releases?per_page=20 ")), "{}", seen[0]);
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&src);
    }

    /// A power cut soon after an update must not leave an empty program: every
    /// unpacked file is on the disk before the swap, and the folder's new names
    /// after it, before the journal says what comes next (see `durable.rs`).
    #[test]
    fn an_update_is_on_the_disk_before_it_counts() {
        let Some(pkg) = package_name() else {
            return;
        };
        let src = temp_dir("durable-package");
        let zip = src.join(pkg);
        package(&zip, &[(&format!("candela/{PROGRAM}"), b"new program"), ("candela/extra.bin", b"extra")]);
        let bytes = fs::read(&zip).unwrap();
        let digest = format!("sha256:{}", sha256_file(&zip).unwrap());
        let dir = temp_dir("durable");
        fs::write(dir.join(PROGRAM), b"old program").unwrap();
        let cfg = UpdateConfig { repo: "o/r".into(), ..Default::default() };
        let (api, server) = serve(|api| vec![http("200 OK", &served(api, "v99.0.0", pkg, bytes.len(), &digest)), file(&bytes)]);
        durable::tests::take();
        one_shot(&cfg, &dir, Rights::default(), &api, true, None, &plain()).unwrap();
        server.join().unwrap();
        let synced = durable::tests::take();
        let folder = |s: &durable::Synced| matches!(s, durable::Synced::Dir(d, _) if *d == dir);
        let swapped = synced.iter().position(folder).expect("the program folder is flushed");
        let unpacked = dir.join(STAGING).join("files");
        for name in [PROGRAM, "extra.bin"] {
            let at = synced.iter().position(|s| *s == durable::Synced::File(unpacked.join(name)));
            assert!(at.is_some_and(|i| i < swapped), "{name} before the swap: {synced:?}");
        }
        // Flushed with the new files in place, the old program aside and the
        // journal of the swap there.
        let durable::Synced::Dir(_, names) = &synced[swapped] else { unreachable!() };
        for name in [PROGRAM.to_string(), format!("{PROGRAM}.old"), "extra.bin".into(), journal::FILE.into()] {
            assert!(names.contains(&name), "{name} in {names:?}");
        }
        // The one-shot updater's journal goes, and that is flushed too.
        assert!(
            matches!(synced.last(), Some(durable::Synced::Dir(d, names)) if *d == dir && !names.iter().any(|n| n == journal::FILE)),
            "{synced:?}"
        );
        assert_eq!(fs::read(dir.join(PROGRAM)).unwrap(), b"new program");
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&src);
    }

    #[test]
    fn a_package_whose_program_does_not_start_is_not_installed() {
        let Some(pkg) = package_name() else {
            return;
        };
        let src = temp_dir("no-start-package");
        let zip = src.join(pkg);
        package(&zip, &[(&format!("candela/{PROGRAM}"), b"broken program"), ("candela/extra.bin", b"extra")]);
        let bytes = fs::read(&zip).unwrap();
        let digest = format!("sha256:{}", sha256_file(&zip).unwrap());
        let dir = temp_dir("no-start");
        fs::write(dir.join(PROGRAM), b"old program").unwrap();
        let cfg = UpdateConfig { repo: "o/r".into(), ..Default::default() };
        let tried = Mutex::new(None);
        let program = |path: &Path, version: &str| {
            *lock(&tried) = Some((fs::read(path).unwrap(), version.to_string()));
            Err("Candela 99.0.0 doesn't start on this PC (it crashed)".to_string())
        };
        let checks = Checks { key: None, program: &program };
        let (api, server) = serve(|api| vec![http("200 OK", &served(api, "v99.0.0", pkg, bytes.len(), &digest)), file(&bytes)]);
        let err = one_shot(&cfg, &dir, Rights::default(), &api, true, None, &checks).unwrap_err();
        server.join().unwrap();
        assert!(err.contains("doesn't start"), "{err}");
        assert_eq!(lock(&tried).take(), Some((b"broken program".to_vec(), "99.0.0".to_string())), "the unpacked program");
        assert_eq!(fs::read(dir.join(PROGRAM)).unwrap(), b"old program");
        assert!(!dir.join("extra.bin").exists() && !dir.join(STAGING).exists() && journal::load(&dir).is_none());
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&src);
    }

    /// A release list with one release, `tag`, with its package `name` (GitHub's
    /// `digest`), `SHA256SUMS` and, if `signed`, `SHA256SUMS.minisig`, at the test
    /// server `api` (assets 7, 8 and 9).
    fn served_signed(api: &str, tag: &str, name: &str, digest: Option<&str>, signed: bool) -> String {
        let asset = |name: &str, i: u32, digest: Option<&str>| {
            json!({ "name": name, "size": 100, "digest": digest, "url": format!("{api}/repos/o/r/releases/assets/{i}") })
        };
        let mut assets = vec![asset(name, 7, digest), asset(SUMS, 8, None)];
        if signed {
            assets.push(asset(signature::SIGNATURE, 9, None));
        }
        json!([{ "tag_name": tag, "name": "", "body": "", "draft": false, "prerelease": false,
                 "html_url": "https://github.com/o/r/releases", "published_at": null, "assets": assets }])
        .to_string()
    }

    #[test]
    fn with_a_release_key_only_signed_checksums_count() {
        let Some(pkg) = package_name() else {
            return;
        };
        let src = temp_dir("signed-package");
        let zip = src.join(pkg);
        package(&zip, &[(&format!("candela/{PROGRAM}"), b"new program")]);
        let bytes = fs::read(&zip).unwrap();
        let hex = sha256_file(&zip).unwrap();
        let sums = format!("{hex}  {pkg}\n{}  Candela-Setup.exe\n", "1".repeat(64));
        let key = signature::test_key::TestKey::new();
        let public = key.public();
        let checks = Checks { key: Some(&public), program: &starts };
        let dir = temp_dir("signed");
        let cfg = UpdateConfig { repo: "o/r".into(), ..Default::default() };
        let install = |list: String, rest: Vec<Vec<u8>>| {
            fs::write(dir.join(PROGRAM), b"old program").unwrap();
            let (api, server) = serve(move |api| {
                let mut all = vec![http("200 OK", &list.replace("{api}", api))];
                all.extend(rest);
                all
            });
            let result = one_shot(&cfg, &dir, Rights::default(), &api, true, None, &checks);
            server.join().unwrap();
            result.map(|_| fs::read(dir.join(PROGRAM)).unwrap())
        };
        let list = |signed: bool, digest: Option<&str>| served_signed("{api}", "v99.0.0", pkg, digest, signed);
        let good = key.sign(sums.as_bytes(), "Candela v99.0.0 SHA256SUMS");

        // Signed with the key: installed (and GitHub's digest, when given, agrees).
        let digest = format!("sha256:{hex}");
        let done = install(list(true, Some(&digest)), vec![file(sums.as_bytes()), file(good.as_bytes()), file(&bytes)]);
        assert_eq!(done.unwrap(), b"new program");
        let done = install(list(true, None), vec![file(sums.as_bytes()), file(good.as_bytes()), file(&bytes)]);
        assert_eq!(done.unwrap(), b"new program", "without GitHub's digest");

        // Not signed: refused, even with GitHub's digest.
        let err = install(list(false, Some(&digest)), vec![file(sums.as_bytes())]).unwrap_err();
        assert!(err.contains("is not signed"), "{err}");
        // Signed with another key.
        let other = signature::test_key::TestKey::new().sign(sums.as_bytes(), "Candela v99.0.0 SHA256SUMS");
        let err = install(list(true, None), vec![file(sums.as_bytes()), file(other.as_bytes())]).unwrap_err();
        assert!(err.contains("not signed with Candela's release key"), "{err}");
        // Another release's signed checksums.
        let old = key.sign(sums.as_bytes(), "Candela v98.0.0 SHA256SUMS");
        let err = install(list(true, None), vec![file(sums.as_bytes()), file(old.as_bytes())]).unwrap_err();
        assert!(err.contains("another release"), "{err}");
        // Checksums changed after signing.
        let changed = sums.replace(&hex, &"2".repeat(64));
        let err = install(list(true, None), vec![file(changed.as_bytes()), file(good.as_bytes())]).unwrap_err();
        assert!(err.contains("not signed with Candela's release key"), "{err}");
        // GitHub's digest disagrees with the signed checksums.
        let wrong = format!("sha256:{}", "3".repeat(64));
        let err = install(list(true, Some(&wrong)), vec![file(sums.as_bytes()), file(good.as_bytes())]).unwrap_err();
        assert!(err.contains("doesn't match the signed"), "{err}");
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&src);
    }

    #[cfg(unix)]
    #[test]
    fn the_new_program_must_start_and_say_its_version() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("runs");
        let script = |name: &str, body: &str| {
            let path = dir.join(name);
            fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
            path
        };
        // A script just written can be "busy" while another test's process starts.
        let run = |path: &Path, version: &str| {
            let mut result = runs(path, version);
            for _ in 0..600 {
                match &result {
                    Err(e) if e.contains("busy") => {
                        std::thread::sleep(Duration::from_millis(50));
                        result = runs(path, version);
                    }
                    _ => break,
                }
            }
            result
        };
        let good = script("good", r#"[ "$1" = --version ] && echo "candela 9.9.9-rc.1""#);
        run(&good, "9.9.9-rc.1").unwrap();
        let err = run(&good, "9.9.10").unwrap_err();
        assert!(err.contains("9.9.10") && err.contains("candela 9.9.9-rc.1"), "{err}");
        let err = run(&script("fails", "echo 'candela 9.9.9'; exit 3"), "9.9.9").unwrap_err();
        assert!(err.contains("exit status: 3"), "{err}");
        let err = run(&dir.join("missing"), "9.9.9").unwrap_err();
        assert!(err.contains("doesn't start on this PC"), "{err}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn each_system_and_processor_has_its_package() {
        assert_eq!(package_for("windows", "x86_64"), Some("candela-windows-x64.zip"));
        assert_eq!(package_for("linux", "x86_64"), Some("candela-linux-x64.zip"));
        assert_eq!(package_for("macos", "aarch64"), Some("candela-macos-arm64.zip"));
        assert_eq!(package_for("macos", "x86_64"), Some("candela-macos-x64.zip"));
        assert_eq!(package_for("linux", "aarch64"), None);
        assert_eq!(package_for("windows", "aarch64"), None);
        // Every package the updater looks for is one the release scripts make.
        let script = include_str!("../../../scripts/package-release.sh");
        for (os, arch) in [("windows", "x86_64"), ("linux", "x86_64"), ("macos", "aarch64"), ("macos", "x86_64")] {
            let name = package_for(os, arch).unwrap();
            assert!(script.contains(name), "{name} in package-release.sh");
        }
    }

    #[test]
    fn the_package_files_are_the_release_scripts() {
        let script = include_str!("../../../scripts/package-release.sh");
        let windows = script
            .split_once("windows_files=\"")
            .and_then(|(_, rest)| rest.split_once('"'))
            .map(|(list, _)| list.split_whitespace().collect::<Vec<_>>())
            .expect("windows_files in package-release.sh");
        let linux = ["candela", "candelaw", "THIRD-PARTY-LICENSES.txt", "LICENSE.txt", "NOTICE.txt"];
        assert!(
            script.contains(r#"["candela", "candelaw", "THIRD-PARTY-LICENSES.txt", "LICENSE.txt", "NOTICE.txt"]"#),
            "the Linux package"
        );
        let expected: Vec<&str> = if cfg!(windows) { windows } else { linux.to_vec() };
        let mut ours: Vec<&str> = PACKAGE_FILES.iter().copied().filter(|f| *f != "README.txt").collect();
        let mut theirs = expected.clone();
        ours.sort_unstable();
        theirs.sort_unstable();
        assert_eq!(ours, theirs, "PACKAGE_FILES and scripts/package-release.sh list the same files");
        assert!(PACKAGE_FILES.contains(&PROGRAM) && PACKAGE_FILES.contains(&"README.txt"));
    }
}
