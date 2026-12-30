//! Downloads for the panel firmware dialogs (`/api/lcd/firmware/downloads`), each
//! only when the user presses its button, as a job the website follows:
//!
//! - **ASUS's firmware 0109**: ASUS's own zip from its download server (pinned
//!   address, size and SHA-256, the one ASUS's support site publishes). The image
//!   `ALDR4-S7R7-0109.bin` is taken out of it (the update program in the zip is a
//!   self-extracting archive: Candela reads it as an archive and never runs it) and
//!   kept only when its SHA-256 is the stock image's. Restore uses it directly, and
//!   it is the community patcher's input.
//! - **The community's tools** (X870E-LCD-Tool, GPL-3.0): from the newest
//!   release, asked from GitHub's public releases API, its patcher alone on Linux
//!   x86_64 (checked against GitHub's SHA-256 and to be such a program), else its
//!   package for this PC, saved unchanged when its SHA-256 is the one published
//!   with it. Candela never unpacks or runs
//!   it, and contains none of the project's code: the user runs their patcher.
//! - **The streaming firmware, made here** (Windows): ASUS's 0109 as above (or
//!   the copy saved before, checked again), then the patcher that ships beside
//!   `candela.exe` run on it and its output checked against the pinned SHA-256
//!   ([`super::firmware_patch`]). Saved as `ALDR4-S7R7-patched-0109.bin`, for the
//!   flash dialog's confirmed update.
//!
//! All are saved in `downloads` beside the settings file (Candela's data folder),
//! not in the user's Downloads folder: the service may run under another account
//! (a Windows service, root), whose Downloads folder isn't the user's, and the
//! folder beside the settings is the one it always owns. The website shows the path
//! and opens the folder on this PC.
//!
//! Every request goes over HTTPS to the source's own hosts only: redirects are
//! followed by hand, and one to any other host (or to plain HTTP) is refused before
//! anything is sent there. Sizes are capped, slow links time out (the update
//! client's settings, `update::agent_config`). A file that fails its check is
//! not kept. What is kept is written like every file of Candela's
//! (`candela_games::files`): with administrator rights, never through a link put
//! in the folder.

use crate::state::{AppState, lock};
use candela_lcd::drivers::asus_rog_lcd::firmware::{self, ImageKind};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use super::firmware::JobState;
use super::firmware_patch;

/// The folder beside the settings file the downloads are saved in.
pub const FOLDER: &str = "downloads";

/// The community project's releases page (shown as the link).
pub const TOOL_RELEASES: &str = "https://github.com/FireRat666/X870E-LCD-Tool/releases";
/// GitHub's public API for its releases (no token), newest first.
const TOOL_API: &str = "https://api.github.com/repos/FireRat666/X870E-LCD-Tool/releases?per_page=10";
/// The API, the release pages and GitHub's two download servers (release files
/// are sent on to `release-assets.githubusercontent.com`, earlier to `objects…`).
const TOOL_HOSTS: &[&str] = &[
    "api.github.com",
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
];
/// The package's name starts so: `x870e-lcd-tools-<os>-<arch>-<version>.tar.gz`.
const TOOL_PREFIX: &str = "x870e-lcd-tools-";
/// The patcher on its own, beside the package (since v0.1.0). Its name carries no
/// system: it is the package's Linux x86_64 program, byte for byte, so it is taken
/// on Linux x86_64 only and checked to be such a program before it is kept.
pub const PATCHER: &str = "x870e-lcd-patcher";
/// The largest patcher taken (v0.1.1-RC2's is 2.3 MB).
const MAX_PATCHER: u64 = 32 << 20;
/// The largest package taken (v0.1.0's is 19.8 MB).
const MAX_TOOL: u64 = 128 << 20;
/// The largest release list and checksum file read.
const MAX_LIST: u64 = 4 << 20;
const MAX_SUMS: u64 = 4 << 10;
/// Redirects followed per request.
const MAX_REDIRECTS: usize = 5;

/// ASUS's LCD firmware 0109 package for the ROG Crosshair X870E Extreme, as ASUS's
/// support site lists it ("ROG CROSSHAIR X870E EXTREME LCD Firmware v0109", tool
/// 1.0.0.13, 2025/09/03): address, size and SHA-256 (ASUS's published value).
pub const ASUS_URL: &str = "https://dlcdnets.asus.com/pub/ASUS/mb/SocketAM5/ROG_CROSSHAIR_X870E_EXTREME/ASUS_MB20245InchLCD_FW0109_UpdateTool_1.0.0.13.zip";
pub const ASUS_SIZE: u64 = 1_111_041;
pub const ASUS_SHA256: &str = "7d0f17ff087b1268ebd27a01e09d1c838fb6b2950ab6e86290079ed924a92c3a";
const ASUS_HOSTS: &[&str] = &["dlcdnets.asus.com"];
/// ASUS's support page for the board (shown when the download fails).
pub const ASUS_PAGE: &str = "https://rog.asus.com/motherboards/rog-crosshair/rog-crosshair-x870e-extreme/helpdesk_bios/";
/// The image in it, and the name it is saved under.
pub const ASUS_BIN: &str = "ALDR4-S7R7-0109.bin";
/// Its SHA-256: the stock image the driver's check knows (`firmware::check`
/// takes a file for ASUS's 0109 only when its SHA-256 is this).
pub const STOCK_IMAGE_SHA256: &str = "c65c8a73ed1234289975c0fb0c1128c2d4daa397306754365319c75df72897f9";
/// The largest update program read out of the zip (ASUS's is 1.3 MB).
const MAX_PROGRAM: u64 = 8 << 20;

/// What can be downloaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum What {
    /// ASUS's firmware 0109 (the image, taken out of ASUS's zip).
    #[serde(rename = "asus_0109")]
    Asus0109,
    /// The community's tools (their patcher among them).
    Tool,
    /// ASUS's 0109 patched by the bundled patcher (Windows), checked.
    #[serde(rename = "patched_0109")]
    Patched0109,
}

impl What {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "asus_0109" => Some(Self::Asus0109),
            "tool" => Some(Self::Tool),
            "patched_0109" => Some(Self::Patched0109),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    /// Asking GitHub for the newest release.
    Asking,
    Downloading,
    /// Checking the SHA-256 (and, for ASUS's zip, taking the image out).
    Checking,
    /// The bundled patcher runs on ASUS's image.
    Patching,
    /// Its output is checked against the pinned SHA-256.
    Verifying,
    Done,
}

/// Why a download failed, for the website's words and links.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Problem {
    /// The host couldn't be reached (offline, DNS, timeout).
    Offline,
    /// A redirect to a host that isn't the source's, or to plain HTTP.
    Refused,
    /// The server answered with an error.
    Http,
    /// The release has no package for this PC's system.
    NoAsset,
    /// No checksum published with the release.
    NoChecksum,
    /// The file isn't the expected one (size or SHA-256): not saved.
    Mismatch,
    /// Larger than Candela takes.
    TooLarge,
    /// The answer or the zip couldn't be read.
    Unreadable,
    /// The file couldn't be saved.
    Save,
    /// This Candela has no bundled patcher (not Windows, a development build), or
    /// not the one it was built with.
    NoPatcher,
    /// The patcher refused, failed or didn't finish.
    Patcher,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fail {
    pub problem: Problem,
    pub text: String,
}

pub(super) fn fail(problem: Problem, text: impl Into<String>) -> Fail {
    Fail { problem, text: text.into() }
}

/// One download, as the website shows it.
#[derive(Clone, Debug, Serialize)]
pub struct Download {
    pub id: u64,
    pub what: What,
    pub state: JobState,
    pub stage: Stage,
    /// The hosts it may contact.
    pub contacts: Vec<String>,
    pub received: u64,
    pub total: Option<u64>,
    /// The release's tag, or ASUS's version.
    pub version: Option<String>,
    pub prerelease: bool,
    /// The saved file's name and full path.
    pub name: Option<String>,
    pub path: Option<String>,
    pub sha256: Option<String>,
    /// What the SHA-256 was checked against, in words.
    pub checked: Option<String>,
    /// The release's page.
    pub release: Option<String>,
    pub problem: Option<Problem>,
    pub error: Option<String>,
}

/// A saved download.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Saved {
    pub path: PathBuf,
    pub name: String,
    pub version: String,
    pub prerelease: bool,
    pub sha256: String,
    pub checked: String,
    pub release: Option<String>,
}

/// Where the downloads come from: the real sources, or a test's local server.
#[derive(Clone, Debug)]
pub struct Sources {
    pub tool_api: String,
    pub tool_hosts: Vec<String>,
    pub asus_url: String,
    pub asus_size: u64,
    pub asus_sha256: String,
    pub asus_hosts: Vec<String>,
    /// The system and processor the package is picked for.
    pub os: String,
    pub arch: String,
    /// Plain HTTP and any port (a test's local server only).
    pub plain_http: bool,
    /// Any image passes ASUS's check (a test can't have ASUS's file).
    pub any_image: bool,
    /// The patcher the streaming firmware is made with (`None`: the bundled one).
    pub patcher: Option<firmware_patch::Bundled>,
    /// The SHA-256 the patcher's output must have (the pinned one, or a test's).
    pub patched_sha256: String,
}

impl Default for Sources {
    fn default() -> Self {
        let own = |hosts: &[&str]| hosts.iter().map(|h| (*h).to_string()).collect();
        Self {
            tool_api: TOOL_API.into(),
            tool_hosts: own(TOOL_HOSTS),
            asus_url: ASUS_URL.into(),
            asus_size: ASUS_SIZE,
            asus_sha256: ASUS_SHA256.into(),
            asus_hosts: own(ASUS_HOSTS),
            os: std::env::consts::OS.into(),
            arch: std::env::consts::ARCH.into(),
            plain_http: false,
            any_image: false,
            patcher: None,
            patched_sha256: firmware::PATCHER_OUTPUT_SHA256.into(),
        }
    }
}

/// The downloads since the service started (the last of each kind).
#[derive(Default)]
pub struct Downloads {
    jobs: Mutex<Vec<Download>>,
    next_id: AtomicU64,
    sources: Mutex<Option<Sources>>,
}

impl Downloads {
    pub fn job(&self, what: What) -> Option<Download> {
        lock(&self.jobs).iter().find(|j| j.what == what).cloned()
    }

    fn update(&self, id: u64, f: impl FnOnce(&mut Download)) {
        if let Some(j) = lock(&self.jobs).iter_mut().find(|j| j.id == id) {
            f(j);
        }
    }

    fn sources(&self) -> Sources {
        lock(&self.sources).clone().unwrap_or_default()
    }

    /// Downloads come from a test's local server.
    #[cfg(test)]
    pub fn use_sources(&self, s: Sources) {
        *lock(&self.sources) = Some(s);
    }
}

/// The folder the downloads are saved in: `downloads` beside the settings file.
pub fn folder(config_path: &Path) -> PathBuf {
    config_path.parent().unwrap_or(Path::new(".")).join(FOLDER)
}

/// ASUS's image as saved by an earlier download.
pub fn saved_image(config_path: &Path) -> PathBuf {
    folder(config_path).join(ASUS_BIN)
}

/// The streaming firmware as the bundled patcher made it.
pub fn saved_patched(config_path: &Path) -> PathBuf {
    folder(config_path).join(firmware_patch::PATCHED_BIN)
}

/// A saved image, as the status shows it: its path and size, when it is one.
fn saved_json(path: &Path) -> Value {
    fs::metadata(path)
        .ok()
        .filter(|m| m.is_file() && m.len() == firmware::IMAGE_LEN as u64)
        .map_or(Value::Null, |m| json!({ "path": path.display().to_string(), "size": m.len() }))
}

/// The patcher the streaming firmware is made with: a test's, else the bundled one.
fn patcher_of(src: &Sources) -> firmware_patch::Bundled {
    src.patcher.clone().unwrap_or_else(firmware_patch::bundled)
}

/// `GET /api/lcd/firmware/downloads`: the folder, what each download contacts,
/// ASUS's image if saved, and the last download of each kind.
pub fn status(s: &AppState) -> Value {
    let dir = folder(&s.config_path);
    let src = s.lcds.downloads.sources();
    let jobs = &s.lcds.downloads;
    let mut patcher = patcher_of(&src).json();
    patcher["project"] = json!(firmware_patch::PROJECT);
    patcher["licence"] = json!("GPL-3.0");
    patcher["output_sha256"] = json!(src.patched_sha256);
    json!({
        "folder": dir.display().to_string(),
        "folder_exists": dir.is_dir(),
        "platform": { "os": src.os, "arch": src.arch },
        "sources": {
            "tool": { "releases": TOOL_RELEASES, "contacts": src.tool_hosts },
            "asus_0109": {
                "url": src.asus_url, "page": ASUS_PAGE, "sha256": src.asus_sha256,
                "image": ASUS_BIN, "image_sha256": STOCK_IMAGE_SHA256, "contacts": src.asus_hosts,
            },
        },
        "patcher": patcher,
        "saved": {
            "asus_0109": saved_json(&saved_image(&s.config_path)),
            "patched_0109": saved_json(&saved_patched(&s.config_path)),
        },
        "jobs": {
            "tool": jobs.job(What::Tool), "asus_0109": jobs.job(What::Asus0109),
            "patched_0109": jobs.job(What::Patched0109),
        },
    })
}

/// Starts a download on a thread of its own; `Err` when the same one runs. Only
/// in answer to the user's button.
pub fn start(s: &Arc<AppState>, what: What) -> Result<Download, String> {
    let jobs = &s.lcds.downloads;
    let src = jobs.sources();
    let job = {
        let mut list = lock(&jobs.jobs);
        if list.iter().any(|j| j.what == what && j.state == JobState::Running) {
            return Err("That download is already running.".into());
        }
        let job = Download {
            id: jobs.next_id.fetch_add(1, Ordering::SeqCst) + 1,
            what,
            state: JobState::Running,
            stage: if what == What::Tool { Stage::Asking } else { Stage::Downloading },
            contacts: match what {
                What::Tool => src.tool_hosts.clone(),
                What::Asus0109 | What::Patched0109 => src.asus_hosts.clone(),
            },
            received: 0,
            total: None,
            version: None,
            prerelease: false,
            name: None,
            path: None,
            sha256: None,
            checked: None,
            release: None,
            problem: None,
            error: None,
        };
        list.retain(|j| j.what != what);
        list.push(job.clone());
        job
    };
    let st = Arc::clone(s);
    let id = job.id;
    std::thread::Builder::new()
        .name("lcd-firmware-download".into())
        .spawn(move || run(&st, id, what, &src))
        .map_err(|e| {
            jobs.update(id, |j| {
                j.state = JobState::Failed;
                j.error = Some(format!("cannot start its thread: {e}"));
            });
            format!("Cannot start the download: {e}")
        })?;
    Ok(job)
}

fn run(s: &AppState, id: u64, what: What, src: &Sources) {
    let jobs = &s.lcds.downloads;
    let dir = folder(&s.config_path);
    let progress = |stage: Stage, received: u64, total: Option<u64>| {
        jobs.update(id, |j| {
            j.stage = stage;
            j.received = received;
            j.total = total;
        })
    };
    let result = match what {
        What::Tool => {
            let net = Net::new(&src.tool_hosts, src.plain_http);
            fetch_tool(&net, &src.tool_api, &src.os, &src.arch, &dir, &progress)
        }
        What::Asus0109 => {
            let net = Net::new(&src.asus_hosts, src.plain_http);
            let any = src.any_image;
            let check = move |bytes: Vec<u8>| check_stock(bytes, any);
            fetch_asus(&net, &src.asus_url, src.asus_size, &src.asus_sha256, &check, &dir, &progress)
        }
        What::Patched0109 => make_patched(src, &dir, &progress),
    };
    jobs.update(id, |j| match result {
        Ok(saved) => {
            j.state = JobState::Done;
            j.stage = Stage::Done;
            j.version = Some(saved.version);
            j.prerelease = saved.prerelease;
            j.name = Some(saved.name);
            j.path = Some(saved.path.display().to_string());
            j.sha256 = Some(saved.sha256);
            j.checked = Some(saved.checked);
            j.release = saved.release;
        }
        Err(f) => {
            tracing::warn!("panel firmware download ({what:?}) failed: {}", f.text);
            j.state = JobState::Failed;
            j.problem = Some(f.problem);
            j.error = Some(f.text);
            if what == What::Tool {
                j.release.get_or_insert_with(|| TOOL_RELEASES.into());
            }
        }
    });
}

/// ASUS's image passes when [`firmware::check`] says it is the stock 0109 (its
/// SHA-256 is the stock image's).
fn check_stock(bytes: Vec<u8>, any: bool) -> Result<String, String> {
    if any {
        return Ok(sha256_hex(&bytes));
    }
    let img = firmware::check(bytes)?;
    if img.kind() != ImageKind::Stock0109 || img.sha256() != STOCK_IMAGE_SHA256 {
        return Err("the image in ASUS's package isn't ASUS's firmware 0109".into());
    }
    Ok(img.sha256().to_string())
}

/// The streaming firmware in one go: the bundled patcher (refused before anything
/// is downloaded when there is none), ASUS's image (the saved copy when it is still
/// ASUS's, else downloaded), then the patcher's run and its checked output.
pub(super) fn make_patched(src: &Sources, dir: &Path, progress: &dyn Fn(Stage, u64, Option<u64>)) -> Result<Saved, Fail> {
    let (program, program_sha256) = match patcher_of(src) {
        firmware_patch::Bundled::Here { program, sha256 } => (program, sha256),
        firmware_patch::Bundled::NotThisSystem => {
            return Err(fail(
                Problem::NoPatcher,
                "Candela makes the streaming firmware itself on Windows only. Here, run X870E-LCD-Tool's patcher \
                 yourself and pick its file.",
            ));
        }
        firmware_patch::Bundled::Missing { expected } => {
            return Err(fail(
                Problem::NoPatcher,
                format!(
                    "This Candela has no patcher beside it ({} is missing: a development build, or the file was \
                     deleted). Install Candela again, or run X870E-LCD-Tool's patcher yourself and pick its file.",
                    expected.display()
                ),
            ));
        }
    };
    let any = src.any_image;
    let stock_sha256 = |bytes: &[u8]| if any { sha256_hex(bytes) } else { STOCK_IMAGE_SHA256.to_string() };
    // ASUS's image: the copy saved before, when it still is ASUS's.
    let saved = dir.join(ASUS_BIN);
    progress(Stage::Checking, 0, None);
    let reused = candela_games::files::read(&saved, firmware::IMAGE_LEN as u64)
        .ok()
        .filter(|b| check_stock(b.clone(), any).is_ok());
    let stock = match reused {
        Some(b) => b,
        None => {
            let net = Net::new(&src.asus_hosts, src.plain_http);
            let check = move |bytes: Vec<u8>| check_stock(bytes, any);
            let got = fetch_asus(&net, &src.asus_url, src.asus_size, &src.asus_sha256, &check, dir, progress)?;
            candela_games::files::read(&got.path, firmware::IMAGE_LEN as u64)
                .map_err(|e| fail(Problem::Save, format!("Couldn't read {} again: {e}", got.path.display())))?
        }
    };
    let plan = firmware_patch::Plan {
        program,
        program_sha256,
        stock_sha256: stock_sha256(&stock),
        output_sha256: src.patched_sha256.clone(),
        time_limit: firmware_patch::TIME_LIMIT,
    };
    firmware_patch::make(&plan, dir, &stock, progress)
}

/* ───────────────────────────── HTTPS ───────────────────────────── */

/// The HTTPS client of one source: its hosts only, redirects followed by hand.
pub struct Net {
    agent: ureq::Agent,
    hosts: Vec<String>,
    plain_http: bool,
}

impl Net {
    pub fn new(hosts: &[String], plain_http: bool) -> Self {
        let agent = crate::update::agent_config()
            .https_only(!plain_http)
            .max_redirects(0)
            .build()
            .into();
        Self { agent, hosts: hosts.to_vec(), plain_http }
    }

    /// The host of `url` when it may be contacted: HTTPS (no port but 443, no user
    /// name) on one of the source's hosts.
    fn allowed(&self, url: &str) -> Result<String, Fail> {
        let refused = |why: &str| fail(Problem::Refused, format!("Candela didn't follow the address {url}: {why}."));
        let uri: ureq::http::Uri = url.parse().map_err(|_| refused("it isn't a web address"))?;
        let auth = uri.authority().ok_or_else(|| refused("it isn't a web address"))?;
        if auth.as_str().contains('@') {
            return Err(refused("it has a user name in it"));
        }
        let https = uri.scheme_str() == Some("https");
        if !https && !(self.plain_http && uri.scheme_str() == Some("http")) {
            return Err(refused("only HTTPS is used"));
        }
        if !self.plain_http && uri.port_u16().is_some_and(|p| p != 443) {
            return Err(refused("it names another port"));
        }
        let host = auth.host().to_ascii_lowercase();
        if !self.hosts.contains(&host) {
            return Err(refused(&format!("{host} isn't one of the source's servers ({})", self.hosts.join(", "))));
        }
        Ok(host)
    }

    /// GETs `url`, following redirects on the source's hosts only.
    fn get(&self, url: &str, accept: &str) -> Result<ureq::http::Response<ureq::Body>, Fail> {
        let mut url = url.to_string();
        for _ in 0..=MAX_REDIRECTS {
            let host = self.allowed(&url)?;
            let resp = self
                .agent
                .get(&url)
                .header("Accept", accept)
                .call()
                .map_err(|e| unreachable_text(&host, &e))?;
            let status = resp.status().as_u16();
            match status {
                200..=299 => return Ok(resp),
                301 | 302 | 303 | 307 | 308 => {
                    let to = resp
                        .headers()
                        .get("location")
                        .and_then(|v| v.to_str().ok())
                        .ok_or_else(|| fail(Problem::Http, format!("{host} sent a redirect without an address")))?;
                    url = resolve(&url, to);
                }
                403 | 429 if host == "api.github.com" => {
                    return Err(fail(
                        Problem::Http,
                        "GitHub refused the request: it allows 60 questions an hour from one address \
                         without an account. Try again later, or use the releases page.",
                    ));
                }
                404 => return Err(fail(Problem::Http, format!("{host} says the file isn't there (404)."))),
                _ => return Err(fail(Problem::Http, format!("{host} answered HTTP {status}."))),
            }
        }
        Err(fail(Problem::Http, "Too many redirects."))
    }

    /// A small file, read whole (at most `limit` bytes).
    fn bytes(&self, url: &str, accept: &str, limit: u64, progress: &dyn Fn(u64, Option<u64>)) -> Result<Vec<u8>, Fail> {
        let resp = self.get(url, accept)?;
        let total = resp.body().content_length();
        if total.is_some_and(|n| n > limit) {
            return Err(fail(Problem::TooLarge, format!("The file is larger than Candela takes ({limit} bytes).")));
        }
        let mut reader = resp.into_body().into_with_config().limit(limit + 1).reader();
        let mut out = Vec::new();
        let mut buf = vec![0u8; 64 << 10];
        loop {
            let n = reader.read(&mut buf).map_err(|e| broken(&e))?;
            if n == 0 {
                break;
            }
            out.extend_from_slice(&buf[..n]);
            if out.len() as u64 > limit {
                return Err(fail(Problem::TooLarge, format!("The file is larger than Candela takes ({limit} bytes).")));
            }
            progress(out.len() as u64, total);
        }
        Ok(out)
    }

    /// Downloads into `to`, checking size and SHA-256 first: only a file of `size`
    /// bytes with SHA-256 `sha256` is saved. It is written like every file of
    /// Candela's (`candela_games::files::write`): through a new temporary file of
    /// its own, and with administrator rights never through a link someone put in
    /// the folder, or in the file's place.
    fn file(&self, url: &str, to: &Path, size: u64, sha256: &str, progress: &dyn Fn(u64, Option<u64>)) -> Result<(), Fail> {
        let resp = self.get(url, "application/octet-stream")?;
        if let Some(n) = resp.body().content_length()
            && n != size
        {
            return Err(fail(Problem::Mismatch, format!("The server sends {n} bytes where the release lists {size}, so it wasn't saved.")));
        }
        let mut hasher = Sha256::new();
        let mut reader = resp.into_body().into_with_config().limit(size + 1).reader();
        let mut buf = vec![0u8; 64 << 10];
        let mut all = Vec::new();
        loop {
            let n = reader.read(&mut buf).map_err(|e| broken(&e))?;
            if n == 0 {
                break;
            }
            if (all.len() + n) as u64 > size {
                return Err(fail(Problem::Mismatch, format!("The server sent more than the {size} bytes the release lists, so it wasn't saved.")));
            }
            hasher.update(&buf[..n]);
            all.extend_from_slice(&buf[..n]);
            progress(all.len() as u64, Some(size));
        }
        let got = hex(&hasher.finalize());
        if all.len() as u64 != size || got != sha256 {
            return Err(fail(
                Problem::Mismatch,
                format!(
                    "The download doesn't match its published checksum (SHA-256 {got}, expected {sha256}), \
                     so it wasn't saved. Try again; if it keeps happening, get it from the releases page."
                ),
            ));
        }
        save(to, &all)
    }
}

/// Saves a checked download, creating the folder when it is missing.
fn save(to: &Path, bytes: &[u8]) -> Result<(), Fail> {
    candela_games::files::write(to, bytes).map_err(|e| fail(Problem::Save, format!("Couldn't save {}: {e}", to.display())))
}

/// A redirect's address, absolute (`https://…`, `//host/…`, `/path` on the same host).
fn resolve(base: &str, to: &str) -> String {
    if to.starts_with("https://") || to.starts_with("http://") {
        return to.to_string();
    }
    let (scheme, rest) = base.split_once("://").unwrap_or(("https", base));
    if let Some(net) = to.strip_prefix("//") {
        return format!("{scheme}://{net}");
    }
    let authority = rest.split('/').next().unwrap_or("");
    if to.starts_with('/') {
        format!("{scheme}://{authority}{to}")
    } else {
        // Relative to the folder: GitHub and ASUS never send these.
        let folder = base.rsplit_once('/').map_or(base, |(f, _)| f);
        format!("{folder}/{to}")
    }
}

/// A failed connection in words.
fn unreachable_text(host: &str, e: &ureq::Error) -> Fail {
    match e {
        ureq::Error::HostNotFound | ureq::Error::ConnectionFailed | ureq::Error::Io(_) | ureq::Error::Timeout(_) => fail(
            Problem::Offline,
            format!("Candela couldn't reach {host}. Check that this PC is online, then try again. ({e})"),
        ),
        ureq::Error::RequireHttpsOnly(_) => fail(Problem::Refused, format!("{host}: only HTTPS is used.")),
        _ => fail(Problem::Http, format!("The request to {host} failed: {e}")),
    }
}

/// A download cut off in words.
fn broken(e: &std::io::Error) -> Fail {
    fail(Problem::Offline, format!("The download was cut off: {e}. Check that this PC is online, then try again."))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub(super) fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

/* ─────────────────────── The community's tools ─────────────────────── */

/// A release's file, as GitHub's API lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asset {
    pub name: String,
    pub size: u64,
    pub url: String,
    /// GitHub's own `sha256:<hex>`, when it lists one.
    pub digest: Option<String>,
}

fn assets_of(release: &Value) -> Vec<Asset> {
    release["assets"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|a| {
                    Some(Asset {
                        name: a["name"].as_str()?.to_string(),
                        size: a["size"].as_u64()?,
                        url: a["browser_download_url"].as_str()?.to_string(),
                        digest: a["digest"]
                            .as_str()
                            .and_then(|d| d.strip_prefix("sha256:"))
                            .map(str::to_ascii_lowercase),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// A file name that is safe to save as is: letters, digits, `.`, `-`, `_`.
fn plain_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 160
        && !name.starts_with('.')
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
}

/// The package for `os`/`arch`: `x870e-lcd-tools-<os>-<arch>-*.tar.gz` (or `.zip`).
pub fn pick_asset<'a>(assets: &'a [Asset], os: &str, arch: &str) -> Option<&'a Asset> {
    let os_word = match os {
        "linux" => "linux",
        "windows" => "windows",
        "macos" => "macos",
        _ => return None,
    };
    let arch_words: &[&str] = match arch {
        "x86_64" => &["x86_64", "amd64", "x64"],
        "aarch64" => &["aarch64", "arm64"],
        _ => return None,
    };
    assets.iter().find(|a| {
        let n = a.name.to_ascii_lowercase();
        let Some(rest) = n.strip_prefix(TOOL_PREFIX).and_then(|r| r.strip_prefix(os_word)).and_then(|r| r.strip_prefix('-')) else {
            return false;
        };
        arch_words.iter().any(|w| rest.strip_prefix(w).is_some_and(|r| r.starts_with('-')))
            && (n.ends_with(".tar.gz") || n.ends_with(".zip"))
            && plain_name(&a.name)
    })
}

/// Whether the file at `path` starts as a 64-bit little-endian x86-64 ELF program.
fn linux_x86_64_program(path: &Path) -> bool {
    let mut head = [0u8; 20];
    fs::File::open(path).and_then(|mut f| f.read_exact(&mut head)).is_ok()
        && head[..4] == *b"\x7fELF"
        && head[4] == 2
        && head[5] == 1
        && head[18..20] == [0x3e, 0x00]
}

/// The SHA-256 a `.sha256` file gives for `name`: `<hex>` alone, or `<hex>  <name>`.
pub fn sha256_for(text: &str, name: &str) -> Option<String> {
    let mut words = text.split_whitespace();
    let hash = words.next()?;
    if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    match words.next() {
        Some(file) if file.trim_start_matches('*') != name => None,
        _ => Some(hash.to_ascii_lowercase()),
    }
}

/// What a system is called in messages.
fn system_name(os: &str, arch: &str) -> String {
    let os = match os {
        "windows" => "Windows",
        "linux" => "Linux",
        "macos" => "macOS",
        other => other,
    };
    format!("{os} ({arch})")
}

/// Downloads the newest release's package for `os`/`arch` into `dir`, checked
/// against the SHA-256 published with it (its `.sha256` file; GitHub's digest must
/// agree, and stands in when there is no file).
pub fn fetch_tool(
    net: &Net,
    api: &str,
    os: &str,
    arch: &str,
    dir: &Path,
    progress: &dyn Fn(Stage, u64, Option<u64>),
) -> Result<Saved, Fail> {
    progress(Stage::Asking, 0, None);
    let list = net.bytes(api, "application/vnd.github+json", MAX_LIST, &|_, _| {})?;
    let list: Value = serde_json::from_slice(&list)
        .map_err(|e| fail(Problem::Unreadable, format!("GitHub's list of releases couldn't be read: {e}")))?;
    let release = list
        .as_array()
        .and_then(|l| l.iter().find(|r| r["draft"].as_bool() != Some(true)))
        .ok_or_else(|| fail(Problem::Http, "The project has no releases yet."))?;
    let tag = release["tag_name"].as_str().unwrap_or("?").to_string();
    let prerelease = release["prerelease"].as_bool() == Some(true);
    let page = release["html_url"]
        .as_str()
        .filter(|u| u.starts_with("https://github.com/"))
        .map(str::to_string);
    let assets = assets_of(release);
    // The patcher alone is all the user needs (Candela flashes itself): a tenth of
    // the package. Only with GitHub's checksum; without one, the package.
    if os == "linux" && arch == "x86_64"
        && let Some(p) = assets.iter().find(|a| a.name == PATCHER && a.digest.is_some())
    {
        if p.size > MAX_PATCHER {
            return Err(fail(Problem::TooLarge, format!("{} is larger than Candela takes ({} bytes).", p.name, p.size)));
        }
        let sha256 = p.digest.clone().unwrap_or_default();
        let to = dir.join(PATCHER);
        progress(Stage::Downloading, 0, Some(p.size));
        net.file(&p.url, &to, p.size, &sha256, &|n, t| progress(Stage::Downloading, n, t))?;
        progress(Stage::Checking, p.size, Some(p.size));
        if !linux_x86_64_program(&to) {
            let _ = candela_games::files::remove(&to);
            return Err(fail(
                Problem::Mismatch,
                format!("{PATCHER} in release {tag} isn't a Linux x86_64 program, so it was deleted. Get the package from the releases page."),
            ));
        }
        // Runnable by the user, as it would be unpacked from the package; the
        // bytes stay unchanged.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&to, fs::Permissions::from_mode(0o755));
        }
        progress(Stage::Done, p.size, Some(p.size));
        return Ok(Saved {
            path: to,
            name: PATCHER.to_string(),
            version: tag,
            prerelease,
            sha256,
            checked: "Matches the SHA-256 GitHub lists for the release's file.".to_string(),
            release: page,
        });
    }
    let asset = pick_asset(&assets, os, arch).ok_or_else(|| {
        fail(
            Problem::NoAsset,
            format!(
                "Release {tag} has no download for {}. Its tools are published for Linux (x86_64) only; \
                 see the releases page for what there is.",
                system_name(os, arch)
            ),
        )
    })?;
    if asset.size > MAX_TOOL {
        return Err(fail(Problem::TooLarge, format!("{} is larger than Candela takes ({} bytes).", asset.name, asset.size)));
    }
    let sums_name = format!("{}.sha256", asset.name);
    let (sha256, checked) = match assets.iter().find(|a| a.name == sums_name) {
        Some(sums) => {
            let text = net.bytes(&sums.url, "application/octet-stream", MAX_SUMS, &|_, _| {})?;
            let text = String::from_utf8_lossy(&text);
            let hash = sha256_for(&text, &asset.name).ok_or_else(|| {
                fail(Problem::NoChecksum, format!("{sums_name} has no SHA-256 for {}, so it wasn't downloaded.", asset.name))
            })?;
            if asset.digest.as_ref().is_some_and(|d| *d != hash) {
                return Err(fail(
                    Problem::Mismatch,
                    format!("{sums_name} and GitHub's own checksum disagree, so {} wasn't downloaded.", asset.name),
                ));
            }
            (hash, format!("Matches the SHA-256 in {sums_name}, published with the release."))
        }
        None => match &asset.digest {
            Some(d) => (d.clone(), "Matches the SHA-256 GitHub lists for the release's file.".to_string()),
            None => {
                return Err(fail(
                    Problem::NoChecksum,
                    format!("Release {tag} publishes no checksum for {}, so Candela doesn't download it.", asset.name),
                ));
            }
        },
    };
    let to = dir.join(&asset.name);
    progress(Stage::Downloading, 0, Some(asset.size));
    net.file(&asset.url, &to, asset.size, &sha256, &|n, t| progress(Stage::Downloading, n, t))?;
    progress(Stage::Done, asset.size, Some(asset.size));
    Ok(Saved {
        path: to,
        name: asset.name.clone(),
        version: tag,
        prerelease,
        sha256,
        checked,
        release: page,
    })
}

/* ─────────────────────────── ASUS's 0109 ─────────────────────────── */

/// The image in ASUS's zip: `ALDR4-S7R7-0109.bin`, in the zip itself or in the
/// self-extracting update program in it (read as an archive, never run).
pub fn image_in_zip(zip: &[u8]) -> Result<Vec<u8>, String> {
    let unreadable = |e: zip::result::ZipError| format!("ASUS's package couldn't be read: {e}");
    let mut outer = zip::ZipArchive::new(Cursor::new(zip)).map_err(unreadable)?;
    if let Some(img) = image_in(&mut outer)? {
        return Ok(img);
    }
    for i in 0..outer.len() {
        let mut entry = outer.by_index(i).map_err(unreadable)?;
        let name = entry.name().map(|n| n.to_ascii_lowercase()).unwrap_or_default();
        if !entry.is_file() || !name.ends_with(".exe") {
            continue;
        }
        if entry.size() > MAX_PROGRAM {
            return Err("ASUS's package has an update program larger than expected.".into());
        }
        let mut program = Vec::new();
        entry
            .by_ref()
            .take(MAX_PROGRAM + 1)
            .read_to_end(&mut program)
            .map_err(|e| format!("ASUS's package couldn't be read: {e}"))?;
        drop(entry);
        let Ok(mut inner) = zip::ZipArchive::new(Cursor::new(program.as_slice())) else {
            continue;
        };
        if let Some(img) = image_in(&mut inner)? {
            return Ok(img);
        }
    }
    Err(format!("ASUS's package has no {ASUS_BIN}."))
}

fn image_in<R: Read + std::io::Seek>(archive: &mut zip::ZipArchive<R>) -> Result<Option<Vec<u8>>, String> {
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| format!("ASUS's package couldn't be read: {e}"))?;
        let full = entry.name().map(|n| n.into_owned()).unwrap_or_default();
        let name = full.rsplit(['/', '\\']).next().unwrap_or("");
        if !entry.is_file() || name != ASUS_BIN {
            continue;
        }
        let len = firmware::IMAGE_LEN as u64;
        if entry.size() != len {
            return Err(format!("{ASUS_BIN} in ASUS's package has {} bytes, not {len}.", entry.size()));
        }
        let mut out = Vec::with_capacity(firmware::IMAGE_LEN);
        entry
            .by_ref()
            .take(len + 1)
            .read_to_end(&mut out)
            .map_err(|e| format!("{ASUS_BIN} couldn't be read: {e}"))?;
        if out.len() as u64 != len {
            return Err(format!("{ASUS_BIN} in ASUS's package is damaged."));
        }
        return Ok(Some(out));
    }
    Ok(None)
}

/// Downloads ASUS's zip (`size` bytes, SHA-256 `sha256`), takes the image out,
/// has `check` pass it, and saves it as `dir/ALDR4-S7R7-0109.bin`. The zip itself
/// stays in memory only; nothing is saved unless every check passes.
pub fn fetch_asus(
    net: &Net,
    url: &str,
    size: u64,
    sha256: &str,
    check: &dyn Fn(Vec<u8>) -> Result<String, String>,
    dir: &Path,
    progress: &dyn Fn(Stage, u64, Option<u64>),
) -> Result<Saved, Fail> {
    progress(Stage::Downloading, 0, Some(size));
    let zip = net.bytes(url, "application/zip, application/octet-stream", size, &|n, _| {
        progress(Stage::Downloading, n, Some(size))
    })?;
    progress(Stage::Checking, zip.len() as u64, Some(size));
    let got = sha256_hex(&zip);
    if zip.len() as u64 != size || got != sha256 {
        return Err(fail(
            Problem::Mismatch,
            format!(
                "The file from ASUS isn't the one ASUS publishes (SHA-256 {got}, expected {sha256}), so it was \
                 deleted and nothing was flashed. Try again later, or get it from ASUS's support page."
            ),
        ));
    }
    let image = image_in_zip(&zip).map_err(|e| fail(Problem::Unreadable, e))?;
    let image_sha = check(image.clone()).map_err(|e| {
        fail(Problem::Mismatch, format!("{e}, so it was deleted and nothing was flashed."))
    })?;
    let to = dir.join(ASUS_BIN);
    save(&to, &image)?;
    progress(Stage::Done, size, Some(size));
    Ok(Saved {
        path: to,
        name: ASUS_BIN.into(),
        version: "0109".into(),
        prerelease: false,
        sha256: image_sha,
        checked: "ASUS's package matches the SHA-256 ASUS publishes, and the image in it is ASUS's firmware 0109."
            .into(),
        release: None,
    })
}

#[cfg(test)]
#[path = "firmware_download_tests.rs"]
mod tests;
