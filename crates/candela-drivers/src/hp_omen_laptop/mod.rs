//! The keyboard light of HP OMEN laptops: four zones of one colour each, set through
//! the laptop's BIOS (a WMI method, on Windows) or, on Linux, through the files of an
//! extra kernel module.
//!
//! **Experimental.** Nobody has run it on a real OMEN laptop yet. Built from
//! [`docs/protocols/hp-omen.md`](../../../../docs/protocols/hp-omen.md), part B (section
//! numbers in comments are its), and Candela's own code alone. Part A, the Omen 30L
//! desktop, is [`crate::hp_omen_30l`].
//!
//! The protocol in short (sections 3.2 and 4.2): not a USB device but one BIOS method,
//! the class `hpqbintm` in `root\wmi`, which takes a command, a query type and up to
//! 128 bytes, and answers with a return code and 0, 4, 128, 1024 or 4096 bytes, by
//! which of its five methods is called. The keyboard's colours are three bytes per zone
//! in a 128-byte table, which is read, changed in bytes 25–36 and written back.
//!
//! The quirks:
//!
//! - The same method carries the laptop's fan, power-limit and graphics-mode commands.
//!   One gate ([`gate`]) lets through only the four calls Candela makes: whether the
//!   keyboard has a light, its type, the colour table read, and the table written back
//!   right after the same opening read it, with only its colours changed. The light's
//!   own on/off switch isn't among them: no source switches the light off for black,
//!   so black is written as black (the lead's decision), and Candela never switches
//!   the light on. Each call the gate lets through is a one-shot pass, made once.
//! - Whether the BIOS keeps a written table over a cold start isn't known (question 3).
//!   So it only gets lighting that stands still ([`candela_core::OutputMode::Still`]),
//!   at the pace of a device that may store each change ([`StillWear::MAY_STORE`]),
//!   only when a colour really changed, and never two table writes within a second,
//!   whichever opening wrote the last (the gate refuses a second one; the driver waits
//!   for its second; the time is kept once for the process).
//! - Before the first write (section 2.2, as the description decides for Candela): the
//!   computer's maker is HP, it has the class, the keyboard has a light (query 01, bit
//!   0), it isn't a keyboard with a light for every key (query 2B gives 00, 01 or 02;
//!   03 and types the description doesn't know are left alone) and the table's byte 0
//!   is 03. Types 00 and 01 count as four zones then, as the description decides
//!   (question 4). Anything else: not opened, with the reason in the log.
//! - On Windows only with administrator rights (question 2): without them nothing is
//!   called. Every call sets up COM and WMI afresh, on a thread of its own, one at a
//!   time; one that hasn't come back after 10 s counts as failed, and so does a look
//!   that hasn't (its thread is left alone: a call can't be cancelled).
//! - Nothing goes out at start. At stop, and at a pause, the colours read when it was
//!   first opened go back, once, if Candela changed them (7.2; no source does this, the
//!   description decides it), as one of its stored writes in the service's record;
//!   while that allows none, it keeps Candela's colours. A wake's stop gives nothing
//!   back: the first colour after it is written only if the table holds others (7.2).
//! - Any call that fails, a return code other than 0 among them, or doesn't answer,
//!   ends its use for the whole process (section 3.2): nothing more is sent, not even
//!   a look, until the user asks for it again ([`look_again`]: looking for devices,
//!   its Reconnect, turning it or its module off and on). It keeps Candela's last
//!   colours then.
//! - On Linux only with the four files of hp-omen-linux-module ([`files`]); Linux's own
//!   driver has no keyboard colours. Each zone written there is one table write of
//!   that module, so one a second, and a change may cost four. Section 2.2's questions
//!   can't be asked there: only kernel code can call the method.
//! - Not a HID device: it has no USB ids, so no device rule can reach it; the service
//!   looks for it in a user's scan ([`detect`]).

mod files;
mod form;
mod gate;
#[cfg(test)]
mod tests;
#[cfg(windows)]
mod wmi;

use candela_core::sleep::{SleepLighting, SleepShow};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, Resend, Rgb, StillWear,
    ZoneInfo, ZoneLayout,
};
use files::ZoneFiles;
use gate::{Ask, Bios, COLOURS, Clock, DEADLINE, DIDNT_ANSWER, ENDED_WITHOUT, EVERY, FOUR_ZONES, Gated, Process, TABLE};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, mpsc};
use std::time::Duration;

pub const DRIVER: &str = "hp_omen_laptop";

/// The keyboard's lights from left to right, as Candela shows them, each with its
/// zone z of section 9 (colour at table offset 25 + 3z).
const LIGHTS: [(&str, usize); 4] = [("Left", 2), ("WASD", 3), ("Middle", 1), ("Right", 0)];

const NOTE: &str = "Untested. Still colours only: whether the BIOS saves them isn't known. On Windows \
     it needs administrator rights. When Candela stops, the keyboard gets back the colours it had; after a \
     crash or a failed call it keeps Candela's last colours, perhaps even over a restart. OMEN Gaming Hub \
     must not set the lighting at the same time.";

const NOTE_SLEEP: &str = "The BIOS may save every colour it is sent, so the keyboard keeps its colours \
     while the PC sleeps.";

/// The four zones' colours in a table (z order).
fn colours_of(table: &[u8; TABLE]) -> [Rgb; 4] {
    std::array::from_fn(|z| {
        let at = COLOURS.start + 3 * z;
        Rgb::new(table[at], table[at + 1], table[at + 2])
    })
}

/// `table` with the four zones' colours (z order), every other byte as it was.
fn with_colours(table: &[u8; TABLE], colours: [Rgb; 4]) -> Box<[u8; TABLE]> {
    let mut out = Box::new(*table);
    for (z, c) in colours.iter().enumerate() {
        let at = COLOURS.start + 3 * z;
        out[at..at + 3].copy_from_slice(&[c.r, c.g, c.b]);
    }
    out
}

/// How the colours reach the keyboard: the BIOS's colour table, or the Linux module's
/// files.
trait Lights: Send {
    /// Shows `want` (z order), writing only what differs: whether anything was written.
    fn show(&mut self, want: [Rgb; 4]) -> Result<bool, String>;
    /// The table writes one change may take.
    fn writes(&self) -> u32;
}

/// The BIOS's colour table, behind the gate.
struct Table<B, C> {
    bios: Gated<B, C>,
}

impl<B: Bios, C: Clock> Table<B, C> {
    /// The colour table, when it is a four-zone one.
    fn table(&mut self) -> Result<Box<[u8; TABLE]>, String> {
        let data = self.bios.ask(Ask::ReadTable)?;
        let table: Box<[u8; TABLE]> = data
            .into_boxed_slice()
            .try_into()
            .map_err(|_| "the colour table has the wrong size".to_string())?;
        if table[0] != FOUR_ZONES {
            return Err(format!("its colour table's byte 0 reads {:02X}, not the four zones' {FOUR_ZONES:02X}", table[0]));
        }
        Ok(table)
    }

    /// Section 2.2 as the description decides it for Candela, asked in the order of
    /// 7.2: the colours of a keyboard that may be lit, or why it may not.
    fn identify(&mut self) -> Result<[Rgb; 4], String> {
        let support = self.bios.ask(Ask::Support).map_err(|e| format!("asked whether the keyboard has a light: {e}"))?;
        if support[0] & 0x01 == 0 {
            return Err(format!("the BIOS says the keyboard has no colour light (byte 0 = {:02X})", support[0]));
        }
        let kind = self.bios.ask(Ask::KeyboardType).map_err(|e| format!("asked for the keyboard's type: {e}"))?;
        match kind[0] {
            0x00..=0x02 => {}
            0x03 => return Err("its keyboard has a light for every key, which no source describes".into()),
            other => return Err(format!("its keyboard's type is {other:02X}, which the description doesn't know")),
        }
        let table = self.table().map_err(|e| format!("asked for the colour table: {e}"))?;
        Ok(colours_of(&table))
    }
}

impl<B: Bios, C: Clock> Lights for Table<B, C> {
    /// Read, change the colours, write back (7.2), a second after the last write: the
    /// write goes right after the read, as the gate wants it.
    fn show(&mut self, want: [Rgb; 4]) -> Result<bool, String> {
        self.bios.wait_to_write();
        let table = self.table()?;
        if colours_of(&table) == want {
            return Ok(false);
        }
        self.bios.ask(Ask::WriteTable(with_colours(&table, want)))?;
        Ok(true)
    }

    fn writes(&self) -> u32 {
        1
    }
}

impl<C: Clock> Lights for ZoneFiles<C> {
    fn show(&mut self, want: [Rgb; 4]) -> Result<bool, String> {
        ZoneFiles::show(self, want)
    }

    /// One table write for each zone written.
    fn writes(&self) -> u32 {
        4
    }
}

struct Keyboard<L> {
    lights: L,
    info: DeviceInfo,
    zones: Vec<ZoneInfo>,
    /// The colours when it was opened (z order): given back at stop, also after a wake.
    found: [Rgb; 4],
    /// What it shows, as far as Candela knows (z order).
    shown: Option<[Rgb; 4]>,
    /// Candela wrote colours since it was opened or last gave them back.
    changed: bool,
    /// Why nothing more is sent to it: a call failed.
    ended: Option<String>,
    /// What the openings in this process share: the mark that ends the use for all.
    process: Arc<Process>,
}

impl<L: Lights> Keyboard<L> {
    fn new(lights: L, location: String, found: [Rgb; 4], process: Arc<Process>) -> Self {
        let mut keys = ZoneInfo::new("Keyboard", LIGHTS.len(), ZoneLayout::Linear);
        keys.led_names = LIGHTS.iter().map(|(name, _)| name.to_string()).collect();
        Self {
            lights,
            info: DeviceInfo {
                id: format!("{DRIVER}:keyboard"),
                name: "OMEN laptop keyboard".into(),
                vendor: "HP".into(),
                kind: DeviceKind::Keyboard,
                driver: DRIVER.into(),
                location,
                serial: None,
                firmware: None,
                product: None,
            },
            zones: vec![keys],
            found,
            shown: None,
            changed: false,
            ended: None,
            process,
        }
    }

    /// A call failed: nothing more goes to it, nor from any other opening in this process
    /// (section 3.2: never a write again in a loop). The service's worker logs it.
    fn end(&mut self, why: String) -> DeviceError {
        self.process.end(&why);
        self.ended = Some(why);
        self.still_ended()
    }

    /// Why nothing goes to it: its own failed call, or one of another opening.
    fn why_ended(&self) -> Option<String> {
        self.ended.clone().or_else(|| self.process.ended())
    }

    fn still_ended(&self) -> DeviceError {
        let why = self.why_ended().unwrap_or_default();
        DeviceError::NotAnswering(format!("{why}. {UNTIL_ASKED}"))
    }
}

/// What the user can do after a failed call, and what the keyboard shows meanwhile.
const UNTIL_ASKED: &str = "Candela sends the keyboard nothing more until you look for devices again, reconnect it, \
     or turn it or its module off and on; until then it keeps Candela's last colours.";

impl<L: Lights> Device for Keyboard<L> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::still(EVERY).with_note(NOTE)
    }

    /// Nothing goes out before there is a colour; the light's on/off state stays as it
    /// is (7.2).
    fn start(&mut self) -> DeviceResult<()> {
        if self.why_ended().is_some() {
            return Err(self.still_ended());
        }
        self.shown = None;
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        if colors.len() != LIGHTS.len() {
            return Err(DeviceError::Protocol(format!("expected {} colours, got {}", LIGHTS.len(), colors.len())));
        }
        if self.why_ended().is_some() {
            return Err(self.still_ended());
        }
        let mut want = [Rgb::BLACK; 4];
        for (&(_, z), &c) in LIGHTS.iter().zip(colors) {
            want[z] = c;
        }
        if self.shown == Some(want) {
            return Ok(());
        }
        self.shown = None;
        match self.lights.show(want) {
            Ok(wrote) => {
                self.changed |= wrote;
                self.shown = Some(want);
                Ok(())
            }
            Err(e) => Err(self.end(e)),
        }
    }

    /// Never the same colours again: each table written may be stored.
    fn resend(&self) -> Resend {
        Resend::NEVER
    }

    fn forget_shown(&mut self) {
        self.shown = None;
    }

    /// It may store each change (section 8, question 3): one table write on Windows, up
    /// to one per zone on Linux.
    fn still_wear(&self) -> StillWear {
        StillWear::MAY_STORE.costing(self.lights.writes())
    }

    /// Nothing for the sleep: every colour may be stored.
    fn sleep_lighting(&self) -> SleepLighting {
        SleepLighting::none(NOTE_SLEEP)
    }

    fn show_sleep(&mut self, _: &SleepShow<'_>) -> DeviceResult<()> {
        Err(DeviceError::Unsupported("it may save every colour, so nothing is sent for the sleep".into()))
    }

    /// The colours it had when it was first opened go back, once, if Candela changed
    /// them (7.2), read again first and written only if they differ. A stop that can't
    /// write is logged and not tried again. (The service asks [`Device::stop_stores`]
    /// first, and counts this write.)
    fn stop(&mut self) -> DeviceResult<()> {
        self.shown = None;
        if self.why_ended().is_some() || !std::mem::take(&mut self.changed) {
            return Ok(());
        }
        match self.lights.show(self.found) {
            Ok(_) => Ok(()),
            Err(e) => Err(self.end(format!("giving back its colours: {e}"))),
        }
    }

    /// Whether the stop would give the colours back now: Candela changed them, and as
    /// far as it knows the keyboard shows others than it had.
    fn stop_stores(&self) -> bool {
        self.why_ended().is_none() && self.changed && self.shown != Some(self.found)
    }

    /// At a wake, and while the service's record allows no stored write: nothing goes
    /// out, and the colours found at the first opening are still the ones a later stop
    /// gives back. After a wake the first colour reads the table and is written only if
    /// it holds others (7.2).
    fn stop_keeping(&mut self) -> DeviceResult<()> {
        self.shown = None;
        Ok(())
    }
}

/// What a look for the keyboard found.
#[derive(Default)]
pub struct Detected {
    pub device: Option<Box<dyn Device>>,
    /// Why it wasn't opened, on a computer that has it (the service logs them).
    pub notes: Vec<String>,
    /// Why Candela calls nothing until the user asks for the keyboard again (a call
    /// failed or didn't answer): the look answered at once, without asking anything.
    pub ended: Option<String>,
}

impl Detected {
    fn refused(why: String) -> Self {
        Self { notes: vec![format!("HP OMEN laptop keyboard: not opened: {why}")], ..Self::default() }
    }

    /// The keyboard's use ended for `why`: nothing asked.
    fn ended(why: String) -> Self {
        let note = format!(
            "HP OMEN laptop keyboard: not opened: Candela stopped using it ({why}). It calls nothing until you look \
             for devices again, reconnect the keyboard, or turn it or its module off and on."
        );
        Self { notes: vec![note], ended: Some(why), ..Self::default() }
    }
}

/// The user asked for the keyboard again (the website's "look for devices" button,
/// the keyboard's Reconnect, the keyboard or its module turned on again): after a call
/// that failed or didn't answer, its driver may call the BIOS again.
pub fn look_again() {
    gate::process().look_again();
}

/// Runs `look` on a thread of its own and waits for it no longer than `deadline`: a
/// look that hasn't answered by then counts as failed, ends the keyboard's use
/// (`process`), and its thread is left alone (a call can't be cancelled). Whenever the
/// use has ended after the look (a call of the look failed or didn't answer), the look
/// answers so ([`Detected::ended`]): the service keeps the keyboard listed, with its
/// Reconnect and its switch to ask with.
fn within(process: &Arc<Process>, deadline: Duration, look: impl FnOnce() -> Detected + Send + 'static) -> Detected {
    let (tx, rx) = mpsc::channel();
    let started = std::thread::Builder::new().name("hp-omen-look".into()).spawn(move || {
        let _ = tx.send(look());
    });
    if let Err(e) = started {
        return Detected::refused(format!("its look couldn't start: {e}"));
    }
    let found = match rx.recv_timeout(deadline) {
        Ok(found) => found,
        Err(RecvTimeoutError::Timeout) => {
            process.end(DIDNT_ANSWER);
            Detected::default()
        }
        Err(RecvTimeoutError::Disconnected) => {
            process.end(ENDED_WITHOUT);
            Detected::default()
        }
    };
    match process.ended() {
        Some(why) => Detected::ended(why),
        None => found,
    }
}

/// HP's names for itself as a computer's maker.
fn is_hp(maker: &str) -> bool {
    let maker = maker.trim();
    maker.eq_ignore_ascii_case("HP") || maker.eq_ignore_ascii_case("Hewlett-Packard")
}

/// The look on Windows, after section 2.2: nothing at all while the keyboard's use is
/// ended or a call is still out (`process`); else the computer's maker (`maker`), the
/// class (`has_class`, a definition read, nothing called, as the one call out),
/// administrator rights (`admin`), then the BIOS's three answers. Nothing is written.
#[cfg_attr(not(windows), allow(dead_code))]
fn look_bios<B, C>(
    process: Arc<Process>,
    maker: Option<&str>,
    has_class: impl FnOnce() -> Result<(), String>,
    admin: bool,
    bios: B,
    clock: C,
    location: &str,
) -> Detected
where
    B: Bios,
    C: Clock + 'static,
{
    if let Some(why) = process.holds_back() {
        return Detected::ended(why);
    }
    if !maker.is_some_and(is_hp) {
        tracing::debug!("HP OMEN laptop keyboard: not looked for, the computer's maker is {maker:?}");
        return Detected::default();
    }
    match process.alone(has_class) {
        Err(why) => return Detected::ended(why),
        Ok(Err(why)) => {
            tracing::info!("HP OMEN laptop keyboard: not looked for: {why}");
            return Detected::default();
        }
        Ok(Ok(())) => {}
    }
    if !admin {
        return Detected::refused("Candela needs administrator rights to call the laptop's BIOS".into());
    }
    let mut table = Table { bios: Gated::new(bios, clock, Arc::clone(&process)) };
    match table.identify() {
        Ok(found) => Detected {
            device: Some(Box::new(Keyboard::new(table, location.into(), found, process))),
            ..Detected::default()
        },
        Err(why) => Detected::refused(why),
    }
}

/// The look on Linux: nothing at all while the keyboard's use is ended (`process`);
/// else the computer's maker, then the module's files in `dir`. Without them nothing
/// is shown. Nothing is written.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn look_files<C: Clock + 'static>(process: Arc<Process>, maker: Option<&str>, dir: &std::path::Path, clock: C) -> Detected {
    if let Some(why) = process.holds_back() {
        return Detected::ended(why);
    }
    if !maker.is_some_and(is_hp) {
        tracing::debug!("HP OMEN laptop keyboard: not looked for, the computer's maker is {maker:?}");
        return Detected::default();
    }
    if !dir.is_dir() {
        tracing::info!("HP OMEN laptop keyboard: no files of hp-omen-linux-module in {}", dir.display());
        return Detected::default();
    }
    let location = dir.display().to_string();
    match ZoneFiles::open(dir, clock, Arc::clone(&process)).and_then(|f| Ok((f.read()?, f))) {
        Ok((found, f)) => Detected { device: Some(Box::new(Keyboard::new(f, location, found, process))), ..Detected::default() },
        Err(why) => Detected::refused(why),
    }
}

/// Looks for the keyboard on Windows: at once nothing while its use is ended or a call
/// is still out; else the computer's maker from the SMBIOS copy in the registry,
/// administrator rights, then, on a thread of its own and for at most 10 s, the class
/// and the BIOS. Sends nothing that writes. A look after which the use has ended
/// answers so, and the keyboard stays listed ([`within`]).
#[cfg(windows)]
pub fn detect() -> Detected {
    let process = gate::process();
    if let Some(why) = process.holds_back() {
        return Detected::ended(why);
    }
    let maker = crate::asus_aura_usb::windows_bios_value("SystemManufacturer");
    // SAFETY: a parameterless shell32 query.
    let admin = unsafe { windows_sys::Win32::UI::Shell::IsUserAnAdmin() } != 0;
    let shared = Arc::clone(&process);
    within(&process, DEADLINE, move || {
        look_bios(shared, maker.as_deref(), wmi::has_class, admin, wmi::Wmi, gate::Wall, "BIOS (WMI class hpqbintm)")
    })
}

/// Looks for the keyboard on Linux: at once nothing while its use is ended; else the
/// computer's maker from DMI, then, on a thread of its own and for at most 10 s, the
/// files of hp-omen-linux-module. Writes nothing. A look after which the use has ended
/// answers so, and the keyboard stays listed ([`within`]).
#[cfg(target_os = "linux")]
pub fn detect() -> Detected {
    let process = gate::process();
    if let Some(why) = process.holds_back() {
        return Detected::ended(why);
    }
    let maker = std::fs::read_to_string("/sys/class/dmi/id/sys_vendor").ok();
    let shared = Arc::clone(&process);
    within(&process, DEADLINE, move || {
        look_files(shared, maker.as_deref(), std::path::Path::new(files::DIR), gate::Wall)
    })
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn detect() -> Detected {
    Detected::default()
}
