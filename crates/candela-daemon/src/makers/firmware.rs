//! New firmware for the packages' devices: what each manufacturer's signed list says
//! (`candela_maker::firmware`), what the user decided about it, and installing it
//! (`candela_maker::update`).
//!
//! The list is a file in the release `firmware` of the manufacturer's repository. It is
//! fetched with the daily look for packages and compared here, so nobody learns which
//! devices somebody has. Its signature has to be the package's, and one with a lower number
//! than the known one never counts.
//!
//! Firmware is only ever installed when the user presses Install, on this PC, for one device
//! at a time: from a package that somebody vouches for (or with experimental drivers on), on
//! a device that its package says recovers from an update that was cut off. Meanwhile the
//! device is closed, the PC stays awake, and Candela's own update, a shutdown and the end of
//! the service wait. What was begun is noted on the disk with the file beside it, so that an
//! update that was cut off can be finished after the next start, also without the network.

use super::{Item, Makers, Standing, fetch, standing};
use crate::language::Lang;
use crate::state::{AppState, lock};
use crate::update::choice::LATER_S;
use crate::update::{Decide, now_s};
use candela_drivers::{Interface, hid_util};
use candela_games::files;
use candela_maker::device::Found;
use candela_maker::firmware::{self, Firmware, FirmwareList, FirmwareVersion, Kind};
use candela_maker::manifest::By;
use candela_maker::practice::{self, Practice};
use candela_maker::update::{self, Mode, Present, Progress};
use candela_maker::{Connection, Package, Product, wire};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The note of an update that was begun, beside the packages, and the firmware it installs:
/// `firmware-update-<maker>-<product>` with these ends. One of each for every product.
const NOTE: &str = "firmware-update-";
const NOTE_END: &str = ".json";
const FILE_END: &str = ".bin";
/// How long an update takes at most beside what its package says, for the restarts.
const RESTARTS: Duration = Duration::from_secs(180);
/// A device on a battery is only updated with this much left, in percent.
const BATTERY: u8 = 50;

/// What the user decided about a product's new version.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Decided {
    version: FirmwareVersion,
    /// Until when it isn't mentioned, in seconds since 1970; never again without it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    until: Option<u64>,
}

/// When Windows was given a notification of a product's new version ([`urgent`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Told {
    version: FirmwareVersion,
    at: u64,
}

/// An update that was begun, as it is noted on the disk.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Begun {
    maker: String,
    product: String,
    /// The product's name.
    name: String,
    to: FirmwareVersion,
    /// What the device said before: in update mode it may not say it any more.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    installed: Option<FirmwareVersion>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    hardware: Option<String>,
    at: u64,
}

impl Begun {
    fn is(&self, maker: &str, product: &str) -> bool {
        self.maker == maker && self.product == product
    }

    fn path(&self, dir: &Path, end: &str) -> PathBuf {
        dir.join(format!("{NOTE}{}-{}{end}", self.maker, self.product))
    }

    fn forget(&self, dir: &Path) {
        for end in [NOTE_END, FILE_END] {
            let _ = files::remove(&self.path(dir, end));
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum JobState {
    Running,
    Done,
    Failed,
}

/// The running update, or the last one.
struct Job {
    begun: Begun,
    state: JobState,
    progress: Arc<Progress>,
    error: Option<String>,
    /// How long it may take.
    most: Duration,
}

#[derive(Default)]
pub(super) struct Updates {
    job: Mutex<Option<Job>>,
    /// Those that a power cut, a crash or a fault ended, one for each product.
    interrupted: Mutex<Vec<Begun>>,
}

impl Updates {
    /// Reads the notes of updates that were cut off.
    pub fn load(dir: &Path) -> Self {
        let entries = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path());
        let read = |path: PathBuf| {
            let note = serde_json::from_slice::<Begun>(&files::read_regular(&path, 64 << 10).ok()?).ok()?;
            // (Its ids are parts of file names.)
            (note.path(dir, NOTE_END) == path).then_some(note)
        };
        let begun: Vec<Begun> = entries.filter_map(read).collect();
        for b in &begun {
            tracing::warn!("the firmware update of {:?} to {:?} didn't end", b.name, b.to);
        }
        Self { job: Mutex::default(), interrupted: Mutex::new(begun) }
    }
}

#[cfg(test)]
impl Updates {
    /// An update that runs, without its thread.
    pub fn pretend(&self, maker: &str, product: &str) {
        self.pretend_for(maker, product, Duration::ZERO);
    }

    /// The same, for a package whose updates take up to `most`.
    pub fn pretend_for(&self, maker: &str, product: &str, most: Duration) {
        let note = json!({ "maker": maker, "product": product, "name": "Hub Pro", "to": "1.4.0", "at": 0 });
        let begun = serde_json::from_value(note).unwrap();
        *lock(&self.job) = Some(Job { begun, state: JobState::Running, progress: Arc::default(), error: None, most });
    }

    pub fn pretend_done(&self) {
        *lock(&self.job) = None;
    }

    pub fn load_again(&self, dir: &Path) {
        *lock(&self.interrupted) = Self::load(dir).interrupted.into_inner().unwrap();
    }
}

#[cfg(test)]
impl Makers {
    /// A package's firmware update that runs, without its thread, which may take `most`.
    pub fn pretend_firmware(&self, most: Duration) {
        self.updates.pretend_for("example", "hub_pro", most);
    }
}

impl Makers {
    /// Whether firmware is being written to a device now.
    pub fn firmware_busy(&self) -> bool {
        self.firmware_wait().is_some()
    }

    /// How long a stop waits at most for the firmware being written now
    /// ([`Self::wait_for_firmware`]): the package's own limit. `None`: none is written.
    pub fn firmware_wait(&self) -> Option<Duration> {
        lock(&self.updates.job).as_ref().filter(|j| j.state == JobState::Running).map(|j| j.most)
    }

    /// The product of `maker` that is being updated: the device search leaves it alone.
    pub(super) fn updating(&self, maker: &str) -> Option<String> {
        let job = lock(&self.updates.job);
        job.as_ref().filter(|j| j.state == JobState::Running && j.begun.maker == maker).map(|j| j.begun.product.clone())
    }

    /// Why `maker`'s package has to stay as it is now.
    pub(super) fn held(&self, maker: &str) -> Result<(), String> {
        match self.updating(maker) {
            Some(_) => Err("one of its devices gets new firmware now: wait until that is done".into()),
            None => Ok(()),
        }
    }

    /// Waits until no firmware is written any more, as long as the package says it may take.
    pub fn wait_for_firmware(&self) {
        let Some(limit) = self.firmware_wait() else { return };
        tracing::info!("a device gets new firmware: waiting up to {} s for it before stopping", limit.as_secs());
        let end = Instant::now() + limit;
        while self.firmware_busy() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(50));
        }
        if self.firmware_busy() {
            tracing::warn!("the device's new firmware is still being written: stopping without it");
        }
    }

    /// Its manufacturer was removed, and so is what is kept of its firmware.
    pub(super) fn forget_firmware(&self, maker: &str) {
        let _ = files::remove(&self.dir.join(firmware::file_name(maker)));
        self.forget_begun(|b| b.maker == maker);
    }

    /// Forgets the updates that were cut off which `which` picks.
    fn forget_begun(&self, which: impl Fn(&Begun) -> bool) {
        lock(&self.updates.interrupted).retain(|b| {
            let gone = which(b);
            if gone {
                b.forget(&self.dir);
            }
            !gone
        });
    }
}

/// The kept list of the manufacturer with this key.
pub(super) fn kept(dir: &Path, maker: &str, key: &str) -> Option<FirmwareList> {
    let bytes = files::read_regular(&dir.join(firmware::file_name(maker)), firmware::MAX_SIZE).ok()?;
    FirmwareList::open(&bytes, maker, key).map_err(|e| tracing::warn!("{maker:?}: {e:?}")).ok()
}

/// Fetches the manufacturer's list; one that isn't there is no mistake.
pub(super) fn look(state: &AppState, id: &str) -> Result<(), String> {
    let makers = &state.makers;
    let (repository, key) = {
        let mut kept = lock(&makers.kept);
        let added = &kept.item(id)?.added;
        let Some(repository) = added.repository.clone() else { return Ok(()) };
        (repository, added.key.clone())
    };
    let name = firmware::file_name(id);
    let Some(bytes) = fetch::file(&makers.client(), &repository, firmware::TAG, &name, firmware::MAX_SIZE)? else {
        return Ok(());
    };
    let list = FirmwareList::open(&bytes, id, &key)?;
    let mut kept = lock(&makers.kept);
    let item = kept.item(id)?;
    if item.firmware.as_ref().is_some_and(|l| l.number >= list.number) {
        return Ok(());
    }
    item.firmware = Some(list);
    files::write(&makers.dir.join(&name), &bytes).map_err(|e| format!("{name}: {e}"))
}

/// A device of a package, as far as its firmware goes.
struct Here {
    id: String,
    maker: String,
    product: String,
    hardware: Option<String>,
    /// As it says it.
    said: Option<String>,
    version: Option<FirmwareVersion>,
    battery: Option<u8>,
}

fn here(state: &AppState) -> Vec<Here> {
    let devices = state.devices.snapshot();
    devices
        .into_iter()
        .filter_map(|d| {
            let packaged = d.packaged?;
            Some(Here {
                maker: candela_maker::maker_of(&d.info.driver)?.to_string(),
                product: packaged.product,
                hardware: packaged.hardware,
                version: d.info.firmware.as_deref().and_then(FirmwareVersion::read),
                said: d.info.firmware,
                battery: d.battery.filter(|b| !b.charging).map(|b| b.percent),
                id: d.info.id,
            })
        })
        .collect()
}

/// Why Candela can't install `f` at all, or `None` if it can.
fn cannot(item: &Item, standing: &Standing, experimental: bool, p: &Product, f: &Firmware, h: &Here) -> Option<&'static str> {
    if f.file.is_none() || p.update.is_none() || item.added.repository.is_none() {
        // (The page has the manufacturer's own link for it.)
        return Some("elsewhere");
    }
    if *standing != Standing::Verified && !experimental {
        return Some("experimental");
    }
    let refused = match &h.version {
        Some(v) => f.refuses(v, h.hardware.as_deref()).is_some(),
        // One that needs a certain version isn't put over an unknown one.
        None => f.from.is_some() || f.withdrawn.is_some(),
    };
    refused.then_some("not_for_it")
}

fn choice(item: &Item, product: &str, version: &FirmwareVersion) -> Option<Value> {
    let decided = item.added.firmware.get(product).filter(|d| d.version.same(version))?;
    match decided.until {
        None => Some(json!({ "kind": "skip" })),
        Some(until) if now_s() < until => Some(json!({ "kind": "later", "until": until })),
        Some(_) => None,
    }
}

/// `GET /api/firmware`: for each device of a package whose manufacturer has a list, what it
/// says; the running or last update; one that was cut off.
pub fn view(state: &AppState) -> Value {
    let experimental = state.overrides.experimental(&lock(&state.config));
    let here = here(state);
    let kept = lock(&state.makers.kept);
    let mut devices = serde_json::Map::new();
    for h in &here {
        let Some(item) = kept.items.get(&h.maker) else { continue };
        let (Some(list), Ok(package)) = (&item.firmware, &item.package) else { continue };
        let Some(p) = package.manifest.products.iter().find(|p| p.id == h.product) else { continue };
        let standing = standing(kept.list.as_ref(), &package.manifest, &package.key, None);
        let advice = list.advice(&p.id, h.version.as_ref(), h.hardware.as_deref());
        let versions = list.versions(&p.id, h.hardware.as_deref());
        if versions.is_empty() {
            continue;
        }
        let shown = |f: &Firmware| {
            json!({
                "version": f.version, "date": f.date, "kind": f.kind, "notes": f.notes, "page": f.page, "from": f.from,
                "withdrawn": f.withdrawn, "cannot": cannot(item, &standing, experimental, p, f, h),
                "installed": h.version.as_ref().is_some_and(|v| v.same(&f.version)),
                // Older than the installed one: going back. `null` when the device doesn't say.
                "older": h.version.as_ref().map(|v| v.newer_than(&f.version)),
            })
        };
        devices.insert(
            h.id.clone(),
            json!({
                "maker": h.maker, "product": p.id, "name": p.name, "installed": h.said,
                "minutes": p.update.as_ref().map(|u| u.minutes), "newest": advice.newest.map(|f| &f.version), "newer": advice.newer, "withdrawn": advice.withdrawn,
                "choice": advice.newest.and_then(|f| choice(item, &p.id, &f.version)),
                "versions": versions.into_iter().map(shown).collect::<Vec<_>>(),
            }),
        );
    }
    let interrupted = lock(&state.makers.updates.interrupted).clone();
    let interrupted: Vec<Value> = interrupted.iter().map(|b| json!({
        "maker": b.maker, "product": b.product, "name": b.name, "at": b.at, "to": kept.items.get(&b.maker).and_then(|i| goes_on(i, b)),
    })).collect();
    drop(kept);
    let updates = &state.makers.updates;
    let job = lock(&updates.job).as_ref().map(|j| {
        json!({
            "maker": j.begun.maker, "product": j.begun.product, "name": j.begun.name, "to": j.begun.to, "at": j.begun.at,
            "state": j.state,
            "percent": j.progress.percent(), "restarting": j.progress.restarting(), "error": j.error,
        })
    });
    // For the question before an update: a laptop on its battery is said there.
    let on_battery = super::pc_power::read().map(|b| json!({ "percent": b.percent }));
    json!({ "devices": devices, "job": job, "interrupted": interrupted, "on_battery": on_battery })
}

/// The version an update that was cut off goes on with: the one that was begun, or the newest
/// that fits where that one was withdrawn meanwhile.
fn goes_on(item: &Item, b: &Begun) -> Option<FirmwareVersion> {
    let list = item.firmware.as_ref()?;
    let hardware = b.hardware.as_deref();
    let fits = |f: &&Firmware| f.file.is_some() && fits_begun(f, b).is_ok();
    let same = list.version(&b.product, &b.to, hardware).filter(fits);
    same.or_else(|| list.versions(&b.product, hardware).into_iter().find(fits)).map(|f| f.version.clone())
}

/// Whether `f` may go to the device whose update `b` was cut off.
fn fits_begun(f: &Firmware, b: &Begun) -> Result<(), String> {
    let refused = match &b.installed {
        Some(v) => f.refuses(v, b.hardware.as_deref()),
        None => f.withdrawn.is_some().then(|| "the manufacturer withdrew this version".to_string()),
    };
    refused.map_or(Ok(()), Err)
}

/// Whether an update runs, failed or was cut off, for every page of the website: it asks
/// for [`view`] then.
pub fn is_open(state: &AppState) -> bool {
    let updates = &state.makers.updates;
    let job = lock(&updates.job).as_ref().is_some_and(|j| j.state != JobState::Done);
    job || !lock(&updates.interrupted).is_empty()
}

/// New firmware that matters and that nobody decided about yet.
#[derive(Clone, Debug, PartialEq)]
struct Open {
    maker: String,
    product: String,
    name: String,
    version: FirmwareVersion,
    kind: Kind,
    /// The installed version was withdrawn.
    withdrawn: bool,
}

fn open(state: &AppState) -> Vec<Open> {
    if !lock(&state.makers.kept).items.values().any(|i| i.firmware.is_some()) {
        return Vec::new();
    }
    let here = here(state);
    let kept = lock(&state.makers.kept);
    let mut out: Vec<Open> = Vec::new();
    for h in here {
        let Some(item) = kept.items.get(&h.maker) else { continue };
        let (Some(list), Ok(package)) = (&item.firmware, &item.package) else { continue };
        let advice = list.advice(&h.product, h.version.as_ref(), h.hardware.as_deref());
        let Some(f) = advice.newest.filter(|_| advice.newer || advice.withdrawn.is_some()) else { continue };
        let Ok(p) = product_of(package, &h.product) else { continue };
        let withdrawn = advice.withdrawn.is_some();
        if (f.kind == Kind::Normal && !withdrawn) || choice(item, &h.product, &f.version).is_some() {
            continue;
        }
        let new = Open { maker: h.maker, product: h.product, name: p.name.clone(), version: f.version.clone(), kind: f.kind, withdrawn };
        if !out.contains(&new) {
            out.push(new);
        }
    }
    out
}

/// The same for the website's dot: `Hub Pro 1.4.0`.
pub fn waiting(state: &AppState) -> Vec<String> {
    open(state).iter().map(|o| format!("{} {}", o.name, o.version)).collect()
}

/// What Windows shows a notification for, in the form of an alert: firmware that closes a
/// security hole, or that takes the place of a version that was withdrawn. Each once, when
/// it is first known ([`settle`]).
pub fn notices(state: &AppState) -> Vec<Value> {
    let lang = Lang::of_screen(&lock(&state.config));
    let open = open(state);
    let kept = lock(&state.makers.kept);
    let said = |o: &Open| {
        let told = kept.items.get(&o.maker)?.added.told.get(&o.product).filter(|t| t.version.same(&o.version))?;
        let text = if o.withdrawn { &words::WITHDRAWN } else { &words::SECURITY };
        Some(json!({
            "id": format!("firmware-{}-{}", o.maker, o.product), "name": lang.say(&words::TITLE, &[("name", &o.name)]),
            "text": lang.say(text, &[("version", &o.version.to_string())]), "since_s": now_s().saturating_sub(told.at),
        }))
    };
    open.iter().filter(|o| urgent(o)).filter_map(said).collect()
}

fn urgent(o: &Open) -> bool {
    o.withdrawn || o.kind == Kind::Security
}

/// Every few seconds while packages are in use: notes since when there is something urgent,
/// and forgets an update that was cut off once the device is back as usual.
pub(super) fn settle(state: &AppState) {
    let urgent: Vec<Open> = open(state).into_iter().filter(urgent).collect();
    if !urgent.is_empty() {
        let mut kept = lock(&state.makers.kept);
        let mut new = false;
        for o in urgent {
            let Ok(item) = kept.item(&o.maker) else { continue };
            if item.added.told.get(&o.product).is_none_or(|t| !t.version.same(&o.version)) {
                item.added.told.insert(o.product, Told { version: o.version, at: now_s() });
                new = true;
            }
        }
        if new && let Err(e) = state.makers.save(&kept) {
            tracing::warn!("manufacturers: {e}");
        }
    }
    let makers = &state.makers;
    if makers.firmware_busy() {
        return;
    }
    let open = lock(&makers.updates.interrupted).clone();
    if open.is_empty() {
        return;
    }
    let here = here(state);
    for begun in open {
        // One of two that is as usual says nothing about the other: that one still waits.
        let usual = here.iter().filter(|h| begun.is(&h.maker, &h.product) && h.version.is_some()).count();
        if usual == 1 && !waits(state, &begun) {
            tracing::info!("{:?} is back as usual: its update isn't open any more", begun.name);
            makers.forget_begun(|b| *b == begun);
        }
    }
}

/// The user hasn't got the device of a cut-off update any more (sent back, lost):
/// its note and the file kept to finish it go. Not while it is being updated.
pub fn forget_cut_off(state: &AppState, maker: &str, product: &str) -> Result<(), String> {
    let makers = &state.makers;
    if makers.updating(maker).as_deref() == Some(product) {
        return Err("its update runs now".into());
    }
    if !lock(&makers.updates.interrupted).iter().any(|b| b.is(maker, product)) {
        return Err(format!("no update of {product:?} by {maker:?} was cut off"));
    }
    tracing::info!("the cut-off firmware update of {maker:?}/{product:?} is forgotten: the device isn't here any more");
    makers.forget_begun(|b| b.is(maker, product));
    Ok(())
}

/// Whether a device in this product's update mode is plugged in.
fn waits(state: &AppState, begun: &Begun) -> bool {
    let ids: Vec<(u16, u16)> = {
        let kept = lock(&state.makers.kept);
        let Some(Ok(package)) = kept.items.get(&begun.maker).map(|i| &i.package) else { return true };
        let update = product_of(package, &begun.product).ok().and_then(|p| p.update.as_ref());
        update.into_iter().flat_map(|u| &u.usb).map(|u| (u.vid, u.pid)).collect()
    };
    !ids.is_empty() && hid_util::plugged::plugged().unwrap_or_default().iter().any(|p| ids.contains(&(p.vid, p.pid)))
}

/// Keeps what the user decided about a product's new version.
pub fn decide(state: &AppState, maker: &str, product: &str, version: &str, what: Decide) -> Result<(), String> {
    let version = FirmwareVersion::parse(version).ok_or_else(|| format!("{version:?} is not a version"))?;
    let mut kept = lock(&state.makers.kept);
    let item = kept.item(maker)?;
    if !item.firmware.as_ref().is_some_and(|l| l.products.get(product).is_some_and(|p| p.iter().any(|f| f.version.same(&version)))) {
        return Err(format!("there is no version {version} for {product}"));
    }
    let until = match what {
        Decide::Offer => {
            item.added.firmware.remove(product);
            return state.makers.save(&kept);
        }
        Decide::Later => Some(now_s() + LATER_S),
        Decide::Skip => None,
    };
    item.added.firmware.insert(product.to_string(), Decided { version, until });
    state.makers.save(&kept)
}

/// Installs `version` on the one device of this product that is plugged in: on a thread of
/// its own, followed with [`view`]. Call only when the user asked for exactly this.
pub fn install(state: &Arc<AppState>, maker: &str, product: &str, version: &str) -> Result<(), String> {
    let makers = &state.makers;
    let to = FirmwareVersion::parse(version).ok_or_else(|| format!("{version:?} is not a version"))?;
    if crate::update::game_running(state) {
        return Err("not while a game runs".into());
    }
    if state.flash_busy() {
        return Err("another device gets new firmware now: wait until that is done".into());
    }
    let experimental = state.overrides.experimental(&lock(&state.config));
    let again = lock(&makers.updates.interrupted).iter().find(|b| b.is(maker, product)).cloned();
    let devices: Vec<Here> = here(state).into_iter().filter(|h| h.maker == maker && h.product == product).collect();
    if devices.len() > 1 {
        return Err("two of them are plugged in: unplug the other one, so that it's clear which one gets the firmware".into());
    }
    let (package, repository, file) = {
        let kept = lock(&makers.kept);
        let item = kept.items.get(maker).ok_or_else(|| format!("no manufacturer {maker:?} was added"))?;
        let package = item.package.clone()?;
        let p = product_of(&package, product)?;
        let standing = standing(kept.list.as_ref(), &package.manifest, &package.key, None);
        if let Standing::Refused(why) = standing {
            return Err(why);
        }
        if !item.added.on {
            return Err("the manufacturer's package is switched off".into());
        }
        let list = item.firmware.as_ref().ok_or("the manufacturer has no list of firmware")?;
        // (A device in update mode doesn't tell its revision: it is the one from before.)
        let hardware = match devices.first() {
            Some(h) => h.hardware.as_deref(),
            None => again.as_ref().and_then(|b| b.hardware.as_deref()),
        };
        let f = list.version(product, &to, hardware).ok_or_else(|| format!("there is no version {to} for this device"))?;
        if let Some(h) = devices.first() {
            if let Some(why) = h.version.as_ref().and_then(|v| f.refuses(v, hardware)) {
                return Err(why);
            }
            if cannot(item, &standing, experimental, p, f, h).is_some() {
                return Err("Candela can't install this version".into());
            }
            if h.battery.is_some_and(|b| b < BATTERY) {
                return Err(format!("charge it first: at least {BATTERY} %"));
            }
        } else if let Some(b) = &again {
            fits_begun(f, b)?;
        } else {
            return Err("it isn't plugged in".into());
        }
        if standing != Standing::Verified && !experimental {
            return Err("turn on experimental drivers first: nobody vouches for this package".into());
        }
        // A laptop that switches itself off in the middle leaves a device to rescue.
        if let Some(why) = super::pc_power::refuses(super::pc_power::read()) {
            return Err(why);
        }
        let file = f.file.clone().ok_or("the manufacturer has no file for Candela")?;
        (package, item.added.repository.clone(), file)
    };
    let practice = devices.first().is_some_and(|h| h.id.ends_with(practice::ID));
    let p = product_of(&package, product)?;
    let most = Duration::from_secs(u64::from(p.update.as_ref().map_or(0, |u| u.minutes)) * 60) + RESTARTS;
    let (installed, hardware) = match (devices.first(), &again) {
        (Some(h), _) => (h.version.clone(), h.hardware.clone()),
        (None, Some(b)) => (b.installed.clone(), b.hardware.clone()),
        (None, None) => (None, None),
    };
    let begun = Begun { maker: maker.into(), product: product.into(), name: p.name.clone(), to, installed, hardware, at: now_s() };
    let progress = Arc::<Progress>::default();
    {
        let mut job = lock(&makers.updates.job);
        if job.as_ref().is_some_and(|j| j.state == JobState::Running) {
            return Err("another device gets new firmware now".into());
        }
        *job = Some(Job { begun: begun.clone(), state: JobState::Running, progress: Arc::clone(&progress), error: None, most });
    }
    let st = Arc::clone(state);
    let device = devices.into_iter().next().map(|h| h.id);
    let work = move || {
        let work = || begin(&st, &package, &begun, repository.as_deref(), &file, device.as_deref(), &progress, practice, again.is_some());
        // (Whatever happens, it ends: a stop of the service waits for it.)
        let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work));
        let done = done.unwrap_or_else(|_| Err("a fault in Candela ended it (the log has more)".into()));
        end(&st, &begun, &progress, done);
    };
    std::thread::Builder::new().name("firmware".into()).spawn(work).map(|_| ()).map_err(|e| {
        *lock(&makers.updates.job) = None;
        format!("cannot start the update: {e}")
    })
}

fn product_of<'a>(package: &'a Package, id: &str) -> Result<&'a Product, String> {
    package.manifest.products.iter().find(|p| p.id == id).ok_or_else(|| format!("the package has no product {id:?}"))
}

#[allow(clippy::too_many_arguments)]
fn begin(
    state: &Arc<AppState>,
    package: &Arc<Package>,
    begun: &Begun,
    repository: Option<&str>,
    file: &firmware::File,
    device: Option<&str>,
    progress: &Arc<Progress>,
    practice: bool,
    again: bool,
) -> Result<(), String> {
    let makers = &state.makers;
    // The file of an update that was cut off is still here.
    let kept = begun.path(&makers.dir, FILE_END);
    let here = files::read_regular(&kept, firmware::MAX_FILE).ok().filter(|b| file.is(b));
    let bytes = match here {
        Some(bytes) => bytes,
        None => {
            let repository = repository.ok_or("this package came as a file, without a repository")?;
            let bytes = fetch::file(&makers.client(), repository, firmware::TAG, &file.name, firmware::MAX_FILE)?;
            let bytes = bytes.ok_or_else(|| format!("{} isn't in the manufacturer's release", file.name))?;
            if !file.is(&bytes) {
                return Err(format!("{} isn't the file that the manufacturer signed for", file.name));
            }
            bytes
        }
    };
    let product = product_of(package, &begun.product)?;
    let job = update::Job { package, product, to: begun.to.clone(), firmware: bytes.as_slice().into(), progress: Arc::clone(progress), again };
    if practice {
        return rehearse(&job);
    }
    let note = serde_json::to_vec_pretty(begun).map_err(|e| e.to_string())?;
    files::make_dir(&makers.dir)
        .and_then(|()| files::write(&kept, &bytes))
        .and_then(|()| files::write(&begun.path(&makers.dir, NOTE_END), &note))
        .map_err(|e| format!("{}: {e}", makers.dir.display()))?;
    let api = hid_util::search::list_all().map_err(|e| format!("USB HID: {e}"))?;
    if let Some(id) = device
        && !state.close_for_update(id)
    {
        return Err("the device wasn't let go of in time. Nothing was sent to it".into());
    }
    let _awake = crate::session_events::StayAwake::new();
    tracing::info!("{:?}: installing firmware {:?}", begun.name, begun.to);
    update::run(&job, &mut Usb { package, api })
}

/// The demo's: the package's own code on the practice device.
fn rehearse(job: &update::Job<'_>) -> Result<(), String> {
    let io = Practice::new(job.package.file(&practice::file_name(&job.product.id)))?;
    let u = &job.product.usb[0];
    let found = Found { id: "practice".into(), location: "practice".into(), vid: u.vid, pid: u.pid, ..Found::default() };
    update::rehearse(job, Present { mode: Mode::Usual, found, io: io.into() })
}

fn end(state: &Arc<AppState>, begun: &Begun, progress: &Progress, done: Result<(), String>) {
    let makers = &state.makers;
    // While something of it is on the device and it isn't done, its note stays; so does that
    // of an earlier try.
    {
        let mut open = lock(&makers.updates.interrupted);
        let before = open.iter().position(|b| b.is(&begun.maker, &begun.product));
        if done.is_ok() || (!progress.wrote() && before.is_none()) {
            begun.forget(&makers.dir);
            before.map(|i| open.remove(i));
        } else if progress.wrote() {
            before.map(|i| open.remove(i));
            open.push(begun.clone());
        }
    }
    match &done {
        Ok(()) => tracing::info!("{:?}: it has firmware {:?} now", begun.name, begun.to),
        Err(e) => tracing::warn!("{:?}: installing firmware {:?}: {e}", begun.name, begun.to),
    }
    if let Some(j) = lock(&makers.updates.job).as_mut() {
        (j.state, j.error) = (if done.is_ok() { JobState::Done } else { JobState::Failed }, done.err());
    }
    state.rescan();
}

/// The real devices of a package.
struct Usb<'a> {
    package: &'a Package,
    api: hidapi::HidApi,
}

impl Usb<'_> {
    /// Lists the product's own ids afresh.
    fn list(&mut self, product: &Product) -> Result<(), String> {
        let _ = self.api.reset_devices();
        let ids: BTreeSet<(u16, u16)> = product.every_usb().map(|u| (u.vid, u.pid)).collect();
        ids.into_iter().try_for_each(|(vid, pid)| hid_util::search::add(&mut self.api, vid, pid)).map_err(|e| format!("USB HID: {e}"))
    }
}

impl update::Bus for Usb<'_> {
    fn is_there(&mut self, product: &Product) -> Result<bool, String> {
        self.list(product)?;
        Ok(self.api.device_list().next().is_some() || !wire::places(product.every_usb()).is_empty())
    }

    fn device(&mut self, product: &Product) -> Result<Option<Present>, String> {
        // (One that can't be listed while it restarts is just not there yet.)
        if let Err(e) = self.list(product) {
            tracing::debug!("{e}");
        }
        let api = &self.api;
        let infos: Vec<&hidapi::DeviceInfo> = api.device_list().collect();
        let listed: Vec<(String, Interface)> =
            infos.iter().map(|i| (i.path().to_string_lossy().into_owned(), Interface::of(i))).collect();
        let m = &self.package.manifest;
        let all = m.driven(&listed).into_iter().map(|f| (f, Mode::Usual)).chain(m.updating(&listed).into_iter().map(|f| (f, Mode::Update)));
        let mut mine: BTreeMap<String, (usize, Mode)> = BTreeMap::new();
        for ((at, _), mode) in all.filter(|((_, p), _)| p.id == product.id) {
            mine.entry(hid_util::physical_key(infos[at])).or_insert((at, mode));
        }
        const TWO: &str = "two of them are plugged in: unplug the other one, and try again";
        if mine.len() > 1 {
            return Err(TWO.into());
        }
        let Some(&(at, mode)) = mine.values().next() else {
            // Perhaps it isn't there by HID now.
            let raw = wire::places(product.every_usb());
            return match &raw[..] {
                [] => Ok(None),
                [place] => {
                    let Some((mode, u)) = (product.usb.iter().map(|u| (Mode::Usual, u)))
                        .chain(product.update.iter().flat_map(|u| &u.usb).map(|u| (Mode::Update, u)))
                        .find(|(_, u)| place.fits(u))
                    else {
                        return Ok(None);
                    };
                    let hid = product.every_usb().any(|o| o.by == By::Hid && o.id() == u.id());
                    // (Its HID interface may come up later than this one.)
                    let Some(io) = (!hid).then(|| place.open(u).ok()).flatten() else { return Ok(None) };
                    let found = Found {
                        id: "update".into(),
                        location: place.path.clone(),
                        serial: place.serial.clone(),
                        vid: place.ids.0,
                        pid: place.ids.1,
                        ..Found::default()
                    };
                    Ok(Some(Present { mode, found, io: Connection::new(None, Some(io)) }))
                }
                _ => Err(TWO.into()),
            };
        };
        // (It may still be coming up.)
        let Ok(io) = wire::connect(api, infos[at], product, false) else { return Ok(None) };
        let serial = infos[at].serial_number().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
        let found = Found {
            id: "update".into(),
            location: listed[at].0.clone(),
            serial,
            vid: listed[at].1.vid,
            pid: listed[at].1.pid,
            ..Found::default()
        };
        Ok(Some(Present { mode, found, io }))
    }

    fn drive(&mut self, board: &str) -> Result<Option<PathBuf>, String> {
        let is = |root: &PathBuf| {
            let info = files::read_regular(&root.join("INFO_UF2.TXT"), 4096).unwrap_or_default();
            let info = String::from_utf8_lossy(&info).into_owned();
            info.lines().any(|l| l.split_once(':').is_some_and(|(k, v)| k.trim() == "Board-ID" && v.trim() == board))
        };
        let mut found = drives().into_iter().filter(is);
        match (found.next(), found.next()) {
            (Some(_), Some(_)) => Err(format!("two drives are a {board}: unplug the other one, and try again")),
            (one, _) => Ok(one),
        }
    }

    fn wait(&mut self, time: Duration) {
        std::thread::sleep(time);
    }
}

/// The roots of the removable drives.
#[cfg(windows)]
fn drives() -> Vec<PathBuf> {
    use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
    use windows::core::HSTRING;
    const REMOVABLE: u32 = 2;
    // SAFETY: neither takes anything but a string that lives through the call.
    let there = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|i| there & (1 << i) != 0)
        .map(|i| format!(r"{}:\", char::from(b'A' + i)))
        .filter(|root| unsafe { GetDriveTypeW(&HSTRING::from(root.as_str())) } == REMOVABLE)
        .map(PathBuf::from)
        .collect()
}

#[cfg(not(windows))]
fn drives() -> Vec<PathBuf> {
    let user = std::env::var("USER").unwrap_or_default();
    ["/media", "/run/media", "/Volumes"]
        .into_iter()
        .flat_map(|at| [PathBuf::from(at), PathBuf::from(at).join(&user)])
        .flat_map(|at| std::fs::read_dir(at).into_iter().flatten().flatten().map(|e| e.path()))
        .collect()
}

/// What a notification says, in the website's languages.
mod words {
    use crate::language::Text;

    pub const TITLE: Text = [
        "New firmware: {name}",
        "Neue Firmware: {name}",
        "Nouveau firmware : {name}",
        "Firmware nuevo: {name}",
        "Firmware novo: {name}",
    ];
    pub const SECURITY: Text = [
        "Version {version} closes a security hole.",
        "Version {version} schließt eine Sicherheitslücke.",
        "La version {version} corrige une faille de sécurité.",
        "La versión {version} corrige un fallo de seguridad.",
        "A versão {version} corrige uma falha de segurança.",
    ];
    pub const WITHDRAWN: Text = [
        "The installed version was withdrawn. Version {version} takes its place.",
        "Die installierte Version wurde zurückgezogen. Version {version} ersetzt sie.",
        "La version installée a été retirée. La version {version} la remplace.",
        "La versión instalada se retiró. La versión {version} la sustituye.",
        "A versão instalada foi retirada. A versão {version} a substitui.",
    ];
}
