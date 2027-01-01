//! The rescue of the fans and pumps a service left at its last speeds (a crash, a
//! freeze, ended from Task Manager): one function ([`run`]) for the emergency
//! service and for `candela --hand-back-fans` (`candelaw`'s helper), and its
//! channels' part ([`channels`]) for the service's own start, before it opens any
//! device. Whichever gets the hardware claim first does everything; the other finds
//! nothing left.
//!
//! In order: Setup's mark (while Setup replaces or removes the files, nothing is
//! touched: `super::files_changing`); the hardware claim (another Candela that
//! holds it does the rescue at its start: then nothing); the motherboard's headers (`superio-fans.json`) and the
//! graphics cards' fans (`fans/gpu.rs`) handed back as before; then each device in
//! the records ([`super::records`]) whose driver rescues it with one set opened
//! afresh, pumps first, and each such channel given its rescue through
//! [`Device::rescue_fans`]: sent, read back where the driver can, let go of. A channel
//! whose set failed is tried again after [`PAUSE`] (a driver may say "not yet", as the
//! Galahad II LCD does until its start-up is done), until [`TRY_FOR`] has passed since
//! the device's first try; one whose device went away isn't. One pass, then it ends.
//! Handled channels leave the records; a device that isn't there keeps its entries.
//!
//! How a channel is rescued is its driver's word, kept in its entry
//! ([`candela_core::RescueBy`]): "not known" is left as it is and keeps its entry,
//! "by itself" (the device runs it again once Candela stops sending) is left too, and
//! its entry goes. The log says which.
//!
//! Nothing but fans and pumps: no colours, screens or settings (the device is never
//! started or stopped, only opened and dropped). `--no-hid`, native drivers off,
//! experimental drivers off and a driver's module not installed leave the recorded
//! devices alone, and so does a maker's program that runs the same fans
//! (`vendors::FANS_LEFT_TO_MAKER`): it runs them then. Time limits: [`PER_DEVICE`]
//! a device, [`IN_ALL`] in all, and a process that rescues stops after
//! [`HARD_STOP`] whatever happens, so it never holds the claim for good.

use super::records::{Entry, Place, RecordFile, Rescue};
use crate::config::{Config, Overrides};
use candela_core::{Device, DeviceError, FanKind, FanSet, RescueBy};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

/// Between two tries of a device's channels whose sets failed.
pub const PAUSE: Duration = Duration::from_secs(2);
/// No new try of a device starts later than this after its first. The Galahad II LCD
/// and Vision take about 12 s from a fresh open to their first speed (`candela-lcd`'s
/// `lianli_aio`: 10 s to settle, the firmware request, the handshake, 2 s), 16 s
/// when their replies take as long as they may, and 5 s more for each firmware
/// request they don't answer: this leaves room for two of those.
pub const TRY_FOR: Duration = Duration::from_secs(30);
/// How long the rescue of one device may take: its tries, and time for the last one
/// to end. Its own loop stops first ([`TRY_FOR`]), so what it did is reported.
pub const PER_DEVICE: Duration = Duration::from_secs(40);
/// A recorded channel its device doesn't list is only given up after this long (or at the
/// last try, if that comes first): some devices list their channels only some seconds after
/// they are opened.
pub const LISTS_WITHIN: Duration = Duration::from_secs(20);
/// How long the devices' part may take in all.
pub const IN_ALL: Duration = Duration::from_secs(90);
/// A process that rescues ends after this, whatever it waits for.
pub const HARD_STOP: Duration = Duration::from_secs(120);
/// How long the claim is waited for: a service that has just ended may not have let
/// go of it yet.
pub const CLAIM_WAIT: Duration = Duration::from_secs(5);

/// What a rescue is run with: the service's own arguments.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Job {
    /// The service's configuration file.
    pub config: PathBuf,
    pub no_hid: bool,
    pub experimental: bool,
    /// The guard's test switch: the demo's virtual devices only, nothing real (no
    /// board, no graphics card, no USB).
    pub demo: bool,
}

impl Job {
    /// From the service's arguments (`--config`, `--no-hid`, `--experimental`;
    /// `--demo` with the guard's test switch). The rest is passed over.
    pub fn from_args(args: &[String]) -> (Self, bool) {
        let mut job = Job::default();
        let (mut config, mut demo) = (None, false);
        let mut rest = args.iter();
        while let Some(arg) = rest.next() {
            match arg.as_str() {
                "--config" => config = rest.next().map(PathBuf::from),
                "--no-hid" => job.no_hid = true,
                "--experimental" => job.experimental = true,
                "--demo" => demo = true,
                super::DEMO_ARG => job.demo = true,
                _ => {}
            }
        }
        job.config = config.unwrap_or_else(Config::default_path);
        (job, demo)
    }

    fn overrides(&self) -> Overrides {
        Overrides { no_hid: self.no_hid, experimental: self.experimental, ..Default::default() }
    }

    /// Whether anything is recorded that this job would rescue.
    pub fn anything(&self) -> bool {
        RecordFile::next_to(&self.config).exists()
            || (!self.demo
                && (self.config.with_file_name(candela_sensors::superio::RECORDS_FILE).exists()
                    || self.config.with_file_name(crate::fans::gpu::FILE).exists()))
    }
}

/// How the rescue went.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Done {
    /// Nothing was recorded: nothing claimed, nothing opened.
    pub nothing: bool,
    /// Another Candela holds the hardware claim: its start does the rescue.
    pub held_elsewhere: bool,
    /// Setup replaces or removes Candela's files (`super::files_changing`): nothing
    /// is touched; the next start does the rescue.
    pub stood_down: bool,
    /// The recorded channels that got their rescue, by device and channel.
    pub rescued: Vec<(String, String)>,
}

/// The devices' part's times: [`Timing::REAL`], but in tests.
#[derive(Clone, Copy, Debug)]
pub struct Timing {
    /// [`PAUSE`].
    pub pause: Duration,
    /// [`TRY_FOR`].
    pub try_for: Duration,
    /// [`PER_DEVICE`].
    pub per_device: Duration,
    /// [`IN_ALL`].
    pub in_all: Duration,
}

impl Timing {
    pub const REAL: Self = Self { pause: PAUSE, try_for: TRY_FOR, per_device: PER_DEVICE, in_all: IN_ALL };
}

/// The whole rescue, for the emergency service and `candela --hand-back-fans`:
/// the claim, the board's headers, the graphics cards' fans, the recorded channels.
/// `log`: into the service's log file (not in tests).
pub fn run(job: &Job, log: bool) -> Done {
    if !job.anything() {
        return Done { nothing: true, ..Default::default() };
    }
    if super::files_changing() {
        return Done { stood_down: true, ..Default::default() };
    }
    // A service that starts meanwhile waits for this rather than stopping, and the
    // claim is taken after the mark, let go of before it (see `hardware_claim.rs`).
    let _mark = crate::hardware_claim::mark_rescue();
    let Ok(_claim) = crate::hardware_claim::claim(CLAIM_WAIT, || false) else {
        return Done { held_elsewhere: true, ..Default::default() };
    };
    if log {
        crate::logging::init(true);
    }
    let cfg = Config::load(&job.config).unwrap_or_default();
    let ov = job.overrides();
    if !job.demo {
        board_and_cards(job, &cfg, &ov);
    }
    let rescued = channels(job, &cfg, &ov, RealOpen::next_to(&job.config));
    Done { rescued, ..Default::default() }
}

/// The motherboard's headers and the graphics cards' fans a service left taken
/// over, handed back (what `candela --hand-back-fans` did before the records).
fn board_and_cards(job: &Job, cfg: &Config, ov: &Overrides) {
    use candela_sensors::superio;
    let records = job.config.with_file_name(superio::RECORDS_FILE);
    // Native drivers off leave the motherboard alone, as at the service's start.
    if ov.hid(cfg) && records.exists() {
        tracing::warn!("Candela ended without handing its motherboard fans back: handing them back now");
        superio::set_records_file(records);
        for note in superio::recover_at_start() {
            tracing::warn!("motherboard fans: {note}");
        }
    }
    let gpu_file = job.config.with_file_name(crate::fans::gpu::FILE);
    if !gpu_file.exists() {
        return;
    }
    if let Some(dir) = job.config.parent() {
        candela_gpu::set_state_dir(dir);
        candela_gpu::boot::keep_in(dir);
    }
    let ctx = candela_gpu::Context { elevated: crate::gpu::elevated(), experimental: ov.experimental(cfg), demo: false };
    let svc = candela_gpu::Service::following_experimental(Box::new(candela_gpu::open_for));
    crate::fans::gpu::recover_listed(&svc, ctx, &gpu_file);
}

/// Opens the recorded devices again, for the rescue alone.
pub trait Open: Send + Sync {
    /// Every device found at the places of `wanted` (others found along may come
    /// too: they are dropped unused). Called once, with at most [`IN_ALL`].
    fn open(&self, wanted: &[Entry], cfg: &Config, ov: &Overrides) -> Vec<Box<dyn Device>>;
}

/// The recorded channels' part of the rescue: each recorded device whose driver
/// rescues it with one set opened again, pumps first, each such channel given its
/// rescue; what was handled leaves the records. The channels rescued.
pub fn channels(job: &Job, cfg: &Config, ov: &Overrides, open: Arc<dyn Open>) -> Vec<(String, String)> {
    channels_timed(job, cfg, ov, open, Timing::REAL)
}

/// [`channels`] with `timing`.
pub fn channels_timed(job: &Job, cfg: &Config, ov: &Overrides, open: Arc<dyn Open>, timing: Timing) -> Vec<(String, String)> {
    let file = RecordFile::next_to(&job.config);
    let entries = match file.load() {
        Ok(entries) => entries,
        Err(e) => {
            tracing::warn!("emergency service: {e}");
            return Vec::new();
        }
    };
    if entries.is_empty() {
        return Vec::new();
    }
    tracing::warn!(
        "Candela didn't hand back {} fan or pump channel(s) when it last ended: the emergency service sets them now",
        entries.len()
    );
    let mut wanted = Vec::new();
    // Those that go back to their own control by themselves: nothing to do.
    let mut left_to_themselves = Vec::new();
    for e in entries.iter().filter(|e| allowed(job, cfg, ov, e)) {
        let name = said(std::slice::from_ref(e));
        match e.rescued_by {
            RescueBy::OneSet => wanted.push(e.clone()),
            RescueBy::Itself => {
                tracing::warn!(
                    "emergency service: {name}, {}: it runs itself again once Candela stops sending: nothing to do",
                    e.channel
                );
                left_to_themselves.push(e.key());
            }
            RescueBy::NotKnown => tracing::warn!(
                "emergency service: {name}, {}: left as it is: its driver has no rescue yet; its entry stays",
                e.channel
            ),
        }
    }
    let mut rescued = Vec::new();
    // Channels their device doesn't have any more (a fan taken out or replaced).
    let mut gone = Vec::new();
    if !wanted.is_empty() {
        let start = Instant::now();
        let devices = within(timing.in_all, {
            let (wanted, cfg, ov) = (wanted.clone(), cfg.clone(), ov.clone());
            move || open.open(&wanted, &cfg, &ov)
        });
        let mut devices = devices.unwrap_or_else(|| {
            tracing::warn!("emergency service: opening the devices took longer than {} s", timing.in_all.as_secs());
            Vec::new()
        });
        for (device, mut sets) in by_device(&wanted) {
            let left = timing.in_all.saturating_sub(start.elapsed());
            let Some(i) = devices.iter().position(|d| d.info().id == device) else {
                tracing::warn!("emergency service: {} isn't there now; its entry stays", said(&sets));
                continue;
            };
            if left.is_zero() {
                tracing::warn!("emergency service: out of time before {}; its entry stays", said(&sets));
                continue;
            }
            let name = said(&sets);
            sets.sort_by_key(|e| e.kind != FanKind::Pump);
            let dev = devices.swap_remove(i);
            // Its own tries stop early enough for `within` to hear what they did.
            let limit = timing.per_device.min(left);
            let tries_for = timing.try_for.min(limit.saturating_sub(timing.per_device.saturating_sub(timing.try_for)));
            let pause = timing.pause;
            match within(limit, move || rescue_device(dev, &sets, tries_for, pause)) {
                Some((done, not_there)) => {
                    rescued.extend(done.into_iter().map(|c| (device.clone(), c)));
                    gone.extend(not_there.into_iter().map(|c| (device.clone(), c)));
                }
                None => tracing::warn!("emergency service: {name} didn't answer within {} s; its entry stays", limit.as_secs()),
            }
        }
    }
    // What was handled leaves the records (read again: nothing else writes them now,
    // but a file that went bad meanwhile is left alone).
    let handled: Vec<(String, String)> = rescued.iter().cloned().chain(left_to_themselves).chain(gone).collect();
    if !handled.is_empty() {
        match file.read() {
            Ok(mut now) => {
                now.entries.retain(|e| !handled.contains(&e.key()));
                if let Err(e) = file.store_with(&now.entries, &now.unknown) {
                    tracing::warn!("emergency service: {e}");
                }
            }
            Err(e) => tracing::warn!("emergency service: {e}"),
        }
    }
    rescued
}

/// Whether `e`'s device may be opened by this rescue, said in the log when not.
fn allowed(job: &Job, cfg: &Config, ov: &Overrides, e: &Entry) -> bool {
    let name = said(std::slice::from_ref(e));
    let why = match &e.place {
        Place::Virtual if job.demo => None,
        Place::Virtual => Some("a demo device".to_string()),
        _ if job.demo => Some("a real device, in a test run".to_string()),
        Place::Other { what } => Some(format!("found through {what}, which the emergency service doesn't open")),
        _ if !ov.hid(cfg) => Some("native drivers are off (or --no-hid)".to_string()),
        p if p.experimental() && !ov.experimental(cfg) => Some("experimental drivers are off".to_string()),
        _ if !crate::modules::installed(cfg, &e.driver) => Some("its driver's module isn't installed".to_string()),
        _ => left_to_program(e, &crate::devices::process_names()),
    };
    if let Some(why) = &why {
        tracing::warn!("emergency service: {name}, {}: left as it is: {why}", e.channel);
    }
    why.is_none()
}

/// Why `e`'s fans are left to the program that runs them: one of
/// [`crate::vendors::FANS_LEFT_TO_MAKER`] runs among `running` (process names). Never
/// for Corsair's older Asetek coolers, which aren't in the list: iCUE can have one only
/// through Corsair's driver, and a try iCUE keeps from it just fails.
pub(super) fn left_to_program(e: &Entry, running: &[String]) -> Option<String> {
    crate::vendors::FANS_LEFT_TO_MAKER
        .iter()
        .find(|(driver, _)| *driver == e.driver)
        .and_then(|(_, app)| {
            let runs = crate::vendors::managed_by(running, &e.vendor);
            (runs == Some(*app)).then(|| format!("{app} runs, and runs these fans"))
        })
}

/// The entries by device, the devices with a pump first.
fn by_device(entries: &[Entry]) -> Vec<(String, Vec<Entry>)> {
    let mut devices: BTreeMap<String, Vec<Entry>> = BTreeMap::new();
    for e in entries {
        devices.entry(e.device.clone()).or_default().push(e.clone());
    }
    let mut out: Vec<(String, Vec<Entry>)> = devices.into_iter().collect();
    out.sort_by_key(|(_, sets)| !sets.iter().any(|e| e.kind == FanKind::Pump));
    out
}

/// The device of `sets` for the log: its maker and name, in quotes when somebody
/// gave it (`candela_core::device::said`).
fn said(sets: &[Entry]) -> String {
    sets.first().map_or_else(String::new, |e| format!("{} {}", e.vendor, candela_core::device::said(&e.device, &e.name)))
}

/// The set a rescue sends.
fn set_of(rescue: Rescue) -> FanSet {
    match rescue {
        Rescue::Hardware => FanSet::Hardware,
        // (The driver keeps it within the channel's limits.)
        Rescue::Full => FanSet::Duty(100.0),
    }
}

/// Gives each of `sets` (one device's, pumps first) its rescue; those that fail are
/// tried again after `pause`, as long as a try can start within `tries_for` of the
/// first, but not once the device went away. The device is dropped afterwards. The
/// channels done: only those whose set went out without an error (and read back where
/// the driver reads back) are said to be at full speed or handed back. And those the
/// device doesn't have any more: a try failed, and it lists its channels without them
/// after [`LISTS_WITHIN`] or at the last try (never for the error's kind alone, nor while
/// it lists none).
fn rescue_device(mut device: Box<dyn Device>, sets: &[Entry], tries_for: Duration, pause: Duration) -> (Vec<String>, Vec<String>) {
    let name = said(sets);
    let start = Instant::now();
    // A channel the opened device names as one its driver doesn't rescue this way is
    // left alone (an entry from another version of Candela).
    let channels = device.fan_channels();
    let mut todo: Vec<(String, FanSet)> = Vec::new();
    for e in sets {
        match channels.iter().find(|c| c.id == e.channel).map(|c| c.rescued_by) {
            Some(by) if by != RescueBy::OneSet => tracing::warn!(
                "emergency service: {name}, {}: left as it is: its driver has no rescue yet; its entry stays",
                e.channel
            ),
            _ => todo.push((e.channel.clone(), set_of(e.rescue))),
        }
    }
    let mut done = Vec::new();
    let mut gone = Vec::new();
    let mut tries = 0;
    while !todo.is_empty() {
        tries += 1;
        let results = device.rescue_fans(&todo);
        let last = start.elapsed() + pause > tries_for;
        // Asked again each time: a device may list its channels late.
        let listed = device.fan_channels();
        let decided = last || start.elapsed() >= LISTS_WITHIN;
        let not_there = |channel: &str| decided && !listed.is_empty() && !listed.iter().any(|c| c.id == channel);
        let mut again = Vec::new();
        for (channel, set) in todo {
            match results.iter().find(|(c, _)| *c == channel).map(|(_, r)| r) {
                Some(Ok(())) => {
                    match set {
                        FanSet::Duty(_) => tracing::warn!("emergency service: {name}, {channel}: at full speed"),
                        _ => tracing::warn!("emergency service: {name}, {channel}: handed back to its own control"),
                    }
                    done.push(channel);
                }
                Some(Err(DeviceError::Disconnected)) => {
                    tracing::warn!("emergency service: {name}, {channel}: the device went away; its entry stays");
                }
                Some(Err(e)) if not_there(&channel) => {
                    tracing::warn!("emergency service: {name}, {channel}: the device doesn't have it any more ({e}); its entry goes");
                    gone.push(channel);
                }
                Some(Err(e)) if !last => {
                    tracing::info!("emergency service: {name}, {channel}: not done ({e}); again in {} s", pause.as_secs());
                    again.push((channel, set));
                }
                Some(Err(e)) => tracing::warn!(
                    "emergency service: {name}, {channel}: not done after {tries} tries in {} s ({e}); its entry stays",
                    start.elapsed().as_secs()
                ),
                None if !last => again.push((channel, set)),
                None => tracing::warn!("emergency service: {name}, {channel}: no answer; its entry stays"),
            }
        }
        if !again.is_empty() {
            std::thread::sleep(pause);
        }
        todo = again;
    }
    (done, gone)
}

/// Runs `job` on a thread of its own and waits up to `limit` for it. `None`: it
/// took longer (it is left to end by itself).
fn within<T: Send + 'static>(limit: Duration, job: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("rescue".into())
        .spawn(move || {
            let _ = tx.send(job());
        })
        .ok()?;
    rx.recv_timeout(limit).ok()
}

/// Stops this process after [`HARD_STOP`], whatever it waits for: a rescue never
/// holds the claim for good.
pub fn hard_stop() {
    let _ = std::thread::Builder::new().name("hard-stop".into()).spawn(|| {
        std::thread::sleep(HARD_STOP);
        tracing::error!("emergency service: still busy after {} s; it ends now", HARD_STOP.as_secs());
        std::process::exit(3);
    });
}

/// The devices as Candela's own scan finds them, for the recorded places only.
pub struct RealOpen {
    /// The device rules' folder, `<config dir>/devices/`: a device a rule opened is
    /// found by them again (only with experimental drivers on, as in a scan).
    rules: PathBuf,
    /// The service's configuration file: the manufacturers' packages are beside it.
    config: PathBuf,
}

impl RealOpen {
    /// For the service whose configuration is `config`.
    pub fn next_to(config: &Path) -> Arc<dyn Open> {
        Arc::new(Self { rules: config.parent().unwrap_or(Path::new(".")).join("devices"), config: config.into() })
    }
}

/// The device rules a rescue looks for devices with, from the folder `dir`: those a
/// scan uses (`device_rules::load`, each one checked: never one like a device whose
/// driver runs fans, a pump or power), and only with experimental drivers on.
pub(super) fn rules_for(dir: &Path, experimental: bool) -> Vec<candela_drivers::rules::DeviceRule> {
    if experimental { crate::device_rules::load(dir).0 } else { Vec::new() }
}

/// The devices with these USB ids that a manufacturer's package has, opened for the safe
/// messages of their fans: no module runs.
fn open_makers(config: &Path, ids: &[(u16, u16)]) -> Vec<Box<dyn Device>> {
    let packages = crate::makers::Makers::load(config).for_rescue();
    let api = candela_drivers::hid_util::search::list_all()
        .map_err(|e| tracing::warn!("emergency service: USB HID unavailable: {e}"))
        .ok();
    let mut claims = crate::makers::found::wired(&packages);
    claims.extend(api.iter().flat_map(|api| crate::makers::found::claims(&packages, api)));
    let open = |c: &crate::makers::found::Claim| match c.open(api.as_ref(), true) {
        Ok(d) => Some(d),
        Err(e) => {
            tracing::warn!("emergency service: {:?}: {e:?}", c.product.name);
            None
        }
    };
    claims.iter().filter(|c| ids.contains(&c.ids)).filter_map(open).collect()
}

/// Two of Candela's own HID devices with one id (one serial number) as the service
/// tells them apart (`devices::twin`): one at the port recorded for the entry with the
/// plain id keeps that id, one whose port id is among `wanted` is that twin, and of
/// those named nowhere the first keeps the id. By their ports, so the system's order
/// doesn't matter.
pub fn twins(found: Vec<(Box<dyn Device>, String)>, wanted: &[Entry]) -> Vec<Box<dyn Device>> {
    use crate::devices::twin;
    let seen: Vec<(String, String, Option<String>)> = found
        .iter()
        .map(|(d, path)| (d.info().id.clone(), d.info().location.clone(), Some(path.clone())))
        .collect();
    let recorded_at = |old: &str, port: &str| {
        wanted.iter().any(|e| match &e.place {
            Place::Hid { path, .. } => e.device == old && twin::id(old, path) == port,
            _ => false,
        })
    };
    let ids = twin::assign(&seen, |_, _| false, |port| wanted.iter().any(|e| e.device == port), recorded_at);
    found
        .into_iter()
        .zip(ids)
        .map(|((device, _), id)| match id {
            Some(id) => twin::wrap(device, id),
            None => device,
        })
        .collect()
}

impl Open for RealOpen {
    fn open(&self, wanted: &[Entry], cfg: &Config, ov: &Overrides) -> Vec<Box<dyn Device>> {
        let ids: Vec<&str> = wanted.iter().map(|e| e.device.as_str()).collect();
        let mut found: Vec<Box<dyn Device>> = Vec::new();
        if wanted.iter().any(|e| e.place == Place::Virtual) {
            found.extend(
                candela_core::virtual_device::VirtualDevice::demo_set()
                    .into_iter()
                    .filter(|d| ids.contains(&d.info().id.as_str()))
                    .map(|d| Box::new(d) as Box<dyn Device>),
            );
        }
        // Nothing real is opened without native drivers (`allowed` sorted those out).
        if !ov.hid(cfg) || wanted.iter().all(|e| matches!(e.place, Place::Virtual | Place::Other { .. })) {
            return found;
        }
        let experimental = ov.experimental(cfg);
        let disabled = crate::modules::not_installed(cfg);
        // Those of a manufacturer's package are opened with it (makers.rs), for its safe
        // messages; Candela's own drivers don't get to see them.
        let (makers, own): (Vec<&Entry>, Vec<&Entry>) =
            wanted.iter().partition(|e| candela_maker::maker_of(&e.driver).is_some());
        if !makers.is_empty() {
            let ids = |e: &&Entry| match e.place {
                Place::Hid { vid, pid, .. } => Some((vid, pid)),
                _ => None,
            };
            found.extend(open_makers(&self.config, &makers.iter().filter_map(ids).collect::<Vec<_>>()));
        }
        let hid: Vec<(u16, u16)> = own
            .iter()
            .filter_map(|e| match e.place {
                Place::Hid { vid, pid, .. } | Place::Aio { vid, pid, .. } => Some((vid, pid)),
                _ => None,
            })
            .collect();
        if !hid.is_empty() {
            match candela_drivers::hid_util::search::list_all() {
                Ok(mut api) => {
                    let _ = api.reset_devices();
                    for &(vid, pid) in &hid {
                        let _ = candela_drivers::hid_util::search::add(&mut api, vid, pid);
                    }
                    if own.iter().any(|e| matches!(e.place, Place::Hid { .. })) {
                        let rules = rules_for(&self.rules, experimental);
                        let opts = candela_drivers::DetectOptions {
                            experimental,
                            disabled_drivers: disabled.clone(),
                            rules,
                            skip_paths: Vec::new(),
                        };
                        let opened = candela_drivers::detect(&api, &opts).into_iter().filter_map(|d| Some((d.result.ok()?, d.path)));
                        found.extend(twins(opened.collect(), wanted));
                    }
                    if wanted.iter().any(|e| matches!(e.place, Place::Aio { .. })) {
                        let opts = candela_lcd::DetectOptions {
                            experimental,
                            disabled_drivers: disabled.clone(),
                            ..Default::default()
                        };
                        found.extend(candela_lcd::detect_lighting(&api, &opts).into_iter().filter_map(|d| d.result.ok()));
                    }
                }
                Err(e) => tracing::warn!("emergency service: USB HID unavailable: {e}"),
            }
        }
        let usb_paths: Vec<&str> = wanted
            .iter()
            .filter_map(|e| match &e.place {
                Place::Usb { path, .. } => Some(path.as_str()),
                _ => None,
            })
            .collect();
        if wanted.iter().any(|e| matches!(e.place, Place::Usb { .. }) && e.driver == candela_drivers::lianli_flex_usb::DRIVER) {
            let flex = candela_drivers::lianli_flex_usb::detect(&|path, _| usb_paths.contains(&path));
            found.extend(flex.devices.into_iter().map(|f| f.device));
        }
        // Corsair's older Asetek coolers, by their place, opened for the rescue only:
        // clear to send (through Silicon Labs' library on Windows nothing: each try's
        // messages open and close the cooler), then the rescue's own messages. Never
        // left to iCUE: a try iCUE keeps from the cooler fails and is tried again.
        if wanted.iter().any(|e| matches!(e.place, Place::Usb { .. }) && e.driver == candela_drivers::asetek::DRIVER) {
            let coolers = candela_drivers::asetek::detect_for_rescue(&|path, _| usb_paths.contains(&path));
            found.extend(coolers.devices.into_iter().map(|f| f.device));
        }
        if wanted.iter().any(|e| {
            matches!(e.place, Place::Usb { .. })
                && e.driver != candela_drivers::lianli_flex_usb::DRIVER
                && e.driver != candela_drivers::asetek::DRIVER
        }) {
            let serial = candela_drivers::serial_port::detect(&|driver, port| {
                crate::modules::installed(cfg, driver) && usb_paths.contains(&port.path.as_str())
            });
            found.extend(serial.devices.into_iter().map(|f| f.device));
        }
        if wanted.iter().any(|e| e.place == Place::Wireless) {
            found.extend(candela_drivers::lianli_wireless::detect().devices);
        }
        found
    }
}
