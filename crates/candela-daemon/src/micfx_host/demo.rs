//! The demo's stand-in for Candela's audio plugin. In demo mode, where the sound
//! devices are made up (`candela_audio::demo_list`, see `AudioService::demo_devices`),
//! the effects' plugin buttons work on those devices as the plugin's jobs would on
//! Windows, and touch nothing on this PC: no registry, no file, no prompt, no
//! sound. Adding takes a moment, then the plugin "runs" there, as if an app were
//! recording or playing through it; the headset's microphone ([`BLOCKED`]) is
//! kept out by Windows' protected audio the first time, so "Allow unsigned audio
//! plugins" can be tried; removing works; outputs take the plugin too; each
//! microphone has a pretended mute switch. Only demo
//! mode makes one (`AppState::micfx_demo`), and the host's status says it is a
//! demo ([`STATUS`]).

use super::ids::Flow;
use super::plan::Code;
use super::{Host, Job, NoiseHealth, reason};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

/// The demo microphone that Windows' protected audio keeps the plugin off until
/// unsigned audio plugins are allowed.
pub const BLOCKED: &str = "demo-in-headset";
/// How long a job takes (Windows' prompt and its audio restarting, in the real
/// thing); less in the tests.
pub const JOB_TIME: Duration = Duration::from_millis(if cfg!(test) { 150 } else { 1200 });
/// What the page says about the plugin in the demo.
pub const STATUS: &str = "Demo: Candela's audio plugin is only pretended here; nothing on this PC changes";
/// The delay the plugin adds on a microphone (the click removal's 5 ms,
/// DeepFilterNet's 40 ms, the limiter's 1 ms and one 10 ms block); none on an
/// output.
const MICROPHONE_DELAY_MS: f64 = 56.0;
/// The pretended microphone's loudest sample, in dB below full scale.
const MICROPHONE_PEAK_DB: f64 = -14.0;

/// The input gain the pretended plugin runs a microphone at: the one set, or
/// the automatic level's for a voice 12 dB under the pretended peak.
pub fn gain_db(g: &candela_micfx::settings::InputGain) -> f64 {
    use candela_micfx::settings::{AUTO_MAX_DB, AUTO_MIN_DB};
    match (g.on, g.auto) {
        (false, _) => 0.0,
        (true, false) => f64::from(g.db),
        (true, true) => (f64::from(g.target_db) - (MICROPHONE_PEAK_DB - 12.0)).clamp(f64::from(AUTO_MIN_DB), f64::from(AUTO_MAX_DB)),
    }
}
/// The format the pretended plugin locks on.
const RATE: u32 = 48_000;

/// The plugin on one device, as pretended.
#[derive(Clone, Copy, Debug, Default)]
struct Device {
    added: bool,
    /// The last job's result when it didn't work.
    last: Option<Code>,
}

/// The pretended plugin on the demo's devices.
#[derive(Debug, Default)]
pub struct DemoHost {
    devices: Mutex<BTreeMap<String, Device>>,
    /// Unsigned audio plugins are allowed (the demo's Windows setting).
    allowed: AtomicBool,
    busy: AtomicBool,
    /// The microphones muted with their pretended mute switch.
    muted: Mutex<std::collections::BTreeSet<String>>,
}

/// A pretended job runs until it drops.
pub struct DemoJob<'a>(&'a AtomicBool);

impl Drop for DemoJob<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

impl DemoHost {
    pub fn new() -> DemoHost {
        DemoHost::default()
    }

    /// Whether a job runs now.
    pub fn busy(&self) -> bool {
        self.busy.load(Ordering::Acquire)
    }

    /// Marks a job as running until the guard drops; `None` while another runs.
    pub fn start(&self) -> Option<DemoJob<'_>> {
        self.busy.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire).ok().map(|_| DemoJob(&self.busy))
    }

    fn devices(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, Device>> {
        self.devices.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether microphone `id`'s pretended mute switch is on.
    pub fn muted(&self, id: &str) -> bool {
        self.muted.lock().unwrap_or_else(PoisonError::into_inner).contains(id)
    }

    /// Turns microphone `id`'s pretended mute switch (a connected one's: the
    /// caller checks).
    pub fn set_muted(&self, id: &str, muted: bool) {
        let mut set = self.muted.lock().unwrap_or_else(PoisonError::into_inner);
        if muted {
            set.insert(id.to_string());
        } else {
            set.remove(id);
        }
    }

    /// Whether the plugin is on device `id`.
    #[cfg(test)]
    pub fn added(&self, id: &str) -> bool {
        self.devices().get(id).is_some_and(|d| d.added)
    }

    /// The plugin's state on device `id`, as the window shows it: running where
    /// it was added (`output`: an output's, which adds no delay; else a
    /// microphone's, with the noise remover its settings ask for, `noise`).
    pub fn host(&self, id: &str, output: bool, noise: Option<&str>) -> Host {
        let d = self.devices().get(id).copied().unwrap_or_default();
        let mut h = Host::new(if d.added { "running" } else { "not_added" }, d.added);
        if d.added {
            h.slot = Some("endpoint");
            h.processing = true;
            h.streams = Some(1);
            h.format = Some("float32".into());
            h.rate = Some(RATE);
            h.channels = Some(if output { 2 } else { 1 });
            h.latency_ms = (!output).then_some(MICROPHONE_DELAY_MS);
            h.input_peak_db = (!output).then_some(MICROPHONE_PEAK_DB);
            h.noise = if output { None } else { noise.map(str::to_string) };
            // The pretended plugin's noise removal always works.
            h.noise_health = (!output).then(|| NoiseHealth {
                state: if noise.is_none_or(|n| n == "off") { "off" } else { "working" },
                problem: None,
                message: None,
                restarts: 0,
                last_restart: None,
            });
            h.last_block_ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok().map(|t| t.as_millis() as u64);
        }
        if let Some(code) = d.last {
            h.result = Some(super::code_word(code));
            h.message = Some(reason(code, if output { Flow::Render } else { Flow::Capture }));
            if !d.added {
                h.state = if code == Code::Blocked { "blocked" } else { "refused" };
            }
        }
        h
    }

    /// Runs `job` on device `id` (the caller waits [`JOB_TIME`] first): its
    /// result, kept for the device until its next job.
    pub fn run(&self, id: &str, job: Job) -> Code {
        if job == Job::AllowUnsigned {
            self.allowed.store(true, Ordering::Release);
        }
        let mut devices = self.devices();
        if job == Job::RemoveAll {
            devices.clear();
            return Code::Done;
        }
        let d = devices.entry(id.to_string()).or_default();
        let code = match job {
            Job::Remove => {
                d.added = false;
                Code::Done
            }
            _ if id == BLOCKED && !self.allowed.load(Ordering::Acquire) => Code::Blocked,
            _ => {
                d.added = true;
                Code::Done
            }
        };
        d.last = (code != Code::Done).then_some(code);
        code
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_demo_plugin_goes_on_and_off_with_one_microphone_blocked_first() {
        let demo = DemoHost::new();
        assert_eq!(demo.host("demo-in-mic", false, Some("strong")).state, "not_added");
        assert_eq!(demo.run("demo-in-mic", Job::Add), Code::Done);
        let h = demo.host("demo-in-mic", false, Some("strong"));
        assert_eq!((h.state, h.added, h.processing, h.latency_ms, h.noise.as_deref()), ("running", true, true, Some(56.0), Some("strong")));
        // The headset's microphone: blocked, then allowed.
        assert_eq!(demo.run(BLOCKED, Job::Add), Code::Blocked);
        let h = demo.host(BLOCKED, false, None);
        assert_eq!((h.state, h.result), ("blocked", Some("blocked")));
        assert!(h.message.unwrap().contains("protected audio"));
        assert_eq!(demo.run(BLOCKED, Job::AllowUnsigned), Code::Done);
        assert_eq!(demo.host(BLOCKED, false, None).state, "running");
        // An output takes it, without delay; removing takes it off.
        assert_eq!(demo.run("demo-out-speakers", Job::Add), Code::Done);
        let h = demo.host("demo-out-speakers", true, Some("strong"));
        assert_eq!((h.state, h.latency_ms, h.noise, h.channels), ("running", None, None, Some(2)));
        assert_eq!(demo.run("demo-in-mic", Job::Remove), Code::Done);
        assert!(!demo.added("demo-in-mic") && demo.added("demo-out-speakers"));
        assert_eq!(demo.run("", Job::RemoveAll), Code::Done);
        assert!(!demo.added("demo-out-speakers"));
        // The pretended mute switch.
        assert!(!demo.muted("demo-in-mic"));
        demo.set_muted("demo-in-mic", true);
        assert!(demo.muted("demo-in-mic") && !demo.muted(BLOCKED));
        demo.set_muted("demo-in-mic", false);
        assert!(!demo.muted("demo-in-mic"));
        // One job at a time.
        let job = demo.start().unwrap();
        assert!(demo.busy() && demo.start().is_none());
        drop(job);
        assert!(!demo.busy());
    }
}
