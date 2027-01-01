//! ASUS ROG and TUF mice (Aura mouse protocol, wired and through 2.4 GHz receivers).
//!
//! The mice before the Harpe II (the Gladius, Chakram, Pugio, Strix Impact, Keris,
//! Spatha X, Harpe Ace and TUF M3 and M5 families) are in [`older`], with live
//! colours and nothing that is saved. The rest of this file is the Harpe II: the ROG Harpe II Extreme Edition 20 and the Harpe II Ace, wired and
//! through their SpeedNova receiver (0b05:1ad0, shared by both; the product string
//! tells them apart). Both have one RGB LED.
//!
//! # Protocol
//!
//! Sources: libratbag's ASUS driver (MIT; framing, command ids, the receiver's report
//! id) and the documented behaviour of G-Helper and OpenRGB (GPL, read only; no code
//! copied). Requests are 64-byte payloads:
//!
//! | Payload | Meaning |
//! |---|---|
//! | `12 00` | version; the reply echoes `12 00` |
//! | `12 03 i` | read LED `i`: `12 03 xx xx mode bright R G B xx dir random speed` |
//! | `51 28 zone 00 mode bright R G B dir random speed` | set an effect, RAM only |
//! | `50 03` | save to the mouse's memory: only after a settings change the user makes, with the mouse's own lighting on it, never Candela's colour |
//! | `51 29 n 00 offset RGB…` | per-LED colours, only on some models: not used |
//!
//! # Mouse settings
//!
//! The mouse keeps its DPI stages, polling rate and the rest itself. They are read
//! when its Mouse menu opens ([`Device::refresh`]) and written only when the user
//! changes one, followed by `50 03` so the mouse keeps the change, as Armoury Crate
//! and G-Helper do; nothing is written when Candela starts. The battery (`12 07`) is
//! also asked for after the first colour since `start` and then once a minute, after a
//! colour while the mouse is awake, as the older mice's driver does.
//!
//! `50 03` takes no argument and stores the whole working state of the active
//! profile, lighting included (`docs/protocols/asus-save-semantics.md`, question 2),
//! so a save while Candela's live colour is on the mouse would make that colour the
//! mouse's own. The driver therefore remembers the mouse's own lighting (`12 03 00`)
//! before Candela's first colour, and while a live colour may be on the mouse a
//! setting goes out as that description's section 7 gives it: the own lighting put
//! back (`51 28 03 00` + the eight bytes read), the setting, `50 03`, each waiting for
//! its echo, then the live colour again. When the own lighting couldn't be read
//! before the first colour, nothing safe can be put back: the setting goes out
//! without `50 03` and lasts until the mouse loses power, which the Mouse menu says
//! ([`UNSAVED_NOTE`]). A read after Candela's colours would return Candela's colour,
//! so it never replaces the one taken before. The own lighting is also kept on disk
//! ([`crate::own_lighting`]) from the first colour until a stop put it back: after a
//! crash the mouse may still show Candela's static colour, so a read that could be
//! that colour isn't taken for the mouse's own (`judge`). An echo only says that the
//! mouse got a request, so the lighting put back is read again before it counts as
//! back, and so before `50 03`. Profile switches (`50 02`) and the
//! other `51` writes are not on the allow-list ([`check_request`]), which every
//! request passes, and `50 03` passes it only inside that sequence.
//!
//! A profile may set DPI, polling rate and motion sync for now
//! ([`Device::set_option_for_now`]): the same writes without `50 03`, which the mouse
//! forgets when it loses power (`docs/protocols/asus-save-semantics.md`, question 1).
//! `saving` stays off on that path, so the allow-list would refuse a `50 03` there.
//! The next save would store such a value with the rest, so before a setting is
//! changed for good the service sets the mouse's own values again.
//!
//! The commands, from
//! G-Helper's model data for these mice (GPL, read only; no code copied):
//!
//! | Payload | Meaning |
//! |---|---|
//! | `12 04 00` | reply: polling rate index at 12 (low 3 bits), angle snapping at 16, angle tuning (i16 LE) at 18 |
//! | `12 04 02` | reply: DPI stage `i` at `4 + 4i` (X, u16 LE), Y at `6 + 4i` |
//! | `12 04 03` | reply: DPI stage colours, RGB at `4 + 3i` |
//! | `12 04 04` | reply: motion sync at 4 |
//! | `12 06` | reply: lift-off distance at 7 (0 low, 1 high) |
//! | `12 07` | reply: battery % at 4, sleep timer at 5, low-battery warning % at 6, charging at 9 |
//! | `51 31 i 00 lo hi R G B` | DPI of stage `i` (0..=3) with its colour |
//! | `51 31 04 00 n` / `06` / `0B` / `12` | polling rate index / angle snapping / angle tuning (i16 LE) / motion sync |
//! | `51 35 FF 00 FF d` | lift-off distance (also resets the surface calibration) |
//! | `51 37 00 00 t 00 w` | sleep timer `t` (0..=4: 1, 2, 3, 5, 10 minutes; `FF` never) and warning `w` % |
//!
//! DPI values are stored as `dpi / step - 1`, with a step of 1 on the Extreme
//! Edition 20 (100 to 65,000 DPI) and 50 on the Ace (100 to 42,000). Polling rates
//! are indices 0..=6 for 125 to 8000 Hz. Motion sync doesn't work at 8000 Hz.
//!
//! Zones are 0 logo, 1 scroll wheel, 2 underglow, 3 all; this driver writes zone 3,
//! so the single LED is reached whatever its zone number. Brightness is 0..=100 on
//! these models. Live colours are static-effect writes (`51 28 03 00 00 …`) without a
//! save, which is how G-Helper streams Aura Sync colours. A reply `FF AA` means the
//! request was rejected or, through a receiver, that the mouse is asleep or off; an
//! all-zero reply means the same.
//!
//! Wired, the vendor interface is 0 and reports carry no report id: writes are `00` +
//! 64 bytes. Through the receiver, interface 2 is used with report id `03` and a
//! 64-byte report, so the payload shrinks to 63 bytes (libratbag and G-Helper agree).
//!
//! What is confirmed for the Harpe II Extreme Edition 20 and what is guessed:
//! - receiver 0x1ad0, interface 2 (collection 3 on Windows), report id 3: used by
//!   G-Helper for this exact model;
//! - `51 28` to zone 3 as a live colour, `12 03` layout: G-Helper on the Harpe II Ace
//!   (same receiver and firmware family), libratbag and OpenRGB on older models;
//! - wired 0x1d7a on interface 0 without report id: guessed from the Harpe II Ace
//!   (0x1c69), which G-Helper drives that way;
//! - 0x1d7c: the id the mouse reports behind the receiver; matched here as a
//!   receiver in case it ever enumerates on USB (guess);
//! - on Windows, where every top-level collection of the receiver's interface 2 is a
//!   device of its own, the lighting collection is matched by its place in the path
//!   (`mi_02&col03`), as G-Helper finds it for this model.
//!
//! # Layout
//!
//! The Extreme Edition 20's LED lights the 20th-anniversary logo under the clear palm
//! shell; the Ace's lights its scroll wheel. Both are drawn on a top view of the
//! mouse (see [`candela_core::products::asus::harpe2`]).

mod models;
mod older;

use crate::SupportedDevice;
use crate::hid_util::{self, HidIo, classify};
use crate::own_lighting::OwnLighting;
use candela_core::device::Battery;
use candela_core::products::asus::harpe2::{HarpeIi, Mouse};
use candela_core::products::{Drawing, Model as BuiltModel, ProductModel};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceOption, DeviceResult,
    OPTION_GROUP_MOUSE, Resend, Rgb, ZoneInfo,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use candela_core::sleep::{self, SleepLighting, SleepShow};
use hidapi::HidApi;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "asus_rog_mouse";

const PID_HARPE2_EXTREME_WIRED: u16 = 0x1D7A;
const PID_HARPE2_ACE_WIRED: u16 = 0x1C69;
const PID_SPEEDNOVA_RECEIVER: u16 = 0x1AD0;
const PID_HARPE2_EXTREME_BEHIND_RECEIVER: u16 = 0x1D7C;

/// The receiver's lighting collection on interface 2 (G-Helper's `mi_02&col03`). Only
/// Windows splits an interface into collections; on Linux the whole interface is one
/// hidraw node, so the interface number is enough.
const RECEIVER_COLLECTION: u8 = 3;

const fn wired(pid: u16, name: &'static str) -> SupportedDevice {
    SupportedDevice {
        driver: DRIVER,
        vendor: "ASUS",
        name,
        vid: 0x0B05,
        pid: Some(pid),
        interface: Some(0),
        usage_page: None,
        usage: None,
        collection: None,
        experimental: true,
    }
}

const fn receiver(pid: u16, name: &'static str) -> SupportedDevice {
    SupportedDevice {
        driver: DRIVER,
        vendor: "ASUS",
        name,
        vid: 0x0B05,
        pid: Some(pid),
        interface: Some(2),
        usage_page: None,
        usage: None,
        collection: Some(RECEIVER_COLLECTION),
        experimental: true,
    }
}

/// The Harpe II mice.
const HARPE_II: [SupportedDevice; 4] = [
    wired(
        PID_HARPE2_EXTREME_WIRED,
        "ROG Harpe II Extreme Edition 20 (wired)",
    ),
    wired(PID_HARPE2_ACE_WIRED, "ROG Harpe II Ace (wired)"),
    receiver(PID_SPEEDNOVA_RECEIVER, "ROG Harpe II (SpeedNova receiver)"),
    receiver(
        PID_HARPE2_EXTREME_BEHIND_RECEIVER,
        "ROG Harpe II Extreme Edition 20 (receiver)",
    ),
];

/// Devices handled by this driver.
pub const SUPPORTED: &[SupportedDevice] = &{
    let mut out = [HARPE_II[0]; HARPE_II.len() + older::SUPPORTED.len()];
    let mut i = 0;
    while i < out.len() {
        out[i] = if i < HARPE_II.len() {
            HARPE_II[i]
        } else {
            older::SUPPORTED[i - HARPE_II.len()]
        };
        i += 1;
    }
    out
};

/// Wired: report id 0 (not sent on the wire) plus a 64-byte payload.
const WIRED_LEN: usize = 65;
/// Receiver: report id 3 plus a 63-byte payload.
const RECEIVER_LEN: usize = 64;
const RECEIVER_REPORT_ID: u8 = 0x03;

const CMD_GET: u8 = 0x12;
const GET_VERSION: u8 = 0x00;
const GET_LED: u8 = 0x03;
const CMD_SET: u8 = 0x51;
const SET_LED: u8 = 0x28;
const ZONE_ALL: u8 = 0x03;
const MODE_STATIC: u8 = 0x00;

const QUERY_TIMEOUT_WIRED: Duration = Duration::from_millis(100);
/// G-Helper waits this long for replies relayed by a receiver.
const QUERY_TIMEOUT_RECEIVER: Duration = Duration::from_millis(300);
const ACK_TIMEOUT: Duration = Duration::from_millis(50);
/// Reads per exchange before giving up on a chatty interface.
const MAX_READS: usize = 32;

const WIRED_FPS: f32 = 30.0;
/// Modest on the radio: one packet per update, and the battery pays for each.
const RECEIVER_FPS: f32 = 15.0;
/// Shortest gap between two packets, whatever calls the driver.
const MIN_GAP_WIRED: Duration = Duration::from_millis(10);
const MIN_GAP_RECEIVER: Duration = Duration::from_millis(40);
/// Wireless: resend now and then, so a mouse that woke up with its own effect gets
/// the live colour back even when the scene is static.
const RECEIVER_KEEPALIVE: Duration = Duration::from_secs(10);
/// Retry delays while the mouse behind the receiver does not answer.
const FIRST_BACKOFF: Duration = Duration::from_secs(1);
const MAX_BACKOFF: Duration = Duration::from_secs(8);
/// Unacknowledged colour packets before the mouse counts as asleep.
const MISSED_ACKS_BEFORE_SLEEP: u8 = 3;
/// How often the battery is asked for while the colours go out.
const BATTERY_EVERY: Duration = Duration::from_secs(60);

const OPTION_BRIGHTNESS: &str = "brightness";
const DEFAULT_BRIGHTNESS: u8 = 100;

// The settings the mouse keeps itself (see the module docs).
const GET_SETTINGS: u8 = 0x04;
const BLOCK_MAIN: u8 = 0x00;
const BLOCK_DPI: u8 = 0x02;
const BLOCK_DPI_COLORS: u8 = 0x03;
const BLOCK_MOTION_SYNC: u8 = 0x04;
const GET_LIFT_OFF: u8 = 0x06;
const GET_BATTERY: u8 = 0x07;
const SET_SETTING: u8 = 0x31;
const FIELD_POLLING: u8 = 0x04;
const FIELD_ANGLE_SNAPPING: u8 = 0x06;
const FIELD_ANGLE_TUNING: u8 = 0x0B;
const FIELD_MOTION_SYNC: u8 = 0x12;
const SET_LIFT_OFF: u8 = 0x35;
const SET_ENERGY: u8 = 0x37;
const CMD_PROFILE: u8 = 0x50;
const PROFILE_SAVE: u8 = 0x03;

/// Said in the help of every Mouse menu setting while a change can't be saved on
/// the mouse (see the module docs). The website's Mouse tab looks for "lasts until
/// the mouse loses power" in it to say so above the settings.
const UNSAVED_NOTE: &str = "Not saved on the mouse for now: Candela couldn't read the mouse's \
    own lighting before showing its colours, and saving would keep Candela's colour as the \
    mouse's own. A change here lasts until the mouse loses power.";

const DPI_STAGES: usize = 4;
const DPI_MIN: u32 = 100;
/// ASUS's stages out of the box, for "reset".
const DEFAULT_DPI: [u32; DPI_STAGES] = [400, 800, 1600, 3200];
const POLLING_HZ: [u32; 7] = [125, 250, 500, 1000, 2000, 4000, 8000];
/// The polling rate index at which motion sync is unavailable.
const POLLING_8000: u8 = 6;
const SLEEP_AFTER: [(u8, &str); 6] = [
    (0, "1 minute"),
    (1, "2 minutes"),
    (2, "3 minutes"),
    (3, "5 minutes"),
    (4, "10 minutes"),
    (0xFF, "Never"),
];
const LIFT_OFF: [&str; 2] = ["Low", "High"];
const ANGLE_TUNING: (f64, f64) = (-20.0, 20.0);

const OPT_DPI: [&str; DPI_STAGES] = ["dpi_1", "dpi_2", "dpi_3", "dpi_4"];
const OPT_POLLING: &str = "polling_rate";
const OPT_LIFT_OFF: &str = "lift_off";
const OPT_ANGLE_SNAPPING: &str = "angle_snapping";
const OPT_ANGLE_TUNING: &str = "angle_tuning";
const OPT_MOTION_SYNC: &str = "motion_sync";
const OPT_SLEEP: &str = "sleep_after";
const OPT_LOW_BATTERY: &str = "low_battery_warning";

const NOT_ANSWERING: &str = "the mouse did not answer; if it is wireless it may be asleep: \
    move it and try again";

/// How the mouse is reached.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Link {
    Wired,
    Receiver,
}

/// Whether the mouse behind a receiver answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Presence {
    Awake {
        missed_acks: u8,
    },
    Asleep {
        next_probe: Instant,
        backoff: Duration,
    },
}

/// A reply to one request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reply {
    /// The payload of the matching reply.
    Data([u8; 64]),
    /// `FF AA`: rejected, or the mouse behind the receiver is asleep.
    Rejected,
    /// All zeros: no data from the mouse.
    Empty,
}

/// The mouse's own lighting of its first LED, as read with `12 03 00`: mode,
/// brightness, R, G, B, direction, random flag, speed.
type Lighting = [u8; 8];

/// Kept on disk while Candela's colour may be on a mouse ([`crate::own_lighting`]),
/// one per model: a mouse has another id on its cable than through its receiver.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Kept {
    /// The device it was read from.
    id: String,
    /// The mouse's own lighting, if it was known.
    own: Option<Lighting>,
    /// The colour the last stop left on the mouse; `None` while Candela runs, so also
    /// after a crash: then any static colour may be Candela's.
    left: Option<Lighting>,
}

/// The settings the mouse keeps itself, as last read; `None` until read.
#[derive(Clone, Debug, Default, PartialEq)]
struct Settings {
    dpi: Option<[u32; DPI_STAGES]>,
    /// Each stage's indicator colour, sent back unchanged when its DPI changes.
    dpi_colors: Option<[[u8; 3]; DPI_STAGES]>,
    /// Index into [`POLLING_HZ`].
    polling: Option<u8>,
    angle_snapping: Option<bool>,
    angle_tuning: Option<i16>,
    motion_sync: Option<bool>,
    /// Index into [`LIFT_OFF`].
    lift_off: Option<u8>,
    /// A code of [`SLEEP_AFTER`].
    sleep_after: Option<u8>,
    low_battery: Option<u8>,
    /// Battery percent and whether it charges.
    battery: Option<(u8, bool)>,
}

/// Time source; tests swap in a manual clock.
#[derive(Clone, Default)]
struct Clock(Option<Arc<Mutex<Instant>>>);

impl Clock {
    fn now(&self) -> Instant {
        match &self.0 {
            Some(t) => *t.lock().unwrap_or_else(|e| e.into_inner()),
            None => Instant::now(),
        }
    }

    fn is_manual(&self) -> bool {
        self.0.is_some()
    }
}

/// Facts about the opened interface, gathered by [`open`].
struct Meta {
    id: String,
    location: String,
    serial: Option<String>,
    pid: u16,
    product: String,
}

/// An ASUS ROG mouse with one RGB LED.
struct RogMouse<I: HidIo> {
    io: I,
    info: DeviceInfo,
    /// The mouse's shape and its LED's place on it.
    built: BuiltModel,
    link: Link,
    /// The Extreme Edition 20 (1-DPI steps up to 65,000) rather than the Ace.
    extreme: bool,
    /// What the mouse keeps itself, as last read.
    settings: Settings,
    /// Why the last settings request got no data, for the error message.
    last_miss: Option<String>,
    brightness: u8,
    /// Colour of the latest frame.
    color: Option<Rgb>,
    /// The mouse's own lighting, read before the first live colour.
    restore: Option<Lighting>,
    /// A colour packet may have changed the LED since `start`.
    changed: bool,
    /// Candela's colour may be in the mouse's working state: a colour packet went
    /// out, and the own lighting hasn't been put back with an echo since. A `50 03`
    /// now would store that colour.
    colour_on_mouse: bool,
    /// Set only around the `50 03` of a settings change (see [`check_request`]).
    saving: bool,
    /// Where the own lighting is kept for the next start ([`Kept`]).
    kept: OwnLighting,
    /// It was kept since `start` or the last stop.
    kept_now: bool,
    presence: Presence,
    /// How often it was found awake after it hadn't answered ([`Device::times_back`]).
    woken: u32,
    /// When the battery is asked for next; `None`: after the next colour.
    next_battery: Option<Instant>,
    /// Requests are logged at debug level: they repeat by themselves.
    quiet: bool,
    last_tx: Option<Instant>,
    clock: Clock,
}

impl<I: HidIo> RogMouse<I> {
    fn new(io: I, meta: Meta) -> DeviceResult<Self> {
        let extreme = meta.product.to_ascii_uppercase().contains("EXTREME");
        let (model, link) = match meta.pid {
            PID_HARPE2_EXTREME_WIRED => ("ROG Harpe II Extreme Edition 20", Link::Wired),
            PID_HARPE2_ACE_WIRED => ("ROG Harpe II Ace", Link::Wired),
            PID_HARPE2_EXTREME_BEHIND_RECEIVER => {
                ("ROG Harpe II Extreme Edition 20", Link::Receiver)
            }
            _ if extreme => ("ROG Harpe II Extreme Edition 20", Link::Receiver),
            _ => ("ROG Harpe II Ace", Link::Receiver),
        };
        let built = HarpeIi {
            mouse: if model.contains("Extreme") {
                Mouse::ExtremeEdition20
            } else {
                Mouse::Ace
            },
        }
        .model();
        let suffix = match link {
            Link::Wired => "wired",
            Link::Receiver => "wireless",
        };
        let mut mouse = RogMouse {
            io,
            info: DeviceInfo {
                id: meta.id,
                name: format!("ASUS {model} ({suffix})"),
                vendor: "ASUS".into(),
                kind: DeviceKind::Mouse,
                driver: DRIVER.into(),
                location: meta.location,
                serial: meta.serial,
                firmware: None,
                product: Some(built.drawing.product.id.clone()),
            },
            built,
            link,
            extreme: model.contains("Extreme"),
            settings: Settings::default(),
            last_miss: None,
            brightness: DEFAULT_BRIGHTNESS,
            color: None,
            restore: None,
            changed: false,
            colour_on_mouse: false,
            saving: false,
            kept: OwnLighting::default(),
            kept_now: false,
            presence: Presence::Awake { missed_acks: 0 },
            woken: 0,
            next_battery: None,
            quiet: false,
            last_tx: None,
            clock: Clock::default(),
        };
        mouse.probe()?;
        Ok(mouse)
    }

    /// Reads the version. A wired mouse must answer; behind a receiver the mouse may
    /// be asleep, so silence is fine there.
    fn probe(&mut self) -> DeviceResult<()> {
        for _ in 0..2 {
            match self.exchange(&[CMD_GET, GET_VERSION], self.query_timeout())? {
                Some(Reply::Data(p)) => {
                    self.info.firmware = version(&p, self.link);
                    return Ok(());
                }
                Some(Reply::Rejected | Reply::Empty) => return Ok(()),
                None => {}
            }
        }
        match self.link {
            Link::Receiver => Ok(()),
            Link::Wired => Err(DeviceError::Protocol(
                "no reply to the version request (12 00); this interface may not be the \
                 mouse's vendor interface"
                    .into(),
            )),
        }
    }

    fn query_timeout(&self) -> Duration {
        match self.link {
            Link::Wired => QUERY_TIMEOUT_WIRED,
            Link::Receiver => QUERY_TIMEOUT_RECEIVER,
        }
    }

    /// Sends one payload, keeping the minimum gap between packets. Only requests on
    /// the allow-list go out ([`check_request`]); a save only inside a settings
    /// change, and never while Candela's colour may be on the mouse.
    fn write(&mut self, payload: &[u8]) -> DeviceResult<()> {
        check_request(payload, self.saving && !self.colour_on_mouse)
            .map_err(DeviceError::Protocol)?;
        let gap = match self.link {
            Link::Wired => MIN_GAP_WIRED,
            Link::Receiver => MIN_GAP_RECEIVER,
        };
        if let Some(last) = self.last_tx {
            let since = self.clock.now().saturating_duration_since(last);
            if since < gap && !self.clock.is_manual() {
                std::thread::sleep(gap - since);
            }
        }
        let mut buf = [0u8; WIRED_LEN];
        let len = match self.link {
            Link::Wired => WIRED_LEN,
            Link::Receiver => {
                buf[0] = RECEIVER_REPORT_ID;
                RECEIVER_LEN
            }
        };
        let n = payload.len().min(len - 1);
        buf[1..1 + n].copy_from_slice(&payload[..n]);
        let r = self.io.write(&buf[..len]).map(|_| ()).map_err(classify);
        self.last_tx = Some(self.clock.now());
        r
    }

    /// Writes `payload` and waits up to `timeout` for its reply (matched on the first
    /// two bytes). `Ok(None)`: sent, but nothing came back in time.
    fn exchange(&mut self, payload: &[u8], timeout: Duration) -> DeviceResult<Option<Reply>> {
        self.exchange_matching(payload, 2, timeout)
    }

    /// [`Self::exchange`], matching the reply on its first `matching` bytes (three for
    /// the settings blocks `12 04 n`, whose replies differ only in the third).
    fn exchange_matching(
        &mut self,
        payload: &[u8],
        matching: usize,
        timeout: Duration,
    ) -> DeviceResult<Option<Reply>> {
        let matching = matching.clamp(1, payload.len());
        self.write(payload)?;
        let deadline = Instant::now() + timeout;
        let mut buf = [0u8; WIRED_LEN];
        for _ in 0..MAX_READS {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            buf.fill(0);
            let n = match self.io.read_timeout(&mut buf, timeout_ms(left)) {
                Ok(n) => n,
                Err(DeviceError::Timeout) => break,
                Err(e) => return Err(classify(e)),
            };
            let report = &buf[..n.min(buf.len())];
            let data = match self.link {
                Link::Wired => report,
                // Other collections of the receiver share the Linux hidraw node.
                Link::Receiver => match report.split_first() {
                    Some((&RECEIVER_REPORT_ID, rest)) => rest,
                    _ => continue,
                },
            };
            if data.len() < 3 {
                continue;
            }
            if data[..2] == [0xFF, 0xAA] {
                return Ok(Some(Reply::Rejected));
            }
            if data[..3] == [0, 0, 0] {
                return Ok(Some(Reply::Empty));
            }
            if data.len() >= matching && data[..matching] == payload[..matching] {
                let mut p = [0u8; 64];
                p[..data.len().min(64)].copy_from_slice(&data[..data.len().min(64)]);
                return Ok(Some(Reply::Data(p)));
            }
        }
        Ok(None)
    }

    /// Reads the mouse's own lighting of its first LED.
    fn read_lighting(&mut self) -> DeviceResult<Option<Lighting>> {
        let timeout = self.query_timeout();
        Ok(match self.exchange(&[CMD_GET, GET_LED, 0x00], timeout)? {
            Some(Reply::Data(p)) => Some([p[4], p[5], p[6], p[7], p[8], p[10], p[11], p[12]]),
            _ => None,
        })
    }

    fn kept_key(&self) -> String {
        format!("{DRIVER}/{}", if self.extreme { "extreme" } else { "ace" })
    }

    /// Takes the lighting read before the first colour (`None`: it couldn't be read)
    /// as the mouse's own, unless it may be Candela's colour of a session that ended
    /// without putting the own lighting back. Then the one kept is used, or, when that
    /// is unknown or of another connection, none: nothing is saved ([`Self::unsaved`]).
    fn judge(&mut self, read: Option<Lighting>) {
        self.restore = read;
        let Some(kept) = self.kept.kept::<Kept>(&self.kept_key()) else {
            return;
        };
        let own = read.is_some_and(|l| {
            l[0] != MODE_STATIC
                || kept.own.is_some_and(|own| same_lighting(own, l))
                || kept.left.is_some_and(|left| !same_lighting(left, l))
        });
        if own {
            return;
        }
        self.restore = kept.own.filter(|_| kept.id == self.info.id);
        self.colour_on_mouse = true;
        self.changed = true;
        tracing::info!(
            "{}: the mouse may still show Candela's colour from before; its own lighting is {}",
            self.info.name,
            if self.restore.is_some() { "the one kept then" } else { "unknown" }
        );
    }

    /// Keeps the mouse's own lighting on disk, once, before a colour goes out.
    fn keep_own(&mut self) {
        if std::mem::replace(&mut self.kept_now, true) {
            return;
        }
        let key = self.kept_key();
        let kept = match self.kept.kept::<Kept>(&key) {
            // Unknown here: what is known through the other connection stays.
            Some(k) if self.restore.is_none() => Kept { left: None, ..k },
            _ => Kept { id: self.info.id.clone(), own: self.restore, left: None },
        };
        self.kept.keep(&key, &kept);
    }

    /// After a stop: the own lighting is back and needs no keeping, or `left` is what
    /// the mouse still shows.
    fn keep_stopped(&mut self, left: Option<Lighting>) {
        if !std::mem::replace(&mut self.kept_now, false) && self.colour_on_mouse {
            return;
        }
        let key = self.kept_key();
        let Some(kept) = self.kept.kept::<Kept>(&key) else {
            return;
        };
        if self.colour_on_mouse {
            self.kept.keep(&key, &Kept { left, ..kept });
        } else if kept.id == self.info.id {
            self.kept.put_back(&key);
        }
    }

    /// Empties the input queue: a late echo of a colour must not pass for the reply to
    /// the next request.
    fn drain(&mut self) -> DeviceResult<()> {
        let mut buf = [0u8; WIRED_LEN];
        for _ in 0..MAX_READS {
            match self.io.read_timeout(&mut buf, 0) {
                Ok(0) | Err(DeviceError::Timeout) => break,
                Ok(_) => {}
                Err(e) => return Err(classify(e)),
            }
        }
        Ok(())
    }

    /// Handles an I/O error on the colour path: only a vanished interface is fatal for a
    /// receiver; anything else means the mouse can't be reached right now.
    fn io_failure(&mut self, e: DeviceError) -> DeviceResult<()> {
        match (self.link, e) {
            (_, DeviceError::Disconnected) => Err(DeviceError::Disconnected),
            (Link::Receiver, e) => {
                self.sleeping(&e.to_string());
                Ok(())
            }
            (Link::Wired, e) => Err(e),
        }
    }

    fn sleeping(&mut self, reason: &str) {
        let backoff = match self.presence {
            Presence::Asleep { backoff, .. } => (backoff * 2).min(MAX_BACKOFF),
            Presence::Awake { .. } => {
                tracing::info!(
                    "{}: mouse not answering ({reason}); it is probably asleep or off, \
                     colours resume when it wakes",
                    self.info.name
                );
                FIRST_BACKOFF
            }
        };
        self.presence = Presence::Asleep {
            next_probe: self.clock.now() + backoff,
            backoff,
        };
    }

    fn woke(&mut self) {
        if matches!(self.presence, Presence::Asleep { .. }) {
            tracing::info!("{}: mouse answers again", self.info.name);
            self.woken = self.woken.wrapping_add(1);
        }
        self.presence = Presence::Awake { missed_acks: 0 };
    }

    fn missed_ack(&mut self) {
        match &mut self.presence {
            Presence::Awake { missed_acks } if *missed_acks + 1 < MISSED_ACKS_BEFORE_SLEEP => {
                *missed_acks += 1;
            }
            _ => self.sleeping("no acknowledgement"),
        }
    }

    /// Sends the current colour, unless the mouse is asleep and not due for a retry.
    fn push(&mut self) -> DeviceResult<()> {
        let Some(c) = self.color else {
            return Ok(());
        };
        if let Presence::Asleep { next_probe, .. } = self.presence
            && self.clock.now() < next_probe
        {
            return Ok(());
        }
        if self.restore.is_none() && !self.changed && !self.colour_on_mouse {
            // Remember the mouse's own effect before the first colour replaces it
            // (after one, the read would return Candela's colour).
            match self.read_lighting() {
                Ok(Some(l)) => {
                    self.judge(Some(l));
                    self.woke();
                }
                Ok(None) if self.link == Link::Receiver => {
                    self.sleeping("no reply to the lighting read");
                    return Ok(());
                }
                Ok(None) => self.judge(None),
                Err(e) => return self.io_failure(e),
            }
        }
        self.keep_own();
        let packet = [
            CMD_SET,
            SET_LED,
            ZONE_ALL,
            0x00,
            MODE_STATIC,
            self.brightness,
            c.r,
            c.g,
            c.b,
            0,
            0,
            0,
        ];
        // Whatever the reply, the colour may now be in the mouse's working state.
        self.colour_on_mouse = true;
        let pushed = self.push_packet(&packet);
        if pushed.is_ok() && self.presence == (Presence::Awake { missed_acks: 0 }) {
            return self.read_battery();
        }
        pushed
    }

    /// Sends a colour packet and judges the mouse's presence by its reply.
    fn push_packet(&mut self, packet: &[u8]) -> DeviceResult<()> {
        match self.exchange(packet, ACK_TIMEOUT) {
            Ok(Some(Reply::Data(_))) => {
                self.changed = true;
                self.woke();
                Ok(())
            }
            Ok(Some(Reply::Rejected)) if self.link == Link::Wired => Err(DeviceError::Protocol(
                "the mouse rejected the lighting command (FF AA)".into(),
            )),
            Ok(Some(Reply::Rejected | Reply::Empty)) if self.link == Link::Receiver => {
                self.sleeping("the receiver reports the mouse unreachable");
                Ok(())
            }
            Ok(_) => {
                // Sent but not acknowledged: a wired mouse got it; a receiver may not have.
                self.changed = true;
                if self.link == Link::Receiver {
                    self.missed_ack();
                }
                Ok(())
            }
            Err(e) => self.io_failure(e),
        }
    }

    /// Asks for the battery when it is due. A mouse that doesn't answer keeps the last
    /// level; whether it sleeps is for the colours to find out.
    fn read_battery(&mut self) -> DeviceResult<()> {
        let now = self.clock.now();
        if self.next_battery.is_some_and(|t| now < t) {
            return Ok(());
        }
        self.next_battery = Some(now + BATTERY_EVERY);
        match self.exchange(&[CMD_GET, GET_BATTERY], self.query_timeout()) {
            Ok(Some(Reply::Data(p))) => {
                self.settings.battery = Some((p[4].min(100), p[9] > 0));
                Ok(())
            }
            Ok(_) => Ok(()),
            Err(e) => self.io_failure(e),
        }
    }

    /// DPI limit and step of this mouse.
    fn dpi_spec(&self) -> (u32, u32) {
        if self.extreme { (65_000, 1) } else { (42_000, 50) }
    }

    /// Asks for one block of settings, twice at most; the payload of the matching
    /// reply, or `None` when the mouse doesn't answer.
    fn query(&mut self, request: &[u8], matching: usize) -> DeviceResult<Option<[u8; 64]>> {
        let asked = hex(request);
        for _ in 0..2 {
            match self.exchange_matching(request, matching, self.query_timeout())? {
                Some(Reply::Data(p)) => {
                    // User-initiated and rare: keep the raw reply for diagnosing.
                    if self.quiet {
                        tracing::debug!("{}: {asked} -> {}", self.info.name, hex(&p[..24]));
                    } else {
                        tracing::info!("{}: {asked} -> {}", self.info.name, hex(&p[..24]));
                    }
                    return Ok(Some(p));
                }
                Some(Reply::Rejected) => {
                    self.note_miss(format!("{asked}: refused (FF AA)"));
                    return Ok(None);
                }
                Some(Reply::Empty) => {
                    self.note_miss(format!("{asked}: an empty reply"));
                    return Ok(None);
                }
                None => {}
            }
        }
        self.note_miss(format!(
            "{asked}: no reply within {} ms",
            self.query_timeout().as_millis()
        ));
        Ok(None)
    }

    fn note_miss(&mut self, what: String) {
        if self.quiet {
            tracing::debug!("{}: {what}", self.info.name);
        } else {
            tracing::info!("{}: {what}", self.info.name);
        }
        self.last_miss = Some(what);
    }

    /// Reads every setting the mouse keeps. Fails when the mouse doesn't answer the
    /// first request; blocks it doesn't answer later stay unknown.
    fn read_settings(&mut self) -> DeviceResult<()> {
        self.last_miss = None;
        let Some(main) = self.query(&[CMD_GET, GET_SETTINGS, BLOCK_MAIN], 3)? else {
            let why = self.last_miss.clone().unwrap_or_default();
            return Err(DeviceError::Protocol(format!("{NOT_ANSWERING} ({why})")));
        };
        let mut s = Settings {
            polling: polling_of(&main),
            angle_snapping: Some(main[16] == 1),
            angle_tuning: Some(i16::from_le_bytes([main[18], main[19]])),
            ..Settings::default()
        };
        if let Some(p) = self.query(&[CMD_GET, GET_SETTINGS, BLOCK_DPI], 3)? {
            s.dpi = Some(self.dpi_of(&p));
        }
        if let Some(p) = self.query(&[CMD_GET, GET_SETTINGS, BLOCK_DPI_COLORS], 3)? {
            s.dpi_colors = Some(std::array::from_fn(|i| {
                [p[4 + 3 * i], p[5 + 3 * i], p[6 + 3 * i]]
            }));
        }
        if let Some(p) = self.query(&[CMD_GET, GET_SETTINGS, BLOCK_MOTION_SYNC], 3)? {
            s.motion_sync = Some(p[4] == 1);
        }
        if let Some(p) = self.query(&[CMD_GET, GET_LIFT_OFF], 2)? {
            s.lift_off = Some(p[7].min(1));
        }
        if let Some(p) = self.query(&[CMD_GET, GET_BATTERY], 2)? {
            s.battery = Some((p[4].min(100), p[9] > 0));
            s.sleep_after = SLEEP_AFTER.iter().any(|(c, _)| *c == p[5]).then_some(p[5]);
            s.low_battery = Some(p[6]);
        }
        self.settings = s;
        Ok(())
    }

    /// The stages' DPI in the reply to `12 04 02`.
    fn dpi_of(&self, p: &[u8; 64]) -> [u32; DPI_STAGES] {
        let step = self.dpi_spec().1;
        std::array::from_fn(|i| (u32::from(u16::from_le_bytes([p[4 + 4 * i], p[5 + 4 * i]])) + 1) * step)
    }

    /// Reads the settings that can be set for now: DPI, polling rate, motion sync. A
    /// block that isn't answered fails the whole: what was read before may be old.
    fn read_for_now(&mut self) -> DeviceResult<()> {
        self.last_miss = None;
        for block in [BLOCK_MAIN, BLOCK_DPI, BLOCK_MOTION_SYNC] {
            let Some(p) = self.query(&[CMD_GET, GET_SETTINGS, block], 3)? else {
                let why = self.last_miss.clone().unwrap_or_default();
                return Err(DeviceError::Protocol(format!("{NOT_ANSWERING} ({why})")));
            };
            match block {
                BLOCK_MAIN => self.settings.polling = polling_of(&p),
                BLOCK_DPI => self.settings.dpi = Some(self.dpi_of(&p)),
                _ => self.settings.motion_sync = Some(p[4] == 1),
            }
        }
        Ok(())
    }

    /// Sends one request of a settings change and waits for its echo; echoes still
    /// queued from before don't count.
    fn confirmed(&mut self, request: &[u8]) -> DeviceResult<()> {
        self.drain()?;
        match self.exchange(request, self.query_timeout())? {
            Some(Reply::Data(_)) => Ok(()),
            Some(Reply::Rejected) if self.link == Link::Wired => Err(DeviceError::Protocol(
                "the mouse refused the setting (FF AA)".into(),
            )),
            _ => Err(DeviceError::Protocol(NOT_ANSWERING.into())),
        }
    }

    /// `50 03`, the only way it goes out: the allow-list lets it through while
    /// `saving` is set and no colour of Candela's may be on the mouse.
    fn save(&mut self) -> DeviceResult<()> {
        self.saving = true;
        let r = self.confirmed(&[CMD_PROFILE, PROFILE_SAVE]);
        self.saving = false;
        r
    }

    /// Whether a settings change can't be saved now: Candela's colour may be on the
    /// mouse and its own lighting, to put back first, is unknown.
    fn unsaved(&self) -> bool {
        self.colour_on_mouse && self.restore.is_none()
    }

    /// Sends one settings command and has the mouse keep it (`50 03`) without
    /// keeping Candela's colour (asus-save-semantics.md section 7):
    ///
    /// - no colour of Candela's on the mouse: the setting, then `50 03`;
    /// - otherwise, with the own lighting read before the first colour: that lighting
    ///   put back, the setting, `50 03`, each after the echo of the one before, then
    ///   the live colour again (also when a step failed);
    /// - otherwise ([`Self::unsaved`]): the setting alone, kept until the mouse loses
    ///   power.
    ///
    /// With `keep` off (set for now) the setting alone goes out, whatever the mouse
    /// shows: without a `50 03` the lighting doesn't matter.
    fn send_setting(&mut self, packet: &[u8], keep: bool) -> DeviceResult<()> {
        if !keep {
            return self.confirmed(packet);
        }
        if !self.colour_on_mouse {
            self.confirmed(packet)?;
            return self.save();
        }
        let Some(own) = self.restore else {
            self.confirmed(packet)?;
            tracing::info!(
                "{}: setting sent without a save (the mouse's own lighting is unknown, so a \
                 save would keep Candela's colour); it lasts until the mouse loses power",
                self.info.name
            );
            return Ok(());
        };
        let result = self.put_back(own).and_then(|()| {
            self.confirmed(packet)?;
            self.save()
        });
        // The live colour again, as the next frame would send it.
        if self.color.is_some() {
            if let Presence::Asleep { .. } = self.presence {
                self.presence = Presence::Awake { missed_acks: 0 };
            }
            if let Err(e) = self.push() {
                tracing::debug!("{}: live colour after a setting: {e}", self.info.name);
            }
        }
        result
    }

    /// Puts the mouse's own lighting back (`51 28 03 00` + the eight bytes read), waits
    /// for the echo and reads it again; only then is Candela's colour off the mouse.
    fn put_back(&mut self, own: Lighting) -> DeviceResult<()> {
        self.confirmed(&own_lighting_packet(own))?;
        self.drain()?;
        if !self.read_lighting()?.is_some_and(|now| same_lighting(own, now)) {
            return Err(DeviceError::Protocol(NOT_ANSWERING.into()));
        }
        self.colour_on_mouse = false;
        Ok(())
    }

    /// The settings the mouse keeps, as options of its Mouse menu. Three kinds can be
    /// set for now: DPI, polling rate, and motion sync because 8000 Hz turns that off.
    /// Not the lift-off distance, whose write also resets the surface calibration, and
    /// not what belongs to the hand or the battery rather than to a game.
    fn setting_options(&self) -> Vec<DeviceOption> {
        let s = &self.settings;
        let (max, step) = self.dpi_spec();
        let unsaved = self.unsaved();
        let mouse = |mut o: DeviceOption, value: Option<Value>| {
            if unsaved {
                o.help = format!("{} {UNSAVED_NOTE}", o.help);
            }
            o.in_group(OPTION_GROUP_MOUSE).on_device(value)
        };
        let mut v: Vec<DeviceOption> = (0..DPI_STAGES)
            .map(|i| {
                mouse(
                    DeviceOption::number(
                        OPT_DPI[i],
                        format!("DPI stage {}", i + 1),
                        "Sensitivity of this stage; the button behind the wheel steps \
                         through the stages.",
                        (f64::from(DPI_MIN), f64::from(max), f64::from(step)),
                        "DPI",
                        0.0,
                        f64::from(DEFAULT_DPI[i]),
                    ),
                    s.dpi.map(|d| json!(d[i])),
                )
                .for_now()
            })
            .collect();
        let polling: Vec<String> = POLLING_HZ.iter().map(|hz| format!("{hz} Hz")).collect();
        let polling: Vec<&str> = polling.iter().map(String::as_str).collect();
        v.push(mouse(
            DeviceOption::choice(
                OPT_POLLING,
                "Polling rate",
                "How often the mouse reports its movement. 4000 and 8000 Hz cost CPU time \
                 and battery; 1000 Hz is plenty for most games.",
                &polling,
                "1000 Hz",
                "1000 Hz",
            ),
            s.polling.map(|i| json!(polling[usize::from(i)])),
        )
        .for_now());
        v.push(mouse(
            DeviceOption::choice(
                OPT_LIFT_OFF,
                "Lift-off distance",
                "How high the mouse can be lifted before it stops tracking. Changing it also \
                 resets the surface calibration.",
                &LIFT_OFF,
                "Low",
                "Low",
            ),
            s.lift_off.map(|i| json!(LIFT_OFF[usize::from(i)])),
        ));
        v.push(mouse(
            DeviceOption::boolean(
                OPT_MOTION_SYNC,
                "Motion sync",
                "Lines the sensor's readings up with the polling for steadier tracking, at \
                 about a millisecond of extra delay. Not available at 8000 Hz.",
                false,
                false,
            ),
            s.motion_sync.map(|b| json!(b)),
        )
        .for_now());
        v.push(mouse(
            DeviceOption::boolean(
                OPT_ANGLE_SNAPPING,
                "Angle snapping",
                "Straightens slightly wobbly horizontal and vertical lines. Most players \
                 leave it off.",
                false,
                false,
            ),
            s.angle_snapping.map(|b| json!(b)),
        ));
        v.push(mouse(
            DeviceOption::number(
                OPT_ANGLE_TUNING,
                "Angle tuning",
                "Turns the sensor's axes to match a tilted grip.",
                (ANGLE_TUNING.0, ANGLE_TUNING.1, 1.0),
                "°",
                0.0,
                0.0,
            ),
            s.angle_tuning.map(|a| json!(a)),
        ));
        let sleep: Vec<&str> = SLEEP_AFTER.iter().map(|(_, l)| *l).collect();
        v.push(mouse(
            DeviceOption::choice(
                OPT_SLEEP,
                "Sleep after",
                "How long the wireless mouse waits without moving before it sleeps.",
                &sleep,
                "10 minutes",
                "10 minutes",
            ),
            s.sleep_after
                .and_then(|c| SLEEP_AFTER.iter().find(|(x, _)| *x == c))
                .map(|(_, l)| json!(l)),
        ));
        v.push(mouse(
            DeviceOption::number(
                OPT_LOW_BATTERY,
                "Low battery warning",
                "Battery level at which the mouse warns with its LED (0 turns the warning off).",
                (0.0, 50.0, 10.0),
                "%",
                0.0,
                20.0,
            ),
            s.low_battery.map(|w| json!(w)),
        ));
        v
    }

    /// Changes one setting the mouse keeps: checks it, sends it, and has the mouse keep
    /// it, or with `keep` off sets it for now ([`Device::set_option_for_now`]).
    fn set_mouse_setting(&mut self, key: &str, value: &Value, keep: bool) -> DeviceResult<()> {
        let option = self
            .setting_options()
            .into_iter()
            .find(|o| o.key == key)
            .ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?;
        if !keep && !option.for_now {
            return Err(DeviceError::Unsupported(format!("{key} can't be set for now")));
        }
        let v = option.check(value)?;
        if self.settings.polling.is_none() {
            self.read_settings()?;
        }
        let s = self.settings.clone();
        let unknown = |what: &str| {
            DeviceError::Protocol(format!("the mouse's {what} could not be read; try again"))
        };
        let number = v.as_f64().unwrap_or_default();
        let choice = v.as_str().unwrap_or_default().to_string();
        if let Some(i) = OPT_DPI.iter().position(|k| *k == key) {
            let (max, step) = self.dpi_spec();
            let dpi = ((number / f64::from(step)).round() as u32 * step).clamp(DPI_MIN, max);
            let colors = s.dpi_colors.ok_or_else(|| unknown("DPI stage colours"))?;
            let raw = u16::try_from(dpi / step - 1).unwrap_or(u16::MAX).to_le_bytes();
            let [r, g, b] = colors[i];
            self.send_setting(&[CMD_SET, SET_SETTING, i as u8, 0x00, raw[0], raw[1], r, g, b], keep)?;
            let mut dpis = s.dpi.unwrap_or(DEFAULT_DPI);
            dpis[i] = dpi;
            self.settings.dpi = Some(dpis);
            return Ok(());
        }
        match key {
            OPT_POLLING => {
                let i = POLLING_HZ
                    .iter()
                    .position(|hz| format!("{hz} Hz") == choice)
                    .ok_or_else(|| DeviceError::Unsupported(format!("invalid value {v} for {key}")))?
                    as u8;
                self.send_setting(&[CMD_SET, SET_SETTING, FIELD_POLLING, 0x00, i], keep)?;
                self.settings.polling = Some(i);
                if i == POLLING_8000 {
                    // The mouse drops motion sync at 8000 Hz: read what it did.
                    if let Some(p) = self.query(&[CMD_GET, GET_SETTINGS, BLOCK_MOTION_SYNC], 3)? {
                        self.settings.motion_sync = Some(p[4] == 1);
                    }
                }
            }
            OPT_LIFT_OFF => {
                let i = LIFT_OFF.iter().position(|l| *l == choice).unwrap_or(0) as u8;
                self.send_setting(&[CMD_SET, SET_LIFT_OFF, 0xFF, 0x00, 0xFF, i], keep)?;
                self.settings.lift_off = Some(i);
            }
            OPT_MOTION_SYNC => {
                let on = v.as_bool().unwrap_or(false);
                if on && s.polling == Some(POLLING_8000) {
                    return Err(DeviceError::Unsupported(
                        "motion sync doesn't work at 8000 Hz: lower the polling rate first".into(),
                    ));
                }
                self.send_setting(&[CMD_SET, SET_SETTING, FIELD_MOTION_SYNC, 0x00, u8::from(on)], keep)?;
                self.settings.motion_sync = Some(on);
            }
            OPT_ANGLE_SNAPPING => {
                let on = v.as_bool().unwrap_or(false);
                self.send_setting(&[CMD_SET, SET_SETTING, FIELD_ANGLE_SNAPPING, 0x00, u8::from(on)], keep)?;
                self.settings.angle_snapping = Some(on);
            }
            OPT_ANGLE_TUNING => {
                let a = number.round().clamp(ANGLE_TUNING.0, ANGLE_TUNING.1) as i16;
                let b = a.to_le_bytes();
                self.send_setting(&[CMD_SET, SET_SETTING, FIELD_ANGLE_TUNING, 0x00, b[0], b[1]], keep)?;
                self.settings.angle_tuning = Some(a);
            }
            OPT_SLEEP | OPT_LOW_BATTERY => {
                let mut sleep = s.sleep_after.ok_or_else(|| unknown("sleep timer"))?;
                let mut warn = s.low_battery.ok_or_else(|| unknown("battery warning"))?;
                if key == OPT_SLEEP {
                    sleep = SLEEP_AFTER
                        .iter()
                        .find(|(_, l)| *l == choice)
                        .map_or(sleep, |(c, _)| *c);
                } else {
                    warn = ((number / 10.0).round() * 10.0).clamp(0.0, 50.0) as u8;
                }
                self.send_setting(&[CMD_SET, SET_ENERGY, 0x00, 0x00, sleep, 0x00, warn], keep)?;
                self.settings.sleep_after = Some(sleep);
                self.settings.low_battery = Some(warn);
            }
            _ => return Err(DeviceError::Unsupported(format!("no option {key}"))),
        }
        Ok(())
    }

    fn brightness_option(&self) -> DeviceOption {
        DeviceOption::number(
            OPTION_BRIGHTNESS,
            "LED brightness",
            "Brightness sent with every colour, on top of the colour itself. Lower values \
             save battery when the mouse is wireless.",
            (0.0, 100.0, 1.0),
            "%",
            f64::from(self.brightness),
            f64::from(DEFAULT_BRIGHTNESS),
        )
    }
}

impl<I: HidIo> Device for RogMouse<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.built.zones
    }

    fn drawing(&self) -> Option<Drawing> {
        Some(self.built.drawing.clone())
    }

    fn capabilities(&self) -> Capabilities {
        let fps = match self.link {
            Link::Wired => WIRED_FPS,
            Link::Receiver => RECEIVER_FPS,
        };
        // The battery is reported by `battery()`, not as a note.
        let caps = Capabilities::live(fps).with_note(
            "Colours are sent as the mouse's static effect and never saved to its flash; the \
             mouse's own effect comes back when Candela stops.",
        );
        match self.link {
            Link::Wired => caps,
            Link::Receiver => caps.with_keepalive(RECEIVER_KEEPALIVE).with_note(
                "Wireless: at most 15 updates per second to spare radio time and battery. \
                 While the mouse sleeps or is off, updates pause and resume when it wakes.",
            ),
        }
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.presence = Presence::Awake { missed_acks: 0 };
        self.color = None;
        self.kept_now = false;
        self.next_battery = None;
        if self.colour_on_mouse {
            // The last stop's own lighting wasn't echoed: Candela's colour may still
            // be on the mouse, so a read now would return it. Keep the own lighting
            // read before (or none), and put it back at the next stop.
            self.changed = true;
            return Ok(());
        }
        self.restore = None;
        self.changed = false;
        match self.read_lighting() {
            Ok(Some(l)) => self.judge(Some(l)),
            Ok(None) if self.link == Link::Receiver => {
                self.sleeping("no reply to the lighting read")
            }
            Ok(None) => tracing::warn!(
                "{}: could not read the mouse's own lighting; it will not be restored",
                self.info.name
            ),
            Err(e) => self.io_failure(e)?,
        }
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        let [c] = colors else {
            return Err(DeviceError::Protocol(format!(
                "frame has {} colours, expected 1",
                colors.len()
            )));
        };
        self.color = Some(*c);
        self.push()
    }

    fn keepalive(&mut self) -> DeviceResult<()> {
        self.push()
    }

    /// Through the receiver every write costs battery and radio time.
    fn resend(&self) -> Resend {
        match self.link {
            Link::Wired => Resend::DEFAULT,
            Link::Receiver => Resend::SLOW,
        }
    }

    fn options(&self) -> Vec<DeviceOption> {
        let mut v = vec![self.brightness_option()];
        v.extend(self.setting_options());
        v
    }

    fn set_option(&mut self, key: &str, value: &serde_json::Value) -> DeviceResult<()> {
        if key != OPTION_BRIGHTNESS {
            return self.set_mouse_setting(key, value, true);
        }
        let v = self.brightness_option().check(value)?;
        self.brightness = v.as_f64().unwrap_or(100.0).round().clamp(0.0, 100.0) as u8;
        Ok(())
    }

    fn set_option_for_now(&mut self, key: &str, value: &serde_json::Value) -> DeviceResult<()> {
        self.set_mouse_setting(key, value, false)
    }

    fn refresh(&mut self) -> DeviceResult<()> {
        self.read_settings()
    }

    fn refresh_for_now(&mut self) -> DeviceResult<()> {
        // The first time everything: a change needs the stages' colours too.
        if self.settings.polling.is_none() || self.settings.dpi_colors.is_none() {
            return self.read_settings();
        }
        self.quiet = true;
        let r = self.read_for_now();
        self.quiet = false;
        r
    }

    fn times_back(&self) -> u32 {
        self.woken
    }

    /// One mouse of a model is assumed, as for its own lighting ([`Kept`]): nothing
    /// tells the one on the cable from the one behind the receiver.
    fn itself(&self) -> String {
        self.kept_key()
    }

    /// None while the mouse sleeps or is off, so an old level isn't shown or warned
    /// about as today's; it comes back with the mouse.
    fn battery(&self) -> Option<Battery> {
        if matches!(self.presence, Presence::Asleep { .. }) {
            return None;
        }
        self.settings
            .battery
            .map(|(percent, charging)| Battery { percent, charging })
    }

    fn sleep_lighting(&self) -> SleepLighting {
        let choices = SleepLighting::off_and_dim().with_effect("own", "Its own lighting");
        match self.link {
            Link::Wired => choices,
            Link::Receiver => choices.with_note(
                "Wireless: once the mouse has slept itself, it wakes with its own lighting.",
            ),
        }
    }

    fn show_sleep(&mut self, show: &SleepShow<'_>) -> DeviceResult<()> {
        match *show {
            // The effect read at `start`, put back as `stop` does (RAM only).
            SleepShow::Effect("own") => self.stop(),
            _ => sleep::show_as_frames(self, show),
        }
    }

    fn stop(&mut self) -> DeviceResult<()> {
        let left = self.color.take().map(|c| [MODE_STATIC, self.brightness, c.r, c.g, c.b, 0, 0, 0]);
        let restore = self.restore.filter(|_| self.changed);
        self.changed = false;
        let result = match restore.map(|own| self.put_back(own)) {
            Some(Err(DeviceError::Disconnected)) => Err(DeviceError::Disconnected),
            Some(Err(e)) if self.link == Link::Receiver || matches!(e, DeviceError::Protocol(_)) => {
                tracing::debug!(
                    "{}: could not restore the mouse's effect: {e}",
                    self.info.name
                );
                Ok(())
            }
            Some(r) => r,
            None => Ok(()),
        };
        self.keep_stopped(left);
        result
    }
}

/// The polling rate in the reply to `12 04 00`, an index into [`POLLING_HZ`].
fn polling_of(main: &[u8; 64]) -> Option<u8> {
    Some(main[12] & 0x07).filter(|i| usize::from(*i) < POLLING_HZ.len())
}

/// Whether `now`, read back, is the lighting `own`: mode and brightness, and for a
/// static effect its colour (the mouse may report an effect of its own with the
/// colour it shows at the moment).
fn same_lighting(own: Lighting, now: Lighting) -> bool {
    let bytes = if own[0] == MODE_STATIC { 5 } else { 2 };
    own[..bytes] == now[..bytes]
}

/// A version string from the `12 00` reply, the way OpenRGB prints it (wired: bytes
/// 4..7, through a receiver: bytes 13..16, newest first). Unverified for this model.
fn version(p: &[u8; 64], link: Link) -> Option<String> {
    let at = match link {
        Link::Wired => 4,
        Link::Receiver => 13,
    };
    let v = &p[at..at + 3];
    (v != [0, 0, 0]).then(|| format!("{:X}.{:02X}.{:02X}", v[2], v[1], v[0]))
}

/// The mouse's own lighting put back: `51 28 03 00` + mode, brightness, R, G, B,
/// direction, random flag, speed as read with `12 03 00` (RAM only).
fn own_lighting_packet(l: Lighting) -> [u8; 12] {
    [
        CMD_SET, SET_LED, ZONE_ALL, 0x00, l[0], l[1], l[2], l[3], l[4], l[5], l[6], l[7],
    ]
}

/// The allow-list every request passes before it is framed: the requests in the
/// shapes this driver builds them (module docs), zeros after them, and nothing
/// else. `50 03` only when `save` is set (inside a settings change, with no colour
/// of Candela's on the mouse). Refused, because they are not here: profile switches
/// (`50 02 p`) and every other `50`, the per-LED colours `51 29`, buttons and the
/// other `51` writes (`51 21`, `51 44`, …), lighting of a single zone, and any
/// command byte besides `12`, `51` and `50`.
fn check_request(payload: &[u8], save: bool) -> Result<(), String> {
    let refused = |why: &str| format!("not on the allow-list ({why}): {}", hex(payload));
    if payload.len() > 64 {
        return Err(refused("longer than a request"));
    }
    let mut p = [0u8; 64];
    p[..payload.len()].copy_from_slice(payload);
    // Bytes from `from` on must be zero.
    let zeros = |from: usize| p[from..].iter().all(|&b| b == 0);
    let ok = match (p[0], p[1]) {
        (CMD_GET, GET_VERSION | GET_LIFT_OFF | GET_BATTERY) => zeros(2),
        (CMD_GET, GET_LED) => zeros(2),
        (CMD_GET, GET_SETTINGS) => {
            [BLOCK_MAIN, BLOCK_DPI, BLOCK_DPI_COLORS, BLOCK_MOTION_SYNC].contains(&p[2]) && zeros(3)
        }
        (CMD_SET, SET_LED) => p[2] == ZONE_ALL && p[3] == 0 && zeros(12),
        (CMD_SET, SET_SETTING) => {
            p[3] == 0
                && match p[2] {
                    0..=3 => zeros(9),
                    FIELD_POLLING | FIELD_ANGLE_SNAPPING | FIELD_MOTION_SYNC => zeros(5),
                    FIELD_ANGLE_TUNING => zeros(6),
                    _ => false,
                }
        }
        (CMD_SET, SET_LIFT_OFF) => p[2..5] == [0xFF, 0x00, 0xFF] && p[5] <= 1 && zeros(6),
        (CMD_SET, SET_ENERGY) => p[2] == 0 && p[3] == 0 && p[5] == 0 && zeros(7),
        (CMD_PROFILE, PROFILE_SAVE) if zeros(2) => {
            if !save {
                return Err(refused(
                    "50 03 goes out only after a setting, with the mouse's own lighting on it",
                ));
            }
            true
        }
        _ => {
            return Err(refused(
                "only 12, the 51 writes of lighting and settings, and 50 03 go out; profile \
                 switches and other writes never do",
            ));
        }
    };
    if ok {
        Ok(())
    } else {
        Err(refused("not in a shape this driver sends"))
    }
}

/// Bytes as space-separated hex, for the log.
fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn timeout_ms(d: Duration) -> i32 {
    d.as_millis().clamp(1, i32::MAX as u128) as i32
}

/// Opens one matched HID interface.
pub fn open(
    api: &HidApi,
    info: &hidapi::DeviceInfo,
    entry: &'static SupportedDevice,
) -> Result<Box<dyn Device>, String> {
    if let Some(pid) = entry.pid.filter(|&p| older::drives(p)) {
        return older::open(api, info, pid);
    }
    let dev = hid_util::open_device(api, info)?;
    let meta = Meta {
        id: hid_util::device_id(DRIVER, info),
        location: info.path().to_string_lossy().into_owned(),
        serial: info
            .serial_number()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from),
        // The entry's id decides the model (receiver or wired): a device rule opens a
        // new id as the device it names.
        pid: entry.pid.unwrap_or(info.product_id()),
        product: info.product_string().unwrap_or_default().to_string(),
    };
    RogMouse::new(dev, meta)
        .map(|mut d| {
            d.kept = OwnLighting::service();
            Box::new(d) as Box<dyn Device>
        })
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hid_util::MockIo;
    use serde_json::json;
    use std::collections::VecDeque;

    /// A [`MockIo`] whose writes can be made to fail, with replies that were in the
    /// queue already (`stale`) before those to the next requests.
    #[derive(Clone, Default)]
    struct FlakyIo {
        mock: MockIo,
        stale: Arc<Mutex<VecDeque<Vec<u8>>>>,
        write_errors: Arc<Mutex<VecDeque<String>>>,
    }

    impl FlakyIo {
        fn fail_next_write(&self, msg: &str) {
            self.write_errors.lock().unwrap().push_back(msg.into());
        }
    }

    impl HidIo for FlakyIo {
        fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
            if let Some(msg) = self.write_errors.lock().unwrap().pop_front() {
                return Err(DeviceError::Io(msg));
            }
            self.mock.write(data)
        }
        fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize> {
            if let Some(r) = self.stale.lock().unwrap().pop_front() {
                buf[..r.len()].copy_from_slice(&r);
                return Ok(r.len());
            }
            if timeout_ms == 0 {
                return Err(DeviceError::Timeout);
            }
            self.mock.read_timeout(buf, timeout_ms)
        }
        fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
            self.mock.send_feature_report(data)
        }
        fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
            self.mock.get_feature_report(buf)
        }
    }

    fn meta(pid: u16, product: &str) -> Meta {
        Meta {
            id: "asus_rog_mouse:test".into(),
            location: "/dev/hidraw-test".into(),
            serial: None,
            pid,
            product: product.into(),
        }
    }

    /// A reply as the interface delivers it.
    fn reply(link: Link, payload: &[u8]) -> Vec<u8> {
        match link {
            Link::Wired => {
                let mut r = vec![0u8; 64];
                r[..payload.len()].copy_from_slice(payload);
                r
            }
            Link::Receiver => {
                let mut r = vec![0u8; 64];
                r[0] = RECEIVER_REPORT_ID;
                r[1..1 + payload.len()].copy_from_slice(payload);
                r
            }
        }
    }

    /// A write as the driver must produce it.
    fn sent(link: Link, payload: &[u8]) -> Vec<u8> {
        match link {
            Link::Wired => {
                let mut w = vec![0u8; 65];
                w[1..1 + payload.len()].copy_from_slice(payload);
                w
            }
            Link::Receiver => {
                let mut w = vec![0u8; 64];
                w[0] = RECEIVER_REPORT_ID;
                w[1..1 + payload.len()].copy_from_slice(payload);
                w
            }
        }
    }

    /// The mouse's own effect: breathing (1), brightness 80, orange, speed 7.
    const OWN: [u8; 13] = [0x12, 0x03, 0x00, 0x00, 0x01, 80, 255, 128, 0, 0, 0, 0, 7];

    fn version_reply(link: Link) -> Vec<u8> {
        let mut p = [0u8; 20];
        p[..2].copy_from_slice(&[0x12, 0x00]);
        p[4..7].copy_from_slice(&[0x03, 0x02, 0x01]);
        p[13..16].copy_from_slice(&[0x06, 0x05, 0x04]);
        reply(link, &p)
    }

    fn open_mouse(pid: u16, product: &str) -> (RogMouse<FlakyIo>, FlakyIo, Arc<Mutex<Instant>>) {
        let io = FlakyIo::default();
        let link = if pid == PID_SPEEDNOVA_RECEIVER {
            Link::Receiver
        } else {
            Link::Wired
        };
        io.mock.push_reply(version_reply(link));
        let mut mouse = RogMouse::new(io.clone(), meta(pid, product)).unwrap();
        let now = Arc::new(Mutex::new(Instant::now()));
        mouse.clock = Clock(Some(Arc::clone(&now)));
        io.mock.clear();
        (mouse, io, now)
    }

    fn advance(clock: &Arc<Mutex<Instant>>, by: Duration) {
        *clock.lock().unwrap() += by;
    }

    /// The settings blocks of a Harpe II Extreme Edition 20, in the order they are read:
    /// 1000 Hz, no angle snapping, angle tuning -3°, stages 400/800/1600/3200 with
    /// colours `[10i, 20, 30]`, motion sync on, high lift-off, 76 % and charging, sleep
    /// after 5 minutes, warning at 20 %.
    fn settings_replies(link: Link) -> Vec<Vec<u8>> {
        let mut main = [0u8; 24];
        main[..3].copy_from_slice(&[0x12, 0x04, 0x00]);
        main[12] = 3;
        main[18..20].copy_from_slice(&(-3i16).to_le_bytes());
        let mut dpi = [0u8; 24];
        dpi[..3].copy_from_slice(&[0x12, 0x04, 0x02]);
        for (i, d) in [400u16, 800, 1600, 3200].into_iter().enumerate() {
            let raw = (d - 1).to_le_bytes();
            dpi[4 + 4 * i..6 + 4 * i].copy_from_slice(&raw);
            dpi[6 + 4 * i..8 + 4 * i].copy_from_slice(&raw);
        }
        let mut colors = [0u8; 20];
        colors[..3].copy_from_slice(&[0x12, 0x04, 0x03]);
        for i in 0..4 {
            colors[4 + 3 * i..7 + 3 * i].copy_from_slice(&[10 * i as u8, 20, 30]);
        }
        let motion = [0x12, 0x04, 0x04, 0x00, 0x01];
        let lift_off = [0x12, 0x06, 0, 0, 0, 0, 0, 1];
        let battery = [0x12, 0x07, 0, 0, 76, 3, 20, 0, 0, 1];
        [&main[..], &dpi, &colors, &motion, &lift_off, &battery]
            .iter()
            .map(|p| reply(link, p))
            .collect()
    }

    fn value_of(m: &RogMouse<FlakyIo>, key: &str) -> Value {
        m.options().into_iter().find(|o| o.key == key).unwrap().value
    }

    #[test]
    fn mouse_settings_are_read_when_asked_never_when_opened() {
        let (mut m, io, _) = open_mouse(PID_SPEEDNOVA_RECEIVER, "ROG HARPE II EXTREME EDITION 20");
        let opts = m.options();
        let mouse: Vec<&DeviceOption> = opts.iter().filter(|o| o.group.as_deref() == Some("mouse")).collect();
        assert_eq!(mouse.len(), 11);
        assert!(mouse.iter().all(|o| o.on_device && o.value.is_null()), "unknown until read");
        assert!(!opts[0].on_device, "the LED brightness is Candela's own");
        assert!(io.mock.writes().is_empty(), "nothing is read or written when opened");

        for r in settings_replies(Link::Receiver) {
            io.mock.push_reply(r);
        }
        m.refresh().unwrap();
        assert_eq!(value_of(&m, "dpi_2"), json!(800));
        assert_eq!(value_of(&m, "dpi_4"), json!(3200));
        assert_eq!(value_of(&m, "polling_rate"), json!("1000 Hz"));
        assert_eq!(value_of(&m, "lift_off"), json!("High"));
        assert_eq!(value_of(&m, "motion_sync"), json!(true));
        assert_eq!(value_of(&m, "angle_snapping"), json!(false));
        assert_eq!(value_of(&m, "angle_tuning"), json!(-3));
        assert_eq!(value_of(&m, "sleep_after"), json!("5 minutes"));
        assert_eq!(value_of(&m, "low_battery_warning"), json!(20));
        assert_eq!(m.battery(), Some(Battery { percent: 76, charging: true }));
        assert!(!m.capabilities().notes.iter().any(|n| n.contains("Battery")), "a field, not a note");
        let writes = io.mock.writes();
        assert_eq!(writes.len(), 6, "six reads");
        assert_eq!(writes[0], sent(Link::Receiver, &[0x12, 0x04, 0x00]));
        assert_eq!(writes[5], sent(Link::Receiver, &[0x12, 0x07]));
        assert_never_saved(&io);
    }

    /// A mouse that answers each request as it comes: its own lighting, the echo of the
    /// rest, and the battery at the level it has now.
    #[derive(Clone)]
    struct Answering {
        link: Link,
        battery: Arc<Mutex<(u8, bool)>>,
        writes: Arc<Mutex<Vec<Vec<u8>>>>,
        replies: Arc<Mutex<VecDeque<Vec<u8>>>>,
    }

    impl Answering {
        fn new(link: Link, battery: (u8, bool)) -> Self {
            Self { link, battery: Arc::new(Mutex::new(battery)), writes: Arc::default(), replies: Arc::default() }
        }

        fn asked(&self, request: [u8; 2]) -> usize {
            self.writes.lock().unwrap().iter().filter(|w| w[1..3] == request).count()
        }
    }

    impl HidIo for Answering {
        fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
            self.writes.lock().unwrap().push(data.to_vec());
            let answer = match [data[1], data[2]] {
                [0x12, 0x03] => OWN.to_vec(),
                [0x12, 0x07] => {
                    let (percent, charging) = *self.battery.lock().unwrap();
                    vec![0x12, 0x07, 0, 0, percent, 3, 20, 0, 0, u8::from(charging)]
                }
                request => request.to_vec(),
            };
            self.replies.lock().unwrap().push_back(reply(self.link, &answer));
            Ok(data.len())
        }
        fn read_timeout(&mut self, buf: &mut [u8], _: i32) -> DeviceResult<usize> {
            let r = self.replies.lock().unwrap().pop_front().ok_or(DeviceError::Timeout)?;
            buf[..r.len()].copy_from_slice(&r);
            Ok(r.len())
        }
        fn send_feature_report(&mut self, _: &[u8]) -> DeviceResult<()> {
            Ok(())
        }
        fn get_feature_report(&mut self, _: &mut [u8]) -> DeviceResult<usize> {
            Err(DeviceError::Timeout)
        }
    }

    #[test]
    fn the_battery_is_asked_for_once_a_minute_while_the_colours_go_out() {
        for (pid, link) in [(PID_SPEEDNOVA_RECEIVER, Link::Receiver), (PID_HARPE2_EXTREME_WIRED, Link::Wired)] {
            let mouse = Answering::new(link, (76, true));
            let mut m = RogMouse::new(mouse.clone(), meta(pid, "ROG HARPE II EXTREME EDITION 20")).unwrap();
            let clock = Arc::new(Mutex::new(Instant::now()));
            m.clock = Clock(Some(Arc::clone(&clock)));
            m.start().unwrap();
            assert_eq!(m.battery(), None);
            m.write_frame(&[Rgb::new(1, 0, 0)]).unwrap();
            assert_eq!(m.battery(), Some(Battery { percent: 76, charging: true }), "after the first colour");
            // An hour of frames; half way it is unplugged and runs down.
            for s in 1..3600u32 {
                if s == 1800 {
                    *mouse.battery.lock().unwrap() = (70, false);
                }
                advance(&clock, Duration::from_secs(1));
                m.write_frame(&[Rgb::new((s % 250) as u8, 0, 0)]).unwrap();
            }
            assert_eq!(m.battery(), Some(Battery { percent: 70, charging: false }), "{link:?}");
            assert_eq!(mouse.asked([0x12, 0x07]), 60, "{link:?}");
        }
    }

    #[test]
    fn a_mouse_that_sleeps_or_is_off_has_no_level() {
        let mouse = Answering::new(Link::Receiver, (12, false));
        let mut m = RogMouse::new(mouse.clone(), meta(PID_SPEEDNOVA_RECEIVER, "ROG SPEEDNOVA")).unwrap();
        m.start().unwrap();
        m.write_frame(&[Rgb::new(1, 0, 0)]).unwrap();
        assert_eq!(m.battery(), Some(Battery { percent: 12, charging: false }), "level read");
        m.sleeping("no acknowledgement");
        assert_eq!(m.battery(), None, "device gone, no level");
    }

    #[test]
    fn a_changed_setting_is_sent_then_kept_by_the_mouse() {
        let (mut m, io, _) = open_mouse(PID_HARPE2_EXTREME_WIRED, "ROG HARPE II EXTREME EDITION 20");
        for r in settings_replies(Link::Wired) {
            io.mock.push_reply(r);
        }
        m.refresh().unwrap();
        io.mock.clear();
        let ack = |cmd: [u8; 2]| reply(Link::Wired, &cmd);

        // 1-DPI steps on the Extreme Edition 20; the stage keeps its colour.
        io.mock.push_reply(ack([0x51, 0x31]));
        io.mock.push_reply(ack([0x50, 0x03]));
        m.set_option("dpi_2", &json!(1234)).unwrap();
        assert_eq!(
            io.mock.writes(),
            vec![
                sent(Link::Wired, &[0x51, 0x31, 0x01, 0x00, 0xD1, 0x04, 10, 20, 30]),
                sent(Link::Wired, &[0x50, 0x03]),
            ]
        );
        assert_eq!(value_of(&m, "dpi_2"), json!(1234));

        // 8000 Hz: the mouse drops motion sync, which is read back.
        io.mock.clear();
        io.mock.push_reply(ack([0x51, 0x31]));
        io.mock.push_reply(ack([0x50, 0x03]));
        io.mock.push_reply(reply(Link::Wired, &[0x12, 0x04, 0x04, 0x00, 0x00]));
        m.set_option("polling_rate", &json!("8000 Hz")).unwrap();
        assert_eq!(io.mock.writes()[0], sent(Link::Wired, &[0x51, 0x31, 0x04, 0x00, 0x06]));
        assert_eq!(value_of(&m, "motion_sync"), json!(false));
        io.mock.clear();
        let e = m.set_option("motion_sync", &json!(true)).unwrap_err();
        assert!(e.to_string().contains("8000 Hz"), "{e}");
        assert!(io.mock.writes().is_empty(), "nothing sent");

        // The sleep timer is sent with the warning level it shares a command with.
        io.mock.push_reply(ack([0x51, 0x37]));
        io.mock.push_reply(ack([0x50, 0x03]));
        m.set_option("sleep_after", &json!("Never")).unwrap();
        assert_eq!(
            io.mock.writes()[0],
            sent(Link::Wired, &[0x51, 0x37, 0x00, 0x00, 0xFF, 0x00, 20])
        );
        assert!(m.set_option("polling_rate", &json!("300 Hz")).is_err());
    }

    #[test]
    fn the_ace_steps_its_dpi_by_50() {
        let (mut m, io, _) = open_mouse(PID_HARPE2_ACE_WIRED, "ROG HARPE II ACE");
        let mut dpi = [0u8; 24];
        dpi[..3].copy_from_slice(&[0x12, 0x04, 0x02]);
        dpi[4..6].copy_from_slice(&15u16.to_le_bytes()); // (15 + 1) * 50 = 800
        let mut main = [0u8; 24];
        main[..3].copy_from_slice(&[0x12, 0x04, 0x00]);
        io.mock.push_reply(reply(Link::Wired, &main));
        io.mock.push_reply(reply(Link::Wired, &dpi));
        m.refresh().unwrap();
        assert_eq!(value_of(&m, "dpi_1"), json!(800));
        let max = m.options().into_iter().find(|o| o.key == "dpi_1").unwrap();
        assert!(matches!(max.kind, candela_core::OptionKind::Number { max, step, .. } if max == 42_000.0 && step == 50.0));
        // No colours could be read: a DPI change is refused rather than blanking them.
        io.mock.clear();
        let e = m.set_option("dpi_1", &json!(825)).unwrap_err();
        assert!(e.to_string().contains("colours"), "{e}");
    }

    #[test]
    fn a_mouse_that_does_not_answer_says_so() {
        let (mut m, io, _) = open_mouse(PID_SPEEDNOVA_RECEIVER, "ROG HARPE II EXTREME EDITION 20");
        let e = m.refresh().unwrap_err();
        assert!(e.to_string().contains("asleep"), "{e}");
        let e = m.set_option("dpi_1", &json!(800)).unwrap_err();
        assert!(e.to_string().contains("asleep"), "{e}");
        assert_never_saved(&io);
    }

    #[test]
    fn receivers_match_the_lighting_collection_on_windows() {
        let receivers: Vec<&SupportedDevice> =
            HARPE_II.iter().filter(|e| e.interface == Some(2)).collect();
        assert_eq!(receivers.len(), 2);
        for e in receivers {
            assert_eq!((e.collection, e.usage_page), (Some(3), None));
        }
        let wired: Vec<&SupportedDevice> = HARPE_II.iter().filter(|e| e.interface == Some(0)).collect();
        assert!(wired.iter().all(|e| e.collection.is_none()));
    }

    fn assert_never_saved(io: &FlakyIo) {
        assert!(io.mock.writes().iter().all(|w| w[1..3] != [0x50, 0x03]));
    }

    #[test]
    fn wired_frames_are_static_effect_writes_without_report_id() {
        let (mut m, io, _) =
            open_mouse(PID_HARPE2_EXTREME_WIRED, "ROG HARPE II EXTREME EDITION 20");
        assert_eq!(
            m.info().name,
            "ASUS ROG Harpe II Extreme Edition 20 (wired)"
        );
        assert_eq!(m.info().firmware.as_deref(), Some("1.02.03"));
        assert_eq!(m.zones()[0].name, "Logo");
        // The logo is under the palm.
        assert_eq!(m.info().product.as_deref(), Some("asus.rog_harpe2_ee20"));
        let d = m.drawing().unwrap();
        assert!((d.leds[0].y - 0.76 * 126.1).abs() < 0.01 && (d.leds[0].x - 31.95).abs() < 0.01);
        io.mock.push_reply(reply(Link::Wired, &OWN));
        m.start().unwrap();
        io.mock.push_reply(reply(Link::Wired, &[0x51, 0x28]));
        m.write_frame(&[Rgb::new(10, 20, 30)]).unwrap();
        assert_eq!(
            io.mock.writes(),
            vec![
                sent(Link::Wired, &[0x12, 0x03, 0x00]),
                sent(
                    Link::Wired,
                    &[0x51, 0x28, 0x03, 0x00, 0x00, 100, 10, 20, 30, 0, 0, 0]
                ),
                // The battery, once after the first colour.
                sent(Link::Wired, &[0x12, 0x07]),
            ]
        );
        assert_eq!(m.capabilities().output.max_fps(), Some(30.0));
        assert_eq!(m.capabilities().keepalive_ms, None);
    }

    #[test]
    fn receiver_frames_use_report_id_3_and_64_bytes() {
        let (mut m, io, _) = open_mouse(PID_SPEEDNOVA_RECEIVER, "ROG HARPE II EXTREME EDITION 20");
        assert_eq!(
            m.info().name,
            "ASUS ROG Harpe II Extreme Edition 20 (wireless)"
        );
        assert_eq!(m.info().firmware.as_deref(), Some("4.05.06"));
        io.mock.push_reply(reply(Link::Receiver, &OWN));
        m.start().unwrap();
        io.mock.push_reply(reply(Link::Receiver, &[0x51, 0x28]));
        m.write_frame(&[Rgb::new(1, 2, 3)]).unwrap();
        let writes = io.mock.writes();
        assert_eq!(writes[1].len(), 64);
        assert_eq!(
            writes[1],
            sent(
                Link::Receiver,
                &[0x51, 0x28, 0x03, 0x00, 0x00, 100, 1, 2, 3, 0, 0, 0]
            )
        );
        let caps = m.capabilities();
        assert_eq!(caps.output.max_fps(), Some(15.0));
        assert_eq!(caps.keepalive_ms, Some(10_000));
        assert_eq!(m.resend(), Resend::SLOW);
        let (wired, _, _) = open_mouse(PID_HARPE2_EXTREME_WIRED, "");
        assert_eq!(wired.resend(), Resend::DEFAULT);
    }

    #[test]
    fn the_ace_is_told_apart_by_its_product_string() {
        let (m, _, _) = open_mouse(PID_SPEEDNOVA_RECEIVER, "ROG HARPE II ACE");
        assert_eq!(m.info().name, "ASUS ROG Harpe II Ace (wireless)");
        assert_eq!(m.zones()[0].name, "Scroll wheel");
    }

    #[test]
    fn stop_restores_the_mouse_effect_exactly_and_never_saves() {
        let (mut m, io, _) = open_mouse(PID_HARPE2_EXTREME_WIRED, "");
        io.mock.push_reply(reply(Link::Wired, &OWN));
        m.start().unwrap();
        io.mock.push_reply(reply(Link::Wired, &[0x51, 0x28]));
        m.write_frame(&[Rgb::WHITE]).unwrap();
        io.mock.clear();
        io.mock.push_reply(reply(Link::Wired, &[0x51, 0x28]));
        io.mock.push_reply(reply(Link::Wired, &OWN));
        m.stop().unwrap();
        assert_eq!(
            io.mock.writes(),
            vec![
                sent(
                    Link::Wired,
                    &[0x51, 0x28, 0x03, 0x00, 0x01, 80, 255, 128, 0, 0, 0, 7]
                ),
                sent(Link::Wired, &[0x12, 0x03, 0x00]),
            ]
        );
        assert_never_saved(&io);
        // Nothing changed since: nothing to restore.
        io.mock.clear();
        m.stop().unwrap();
        assert!(io.mock.writes().is_empty());
    }

    #[test]
    fn its_own_lighting_for_the_sleep_is_the_effect_read_at_start() {
        let (mut m, io, _) = open_mouse(PID_HARPE2_EXTREME_WIRED, "");
        assert_eq!(m.sleep_lighting().effects[0].id, "own");
        io.mock.push_reply(reply(Link::Wired, &OWN));
        m.start().unwrap();
        io.mock.push_reply(reply(Link::Wired, &[0x51, 0x28]));
        m.write_frame(&[Rgb::WHITE]).unwrap();
        io.mock.clear();
        io.mock.push_reply(reply(Link::Wired, &[0x51, 0x28]));
        io.mock.push_reply(reply(Link::Wired, &OWN));
        m.show_sleep(&SleepShow::Effect("own")).unwrap();
        assert_eq!(
            io.mock.writes(),
            vec![
                sent(
                    Link::Wired,
                    &[0x51, 0x28, 0x03, 0x00, 0x01, 80, 255, 128, 0, 0, 0, 7]
                ),
                sent(Link::Wired, &[0x12, 0x03, 0x00]),
            ]
        );
        assert_never_saved(&io);
        let (receiver, _, _) = open_mouse(PID_SPEEDNOVA_RECEIVER, "ROG HARPE II ACE");
        assert!(receiver.sleep_lighting().note.is_some());
    }

    #[test]
    fn stop_without_any_colour_sent_touches_nothing() {
        let (mut m, io, _) = open_mouse(PID_HARPE2_EXTREME_WIRED, "");
        io.mock.push_reply(reply(Link::Wired, &OWN));
        m.start().unwrap();
        io.mock.clear();
        m.stop().unwrap();
        assert!(io.mock.writes().is_empty());
    }

    #[test]
    fn a_sleeping_mouse_pauses_updates_and_resumes_when_it_wakes() {
        let (mut m, io, clock) =
            open_mouse(PID_SPEEDNOVA_RECEIVER, "ROG HARPE II EXTREME EDITION 20");
        // Asleep at start: the receiver answers FF AA.
        io.mock.push_reply(reply(Link::Receiver, &[0xFF, 0xAA]));
        m.start().unwrap();
        io.mock.clear();
        // Frames before the retry time do not touch the device and are not errors.
        m.write_frame(&[Rgb::new(5, 5, 5)]).unwrap();
        m.keepalive().unwrap();
        assert!(io.mock.writes().is_empty());
        // Still asleep at the first retry: the delay doubles.
        advance(&clock, FIRST_BACKOFF);
        io.mock.push_reply(reply(Link::Receiver, &[0, 0, 0, 0]));
        m.write_frame(&[Rgb::new(6, 6, 6)]).unwrap();
        assert_eq!(
            io.mock.writes(),
            vec![sent(Link::Receiver, &[0x12, 0x03, 0x00])]
        );
        advance(&clock, FIRST_BACKOFF);
        m.write_frame(&[Rgb::new(7, 7, 7)]).unwrap();
        assert_eq!(io.mock.writes().len(), 1);
        // Awake: its own effect is read first, then the latest colour goes out.
        advance(&clock, FIRST_BACKOFF);
        io.mock.clear();
        io.mock.push_reply(reply(Link::Receiver, &OWN));
        io.mock.push_reply(reply(Link::Receiver, &[0x51, 0x28]));
        m.keepalive().unwrap();
        assert_eq!(
            io.mock.writes(),
            vec![
                sent(Link::Receiver, &[0x12, 0x03, 0x00]),
                sent(
                    Link::Receiver,
                    &[0x51, 0x28, 0x03, 0x00, 0x00, 100, 7, 7, 7, 0, 0, 0]
                ),
                // Awake: the battery, not asked for while it slept.
                sent(Link::Receiver, &[0x12, 0x07]),
            ]
        );
        assert_eq!(m.presence, Presence::Awake { missed_acks: 0 });
        assert_eq!(m.restore, Some([1, 80, 255, 128, 0, 0, 0, 7]));
        assert_never_saved(&io);
    }

    #[test]
    fn receiver_write_failures_are_transient_but_a_vanished_receiver_is_not() {
        let (mut m, io, clock) = open_mouse(PID_SPEEDNOVA_RECEIVER, "");
        io.mock.push_reply(reply(Link::Receiver, &OWN));
        m.start().unwrap();
        let timed_out = if cfg!(windows) {
            "The semaphore timeout period has expired. (os error 121)"
        } else {
            "Connection timed out (os error 110)"
        };
        assert!(matches!(
            classify(DeviceError::Io(timed_out.into())),
            DeviceError::Timeout
        ));
        io.fail_next_write(timed_out);
        m.write_frame(&[Rgb::WHITE]).unwrap();
        assert!(matches!(m.presence, Presence::Asleep { .. }));
        // Any other I/O error through a receiver is treated the same way.
        advance(&clock, FIRST_BACKOFF);
        io.fail_next_write("Broken pipe (os error 32)");
        m.write_frame(&[Rgb::WHITE]).unwrap();
        assert!(
            matches!(m.presence, Presence::Asleep { backoff, .. } if backoff == 2 * FIRST_BACKOFF)
        );
        advance(&clock, 2 * FIRST_BACKOFF);
        let gone = if cfg!(windows) {
            "The device is not connected. (os error 1167)"
        } else {
            "No such device (os error 19)"
        };
        io.fail_next_write(gone);
        assert!(matches!(
            m.write_frame(&[Rgb::WHITE]),
            Err(DeviceError::Disconnected)
        ));
        assert!(matches!(
            classify(DeviceError::Io(
                "hidapi error: unexpected poll error (device disconnected)".into()
            )),
            DeviceError::Disconnected
        ));
        assert!(matches!(
            classify(DeviceError::Io(
                "hidapi error: WinError: WaitTimedOut".into()
            )),
            DeviceError::Timeout
        ));
    }

    #[test]
    fn wired_errors_are_reported() {
        let (mut m, io, _) = open_mouse(PID_HARPE2_EXTREME_WIRED, "");
        io.mock.push_reply(reply(Link::Wired, &OWN));
        m.start().unwrap();
        io.mock.push_reply(reply(Link::Wired, &[0xFF, 0xAA]));
        assert!(matches!(
            m.write_frame(&[Rgb::WHITE]),
            Err(DeviceError::Protocol(_))
        ));
        io.fail_next_write("Broken pipe (os error 32)");
        assert!(matches!(
            m.write_frame(&[Rgb::WHITE]),
            Err(DeviceError::Io(_))
        ));
        // A missing acknowledgement is fine on a cable.
        m.write_frame(&[Rgb::WHITE]).unwrap();
        assert!(m.write_frame(&[Rgb::WHITE, Rgb::BLACK]).is_err());
    }

    #[test]
    fn unanswered_receiver_packets_eventually_count_as_sleep() {
        let (mut m, io, _) = open_mouse(PID_SPEEDNOVA_RECEIVER, "");
        io.mock.push_reply(reply(Link::Receiver, &OWN));
        m.start().unwrap();
        m.write_frame(&[Rgb::WHITE]).unwrap();
        m.write_frame(&[Rgb::BLACK]).unwrap();
        assert_eq!(m.presence, Presence::Awake { missed_acks: 2 });
        m.write_frame(&[Rgb::WHITE]).unwrap();
        assert!(matches!(m.presence, Presence::Asleep { .. }));
    }

    #[test]
    fn receiver_ignores_reports_of_other_collections() {
        let (mut m, io, _) = open_mouse(PID_SPEEDNOVA_RECEIVER, "");
        io.mock.push_reply(vec![0x01, 0x12, 0x03, 0x00, 0x00, 0x09]); // report id 1
        io.mock.push_reply(reply(Link::Receiver, &[0x12, 0x00])); // stale version reply
        io.mock.push_reply(reply(Link::Receiver, &OWN));
        m.start().unwrap();
        assert_eq!(m.restore, Some([1, 80, 255, 128, 0, 0, 0, 7]));
    }

    #[test]
    fn wired_mouse_must_answer_the_version_request() {
        let io = FlakyIo::default();
        let err = RogMouse::new(io.clone(), meta(PID_HARPE2_EXTREME_WIRED, ""))
            .err()
            .unwrap();
        assert!(err.to_string().contains("12 00"), "{err}");
        assert_eq!(io.mock.writes().len(), 2);
        // Behind a receiver the mouse may be asleep at detection.
        let io = FlakyIo::default();
        assert!(RogMouse::new(io, meta(PID_SPEEDNOVA_RECEIVER, "")).is_ok());
    }

    #[test]
    fn brightness_option_applies_from_the_next_frame() {
        let (mut m, io, _) = open_mouse(PID_HARPE2_EXTREME_WIRED, "");
        assert_eq!(m.options()[0].value, json!(100.0));
        m.set_option(OPTION_BRIGHTNESS, &json!(42.4)).unwrap();
        assert_eq!(m.options()[0].value, json!(42.0));
        assert!(m.set_option(OPTION_BRIGHTNESS, &json!("dim")).is_err());
        assert!(m.set_option("dpi", &json!(800)).is_err());
        m.set_option(OPTION_BRIGHTNESS, &json!(250)).unwrap();
        assert_eq!(m.brightness, 100);
        m.set_option(OPTION_BRIGHTNESS, &json!(42)).unwrap();
        io.mock.push_reply(reply(Link::Wired, &OWN));
        m.start().unwrap();
        m.write_frame(&[Rgb::new(9, 8, 7)]).unwrap();
        assert_eq!(io.mock.writes().iter().rfind(|w| w[1] == CMD_SET).unwrap()[6], 42);
    }

    // ---------------------------------------------------------------------------
    // Saving without Candela's colour (asus-save-semantics.md, sections 7, 11, 13)

    /// A packet of section 13 as hex, padded with zeros to the link's length.
    fn golden(link: Link, hex: &str) -> Vec<u8> {
        let mut w: Vec<u8> = hex
            .split_whitespace()
            .map(|b| u8::from_str_radix(b, 16).unwrap())
            .collect();
        w.resize(if link == Link::Wired { 65 } else { 64 }, 0);
        w
    }

    /// The live colour of section 13: red at brightness 100.
    const RED: Rgb = Rgb { r: 0xFF, g: 0, b: 0 };

    /// A mouse of `link` that read its own lighting ([`OWN`]), shows red and has
    /// its settings read; the writes cleared.
    fn streaming(link: Link) -> (RogMouse<FlakyIo>, FlakyIo) {
        let (pid, product) = match link {
            Link::Wired => (PID_HARPE2_EXTREME_WIRED, "ROG HARPE II EXTREME EDITION 20"),
            Link::Receiver => (PID_SPEEDNOVA_RECEIVER, "ROG HARPE II EXTREME EDITION 20"),
        };
        let (mut m, io, _) = open_mouse(pid, product);
        io.mock.push_reply(reply(link, &OWN));
        m.start().unwrap();
        io.mock.push_reply(reply(link, &[0x51, 0x28]));
        m.write_frame(&[RED]).unwrap();
        for r in settings_replies(link) {
            io.mock.push_reply(r);
        }
        m.refresh().unwrap();
        io.mock.clear();
        (m, io)
    }

    #[test]
    fn live_colour_and_save_match_the_golden_packets() {
        for (link, colour, save) in [
            (
                Link::Wired,
                "00 51 28 03 00 00 64 FF 00 00 00 00 00",
                "00 50 03",
            ),
            (
                Link::Receiver,
                "03 51 28 03 00 00 64 FF 00 00 00 00 00",
                "03 50 03",
            ),
        ] {
            let (pid, product) = match link {
                Link::Wired => (PID_HARPE2_EXTREME_WIRED, ""),
                Link::Receiver => (PID_SPEEDNOVA_RECEIVER, ""),
            };
            let (mut m, io, _) = open_mouse(pid, product);
            io.mock.push_reply(reply(link, &OWN));
            m.start().unwrap();
            io.mock.push_reply(reply(link, &[0x51, 0x28]));
            m.write_frame(&[RED]).unwrap();
            assert_eq!(io.mock.writes()[1], golden(link, colour), "{link:?}");
            // The save of a setting changed while nothing of Candela's is on the
            // mouse (stopped, its own lighting echoed back).
            io.mock.push_reply(reply(link, &[0x51, 0x28]));
            io.mock.push_reply(reply(link, &OWN));
            m.stop().unwrap();
            for r in settings_replies(link) {
                io.mock.push_reply(r);
            }
            m.refresh().unwrap();
            io.mock.clear();
            io.mock.push_reply(reply(link, &[0x51, 0x31]));
            io.mock.push_reply(reply(link, &[0x50, 0x03]));
            m.set_option("polling_rate", &json!("1000 Hz")).unwrap();
            assert_eq!(
                io.mock.writes(),
                vec![
                    golden(link, &format!("{} 51 31 04 00 03", &colour[..2])),
                    golden(link, save)
                ],
                "{link:?}"
            );
        }
    }

    #[test]
    fn a_setting_while_streaming_puts_the_own_lighting_back_before_the_save() {
        // Section 13's sequence: own lighting breathing (01), brightness 80, FF 80 00,
        // speed 7; DPI stage 2 to 1234 on the Extreme Edition 20, stage colour
        // 10, 20, 30; the live colour red at 100.
        for link in [Link::Wired, Link::Receiver] {
            let (mut m, io) = streaming(link);
            let id = if link == Link::Wired { "00" } else { "03" };
            for r in [&[0x51, 0x28][..], &OWN, &[0x51, 0x31], &[0x50, 0x03], &[0x51, 0x28]] {
                io.mock.push_reply(reply(link, r));
            }
            m.set_option("dpi_2", &json!(1234)).unwrap();
            assert_eq!(
                io.mock.writes(),
                vec![
                    golden(link, &format!("{id} 51 28 03 00 01 50 FF 80 00 00 00 07")),
                    golden(link, &format!("{id} 12 03 00")),
                    golden(link, &format!("{id} 51 31 01 00 D1 04 0A 14 1E")),
                    golden(link, &format!("{id} 50 03")),
                    golden(link, &format!("{id} 51 28 03 00 00 64 FF 00 00 00 00 00")),
                ],
                "{link:?}"
            );
            assert_eq!(value_of(&m, "dpi_2"), json!(1234));
            assert!(m.colour_on_mouse, "the live colour is back on");
            // The help says nothing about unsaved changes.
            assert!(m.options().iter().all(|o| !o.help.contains(UNSAVED_NOTE)));
        }
    }

    /// The settings blocks a look at the settings for now reads: polling rate, DPI
    /// and motion sync of [`settings_replies`].
    fn for_now_replies(link: Link) -> Vec<Vec<u8>> {
        let all = settings_replies(link);
        vec![all[0].clone(), all[1].clone(), all[3].clone()]
    }

    #[test]
    fn a_setting_for_now_is_the_same_packet_and_never_a_save() {
        for link in [Link::Wired, Link::Receiver] {
            // While Candela's colour is on the mouse, and without one.
            for stopped in [false, true] {
                let (mut m, io) = streaming(link);
                if stopped {
                    io.mock.push_reply(reply(link, &[0x51, 0x28]));
                    io.mock.push_reply(reply(link, &OWN));
                    m.stop().unwrap();
                    io.mock.clear();
                }
                let id = if link == Link::Wired { "00" } else { "03" };
                for (key, value) in [("dpi_2", json!(1234)), ("polling_rate", json!("4000 Hz")), ("motion_sync", json!(false))] {
                    io.mock.push_reply(reply(link, &[0x51, 0x31]));
                    m.set_option_for_now(key, &value).unwrap();
                    assert_eq!(value_of(&m, key), value);
                }
                assert_eq!(
                    io.mock.writes(),
                    vec![
                        golden(link, &format!("{id} 51 31 01 00 D1 04 0A 14 1E")),
                        golden(link, &format!("{id} 51 31 04 00 05")),
                        golden(link, &format!("{id} 51 31 12 00 00")),
                    ],
                    "{link:?}: the settings alone: no lighting, no 50 03"
                );
                assert_eq!(m.colour_on_mouse, !stopped);
                // The own values the same way.
                io.mock.clear();
                io.mock.push_reply(reply(link, &[0x51, 0x31]));
                m.set_option_for_now("dpi_2", &json!(800)).unwrap();
                assert_eq!(io.mock.writes(), vec![golden(link, &format!("{id} 51 31 01 00 1F 03 0A 14 1E"))]);
                // Refused or unanswered: an error, and still no save.
                io.mock.push_reply(reply(link, &[0xFF, 0xAA]));
                assert!(m.set_option_for_now("dpi_2", &json!(900)).is_err());
                assert!(m.set_option_for_now("dpi_2", &json!(900)).is_err());
                assert_eq!(value_of(&m, "dpi_2"), json!(800));
                assert_never_saved(&io);
            }
        }
    }

    #[test]
    fn only_what_the_mouse_forgets_again_can_be_set_for_now() {
        let (mut m, io) = streaming(Link::Wired);
        let marked: Vec<String> = m.options().into_iter().filter(|o| o.for_now).map(|o| o.key).collect();
        assert_eq!(marked, ["dpi_1", "dpi_2", "dpi_3", "dpi_4", "polling_rate", "motion_sync"]);
        // Every other option is refused before anything is sent.
        for o in m.options().into_iter().filter(|o| !o.for_now) {
            let e = m.set_option_for_now(&o.key, &o.default).unwrap_err();
            assert!(matches!(e, DeviceError::Unsupported(_)), "{}: {e}", o.key);
        }
        assert!(m.set_option_for_now("dpi_2", &json!("fast")).is_err());
        assert!(io.mock.writes().is_empty());
    }

    #[test]
    fn a_look_at_the_settings_for_now_reads_only_those() {
        let link = Link::Receiver;
        let (mut m, io) = streaming(link);
        for r in for_now_replies(link) {
            io.mock.push_reply(r);
        }
        m.refresh_for_now().unwrap();
        let asked = ["03 12 04 00", "03 12 04 02", "03 12 04 04"].map(|p| golden(link, p));
        assert_eq!(io.mock.writes(), asked);
        assert_eq!((value_of(&m, "dpi_2"), value_of(&m, "low_battery_warning")), (json!(800), json!(20)));
        // One block without an answer fails it all.
        io.mock.push_reply(for_now_replies(link)[0].clone());
        assert!(m.refresh_for_now().is_err());
        // The first look since it was opened reads everything: the colours belong to a
        // DPI change.
        let (mut m, io, _) = open_mouse(PID_SPEEDNOVA_RECEIVER, "ROG HARPE II EXTREME EDITION 20");
        for r in settings_replies(link) {
            io.mock.push_reply(r);
        }
        m.refresh_for_now().unwrap();
        assert_eq!(io.mock.writes().len(), 6);
        assert_never_saved(&io);
    }

    #[test]
    fn the_mouse_is_the_same_one_on_its_cable_and_says_when_it_is_back() {
        let extreme = "ROG HARPE II EXTREME EDITION 20";
        let (wired, _, _) = open_mouse(PID_HARPE2_EXTREME_WIRED, extreme);
        let (mut m, io, clock) = open_mouse(PID_SPEEDNOVA_RECEIVER, extreme);
        let (ace, _, _) = open_mouse(PID_SPEEDNOVA_RECEIVER, "ROG HARPE II ACE");
        assert_eq!(wired.itself(), m.itself());
        assert_ne!(ace.itself(), m.itself());
        io.mock.push_reply(reply(Link::Receiver, &[0xFF, 0xAA]));
        m.start().unwrap();
        m.write_frame(&[RED]).unwrap();
        assert_eq!(m.times_back(), 0);
        advance(&clock, FIRST_BACKOFF);
        io.mock.push_reply(reply(Link::Receiver, &OWN));
        io.mock.push_reply(reply(Link::Receiver, &[0x51, 0x28]));
        m.keepalive().unwrap();
        assert_eq!(m.times_back(), 1);
        assert_never_saved(&io);
    }

    #[test]
    fn nothing_is_saved_when_the_own_lighting_doesnt_come_back() {
        // Refused: neither the setting nor the save goes out; the live colour does.
        let (mut m, io) = streaming(Link::Wired);
        io.mock.push_reply(reply(Link::Wired, &[0xFF, 0xAA]));
        io.mock.push_reply(reply(Link::Wired, &[0x51, 0x28]));
        assert!(m.set_option("dpi_2", &json!(1234)).is_err());
        assert_eq!(
            io.mock.writes(),
            vec![
                golden(Link::Wired, "00 51 28 03 00 01 50 FF 80 00 00 00 07"),
                golden(Link::Wired, "00 51 28 03 00 00 64 FF 00 00 00 00 00"),
            ]
        );
        assert_never_saved(&io);
        // No echo at all: the same.
        io.mock.clear();
        assert!(m.set_option("dpi_2", &json!(1234)).is_err());
        assert_eq!(io.mock.writes().len(), 2);
        assert_never_saved(&io);
        // Echoed, but the read still shows another lighting: the same.
        io.mock.clear();
        io.mock.push_reply(reply(Link::Wired, &[0x51, 0x28]));
        io.mock.push_reply(reply(Link::Wired, &[0x12, 0x03, 0, 0, 0, 100, 0xFF, 0, 0]));
        assert!(m.set_option("dpi_2", &json!(1234)).is_err());
        assert_eq!(io.mock.writes().len(), 3);
        assert!(m.colour_on_mouse);
        assert_never_saved(&io);
        // The setting refused after the own lighting came back: no save either.
        io.mock.clear();
        io.mock.push_reply(reply(Link::Wired, &[0x51, 0x28]));
        io.mock.push_reply(reply(Link::Wired, &OWN));
        io.mock.push_reply(reply(Link::Wired, &[0xFF, 0xAA]));
        assert!(m.set_option("dpi_2", &json!(1234)).is_err());
        assert_eq!(io.mock.writes().len(), 4);
        assert_eq!(io.mock.writes()[3], golden(Link::Wired, "00 51 28 03 00 00 64 FF 00 00 00 00 00"));
        assert_never_saved(&io);
    }

    #[test]
    fn without_the_own_lighting_a_setting_goes_out_unsaved_and_the_menu_says_so() {
        let (mut m, io, _) = open_mouse(PID_HARPE2_EXTREME_WIRED, "ROG HARPE II EXTREME EDITION 20");
        // The read before the first colour gets no reply (twice: start and frame).
        m.start().unwrap();
        m.write_frame(&[RED]).unwrap();
        assert_eq!(m.restore, None);
        for r in settings_replies(Link::Wired) {
            io.mock.push_reply(r);
        }
        m.refresh().unwrap();
        let mouse: Vec<DeviceOption> =
            m.options().into_iter().filter(|o| o.group.as_deref() == Some("mouse")).collect();
        assert!(mouse.iter().all(|o| o.help.ends_with(UNSAVED_NOTE)));
        assert!(UNSAVED_NOTE.contains("lasts until the mouse loses power"), "the website looks for it");
        io.mock.clear();
        io.mock.push_reply(reply(Link::Wired, &[0x51, 0x31]));
        m.set_option("dpi_2", &json!(1234)).unwrap();
        assert_eq!(
            io.mock.writes(),
            vec![golden(Link::Wired, "00 51 31 01 00 D1 04 0A 14 1E")]
        );
        assert_never_saved(&io);
        // A read now would return Candela's colour: the next start doesn't take it.
        m.stop().unwrap();
        io.mock.clear();
        io.mock.push_reply(reply(Link::Wired, &OWN));
        m.start().unwrap();
        assert!(io.mock.writes().is_empty());
        assert_eq!(m.restore, None);
        // Before any colour of Candela's (a fresh open), the save is safe again.
        let (mut m, io, _) = open_mouse(PID_HARPE2_EXTREME_WIRED, "ROG HARPE II EXTREME EDITION 20");
        for r in settings_replies(Link::Wired) {
            io.mock.push_reply(r);
        }
        m.refresh().unwrap();
        assert!(m.options().iter().all(|o| !o.help.contains(UNSAVED_NOTE)));
    }

    #[test]
    fn a_stop_without_an_echo_keeps_the_own_lighting_read_before() {
        let (mut m, io) = streaming(Link::Wired);
        m.stop().unwrap(); // no echo
        assert!(m.colour_on_mouse);
        io.mock.clear();
        m.start().unwrap();
        assert!(io.mock.writes().is_empty(), "no read that could return Candela's colour");
        assert_eq!(m.restore, Some([1, 80, 255, 128, 0, 0, 0, 7]));
        // Stopped, a setting still puts it back first; no live colour after.
        m.stop().unwrap();
        io.mock.clear();
        for r in [&[0x51, 0x28][..], &OWN, &[0x51, 0x31], &[0x50, 0x03]] {
            io.mock.push_reply(reply(Link::Wired, r));
        }
        m.set_option("polling_rate", &json!("1000 Hz")).unwrap();
        assert_eq!(
            io.mock.writes(),
            vec![
                golden(Link::Wired, "00 51 28 03 00 01 50 FF 80 00 00 00 07"),
                golden(Link::Wired, "00 12 03 00"),
                golden(Link::Wired, "00 51 31 04 00 03"),
                golden(Link::Wired, "00 50 03"),
            ]
        );
    }

    #[test]
    fn a_late_echo_of_a_colour_is_not_the_echo_of_the_own_lighting() {
        // Two colours' echoes came late and are still in the queue; the own lighting
        // itself is never echoed. Taking a late one would save Candela's colour.
        let (mut m, io) = streaming(Link::Wired);
        for _ in 0..2 {
            io.stale.lock().unwrap().push_back(reply(Link::Wired, &[0x51, 0x28]));
        }
        assert!(m.set_option("dpi_2", &json!(1234)).is_err());
        assert!(m.colour_on_mouse);
        assert_never_saved(&io);
    }

    /// `streaming`, but killed: what is left is the mouse, showing `shows`, and what
    /// was kept. Another service opens the mouse as `pid` and starts.
    fn after_a_crash(pid: u16, shows: &[u8]) -> (RogMouse<FlakyIo>, FlakyIo) {
        let (first, _) = streaming(Link::Wired);
        let kept = first.kept.clone();
        drop(first);
        let (mut m, io, _) = open_mouse(pid, "ROG HARPE II EXTREME EDITION 20");
        m.kept = kept;
        if pid == PID_SPEEDNOVA_RECEIVER {
            m.info.id = "asus_rog_mouse:receiver".into();
        }
        io.mock.push_reply(reply(m.link, shows));
        m.start().unwrap();
        io.mock.clear();
        (m, io)
    }

    #[test]
    fn after_a_crash_candelas_colour_is_not_taken_for_the_mouses_own() {
        let candelas = [0x12, 0x03, 0, 0, 0, 100, 0xFF, 0, 0];
        let own = Some([1, 80, 255, 128, 0, 0, 0, 7]);
        // The same mouse: the own lighting kept on disk is used, and comes back.
        let (mut m, io) = after_a_crash(PID_HARPE2_EXTREME_WIRED, &candelas);
        assert_eq!(m.restore, own);
        assert!(!m.unsaved());
        io.mock.push_reply(reply(Link::Wired, &[0x51, 0x28]));
        io.mock.push_reply(reply(Link::Wired, &OWN));
        m.stop().unwrap();
        assert_eq!(io.mock.writes()[0], golden(Link::Wired, "00 51 28 03 00 01 50 FF 80 00 00 00 07"));
        assert_eq!(m.kept.kept::<Kept>(&m.kept_key()), None, "a clean stop ends it");
        // Through the receiver it may be another mouse: unknown, so nothing is saved.
        let (mut m, io) = after_a_crash(PID_SPEEDNOVA_RECEIVER, &candelas);
        assert_eq!(m.restore, None);
        assert!(m.unsaved());
        for r in settings_replies(Link::Receiver) {
            io.mock.push_reply(r);
        }
        m.refresh().unwrap();
        io.mock.push_reply(reply(Link::Receiver, &[0x51, 0x31]));
        m.set_option("polling_rate", &json!("1000 Hz")).unwrap();
        assert_never_saved(&io);
        // It lost power since and shows its own effect again: that is read as before.
        let (m, _) = after_a_crash(PID_SPEEDNOVA_RECEIVER, &OWN);
        assert_eq!(m.restore, own);
        assert!(!m.colour_on_mouse);
    }

    #[test]
    fn the_colour_left_by_a_stop_is_told_from_the_mouses_own() {
        // The own lighting couldn't be read, so the stop left red on the mouse.
        let (mut m, _, _) = open_mouse(PID_HARPE2_EXTREME_WIRED, "");
        m.start().unwrap();
        m.write_frame(&[RED]).unwrap();
        m.stop().unwrap();
        let kept = m.kept.clone();
        for (shows, own) in [([0xFF, 0, 0], false), ([0, 0, 0xFF], true)] {
            let (mut m, io, _) = open_mouse(PID_HARPE2_EXTREME_WIRED, "");
            m.kept = kept.clone();
            let [r, g, b] = shows;
            io.mock.push_reply(reply(Link::Wired, &[0x12, 0x03, 0, 0, 0, 100, r, g, b]));
            m.start().unwrap();
            assert_eq!(m.restore.is_some(), own, "{shows:?}");
            assert_eq!(m.unsaved(), !own);
        }
    }

    /// Requests section 11 forbids, and other writes the driver never builds.
    fn forbidden_requests() -> Vec<Vec<u8>> {
        vec![
            vec![0x50, 0x02, 0x00],
            vec![0x50, 0x02, 0x04],
            vec![0x50, 0x03, 0x01],
            vec![0x50, 0x01],
            vec![0x51, 0x21, 0x00, 0x00, 0x01],
            vec![0x51, 0x44, 0x00, 0x00, 0x01],
            vec![0x51, 0x29, 0x01, 0x00, 0x00, 0xFF, 0x00, 0x00],
            vec![0x51, 0x28, 0x00, 0x00, 0x00, 100, 0xFF, 0x00, 0x00],
            vec![0x51, 0x31, 0x05, 0x00, 0x01],
            vec![0x51, 0x35, 0xFF, 0x00, 0xFF, 0x02],
            vec![0x51, 0x37, 0x01, 0x00, 0x03, 0x00, 0x14],
            vec![0x12, 0x04, 0x01],
            vec![0x12, 0x03, 0x01],
            vec![0x52],
        ]
    }

    #[test]
    fn only_the_allow_list_goes_out_and_a_save_only_inside_a_setting() {
        for save in [false, true] {
            for p in forbidden_requests() {
                assert!(check_request(&p, save).is_err(), "{p:02X?}");
            }
        }
        assert!(check_request(&[0x50, 0x03], false).is_err());
        assert!(check_request(&[0x50, 0x03], true).is_ok());
        // Every command byte: only 12, 51 and 50 pass in any shape.
        for cmd in 0..=u8::MAX {
            let passes = (0..=u8::MAX).any(|sub| {
                [vec![cmd, sub], vec![cmd, sub, 0x00], vec![cmd, sub, 0x03, 0x00]]
                    .iter()
                    .any(|p| check_request(p, true).is_ok())
            });
            assert_eq!(passes, [0x12, 0x51, 0x50].contains(&cmd), "{cmd:02X}");
        }
        // Through the driver nothing of it reaches the mouse, on either link, and a
        // save without a setting doesn't either.
        for pid in [PID_HARPE2_EXTREME_WIRED, PID_SPEEDNOVA_RECEIVER] {
            let (mut m, io, _) = open_mouse(pid, "");
            for p in forbidden_requests().into_iter().chain([vec![0x50, 0x03]]) {
                assert!(matches!(m.write(&p), Err(DeviceError::Protocol(_))), "{p:02X?}");
            }
            assert!(io.mock.writes().is_empty());
        }
        // Not even inside a setting while Candela's colour is on the mouse.
        let (mut m, io) = streaming(Link::Wired);
        m.saving = true;
        assert!(m.write(&[0x50, 0x03]).is_err());
        assert!(io.mock.writes().is_empty());
    }
}
