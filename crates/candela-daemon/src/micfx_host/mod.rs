//! Candela's audio plugin on a Windows microphone or output: the host of the
//! Audio effects (docs/protocols/windows-capture-apo.md for microphones,
//! windows-render-apo.md for outputs). The plugin itself is `crates/candela-apo`
//! (`candela_apo.dll`, shipped next to `candela.exe`); Windows' audio engine runs
//! it on the microphones and outputs Candela puts it on, so every app's recording
//! from them, and every app's sound played to them, passes through the effects.
//!
//! - **The jobs** (`plan.rs`): add the plugin to a microphone or an output, allow
//!   unsigned audio plugins (the one button that sets Windows' protected-mode
//!   value, shared by microphones and outputs), remove it from one, remove it
//!   everywhere (Candela's uninstaller), and renew it everywhere after an update
//!   (Setup, in an installation for all users). They change machine-wide keys and files,
//!   so they run in `candela.exe --micfx-host <job> [<endpoint id>]` with
//!   administrator rights, started by the service through Windows' permission
//!   prompt when the user presses the window's button, and only then; the exit
//!   code is the job's [`plan::Code`]. The rules are plain code over a machine
//!   they can't step outside of, tested everywhere; the Windows calls are
//!   `win.rs`.
//! - **Settings** go to the plugin through the registry (section 6.2): the service,
//!   as the user, writes each added device's settings (`candela_micfx::file`'s
//!   format) as a value named after its endpoint GUID in Candela's `Settings` key
//!   for microphones or for outputs, which the add job lets the signed-in users
//!   write; the plugin watches the key. An output's settings carry its bypass:
//!   effects off means the plugin passes the sound on untouched.
//! - **Status** comes back the same way: the plugin writes what it does (loaded,
//!   locked format, delay, blocks, dry blocks, the noise remover) to the `Status`
//!   key, and the window shows it ([`Host`]).
//! - **Noise removal's health** (`noise_health` in [`Host`]): whether noise removal
//!   that is on really works, as the plugin's watch found it (it rebuilds the
//!   remover or the effects itself, with a backoff, and reports the last restart
//!   with its reason), in words; and the service's own check that the plugin runs
//!   the noise removal the settings ask for ([`expect_noise`]).
//! - **The demo** (`demo.rs`): in demo mode, with made-up sound devices, a
//!   pretended plugin takes the buttons instead, and nothing on the PC changes.

pub mod demo;
#[allow(dead_code)]
#[path = "../../../candela-apo/src/ids.rs"]
pub mod ids;
#[cfg_attr(not(windows), allow(dead_code))]
pub mod plan;
#[cfg(windows)]
pub mod sound_win;
#[cfg(windows)]
mod win;

#[cfg(windows)]
pub use win::{add_on_name, added, can_add, helper, observe, run_job, write_settings};

// Elsewhere the plugin isn't available (`available`), and the service never gets
// this far.
#[cfg(not(windows))]
pub fn added(_endpoint: &Endpoint) -> bool {
    false
}

#[cfg(not(windows))]
pub fn observe(endpoint: &Endpoint) -> Observed {
    Observed::new(endpoint.flow())
}

#[cfg(not(windows))]
pub fn run_job(_job: Job, _endpoint: Option<&Endpoint>) -> Result<Code, String> {
    Err(available().err().unwrap_or("not available here").to_string())
}

#[cfg(not(windows))]
pub fn write_settings(_endpoint: &Endpoint, _text: &str) -> Result<(), String> {
    Err(available().err().unwrap_or("not available here").to_string())
}

#[cfg(not(windows))]
pub fn add_on_name(_endpoint: &Endpoint) -> Option<String> {
    None
}

#[cfg(not(windows))]
pub fn can_add(_endpoint: &Endpoint) -> Result<ids::Slot, Code> {
    Err(Code::Failed)
}

use candela_micfx::{Health, Problem};
use ids::{Flow, Status};
use plan::{Code, Endpoint, PLUGIN_PREFIX};
use serde::Serialize;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

// The helper's arguments and the plugin's file name serve the Windows code
// (`win.rs`, main.rs's `--micfx-host`) and the tests; elsewhere they go unused.

/// The elevated helper's first argument.
#[cfg_attr(not(windows), allow(dead_code))]
pub const ARG: &str = "--micfx-host";

/// What the elevated helper does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub enum Job {
    /// Add the plugin to a microphone or an output.
    Add,
    /// Set Windows' protected-mode value to 1 (as found recorded), then add.
    AllowUnsigned,
    /// Take it off a microphone or an output (and everything shared, after the
    /// last one).
    Remove,
    /// Take it off every microphone and output (Candela's uninstaller).
    RemoveAll,
    /// Put this build's plugin in place of an older one on every microphone
    /// and output (Setup, after an update; [`plan::renew`]).
    Renew,
}

#[cfg_attr(not(windows), allow(dead_code))]
impl Job {
    pub const ALL: [Job; 5] = [Job::Add, Job::AllowUnsigned, Job::Remove, Job::RemoveAll, Job::Renew];

    pub fn word(self) -> &'static str {
        match self {
            Job::Add => "add",
            Job::AllowUnsigned => "allow-unsigned",
            Job::Remove => "remove",
            Job::RemoveAll => "remove-all",
            Job::Renew => "renew",
        }
    }

    pub fn from_word(word: &str) -> Option<Job> {
        Job::ALL.into_iter().find(|j| j.word() == word)
    }

    /// Whether the job works on one endpoint (named after the job's word).
    fn takes_endpoint(self) -> bool {
        !matches!(self, Job::RemoveAll | Job::Renew)
    }
}

/// The helper's arguments for `job` (after the program): `--micfx-host add
/// {0.0.1.00000000}.{…}` for a microphone, `{0.0.0.00000000}.{…}` for an output.
/// The id is an endpoint's ([`Endpoint::parse`] took it), so it holds no space or
/// quote.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn helper_args(job: Job, endpoint: Option<&Endpoint>) -> String {
    match endpoint {
        Some(e) if job.takes_endpoint() => format!("{ARG} {} {}", job.word(), e.id()),
        _ => format!("{ARG} {}", job.word()),
    }
}

/// The job and its endpoint (a microphone or an output) from the helper's
/// arguments (those after [`ARG`]); `None` for anything else.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn parse_helper_args(args: &[String]) -> Option<(Job, Option<Endpoint>)> {
    let job = Job::from_word(args.first()?)?;
    match (job.takes_endpoint(), args.get(1..)?) {
        (true, [id]) => Some((job, Some(Endpoint::parse(id)?))),
        (false, []) => Some((job, None)),
        _ => None,
    }
}

/// The SHA-256 (hex) of the plugin this build ships, recorded when it was built:
/// `scripts/build-windows.sh` builds `candela_apo.dll` first and passes its hash
/// to the service's build. `None` in a build without the plugin.
pub fn pinned() -> Option<&'static str> {
    option_env!("CANDELA_APO_SHA256")
        .map(str::trim)
        .filter(|h| h.len() == 64 && h.chars().all(|c| c.is_ascii_hexdigit()))
}

/// The plugin's file name in its folder for Candela `version` and the plugin's
/// hash: a new name for every build, since Windows can't replace a file the
/// engine has loaded (section 7.7).
#[cfg_attr(not(windows), allow(dead_code))]
pub fn plugin_file_name(version: &str, sha256: &str) -> String {
    let version: String = version.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    let short: String = sha256.chars().take(8).collect::<String>().to_ascii_lowercase();
    format!("{PLUGIN_PREFIX}{version}_{short}.dll")
}

/// Whether a plugin of level `level` (as [`file_level`] read it) is older than
/// this build's ([`ids::PLUGIN_LEVEL`]): what it does changed since, so it is to
/// be renewed. Not when the level couldn't be read.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn older(level: Option<u32>) -> bool {
    level.is_some_and(|l| l < ids::PLUGIN_LEVEL)
}

/// The levels read, by file: a plugin's file name is its build's, so its level
/// stays what it was.
static LEVELS: Mutex<BTreeMap<String, Option<u32>>> = Mutex::new(BTreeMap::new());

/// The level of the plugin's file at `path` ([`ids::level_in`]; 0 for a plugin
/// from before the level, which has no mark); `None` where it can't be read.
/// Read once per file.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn file_level(path: &str) -> Option<u32> {
    if let Some(level) = LEVELS.lock().unwrap_or_else(PoisonError::into_inner).get(path) {
        return *level;
    }
    let level = std::fs::read(path).ok().map(|bytes| ids::level_in(&bytes).unwrap_or(0));
    LEVELS.lock().unwrap_or_else(PoisonError::into_inner).insert(path.to_string(), level);
    level
}

/// This build's plugin file name, `None` without a plugin.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn plugin_file() -> Option<String> {
    pinned().map(|h| plugin_file_name(env!("CARGO_PKG_VERSION"), h))
}

/// Whether the effects can run on this PC through Candela's plugin, and why not.
pub fn available() -> Result<(), &'static str> {
    match std::env::consts::OS {
        "windows" if pinned().is_some() => Ok(()),
        "windows" => Err("This build of Candela has no audio plugin (a development build)"),
        "linux" => Err("Not available on Linux yet"),
        _ => Err("Not available on this system yet"),
    }
}

/// What the service reads about one microphone or output, as the user, without
/// changing anything (see `win::observe`).
#[derive(Clone, Debug, PartialEq)]
pub struct Observed {
    /// A microphone or an output.
    pub flow: Flow,
    /// Candela's backup of it exists: the plugin was added to it.
    pub added: bool,
    /// Whether its effect values name Candela's classes; `None` when they can't
    /// be read without administrator rights.
    pub named: Option<bool>,
    /// An output: whether Candela's object is still where it was put (first in
    /// the endpoint list, last in the stream list; render section 7.5's checks at
    /// every start); `None` when that can't be read.
    pub placed: Option<bool>,
    /// An output whose offload slots hold objects: offloaded playback bypasses
    /// the effects (render section 2.5).
    pub offload: bool,
    /// A microphone whose effect values link one of Windows' effect packs
    /// (Voice Clarity): while it is on, it most likely takes the place of
    /// Candela's plugin (capture section 12).
    pub effect_pack: bool,
    /// Its "Audio enhancements" are off in Windows' settings (EP,5 is 1), read
    /// and never written: Windows then runs none of its effects, Candela's
    /// included.
    pub switched_off: bool,
    /// The plugin's last report for it.
    pub status: Option<Status>,
    /// The plugin registered is older than this build's ([`older`]: what the
    /// plugin does changed since): adding it again puts this build's on
    /// (section 7.7). Not for a build that only has another number.
    pub outdated: bool,
    /// When Windows started (milliseconds since 1970).
    pub boot_ms: u64,
    /// Now (milliseconds since 1970).
    pub now_ms: u64,
}

impl Observed {
    /// Nothing known of a device of `flow`.
    pub fn new(flow: Flow) -> Observed {
        Observed {
            flow,
            added: false,
            named: None,
            placed: None,
            offload: false,
            effect_pack: false,
            switched_off: false,
            status: None,
            outdated: false,
            boot_ms: 0,
            now_ms: 0,
        }
    }
}

/// The plugin on one microphone or output, as the window shows it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Host {
    /// - `not_added`;
    /// - `running`: added, and the plugin reported in since Windows started
    ///   (`processing` says whether an app records from it, or plays to it, now);
    /// - `not_loaded`: added, but Windows doesn't run it, or nothing came from
    ///   it since Windows started (`cause`, `why`);
    /// - `blocked`: the last try found Windows' protected audio keeping the plugin
    ///   out: the window offers "Allow unsigned audio plugins";
    /// - `refused`: the last job refused or failed (`message`).
    pub state: &'static str,
    /// Candela's plugin is on the device (its record of it is there).
    pub added: bool,
    /// Why it isn't loaded (`not_loaded`): `removed` (Windows took it off the
    /// device: a driver or Windows update), `moved` (an output's: something moved
    /// it from its place), `switched_off` (the device's "Audio enhancements" are
    /// off), or `not_reported` (nothing from it since Windows started, which is
    /// so after every start until an app records from the device or plays to it:
    /// no fault); and in words.
    pub cause: Option<&'static str>,
    pub why: Option<String>,
    /// The last job's result when it didn't work (a [`Code`]'s word), and its
    /// words.
    pub result: Option<&'static str>,
    pub message: Option<String>,
    /// `endpoint` or `stream`: the slot the plugin sits in (raw recordings, and
    /// raw playback, bypass the stream slot).
    pub slot: Option<&'static str>,
    /// An app records from the microphone, or plays to the output, now, through
    /// the plugin.
    pub processing: bool,
    /// The plugin passes the sound untouched because of a problem (`problem`).
    pub passthrough: bool,
    /// An output whose effects are off: the plugin passes its sound untouched.
    pub bypassed: bool,
    pub problem: Option<String>,
    /// The sound the plugin locked on: its sample format (`float32`), rate and
    /// channel count.
    pub format: Option<String>,
    pub rate: Option<u32>,
    pub channels: Option<u32>,
    /// The delay the plugin adds, in milliseconds.
    pub latency_ms: Option<f64>,
    /// Blocks the plugin took since it locked.
    pub blocks: u64,
    /// While it processes: how many of its instances run on the device now (1
    /// in the endpoint slot, which every shared recording goes through; one per
    /// app's recording that isn't raw in the stream slot); `None` otherwise, or
    /// from an older plugin.
    pub streams: Option<u64>,
    /// Blocks that went out unprocessed because the effects weren't ready (or,
    /// on an output, failed).
    pub fallbacks: u64,
    /// The noise remover: `off`, `light`, `strong`, `wrong_rate`, `not_built` or
    /// `failed`.
    pub noise: Option<String>,
    /// When the last block went through (milliseconds since 1970).
    pub last_block_ms: Option<u64>,
    /// An older plugin runs (its level is lower than this build's): adding it
    /// again puts this build's on.
    pub outdated: bool,
    /// An output whose offload slots hold objects: offloaded playback bypasses
    /// the effects.
    pub offload: bool,
    /// A microphone with Windows' Voice Clarity linked to it: the window tells
    /// the user to turn it off there for Candela's effects to run.
    pub effect_pack: bool,
    /// Its "Audio enhancements" are off in Windows' settings.
    pub switched_off: bool,
    /// A microphone's loudest sample as it reached the plugin, before any
    /// effect, over the plugin's last report (about a second), in dB below full
    /// scale.
    pub input_peak_db: Option<f64>,
    /// The input gain a microphone's effects run now, in dB: the one set, or
    /// what the automatic level turned it to (`None` where it isn't processing,
    /// or an older plugin).
    pub input_gain_db: Option<f64>,
    /// A microphone's sound reached the plugin at full scale in the last
    /// [`CLIPPING_MS`]: it clips before Candela, so its level must come down in
    /// Windows or on the microphone.
    pub clipping: bool,
    /// A microphone's: whether its noise removal really works (`None` on an
    /// output, and where the plugin hasn't reported).
    pub noise_health: Option<NoiseHealth>,
}

/// Whether a microphone's noise removal really works, as the window shows it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct NoiseHealth {
    /// - `off`: off in the settings the plugin runs;
    /// - `idle`: no app records from the microphone now, so nothing runs;
    /// - `starting`: on, the remover ready or warming up;
    /// - `working`: on, and the remover runs on the sound;
    /// - `not_working`: on, but it removes no noise (`problem`, `message`);
    /// - `unknown`: the plugin doesn't say (an older build).
    pub state: &'static str,
    /// Why it doesn't work: `not_built`, `wrong_rate`, `load_failed`,
    /// `not_loaded`, `not_called`, `not_a_number`, `silent_output`, `no_audio`,
    /// `effects_failed` (the plugin's), or `not_applied` (the service's: the
    /// plugin runs without the noise removal the settings ask for).
    pub problem: Option<&'static str>,
    /// What is wrong, in words.
    pub message: Option<String>,
    /// Restarts the plugin made since an app started recording.
    pub restarts: u64,
    pub last_restart: Option<LastRestart>,
}

/// The plugin's last restart of noise removal or the effects.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LastRestart {
    /// When, in milliseconds since 1970.
    pub at_ms: u64,
    /// What it was for: a `problem` as above, and its words.
    pub problem: Option<&'static str>,
    pub reason: String,
}

/// The service's own problem: the plugin runs without the noise removal the
/// settings ask for.
pub const NOT_APPLIED: &str = "not_applied";
/// How long after the service last wrote a microphone's settings the plugin's
/// report must show them.
pub const APPLY_WITHIN_MS: u64 = 3000;

impl NoiseHealth {
    /// From the plugin's report (`s`); `processing`: an app records now.
    fn from_status(s: &Status, processing: bool) -> NoiseHealth {
        let n = &s.noise_health;
        let last_restart = (n.restart_ms > 0).then(|| {
            let problem = Problem::from_id(&n.restart_problem);
            LastRestart {
                at_ms: n.restart_ms,
                problem: problem.map(Problem::id),
                reason: problem.map_or("A restart for a problem this version doesn't know", Problem::words).to_string(),
            }
        });
        let (state, problem) = if !processing {
            ("idle", None)
        } else if let Some(h) = Health::from_id(&n.state) {
            (h.id(), Problem::from_id(&n.problem).filter(|_| h == Health::NotWorking))
        } else {
            // An older plugin says only which remover it made, not whether it runs.
            match s.noise.as_str() {
                "off" => ("off", None),
                "wrong_rate" => ("not_working", Some(Problem::WrongRate)),
                "not_built" => ("not_working", Some(Problem::NotBuilt)),
                "failed" => ("not_working", Some(Problem::LoadFailed)),
                _ => ("unknown", None),
            }
        };
        NoiseHealth {
            state,
            problem: problem.map(Problem::id),
            message: problem.map(|p| p.words().to_string()),
            restarts: n.restarts,
            last_restart,
        }
    }
}

/// The service's check of microphone `h` (as [`host`] made it from `seen`):
/// its settings ask for noise removal (`wanted`), the service last wrote them
/// at `sent_ms`, and the plugin, recording, reports it off well after that
/// ([`APPLY_WITHIN_MS`]): it runs without the settings, which the window says
/// ([`NOT_APPLIED`]). The plugin reads them again at its next start; the
/// service writes them again at its next change. The report the plugin writes as
/// an app begins to record says off whatever is set (no sound has passed yet; the
/// next one, a second later, says what runs): starting.
pub fn expect_noise(h: &mut Host, seen: &Observed, wanted: bool, sent_ms: Option<u64>) {
    let Some(n) = h.noise_health.as_mut() else { return };
    if !wanted || !h.processing || h.passthrough || n.state != "off" {
        return;
    }
    if h.last_block_ms.is_none() {
        n.state = "starting";
        return;
    }
    let reported = seen.status.as_ref().map_or(0, |s| s.written_ms);
    if sent_ms.is_none_or(|sent| reported >= sent + APPLY_WITHIN_MS) {
        n.state = "not_working";
        n.problem = Some(NOT_APPLIED);
        n.message = Some(
            "Candela's plugin runs this microphone without the noise removal set here: it hasn't taken these settings. \
             Change a setting to send them again; if that doesn't help, remove the plugin and add it again"
                .into(),
        );
    }
}

impl Host {
    fn new(state: &'static str, added: bool) -> Host {
        Host {
            state,
            added,
            cause: None,
            why: None,
            result: None,
            message: None,
            slot: None,
            processing: false,
            passthrough: false,
            bypassed: false,
            problem: None,
            format: None,
            rate: None,
            channels: None,
            latency_ms: None,
            blocks: 0,
            streams: None,
            fallbacks: 0,
            noise: None,
            last_block_ms: None,
            outdated: false,
            offload: false,
            effect_pack: false,
            switched_off: false,
            input_peak_db: None,
            input_gain_db: None,
            clipping: false,
            noise_health: None,
        }
    }
}

/// How long a processing report counts as now: the plugin writes at least every
/// 10 seconds while an app records.
const FRESH_MS: u64 = 30_000;

/// How long a clipped sample from the microphone keeps the warning up.
pub const CLIPPING_MS: u64 = 10_000;

/// What the window tells the user of a microphone with Voice Clarity linked to
/// it (capture section 12).
pub const VOICE_CLARITY: &str = "Windows' Voice Clarity is available on this microphone and, while it is on, most likely \
                                 takes the place of Candela's plugin: turn Voice Clarity off for this microphone in \
                                 Windows' sound settings, then add the plugin again";

/// The window's words for a job's result on a microphone or an output (`flow`).
pub fn reason(code: Code, flow: Flow) -> String {
    let device = match flow {
        Flow::Capture => "microphone",
        Flow::Render => "output",
    };
    match code {
        Code::Done => "Done".into(),
        Code::Failed => "Something failed on the way; Candela put everything back as it was".into(),
        Code::NoEffectsKey => {
            format!("This {device}'s driver gives Windows no place for audio effects, so Candela's plugin can't be added")
        }
        Code::SettingsFramework => {
            format!("This {device}'s driver keeps its effects in Windows 11's newer layout, which Candela doesn't handle yet")
        }
        Code::EqualizerApo => format!("Equalizer APO is installed on this {device}; Candela doesn't add its plugin next to it"),
        Code::NoUsableSlot => {
            format!("This {device}'s effect slots hold the driver's effects in a way Candela can't join without changing them")
        }
        Code::Blocked => "Windows' protected audio kept Candela's unsigned plugin from loading".into(),
        Code::NotLoaded => match flow {
            Flow::Capture => "Windows didn't run Candela's plugin on this microphone (its effects might be replaced by Voice \
                              Clarity or Windows Studio Effects, or blocked by Smart App Control or security software); Candela \
                              put everything back"
                .into(),
            Flow::Render => "Windows didn't run Candela's plugin on this output (Smart App Control or security software might \
                             block it); Candela put everything back"
                .into(),
        },
        Code::NoEndpoint => format!("This {device} isn't connected"),
        Code::NoPlugin => "Candela's audio plugin (candela_apo.dll) is missing from Candela's folder or isn't this version's".into(),
        Code::EffectsOff => match flow {
            Flow::Capture => {
                "\"Audio enhancements\" are off for this microphone in Windows' sound settings; turn them on there first".into()
            }
            Flow::Render => "\"Audio enhancements\" are off for this output in Windows' sound settings; turn them on there \
                             first (that also turns the driver's own effects back on)"
                .into(),
        },
        Code::UnsafeFolder => "The plugin's folder can be changed without administrator rights, so Candela won't use it".into(),
        Code::SwitchedOff => format!(
            "Windows switched this {device}'s audio enhancements off while Candela checked its plugin; Candela took the \
             plugin off again. Turn \"Audio enhancements\" back on in Windows' sound settings"
        ),
        Code::NotUnderstood => {
            format!("Candela's plugin is on this {device} without Candela's record of it; remove it first, then add it again")
        }
        Code::NoAudioKey => "Windows' audio settings key is missing, so Candela can't allow unsigned plugins".into(),
        Code::OldWindows => "Candela's audio plugin needs Windows 10 version 1803 or later".into(),
        Code::NotChecked => match flow {
            Flow::Capture => "Candela couldn't record from this microphone to check its plugin (an app may be using it on its \
                              own); Candela put everything back. Close that app and try again"
                .into(),
            Flow::Render => "Candela couldn't play to this output to check its plugin (an app may be using it on its own); \
                             Candela put everything back. Close that app and try again"
                .into(),
        },
        Code::AddOn => format!(
            "Another program's audio effects are on this {device}; Candela doesn't add its plugin next to another program's"
        ),
        Code::CodedFormat => "This output is set to send a coded format (such as Dolby or DTS) rather than plain sound; \
                              Candela's effects can't run on it"
            .into(),
        Code::PlaybackFailed => {
            format!("Windows couldn't play to this {device} with Candela's plugin on it; Candela took the plugin off again at once")
        }
        Code::NotAsBefore => format!(
            "Candela's plugin ran, but afterwards this {device}'s other effects, its format or the default device weren't \
             as before; Candela took the plugin off again"
        ),
        Code::Usage => "The helper was started the wrong way".into(),
    }
}

/// A job's result for one microphone or output, kept since that job.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub code: Code,
    /// The other program whose effects are on the output ([`Code::AddOn`]),
    /// when the service could name it.
    pub program: Option<String>,
}

impl Outcome {
    pub fn new(code: Code) -> Outcome {
        Outcome { code, program: None }
    }

    /// The window's words for it on a device of `flow`.
    pub fn message(&self, flow: Flow) -> String {
        match (self.code, &self.program) {
            (Code::AddOn, Some(program)) => format!(
                "{program}'s audio effects are on this {}; Candela doesn't add its plugin next to another program's",
                if flow == Flow::Render { "output" } else { "microphone" }
            ),
            (code, _) => reason(code, flow),
        }
    }
}

/// A [`Code`]'s word for the API.
pub fn code_word(code: Code) -> &'static str {
    match code {
        Code::Done => "done",
        Code::Failed => "failed",
        Code::NoEffectsKey => "no_effects_key",
        Code::SettingsFramework => "settings_framework",
        Code::EqualizerApo => "equalizer_apo",
        Code::NoUsableSlot => "no_usable_slot",
        Code::Blocked => "blocked",
        Code::NotLoaded => "not_loaded",
        Code::NoEndpoint => "no_endpoint",
        Code::NoPlugin => "no_plugin",
        Code::EffectsOff => "effects_off",
        Code::UnsafeFolder => "unsafe_folder",
        Code::SwitchedOff => "switched_off",
        Code::NotUnderstood => "not_understood",
        Code::NoAudioKey => "no_audio_key",
        Code::OldWindows => "old_windows",
        Code::NotChecked => "not_checked",
        Code::AddOn => "add_on",
        Code::CodedFormat => "coded_format",
        Code::PlaybackFailed => "playback_failed",
        Code::NotAsBefore => "not_as_before",
        Code::Usage => "usage",
    }
}

/// The window's view of the plugin on a microphone or an output, from what the
/// service read (`seen`) and the last job's result for it (`last`, kept since
/// that job).
pub fn host(seen: &Observed, last: Option<&Outcome>) -> Host {
    let device = match seen.flow {
        Flow::Capture => "microphone",
        Flow::Render => "output",
    };
    let mut h = Host::new(if seen.added { "running" } else { "not_added" }, seen.added);
    h.outdated = seen.added && seen.outdated;
    h.offload = seen.flow == Flow::Render && seen.offload;
    h.effect_pack = seen.flow == Flow::Capture && seen.effect_pack;
    h.switched_off = seen.added && seen.switched_off;
    if let Some(s) = seen.status.as_ref().filter(|_| seen.added) {
        h.slot = Some(s.slot.id());
        h.latency_ms = (s.latency_ms > 0.0).then_some(s.latency_ms);
        h.blocks = s.blocks;
        h.fallbacks = s.fallbacks;
        h.noise = (!s.noise.is_empty()).then(|| s.noise.clone());
        h.last_block_ms = (s.last_block_ms > 0).then_some(s.last_block_ms);
        h.passthrough = s.state == "passthrough";
        h.bypassed = s.state == "bypassed";
        h.problem = (!s.error.is_empty()).then(|| s.error.clone());
        h.format = (!s.sample_format.is_empty()).then(|| s.sample_format.clone());
        h.rate = (s.rate > 0).then_some(s.rate);
        h.channels = (s.channels > 0).then_some(s.channels);
        let fresh = seen.now_ms.saturating_sub(s.written_ms) <= FRESH_MS;
        h.processing = fresh && matches!(s.state.as_str(), "processing" | "passthrough" | "bypassed");
        h.streams = (h.processing && s.streams > 0).then_some(s.streams);
        h.input_peak_db = s.input_peak_db.filter(|_| h.processing);
        h.input_gain_db = s.input_gain_db.filter(|_| h.processing && seen.flow == Flow::Capture);
        h.clipping = s.clipped_ms > 0 && seen.now_ms.saturating_sub(s.clipped_ms) <= CLIPPING_MS;
        if seen.flow == Flow::Capture {
            h.noise_health = Some(NoiseHealth::from_status(s, h.processing));
        }
    }
    if seen.added {
        let reported = seen.status.as_ref().is_some_and(|s| s.written_ms >= seen.boot_ms);
        let uses = match seen.flow {
            Flow::Capture => "records from",
            Flow::Render => "plays to",
        };
        if seen.named == Some(false) {
            h.state = "not_loaded";
            h.cause = Some("removed");
            h.why = Some(format!(
                "Windows took Candela's plugin off this {device} (a driver or Windows update does that); add it again"
            ));
        } else if seen.placed == Some(false) {
            // Render section 7.5: Candela's place in the lists is part of what is
            // checked at every start. Something moved it; adding it again puts it
            // back where it belongs (what runs before it isn't known).
            h.state = "not_loaded";
            h.cause = Some("moved");
            h.why = Some(
                "Something moved Candela's plugin from its place among this output's effects (a driver update or \
                 another program); add it again"
                    .into(),
            );
        } else if seen.switched_off {
            h.state = "not_loaded";
            h.cause = Some("switched_off");
            h.why = Some(format!(
                "\"Audio enhancements\" are off for this {device} in Windows' sound settings, so Windows runs none of its \
                 effects, Candela's included"
            ));
        } else if !reported {
            h.state = "not_loaded";
            h.cause = Some("not_reported");
            h.why = Some(format!(
                "Nothing from Candela's plugin since Windows started; it reports once an app {uses} this {device}"
            ));
        }
    }
    if let Some(last) = last.filter(|o| o.code != Code::Done) {
        h.result = Some(code_word(last.code));
        h.message = Some(last.message(seen.flow));
        if h.effect_pack && last.code == Code::NotLoaded {
            h.message = h.message.take().map(|m| format!("{m}. {VOICE_CLARITY}"));
        }
        if !seen.added {
            h.state = if last.code == Code::Blocked { "blocked" } else { "refused" };
        }
    }
    h
}

/// The last job's result per microphone or output (by id), kept until the next
/// job for it.
static RESULTS: Mutex<BTreeMap<String, Outcome>> = Mutex::new(BTreeMap::new());
/// A job is running: one at a time.
static BUSY: AtomicBool = AtomicBool::new(false);

/// The last job's result for microphone or output `id`.
pub fn last_result(id: &str) -> Option<Outcome> {
    RESULTS.lock().unwrap_or_else(PoisonError::into_inner).get(id).cloned()
}

/// Keeps `outcome` as microphone or output `id`'s last job result (forgotten
/// when it is Done).
pub fn keep_result(id: &str, outcome: Outcome) {
    let mut results = RESULTS.lock().unwrap_or_else(PoisonError::into_inner);
    if outcome.code == Code::Done {
        results.remove(id);
    } else {
        results.insert(id.to_string(), outcome);
    }
}

/// Marks a job as running until the guard drops; `None` while another runs.
pub fn start_job() -> Option<JobGuard> {
    BUSY.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire).ok().map(|_| JobGuard)
}

pub struct JobGuard;

impl Drop for JobGuard {
    fn drop(&mut self) {
        BUSY.store(false, Ordering::Release);
    }
}

/// Whether a job is running now.
pub fn busy() -> bool {
    BUSY.load(Ordering::Acquire)
}

#[cfg(test)]
mod tests {
    use super::ids::Slot;
    use super::*;

    const ID: &str = "{0.0.1.00000000}.{5e0c7a12-8b34-4f6d-9c21-0a7d3e6b4f58}";
    const OUT: &str = "{0.0.0.00000000}.{8c4e2a71-3f5b-4d09-b6e8-1a7c9d0f3e52}";

    fn status(state: &str, written_ms: u64) -> Status {
        Status {
            plugin: "0.1.19".into(),
            endpoint: "{5e0c7a12-8b34-4f6d-9c21-0a7d3e6b4f58}".into(),
            slot: Slot::Endpoint,
            state: state.into(),
            sample_format: "float32".into(),
            rate: 48_000,
            channels: 2,
            latency_ms: 54.0,
            fallbacks: 3,
            blocks: 120,
            streams: 1,
            noise: "strong".into(),
            locks: 1,
            last_block_ms: written_ms,
            written_ms,
            error: String::new(),
            input_peak_db: Some(-12.5),
            input_gain_db: Some(8.5),
            clipped: 0,
            clipped_ms: 0,
            mix: Default::default(),
            noise_health: Default::default(),
        }
    }

    #[test]
    fn the_helpers_arguments_name_a_job_and_a_microphone_or_an_output() {
        for id in [ID, OUT] {
            let e = Endpoint::parse(id).unwrap();
            for job in Job::ALL {
                let args = helper_args(job, Some(&e));
                let words: Vec<String> = args.split(' ').map(String::from).collect();
                assert_eq!(words[0], ARG);
                let (back, endpoint) = parse_helper_args(&words[1..]).unwrap();
                assert_eq!(back, job);
                assert_eq!(endpoint.is_some(), !matches!(job, Job::RemoveAll | Job::Renew));
                if let Some(endpoint) = endpoint {
                    assert_eq!((endpoint.id(), endpoint.flow()), (id, e.flow()));
                }
            }
        }
        assert_eq!(Endpoint::parse(OUT).unwrap().flow(), Flow::Render);
        let bad = |args: &[&str]| parse_helper_args(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert!(bad(&["add"]).is_none());
        assert!(bad(&["add", "{0.0.2.00000000}.{5e0c7a12-8b34-4f6d-9c21-0a7d3e6b4f58}"]).is_none(), "neither kind");
        assert!(bad(&["add", "{0.0.0.00000000}.{5e0c7a12-8b34-4f6d-9c21-0a7d3e6b4f58} x"]).is_none());
        assert!(bad(&["add", ID, "more"]).is_none());
        assert!(bad(&["remove-all", ID]).is_none());
        assert_eq!(parse_helper_args(&["renew".to_string()]), Some((Job::Renew, None)));
        assert!(bad(&["renew", ID]).is_none());
        assert!(bad(&["format", ID]).is_none());
        assert!(bad(&[]).is_none());
    }

    #[test]
    fn each_build_gets_its_own_plugin_file_name() {
        let hash = "0123456789ABCDEF0123456789abcdef0123456789abcdef0123456789abcdef";
        assert_eq!(plugin_file_name("0.1.19-beta.6", hash), "candela_capture_apo_0_1_19_beta_6_01234567.dll");
        assert!(crate::installed_files::is_plain_name(&plugin_file_name("0.1.19", hash)));
        if option_env!("CANDELA_APO_SHA256").is_none() {
            assert_eq!(plugin_file(), None);
            assert!(available().is_err());
        }
    }

    #[test]
    fn the_card_sees_the_plugins_state() {
        let boot = 1_000_000;
        let now = 2_000_000;
        let seen = |added: bool, named: Option<bool>, status: Option<Status>| Observed {
            added,
            named,
            status,
            boot_ms: boot,
            now_ms: now,
            ..Observed::new(Flow::Capture)
        };
        let h = host(&seen(false, None, None), None);
        assert_eq!((h.state, h.added), ("not_added", false));
        // Running now.
        let h = host(&seen(true, Some(true), Some(status("processing", now - 5_000))), None);
        assert_eq!((h.state, h.added, h.processing, h.slot, h.fallbacks), ("running", true, true, Some("endpoint"), 3));
        assert_eq!((h.latency_ms, h.noise.as_deref()), (Some(54.0), Some("strong")));
        assert_eq!((h.input_peak_db, h.clipping), (Some(-12.5), false));
        assert_eq!(h.input_gain_db, Some(8.5));
        // The microphone clipped 5 seconds ago: the warning; 20 seconds ago: no
        // longer. No peak once no app records.
        let clipped = |ago: u64| Status { clipped: 48, clipped_ms: now - ago, ..status("processing", now - 1_000) };
        assert!(host(&seen(true, Some(true), Some(clipped(5_000))), None).clipping);
        assert!(!host(&seen(true, Some(true), Some(clipped(20_000))), None).clipping);
        assert_eq!(host(&seen(true, None, Some(status("stopped", now))), None).input_peak_db, None);
        // Reported since Windows started, no app records now.
        let h = host(&seen(true, None, Some(status("stopped", boot + 10))), None);
        assert_eq!((h.state, h.processing), ("running", false));
        // An old processing report isn't now.
        let h = host(&seen(true, None, Some(status("processing", now - 60_000))), None);
        assert_eq!((h.state, h.processing), ("running", false));
        // A report from before Windows started, or none: so after every start
        // until an app records, and said apart from a fault.
        for status in [Some(status("stopped", boot - 10)), None] {
            let h = host(&seen(true, None, status), None);
            assert_eq!((h.state, h.cause), ("not_loaded", Some("not_reported")));
        }
        // A driver update took it off.
        let h = host(&seen(true, Some(false), Some(status("processing", now))), None);
        assert_eq!((h.state, h.cause), ("not_loaded", Some("removed")));
        assert!(h.why.unwrap().contains("took"));
        // The last try was blocked: the button.
        let h = host(&seen(false, None, None), Some(&Outcome::new(Code::Blocked)));
        assert_eq!((h.state, h.result), ("blocked", Some("blocked")));
        // A refusal, with its reason.
        let h = host(&seen(false, None, None), Some(&Outcome::new(Code::EqualizerApo)));
        assert_eq!((h.state, h.result), ("refused", Some("equalizer_apo")));
        assert!(h.message.unwrap().contains("Equalizer APO is installed on this microphone"));
        // A failed removal while it runs: still running, with the failure.
        let h = host(&seen(true, Some(true), Some(status("processing", now))), Some(&Outcome::new(Code::Failed)));
        assert_eq!((h.state, h.result), ("running", Some("failed")));
        // Passing the sound through, with the plugin's reason.
        let mut s = status("passthrough", now);
        s.error = "the effects don't run at 8000 Hz".into();
        let h = host(&seen(true, Some(true), Some(s)), None);
        assert!(h.passthrough && h.processing);
        assert_eq!(h.problem.as_deref(), Some("the effects don't run at 8000 Hz"));
        // A status, but no record: not Candela's to show.
        let h = host(&seen(false, None, Some(status("processing", now))), None);
        assert_eq!((h.state, h.slot, h.processing), ("not_added", None, false));
        // An older plugin after an update: it runs, and says so.
        let old = Observed { outdated: true, ..seen(true, Some(true), Some(status("processing", now))) };
        let h = host(&old, None);
        assert_eq!((h.state, h.outdated), ("running", true));
        assert!(!host(&Observed { added: false, ..old }, None).outdated);
        // The format it locked on, and its blocks.
        let h = host(&seen(true, Some(true), Some(status("processing", now))), None);
        assert_eq!((h.format.as_deref(), h.rate, h.channels, h.blocks), (Some("float32"), Some(48_000), Some(2), 120));
        assert!(!h.offload && !h.bypassed && !h.switched_off);
    }

    #[test]
    fn a_plugin_is_older_only_by_its_level() {
        let dir = std::env::temp_dir().join(format!("candela-plugin-level-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = |name: &str, bytes: &[u8]| {
            let path = dir.join(name);
            std::fs::write(&path, bytes).unwrap();
            path.to_string_lossy().into_owned()
        };
        // A plugin from before the level: no mark, older. This build's, or one
        // of another release with the same level: not older.
        let before = file("candela_capture_apo_0_2_0_beta_3_0a1b2c3d.dll", b"MZ\0candela-apo-status\0");
        let this = file("candela_capture_apo_0_2_0_beta_4_9f8e7d6c.dll", format!("MZ\0{}\0", ids::LEVEL_MARK).as_bytes());
        assert_eq!(file_level(&before), Some(0));
        assert!(older(file_level(&before)));
        assert_eq!(file_level(&this), Some(ids::PLUGIN_LEVEL));
        assert!(!older(file_level(&this)));
        assert!(older(Some(ids::PLUGIN_LEVEL - 1)) && !older(Some(ids::PLUGIN_LEVEL + 1)));
        // A file that can't be read says nothing.
        let gone = dir.join("candela_capture_apo_gone.dll").to_string_lossy().into_owned();
        assert_eq!(file_level(&gone), None);
        assert!(!older(None));
        // Read once: a file's name is its build's.
        std::fs::write(&before, format!("MZ {}", ids::LEVEL_MARK)).unwrap();
        assert_eq!(file_level(&before), Some(0));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_card_says_whether_noise_removal_really_works() {
        let now = 2_000_000;
        let seen = |status: Status| Observed { added: true, named: Some(true), status: Some(status), boot_ms: 1, now_ms: now, ..Observed::new(Flow::Capture) };
        let with = |state: &str, problem: &str, restarts: u64, restart_problem: &str| {
            let mut s = status("processing", now - 1000);
            s.noise_health = ids::NoiseHealth {
                state: state.into(),
                problem: problem.into(),
                restarts,
                restart_ms: if restarts > 0 { now - 30_000 } else { 0 },
                restart_problem: restart_problem.into(),
            };
            s
        };
        let n = host(&seen(with("working", "", 0, "")), None).noise_health.unwrap();
        assert_eq!((n.state, n.problem, n.message, n.restarts, n.last_restart), ("working", None, None, 0, None));
        // Not working, with the plugin's last restart and its reason in words.
        let n = host(&seen(with("not_working", "load_failed", 2, "silent_output")), None).noise_health.unwrap();
        assert_eq!((n.state, n.problem, n.restarts), ("not_working", Some("load_failed"), 2));
        assert_eq!(n.message.as_deref(), Some("The noise remover's model didn't load"));
        let last = n.last_restart.unwrap();
        assert_eq!((last.at_ms, last.problem), (now - 30_000, Some("silent_output")));
        assert!(last.reason.contains("silence while the microphone had sound"), "{}", last.reason);
        // No app records: idle, the last restart still shown.
        let n = host(&seen(Status { state: "stopped".into(), ..with("working", "", 1, "no_audio") }), None).noise_health.unwrap();
        assert_eq!((n.state, n.restarts), ("idle", 1));
        // An older plugin says only which remover it made: not that it works.
        let old = Status { noise: "strong".into(), ..status("processing", now) };
        assert_eq!(host(&seen(old.clone()), None).noise_health.unwrap().state, "unknown");
        let n = host(&seen(Status { noise: "wrong_rate".into(), ..old }), None).noise_health.unwrap();
        assert_eq!((n.state, n.problem), ("not_working", Some("wrong_rate")));
        assert!(n.message.unwrap().contains("48000 Hz"));
        // The service's check: the settings ask for noise removal, the plugin runs
        // it off well after they were written.
        let off = seen(with("off", "", 0, ""));
        let mut h = host(&off, None);
        expect_noise(&mut h, &off, true, Some(now - 1000 - APPLY_WITHIN_MS));
        let n = h.noise_health.unwrap();
        assert_eq!((n.state, n.problem), ("not_working", Some(NOT_APPLIED)));
        // Just written: give the plugin its moment. Not wanted: nothing wrong.
        let mut h = host(&off, None);
        expect_noise(&mut h, &off, true, Some(now - 2000));
        assert_eq!(h.noise_health.unwrap().state, "off");
        let mut h = host(&off, None);
        expect_noise(&mut h, &off, false, None);
        assert_eq!(h.noise_health.unwrap().state, "off");
        // An app has just begun to record: the first report always says off.
        let first = seen(Status { last_block_ms: 0, ..with("off", "", 0, "") });
        for (wanted, state) in [(true, "starting"), (false, "off")] {
            let mut h = host(&first, None);
            expect_noise(&mut h, &first, wanted, None);
            let n = h.noise_health.unwrap();
            assert_eq!((n.state, n.problem), (state, None));
        }
        // An output has none.
        let out = Observed { added: true, named: Some(true), status: Some(status("processing", now)), now_ms: now, ..Observed::new(Flow::Render) };
        assert_eq!(host(&out, None).noise_health, None);
    }

    #[test]
    fn the_window_sees_the_plugin_on_an_output() {
        let boot = 1_000_000;
        let now = 2_000_000;
        let seen = |status: Option<Status>| Observed {
            added: true,
            named: Some(true),
            placed: Some(true),
            status,
            boot_ms: boot,
            now_ms: now,
            ..Observed::new(Flow::Render)
        };
        let h = host(&seen(Some(status("processing", now))), None);
        assert_eq!((h.state, h.processing, h.bypassed), ("running", true, false));
        // Its effects switched off in Candela: the plugin passes the sound on, and
        // still runs.
        let h = host(&seen(Some(status("bypassed", now))), None);
        assert_eq!((h.state, h.processing, h.bypassed, h.passthrough), ("running", true, true, false));
        // Not reported since Windows started: the words are an output's.
        let h = host(&seen(None), None);
        assert_eq!(h.state, "not_loaded");
        let why = h.why.unwrap();
        assert!(why.contains("plays to this output"), "{why}");
        // Something moved Candela's entry (render section 7.5's check at every
        // start).
        let moved = Observed { placed: Some(false), ..seen(Some(status("processing", now))) };
        let h = host(&moved, None);
        assert_eq!(h.state, "not_loaded");
        assert!(h.why.unwrap().contains("moved"));
        // Its "Audio enhancements" off in Windows: none of its effects run.
        let off = Observed { switched_off: true, ..seen(Some(status("processing", now))) };
        let h = host(&off, None);
        assert_eq!((h.state, h.switched_off), ("not_loaded", true));
        assert!(h.why.unwrap().contains("Audio enhancements"));
        // Offload slots with objects: said, whether added or not.
        let offload = Observed { offload: true, added: false, ..seen(None) };
        assert!(host(&offload, None).offload);
        assert!(!host(&Observed { flow: Flow::Capture, ..offload }, None).offload);
        // Another program's effects, named when the service could name it.
        let not_added = Observed { added: false, ..seen(None) };
        let named = Outcome { code: Code::AddOn, program: Some("Sound Widener".into()) };
        let h = host(&not_added, Some(&named));
        assert_eq!((h.state, h.result), ("refused", Some("add_on")));
        assert!(h.message.unwrap().starts_with("Sound Widener's audio effects are on this output"));
        let h = host(&not_added, Some(&Outcome::new(Code::AddOn)));
        assert!(h.message.unwrap().starts_with("Another program's audio effects are on this output"));
        let h = host(&not_added, Some(&Outcome::new(Code::CodedFormat)));
        assert_eq!(h.result, Some("coded_format"));
    }

    #[test]
    fn a_microphone_with_voice_clarity_is_told_to_turn_it_off() {
        let pack = Observed { effect_pack: true, ..Observed::new(Flow::Capture) };
        let h = host(&pack, Some(&Outcome::new(Code::NotLoaded)));
        assert!(h.effect_pack);
        assert_eq!((h.state, h.result), ("refused", Some("not_loaded")));
        let message = h.message.unwrap();
        assert!(message.starts_with("Windows didn't run Candela's plugin on this microphone"), "{message}");
        assert!(message.ends_with(&format!("Candela put everything back. {VOICE_CLARITY}")), "{message}");
        assert!(message.contains("turn Voice Clarity off for this microphone in Windows' sound settings"));
        // Other results, and microphones without it, as before.
        let h = host(&pack, Some(&Outcome::new(Code::NoPlugin)));
        assert_eq!(h.message, Some(reason(Code::NoPlugin, Flow::Capture)));
        let h = host(&Observed::new(Flow::Capture), Some(&Outcome::new(Code::NotLoaded)));
        assert_eq!((h.effect_pack, h.message), (false, Some(reason(Code::NotLoaded, Flow::Capture))));
        // Never on an output.
        assert!(!host(&Observed { effect_pack: true, ..Observed::new(Flow::Render) }, None).effect_pack);
    }

    #[test]
    fn every_result_has_its_words() {
        let mut words = std::collections::BTreeSet::new();
        for code in Code::ALL {
            for flow in Flow::BOTH {
                assert!(!reason(code, flow).is_empty());
            }
            let output = reason(code, Flow::Render);
            assert!(!output.contains("microphone") && !output.contains("record from"), "{output}");
            assert!(code_word(code).chars().all(|c| c.is_ascii_lowercase() || c == '_'));
            assert!(words.insert(code_word(code)), "one word per result");
        }
    }

    #[test]
    fn one_job_at_a_time() {
        let first = start_job().unwrap();
        assert!(busy());
        assert!(start_job().is_none());
        drop(first);
        assert!(!busy());
        keep_result("mic", Outcome::new(Code::Blocked));
        assert_eq!(last_result("mic"), Some(Outcome::new(Code::Blocked)));
        keep_result("mic", Outcome::new(Code::Done));
        assert_eq!(last_result("mic"), None);
    }
}
