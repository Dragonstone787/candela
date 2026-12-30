//! Wooting's analog keyboards and the UwU RGB keypad, over HID: live per-key
//! lighting that is never saved.
//!
//! Written from the clean-room description `docs/protocols/wooting.md` (the
//! section numbers below are that file's) and Candela's own code. Every product
//! is experimental until it has been tried on hardware.
//!
//! # Protocol
//!
//! One HID collection, the settings collection, carries everything. Its usage
//! page tells the firmware generation (section 3), never the model: 0xFF55 is
//! G3; 0x1337 is G2 under Wooting's vendor id and G1 (old firmware) under
//! Atmel's. Commands are 8-byte feature reports, answered by an input report;
//! frames are output reports, unanswered ([`protocol`]):
//!
//! | | Commands | Frame |
//! |---|---|---|
//! | G1 | `00 D0 DA` + command | four (One) or five (Two) colour parts of 129 bytes, by LED number, each with a CRC-16 |
//! | G2 | `00 D0 DA` + command | `00 D0 DA 0B` + 126 cells in 16-bit colour: one report of 257 bytes, or four pieces of 65 on the "split" boards |
//! | G3 | `01 D1 DA` + command | the same cells in report 05 (2047 bytes), or 04 where the descriptor has no 05 |
//!
//! The commands are the takeover (21), the configuration read (13), for the key
//! layout, and the hand-back (20), each with four zero arguments. Whether a G2
//! board is split, and which report a G3 frame goes in, comes from the
//! collection's report descriptor, or section 2's split mark where none can be
//! read (section 7).
//!
//! # Nothing is saved
//!
//! Every report passes [`protocol::allowed`] right before the only write
//! ([`Port::send`]): the three commands in their exact bytes, and frames of the
//! live data kind 0B in the board's shape, with colours only where it has LEDs.
//! So no command or data kind of section 11 can reach a board, nor a G1 chip and
//! register pair but the board's own. Update mode, other products under Atmel's
//! vendor id, Wooting ids section 2 doesn't list and the plain UwU (no LEDs) are
//! never opened, also through a device rule; nor are the press-depth
//! collections (section 10), which are for later.
//!
//! # Sequences (section 7)
//!
//! Opening sends the takeover, reads the configuration block for the layout and
//! hands the lighting back, so that a board Candela doesn't start (paused,
//! disabled) keeps its own lighting (open question 19). Starting sends the
//! takeover; the first frame waits 50 ms after it (section 8). A frame goes out
//! only when a colour changed, at most one every 16 ms, and nothing is read
//! back; there is no keepalive. Stopping sends the hand-back. Every reply is
//! waited for up to a second, read and dropped; a missing one is no error
//! (section 7's guess). A write the system refuses means the board is gone:
//! the service opens it again and starts over, as section 7 says.
//!
//! # Guesses
//!
//! - A layout code Candela doesn't know, or none, means ANSI, and the user is
//!   told to choose (section 7). On G3 the code is taken from offset 10 of a
//!   reply that starts `01 D1 DA 13` (open question 2), and the reply is logged.
//! - Cells the description leaves open stay dark ([`layouts::keys`]); the
//!   full-size boards' cells beside the space bar get its colour (question 10).
//! - A current board that shows both settings collections is driven on the G3
//!   one (question 17).
//! - A board whose descriptor declares report lengths the description doesn't
//!   cover gets no frames (question 18).
//! - Wootility isn't looked for among the running programs: the description
//!   names no process of it (question 20).

use crate::SupportedDevice;
use crate::descriptors::Opened;
use crate::hid_util::{self, HidIo};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceOption, DeviceResult,
    OPTION_GROUP_LAYOUT, Resend, Rgb, ZoneInfo,
};
use hidapi::HidApi;
use std::time::{Duration, Instant};

mod layouts;
mod models;
mod protocol;
#[cfg(test)]
mod tests;

use layouts::{CELLS, Key, Layout, SPACE, SPACE_SIDES};
use models::{Form, Model, PAGE_SETTINGS, PAGE_SETTINGS_G3, VID_WOOTING};
/// The ids of a keyboard in update mode, for the rules' registry
/// ([`crate::rules::NEVER_OPEN`]).
pub(crate) use models::{UPDATE_MODE, VID_ATMEL};
use protocol::{Command, Frame, Gen, Kind, Permits, Report};

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "wooting";

const SUPPORTED_ALL: [SupportedDevice; models::ENTRIES] = models::supported(DRIVER);

/// Devices handled by this driver (section 2): every id of every lit product, on
/// each settings page it may show.
pub const SUPPORTED: &[SupportedDevice] = &SUPPORTED_ALL;

/// Frames a second: the engine's rate under section 8's one frame every 16 ms.
const MAX_FPS: f32 = 60.0;
/// Input reports read past while looking for the configuration block's reply:
/// late replies to earlier commands, or later pieces of one (section 5).
const READS: usize = 8;
/// Input reports dropped at most before a command (section 7, step 6).
const DRAIN: usize = 16;
/// The longest input report: a G3 report of 2046 data bytes and its number.
const READ_LEN: usize = 2048;
/// The longest report descriptor read.
const DESCRIPTOR_LEN: usize = 4096;

/// The "Key layout" option.
const OPT_LAYOUT: &str = "key_layout";
const LAYOUT_AUTO: &str = "Automatic";

const NOTE_RELEASE: &str = "Candela saves nothing on the keyboard. When Candela stops, the \
    keyboard goes back to the lighting of its active profile.";
const NOTE_OTHERS: &str = "Wootility, the apps built on Wooting's RGB SDK (Artemis, Aurora, \
    RGB.NET), OpenRGB and SignalRGB can send colours to this keyboard too: while one of them \
    does, the two fight over the lighting. Close them to use Candela.";

/// Waits (section 8).
#[derive(Clone, Copy, Debug)]
struct Timing {
    /// The longest wait for a reply.
    reply: Duration,
    /// From the takeover to the first frame.
    settle: Duration,
    /// From one frame to the next, at least.
    frame_gap: Duration,
}

impl Timing {
    const REAL: Timing = Timing {
        reply: Duration::from_millis(1000),
        settle: Duration::from_millis(50),
        frame_gap: Duration::from_millis(16),
    };
}

fn millis(d: Duration) -> i32 {
    d.as_millis().min(i32::MAX as u128) as i32
}

/// A HID handle with the allow-list in front of it.
struct Port<I: HidIo> {
    io: I,
    permits: Permits,
}

impl<I: HidIo> Port<I> {
    /// The only write. `r` must pass the allow-list right before it goes out. A
    /// write the system refuses means the board is gone (sections 5 and 8):
    /// [`DeviceError::Disconnected`], so the service opens it again and starts
    /// over, as section 7 says.
    fn send(&mut self, r: &Report) -> DeviceResult<()> {
        let what = protocol::allowed(r, self.permits)
            .map_err(|why| DeviceError::Protocol(format!("Candela refused to send it: {why}")))?;
        let sent = match r.kind {
            Kind::Feature => self.io.send_feature_report(&r.bytes),
            // hidapi's count of bytes written isn't relied on: Windows' backend
            // returns 0 for a write that completed at once.
            Kind::Output | Kind::Piece(_) => self.io.write(&r.bytes).map(drop),
        };
        sent.map_err(|e| {
            tracing::debug!("Wooting: the {what} failed: {e}");
            DeviceError::Disconnected
        })
    }

    /// One input report, waiting up to `wait`; `None` when none came.
    fn read(&mut self, wait: Duration) -> DeviceResult<Option<Vec<u8>>> {
        let mut buf = vec![0u8; READ_LEN];
        match self.io.read_timeout(&mut buf, millis(wait)) {
            Ok(0) | Err(DeviceError::Timeout) => Ok(None),
            Ok(n) => {
                buf.truncate(n);
                Ok(Some(buf))
            }
            Err(e) => {
                tracing::debug!("Wooting: a read failed: {e}");
                Err(DeviceError::Disconnected)
            }
        }
    }

    /// Drops input reports already waiting, so that a late reply isn't taken for
    /// the next one (section 7, step 6).
    fn drain(&mut self) -> DeviceResult<()> {
        for _ in 0..DRAIN {
            if self.read(Duration::ZERO)?.is_none() {
                break;
            }
        }
        Ok(())
    }

    /// Reads on until `reply` has `len` bytes: a reply may come in several
    /// reports (section 3). One that stops short is taken as it is.
    fn complete(&mut self, reply: &mut Vec<u8>, len: usize, wait: Duration) -> DeviceResult<()> {
        while reply.len() < len {
            match self.read(wait)? {
                Some(more) => reply.extend(more),
                None => break,
            }
        }
        Ok(())
    }
}

/// Where the board was found.
struct Meta {
    id: String,
    location: String,
    serial: Option<String>,
}

/// An opened Wooting board.
pub struct Wooting<I: HidIo> {
    port: Port<I>,
    model: &'static Model,
    generation: Gen,
    info: DeviceInfo,
    /// The layout the board reported; `None`: none Candela knows (ANSI is taken).
    found: Option<Layout>,
    /// The user's choice; `None`: Automatic.
    chosen: Option<Layout>,
    zones: Vec<ZoneInfo>,
    /// The frame cell of every LED, in the order frames give their colours.
    cells: Vec<usize>,
    /// The grid last sent; `None`: the next frame goes out whatever it holds.
    shown: Option<[Rgb; CELLS]>,
    /// When the takeover went out.
    taken: Option<Instant>,
    last_frame: Option<Instant>,
    timing: Timing,
}

impl<I: HidIo> Wooting<I> {
    /// Runs the open sequence (section 7) and builds the device, with what the
    /// user should know about it.
    fn connect(
        io: I,
        model: &'static Model,
        generation: Gen,
        frame: Frame,
        meta: Meta,
        timing: Timing,
    ) -> DeviceResult<(Self, Vec<String>)> {
        let permits = permits(model, generation, frame);
        let info = DeviceInfo {
            id: meta.id,
            name: format!("Wooting {}", model.name),
            vendor: "Wooting".into(),
            kind: DeviceKind::Keyboard,
            driver: DRIVER.into(),
            location: meta.location,
            serial: meta.serial,
            firmware: None,
            product: None,
        };
        let mut d = Self {
            port: Port { io, permits },
            model,
            generation,
            info,
            found: None,
            chosen: None,
            zones: Vec::new(),
            cells: Vec::new(),
            shown: None,
            taken: None,
            last_frame: None,
            timing,
        };
        tracing::info!(
            "{}: {} ({generation:?}), frames as {frame:?}",
            d.info.name,
            generation.firmware()
        );
        let mut notes = Vec::new();
        // The keypad's cells don't depend on a layout (9.5): it is asked nothing.
        if model.form != Form::Keypad {
            d.found = d.read_layout()?;
            if d.found.is_none() {
                notes.push(format!(
                    "{}: the keyboard didn't tell its key layout, so Candela takes ANSI. If the \
                     keys don't match, choose the right one under LED layout.",
                    d.info.name
                ));
            }
        }
        d.build_zones();
        Ok((d, notes))
    }

    /// Section 7's reads at open: the takeover, the configuration block, then
    /// the hand-back, so that a board Candela doesn't start keeps its own
    /// lighting (Candela's step; open question 19). `None`: no layout code
    /// Candela knows.
    fn read_layout(&mut self) -> DeviceResult<Option<Layout>> {
        self.ask(Command::TakeOver)?;
        self.port.drain()?;
        let read = protocol::command(self.generation, Command::ReadConfig);
        self.port.send(&read)?;
        let reply = self.config_reply()?;
        self.ask(Command::HandBack)?;
        let name = &self.info.name;
        let Some(reply) = reply else {
            tracing::info!("{name}: no reply to the configuration read; taking ANSI");
            return Ok(None);
        };
        let code = protocol::layout_code(self.generation, &reply);
        let layout = code.and_then(Layout::from_code);
        // The raw reply is logged: its layout on G3 is a guess (open question 2).
        let raw = protocol::hex(&reply[..reply.len().min(32)]);
        match layout {
            Some(l) if self.generation != Gen::G3 => {
                tracing::debug!("{name}: layout {} (reply {raw})", l.label())
            }
            Some(l) => tracing::info!("{name}: layout {} (reply {raw})", l.label()),
            None => tracing::info!(
                "{name}: layout code {code:?} isn't one Candela knows; taking ANSI (reply {raw})"
            ),
        }
        Ok(layout)
    }

    /// Sends a command whose reply is read and dropped (sections 6 and 7). No
    /// reply within the wait is no error (section 7, step 5's guess; section 8
    /// would take it for an unplugged board, open question 22).
    fn ask(&mut self, c: Command) -> DeviceResult<()> {
        self.port.drain()?;
        self.port.send(&protocol::command(self.generation, c))?;
        match self.port.read(self.timing.reply)? {
            Some(mut reply) => {
                let len = protocol::reply_len(self.generation);
                self.port.complete(&mut reply, len, self.timing.reply)?;
            }
            None => tracing::debug!("{}: no reply to the {}", self.info.name, c.name()),
        }
        Ok(())
    }

    /// The configuration read's reply. Reports that don't start it are late
    /// replies to something else and are read past (section 7, step 6).
    fn config_reply(&mut self) -> DeviceResult<Option<Vec<u8>>> {
        for _ in 0..READS {
            let Some(mut r) = self.port.read(self.timing.reply)? else {
                return Ok(None);
            };
            if protocol::starts_config_reply(self.generation, &r) {
                let len = protocol::reply_len(self.generation);
                self.port.complete(&mut r, len, self.timing.reply)?;
                return Ok(Some(r));
            }
            tracing::debug!(
                "{}: read past {}",
                self.info.name,
                protocol::hex(&r[..r.len().min(16)])
            );
        }
        Ok(None)
    }

    fn layout(&self) -> Layout {
        self.chosen.or(self.found).unwrap_or(Layout::Ansi)
    }

    /// The zone and the cells for the current layout.
    fn build_zones(&mut self) {
        let keys = layouts::keys(self.model.form, self.layout());
        self.cells = keys.iter().map(Key::cell).collect();
        self.zones = vec![layouts::zone(self.model.form, &keys)];
        self.shown = None;
    }

    /// The frame grid: each LED's colour in its cell, every other cell off, and
    /// on the full-size boards the cells beside the space bar in its colour
    /// (open question 10's guess).
    fn grid(&self, colors: &[Rgb]) -> [Rgb; CELLS] {
        let mut g = [Rgb::BLACK; CELLS];
        for (&cell, &c) in self.cells.iter().zip(colors) {
            g[cell] = c;
        }
        if self.model.form == Form::Full && self.cells.contains(&SPACE) {
            for side in SPACE_SIDES {
                g[side] = g[SPACE];
            }
        }
        g
    }

    /// Waits until the takeover is 50 ms ago and the last frame 16 ms (section 8).
    fn pace(&self) {
        let now = Instant::now();
        let after_takeover = self.taken.map(|t| t + self.timing.settle);
        let after_frame = self.last_frame.map(|t| t + self.timing.frame_gap);
        if let Some(until) = after_takeover.max(after_frame)
            && until > now
        {
            std::thread::sleep(until - now);
        }
    }

    fn layout_help(&self) -> String {
        let automatic = match self.found {
            Some(l) => format!("{}, as the keyboard reported", l.label()),
            None => "ANSI: the keyboard didn't tell its layout".into(),
        };
        format!(
            "Which keys the keyboard has, for its drawing and the keys the colours go to. \
             Automatic takes {automatic}."
        )
    }
}

impl<I: HidIo> Device for Wooting<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        // No keepalive: none of the sources sends one (section 7).
        Capabilities::live(MAX_FPS)
            .with_note(NOTE_RELEASE)
            .with_note(NOTE_OTHERS)
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.shown = None;
        self.ask(Command::TakeOver)?;
        self.taken = Some(Instant::now());
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        if colors.len() != self.total_leds() {
            return Err(DeviceError::Protocol(format!(
                "frame has {} colours, expected {}",
                colors.len(),
                self.total_leds()
            )));
        }
        let grid = self.grid(colors);
        // Only when a colour changed (section 8).
        if self.shown == Some(grid) {
            return Ok(());
        }
        self.pace();
        for r in protocol::frame(self.port.permits, &grid) {
            self.port.send(&r)?;
        }
        self.last_frame = Some(Instant::now());
        self.shown = Some(grid);
        Ok(())
    }

    /// Never: a frame goes out only when a colour changed (section 8).
    fn resend(&self) -> Resend {
        Resend::NEVER
    }

    fn forget_shown(&mut self) {
        self.shown = None;
    }

    fn options(&self) -> Vec<DeviceOption> {
        if self.model.form == Form::Keypad {
            return Vec::new();
        }
        let choices: Vec<&str> = std::iter::once(LAYOUT_AUTO)
            .chain(
                Layout::choices(self.model.split_space)
                    .iter()
                    .map(|l| l.label()),
            )
            .collect();
        let value = self.chosen.map_or(LAYOUT_AUTO, Layout::label);
        vec![
            DeviceOption::choice(
                OPT_LAYOUT,
                "Key layout",
                self.layout_help(),
                &choices,
                value,
                LAYOUT_AUTO,
            )
            .in_group(OPTION_GROUP_LAYOUT),
        ]
    }

    fn set_option(&mut self, key: &str, value: &serde_json::Value) -> DeviceResult<()> {
        let option = self
            .options()
            .into_iter()
            .find(|o| o.key == key)
            .ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?;
        let value = option.check(value)?;
        let chosen = Layout::choices(true)
            .iter()
            .copied()
            .find(|l| Some(l.label()) == value.as_str());
        if chosen != self.chosen {
            self.chosen = chosen;
            self.build_zones();
        }
        Ok(())
    }

    fn stop(&mut self) -> DeviceResult<()> {
        self.taken = None;
        self.shown = None;
        self.ask(Command::HandBack)
    }
}

/// What may go out to a board: its generation's commands, and frames in its
/// form with colours only where it may have LEDs.
fn permits(model: &Model, generation: Gen, frame: Frame) -> Permits {
    let lit = match generation {
        Gen::G1 => layouts::lit_g1_leds(model.form),
        Gen::G2 | Gen::G3 => layouts::lit_cells(model.form),
    };
    Permits {
        generation,
        frame,
        lit,
    }
}

/// The generation a settings collection's usage page means (section 7, step 2).
fn generation(vid: u16, page: u16) -> Option<Gen> {
    match (vid, page) {
        (VID_WOOTING, PAGE_SETTINGS_G3) => Some(Gen::G3),
        (VID_WOOTING, PAGE_SETTINGS) => Some(Gen::G2),
        (VID_ATMEL, PAGE_SETTINGS) => Some(Gen::G1),
        _ => None,
    }
}

/// The settings page to drive, given the matched one and the pages of the other
/// collections of the same board: G3's where a current board shows both
/// (section 7, step 2; open question 17's guess).
fn settings_page(vid: u16, matched: u16, others: impl IntoIterator<Item = u16>) -> u16 {
    if vid == VID_WOOTING
        && matched == PAGE_SETTINGS
        && others.into_iter().any(|p| p == PAGE_SETTINGS_G3)
    {
        PAGE_SETTINGS_G3
    } else {
        matched
    }
}

/// The settings collection to open: the matched one, or its board's G3 one.
fn settings_collection(api: &HidApi, info: &hidapi::DeviceInfo) -> hidapi::DeviceInfo {
    let key = hid_util::physical_key(info);
    let same_board = |i: &&hidapi::DeviceInfo| {
        i.vendor_id() == info.vendor_id()
            && i.product_id() == info.product_id()
            && hid_util::physical_key(i) == key
    };
    let page = settings_page(
        info.vendor_id(),
        info.usage_page(),
        api.device_list().filter(same_board).map(|i| i.usage_page()),
    );
    if page == info.usage_page() {
        return info.clone();
    }
    api.device_list()
        .filter(same_board)
        .find(|i| i.usage_page() == page)
        .cloned()
        .unwrap_or_else(|| info.clone())
}

/// The collection's report descriptor, if it can be read.
fn descriptor_of(dev: &hid_util::HidHandle) -> Option<Vec<u8>> {
    let mut buf = vec![0u8; DESCRIPTOR_LEN];
    let n = dev.get_report_descriptor(&mut buf).ok()?;
    buf.truncate(n);
    (!buf.is_empty()).then_some(buf)
}

/// The device id with the product's base id in place of the one its gamepad
/// setting gives it (section 2), so that switching the gamepad mode keeps the
/// board's settings in Candela.
fn stable_id(id: &str, pid: u16, base: u16) -> String {
    id.replacen(&format!(":{pid:04x}:"), &format!(":{base:04x}:"), 1)
}

/// Opens one matched settings collection.
pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, _entry: &'static SupportedDevice) -> Opened {
    // By the real USB ids, also when a device rule matched them.
    let (vid, pid) = (info.vendor_id(), info.product_id());
    if let Some(why) = models::never_open(vid, pid) {
        return (Err(why), Vec::new());
    }
    let Some(model) = models::find(vid, pid) else {
        return (
            Err(format!("{vid:04x}:{pid:04x} is no Wooting product")),
            Vec::new(),
        );
    };
    let info = settings_collection(api, info);
    let Some(generation) = generation(vid, info.usage_page()) else {
        return (
            Err(format!(
                "Wooting {}: usage page {:04x} is no settings collection Candela knows",
                model.name,
                info.usage_page()
            )),
            Vec::new(),
        );
    };
    let io = match hid_util::open_device(api, &info) {
        Ok(io) => io,
        Err(e) => return (Err(e), Vec::new()),
    };
    let declared =
        descriptor_of(&io).and_then(|d| protocol::declared_outputs(&d, info.usage_page()));
    let frame = match protocol::frame_form(generation, model, declared.as_deref()) {
        Ok(f) => f,
        Err(e) => {
            return (
                Err(format!(
                    "Wooting {}: {e}; Candela leaves it alone",
                    model.name
                )),
                Vec::new(),
            );
        }
    };
    let meta = Meta {
        id: stable_id(&hid_util::device_id(DRIVER, &info), pid, model.pid),
        location: info.path().to_string_lossy().into_owned(),
        serial: info
            .serial_number()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from),
    };
    match Wooting::connect(io, model, generation, frame, meta, Timing::REAL) {
        Ok((device, notes)) => (Ok(Box::new(device)), notes),
        Err(e) => (Err(e.to_string()), Vec::new()),
    }
}
