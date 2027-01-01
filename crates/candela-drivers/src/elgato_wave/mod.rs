//! Elgato Wave microphones and interfaces: their own settings (gain, mute,
//! headphone level, the mix in the headphones, ClipGuard, low cut, the MK.2
//! family's voice tune, dynamics and equaliser), the two lights that can be set
//! without saving anything (the Wave XLR's ring colours, the Wave Neo's light
//! levels) and the Wave XLR MK.2's meters. On Linux over USB control transfers on
//! endpoint 0 (`usb.rs`). On Windows Elgato's own driver holds these devices, and
//! the first-generation models (Wave:1, Wave:3, Wave Neo, Wave XLR, XLR Dock) are
//! reached through that driver's library (`library_link.rs`) once Wave Link has
//! installed it; the MK.2 family and the Pro stay Linux only for now.
//!
//! Built from the written descriptions `docs/protocols/elgato-wave.md` and, for
//! Windows, `docs/protocols/elgato-wave-windows.md` alone (their section numbers
//! are cited throughout, the first one's unless "Windows" is said), without
//! reading any other project's code. Every model is experimental, and untested on
//! Windows.
//!
//! What it does, and what it never does:
//! - On Linux it claims vendor interface 3 (nothing on the Neo, whose requests go
//!   to the device), never detaches a driver, never touches the audio interfaces,
//!   never selects an alternate setting and never resets the device. If another
//!   program holds interface 3, the device is listed with its settings unavailable
//!   and a note, and the claim is tried again when its settings are read again.
//! - On Windows it loads Elgato's library only from Elgato's driver folder, by
//!   its full path, and only while a first-generation Wave is on USB; looks up
//!   only the functions of its allow-list ([`library::Export`]); lists the
//!   devices only when the USB devices changed; keeps only the first-generation
//!   Waves (never Wave Link's virtual device); sends each request the gate passed
//!   as one of the library's two audio-control calls with the arguments of
//!   Windows section 6, and nothing else; calls the library from one thread only;
//!   and never installs, copies, registers or changes anything of Elgato's.
//! - Nothing is written when a device opens, and nothing in its first second on
//!   the bus. A setting is written only when the user changes it (the service puts
//!   back the plain ones when the device opens): the block is read fresh, only that
//!   setting's bytes change, the whole block goes back, and it is read once more to
//!   see that the device took it (section 7.3).
//! - The MK.2 family and the Pro store every write, so a change goes out only once
//!   the value has stood still for a second: a dragged slider costs one store.
//! - On the Wave:3 and the Wave:1 the gain's word follows the dial, so the dial's
//!   value is never written back as the gain (`WaveDevice::dial_word`).
//! - Never: phantom power, any save or store command, the firmware, the bytes the
//!   description marks unknown, or anything else outside the allow-list in
//!   [`gate`], which checks every transfer right before it goes out.

// On other systems nothing opens these devices (see `detect`); the code is still
// built there, so it stays checked.
#![cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code))]

mod fields;
mod gate;
#[cfg(any(windows, test))]
mod library;
#[cfg(any(windows, test))]
mod library_link;
#[cfg(windows)]
mod library_win;
mod models;
#[cfg(target_os = "linux")]
mod usb;
mod wire;

#[cfg(test)]
mod library_tests;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceOption, DeviceResult, OutputMode, Resend, Rgb,
    SensorKind, SensorReading, ZoneInfo,
};
use serde_json::Value;

use crate::SupportedDevice;
use fields::{Field, fields};
use gate::Gate;
use models::{Firmware, Form, MK2_NEW, Model};
/// The ids of a device in update mode, for the rules' registry
/// ([`crate::rules::NEVER_OPEN`]).
pub(crate) use models::{UPDATE_MODE, VID};
use wire::{Fault, Link, Setup, Wire, block, len};

pub const DRIVER: &str = "elgato_wave";
const VENDOR: &str = "Elgato";

const fn entry(model: Model) -> SupportedDevice {
    SupportedDevice {
        driver: DRIVER,
        vendor: VENDOR,
        name: model.name(),
        vid: VID,
        pid: Some(model.pid()),
        interface: None,
        usage_page: None,
        usage: None,
        collection: None,
        experimental: true,
    }
}

/// The models of section 2 with confirmed ids. The update-mode ids (0071, 00C8)
/// are not among them and are never opened.
pub const SUPPORTED: &[SupportedDevice] = &[
    entry(Model::Wave1),
    entry(Model::Wave3),
    entry(Model::Neo),
    entry(Model::WaveXlr),
    entry(Model::XlrDock),
    entry(Model::Wave3Mk2),
    entry(Model::XlrMk2),
    entry(Model::DockMk2),
    entry(Model::Pro),
];

/// What a look for Wave devices found.
#[derive(Default)]
pub struct Detected {
    /// The devices opened, with their place on USB (`usb:<vid>:<pid>:<bus>-<ports>`,
    /// as [`usb_path`] gives it) and ids.
    pub devices: Vec<Found>,
    /// Every Wave device on USB, opened or not, by place.
    pub present: Vec<String>,
    /// Problems and things left alone, for the user.
    pub notes: Vec<String>,
}

pub struct Found {
    pub path: String,
    pub ids: (u16, u16),
    pub device: Box<dyn Device>,
}

/// The place of a Wave device Candela opens (`usb:<vid>:<pid>:<bus>-<ports>`), or
/// `None` for any other USB device: on Windows for the models Candela doesn't
/// reach there (the MK.2 family and the Pro), and on systems other than Linux and
/// Windows for all.
pub fn usb_path(info: &nusb::DeviceInfo) -> Option<String> {
    if !cfg!(any(target_os = "linux", windows)) {
        return None;
    }
    let model = models::opened(info.vendor_id(), info.product_id())?;
    if cfg!(windows) && !model.on_windows() {
        return None;
    }
    let ports: Vec<String> = info.port_chain().iter().map(u8::to_string).collect();
    Some(format!(
        "usb:{:04x}:{:04x}:{}-{}",
        info.vendor_id(),
        info.product_id(),
        info.bus_id(),
        ports.join(".")
    ))
}

/// Names of the Wave devices on USB, for the "found but not opened" list (nothing
/// is opened): on Windows those Candela reaches there. Empty on systems other
/// than Linux and Windows.
pub fn present() -> Vec<String> {
    #[cfg(target_os = "linux")]
    {
        usb::present()
    }
    #[cfg(windows)]
    {
        library_win::present()
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        Vec::new()
    }
}

/// Finds the Wave devices on USB and opens those `wanted` takes (by place and
/// ids): on Linux over USB, on Windows through Elgato's driver library. On other
/// systems nothing is looked for.
pub fn detect(wanted: &dyn Fn(&str, (u16, u16)) -> bool) -> Detected {
    #[cfg(target_os = "linux")]
    {
        usb::detect(wanted)
    }
    #[cfg(windows)]
    {
        library_win::detect(wanted)
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = wanted;
        Detected::default()
    }
}

/// Whether Candela reaches a Wave of this product id on Windows (the first
/// generation, through Elgato's driver library).
pub fn on_windows(pid: u16) -> bool {
    models::opened(VID, pid).is_some_and(Model::on_windows)
}

/// USB devices (bus, address) that stopped answering: they are left alone until
/// they come back as a new USB device (section 7.5). Unplugging gives a new address.
static GIVEN_UP: Mutex<Option<HashSet<(String, u8)>>> = Mutex::new(None);

fn given_up(place: &(String, u8)) -> bool {
    GIVEN_UP
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .is_some_and(|s| s.contains(place))
}

fn give_up(place: &(String, u8)) {
    GIVEN_UP
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashSet::new)
        .insert(place.clone());
}

/// The note for a device that stopped answering.
const UNPLUG: &str = "it stopped answering: unplug it and plug it back in (Candela never resets it)";

/// The waits of section 7: production values, and shorter ones for tests.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Timing {
    /// No write before the device has been there this long (section 7.1 step 6).
    pub settle: Duration,
    /// On the MK.2 family and the Pro, a change goes out once its value has stood
    /// still this long: one store per change rather than one per slider step
    /// (the lead's answer; section 14, question 20).
    pub quiet: Duration,
    /// Reads of the settings no closer together than this.
    pub min_refresh: Duration,
    /// Meters no more often than this (at most ten a second, section 7.2).
    pub min_meters: Duration,
}

impl Timing {
    pub const REAL: Timing = Timing {
        settle: Duration::from_secs(1),
        quiet: Duration::from_secs(1),
        min_refresh: Duration::from_millis(250),
        min_meters: Duration::from_millis(100),
    };
}

/// How often the service calls [`Device::keepalive`], which writes changes once
/// they are due; nothing else happens there.
const TICK: Duration = Duration::from_millis(500);

/// Timeouts in a row after which the device is taken for gone (section 7.5).
const MAX_TIMEOUTS: u8 = 3;

pub(crate) struct WaveDevice {
    info: DeviceInfo,
    model: Model,
    wire: Wire,
    timing: Timing,
    opened: Instant,
    /// The USB device (bus, address), to leave it alone after it stopped answering.
    place: Option<(String, u8)>,
    /// bcdDevice, the Neo's firmware and the Wave XLR's fallback.
    bcd: u16,
    firmware: Option<Firmware>,
    /// The firmware was looked for (it may still be unknown).
    identified: bool,
    /// The last read of each settings block, by block number (the Neo's is 0).
    blocks: BTreeMap<u16, Vec<u8>>,
    /// The Wave:3's feature unit 6 answer: its gain.
    feature: Option<Vec<u8>>,
    /// Blocks that stalled or came back with an unexpected length, and why: their
    /// settings are unavailable until the device comes back, and never written.
    broken: BTreeMap<u16, String>,
    claimed: bool,
    /// Another program holds interface 3.
    busy: bool,
    gone: bool,
    timeouts: u8,
    /// The first value read of each setting: the default of settings without a
    /// power-on value, so that a reset puts back what the device had.
    first: HashMap<String, Value>,
    /// Changes not written yet: the value, and when it was last changed.
    pending: BTreeMap<String, (Value, Instant)>,
    last_read: Option<Instant>,
    /// Changes come from the user now: until the service first starts the device,
    /// they are saved values it puts back by itself.
    running: bool,
    meters: Option<(Instant, Vec<SensorReading>)>,
}

impl WaveDevice {
    /// Opens a device as section 7.1 says: claims interface 3, finds the Dock
    /// MK.2's bank, reads the firmware and the settings. Writes nothing.
    pub(crate) fn open(
        model: Model,
        info: DeviceInfo,
        link: Box<dyn Link>,
        bcd: u16,
        place: Option<(String, u8)>,
        timing: Timing,
    ) -> Self {
        let opened = Instant::now();
        let gate = Gate::new(model, opened + timing.settle);
        let mut dev = Self {
            info,
            model,
            wire: Wire::new(gate, link),
            timing,
            opened,
            place,
            bcd,
            firmware: None,
            identified: false,
            blocks: BTreeMap::new(),
            feature: None,
            broken: BTreeMap::new(),
            claimed: false,
            busy: false,
            gone: false,
            timeouts: 0,
            first: HashMap::new(),
            pending: BTreeMap::new(),
            last_read: None,
            running: false,
            meters: None,
        };
        if model == Model::Neo {
            dev.firmware_text(Some(neo_version(bcd)));
        }
        if dev.claim()
            && let Err(e) = dev.read_all()
        {
            tracing::debug!("{}: {e}", dev.info.name);
        }
        dev
    }

    fn firmware_text(&mut self, text: Option<String>) {
        self.info.firmware = text;
    }

    /// Takes interface 3 if it isn't ours; false while another program has it.
    /// The Neo claims nothing: its requests go to the device.
    fn claim(&mut self) -> bool {
        if self.claimed || self.gone {
            return self.claimed;
        }
        if !self.model.claims_interface() {
            self.claimed = true;
            return true;
        }
        match self.wire.claim() {
            Ok(()) => {
                self.claimed = true;
                self.busy = false;
                true
            }
            Err(Fault::Busy) => {
                if !self.busy {
                    tracing::info!("{}: another program is using its settings", self.info.name);
                }
                self.busy = true;
                false
            }
            Err(f) => {
                let e = self.fault(None, f);
                tracing::warn!("{}: interface 3: {e}", self.info.name);
                false
            }
        }
    }

    fn release(&mut self) {
        if self.claimed && self.model.claims_interface() {
            self.wire.release();
        }
        self.claimed = false;
    }

    /// Turns a failed transfer into an error, and keeps track of what it means:
    /// a block that stalls is unavailable until the device comes back, three
    /// timeouts in a row or a transfer that never came back mean the device is
    /// gone (section 7.5).
    /// A settings block that can't be read: said in the notes, its number in the log
    /// (once).
    fn mark_broken(&mut self, blk: u16, why: String) {
        if self.broken.get(&blk) != Some(&why) {
            tracing::info!("Elgato Wave: settings block {blk:04X}: {why}");
        }
        self.broken.insert(blk, why);
    }

    fn fault(&mut self, blk: Option<u16>, fault: Fault) -> DeviceError {
        match fault {
            Fault::Timeout => {
                self.timeouts += 1;
                if self.timeouts >= MAX_TIMEOUTS {
                    self.lost(true);
                    return DeviceError::Disconnected;
                }
                DeviceError::Timeout
            }
            Fault::Hung => {
                self.lost(true);
                DeviceError::Disconnected
            }
            Fault::Gone => {
                self.lost(false);
                DeviceError::Disconnected
            }
            Fault::Stall => {
                if let Some(b) = blk {
                    self.mark_broken(b, "the device refused to read it".into());
                }
                DeviceError::Protocol(Fault::Stall.to_string())
            }
            Fault::Busy => {
                self.busy = true;
                self.claimed = false;
                DeviceError::Io(Fault::Busy.to_string())
            }
            Fault::Refused(why) => {
                tracing::error!("{}: the allow-list stopped a request: {why}", self.info.name);
                DeviceError::Protocol(format!("Candela refused to send it ({why})"))
            }
            f @ (Fault::Denied | Fault::Other(_)) => DeviceError::Io(f.to_string()),
        }
    }

    /// The device is gone; one that stopped answering (`hung`) is left alone until
    /// it comes back as a new USB device.
    fn lost(&mut self, hung: bool) {
        self.gone = true;
        self.claimed = false;
        if hung {
            tracing::warn!("{}: {UNPLUG}", self.info.name);
            if let Some(place) = &self.place {
                give_up(place);
            }
        }
    }

    /// The blocks that hold the model's settings, in the order they are read.
    fn settings_blocks(&self) -> &'static [u16] {
        match self.model.form() {
            Form::ClassInterface | Form::ClassDevice => &[block::ZERO],
            Form::Vendor if self.model == Model::Pro => &[block::SETTINGS, block::LEVELS],
            Form::Vendor => &[block::SETTINGS, block::LEVELS, block::MIX],
        }
    }

    /// The length a settings block has.
    fn block_len(&self, blk: u16) -> u16 {
        match (self.model, blk) {
            (Model::WaveXlr, _) => len::WAVE_XLR,
            (Model::XlrDock, _) => len::DOCK_ASK,
            (Model::Wave3 | Model::Wave1, _) => len::WAVE3,
            (Model::Neo, _) => len::NEO,
            (Model::Pro, block::SETTINGS) => len::PRO_SETTINGS,
            (Model::Pro, _) => len::PRO_LEVELS,
            (_, block::SETTINGS) => len::MK2_SETTINGS,
            (_, block::LEVELS) => len::MK2_HEADPHONES,
            _ => len::MK2_MIX,
        }
    }

    /// Whether an answer of `n` bytes is the whole block (the XLR Dock's is 64 or
    /// 34 bytes long, section 4.3).
    fn whole(&self, blk: u16, n: usize) -> bool {
        match self.model {
            Model::XlrDock => n == usize::from(len::DOCK_ASK) || n == usize::from(len::DOCK_SHORT),
            _ => n == usize::from(self.block_len(blk)),
        }
    }

    fn read_setup(&self, blk: u16) -> Option<Setup> {
        let n = self.block_len(blk);
        Some(match self.model.form() {
            Form::ClassInterface => wire::class_read(blk, n),
            Form::ClassDevice => wire::neo_read(),
            Form::Vendor => wire::vendor_read(self.wire.gate.bank()?, blk, n),
        })
    }

    fn write_setup(&self, blk: u16, n: usize) -> Option<Setup> {
        let n = u16::try_from(n).ok()?;
        Some(match self.model.form() {
            Form::ClassInterface => wire::class_write(n),
            Form::ClassDevice => wire::neo_write(),
            Form::Vendor => wire::vendor_write(self.wire.gate.bank()?, blk, n),
        })
    }

    /// Reads one settings block afresh.
    fn read_block(&mut self, blk: u16) -> DeviceResult<Vec<u8>> {
        let setup = self
            .read_setup(blk)
            .ok_or_else(|| DeviceError::Unsupported("its settings were not found".into()))?;
        let reply = self.wire.read(&setup).map_err(|f| self.fault(Some(blk), f))?;
        self.timeouts = 0;
        if !self.whole(blk, reply.len()) {
            let why = format!("it came back with {} bytes instead of {}", reply.len(), setup.length);
            self.mark_broken(blk, why.clone());
            return Err(DeviceError::Protocol(why));
        }
        self.blocks.insert(blk, reply.clone());
        Ok(reply)
    }

    /// The Wave:3's gain, from feature unit 6.
    fn read_feature(&mut self) -> DeviceResult<Vec<u8>> {
        let reply = self.wire.read(&wire::wave3_gain_read()).map_err(|f| self.fault(None, f))?;
        self.timeouts = 0;
        if reply.len() != usize::from(len::FEATURE) {
            self.feature = None;
            return Err(DeviceError::Protocol(format!("its gain came back with {} bytes", reply.len())));
        }
        self.feature = Some(reply.clone());
        Ok(reply)
    }

    /// The Dock MK.2's bank: the first where blocks 0004, 0005 and 0001 all come
    /// back whole (section 7.1 step 3). The probe writes nothing.
    fn probe_bank(&mut self) -> DeviceResult<()> {
        for &bank in self.model.banks() {
            let mut whole = true;
            for &blk in self.settings_blocks() {
                let setup = wire::vendor_read(bank, blk, self.block_len(blk));
                match self.wire.read(&setup) {
                    Ok(reply) if self.whole(blk, reply.len()) => self.timeouts = 0,
                    Ok(_) | Err(Fault::Stall) => {
                        whole = false;
                        break;
                    }
                    Err(f) => return Err(self.fault(None, f)),
                }
            }
            if whole {
                self.wire.gate.set_bank(bank);
                return Ok(());
            }
        }
        for &blk in self.settings_blocks() {
            self.mark_broken(blk, "its settings answered at neither bank".into());
        }
        Err(DeviceError::Protocol("its settings answered at neither bank".into()))
    }

    /// The firmware version (section 10). Looked for once; a model whose
    /// firmware can't be told keeps none.
    fn identify(&mut self) -> DeviceResult<()> {
        let read = |dev: &mut Self, setup: Setup| dev.wire.read(&setup).map_err(|f| dev.fault(None, f));
        let fw = match self.model {
            Model::Wave3Mk2 | Model::XlrMk2 | Model::DockMk2 | Model::Pro => {
                let Some(bank) = self.wire.gate.bank() else { return Ok(()) };
                let reply = read(self, wire::vendor_read(bank, block::ZERO, len::IDENTITY))?;
                (reply.len() == usize::from(len::IDENTITY)).then(|| Firmware(reply[5], reply[6], reply[7]))
            }
            Model::WaveXlr => {
                let reply = read(self, wire::class_read(block::INFO, len::INFO_XLR));
                if self.gone {
                    return reply.map(|_| ());
                }
                match reply.ok().as_ref().and_then(|r| r.get(6..9)) {
                    Some(v) => Some(Firmware(v[0], v[1], v[2])),
                    // bcdDevice 01 35 is 1.3.5.
                    None => {
                        let b = self.bcd;
                        Some(Firmware((b >> 8) as u8, ((b >> 4) & 0x0F) as u8, (b & 0x0F) as u8))
                    }
                }
            }
            Model::Wave3 => match self.wire.read(&wire::class_read(block::INFO, len::INFO_WAVE3)) {
                Ok(reply) => reply.get(21..24).map(|v| Firmware(v[0], v[1], v[2])),
                // Refused: the information stays unavailable until the device comes
                // back, the firmware unknown, and the settings are read as ever
                // (section 7.5; golden call 12 and question 17 of the Windows
                // description).
                Err(Fault::Stall) => None,
                Err(f) => return Err(self.fault(None, f)),
            },
            // The Wave:1's and the XLR Dock's firmware offsets aren't described
            // (section 14, questions 17 and 18), and the Neo has only its bcdDevice
            // (set at open).
            Model::Wave1 | Model::XlrDock | Model::Neo => None,
        };
        self.identified = true;
        self.timeouts = 0;
        if fw.is_some() {
            self.firmware = fw;
            self.wire.gate.set_firmware(fw);
            self.firmware_text(fw.map(|f| f.to_string()));
        }
        Ok(())
    }

    /// Reads every settings block (and finds the bank and the firmware first if
    /// they aren't known yet). A block that fails stays unavailable; the first
    /// error is returned.
    fn read_all(&mut self) -> DeviceResult<()> {
        if self.model.form() == Form::Vendor && self.wire.gate.bank().is_none() {
            self.probe_bank()?;
        }
        let mut first_error = None;
        if !self.identified
            && let Err(e) = self.identify()
        {
            if self.gone {
                return Err(e);
            }
            first_error = Some(e);
        }
        for &blk in self.settings_blocks() {
            if self.broken.contains_key(&blk) {
                continue;
            }
            if let Err(e) = self.read_block(blk) {
                if self.gone {
                    return Err(e);
                }
                first_error.get_or_insert(e);
            }
        }
        if self.model == Model::Wave3
            && let Err(e) = self.read_feature()
        {
            if self.gone {
                return Err(e);
            }
            first_error.get_or_insert(e);
        }
        self.last_read = Some(Instant::now());
        for f in fields(self.model, self.firmware) {
            if let Some(v) = self.read_value(&f) {
                self.first.entry(f.key.clone()).or_insert(v);
            }
        }
        first_error.map_or(Ok(()), Err)
    }

    /// A setting's value as last read, if it can be told.
    fn read_value(&self, f: &Field) -> Option<Value> {
        if self.broken.contains_key(&f.block) {
            return None;
        }
        if f.from_feature {
            return f.decode(self.feature.as_deref()?);
        }
        f.decode(self.blocks.get(&f.block)?)
    }

    /// Whether a saved value stays unwritten when the service puts it back: it would
    /// make the headphones louder or open the microphone without the user, who may
    /// have turned it down or muted it on the device since.
    fn keeps_own(&self, f: &Field, value: &Value) -> bool {
        match f.key.as_str() {
            "mute" => value.as_bool() != Some(true),
            "headphones" => {
                let now = self.read_value(f).and_then(|v| v.as_f64());
                value.as_f64().zip(now).is_none_or(|(saved, now)| saved >= now)
            }
            _ => false,
        }
    }

    /// Whether a change waits for its value to stand still before it goes out.
    fn waits_for_quiet(&self) -> bool {
        self.model.form() == Form::Vendor
    }

    /// Writes the changes that are due: plain options set while the device was
    /// new, once its first second has passed, and on the MK.2 family and the Pro
    /// every change whose block has stood still for a second. Nothing is written
    /// here that the user did not ask for, and nothing twice.
    fn write_due(&mut self) -> DeviceResult<()> {
        if self.pending.is_empty() {
            return Ok(());
        }
        let now = Instant::now();
        if now < self.opened + self.timing.settle || self.gone {
            return Ok(());
        }
        let all = fields(self.model, self.firmware);
        let mut by_block: BTreeMap<u16, Vec<(Field, Value, Instant)>> = BTreeMap::new();
        for (key, (value, at)) in &self.pending {
            if let Some(f) = all.iter().find(|f| f.key == *key) {
                by_block.entry(f.block).or_default().push((f.clone(), value.clone(), *at));
            }
        }
        let mut first_error = None;
        for (blk, changes) in by_block {
            let newest = changes.iter().map(|c| c.2).max().unwrap_or(now);
            if self.waits_for_quiet() && now < newest + self.timing.quiet {
                continue;
            }
            for (f, _, _) in &changes {
                self.pending.remove(&f.key);
            }
            let changes: Vec<(Field, Value)> = changes.into_iter().map(|(f, v, _)| (f, v)).collect();
            if let Err(e) = self.write_settings(blk, &changes) {
                tracing::warn!("{}: {e}", self.info.name);
                first_error.get_or_insert(e);
            }
        }
        // Keys the firmware no longer offers are dropped.
        self.pending.retain(|k, _| all.iter().any(|f| f.key == *k));
        first_error.map_or(Ok(()), Err)
    }

    /// Changes settings in one block as section 7.3 says: reads it fresh, changes
    /// only their bytes, writes the whole block back with the same length, and
    /// reads it again to see that the device took them. A change it didn't take
    /// is reported, not tried again.
    fn write_settings(&mut self, blk: u16, changes: &[(Field, Value)]) -> DeviceResult<()> {
        if !self.claim() {
            return Err(DeviceError::Io(Fault::Busy.to_string()));
        }
        if let Some(why) = self.broken.get(&blk) {
            return Err(DeviceError::Unsupported(format!("its settings are unavailable: {why}")));
        }
        let fresh = self.read_block(blk)?;
        let mut data = fresh.clone();
        let mut spans = Vec::new();
        for (f, value) in changes {
            f.encode(&mut data, value).map_err(DeviceError::Unsupported)?;
            spans.extend(f.spans());
        }
        if data == fresh {
            return Ok(());
        }
        let kept_gain = self.dial_word(blk, &fresh, &mut data, &mut spans, changes)?;
        let setup = self
            .write_setup(blk, data.len())
            .ok_or_else(|| DeviceError::Unsupported("its settings were not found".into()))?;
        self.wire.write(&setup, &data, &spans).map_err(|f| self.fault(Some(blk), f))?;
        self.timeouts = 0;
        let back = self.read_block(blk)?;
        let mut missed = Vec::new();
        for (f, value) in changes {
            let took = if f.from_feature {
                // The Wave:3 shows whether it took a gain in feature unit 6, which
                // is the gain whatever the dial does; its steps are 64 units
                // (section 14, question 23).
                let got = self.read_feature().ok().and_then(|r| f.decode(&r)).and_then(|v| v.as_f64());
                got.zip(value.as_f64()).is_some_and(|(g, w)| (g - w).abs() <= 0.25)
            } else if f.only_when.is_some() && f.decode(&back).is_none() {
                // The Wave:1's gain word can't be read back while the dial is
                // elsewhere; nothing to compare with.
                true
            } else {
                f.spans().iter().all(|&(at, mask)| back.get(at).map(|b| b & mask) == Some(data[at] & mask))
            };
            if !took {
                missed.push(f.label.clone());
            }
        }
        if let Some(gain) = kept_gain {
            let db = |w: &[u8]| f64::from(u16::from_le_bytes([w[0], w[1]])) / 256.0;
            if !self.read_feature().is_ok_and(|r| (db(&r) - db(&gain)).abs() <= 0.25) {
                missed.push("the gain as it was".into());
            }
        }
        if missed.is_empty() {
            Ok(())
        } else {
            Err(DeviceError::Protocol(format!(
                "the device did not take {} (it may hold its mute for a few seconds after phantom power \
                 changed, or the dial moved meanwhile)",
                missed.join(", ")
            )))
        }
    }

    /// On the Wave:3 and the Wave:1 the word at bytes 0–1 follows the dial: with
    /// the dial on the headphones or the mix it may hold the dial's value, while the
    /// firmware keeps a word written then as the gain (section 4.4). A write for
    /// another setting would send that value back as the gain. So (section 14,
    /// question 27):
    /// - with the dial on the gain, or a gain the user sets, the write is as usual;
    /// - on the Wave:3, a word that matches feature unit 6 is the gain and goes back
    ///   as read; a write that sets the dial to the gain carries feature unit 6's
    ///   gain in its place (the word is the gain then, whichever way it is read);
    ///   anything else waits until the dial controls the gain again;
    /// - on the Wave:1, which has no gain to compare with, nothing is written while
    ///   the dial controls the headphones.
    ///
    /// Returns the gain put in, which the read-back checks.
    fn dial_word(
        &mut self,
        blk: u16,
        fresh: &[u8],
        data: &mut [u8],
        spans: &mut Vec<(usize, u8)>,
        changes: &[(Field, Value)],
    ) -> DeviceResult<Option<[u8; 2]>> {
        if !matches!(self.model, Model::Wave3 | Model::Wave1) || blk != block::ZERO || fresh.len() <= 12 {
            return Ok(None);
        }
        if fresh[12] == 1 || changes.iter().any(|(f, _)| f.key == "gain") {
            return Ok(None);
        }
        if self.model == Model::Wave3 {
            let db = |w: &[u8]| f64::from(u16::from_le_bytes([w[0], w[1]])) / 256.0;
            let feature = self.read_feature()?;
            if (db(&fresh[0..2]) - db(&feature)).abs() <= 0.25 {
                return Ok(None);
            }
            if data[12] == 1 {
                let gain = [feature[0], feature[1]];
                data[0..2].copy_from_slice(&gain);
                spans.extend([(0, 0xFF), (1, 0xFF)]);
                return Ok(Some(gain));
            }
            return Err(DeviceError::Unsupported(
                "with its dial on the headphones or the mix, the Wave:3's block holds the dial's value where \
                 the gain goes, and writing it back could change the gain: set the dial to the gain first"
                    .into(),
            ));
        }
        Err(DeviceError::Unsupported(
            "with its dial on the headphones, the Wave:1's block holds the dial's value where the gain goes, \
             and writing it back could change the gain: Candela changes its settings again once the dial \
             controls the gain (on the device)"
                .into(),
        ))
    }

    /// The meters of the Wave XLR MK.2 on 1.0.15 (section 4.7).
    fn read_meters(&mut self) -> Vec<SensorReading> {
        let bank = match self.wire.gate.bank() {
            Some(b) if self.claimed && !self.gone => b,
            _ => return Vec::new(),
        };
        let hw = self.info.name.clone();
        let base = self.info.id.clone();
        let id = |what: &str| format!("{base}/{what}");
        let mut out = Vec::new();
        match self.wire.read(&wire::vendor_read(bank, block::METERS, len::MK2_METERS)) {
            Ok(m) if m.len() == usize::from(len::MK2_METERS) => {
                self.timeouts = 0;
                // Attenuation below full scale in quarter dB, F0 the floor; the
                // louder (smaller) of the pair.
                let level = 0.0 - f64::from(m[0].min(m[1]).min(0xF0)) / 4.0;
                out.push(
                    SensorReading::new(id("input_level"), &hw, SensorKind::Other, "Input level", level)
                        .with_unit("dBFS"),
                );
                let reductions = [
                    (8, "expander", "Expander gain reduction"),
                    (11, "compressor", "Compressor gain reduction"),
                ];
                for (at, what, label) in reductions {
                    let v = f64::from(m[at]) / 4.0;
                    out.push(SensorReading::new(id(what), &hw, SensorKind::Other, label, v).with_unit("dB"));
                }
            }
            Ok(_) => {}
            Err(f) => {
                let e = self.fault(None, f);
                tracing::debug!("{}: meters: {e}", self.info.name);
                return out;
            }
        }
        match self.wire.read(&wire::vendor_read(bank, block::STATUS, len::MK2_STATUS)) {
            Ok(s) if s.len() == usize::from(len::MK2_STATUS) => {
                self.timeouts = 0;
                let plugs = [
                    (0x01, "microphone", "Microphone plugged in"),
                    (0x02, "headphones", "Headphones plugged in"),
                ];
                for (bit, what, label) in plugs {
                    let v = if s[0] & bit != 0 { 1.0 } else { 0.0 };
                    out.push(SensorReading::new(id(what), &hw, SensorKind::Other, label, v));
                }
            }
            Ok(_) => {}
            Err(f) => {
                let e = self.fault(None, f);
                tracing::debug!("{}: status: {e}", self.info.name);
            }
        }
        out
    }

    fn notes(&self) -> Vec<String> {
        let mut notes = Vec::new();
        if self.gone {
            notes.push(format!("The device is gone; if it is still plugged in, {UNPLUG}."));
        } else if self.busy {
            let who = if cfg!(windows) {
                "Wave Link or another tool for Wave devices"
            } else {
                "another tool for Wave devices"
            };
            notes.push(format!(
                "Another program is using its settings (probably {who}), so they are unavailable; Candela tries \
                 again when they are read again."
            ));
        }
        if !self.broken.is_empty() {
            let whys: Vec<&str> = self.broken.values().map(|why| why.as_str()).collect();
            notes.push(format!("Some settings are unavailable: {}.", whys.join("; ")));
        }
        match self.model {
            Model::WaveXlr | Model::XlrDock => notes.push(
                "It forgets its settings when it loses power: the ones you change here are put back \
                 when Candela finds it again, except a louder headphone level and an unmuted microphone."
                    .into(),
            ),
            Model::Wave3Mk2 | Model::XlrMk2 | Model::DockMk2 | Model::Pro => notes.push(
                "It keeps its settings: a change is written a second after you stop changing it.".into(),
            ),
            _ => {}
        }
        if self.model.mk2() && self.firmware.is_none() && !self.busy && !self.gone {
            notes.push(
                "Its firmware could not be read, so ClipGuard, the equaliser and the dynamics are left out.".into(),
            );
        }
        notes
    }
}

/// The Neo's bcdDevice as its firmware: 0350 is 3.50.
fn neo_version(bcd: u16) -> String {
    format!("{:x}.{:02x}", bcd >> 8, bcd & 0xFF)
}

impl Device for WaveDevice {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &[]
    }

    fn capabilities(&self) -> Capabilities {
        let mut caps = Capabilities { output: OutputMode::EffectsOnly, keepalive_ms: None, notes: Vec::new() }
            .with_keepalive(TICK);
        caps.notes = self.notes();
        caps
    }

    /// Takes interface 3 again after [`Device::stop`] let it go. Writes nothing.
    fn start(&mut self) -> DeviceResult<()> {
        self.running = true;
        if self.gone {
            return Err(DeviceError::Disconnected);
        }
        self.claim();
        Ok(())
    }

    /// No lighting frames go to these devices; the call only writes changes that
    /// are due.
    fn write_frame(&mut self, _colors: &[Rgb]) -> DeviceResult<()> {
        self.write_due()
    }

    /// The service's timer: writes the user's changes once they are due (see
    /// [`WaveDevice::write_due`]); with none waiting it does nothing at all.
    fn keepalive(&mut self) -> DeviceResult<()> {
        if self.gone {
            return Err(DeviceError::Disconnected);
        }
        self.write_due()
    }

    fn resend(&self) -> Resend {
        Resend::NEVER
    }

    fn options(&self) -> Vec<DeviceOption> {
        if self.busy || self.gone {
            return Vec::new();
        }
        fields(self.model, self.firmware)
            .iter()
            .filter(|f| self.blocks.contains_key(&f.block) && !self.broken.contains_key(&f.block))
            .map(|f| {
                let read = self.read_value(f);
                let value = self.pending.get(&f.key).map(|(v, _)| v.clone()).or(read);
                let default = f
                    .default
                    .clone()
                    .or_else(|| self.first.get(&f.key).cloned())
                    .or_else(|| value.clone())
                    .unwrap_or(Value::Null);
                f.option(value, default)
            })
            .collect()
    }

    fn set_option(&mut self, key: &str, value: &Value) -> DeviceResult<()> {
        if self.gone {
            return Err(DeviceError::Disconnected);
        }
        let Some(f) = fields(self.model, self.firmware).into_iter().find(|f| f.key == key) else {
            return Err(DeviceError::Unsupported(format!("no option {key}")));
        };
        if !self.claim() {
            return Err(DeviceError::Io(Fault::Busy.to_string()));
        }
        if let Some(why) = self.broken.get(&f.block) {
            return Err(DeviceError::Unsupported(format!("{} is unavailable: {why}", f.label)));
        }
        if !self.blocks.contains_key(&f.block) {
            return Err(DeviceError::Unsupported(format!("{} has not been read yet", f.label)));
        }
        let value = f.snap(f.option(None, Value::Null).check(value)?);
        if !self.running && self.keeps_own(&f, &value) {
            tracing::debug!("{}: {} stays as the device has it", self.info.name, f.label);
            return Ok(());
        }
        let now = Instant::now();
        let new = now < self.opened + self.timing.settle;
        if self.waits_for_quiet() || new {
            self.pending.insert(f.key.clone(), (value, now));
            return self.write_due();
        }
        self.write_settings(f.block, &[(f, value)])
    }

    /// Reads the settings again: turns of the dial and taps on the device show up
    /// here (section 7.2). The website asks for it while it shows the device.
    fn refresh(&mut self) -> DeviceResult<()> {
        self.running = true;
        if self.gone {
            return Err(DeviceError::Disconnected);
        }
        if !self.claim() {
            return Ok(());
        }
        let recent = self.last_read.is_some_and(|t| t.elapsed() < self.timing.min_refresh);
        if !recent {
            self.read_all()?;
        }
        self.write_due()
    }

    fn sensor_readings(&mut self) -> Vec<SensorReading> {
        // Block 0002's layout was measured on the Wave XLR MK.2 on 1.0.15 only
        // (section 14, question 25).
        if self.model != Model::XlrMk2 || self.firmware.is_none_or(|f| f < MK2_NEW) {
            return Vec::new();
        }
        if let Some((at, last)) = &self.meters
            && at.elapsed() < self.timing.min_meters
        {
            return last.clone();
        }
        let readings = self.read_meters();
        self.meters = Some((Instant::now(), readings.clone()));
        readings
    }

    /// Lets interface 3 go. Nothing is written; a change made in the last second
    /// that hasn't gone out yet is dropped.
    fn stop(&mut self) -> DeviceResult<()> {
        if !self.pending.is_empty() {
            let keys: Vec<&str> = self.pending.keys().map(String::as_str).collect();
            tracing::warn!("{}: not written, as Candela let the device go: {}", self.info.name, keys.join(", "));
            self.pending.clear();
        }
        self.release();
        Ok(())
    }
}

/// A device's id: the serial number when it has one, its USB place otherwise.
#[cfg(any(target_os = "linux", windows, test))]
fn device_id(model: Model, serial: Option<&str>, place: &str) -> String {
    let tail = match serial.map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) => s.to_string(),
        None => format!("usb-{place}"),
    };
    crate::hid_util::sanitize_id(&format!("{DRIVER}:{VID:04x}:{:04x}:{tail}", model.pid()))
}

#[cfg(any(target_os = "linux", windows, test))]
fn device_info(model: Model, serial: Option<&str>, place: &str) -> DeviceInfo {
    DeviceInfo {
        id: device_id(model, serial, place),
        name: model.name().to_string(),
        vendor: VENDOR.to_string(),
        kind: candela_core::DeviceKind::Other,
        driver: DRIVER.to_string(),
        location: format!("usb {place}"),
        serial: serial.map(str::trim).filter(|s| !s.is_empty()).map(str::to_string),
        firmware: None,
        product: None,
    }
}
