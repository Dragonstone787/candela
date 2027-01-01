//! MSI Mystic Light: the USB lighting controller on MSI motherboards (`1462:<model
//! number>`, and `0DB0:0076` on newer boards), its onboard LEDs, JPIPE strips, 12 V
//! JRGB headers and 5 V addressable headers.
//!
//! Built from the written description in `docs/protocols/msi-mystic-light.md`
//! alone (Candela's clean-room process): the bytes come from there, the structure
//! from Candela's other drivers. Every board is experimental.
//!
//! The 800-series boards (X870, B850, B840, Z890, B860) share `0DB0:0076` with the
//! last of these boards but speak other reports, on another collection:
//! [`series800`] has them, and nothing else here touches them.
//!
//! # Why so careful
//!
//! Wrong reports have bricked these controllers for good: a settings report one
//! byte short, or of another board family's layout, was stored in the controller's
//! flash and the controller never enumerated again (section 2.6). So:
//!
//! - only the boards section 2.1 marks "per-LED" or "zones" are written to
//!   ([`boards`]); the others are listed and sent nothing, not even a read;
//! - the family (variant) comes from the length of the one settings read
//!   (feature report 0x52): 185 bytes (186 on Windows) starting with 0x52. Any
//!   other answer, or an error, and nothing more goes out: no other report is ever
//!   tried;
//! - everything that goes out passes the allow-list in [`gate`] first, in
//!   [`Port::send`], the only place this driver writes; the store byte of every
//!   settings report is 00, so nothing is ever saved on the controller;
//! - 13 ms pass between any two reports, 100 ms after the switch into the per-LED
//!   mode (MSI's own pause after a settings report, open question 25);
//! - on Windows, where Candela's HID layer fits every feature report to the
//!   collection's longest, a board whose collection is too short for its reports
//!   is sent nothing, and a report longer than that is refused, never cut (open
//!   question 22).
//!
//! # Lighting
//!
//! Per-LED boards: one settings report switches the controller into its per-LED
//! mode (13 G3 to G5), then frames (feature report 0x53, 240 slots) carry every LED.
//! While the addressable headers hold at most 40, 40 and 120 LEDs one frame carries
//! everything ("sync"); above that each header gets a frame of its own and the
//! switch report says so ("separate"), which costs frame rate. The user's LED
//! counts only decide the mode; they are never written. Zone boards: each change
//! is one settings report with a static colour per record (13 G8).
//!
//! # Giving the lighting back
//!
//! The settings read when Candela first takes the board are its own lighting. At
//! every stop (Candela quits, the board is switched off in Candela, the PC shuts
//! down or restarts, and before a sleep when the user chose its own lighting for
//! it) per-LED boards get black frames, then every board gets those settings back
//! with store byte 00. They are kept for the whole run, across reopens, and never
//! replaced by a state Candela caused. Candela has no store of its own for values a
//! driver keeps from one run to the next, so when the board is already in its
//! per-LED mode at the first read (another program, or a crash, left it so: open
//! question 4), its own lighting isn't known: Candela then leaves the last frame
//! showing at stop and tells the user that a restart of the PC brings the board's
//! own lighting back.
//!
//! # Errors
//!
//! A failed write ends the device's session (it reports a disconnect), so the
//! service closes the controller and opens it again, which reads the settings and
//! sends the switch report again (sections 7.6 and 8). If the reopened controller
//! fails too, Candela stops driving the board for the rest of the run and says so.
//!
//! # Not done
//!
//! MSI's own software (MSI Center's Mystic Light, Dragon Center and their service)
//! should be detected and warned about, but the description names no process, so
//! Candela's list of other software has no MSI entry yet (open question 15).

mod boards;
mod gate;
mod layout;
mod reports;
mod series800;
#[cfg(test)]
mod tests;

use crate::hid_util::{self, HidIo, classify};
use crate::{Opened, SupportedDevice};
use boards::{Board, Drive, MSI, SHARED};
/// The ids this driver never opens, for the rules' registry ([`crate::rules::NEVER_OPEN`]).
pub(crate) use boards::NEVER_OPENED;
use candela_core::with_parts::{Ports, WithParts};
use candela_core::sleep::{SleepLighting, SleepShow};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, Resend, Rgb, ZoneInfo,
};
use gate::{Gate, Out};
use hidapi::HidApi;
use layout::{Argb, Place, Zone};
use reports::{Mode, SETTINGS, SLOTS, Variant};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "msi_mystic_light";

/// The controller's single interface, and on Windows its collection with usage
/// page 0x0001 and usage 0x00 (section 2). On `0DB0:0076` this leaves out the
/// vendor-defined collection of the newest boards' other protocol.
const fn entry(vid: u16, pid: u16, name: &'static str) -> SupportedDevice {
    SupportedDevice {
        driver: DRIVER,
        vendor: "MSI",
        name,
        vid,
        pid: Some(pid),
        interface: Some(0),
        usage_page: Some(0x0001),
        usage: Some(0x0000),
        collection: None,
        experimental: true,
    }
}

/// The 800-series boards: the same id, told apart by the collection. Which
/// interface it sits on isn't certain, so its number isn't asked for (section 2 of
/// `docs/protocols/msi-mystic-light-2.md`).
const SERIES_800: SupportedDevice = SupportedDevice {
    interface: None,
    usage_page: Some(boards::OTHER_PROTOCOL_PAGE),
    usage: Some(series800::USAGE),
    ..entry(
        SHARED.0,
        SHARED.1,
        "Mystic Light controller (800-series board)",
    )
};

/// Every id of the table: the boards of section 2.1 by product id, the shared
/// `0DB0:0076`, and the ids listed without being driven (2.2, 2.3), so the user
/// sees why such a board gets nothing.
const ENTRY_COUNT: usize = {
    let mut n = 2 + boards::UNKNOWN.len() + boards::VARIANT_C.len();
    let mut i = 0;
    while i < boards::BOARDS.len() {
        if boards::BOARDS[i].by_pid() {
            n += 1;
        }
        i += 1;
    }
    n
};

const ENTRIES: [SupportedDevice; ENTRY_COUNT] = {
    let mut out = [entry(SHARED.0, SHARED.1, "Mystic Light controller"); ENTRY_COUNT];
    out[1] = SERIES_800;
    let mut n = 2;
    let mut i = 0;
    while i < boards::BOARDS.len() {
        let b = &boards::BOARDS[i];
        if b.by_pid() {
            out[n] = entry(MSI, b.model, b.name);
            n += 1;
        }
        i += 1;
    }
    let mut i = 0;
    while i < boards::UNKNOWN.len() {
        out[n] = entry(
            MSI,
            boards::UNKNOWN[i],
            "Mystic Light controller (unknown board)",
        );
        n += 1;
        i += 1;
    }
    let mut i = 0;
    while i < boards::VARIANT_C.len() {
        out[n] = entry(MSI, boards::VARIANT_C[i].0, boards::VARIANT_C[i].1);
        n += 1;
        i += 1;
    }
    out
};

pub const SUPPORTED: &[SupportedDevice] = &ENTRIES;

/// What Candela does with an entry, for the lists of supported devices
/// ([`crate::listed`]), from the board table: nothing with a board listed as
/// [`Drive::NotDriven`], nor with the ids listed without being driven (2.2, 2.3).
/// The shared id's boards are known only once one is opened.
pub(crate) fn driven(entry: &SupportedDevice) -> crate::listing::Driven {
    use crate::listing::Driven;
    let Some(pid) = entry.pid.filter(|_| entry.vid == MSI) else {
        return Driven::All;
    };
    let listed_only = boards::UNKNOWN.contains(&pid) || boards::VARIANT_C.iter().any(|&(p, _)| p == pid);
    let board = boards::BOARDS.iter().find(|b| b.by_pid() && b.model == pid);
    if listed_only || board.is_some_and(|b| b.drive == Drive::NotDriven) {
        Driven::Not
    } else {
        Driven::All
    }
}

/// The sleep look that gives the board its own lighting back.
const OWN_LIGHTING: &str = "own-lighting";

/// Frames per second on zone boards, where every change is a whole settings
/// report. The description gives no rate (only "send when a colour changed");
/// Candela keeps it low (open question 13).
const ZONE_FPS: f32 = 10.0;

/// Answers to other programs' commands dropped before the firmware read, at most.
const DRAIN_MAX: usize = 64;

/// Pauses and waits.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Timing {
    /// Between any two reports (section 8).
    pub gap: Duration,
    /// After the switch into the per-LED mode, before the next report: MSI's own
    /// pause after a settings report (open question 25).
    pub after_switch: Duration,
    /// The longest wait for the firmware version's answer (section 8).
    pub reply: Duration,
}

impl Timing {
    pub(crate) const REAL: Timing = Timing {
        gap: Duration::from_millis(13),
        after_switch: Duration::from_millis(100),
        reply: Duration::from_secs(1),
    };
}

/// Why a report didn't go out.
#[derive(Debug)]
pub(crate) enum Unsent {
    /// The gate refused it: nothing was sent.
    Refused(String),
    /// It was sent and the transfer failed.
    Failed(DeviceError),
}

/// The controller, behind the gate.
pub(crate) struct Port<I: HidIo> {
    io: I,
    gate: Gate,
    timing: Timing,
    /// When the last report went out (or a read was made). Starts at the opening:
    /// a report a previous handle sent may have just gone out.
    last: Instant,
    /// The pause the last report asks for before the next one.
    gap: Duration,
}

impl<I: HidIo> Port<I> {
    /// `gate` learns how long the HID layer makes every feature report (Windows).
    pub(crate) fn new(mut io: I, mut gate: Gate, timing: Timing) -> Self {
        gate.collection(io.feature_report_len());
        Port {
            io,
            gate,
            timing,
            last: Instant::now(),
            gap: timing.gap,
        }
    }

    fn pace(&mut self) {
        let wait = self.gap.saturating_sub(self.last.elapsed());
        if !wait.is_zero() {
            std::thread::sleep(wait);
        }
    }

    /// Sends one report. The only place this driver writes to the controller:
    /// the gate checks the report first, then the pause since the last one.
    pub(crate) fn send(&mut self, out: Out<'_>) -> Result<(), Unsent> {
        self.gate.check(&out).map_err(Unsent::Refused)?;
        self.pace();
        let result = match out {
            Out::Feature(b) => self.io.send_feature_report(b),
            Out::Command(b) => self.io.write(b).map(|_| ()),
        };
        self.last = Instant::now();
        // A settings report that leaves the gate in a mode is the switch report.
        let switched = matches!(out, Out::Feature(b) if b.first() == Some(&SETTINGS))
            && self.gate.mode().is_some();
        self.gap = if switched {
            self.timing.after_switch.max(self.timing.gap)
        } else {
            self.timing.gap
        };
        result.map_err(|e| Unsent::Failed(classify(e)))
    }

    /// Reads the settings report (13 G1) into a buffer far longer than it, so its
    /// true length shows.
    pub(crate) fn read_settings(&mut self) -> DeviceResult<Vec<u8>> {
        self.gate
            .check_read(SETTINGS)
            .map_err(DeviceError::Protocol)?;
        self.pace();
        let mut buf = vec![0u8; reports::READ_LEN];
        buf[0] = SETTINGS;
        let result = self.io.get_feature_report(&mut buf);
        self.last = Instant::now();
        self.gap = self.timing.gap;
        let n = result.map_err(classify)?;
        buf.truncate(n);
        Ok(buf)
    }

    /// The firmware version byte (4.7, 13 G2): the answers to other programs'
    /// commands still waiting are dropped first. `None` when the command fails
    /// or no answer comes within the timeout.
    pub(crate) fn read_firmware(&mut self) -> Option<u8> {
        let mut buf = [0u8; reports::COMMAND_LEN];
        for _ in 0..DRAIN_MAX {
            match self.io.read_timeout(&mut buf, 0) {
                Ok(n) if n > 0 => {}
                _ => break,
            }
        }
        if let Err(e) = self.send(Out::Command(&reports::firmware_command())) {
            tracing::debug!("MSI Mystic Light: firmware-version read not sent: {e:?}");
            return None;
        }
        let deadline = Instant::now() + self.timing.reply;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let ms = left.as_micros().div_ceil(1000).min(i32::MAX as u128) as i32;
            match self.io.read_timeout(&mut buf, ms) {
                Ok(n) => {
                    if let Some(v) = reports::firmware_version(&buf[..n]) {
                        return Some(v);
                    }
                }
                Err(_) => return None,
            }
            if Instant::now() >= deadline {
                return None;
            }
        }
    }
}

/// What the board showed before Candela took it.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Held {
    /// Its settings as read, store byte 00: sent back at stop.
    Own([u8; reports::SETTINGS_LEN]),
    /// It was already in the per-LED mode, or showed colours Candela had sent: its
    /// own lighting isn't known (open question 4).
    Unknown,
}

/// What Candela keeps about one controller for as long as it runs: across the
/// reopens after a failed write or a sleep.
#[derive(Clone, Debug, Default)]
struct Remembered {
    /// Its own lighting, from the first read; `None` once handed back.
    held: Option<Held>,
    /// A write failed and the controller is being opened once more (section 8).
    failed_once: bool,
    /// Why nothing more goes to it in this run.
    refused: Option<String>,
    /// What only an 800-series board needs.
    series800: series800::Kept,
}

/// The registry of [`Remembered`], by device id.
#[cfg(not(test))]
fn remember<R>(id: &str, f: impl FnOnce(&mut Remembered) -> R) -> R {
    static KEPT: std::sync::Mutex<Option<HashMap<String, Remembered>>> =
        std::sync::Mutex::new(None);
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    f(kept
        .get_or_insert_with(HashMap::new)
        .entry(id.to_string())
        .or_default())
}

/// Each test thread has a registry of its own.
#[cfg(test)]
fn remember<R>(id: &str, f: impl FnOnce(&mut Remembered) -> R) -> R {
    thread_local! {
        static KEPT: std::cell::RefCell<HashMap<String, Remembered>> = std::cell::RefCell::new(HashMap::new());
    }
    KEPT.with(|k| f(k.borrow_mut().entry(id.to_string()).or_default()))
}

/// The board's own lighting from a 185-byte answer, unless it isn't (open
/// question 4): the per-LED mode, or on a zone board colours in exactly the form
/// Candela sends (a run that ended without handing back).
fn held_from(board: &Board, answer: &[u8]) -> Held {
    match reports::hand_back(answer) {
        Some(own)
            if !reports::in_per_led_mode(&own)
                && !(board.drive == Drive::Zones && reports::is_zone_report(board, &own)) =>
        {
            Held::Own(own)
        }
        _ => Held::Unknown,
    }
}

/// The device as found by the enumeration.
pub(crate) struct Found<'a> {
    pub vid: u16,
    pub pid: u16,
    pub usage_page: u16,
    pub serial: Option<&'a str>,
    /// [`hid_util::device_id`].
    pub id: &'a str,
}

/// Which board a matched device is, without any I/O (7.1 steps 1, 2 and 4): the
/// board when Candela drives it, otherwise why not.
pub(crate) fn identify(
    found: &Found<'_>,
    entry: &SupportedDevice,
) -> Result<&'static Board, String> {
    let ids = (found.vid, found.pid);
    if boards::NEVER_OPENED.contains(&ids) || found.usage_page == boards::OTHER_PROTOCOL_PAGE {
        return Err(format!(
            "{:04x}:{:04x} (usage page {:04x}) speaks another protocol: never opened",
            found.vid, found.pid, found.usage_page
        ));
    }
    // Only the ids of the table: a device rule can't make this driver write to a
    // controller whose layout nobody knows.
    let listed = SUPPORTED
        .iter()
        .any(|e| (e.vid, e.pid) == (ids.0, Some(ids.1)));
    if !listed || (entry.vid, entry.pid) != (ids.0, Some(ids.1)) {
        return Err(format!(
            "{:04x}:{:04x}: only the boards in Candela's own list are opened (a wrong report has \
             bricked these controllers), not devices a rule names",
            found.vid, found.pid
        ));
    }
    if let Some(why) = remember(found.id, |r| r.refused.clone()) {
        return Err(why);
    }
    let model = if ids == SHARED {
        match found.serial.and_then(boards::model_from_serial) {
            Some(m) => m,
            None => {
                return Err(format!(
                    "its serial number ({:?}) doesn't start with a model number, so which board \
                     it is can't be told; Candela sends it nothing",
                    found.serial.unwrap_or("")
                ));
            }
        }
    } else {
        found.pid
    };
    match boards::find(model).filter(|b| ids != SHARED || !boards::OWN_ID_ONLY.contains(&b.model)) {
        Some(b) if b.drive != Drive::NotDriven => Ok(b),
        Some(b) => Err(format!(
            "{} (MS-{model:04X}): Candela doesn't drive this board's lighting{} and sends it nothing",
            b.name,
            b.why.map(|w| format!(" ({w})")).unwrap_or_default()
        )),
        None => {
            if let Some((_, name)) = boards::VARIANT_C.iter().find(|(m, _)| *m == model) {
                Err(format!(
                    "{name} (MS-{model:04X}): its controller's older reports aren't written to (whether \
                     they are saved in its flash is unknown); Candela sends it nothing"
                ))
            } else {
                Err(format!(
                    "board MS-{model:04X}: not in Candela's list of MSI boards, so its layout isn't \
                     known; Candela sends it nothing"
                ))
            }
        }
    }
}

/// The DMI board name's model number against the one the controller gave (7.1
/// step 2). A name without "(MS-…)" at its end says nothing; another model number
/// means the board isn't what the controller says, and it is left alone (open
/// question 14).
pub(crate) fn cross_check(board: &Board, dmi: Option<&str>) -> Result<(), String> {
    match dmi.and_then(boards::model_from_dmi) {
        Some(m) if m != board.model => Err(format!(
            "the controller says MS-{:04X} ({}), the BIOS says {}: Candela sends it nothing",
            board.model,
            board.name,
            dmi.unwrap_or_default()
        )),
        _ => Ok(()),
    }
}

/// The DMI board name ("PRO B760M-G DDR4 (MS-7D90)"), as far as Candela reads it.
#[cfg(target_os = "linux")]
fn board_name() -> Option<String> {
    std::fs::read_to_string("/sys/class/dmi/id/board_name")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

#[cfg(windows)]
fn board_name() -> Option<String> {
    crate::asus_aura_usb::windows_bios_value("BaseBoardProduct")
}

#[cfg(not(any(target_os = "linux", windows)))]
fn board_name() -> Option<String> {
    None
}

/// What the device is called and where it is.
pub(crate) struct Meta {
    pub id: String,
    pub name: String,
    pub location: String,
    pub serial: Option<String>,
}

/// A driven board on an open controller.
pub(crate) struct MysticLight<I: HidIo> {
    port: Port<I>,
    board: &'static Board,
    info: DeviceInfo,
    zones: Vec<Zone>,
    infos: Vec<ZoneInfo>,
    windows: bool,
    /// The settings read at opening, for the first start.
    fresh: Option<Vec<u8>>,
    /// The last frame sent, to send only changes.
    shown: Option<Vec<Rgb>>,
    /// A transfer failed on this handle: nothing more goes out on it.
    broken: bool,
    /// Opened again after a failed write: the first write that works ends that.
    retrying: bool,
}

/// Reads the settings and the firmware version of an opened controller (7.1
/// steps 3 and 5). A wrong answer: nothing more is sent to it in this run. A read
/// that fails (busy after a wake, held by another program) may be tried again later:
/// it changes nothing on the board.
pub(crate) fn connect<I: HidIo>(
    io: I,
    board: &'static Board,
    meta: Meta,
    windows: bool,
    timing: Timing,
) -> Result<(MysticLight<I>, Vec<String>), String> {
    let id = meta.id.clone();
    let refuse = |why: String| {
        remember(&id, |r| r.refused = Some(why.clone()));
        why
    };
    let mut port = Port::new(io, Gate::new(board), timing);
    if windows {
        // Every report to this board must fit the collection's longest feature
        // report, or Windows' path would cut it (open question 22).
        let needed = match board.drive {
            Drive::PerLed => reports::FRAME_LEN,
            _ => reports::SETTINGS_LEN,
        };
        let longest = port.gate.longest();
        if longest.is_none_or(|n| n < needed) {
            return Err(format!(
                "its collection's longest feature report is {}, shorter than the {needed} bytes \
                 this board's reports have; Candela sends it nothing",
                longest.map_or_else(|| "unknown".to_string(), |n| format!("{n} bytes"))
            ));
        }
    }
    let answer = port.read_settings().map_err(|e| {
        format!(
            "the settings read failed ({e}): not a controller Candela knows, or it doesn't answer; \
             nothing else was sent to it"
        )
    })?;
    match reports::variant(&answer, windows) {
        Some(Variant::B) => {}
        Some(v) => {
            return Err(refuse(format!(
                "its controller answered with {}-byte settings (variant {v:?}), which Candela doesn't \
                 write to (whether they are saved in its flash is unknown); it sends it nothing",
                answer.len()
            )));
        }
        None => {
            let first = answer
                .first()
                .map(|b| format!(" starting {b:02X}"))
                .unwrap_or_default();
            return Err(refuse(format!(
                "the controller answered the settings read with {} bytes{first}, not as the \
                 185-byte board MS-{:04X} is; nothing more is sent to it",
                answer.len(),
                board.model
            )));
        }
    }
    port.gate.variant_b();
    let version = port.read_firmware();
    if let Some(min) = board.min_firmware
        && version.is_none_or(|v| v < min)
    {
        let found = version
            .map(reports::version_text)
            .unwrap_or_else(|| "unknown".into());
        return Err(refuse(format!(
            "{}: Candela drives this board from firmware {} on; its firmware is {found}, so it \
             sends it nothing",
            board.name,
            reports::version_text(min)
        )));
    }
    let retrying = remember(&id, |r| r.failed_once);
    let zones = layout::zones(board);
    let device = MysticLight {
        port,
        board,
        info: DeviceInfo {
            id: meta.id,
            name: meta.name,
            vendor: "MSI".into(),
            kind: DeviceKind::Motherboard,
            driver: DRIVER.into(),
            location: meta.location,
            serial: meta.serial,
            firmware: version.map(reports::version_text),
            product: None,
        },
        infos: zones.iter().map(|z| z.info.clone()).collect(),
        zones,
        windows,
        fresh: Some(answer),
        shown: None,
        broken: false,
        retrying,
    };
    Ok((device, Vec::new()))
}

impl<I: HidIo> MysticLight<I> {
    fn id(&self) -> &str {
        &self.info.id
    }

    /// Sends one report; a failed transfer ends this handle (see [`Self::failed`]).
    fn send(&mut self, out: Out<'_>) -> DeviceResult<()> {
        if self.broken {
            return Err(DeviceError::Disconnected);
        }
        match self.port.send(out) {
            Ok(()) => {
                if self.retrying {
                    self.retrying = false;
                    remember(&self.info.id, |r| r.failed_once = false);
                }
                Ok(())
            }
            Err(Unsent::Refused(why)) => {
                tracing::error!("{}: {why}", self.info.name);
                Err(DeviceError::Protocol(why))
            }
            Err(Unsent::Failed(e)) => Err(self.failed(e)),
        }
    }

    /// A transfer failed: nothing more goes out on this handle, and the service is
    /// told the controller went away, so it opens it again (section 8). The second
    /// time in a row, the board is given up for the rest of the run.
    fn failed(&mut self, e: DeviceError) -> DeviceError {
        self.broken = true;
        let name = self.info.name.clone();
        let again = remember(&self.info.id, |r| {
            let again = r.failed_once;
            r.failed_once = true;
            if again {
                r.refused = Some(format!(
                    "a transfer failed again after reopening the controller ({e}): Candela stopped \
                     driving the board until it restarts. Restarting the PC brings the board's own \
                     lighting back"
                ));
            }
            again
        });
        if again {
            tracing::error!(
                "{name}: a transfer failed again after reopening ({e}); no longer driven"
            );
        } else {
            tracing::warn!("{name}: a transfer failed ({e}); opening the controller again once");
        }
        DeviceError::Disconnected
    }

    /// The settings read again (7.6): the controller must still answer as a
    /// 185-byte board. A read that fails ends this handle, so the service opens the
    /// controller again, but isn't one of the two failures that give the board up.
    fn read_again(&mut self) -> DeviceResult<Vec<u8>> {
        if self.broken {
            return Err(DeviceError::Disconnected);
        }
        let answer = self.port.read_settings().map_err(|e| {
            self.broken = true;
            tracing::warn!(
                "{}: the settings read failed ({e}); opening the controller again",
                self.info.name
            );
            DeviceError::Disconnected
        })?;
        if reports::variant(&answer, self.windows) != Some(Variant::B) {
            self.broken = true;
            let why = format!(
                "the controller answered the settings read with {} bytes this time; nothing more is \
                 sent to it until Candela restarts",
                answer.len()
            );
            tracing::error!("{}: {why}", self.info.name);
            remember(&self.info.id, |r| r.refused = Some(why));
            return Err(DeviceError::Disconnected);
        }
        Ok(answer)
    }

    fn held(&self) -> Option<Held> {
        remember(self.id(), |r| r.held.clone())
    }

    fn switch(&mut self, mode: Mode) -> DeviceResult<()> {
        self.send(Out::Feature(&reports::switch_report(mode, self.board)))?;
        self.shown = None;
        Ok(())
    }

    fn send_frames(&mut self, mode: Mode, colors: &[Rgb]) -> DeviceResult<()> {
        for (target, slots) in layout::frames(self.board, &self.zones, mode, colors) {
            self.send(Out::Feature(&reports::frame(target, &slots)))?;
        }
        Ok(())
    }

    /// Black frames for the addressable headers, then the board's own lighting
    /// with store byte 00 (7.5, 13 G9). With its own lighting unknown, nothing goes
    /// out and the last colours stay (open question 4).
    fn hand_back(&mut self) -> DeviceResult<()> {
        let Some(Held::Own(own)) = self.held() else {
            self.shown = None;
            return Ok(());
        };
        self.port.gate.own(Some(own));
        if self.board.drive == Drive::PerLed
            && let Some(mode) = self.port.gate.mode()
        {
            for target in layout::black_frames(self.board, mode) {
                self.send(Out::Feature(&reports::frame(target, &[Rgb::BLACK; SLOTS])))?;
            }
        }
        self.send(Out::Feature(&own))?;
        remember(&self.info.id, |r| r.held = None);
        self.shown = None;
        Ok(())
    }

    /// How many reports a frame takes now.
    fn reports_per_frame(&self) -> usize {
        match layout::mode(&self.zones) {
            Mode::Sync => 1,
            Mode::Separate => 1 + Argb::ALL.iter().filter(|h| h.on(self.board)).count(),
        }
    }
}

impl<I: HidIo> Device for MysticLight<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.infos
    }

    fn capabilities(&self) -> Capabilities {
        let mut caps = match self.board.drive {
            Drive::Zones => Capabilities::live(ZONE_FPS).with_note(
                "This board takes one colour per zone: each strip and header shows one colour, \
                 and its third ARGB header stays dark. A change goes out only when a colour \
                 changes, and is never saved on the board.",
            ),
            _ => {
                let gap = Timing::REAL.gap.as_secs_f32();
                let fps = (1.0 / (gap * self.reports_per_frame() as f32)).min(30.0);
                let caps = Capabilities::live(fps);
                if Argb::ALL.iter().any(|h| h.on(self.board)) {
                    caps.with_note(
                        "ARGB header LED counts can't be read from the controller: set each \
                         header's size to the number of LEDs connected (at most 200 on JRAINBOW1, \
                         240 on the others). Up to 40 LEDs on JRAINBOW1 and JRAINBOW2 and 120 on \
                         the third header all LEDs share one report; above that each header gets \
                         its own, which lowers the frame rate.",
                    )
                    // MSI's manuals; which board has which header isn't in the table.
                    .with_note(
                        "MSI rates a JRAINBOW header for 3 A: 75 LEDs at full brightness, 200 at \
                         20 %. Only JARGB_V2 headers take 240. With more LEDs, use a hub with its \
                         own power or a lower brightness.",
                    )
                } else {
                    caps
                }
            }
        };
        if self.board.drive == Drive::Zones && self.board.mixed_records() {
            caps = caps.with_note(
                "This board's sixth onboard LED gets its colour as the one open driver for it sends \
                 it; nobody has reported whether it lights.",
            );
        }
        if self.held() == Some(Held::Unknown) {
            caps = caps.with_note(
                "The board was already showing colours from Candela or another program when \
                 Candela took it, so its own lighting isn't known: when Candela stops, the last \
                 colours stay until the PC restarts, which brings the board's own lighting back.",
            );
        }
        caps
    }

    /// The LED count only says how many colours go out: nothing is written for it.
    fn lend_ports(&self) -> Result<usize, String> {
        Ok(usize::MAX)
    }

    fn set_zone_size(&mut self, zone: usize, led_count: usize) -> DeviceResult<()> {
        let Some(z) = self.zones.get_mut(zone) else {
            return Err(DeviceError::Unsupported(format!("no zone {zone}")));
        };
        let Place::Argb(header) = z.place else {
            return Err(DeviceError::Unsupported("zone is not resizable".into()));
        };
        if led_count > header.max() {
            return Err(DeviceError::Unsupported(format!(
                "{} takes at most {} LEDs",
                z.info.name,
                header.max()
            )));
        }
        z.info.led_count = led_count;
        self.infos[zone].led_count = led_count;
        // The next frame sends the switch report again if the mode changed.
        self.shown = None;
        Ok(())
    }

    fn start(&mut self) -> DeviceResult<()> {
        let answer = match self.fresh.take() {
            Some(answer) => answer,
            None => self.read_again()?,
        };
        let board = self.board;
        let held = remember(self.id(), |r| {
            r.held
                .get_or_insert_with(|| held_from(board, &answer))
                .clone()
        });
        self.port.gate.own(match held {
            Held::Own(own) => Some(own),
            Held::Unknown => None,
        });
        self.shown = None;
        if board.drive == Drive::PerLed {
            let mode = layout::mode(&self.zones);
            self.switch(mode)?;
            // Until the first frame the LEDs show whatever the controller holds.
            let black = vec![Rgb::BLACK; self.total_leds()];
            self.send_frames(mode, &black)?;
        }
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        let total = self.total_leds();
        if colors.len() != total {
            return Err(DeviceError::Protocol(format!(
                "frame has {} colours, expected {total}",
                colors.len()
            )));
        }
        if self.broken {
            return Err(DeviceError::Disconnected);
        }
        if self.shown.as_deref() == Some(colors) {
            return Ok(());
        }
        match self.board.drive {
            Drive::PerLed => {
                let mode = layout::mode(&self.zones);
                if self.port.gate.mode() != Some(mode) {
                    self.switch(mode)?;
                }
                self.send_frames(mode, colors)?;
            }
            Drive::Zones => {
                let colours = layout::record_colours(&self.zones, colors);
                self.send(Out::Feature(&reports::zone_report(self.board, &colours)))?;
            }
            Drive::NotDriven => return Err(DeviceError::Unsupported("not driven".into())),
        }
        self.shown = Some(colors.to_vec());
        Ok(())
    }

    /// Frames are never stored, so a still frame may go out again; a zone board's
    /// settings report goes out only when a colour changed (7.3).
    fn resend(&self) -> Resend {
        match self.board.drive {
            Drive::PerLed => Resend::DEFAULT,
            _ => Resend::NEVER,
        }
    }

    fn forget_shown(&mut self) {
        self.shown = None;
    }

    /// Before a shutdown or restart the board always gets its own lighting back,
    /// whatever the user chose: the BIOS's LED option may keep whatever shows then
    /// (2.6). So off and dimmed aren't offered; for a sleep, its own lighting is.
    fn detection(&self) -> candela_core::Detection {
        // Nothing to read: the counts in its settings report are the host's, not
        // measured (attached-device-detection.md 4.10). Its ARGB headers (the
        // resizable zones) are set up step by step, by lighting their LEDs with
        // ordinary frames.
        if self.zones().iter().any(|z| z.resizable.is_some()) {
            candela_core::Detection::GUIDED
        } else {
            candela_core::Detection::NONE
        }
    }

    fn sleep_lighting(&self) -> SleepLighting {
        SleepLighting::none(
            "Before the PC shuts down or restarts, the board always gets its own lighting back. \
             Off and dimmed aren't offered: the BIOS may keep whatever the board shows then.",
        )
        .with_effect(OWN_LIGHTING, "Its own lighting")
    }

    fn show_sleep(&mut self, show: &SleepShow<'_>) -> DeviceResult<()> {
        match *show {
            SleepShow::Effect(OWN_LIGHTING) => {
                if self.broken {
                    return Err(DeviceError::Disconnected);
                }
                if self.held() == Some(Held::Unknown) {
                    return Err(DeviceError::Unsupported(
                        "its own lighting isn't known".into(),
                    ));
                }
                self.hand_back()
            }
            _ => Err(DeviceError::Unsupported("only its own lighting".into())),
        }
    }

    fn stop(&mut self) -> DeviceResult<()> {
        // Nothing more goes out on a handle whose transfer failed: the reopened
        // controller hands back.
        if self.broken {
            return Ok(());
        }
        self.hand_back()
    }
}

/// The collection of this driver's older protocol on the USB device of `info`: a
/// board that shows it speaks that protocol, whatever else it shows (part 2 of the
/// description, 7.1 step 2).
fn older_collection<'a>(
    api: &'a HidApi,
    info: &hidapi::DeviceInfo,
) -> Option<&'a hidapi::DeviceInfo> {
    let older = &ENTRIES[0];
    let device = hid_util::physical_key(info);
    api.device_list()
        .find(|i| older.matches(i) && hid_util::physical_key(i) == device)
}

/// Opens one matched controller (section 7.1). Boards Candela doesn't drive are
/// refused before the device is even opened.
pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, entry: &'static SupportedDevice) -> Opened {
    let fail = |e: String| (Err(e), Vec::new());
    let info = if *entry == SERIES_800 {
        match older_collection(api, info) {
            Some(older) => older,
            None => return series800::open(api, info, entry),
        }
    } else {
        info
    };
    let id = hid_util::device_id(DRIVER, info);
    let serial = info
        .serial_number()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let found = Found {
        vid: info.vendor_id(),
        pid: info.product_id(),
        usage_page: info.usage_page(),
        serial,
        id: &id,
    };
    let board = match identify(&found, entry) {
        Ok(b) => b,
        Err(e) => return fail(e),
    };
    let dmi = board_name();
    if let Err(e) = cross_check(board, dmi.as_deref()) {
        return fail(e);
    }
    // The BIOS's name tells boards that share a model number apart.
    let name = dmi
        .as_deref()
        .filter(|d| boards::model_from_dmi(d) == Some(board.model))
        .and_then(|d| d.rsplit_once(" (MS-").map(|(n, _)| n.trim().to_string()))
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| board.name.to_string());
    let io = match hid_util::open_device(api, info) {
        Ok(io) => io,
        Err(e) => return fail(e),
    };
    let meta = Meta {
        id: id.clone(),
        name: format!("MSI {name}"),
        location: info.path().to_string_lossy().into_owned(),
        serial: serial.map(String::from),
    };
    match connect(io, board, meta, cfg!(windows), Timing::REAL) {
        // Parts on the ARGB headers: the shared channel setup, each header's LED
        // count set by `set_zone_size` with its limits (nothing else is sent).
        // MSI rates an ARGB header for 3 A (the note on its LED counts above).
        Ok((device, notes)) => (Ok(WithParts::wrap(Box::new(device), Ports::resizable().rated(3000))), notes),
        Err(e) => fail(e),
    }
}
