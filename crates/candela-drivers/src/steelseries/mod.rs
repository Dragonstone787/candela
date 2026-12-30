//! SteelSeries mice (Rival, Sensei, Aerox, Prime), Apex keyboards, the battery
//! of wireless mice and Arctis headsets, and the Arctis headsets' audio settings,
//! over HID.
//!
//! Written from the clean-room descriptions `docs/protocols/steelseries.md` (the
//! section numbers below are that file's) and, for the headsets' settings,
//! `docs/protocols/steelseries-headsets.md` ([`headset`]), and Candela's own
//! code. Every product is experimental until it has been tried on hardware.
//!
//! # Protocol
//!
//! There is no common frame: each product line has its own short messages
//! (section 4), mostly output reports with report id 0, without checksums or
//! sequence numbers. Every message is padded with zeros to the length the
//! interface's report descriptor declares (section 3). What Candela sends
//! ([`protocol`]):
//!
//! | Line | Products | Messages |
//! |---|---|---|
//! | M1 | Rival 100 family | colour `05 00` RGB, steady `07 00 01`, firmware `10 00` |
//! | M2 | Rival (2014), Rival 300 family | colour `08 LL` RGB, steady `07 LL 01`, firmware `10 00` |
//! | M3 | Rival 310, Sensei 310, Sensei Ten | steady colour `5B 00 LL` (a one-stop gradient), settings `92`, firmware `90 00` |
//! | M4 | Rival 600 | steady colour, feature `05 00 LL` (a one-stop gradient), firmware `10` |
//! | M5 | Rival 3 | colour `05 00 LL` RGB `64`, steady `06 00 04`, firmware `10 00` |
//! | M6 | wired Aerox 3 and 5, Rival 3 Gen 2, Prime Mini | colour `21 MM` RGB at the zone's place |
//! | M7 | Aerox Wireless family, Prime (Mini) Wireless | colour `21 01 LL` RGB, battery `92`, firmware feature `90 00`; bit 6 set through the receiver |
//! | M9 | Prime, Prime+ | colour `62 01` RGB … `FF` |
//! | M10 | Rival 3 Wireless; battery only: Rival 3 Wireless Gen 2, Rival 650 Wireless | colour `13 01` RGB, battery `AA 01`, firmware `90 00` |
//! | K1–K4 | per-key Apex boards | frame feature `3A`/`40`/`61` n × (key, RGB), start feature `4B`, release `3B`/`41`, firmware `90`, `90 01`, serial `FF`, region `F5` |
//! | K5, K6, K8 | Apex 3, Apex 3 TKL, Apex (2013) and 350 | one message with every zone; the Apex 3 TKL's `22 FF` at stop |
//! | H1–H10 | Arctis headsets, dongles and base stations | battery reads; H6 is the Nova 3 Wireless's and Nova 5's (section 4.2 of the headset description) |
//! | S1–S17 | the same headsets, the Nova 3, the wired Nova Pro, the Nova Elite | their audio settings, family by family ([`headset`]) |
//!
//! # Nothing is saved
//!
//! Every report passes [`protocol::allowed`] right before it is written, and the
//! allow-list is the product's own line: the messages above in their shapes and
//! nothing else, so no save (section 11), no command another family uses for
//! something else (0x61, 0x5B, 0x92 and others mean different things on
//! different mice), and nothing to a product this driver doesn't list. A
//! headset's settings family adds its own messages, each with its values in
//! range ([`headset::gate`]). The SRW-S1 wheel, the MSI laptop controllers and
//! the headsets' bootloaders and other ids of the headset description's "never
//! open" tables are never opened, not even through a device rule.
//!
//! # Sequences (section 7)
//!
//! Opening reads what the product answers: a mouse's firmware (only logged), the
//! Rival 310 family's two colours (put back at stop), the battery of wireless
//! mice and headsets, a per-key board's firmware, which decides the generation of
//! the Apex Pro TKL, Apex Pro TKL (2023), Apex 9 TKL, Apex 9 Mini and Apex Pro
//! Mini (K3 from 1.19.7, where the older boards' release `3B` is a setting on the
//! Apex Pro TKL (2023) and must never go out, section 16.2; when it can't
//! be read the board is left dark rather than guessed), the first generation's
//! serial number and the Apex Pro TKL Gen 3's region (for the key layout).
//! Starting sends the steady effect to the mice that have one and the start
//! command to K3 and K4. A frame sends only the mouse LEDs whose colour changed
//! (the Rival 3's four in one message when they share a colour) or one message
//! for a whole keyboard. Stopping sends the per-key boards' release and the Apex
//! 3 TKL's own rainbow wave, and puts back the Rival 310 family's colours; the
//! other products keep Candela's last colours until they are switched off and
//! on, and the capabilities' notes say so.
//!
//! # Guesses and quirks
//!
//! - Through a mouse receiver every message waits for one reply. No reply, also
//!   after one more try 50 ms later, means the mouse sleeps: frames pause and
//!   the battery is asked every 30 seconds; when it answers, the start messages
//!   and the whole frame go out (sections 3 and 7).
//! - The Rival 310 family's colour goes as an output report and, if that fails,
//!   as a feature report from then on (section 4, open question 3).
//! - On Windows the interfaces section 2 names without a collection are opened on
//!   their vendor-defined collection that declares an output report (section 3,
//!   open questions 1 and 32); the mouse and keyboard collections Windows keeps
//!   for itself are never written.
//! - A product with a Dynamic Lighting (LampArray) collection is left alone
//!   (section 12).
//! - Replies are matched by their first bytes where section 5 gives them; Candela's
//!   own guesses (the Aerox battery's echo) are marked in [`protocol`]. That the
//!   Arctis 7+ and GameBuds replies start with B0 was a guess too, until section
//!   14 (question 15) of the headset description settled it.
//! - The key layout comes from the serial number (K1) or the region (Apex Pro
//!   TKL Gen 3); other boards are taken for their model's US board, and the user
//!   can choose another layout.

use crate::SupportedDevice;
use crate::descriptors::Opened;
use crate::hid_util::{self, HidIo, classify};
use crate::own_lighting::OwnLighting;
use candela_core::device::Battery;
use candela_core::sensor::SensorReading;
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceOption, DeviceResult,
    OPTION_GROUP_LAYOUT, OutputMode, Resend, Rgb, SleepLighting, ZoneInfo,
};
use hidapi::HidApi;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

mod headset;
mod layout;
mod models;
mod protocol;
#[cfg(test)]
mod tests;
mod turns;

use models::{Board, Collection, Family, Gen, Kind, Line, Model};
/// The ids this driver never opens and those it leaves out, for the rules' registry
/// ([`crate::rules::NEVER_OPEN`]).
pub(crate) use models::{LEFT_OUT, NEVER_OPEN};
use protocol::{Message, Permits, Power};
pub use turns::{Side, Turn, Turns, base_turns};

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "steelseries";

pub(crate) const VID: u16 = 0x1038;

const SUPPORTED_ALL: [SupportedDevice; models::MODELS.len()] = supported();

/// Devices handled by this driver (section 2), one entry per product id.
pub const SUPPORTED: &[SupportedDevice] = &SUPPORTED_ALL;

const fn supported() -> [SupportedDevice; models::MODELS.len()] {
    let mut out = [models::MODELS[0].supported(DRIVER); models::MODELS.len()];
    let mut i = 1;
    while i < out.len() {
        out[i] = models::MODELS[i].supported(DRIVER);
        i += 1;
    }
    out
}

/// The battery is read this often (section 8, a guess).
const BATTERY_EVERY: Duration = Duration::from_secs(60);
/// A sleeping mouse behind its receiver is asked this often (section 7, a guess).
const PROBE_EVERY: Duration = Duration::from_secs(30);
/// The keepalive interval of the products with a battery: the service calls
/// [`Device::keepalive`] at half of it while no frame goes out, which runs the
/// battery and sleep timers. Nothing is sent unless a timer is due.
const TICK: Duration = Duration::from_secs(20);
/// Frame-rate caps (section 8's suggestions, to be measured).
const FPS_KEYBOARD: f32 = 30.0;
const FPS_CABLED: f32 = 20.0;
const FPS_RECEIVER: f32 = 10.0;
/// Reports read for one reply, skipping those that don't match (section 5).
const READS: usize = 4;
/// The GameHub also sends reports of its own while a headset is connected.
const READS_GAMEHUB: usize = 8;
/// The longest input report read.
const READ_LEN: usize = 1024;
/// The HID usage page of LampArray collections (Windows Dynamic Lighting).
const LAMP_ARRAY_PAGE: u16 = 0x59;

/// The "Key layout" option of the per-key boards.
const OPT_LAYOUT: &str = "key_layout";
const LAYOUT_AUTO: &str = "Automatic";
const LAYOUTS: &[&str] = &[LAYOUT_AUTO, "ANSI", "ISO", "JIS"];

const NOTE_GG: &str = "SteelSeries GG drives this device too: while it runs, the two send their \
    colours in turn and the lighting flickers. Close it to use Candela.";
const NOTE_KEPT: &str = "Candela saves nothing on the device. When Candela stops, its last colours \
    stay until the device is unplugged or switched off and on, which brings its own lighting back.";
const NOTE_RELEASE: &str = "Candela saves nothing on the keyboard. When Candela stops, the keyboard \
    goes back to its own lighting.";
const NOTE_RAINBOW: &str = "Candela saves nothing on the keyboard, which keeps no lighting of its own: \
    when Candela stops, it starts the keyboard's rainbow wave again.";
const NOTE_RESTORE: &str = "Candela saves nothing on the mouse. When Candela stops, it puts back the \
    two colours the mouse showed when Candela found it; a gradient of its own comes back when the mouse \
    is next plugged in.";
const NOTE_SLEEP: &str = "Wireless: while the mouse sleeps or is out of range, updates pause; it is \
    asked every 30 seconds and gets the current colours as soon as it answers.";
const NOTE_AEROX: &str = "As it comes from the factory, the mouse turns its lighting off while it moves \
    and dims it after 30 seconds without use, Candela's colours too.";
const NOTE_BATTERY_ONLY: &str = "Candela reads its battery only. It doesn't drive its lighting or \
    change any of its settings.";
const NOTE_HEADSET: &str = "Candela changes this headset's audio settings (sidetone, microphone \
    level and more, in its Headset menu) and drives no lighting on it. Nothing is saved on the \
    device, so Candela sends your settings again each time the headset comes back. Settings marked \
    as not yet tested on hardware come from SteelSeries' own device descriptions.";
const NOTE_HEADSET_GG: &str = "SteelSeries GG writes the same settings at its start and whenever \
    the headset reconnects, and stores its own: while it runs, the two overwrite each other. Close \
    it, and other headset tools such as HeadsetControl, to use Candela's settings.";
/// The open note of a headset a rule opened ([`Meta::settings`] off).
const NOTE_RULE: &str = "opened by a device rule: Candela offers and changes none of its settings \
    and drives no lighting on it";
/// What `set_option` answers on a headset a rule opened.
const RULE_NO_SETTINGS: &str = "A device rule opened this device: Candela changes none of its settings";

/// Pauses between messages and how long replies may take (section 8).
#[derive(Clone, Copy, Debug)]
struct Timing {
    /// Between two messages to a mouse, a zone keyboard or a headset.
    gap: Duration,
    /// Between two frames to a per-key board.
    frame_gap: Duration,
    /// The longest wait for a reply through a mouse receiver, a headset's dongle
    /// or base station.
    wireless: Duration,
    /// The longest wait for a reply on a cable (keyboard reads: Candela's guess).
    cabled: Duration,
    /// Before a request that got no reply goes out once more.
    retry: Duration,
    /// Between two messages to a headset with settings (section 8 of
    /// `steelseries-headsets.md`).
    headset_gap: Duration,
    /// The longest wait for a headset's reply, the reports skipped included
    /// (section 8 there).
    deadline: Duration,
    /// Whether a headset's open waits for its firmware to start (section 7
    /// there); the tests open at once.
    settle: bool,
}

impl Timing {
    const REAL: Timing = Timing {
        gap: Duration::from_millis(10),
        frame_gap: Duration::from_millis(2),
        wireless: Duration::from_millis(250),
        cabled: Duration::from_millis(100),
        retry: Duration::from_millis(50),
        headset_gap: Duration::from_millis(50),
        deadline: Duration::from_secs(1),
        settle: true,
    };
}

fn pause(d: Duration) {
    if !d.is_zero() {
        std::thread::sleep(d);
    }
}

fn millis(d: Duration) -> i32 {
    d.as_millis().min(i32::MAX as u128) as i32
}

/// Time source for the battery and sleep timers; tests swap in a manual clock.
#[derive(Clone, Default)]
struct Clock(Option<Arc<Mutex<Instant>>>);

impl Clock {
    fn now(&self) -> Instant {
        match &self.0 {
            Some(t) => *t.lock().unwrap_or_else(|e| e.into_inner()),
            None => Instant::now(),
        }
    }
}

/// A HID handle with its report lengths, the pacing and the allow-list.
struct Port<I: HidIo> {
    io: I,
    lengths: protocol::Lengths,
    gap: Duration,
    last_tx: Option<Instant>,
    /// An Arctis Nova Pro base's turns, shared with its screen's driver
    /// ([`turns`]); `None` on every other product.
    turns: Option<Arc<Turns>>,
    /// The turn held from a request to its reply ([`Port::hold`]).
    held: Option<Turn>,
}

impl<I: HidIo> Port<I> {
    /// A port whose gap [`SteelSeries::connect`] sets for its product.
    fn new(io: I, lengths: protocol::Lengths) -> Self {
        Self {
            io,
            lengths,
            gap: Duration::ZERO,
            last_tx: None,
            turns: None,
            held: None,
        }
    }

    /// Takes the base's turn until [`Port::release`], so that nothing of the
    /// screen's goes out between a request and its reply.
    fn hold(&mut self) {
        self.release();
        self.held = self.turns.as_ref().map(|t| t.take(Side::Headset));
    }

    fn release(&mut self) {
        self.held = None;
    }

    /// Waits until the last message is at least the gap ago.
    fn pace(&self) {
        if let Some(last) = self.last_tx {
            let since = last.elapsed();
            if since < self.gap {
                pause(self.gap - since);
            }
        }
    }

    /// The only write. `msg`, padded to its report length, must pass the
    /// allow-list for `permits` right before it goes out.
    fn send(&mut self, msg: &Message, permits: Permits) -> DeviceResult<()> {
        let report = self.lengths.pad(msg);
        protocol::allowed(&report, permits)
            .map_err(|why| DeviceError::Protocol(format!("Candela refused to send it: {why}")))?;
        let _turn = match (&self.turns, &self.held) {
            (Some(turns), None) => Some(turns.take(Side::Headset)),
            _ => None,
        };
        self.pace();
        let sent = match report.kind {
            protocol::Kind::Output => self.io.write(&report.bytes).map(drop),
            protocol::Kind::Feature => self.io.send_feature_report(&report.bytes),
        }
        .map_err(classify);
        self.last_tx = Some(Instant::now());
        sent
    }

    /// Reads input reports until `accept` takes one: at most `reads`, each
    /// waiting up to `wait`; a report that doesn't come ends the wait.
    fn read_until<T>(
        &mut self,
        wait: Duration,
        reads: usize,
        mut accept: impl FnMut(&[u8]) -> Option<T>,
    ) -> DeviceResult<Option<T>> {
        let mut buf = vec![0u8; READ_LEN];
        for _ in 0..reads {
            match self
                .io
                .read_timeout(&mut buf, millis(wait))
                .map_err(classify)
            {
                Ok(n) => {
                    if let Some(t) = accept(&buf[..n.min(buf.len())]) {
                        return Ok(Some(t));
                    }
                }
                Err(DeviceError::Timeout) => break,
                Err(e) => return Err(e),
            }
        }
        Ok(None)
    }
}

/// Where the device was found.
struct Meta {
    pid: u16,
    id: String,
    location: String,
    serial: Option<String>,
    /// Whether a headset's settings are offered and written: not on a device a
    /// rule opened ([`own_ids`]), a variant nobody checked.
    settings: bool,
}

/// The key layout of a per-key board: what was read or assumed, and the user's
/// choice.
#[derive(Clone, Copy, Debug)]
struct Layout {
    found: Family,
    chosen: Option<Family>,
}

impl Layout {
    fn family(self) -> Family {
        self.chosen.unwrap_or(self.found)
    }
}

fn family_label(f: Family) -> &'static str {
    match f {
        Family::Ansi => "ANSI",
        Family::Iso => "ISO",
        Family::Jis => "JIS",
    }
}

/// An opened SteelSeries product.
pub struct SteelSeries<I: HidIo> {
    port: Port<I>,
    model: &'static Model,
    /// What it may be sent, checked before every write.
    permits: Permits,
    /// Its real USB product id (a device rule opens a new id as a known model).
    pid: u16,
    info: DeviceInfo,
    zones: Vec<ZoneInfo>,
    /// Mice: the id each LED's colour message addresses, in frame order.
    leds: Vec<u8>,
    /// Per-key boards: the keys in frame order, and their layout.
    keys: Vec<layout::Key>,
    layout: Option<Layout>,
    /// Mice: what each LED shows as far as Candela knows; `None`: not sent yet.
    shown: Vec<Option<Rgb>>,
    /// The last frame, sent whole when a sleeping mouse wakes.
    last: Option<Vec<Rgb>>,
    /// The Rival 310 family's colours read at open, put back at stop.
    restore: Option<[Rgb; 2]>,
    /// Where they are kept on disk until then ([`crate::own_lighting`]).
    kept: OwnLighting,
    /// The Rival 310 family's colour goes as a feature report: its output report
    /// failed.
    as_feature: bool,
    started: bool,
    /// Through a receiver (M7): the mouse answers.
    awake: bool,
    battery: Option<Battery>,
    next_battery: Option<Instant>,
    next_probe: Option<Instant>,
    /// A headset whose settings Candela changes (`steelseries-headsets.md`).
    headset: Option<headset::Headset>,
    /// Its push collection, where it sends reports of its own (section 3 there).
    listener: Option<I>,
    timing: Timing,
    clock: Clock,
}

impl<I: HidIo> SteelSeries<I> {
    /// Runs the open sequence (section 7) and builds the device. `Err` when the
    /// product can't be driven safely (a per-key board whose generation its
    /// firmware didn't tell). `listener`: a headset's push collection, only ever
    /// read (section 3 of `steelseries-headsets.md`).
    fn connect(
        port: Port<I>,
        listener: Option<I>,
        model: &'static Model,
        meta: Meta,
        timing: Timing,
        clock: Clock,
    ) -> DeviceResult<(Self, Vec<String>)> {
        let kind = match model.line.kind() {
            Kind::Mouse => DeviceKind::Mouse,
            Kind::Keyboard => DeviceKind::Keyboard,
            Kind::Headset => DeviceKind::Headset,
        };
        let info = DeviceInfo {
            id: meta.id,
            name: format!("SteelSeries {}", model.name),
            vendor: "SteelSeries".into(),
            kind,
            driver: DRIVER.into(),
            location: meta.location,
            serial: meta.serial,
            firmware: None,
            product: None,
        };
        let mut port = port;
        // Section 8: 2 ms between frames to the per-key boards, 10 ms between
        // messages to everything else; 50 ms to a headset with settings (section 8
        // of `steelseries-headsets.md`).
        port.gap = if matches!(model.line, Line::PerKey(_)) {
            timing.frame_gap
        } else if model.audio.is_some() {
            timing.headset_gap
        } else {
            timing.gap
        };
        // The open waits until the firmware has started (section 7 there).
        let open_at = clock.now()
            + if timing.settle {
                model.audio.map_or(Duration::ZERO, headset::appear_wait)
            } else {
                Duration::ZERO
            };
        let mut d = Self {
            port,
            model,
            permits: Permits {
                settings: meta.settings,
                ..Permits::of_model(model)
            },
            pid: meta.pid,
            info,
            zones: Vec::new(),
            leds: Vec::new(),
            keys: Vec::new(),
            layout: None,
            shown: Vec::new(),
            last: None,
            restore: None,
            kept: OwnLighting::default(),
            as_feature: false,
            started: false,
            awake: true,
            battery: None,
            next_battery: None,
            next_probe: None,
            headset: model
                .audio
                .map(|audio| headset::Headset::new(audio, open_at, meta.settings)),
            listener,
            timing,
            clock,
        };
        d.open_reads()?;
        d.build_zones();
        let mut notes = Vec::new();
        if model.audio.is_some() && !meta.settings {
            notes.push(format!("{}: {NOTE_RULE}", d.info.name));
        } else if model.audio.is_some() {
            notes.push(if model.line.has_battery() {
                format!(
                    "{}: Candela changes its audio settings and reads its battery; it drives \
                     no lighting on it",
                    d.info.name
                )
            } else {
                format!(
                    "{}: Candela changes its audio settings; it drives no lighting on it",
                    d.info.name
                )
            });
        } else if !model.line.lit() {
            notes.push(format!(
                "{}: Candela reads its battery only and drives no lighting on it",
                d.info.name
            ));
        }
        Ok((d, notes))
    }

    /// What section 7 reads at open.
    fn open_reads(&mut self) -> DeviceResult<()> {
        match self.model.line {
            Line::PerKey(board) => self.open_board(board),
            Line::M3 => {
                self.mouse_firmware()?;
                self.read_m3_colours()
            }
            Line::M7 { .. } => {
                // Through the receiver the battery goes first: its answer says
                // whether the mouse is awake.
                self.refresh_battery()?;
                if self.awake {
                    self.m7_firmware()?;
                }
                Ok(())
            }
            Line::M10 => {
                self.mouse_firmware()?;
                self.refresh_battery()
            }
            Line::M10Battery => self.refresh_battery(),
            // A headset with settings opens once its firmware has started, from
            // the keepalive (section 7 of `steelseries-headsets.md`); the tests
            // open it at once.
            _ if self.headset.is_some() => {
                if self.timing.settle {
                    Ok(())
                } else {
                    self.headset_open()
                }
            }
            line if line.kind() == Kind::Headset => self.refresh_battery(),
            _ => self.mouse_firmware(),
        }
    }

    /// How long a reply may take on this product.
    fn reply_wait(&self) -> Duration {
        let line = self.model.line;
        if line.through_receiver(self.pid) || line.kind() == Kind::Headset {
            self.timing.wireless
        } else {
            self.timing.cabled
        }
    }

    /// Sends `msg` and reads its reply; when none matches, sends it once more
    /// after the retry pause (section 8).
    fn ask<T>(
        &mut self,
        msg: &Message,
        reads: usize,
        mut accept: impl FnMut(&[u8]) -> Option<T>,
    ) -> DeviceResult<Option<T>> {
        let wait = self.reply_wait();
        for attempt in 0..2 {
            if attempt > 0 {
                pause(self.timing.retry);
            }
            self.port.send(msg, self.permits)?;
            if let Some(t) = self.port.read_until(wait, reads, &mut accept)? {
                return Ok(Some(t));
            }
        }
        Ok(None)
    }

    /// A mouse's two-byte firmware reply, logged only: which byte is the major
    /// number is disputed (open question 11).
    fn mouse_firmware(&mut self) -> DeviceResult<()> {
        let Some(msg) = protocol::mouse_firmware(self.model.line) else {
            return Ok(());
        };
        self.port.send(&msg, self.permits)?;
        let wait = self.reply_wait();
        if let Some(b) = self.port.read_until(wait, 1, |r| Some(r.to_vec()))? {
            tracing::debug!(
                "{}: firmware reply {:02X?}",
                self.info.name,
                &b[..b.len().min(2)]
            );
        }
        Ok(())
    }

    /// The Aerox family's firmware, logged only: whether the receiver answers
    /// with its own version or the mouse's is unknown (open question 18).
    fn m7_firmware(&mut self) -> DeviceResult<()> {
        let Some(msg) = protocol::mouse_firmware(self.model.line) else {
            return Ok(());
        };
        self.port.send(&msg, self.permits)?;
        let wait = self.timing.wireless;
        if let Some(v) = self.port.read_until(wait, READS, protocol::m7_firmware)? {
            tracing::debug!("{}: firmware {v}", self.info.name);
        }
        Ok(())
    }

    /// The Rival 310 family's settings read: the two colours to put back at stop.
    fn read_m3_colours(&mut self) -> DeviceResult<()> {
        let wait = self.reply_wait();
        self.port.send(&protocol::settings_read(), self.permits)?;
        // A reply whose first byte isn't the command is read past once (section 5).
        self.restore = self.port.read_until(wait, 2, protocol::m3_colours)?;
        if self.restore.is_none() {
            tracing::info!(
                "{}: its colours didn't come back; at stop Candela's last colours stay",
                self.info.name
            );
        }
        Ok(())
    }

    /// A per-key board's reads (section 7): the firmware, which decides the
    /// generation of five boards, then what tells the key layout.
    fn open_board(&mut self, board: Board) -> DeviceResult<()> {
        let firmware = self.ask(&protocol::keyboard_firmware(), READS, |r| {
            protocol::keyboard_version(r).map(|v| (v, protocol::keyboard_firmware_text(r)))
        })?;
        if let Some(((a, b, c), text)) = &firmware {
            tracing::debug!("{}: firmware \"{text}\"", self.info.name);
            self.info.firmware = Some(format!("{a}.{b}.{c}"));
        }
        if board.k3_from_1_19_7 {
            let Some((version, _)) = firmware else {
                // Section 7 would take the board's own generation; with nothing read,
                // Candela doesn't guess which messages the board understands (open
                // question 30).
                return Err(DeviceError::Unsupported(format!(
                    "{} didn't tell its firmware version, which decides which messages it \
                     understands (1.19.7 and later speak another set); Candela leaves it dark. \
                     Plug it in again to try once more",
                    self.info.name
                )));
            };
            let generation = if version >= protocol::K3_FROM {
                Gen::K3
            } else {
                board.generation
            };
            self.permits.generation = Some(generation);
            tracing::debug!("{}: speaks {generation:?}", self.info.name);
        }
        let number = match self.permits.generation {
            Some(Gen::K1) => {
                let serial = self.ask(&protocol::serial_read(), READS, protocol::serial)?;
                // The lighting controller's version, for the log.
                if let Some((v, text)) = self.ask(&protocol::lighting_firmware(), READS, |r| {
                    protocol::keyboard_version(r).map(|v| (v, protocol::keyboard_firmware_text(r)))
                })? {
                    tracing::debug!("{}: lighting firmware {v:?} (\"{text}\")", self.info.name);
                }
                // Logged only, to tell two identical boards apart (section 10).
                serial.map(|(number, text)| {
                    tracing::debug!("{}: serial number {text}", self.info.name);
                    number
                })
            }
            Some(Gen::K3) if board.region => self
                .ask(&protocol::region_read(), READS, protocol::region)?
                .map(protocol::region_number),
            _ => None,
        };
        let found = match number.map(|n| (n, board.family_of(n))) {
            Some((_, Some(family))) => family,
            Some((n, None)) => {
                tracing::info!(
                    "{}: product number {n} isn't one Candela knows; taking the US layout",
                    self.info.name
                );
                Family::Ansi
            }
            None => board.family_of(board.us_number()).unwrap_or(Family::Ansi),
        };
        self.layout = Some(Layout {
            found,
            chosen: None,
        });
        Ok(())
    }

    /// The zones and the LED order for the current layout.
    fn build_zones(&mut self) {
        let line = self.model.line;
        match line {
            Line::PerKey(board) => {
                let family = self.layout.map_or(Family::Ansi, Layout::family);
                self.keys = layout::keys(board.form, family);
                self.zones = vec![layout::key_zone(&self.keys)];
            }
            Line::K5 | Line::K6 | Line::K8 => self.zones = layout::keyboard_zones(line),
            _ => {
                let (zones, leds) = layout::mouse(line);
                self.zones = zones;
                self.leds = leds;
            }
        }
        self.shown = vec![None; self.total_leds()];
    }

    /// A mouse behind its receiver that doesn't answer (section 7).
    fn sleeping(&self) -> bool {
        !self.awake
    }

    /// Sends one message; through a mouse receiver, reads one report after it
    /// (section 3). `Ok(false)`: no reply, also after one more try: the mouse
    /// sleeps.
    fn post(&mut self, msg: &Message) -> DeviceResult<bool> {
        let receiver = matches!(self.model.line, Line::M7 { receiver: true, .. });
        if receiver {
            // A late report after an earlier message doesn't say it is awake now.
            self.port.read_until(Duration::ZERO, READS, |_| None::<()>)?;
        }
        for attempt in 0..2 {
            if attempt > 0 {
                pause(self.timing.retry);
            }
            self.port.send(msg, self.permits)?;
            if !receiver {
                return Ok(true);
            }
            let wait = self.timing.wireless;
            if self.port.read_until(wait, 1, |_| Some(()))?.is_some() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Sends one colour message to a mouse: the Rival 310 family's as a feature
    /// report once its output report has failed.
    fn deliver(&mut self, msg: &Message) -> DeviceResult<bool> {
        if self.model.line != Line::M3 {
            return self.post(msg);
        }
        if !self.as_feature {
            match self.port.send(msg, self.permits) {
                Ok(()) => return Ok(true),
                Err(e @ (DeviceError::Disconnected | DeviceError::Protocol(_))) => return Err(e),
                Err(e) => {
                    tracing::info!(
                        "{}: the colour as an output report failed ({e}); sending it as a feature report",
                        self.info.name
                    );
                    self.as_feature = true;
                }
            }
        }
        self.port.send(&msg.as_feature(), self.permits)?;
        Ok(true)
    }

    /// The mouse stopped answering: frames pause until it answers the battery
    /// read again.
    fn fall_asleep(&mut self) {
        if self.awake {
            tracing::info!(
                "{}: no answer through the receiver; the mouse sleeps or is out of range",
                self.info.name
            );
        }
        self.awake = false;
        self.battery = None;
        self.next_probe = Some(self.clock.now() + PROBE_EVERY);
    }

    /// The start messages (section 7).
    fn send_start(&mut self) -> DeviceResult<()> {
        for msg in protocol::start(self.permits) {
            if !self.post(&msg)? {
                self.fall_asleep();
                return Ok(());
            }
        }
        Ok(())
    }

    /// A mouse frame: one message per LED whose colour changed; the Rival 3's
    /// four as one when they share a colour (section 7).
    fn mouse_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        let line = self.model.line;
        if line == Line::M5
            && colors.iter().all(|&c| c == colors[0])
            && self.shown.iter().any(|&s| s != Some(colors[0]))
            && let Some(msg) = protocol::mouse_colour(line, 0x00, colors[0])
        {
            self.port.send(&msg, self.permits)?;
            self.shown.fill(Some(colors[0]));
            return Ok(());
        }
        for (i, &c) in colors.iter().enumerate() {
            if self.shown[i] == Some(c) {
                continue;
            }
            let Some(msg) = protocol::mouse_colour(line, self.leds[i], c) else {
                continue;
            };
            if !self.deliver(&msg)? {
                self.fall_asleep();
                return Ok(());
            }
            self.shown[i] = Some(c);
        }
        Ok(())
    }

    /// Sends one frame of colours, `colors` in zone order.
    fn send_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        match self.model.line {
            Line::PerKey(board) => {
                let Some(generation) = self.permits.generation else {
                    return Ok(());
                };
                let entries: Vec<(u8, Rgb)> = self
                    .keys
                    .iter()
                    .zip(colors)
                    .map(|(k, &c)| (k.usage, c))
                    .collect();
                let msg = protocol::frame(generation, board.short_frame, &entries);
                self.port.send(&msg, self.permits)
            }
            Line::K5 => self.port.send(&protocol::k5_colours(colors), self.permits),
            Line::K6 => self.port.send(&protocol::k6_colours(colors), self.permits),
            Line::K8 => self.port.send(&protocol::k8_colours(colors), self.permits),
            _ => self.mouse_frame(colors),
        }
    }

    /// Reads the battery (section 10). `Ok(None)`: nothing answered.
    fn read_power(&mut self) -> DeviceResult<Option<Power>> {
        use protocol::headset;
        let line = self.model.line;
        let status = protocol::status_read(line);
        match line {
            Line::M7 { receiver, .. } => {
                let msg = protocol::m7_battery(receiver);
                let command = msg.command();
                // Byte 0 must repeat the command, else one more report is read
                // (section 5, a guess).
                self.ask(&msg, 2, |r| protocol::m7_power(r, command))
            }
            line @ (Line::M10 | Line::M10Battery) => {
                let cells = line == Line::M10;
                self.ask(&protocol::m10_battery(), 2, |r| {
                    protocol::m10_power(r, cells)
                })
            }
            Line::H2 => match self.ask(&headset([0x06, 0x14], 2), READS, protocol::h2_connected)? {
                None => Ok(None),
                Some(false) => Ok(Some(Power::Off)),
                Some(true) => self.ask(&headset([0x06, 0x18], 2), READS, protocol::h2_level),
            },
            Line::H4 => match self.ask(&headset([0x41, 0xAA], 31), READS, protocol::h4_on)? {
                None => Ok(None),
                Some(false) => Ok(Some(Power::Off)),
                Some(true) => self.ask(&headset([0x40, 0xAA], 31), READS, protocol::h4_level),
            },
            _ => {
                let Some(msg) = status else {
                    return Ok(None);
                };
                let reads = if line == Line::H9 { READS_GAMEHUB } else { READS };
                self.ask(&msg, reads, |r| match line {
                    Line::H1 => protocol::h1(r),
                    Line::H3 => protocol::h3(r),
                    Line::H5 { quarters } => protocol::h5(r, quarters),
                    Line::H6 => protocol::h6(r),
                    Line::H7 => protocol::h7(r),
                    Line::H8 => protocol::h8(r),
                    Line::H9 => protocol::h9(r),
                    _ => protocol::h10(r),
                })
            }
        }
    }

    /// Reads the battery, and through a receiver what it says about the mouse
    /// being awake; a mouse that answers again gets the start messages and the
    /// whole current frame (section 7).
    fn refresh_battery(&mut self) -> DeviceResult<()> {
        let power = self.read_power()?;
        let now = self.clock.now();
        self.next_battery = Some(now + BATTERY_EVERY);
        self.battery = match power {
            Some(Power::Level(b)) => Some(b),
            Some(Power::Off) | None => None,
        };
        if !matches!(self.model.line, Line::M7 { receiver: true, .. }) {
            return Ok(());
        }
        let answers = matches!(power, Some(Power::Level(_)));
        if !answers {
            if self.awake {
                tracing::info!(
                    "{}: the mouse behind the receiver sleeps or is out of range",
                    self.info.name
                );
            }
            self.awake = false;
            self.next_probe = Some(now + PROBE_EVERY);
            return Ok(());
        }
        if !self.awake {
            tracing::info!("{}: the mouse answers again", self.info.name);
            self.awake = true;
            self.next_probe = None;
            self.shown.fill(None);
            if self.started {
                self.send_start()?;
                if let Some(frame) = self.last.clone()
                    && self.awake
                {
                    self.send_frame(&frame)?;
                }
            }
        }
        Ok(())
    }

    /// The timers: a sleeping mouse is asked every 30 seconds, the battery read
    /// every 60; a headset with settings runs its own ([`headset`]).
    fn tick(&mut self) -> DeviceResult<()> {
        if self.headset.is_some() {
            return self.headset_tick();
        }
        let now = self.clock.now();
        let due = |at: Option<Instant>| at.is_none_or(|t| now >= t);
        if self.sleeping() {
            if due(self.next_probe) {
                self.refresh_battery()?;
            }
        } else if self.model.line.has_battery() && due(self.next_battery) {
            self.refresh_battery()?;
        }
        Ok(())
    }

    fn max_fps(&self) -> f32 {
        let line = self.model.line;
        if line.kind() == Kind::Keyboard {
            return FPS_KEYBOARD;
        }
        let cap = if line.through_receiver(self.pid) {
            FPS_RECEIVER
        } else {
            FPS_CABLED
        };
        // Every LED may need a message of its own: the Rival 600's eight take 80 ms.
        let per_frame = self.leds.len().max(1) as f32 * Timing::REAL.gap.as_secs_f32();
        cap.min((1.0 / per_frame).floor()).max(1.0)
    }

    fn layout_help(&self) -> String {
        let found = self.layout.map_or(Family::Ansi, |l| l.found);
        format!(
            "Which keys the keyboard has, for its drawing and the keys the colours go to. \
             Automatic takes {}, from what the keyboard reported or, where it reports \
             nothing, its model's US board.",
            family_label(found)
        )
    }
}

impl<I: HidIo> Device for SteelSeries<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        let line = self.model.line;
        if self.headset.is_some() {
            // Its keepalive reads what the headset pushed and sends what is due
            // (section 7 of `steelseries-headsets.md`).
            return Capabilities {
                output: OutputMode::EffectsOnly,
                keepalive_ms: None,
                notes: Vec::new(),
            }
            .with_keepalive(headset::SETTINGS_TICK)
            .with_note(NOTE_HEADSET)
            .with_note(NOTE_HEADSET_GG);
        }
        let mut caps = if line.lit() {
            Capabilities::live(self.max_fps())
        } else {
            Capabilities {
                output: OutputMode::EffectsOnly,
                keepalive_ms: None,
                notes: Vec::new(),
            }
        };
        if line.has_battery() {
            caps = caps.with_keepalive(TICK);
        }
        if !line.lit() {
            return caps.with_note(NOTE_BATTERY_ONLY);
        }
        caps = caps.with_note(match line {
            Line::PerKey(_) => NOTE_RELEASE,
            Line::K6 => NOTE_RAINBOW,
            Line::M3 if self.restore.is_some() => NOTE_RESTORE,
            _ => NOTE_KEPT,
        });
        if matches!(line, Line::M7 { receiver: true, .. }) {
            caps = caps.with_note(NOTE_SLEEP);
        }
        if matches!(line, Line::M7 { .. }) && self.model.name.starts_with("Aerox") {
            caps = caps.with_note(NOTE_AEROX);
        }
        caps.with_note(NOTE_GG)
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.started = true;
        self.shown.fill(None);
        if self.headset.is_some() {
            self.headset_start();
            return Ok(());
        }
        if !self.model.line.lit() || self.sleeping() {
            // A sleeping mouse is taken over when it answers again.
            return Ok(());
        }
        if self.model.line == Line::M3 {
            // Candela ended without a stop: the mouse may still show its colours, so
            // the ones kept then are the mouse's.
            let own = self.kept.kept::<[Rgb; 2]>(&self.info.id).or(self.restore);
            self.restore = own;
            if let Some(own) = own {
                self.kept.keep(&self.info.id, &own);
            }
        }
        self.send_start()
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        if colors.len() != self.total_leds() {
            return Err(DeviceError::Protocol(format!(
                "frame has {} colours, expected {}",
                colors.len(),
                self.total_leds()
            )));
        }
        self.last = Some(colors.to_vec());
        if !self.sleeping() {
            self.send_frame(colors)?;
        }
        self.tick()
    }

    fn keepalive(&mut self) -> DeviceResult<()> {
        // No product needs to hear from Candela to keep its colours (section 7);
        // this only runs the timers.
        self.tick()
    }

    fn resend(&self) -> Resend {
        let line = self.model.line;
        if !line.lit() {
            Resend::NEVER
        } else if line.through_receiver(self.pid) {
            Resend::SLOW
        } else {
            Resend::DEFAULT
        }
    }

    fn forget_shown(&mut self) {
        self.shown.fill(None);
    }

    fn options(&self) -> Vec<DeviceOption> {
        if let Some(h) = &self.headset {
            return h.options();
        }
        let Some(layout) = self.layout else {
            return Vec::new();
        };
        let value = layout.chosen.map_or(LAYOUT_AUTO, family_label);
        vec![
            DeviceOption::choice(
                OPT_LAYOUT,
                "Key layout",
                self.layout_help(),
                LAYOUTS,
                value,
                LAYOUT_AUTO,
            )
            .in_group(OPTION_GROUP_LAYOUT),
        ]
    }

    fn set_option(&mut self, key: &str, value: &serde_json::Value) -> DeviceResult<()> {
        if !self.permits.settings && self.headset.is_some() {
            return Err(DeviceError::Unsupported(RULE_NO_SETTINGS.into()));
        }
        if self.headset.is_some() {
            return self.headset_set(key, value);
        }
        let option = self
            .options()
            .into_iter()
            .find(|o| o.key == key)
            .ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?;
        let value = option.check(value)?;
        let chosen = match value.as_str() {
            Some("ANSI") => Some(Family::Ansi),
            Some("ISO") => Some(Family::Iso),
            Some("JIS") => Some(Family::Jis),
            _ => None,
        };
        if let Some(layout) = &mut self.layout
            && layout.chosen != chosen
        {
            layout.chosen = chosen;
            self.build_zones();
        }
        Ok(())
    }

    fn refresh(&mut self) -> DeviceResult<()> {
        if self.headset.is_some() {
            return self.headset_refresh();
        }
        if self.model.line.has_battery() {
            self.refresh_battery()?;
        }
        Ok(())
    }

    fn battery(&self) -> Option<Battery> {
        self.battery
    }

    /// A headset's ChatMix dial and microphone mute while it is connected, and a
    /// base's spare battery, as last read or pushed: no I/O here, the keepalive
    /// reads them (section 10 of `steelseries-headsets.md`).
    fn sensor_readings(&mut self) -> Vec<SensorReading> {
        self.headset
            .as_ref()
            .map(|h| h.sensors(&self.info.id, &self.info.name))
            .unwrap_or_default()
    }

    fn sleep_lighting(&self) -> SleepLighting {
        if self.model.line.lit() {
            SleepLighting::off_and_dim()
        } else {
            SleepLighting::none("Candela drives no lighting on this device.")
        }
    }

    fn stop(&mut self) -> DeviceResult<()> {
        self.started = false;
        if let Some(h) = &mut self.headset {
            // Nothing goes out: no save, nothing else (section 7 of
            // `steelseries-headsets.md`).
            h.stopped = true;
        }
        if !self.model.line.lit() || self.sleeping() {
            return Ok(());
        }
        let mut first_err = None;
        if let (Line::M3, Some(colours)) = (self.model.line, self.restore) {
            for (led, c) in [0x00, 0x01].into_iter().zip(colours) {
                let Some(msg) = protocol::mouse_colour(Line::M3, led, c) else {
                    continue;
                };
                match self.deliver(&msg) {
                    Ok(_) => {}
                    Err(DeviceError::Disconnected) => return Err(DeviceError::Disconnected),
                    Err(e) => {
                        first_err.get_or_insert(e);
                    }
                }
            }
            if first_err.is_none() {
                self.kept.put_back(&self.info.id);
            }
        }
        for msg in protocol::release(self.permits) {
            match self.port.send(&msg, self.permits) {
                Ok(()) => {}
                Err(DeviceError::Disconnected) => return Err(DeviceError::Disconnected),
                Err(e) => {
                    first_err.get_or_insert(e);
                }
            }
        }
        first_err.map_or(Ok(()), Err)
    }
}

/// Why a product with these USB ids is never opened, if it is one of them: the
/// steering wheel and the MSI laptop controllers speak other protocols (section
/// 2), and the headsets' bootloaders and their other ids are in the "never open"
/// tables of section 2 of `steelseries-headsets.md`. Checked by the real USB ids
/// before anything is opened, also when a device rule matched them.
fn never_open(vid: u16, pid: u16) -> Option<String> {
    if vid != VID {
        return None;
    }
    models::NEVER_OPEN
        .iter()
        .find(|(p, _)| *p == pid)
        .map(|(_, what)| format!("1038:{pid:04x} is {what}; this driver never opens it"))
}

/// The collection where a headset sends reports of its own (section 3 of
/// `steelseries-headsets.md`): its push interface on the same USB device, on
/// Windows the FF00:0001 collection there. Opened to be read, never written.
/// `None` where the family pushes nowhere else, or it isn't there or can't be
/// opened: then the status read every minute tells what changed.
fn push_listener(
    api: &HidApi,
    request: &hidapi::DeviceInfo,
    audio: models::Audio,
) -> Option<hid_util::HidHandle> {
    let number = headset::push_interface(audio, request.interface_number())?;
    let key = hid_util::physical_key(request);
    let (page, usage) = headset::PUSH_USAGE;
    let found = api.device_list().find(|i| {
        i.vendor_id() == request.vendor_id()
            && i.product_id() == request.product_id()
            && i.interface_number() == number
            && hid_util::physical_key(i) == key
            && (!cfg!(windows) || (i.usage_page() == page && i.usage() == usage))
            && i.path() != request.path()
    })?;
    match hid_util::open_device(api, found) {
        Ok(io) => Some(io),
        Err(e) => {
            tracing::info!(
                "SteelSeries {:04x}: its push collection can't be opened ({e}); the status is \
                 read every minute instead",
                request.product_id()
            );
            None
        }
    }
}

/// A collection of the interface Candela may open, as Windows lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Candidate {
    usage_page: u16,
    /// The ids of the output reports its descriptor declares.
    outputs: Vec<u8>,
}

/// Which collection to open (section 3): the one on the wanted page that declares
/// the wanted output report; else a vendor-defined one (usage page 0xFF00 and up)
/// that declares an output report, else the first vendor-defined one. Never the
/// mouse or keyboard collections Windows keeps for itself. Section 3 gives the
/// rule for the mice on interface 0; it is used for every interface section 2
/// names without a collection (open questions 1 and 32).
fn choose_collection(candidates: &[Candidate], want: Collection) -> Option<usize> {
    let vendor = |c: &Candidate| c.usage_page >= 0xFF00;
    match want {
        Collection::PageWithReport(page, id) => candidates
            .iter()
            .position(|c| c.usage_page == page && c.outputs.contains(&id)),
        Collection::Any | Collection::Usage(..) => candidates
            .iter()
            .position(|c| vendor(c) && !c.outputs.is_empty())
            .or_else(|| candidates.iter().position(vendor)),
    }
}

/// The interface's report descriptor, read from an open handle.
fn lengths_of(dev: &hid_util::HidHandle) -> protocol::Lengths {
    let mut desc = vec![0u8; 4096];
    dev.get_report_descriptor(&mut desc)
        .ok()
        .map(|n| protocol::Lengths::from_descriptor(&desc[..n.min(desc.len())]))
        .unwrap_or_default()
}

/// The collection to open. On Linux the matched interface is one hidraw node; on
/// Windows each top-level collection is a device of its own, and where section 2
/// names none (or only its page), the right one is chosen among the interface's.
fn collection(
    api: &HidApi,
    info: &hidapi::DeviceInfo,
    model: &Model,
) -> Result<hidapi::DeviceInfo, String> {
    if !cfg!(windows) || matches!(model.collection, Collection::Usage(..)) {
        return Ok(info.clone());
    }
    let key = hid_util::physical_key(info);
    let siblings: Vec<hidapi::DeviceInfo> = api
        .device_list()
        .filter(|i| {
            i.vendor_id() == info.vendor_id()
                && i.product_id() == info.product_id()
                && i.interface_number() == info.interface_number()
                && hid_util::physical_key(i) == key
        })
        .cloned()
        .collect();
    let candidates: Vec<Candidate> = siblings
        .iter()
        .map(|i| Candidate {
            usage_page: i.usage_page(),
            // Only vendor-defined collections are opened to read their descriptor.
            outputs: if i.usage_page() >= 0xFF00 {
                hid_util::open_device(api, i)
                    .map(|dev| lengths_of(&dev).output_ids())
                    .unwrap_or_default()
            } else {
                Vec::new()
            },
        })
        .collect();
    choose_collection(&candidates, model.collection)
        .map(|n| siblings[n].clone())
        .ok_or_else(|| {
            format!(
                "interface {} has no vendor-defined collection Candela may write to",
                info.interface_number()
            )
        })
}

/// Whether the device has a LampArray collection: then Windows' Dynamic
/// Lighting standard drives it, and this driver leaves it alone (section 12).
fn has_lamp_array(api: &HidApi, info: &hidapi::DeviceInfo) -> bool {
    let key = hid_util::physical_key(info);
    api.device_list().any(|i| {
        i.vendor_id() == info.vendor_id()
            && i.product_id() == info.product_id()
            && i.usage_page() == LAMP_ARRAY_PAGE
            && hid_util::physical_key(i) == key
    })
}

/// Opens one matched HID interface.
/// Whether a device with ids `vid`:`pid` is the one `entry` names: else a device
/// rule opened it as that product, and a headset gets none of its settings.
fn own_ids(vid: u16, pid: u16, entry: &SupportedDevice) -> bool {
    (vid, pid) == (entry.vid, entry.pid.unwrap_or(pid))
}

/// What [`open`] makes of a device with the real ids `vid`:`pid` that `entry`
/// matched, by its own checks before anything is opened: `None`, refused; else
/// whether settings are offered and written (`crate::rules`' table of drivers
/// with settings).
#[cfg(test)]
pub(crate) fn settings_for(vid: u16, pid: u16, entry: &SupportedDevice) -> Option<bool> {
    if never_open(vid, pid).is_some() {
        return None;
    }
    let model = models::find(entry.pid.unwrap_or(pid))?;
    Some(model.audio.is_some() && own_ids(vid, pid, entry))
}

pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, entry: &'static SupportedDevice) -> Opened {
    // By the real USB ids, also when a device rule matched them.
    if let Some(why) = never_open(info.vendor_id(), info.product_id()) {
        return (Err(why), Vec::new());
    }
    // The entry's id decides the model: a device rule opens a new id as the
    // product it names.
    let pid = entry.pid.unwrap_or(info.product_id());
    let Some(model) = models::find(pid) else {
        return (
            Err(format!("no SteelSeries product with id 1038:{pid:04x}")),
            Vec::new(),
        );
    };
    if has_lamp_array(api, info) {
        return (
            Err(format!(
                "SteelSeries {} has a Dynamic Lighting (LampArray) collection; this driver \
                 leaves it to that standard",
                model.name
            )),
            Vec::new(),
        );
    }
    let info = match collection(api, info, model) {
        Ok(i) => i,
        Err(e) => return (Err(format!("SteelSeries {}: {e}", model.name)), Vec::new()),
    };
    let io = match hid_util::open_device(api, &info) {
        Ok(io) => io,
        Err(e) => return (Err(e), Vec::new()),
    };
    let lengths = lengths_of(&io);
    let meta = Meta {
        settings: own_ids(info.vendor_id(), info.product_id(), entry),
        pid: info.product_id(),
        id: hid_util::device_id(DRIVER, &info),
        location: info.path().to_string_lossy().into_owned(),
        serial: info
            .serial_number()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from),
    };
    let mut port = Port::new(io, lengths);
    if model.audio.is_some_and(headset::has_screen) {
        port.turns = Some(base_turns(&hid_util::physical_key(&info)));
    }
    let listener = model
        .audio
        .and_then(|audio| push_listener(api, &info, audio));
    match SteelSeries::connect(port, listener, model, meta, Timing::REAL, Clock::default()) {
        Ok((mut device, notes)) => {
            device.kept = OwnLighting::service();
            (Ok(Box::new(device)), notes)
        }
        Err(e) => (Err(e.to_string()), Vec::new()),
    }
}
