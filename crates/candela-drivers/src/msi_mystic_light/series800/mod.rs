//! MSI's 800-series boards (X870, X870E, B850, B840, Z890, B860): the same USB id as
//! the last boards of the older protocol (`0DB0:0076`), other reports.
//!
//! Built from `docs/protocols/msi-mystic-light-2.md` alone (Candela's clean-room
//! process). Untested: nobody has run it on a board yet.
//!
//! # Which board it is
//!
//! A report of the other protocol has the wrong length and layout, the kind of
//! mistake that has bricked older boards, so a board is driven only when everything
//! agrees (sections 2.3 and 7.1), and otherwise listed and sent nothing:
//!
//! - the collection with usage page 0xFF00, on a device without the older
//!   protocol's collection (a board with both goes to the older protocol's driver);
//! - a report descriptor with feature report 0x50 of 290 bytes and 0x51 of 727, and
//!   without the older 0x52 and 0x53 ([`check_reports`]);
//! - the model number in the USB serial number and the one in the BIOS's board name,
//!   both there and the same;
//! - the BIOS's whole board name among those an open driver run on real boards
//!   lists ([`boards`]);
//! - on Windows, a collection whose longest feature report holds every report
//!   Candela sends: Candela's HID layer fits each report to it and would cut a
//!   longer one, which is refused instead (open question 27);
//! - an answer to the settings read that is report 0x50 with 290 bytes.
//!
//! # Lighting
//!
//! One settings report (0x50) puts the addressable headers into the per-LED effect
//! with the user's LED counts and gives the 12 V headers (and the I/O cover of the
//! one board where an open driver lights it so) one colour each; then a report per
//! header (0x51) carries its LEDs. A changed
//! colour of a 12 V header or a light costs a whole settings report and every
//! header's LEDs again (whether they survive it isn't known), so those go out at
//! most ten times a second. Nothing is stored: the settings report's store byte is
//! always 00, and [`gate`] lets nothing else through.
//!
//! # Giving the lighting back
//!
//! The settings read at the start go back at every stop. They are also kept on disk
//! ([`OwnLighting`]) until then: after a crash the board still shows Candela's
//! settings, also after a warm restart, and only when it does are the kept ones
//! used. If another program left the board streaming, its own lighting isn't
//! known: the last colours stay until the PC's power is cut.
//!
//! # Only noticed
//!
//! The controller may show nothing while MSI Center's lighting switch is off, and a
//! header with Gen2 devices may ignore Candela. Both are read when Candela takes the board
//! and told to the user; changing either is a setting the controller keeps,
//! so Candela never does (section 11).

mod boards;
mod gate;
mod reports;
#[cfg(test)]
mod tests;

use super::boards::{OTHER_PROTOCOL_PAGE, SHARED, model_from_dmi, model_from_serial};
use super::{DRIVER, Found, Meta, OWN_LIGHTING, board_name, remember};
use crate::hid_lamparray::descriptor::{self, Kind};
use crate::hid_util::{self, HidIo, classify};
use crate::own_lighting::OwnLighting;
use crate::{Opened, SupportedDevice};
use boards::{Board, Header};
use candela_core::products::catalog::ARGB_CHAIN;
use candela_core::sleep::{SleepLighting, SleepShow};
use candela_core::with_parts::{Ports, WithParts};
use candela_core::{
    Capabilities, Detection, Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, Resend,
    Rgb, ZoneInfo, ZoneLayout,
};
use gate::{Gate, Out};
use hidapi::HidApi;
use reports::{Counts, FRAME_LEN, GEN2, HEADER_MAX, LONGEST, SETTINGS, SETTINGS_LEN};
use std::time::{Duration, Instant};

/// Most LEDs on all headers while a port's LEDs are counted (see `lend_ports`).
const LENT_LEDS: usize = 128;
/// The collection's usage, on [`OTHER_PROTOCOL_PAGE`].
pub(super) const USAGE: u16 = 0x0001;

const DESCRIPTOR_MAX: usize = 4096;

/// Answers to other programs' commands dropped before the lighting-switch query.
const DRAIN_MAX: usize = 64;

/// So many slow transfers within [`STALL_WINDOW`], and the user is told (section 8).
const STALLS: usize = 3;
const STALL_WINDOW: Duration = Duration::from_secs(60);

const MAX_FPS: f32 = 30.0;

/// Waits and limits.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Limits {
    /// The longest wait for the lighting switch's answer.
    reply: Duration,
    /// Between two settings reports that only change colours.
    colours: Duration,
    /// A transfer that takes longer counts as a stall.
    stall: Duration,
}

impl Limits {
    const REAL: Limits = Limits {
        reply: Duration::from_secs(1),
        colours: Duration::from_millis(100),
        stall: Duration::from_secs(1),
    };
}

/// What Candela keeps about a board while it runs, across reopens.
#[derive(Clone, Debug, Default)]
pub(super) struct Kept {
    held: Option<Held>,
    stalls: Vec<Instant>,
    /// The LEDs on all headers when the stalls came: fewer clear the warning.
    stalled_at: Option<usize>,
}

/// What the board showed before Candela took it.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Held {
    Own(Box<[u8; SETTINGS_LEN]>),
    Unknown,
}

/// The board's own lighting as it is kept on disk (serde has no arrays this long).
type OnDisk = Vec<u8>;

/// Why a report didn't go out.
#[derive(Debug)]
enum Unsent {
    Refused(String),
    Failed(DeviceError),
}

/// The controller, behind the gate.
struct Port<I: HidIo> {
    io: I,
    gate: Gate,
    /// The length of a feature read's buffer on Windows; elsewhere the report's own.
    windows: bool,
}

impl<I: HidIo> Port<I> {
    /// Sends one report: the only place this driver writes to the board.
    fn send(&mut self, out: Out<'_>) -> Result<(), Unsent> {
        self.gate.check(&out).map_err(Unsent::Refused)?;
        match out {
            Out::Feature(b) => self.io.send_feature_report(b),
            Out::Command(b) => self.io.write(b).map(|_| ()),
        }
        .map_err(|e| Unsent::Failed(classify(e)))
    }

    /// Reads feature report `id`, which has `len` bytes.
    fn read(&mut self, id: u8, len: usize) -> DeviceResult<Vec<u8>> {
        self.gate.check_read(id).map_err(DeviceError::Protocol)?;
        let mut buf = vec![0u8; if self.windows { LONGEST } else { len }];
        buf[0] = id;
        let n = self.io.get_feature_report(&mut buf).map_err(classify)?;
        buf.truncate(n);
        Ok(buf)
    }

    /// The board-wide lighting switch (7.1 step 8); `None` without an answer.
    fn lighting_on(&mut self, wait: Duration) -> Option<bool> {
        let mut buf = [0u8; reports::COMMAND_LEN];
        for _ in 0..DRAIN_MAX {
            if !matches!(self.io.read_timeout(&mut buf, 0), Ok(n) if n > 0) {
                break;
            }
        }
        if let Err(e) = self.send(Out::Command(&reports::SWITCH_QUERY)) {
            tracing::debug!("MSI Mystic Light: lighting-switch query not sent: {e:?}");
            return None;
        }
        let deadline = Instant::now() + wait;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let ms = left.as_micros().div_ceil(1000).min(i32::MAX as u128) as i32;
            let n = self.io.read_timeout(&mut buf, ms).ok()?;
            if let Some(on) = reports::switch_answer(&buf[..n]) {
                return Some(on);
            }
            if Instant::now() >= deadline {
                return None;
            }
        }
    }

    /// The headers with Gen2 devices, as far as the board tells (7.1 step 9). A
    /// read that fails ends the asking.
    fn gen2(&mut self) -> Vec<Header> {
        let mut reads = Vec::new();
        for &h in self.gate.board().headers {
            match self.read(GEN2 + h.record() as u8, reports::GEN2_LEN) {
                Ok(b) => reads.push((h, b)),
                Err(e) => {
                    tracing::debug!("MSI Mystic Light: Gen2 settings of {}: {e}", h.name());
                    break;
                }
            }
        }
        reports::gen2_headers(&reads)
    }
}

/// Which board a matched device is, without any I/O (7.1 steps 1, 3 and 4), or why
/// it is left alone.
fn identify(
    found: &Found<'_>,
    entry: &SupportedDevice,
    dmi: Option<&str>,
) -> Result<Board, String> {
    let ids = (found.vid, found.pid);
    if ids != SHARED || (entry.vid, entry.pid) != (ids.0, Some(ids.1)) {
        return Err(format!(
            "{:04x}:{:04x}: only the boards in Candela's own list are opened, not devices a rule names",
            ids.0, ids.1
        ));
    }
    if found.usage_page != OTHER_PROTOCOL_PAGE {
        return Err(format!(
            "usage page {:04x} isn't an 800-series board's",
            found.usage_page
        ));
    }
    if let Some(why) = remember(found.id, |r| r.refused.clone()) {
        return Err(why);
    }
    let Some(model) = found.serial.and_then(model_from_serial) else {
        return Err(format!(
            "its serial number ({:?}) doesn't start with a model number, so which board it is can't \
             be told; Candela sends it nothing",
            found.serial.unwrap_or("")
        ));
    };
    // Stricter than the older boards: without the BIOS's word nothing is sent.
    let Some((dmi, _)) = dmi
        .filter(|d| model_from_dmi(d) == Some(model))
        .and_then(|d| d.rsplit_once("(MS-"))
    else {
        return Err(format!(
            "the controller says MS-{model:04X}, the BIOS says {:?}: Candela sends it nothing",
            dmi.unwrap_or("")
        ));
    };
    boards::find(model, dmi)
}

/// Whether a report descriptor is an 800-series board's (7.1 step 2). `windows`:
/// also its longest feature report, which the description gives as the sign there.
fn check_reports(desc: &[u8], windows: bool) -> Result<(), String> {
    let fields = descriptor::parse(desc).map_err(|e| format!("its report descriptor: {e}"))?;
    let bytes = |id: u8| {
        let ends = fields
            .iter()
            .filter(|f| f.kind == Kind::Feature && f.report == id)
            .map(|f| f.end());
        ends.max().map_or(0, |bits| 1 + bits.div_ceil(8) as usize)
    };
    for id in [super::reports::SETTINGS, super::reports::FRAME] {
        if bytes(id) != 0 {
            return Err(format!("it declares report {id:02X} of the older boards"));
        }
    }
    for (id, len) in [(SETTINGS, SETTINGS_LEN), (reports::FRAME, FRAME_LEN)] {
        if bytes(id) != len {
            return Err(format!(
                "report {id:02X} has {} bytes, not {len}",
                bytes(id)
            ));
        }
    }
    let longest = (1..=u8::MAX).map(bytes).max().unwrap_or(0);
    if windows && longest != LONGEST {
        return Err(format!(
            "its longest feature report has {longest} bytes, not {LONGEST}"
        ));
    }
    Ok(())
}

/// Reads the settings of an identified board, then which headers it says have Gen2
/// devices (7.1 steps 5 and 9). A wrong answer: nothing more goes to it in this run. A read that fails
/// may be tried again later: it changes nothing.
fn connect<I: HidIo>(
    io: I,
    board: Board,
    meta: Meta,
    windows: bool,
    limits: Limits,
) -> Result<Series800<I>, String> {
    let mut port = Port {
        io,
        gate: Gate::new(board.clone()),
        windows,
    };
    let longest = port.io.feature_report_len();
    port.gate.collection(longest);
    // Every report must fit the collection's longest feature report, or Windows'
    // path would cut it (open question 27).
    if windows && longest.is_none_or(|n| n < FRAME_LEN) {
        return Err(format!(
            "its collection's longest feature report is {}, shorter than the {FRAME_LEN} bytes of \
             its per-LED reports; Candela sends it nothing",
            longest.map_or_else(|| "unknown".to_string(), |n| format!("{n} bytes"))
        ));
    }
    let answer = port
        .read(SETTINGS, SETTINGS_LEN)
        .map_err(|e| format!("the settings read failed ({e}); nothing was sent to the board"))?;
    if reports::read_settings(&answer).is_none() {
        let why = wrong_answer(&answer);
        remember(&meta.id, |r| r.refused = Some(why.clone()));
        return Err(why);
    }
    port.gate.answered();
    let gen2 = port.gen2();

    let mut zones: Vec<ZoneInfo> = board
        .headers
        .iter()
        .map(|h| {
            // How many LEDs hang on a header can't be read: the user sets it.
            ZoneInfo::new(h.name(), 0, ZoneLayout::Linear)
                .resizable(0, HEADER_MAX)
                .with_product(ARGB_CHAIN)
        })
        .collect();
    zones.extend(
        board
            .spots
            .iter()
            .map(|s| ZoneInfo::new(s.name, 1, ZoneLayout::Single)),
    );
    let retrying = remember(&meta.id, |r| r.failed_once);
    Ok(Series800 {
        port,
        info: DeviceInfo {
            id: meta.id,
            name: meta.name,
            vendor: "MSI".into(),
            kind: DeviceKind::Motherboard,
            driver: DRIVER.into(),
            location: meta.location,
            serial: meta.serial,
            firmware: None,
            product: None,
        },
        shown: vec![None; board.headers.len()],
        board,
        zones,
        limits,
        kept: OwnLighting::default(),
        dark: false,
        gen2,
        settings: None,
        broken: false,
        retrying,
    })
}

fn wrong_answer(answer: &[u8]) -> String {
    format!(
        "the board answered the settings read with {} bytes{}, not as an 800-series board does; \
         nothing more is sent to it until Candela restarts",
        answer.len(),
        answer
            .first()
            .map(|b| format!(" starting {b:02X}"))
            .unwrap_or_default()
    )
}

/// The last settings report sent.
struct Sent {
    report: [u8; SETTINGS_LEN],
    counts: Counts,
    at: Instant,
}

/// A driven board on an open controller.
struct Series800<I: HidIo> {
    port: Port<I>,
    board: Board,
    info: DeviceInfo,
    /// The headers, then the one-colour areas.
    zones: Vec<ZoneInfo>,
    limits: Limits,
    kept: OwnLighting,
    /// The board-wide lighting switch was off at the last start.
    dark: bool,
    /// Headers with Gen2 devices.
    gen2: Vec<Header>,
    settings: Option<Sent>,
    /// The LEDs each header shows, to send only changes.
    shown: Vec<Option<Vec<Rgb>>>,
    /// A transfer failed on this handle: nothing more goes out on it.
    broken: bool,
    /// Opened again after a failed write: the first write that works ends that.
    retrying: bool,
}

impl<I: HidIo> Series800<I> {
    fn counts(&self) -> Counts {
        let mut counts = Counts::default();
        for (h, z) in self.board.headers.iter().zip(&self.zones) {
            counts[h.record()] = z.led_count;
        }
        counts
    }

    fn header_leds(&self) -> usize {
        self.counts().iter().sum()
    }

    fn send(&mut self, out: Out<'_>) -> DeviceResult<()> {
        if self.broken {
            return Err(DeviceError::Disconnected);
        }
        let started = Instant::now();
        let result = self.port.send(out);
        if started.elapsed() > self.limits.stall {
            self.stalled();
        }
        match result {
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

    /// A transfer was slow. Large LED counts make some boards stall for seconds.
    fn stalled(&mut self) {
        let leds = self.header_leds();
        let told = remember(&self.info.id, |r| {
            let k = &mut r.series800;
            k.stalls.retain(|t| t.elapsed() < STALL_WINDOW);
            k.stalls.push(Instant::now());
            if k.stalls.len() < STALLS || k.stalled_at.is_some() {
                return false;
            }
            k.stalled_at = Some(leds);
            true
        });
        if told {
            tracing::warn!(
                "{}: the board takes seconds to accept its colours; {leds} LEDs are probably too many for it",
                self.info.name
            );
        }
    }

    /// Nothing more goes out on this handle, so the service opens the board again
    /// (section 8). The second time in a row, the board is given up for this run.
    fn failed(&mut self, e: DeviceError) -> DeviceError {
        self.broken = true;
        let again = remember(&self.info.id, |r| {
            let again = r.failed_once;
            r.failed_once = true;
            if again {
                r.refused = Some(format!(
                    "a transfer failed again after reopening the board ({e}): Candela stopped driving \
                     it until it restarts. The board's own lighting returns once the PC's power is cut"
                ));
            }
            again
        });
        let next = if again {
            "no longer driven"
        } else {
            "opening it again once"
        };
        tracing::warn!("{}: a transfer failed ({e}); {next}", self.info.name);
        DeviceError::Disconnected
    }

    fn held(&self) -> Option<Held> {
        remember(&self.info.id, |r| r.series800.held.clone())
    }

    /// What goes back at stop, from the settings the board holds now (7.1 step 7).
    /// What this run learnt first stays (7.6).
    fn hold(&self, read: &[u8; SETTINGS_LEN]) -> Held {
        if let Some(held) = self.held() {
            return held;
        }
        let id = &self.info.id;
        let held = if reports::left_by_candela(&self.board, read) {
            // A run ended without handing back: its record, if it is whole.
            self.kept
                .kept::<OnDisk>(id)
                .and_then(|own| reports::read_settings(&own))
                .filter(|own| !reports::streamed(own))
                .map_or(Held::Unknown, |own| Held::Own(Box::new(own)))
        } else if reports::streamed(read) {
            Held::Unknown
        } else {
            Held::Own(Box::new(*read))
        };
        match &held {
            Held::Own(own) => self.kept.keep(id, &own.to_vec()),
            Held::Unknown => self.kept.put_back(id),
        }
        remember(id, |r| r.series800.held = Some(held.clone()));
        held
    }

    /// Splits a frame into each header's LEDs and the one-colour areas' colours.
    fn split<'c>(&self, colors: &'c [Rgb]) -> (Vec<&'c [Rgb]>, &'c [Rgb]) {
        let mut rest = colors;
        let headers = self.zones[..self.board.headers.len()]
            .iter()
            .map(|z| {
                let (leds, more) = rest.split_at(z.led_count);
                rest = more;
                leds
            })
            .collect();
        (headers, rest)
    }

    fn show(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        let (headers, spots) = self.split(colors);
        let counts = self.counts();
        let report = reports::settings(&self.board, &counts, spots);
        // A changed colour waits its turn; the frames or the resend that follow
        // bring it.
        let due = self.settings.as_ref().is_none_or(|s| {
            s.counts != counts || (s.report != report && s.at.elapsed() >= self.limits.colours)
        });
        if due {
            self.settings = None;
            self.shown.fill(None);
            self.send(Out::Feature(&report))?;
            self.settings = Some(Sent {
                report,
                counts,
                at: Instant::now(),
            });
        }
        for (i, leds) in headers.into_iter().enumerate() {
            if leds.is_empty() || self.shown[i].as_deref() == Some(leds) {
                continue;
            }
            self.shown[i] = None;
            self.send(Out::Feature(&reports::frame(self.board.headers[i], leds)))?;
            self.shown[i] = Some(leds.to_vec());
        }
        Ok(())
    }

    /// Sends the board's own lighting back (7.5, 13 G5); nothing when it isn't known.
    fn hand_back(&mut self) -> DeviceResult<()> {
        if let Some(Held::Own(own)) = self.held() {
            self.port.gate.own(Some(*own));
            self.send(Out::Feature(&own[..]))?;
            self.kept.put_back(&self.info.id);
            remember(&self.info.id, |r| r.series800.held = None);
        }
        self.settings = None;
        self.shown.fill(None);
        Ok(())
    }
}

impl<I: HidIo> Device for Series800<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        let caps = Capabilities::live(MAX_FPS).with_note(
            "Set each header's LED count. MSI rates a JARGB_V2 header for 180 LEDs and 3 A. With \
             more than 128 LEDs on all headers together, some boards stall for seconds.",
        );
        if self.held() == Some(Held::Unknown) {
            return caps.with_note(
                "Another program had set the lighting when Candela took the board, so its own \
                 lighting isn't known: the last colours stay until the PC's power is cut.",
            );
        }
        caps
    }

    /// The LED count only says how many colours go out. No more than 128 on all
    /// headers: above that some boards stall for seconds.
    fn lend_ports(&self) -> Result<usize, String> {
        Ok(LENT_LEDS)
    }

    fn set_zone_size(&mut self, zone: usize, led_count: usize) -> DeviceResult<()> {
        let Some(z) = self.zones.get_mut(zone) else {
            return Err(DeviceError::Unsupported(format!("no zone {zone}")));
        };
        if z.resizable.is_none() {
            return Err(DeviceError::Unsupported("zone is not resizable".into()));
        }
        if led_count > HEADER_MAX {
            return Err(DeviceError::Unsupported(format!(
                "{} takes at most {HEADER_MAX} LEDs",
                z.name
            )));
        }
        z.led_count = led_count;
        let leds = self.header_leds();
        remember(&self.info.id, |r| {
            let k = &mut r.series800;
            if k.stalled_at.is_some_and(|at| leds < at) {
                k.stalled_at = None;
                k.stalls.clear();
            }
        });
        Ok(())
    }

    fn start(&mut self) -> DeviceResult<()> {
        if self.broken {
            return Err(DeviceError::Disconnected);
        }
        // A read that fails ends this handle, so the service opens the board again,
        // but isn't one of the two failures that give it up.
        let answer = self.port.read(SETTINGS, SETTINGS_LEN).map_err(|e| {
            self.broken = true;
            tracing::warn!("{}: the settings read failed ({e})", self.info.name);
            DeviceError::Disconnected
        })?;
        let Some(read) = reports::read_settings(&answer) else {
            self.broken = true;
            let why = wrong_answer(&answer);
            tracing::error!("{}: {why}", self.info.name);
            remember(&self.info.id, |r| r.refused = Some(why));
            return Err(DeviceError::Disconnected);
        };
        self.hold(&read);
        self.dark = self.port.lighting_on(self.limits.reply) == Some(false);
        self.settings = None;
        // Until the first frame the headers would show whatever the board holds.
        self.show(&vec![Rgb::BLACK; self.total_leds()])
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        let total = self.total_leds();
        if colors.len() != total {
            return Err(DeviceError::Protocol(format!(
                "frame has {} colours, expected {total}",
                colors.len()
            )));
        }
        self.show(colors)
    }

    /// Once after the last change, which also brings a colour that waited its turn.
    /// The board keeps its lighting without a keepalive (7.4).
    fn resend(&self) -> Resend {
        Resend {
            every: None,
            ..Resend::DEFAULT
        }
    }

    /// The headers' LEDs only: the settings go out again just for a changed colour.
    fn forget_shown(&mut self) {
        self.shown.fill(None);
    }

    fn warning(&self) -> Option<String> {
        if self.dark {
            return Some(
                "The board's lighting is switched off. Turn Mystic Light on in MSI Center.".into(),
            );
        }
        if let Some(leds) = remember(&self.info.id, |r| r.series800.stalled_at) {
            return Some(format!("The board stalls with {leds} LEDs. Set fewer on its headers."));
        }
        // Read when Candela took the board: changing it is a setting the board keeps.
        let gen2: Vec<&str> = self.gen2.iter().map(|h| h.name()).collect();
        (!gen2.is_empty()).then(|| {
            format!(
                "{} {} Gen2 devices and may not follow Candela.",
                gen2.join(", "),
                if gen2.len() == 1 { "has" } else { "have" }
            )
        })
    }

    fn detection(&self) -> Detection {
        Detection::GUIDED
    }

    /// Its own lighting goes back before a shutdown or restart whatever the user
    /// chose: the controller keeps running on standby power (7.5).
    fn sleep_lighting(&self) -> SleepLighting {
        SleepLighting::none(
            "Before the PC shuts down or restarts, the board always gets its own lighting back.",
        )
        .with_effect(OWN_LIGHTING, "Its own lighting")
    }

    fn show_sleep(&mut self, show: &SleepShow<'_>) -> DeviceResult<()> {
        match *show {
            SleepShow::Effect(OWN_LIGHTING) if self.held() == Some(Held::Unknown) => Err(
                DeviceError::Unsupported("its own lighting isn't known".into()),
            ),
            SleepShow::Effect(OWN_LIGHTING) => self.hand_back(),
            _ => Err(DeviceError::Unsupported("only its own lighting".into())),
        }
    }

    fn stop(&mut self) -> DeviceResult<()> {
        // After a failed transfer the reopened board hands back.
        if self.broken {
            return Ok(());
        }
        self.hand_back()
    }
}

/// Opens one matched board (7.1).
pub(super) fn open(
    api: &HidApi,
    info: &hidapi::DeviceInfo,
    entry: &'static SupportedDevice,
) -> Opened {
    let device = open_board(api, info, entry).map(|d| {
        // Parts on the headers: the shared channel setup, each header's LED count
        // set by `set_zone_size` with its limit (nothing else is sent).
        WithParts::wrap(Box::new(d), Ports::resizable())
    });
    (device, Vec::new())
}

fn open_board(
    api: &HidApi,
    info: &hidapi::DeviceInfo,
    entry: &'static SupportedDevice,
) -> Result<Series800<hid_util::HidHandle>, String> {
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
    let board = identify(&found, entry, board_name().as_deref())?;
    let io = hid_util::open_device(api, info)?;
    let mut desc = vec![0u8; DESCRIPTOR_MAX];
    io.get_report_descriptor(&mut desc)
        .map_err(|e| format!("reading its report descriptor failed: {e}"))
        .and_then(|n| check_reports(&desc[..n], cfg!(windows)))
        .map_err(|e| format!("not an 800-series board ({e}); Candela sends it nothing"))?;
    let meta = Meta {
        name: format!("MSI {}", board.name),
        location: info.path().to_string_lossy().into_owned(),
        serial: serial.map(String::from),
        id,
    };
    let mut device = connect(io, board, meta, cfg!(windows), Limits::REAL)?;
    device.kept = OwnLighting::service();
    Ok(device)
}
