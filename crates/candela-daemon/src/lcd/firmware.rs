//! Firmware updates of the X870E Extreme's LCD panel (`candela_lcd`'s
//! `asus_rog_lcd::firmware`), as jobs the website follows: one at a time, on a
//! thread of their own, with progress to poll (`GET /api/lcd/firmware`).
//!
//! While one runs, the screen's own worker is stopped and rescans leave the ASUS
//! panels alone ([`FirmwareJobs::held`]): the panel leaves the bus and comes back as
//! another device, twice. Afterwards a rescan opens the screen again. On Windows the
//! PC is kept from going to sleep meanwhile (the panel runs on the board's standby
//! power, so sleep would cut the update off); elsewhere the website asks the user
//! not to let it sleep. An automatic update of Candela itself waits for the job,
//! and so do the service when it stops and an alert's shutdown, for a while
//! ([`super::LcdManager::flash_busy`], [`super::FLASH_WAIT`]): cut off between
//! erasing and the last chunk, the panel is left without firmware. The answer to
//! `POST /api/shutdown` says so, and the tray app's Restart and Setup wait as long.
//!
//! The panel can't tell whether it runs the patched firmware, so Candela keeps a
//! record (`Config::lcd_patched_firmware`): an update with the community's patched
//! file that succeeded sets it for that panel (by serial number, else the one
//! Extreme), any other update clears it, and so does one that failed after its erase
//! went out; one that failed before wrote nothing and leaves it. Only a panel in it is
//! offered live pictures (`asus_rog_lcd::stream`).

use crate::state::{AppState, lock};
use candela_lcd::clock::SystemClock;
use candela_lcd::drivers::asus_rog_lcd::{self, firmware, stream};
use firmware::{CheckedImage, FirmwareConsent, ImageKind, PanelMode, Stage, UpdateLink, UsbLink};
use serde::Serialize;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Makes the link to the panel: the real one, or a test's scripted panel.
type LinkMaker = Arc<dyn Fn() -> Box<dyn UpdateLink> + Send + Sync>;

/// How long the screen's worker may take to let go of the panel.
const LET_GO: Duration = Duration::from_secs(15);
/// What a panel in update mode is called (it has no screen of its own then).
const UPDATE_MODE_NAME: &str = "ROG Crosshair X870E Extreme LCD (update mode)";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    Running,
    Done,
    Failed,
}

/// One firmware update, as the website shows it.
#[derive(Clone, Debug, Serialize)]
pub struct Job {
    pub id: u64,
    pub kind: ImageKind,
    /// The screen it started from; `null` for a panel that was in update mode.
    pub lcd: Option<String>,
    pub state: JobState,
    pub stage: Stage,
    pub chunks_done: usize,
    pub chunks_total: usize,
    pub error: Option<String>,
    /// The erase went out before it failed: the panel stays in update mode.
    pub erased: bool,
    /// What to do next after a failure, or a remark after success.
    pub next: Option<String>,
}

/// Why an update didn't start.
#[derive(Debug)]
pub enum StartError {
    /// The request is wrong (a screen that isn't the Extreme's panel).
    Bad(String),
    /// Not now: no panel, another update runs, the feature is off.
    NotReady(String),
}

/// The firmware update, if one ran since the service started, and the hold on the
/// ASUS panels while one runs.
#[derive(Default)]
pub struct FirmwareJobs {
    job: Mutex<Option<Job>>,
    held: AtomicBool,
    /// A search for devices waited for the update ([`FirmwareJobs::search_waits`]).
    missed: AtomicBool,
    next_id: AtomicU64,
    link: Mutex<Option<LinkMaker>>,
}

impl FirmwareJobs {
    /// Rescans leave the ASUS panels closed: an update runs.
    pub fn held(&self) -> bool {
        self.held.load(Ordering::SeqCst)
    }

    /// Whether a search for devices waits: while an update runs none opens HID
    /// devices (a device rule's driver could take the panel in update mode). The
    /// update's end then looks for every device, not only the screens.
    pub fn search_waits(&self) -> bool {
        let waits = self.held();
        if waits {
            self.missed.store(true, Ordering::SeqCst);
        }
        waits
    }

    pub fn job(&self) -> Option<Job> {
        lock(&self.job).clone()
    }

    /// Whether an update runs now. An automatic program update and the service's
    /// stop wait for it ([`super::LcdManager::flash_busy`]).
    pub fn running(&self) -> bool {
        lock(&self.job)
            .as_ref()
            .is_some_and(|j| j.state == JobState::Running)
    }

    /// A job in `state`, as if an update had been started (tests).
    #[cfg(test)]
    pub(crate) fn pretend(&self, state: JobState) {
        *lock(&self.job) = Some(Job {
            id: 1,
            kind: ImageKind::Patched0109,
            lcd: None,
            state,
            stage: Stage::Starting,
            chunks_done: 0,
            chunks_total: firmware::CHUNKS,
            error: None,
            erased: false,
            next: None,
        });
    }

    fn update(&self, f: impl FnOnce(&mut Job)) {
        if let Some(j) = lock(&self.job).as_mut() {
            f(j);
        }
    }

    /// Updates go to a test's scripted panel instead of USB.
    #[cfg(test)]
    pub fn use_link(&self, make: impl Fn() -> Box<dyn UpdateLink> + Send + Sync + 'static) {
        *lock(&self.link) = Some(Arc::new(make));
    }

    /// The link to the panel: a test's, else USB while USB devices are on.
    fn make_link(&self, usb_on: bool) -> Option<Box<dyn UpdateLink>> {
        match lock(&self.link).clone() {
            Some(make) => Some(make()),
            None => usb_on.then(|| Box::new(UsbLink) as Box<dyn UpdateLink>),
        }
    }
}

/// Whether updates are offered: the ASUS screens' module is installed and
/// experimental drivers are on (the panel's driver is experimental), and the link
/// to the panel if USB devices are on.
fn link_for(s: &AppState) -> Result<Box<dyn UpdateLink>, String> {
    let (installed, experimental, usb) = {
        let cfg = lock(&s.config);
        (
            crate::modules::installed(&cfg, asus_rog_lcd::DRIVER),
            s.overrides.experimental(&cfg),
            s.overrides.hid(&cfg),
        )
    };
    if !installed || !experimental {
        return Err("Panel firmware updates need the ASUS ROG motherboard screens module and \
                    experimental drivers turned on."
            .into());
    }
    s.lcds
        .firmware
        .make_link(usb)
        .ok_or_else(|| "USB devices are turned off in Candela's settings.".into())
}

/// `GET /api/lcd/firmware`: the panels an update can go to and the last update.
pub fn status(s: &AppState) -> Value {
    let jobs = &s.lcds.firmware;
    let mut panels = Vec::new();
    if let Ok(mut link) = link_for(s) {
        for snap in s.lcds.snapshot() {
            if firmware::is_extreme(&snap.info) {
                panels.push(json!({ "lcd": snap.id, "name": snap.info.name, "mode": PanelMode::Normal }));
            }
        }
        // A panel in update mode has no screen: only USB shows it. Not looked for
        // while an update runs, which takes the panel through update mode itself.
        if !jobs.running() && link.present().is_ok_and(|p| p.update > 0) {
            panels.push(json!({ "lcd": null, "name": UPDATE_MODE_NAME, "mode": PanelMode::Update }));
        }
    }
    // `flash_busy`: whether a screen's memory or a device's firmware is written now
    // (Setup asks before it stops the service, which then waits for it);
    // `firmware_busy`: a manufacturer's package's firmware, for which Setup refuses.
    json!({ "panels": panels, "job": jobs.job(), "flash_busy": s.flash_busy(), "firmware_busy": s.makers.firmware_busy() })
}

/// **Rewrites the panel's firmware** with `image`, on a thread of its own; returns
/// the job as it starts. `lcd`: the screen the user started it from (the panel in
/// normal mode); a panel in update mode needs none. Call only in direct response to
/// the user's confirmed request.
pub fn start(
    s: &Arc<AppState>,
    image: CheckedImage,
    consent: FirmwareConsent,
    lcd: Option<String>,
) -> Result<Job, StartError> {
    let mut link = link_for(s).map_err(StartError::NotReady)?;
    if let Some(id) = &lcd {
        let snap = s
            .lcds
            .get(id)
            .ok_or_else(|| StartError::Bad(format!("no LCD screen {id}")))?;
        if !firmware::is_extreme(&snap.info) {
            return Err(StartError::Bad(format!(
                "Only the X870E Extreme's LCD panel can be updated; {} isn't supported.",
                snap.info.name
            )));
        }
    }
    let mode = link
        .present()
        .map_err(|e| StartError::NotReady(format!("Looking for the panel: {e}")))?
        .start()
        .map_err(StartError::NotReady)?;
    // The screen whose worker holds the panel: the one named, else the Extreme's.
    let screen = match mode {
        PanelMode::Update => None,
        PanelMode::Normal => lcd.clone().or_else(|| {
            s.lcds
                .snapshot()
                .into_iter()
                .find(|l| firmware::is_extreme(&l.info))
                .map(|l| l.id)
        }),
    };
    // What the record of patched panels will name: the screen's serial number
    // when it has one, else the one Extreme on this PC.
    let serial = screen
        .as_ref()
        .and_then(|id| s.lcds.get(id))
        .and_then(|l| l.info.serial);
    let key = stream::panel_key(serial.as_deref());
    let job = {
        let mut slot = lock(&s.lcds.firmware.job);
        if slot.as_ref().is_some_and(|j| j.state == JobState::Running) {
            return Err(StartError::NotReady(
                "A panel firmware update is already running.".into(),
            ));
        }
        let job = Job {
            id: s.lcds.firmware.next_id.fetch_add(1, Ordering::SeqCst) + 1,
            kind: image.kind(),
            lcd: screen.clone(),
            state: JobState::Running,
            stage: Stage::Starting,
            chunks_done: 0,
            chunks_total: firmware::CHUNKS,
            error: None,
            erased: false,
            next: None,
        };
        *slot = Some(job.clone());
        job
    };
    s.lcds.firmware.held.store(true, Ordering::SeqCst);
    let st = Arc::clone(s);
    let spawned = std::thread::Builder::new()
        .name("lcd-firmware".into())
        .spawn(move || run(st, link, image, consent, screen, key));
    if let Err(e) = spawned {
        s.lcds.firmware.held.store(false, Ordering::SeqCst);
        s.lcds.firmware.update(|j| {
            j.state = JobState::Failed;
            j.error = Some(format!("cannot start its thread: {e}"));
        });
        return Err(StartError::NotReady(format!("Cannot start the update: {e}")));
    }
    Ok(job)
}

/// The search at an update's end: for the screens, or for every device when a
/// search waited for the update.
fn search_after(s: &AppState) {
    if s.lcds.firmware.missed.swap(false, Ordering::SeqCst) {
        s.rescan();
    } else {
        s.rescan_lcds();
    }
}

fn run(
    s: Arc<AppState>,
    mut link: Box<dyn UpdateLink>,
    image: CheckedImage,
    consent: FirmwareConsent,
    screen: Option<String>,
    key: String,
) {
    let jobs = &s.lcds.firmware;
    let kind = image.kind();
    // A search that started before the hold ends first.
    drop(lock(&s.rescan_lock));
    s.lcds.end_panel_tries();
    let let_go = match &screen {
        Some(id) if s.lcds.alive(id) => {
            s.lcds.stop(id);
            s.lcds.wait_stopped(id, LET_GO)
        }
        _ => true,
    };
    let result = if let_go {
        let _awake = crate::session_events::StayAwake::new();
        firmware::flash(link.as_mut(), &SystemClock, &image, consent, &mut |p| {
            jobs.update(|j| {
                j.stage = p.stage;
                j.chunks_done = p.chunks_done;
                j.chunks_total = p.chunks_total;
            })
        })
        .map_err(|f| {
            let advice = f.advice().to_string();
            (f, advice)
        })
    } else {
        Err((
            firmware::FlashFailure {
                stage: Stage::Starting,
                erased: false,
                chunks_done: 0,
                reason: "the screen didn't let go of the panel in time".into(),
            },
            "Nothing was sent to the panel. Try again in a moment.".into(),
        ))
    };
    drop(link);
    // The record of patched panels: set by a patched image that went on, cleared
    // by anything else (ASUS's file, a failure after the erase: what the panel runs
    // is unknown). A failure before the erase wrote nothing: the panel runs what it
    // ran, and clearing the record would end its live pictures for no reason.
    let record = match &result {
        Ok(_) if kind == ImageKind::Patched0109 => Some(vec![key]),
        Err((f, _)) if !f.erased => None,
        _ => Some(Vec::new()),
    };
    let changed = record.is_some_and(|record| {
        let mut cfg = lock(&s.config);
        let changed = cfg.lcd_patched_firmware != record;
        cfg.lcd_patched_firmware = record;
        changed
    });
    if changed {
        tracing::info!(
            "LCD panel: {} the record of streaming firmware after this update",
            if lock(&s.config).lcd_patched_firmware.is_empty() { "out of" } else { "in" }
        );
        s.save_config();
    }
    // The screen comes back (or stays away while the panel is in update mode).
    jobs.held.store(false, Ordering::SeqCst);
    search_after(&s);
    jobs.update(|j| match result {
        Ok(done) => {
            j.state = JobState::Done;
            j.stage = Stage::Done;
            j.next = (!done.came_back).then(|| {
                "The panel hasn't come back yet. If it stays dark, shut the PC down, wait a \
                 few seconds and start it again."
                    .into()
            });
        }
        Err((f, advice)) => {
            j.state = JobState::Failed;
            j.stage = f.stage;
            j.chunks_done = f.chunks_done;
            j.erased = f.erased;
            j.error = Some(f.reason);
            j.next = Some(advice);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use candela_lcd::LcdInfo;

    #[test]
    fn only_the_extremes_screen_is_offered_the_update() {
        let info = |id: &str| LcdInfo {
            id: id.into(),
            name: "x".into(),
            vendor: "ASUS".into(),
            driver: asus_rog_lcd::DRIVER.into(),
            location: "x".into(),
            serial: None,
            firmware: None,
            width: 720,
            height: 1280,
            shape: candela_lcd::LcdShape::Rectangle,
        };
        assert!(firmware::is_extreme(&info("asus_rog_lcd:0b05:1c83:S")));
        assert!(!firmware::is_extreme(&info("asus_rog_lcd:0b05:1d93:S")));
    }

    /// While an update holds the panels no search looks for devices; the update's
    /// end looks for all of them.
    #[test]
    fn no_search_runs_while_the_panels_firmware_is_written() {
        let dir = std::env::temp_dir().join(format!("candela-firmware-search-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut cfg = crate::config::Config { demo: true, ..Default::default() };
        cfg.games.war_thunder.enabled = false;
        let overrides = crate::config::Overrides { demo: true, no_hid: true, ..Default::default() };
        let state = AppState::new(cfg, dir.join("config.json"), overrides);
        let jobs = &state.lcds.firmware;
        jobs.held.store(true, Ordering::SeqCst);
        for notes in [state.rescan(), state.rescan_lcds()] {
            assert!(notes.len() == 1 && notes[0].contains("firmware is being written"), "{notes:?}");
        }
        assert!(state.devices.snapshot().is_empty() && state.lcds.snapshot().is_empty());
        jobs.held.store(false, Ordering::SeqCst);
        search_after(&state);
        assert!(!state.devices.snapshot().is_empty(), "the devices are looked for");
        assert!(!jobs.missed.load(Ordering::SeqCst));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
