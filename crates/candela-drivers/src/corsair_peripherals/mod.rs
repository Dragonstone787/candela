//! Corsair keyboards, mice, mousemats, the ST100 headset stand and headsets, on
//! their cable or through a Corsair wireless receiver: live lighting (per key
//! where the keyboard has it, per zone elsewhere) and the battery of wireless
//! devices.
//!
//! Built from the clean-room description `docs/protocols/corsair-peripherals.md`
//! (section numbers below are that file's) and Candela's own code. Every device is
//! experimental until it has been tried on hardware.
//!
//! The headsets also follow `docs/protocols/corsair-headsets.md`, which corrects
//! the newer protocol's replies for them and adds their status (boom, mute) and
//! the Virtuoso RGB Wireless XT's sidetone and auto-off timer (`headset`,
//! `newer`, `void`). Candela takes a headset's software mode, which switches its
//! mute button off, only while the user chose Candela's colours for it; by
//! default a headset keeps its own lighting.
//!
//! # Protocols
//!
//! Which one a device gets is decided when it is opened, from the usage pages of
//! the USB interface section 2 names (section 7.1), never from the id alone: two
//! ids are reported with both (2.11).
//!
//! | Usage page | Protocol | Module |
//! |---|---|---|
//! | FFC2, usage 04 | older: 64-byte messages without report id; frames as stream packets and a "show" message (4.1–4.3) | `older` |
//! | FF42 | newer: one reply per message, a prefix per device behind a receiver, lighting written to a resource through a handle (4.4–4.7) | `newer` |
//! | FF42, report 02 | the newer messages inside report 02, replies in input report 01 (headsets, 3.4; corsair-headsets.md 3.2) | `newer`, `headset` |
//! | FFC5, usage 01 | Void family: C8 host control, CB colours, C9 status (4.8) | `void` |
//!
//! A device whose interface has neither page its protocol needs is left alone,
//! and its interface's collections are named in the error (section 7.1,
//! question 7). An older device is opened on whichever interface has FFC2:0004,
//! which depends on its firmware (corsair-keyboard-keys.md question 17), and a
//! headset on report 02 on the one with both FF42:0001 and FF42:0002
//! (corsair-headsets.md 2.1).
//!
//! The VANGUARD 96, MAKR 75, GALLEON 100 SD and CLIPPER PRO MINI 60 keyboards (2.12)
//! speak the newer protocol on their cable, most of them with a longer message head
//! that carries a session number (4.9). Each is opened only after it answered a
//! read with the head it is said to have (7.12). Their screens' picture files are
//! never touched. The receivers of the second generation and everything that
//! connects through them stay closed, on the cable too.
//!
//! # Nothing is saved
//!
//! Every report passes `gate::Gate::check` right before it is written
//! (`Port::send`), and nothing else reaches a device: the messages of section 6 this
//! driver uses, in the forms it builds them. Section 11's resets, firmware
//! messages, profile saves, the stored mouse settings, any key routing but the
//! fixed list of the +S keyboards (`gate::ROUTING`, which they forget without power),
//! side lights, other lighting-control values, other properties and modes, other
//! resources and the other protocols' messages are all refused.
//!
//! The one exception to "nothing is saved": the XT's sidetone and auto-off timer,
//! which the headset keeps (corsair-headsets.md 1.4), go out when the user changes
//! them, and only then; the gate lets out those four properties on the XT alone,
//! in the values Candela builds.
//!
//! # Quirks and choices
//!
//! - The +S keyboards and the older mice are switched to report their special
//!   keys and DPI buttons to the computer (7.2), and mice get `07 04 02` as every
//!   source sends it (question 3). A +S keyboard then sends no key at all to the
//!   computer until it has a key routing list, so `gate::ROUTING` goes out with
//!   every `07 04 02` (corsair-keyboard-keys.md 7.3). OR's side-light message to
//!   these boards is left out.
//! - The keyboards' extra keys do nothing by themselves while Candela has the
//!   lighting, on the newer boards the Fn layer and on some the media keys too
//!   (corsair-keyboard-keys.md 7.6). `extra` listens to the extra keys for the
//!   hotkeys; the device's notes say what is off. What the mice's buttons report is
//!   not listened to.
//! - The K65 RGB, K70 RGB and K95 RGB get 9-bit frames (question 4).
//! - A receiver is one Candela device, as in the Logitech driver: each device
//!   connected behind it when it is opened is a zone of it. A device that
//!   disconnects keeps its zone and gets its colours again 5 s (3 s behind a
//!   headset receiver) after it comes back (7.8).
//! - Single-colour boards get each colour's brightest channel as their level.
//! - The Void family's battery reads about 54 too high while charging (10.4);
//!   Candela subtracts that (question 21).
//! - No shared Corsair guard: none of the sources takes it for these devices
//!   (section 12).

#[cfg(test)]
mod board_tests;
mod extra;
#[cfg(test)]
mod extra_tests;
mod gate;
mod headset;
#[cfg(test)]
mod headset_tests;
mod keys;
mod models;
mod newer;
mod older;
#[cfg(test)]
mod tests;
mod void;

pub use models::SUPPORTED;

use crate::SupportedDevice;
use crate::descriptors::Opened;
use crate::hid_lamparray::descriptor::{self, APPLICATION};
use crate::hid_util::{self, HidIo, classify};
use candela_core::{DeviceError, DeviceInfo, DeviceKind, DeviceResult, ZoneInfo, ZoneLayout};
use gate::Gate;
use hidapi::HidApi;
use keys::Region;
use models::{Kind, Lights, Link, Model, Older};
/// The ids this driver leaves closed, for the rules' registry ([`crate::rules::NEVER_OPEN`]).
pub(crate) use models::{CLOSED, FOREIGN};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "corsair_peripherals";

pub(crate) const VID: u16 = 0x1B1C;

/// Usage pages of the vendor collections (section 2).
const PAGE_OLDER: u16 = 0xFFC2;
const PAGE_NEWER: u16 = 0xFF42;
const PAGE_VOID: u16 = 0xFFC5;

/// The longest report descriptor read.
const DESCRIPTOR_MAX: usize = 4096;

/// Live frames per second: section 8's default for every protocol.
const FPS: f32 = 30.0;
/// The same for the keyboards of 2.12 (7.12).
const BOARD_FPS: f32 = 20.0;
/// The same for the headsets on resource 22: 40 ms between frames (7.9).
const V2_FPS: f32 = 25.0;

const NOTE_NOTHING_SAVED: &str = "Candela's colours go to the device's working memory only; nothing is \
    saved on it, and its own lighting comes back when Candela stops.";
const NOTE_SPECIAL_KEYS: &str = "While Candela drives its lighting, the brightness, Win-lock and profile \
    keys, the G keys and the macro recording key do nothing by themselves: the keyboard reports them to the \
    computer instead. You can give them something to do on the Keybinds page. The other keys type as usual, \
    and these work by themselves again when Candela stops.";
/// The newer keyboards (corsair-keyboard-keys.md 7.6, question 4).
const NOTE_FN_KEYS: &str = "While Candela drives its lighting, what its keys do together with Fn is off, \
    such as the volume and media keys, and on small keyboards very probably F1 to F12 and the arrows too. \
    It comes back when Candela stops.";
const NOTE_EXTRA_KEYS: &str = "The keys and wheels besides the usual ones do nothing by themselves then \
    either, on some keyboards the media keys too. You can give them something to do on the Keybinds page.";
/// Section 7.11, for the newer protocol and the headsets.
const NOTE_SLEEP: &str = "While the computer sleeps Candela can't keep it under its control, and it may \
    go back to its own lighting by itself, so only its own lighting is offered.";
const NOTE_MOUSE_BUTTONS: &str = "While Candela drives its lighting, the DPI and sniper buttons do \
    nothing: the mouse reports them to the computer instead of changing its DPI, and Candela doesn't act \
    on them yet. They work again when Candela stops.";
/// One owner's report under another program (corsair-keyboard-keys.md question 16).
const NOTE_SIDE_BUTTONS: &str = "The twelve side buttons may do nothing then either; that isn't known for \
    certain. If they do nothing, turn this mouse off in Candela and plug it in again.";

/// Pauses between messages and how long replies are waited for (section 8).
#[derive(Clone, Copy, Debug)]
struct Timing {
    /// Between set-up messages of the older protocol (8.1).
    setup: Duration,
    /// After the special-key step of a +S keyboard, and between a keyboard's two
    /// hand-backs (7.2, 7.4).
    settle: Duration,
    /// Between the packets of an older frame at 30 frames per second (8.1):
    /// full-colour and red planes, 9-bit buffers, frames of one message.
    planes: Duration,
    nine: Duration,
    single: Duration,
    /// An older read's reply on the input pipe, before the feature-report route
    /// (3.1, 8.1), and the pause between attempts.
    older_reply: Duration,
    older_retry: Duration,
    /// Newer replies: to a frame packet (8.2), to anything else on a cable or a
    /// Slipstream receiver, to anything else on a headset receiver.
    frame_reply: Duration,
    reply: Duration,
    headset_reply: Duration,
    /// Between tries at a slot's product id (section 5).
    id_retry: Duration,
    /// corsair-headsets.md section 8: the reply wait while finding which prefix
    /// a headset's cable answers on (7.4), and the wait after a headset first
    /// answers behind its receiver (7.3 step 2.3).
    prefix_reply: Duration,
    headset_settle: Duration,
    /// The keyboards of 2.12 (7.12): the reply wait for anything but frame packets
    /// (the MAKR boards' is longer), the pause before such a message, and the wait
    /// after the switch to software mode.
    board_reply: Duration,
    makr_reply: Duration,
    board_gap: Duration,
    board_settle: Duration,
}

impl Timing {
    const REAL: Timing = Timing {
        setup: Duration::from_millis(10),
        settle: Duration::from_millis(30),
        planes: Duration::from_micros(1800),
        nine: Duration::from_micros(3700),
        single: Duration::from_millis(10),
        older_reply: Duration::from_secs(1),
        older_retry: Duration::from_millis(100),
        frame_reply: Duration::from_millis(100),
        reply: Duration::from_millis(500),
        headset_reply: Duration::from_secs(1),
        id_retry: Duration::from_millis(120),
        prefix_reply: Duration::from_millis(300),
        headset_settle: Duration::from_secs(1),
        board_reply: Duration::from_secs(3),
        makr_reply: Duration::from_secs(6),
        board_gap: Duration::from_millis(12),
        board_settle: Duration::from_millis(500),
    };

    #[cfg(test)]
    const ZERO: Timing = Timing {
        setup: Duration::ZERO,
        settle: Duration::ZERO,
        planes: Duration::ZERO,
        nine: Duration::ZERO,
        single: Duration::ZERO,
        older_reply: Duration::ZERO,
        older_retry: Duration::ZERO,
        frame_reply: Duration::ZERO,
        reply: Duration::ZERO,
        headset_reply: Duration::ZERO,
        id_retry: Duration::ZERO,
        prefix_reply: Duration::ZERO,
        headset_settle: Duration::ZERO,
        board_reply: Duration::ZERO,
        makr_reply: Duration::ZERO,
        board_gap: Duration::ZERO,
        board_settle: Duration::ZERO,
    };
}

fn pause(d: Duration) {
    if !d.is_zero() {
        std::thread::sleep(d);
    }
}

/// Time source for the battery, ping and connection timers; tests swap in a
/// manual clock.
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

/// An open collection with its allow-list.
struct Port<I: HidIo> {
    io: I,
    gate: Gate,
    /// When the last report went out (real time, for the pauses of section 8).
    last: Option<Instant>,
}

impl<I: HidIo> Port<I> {
    fn new(io: I, gate: Gate) -> Self {
        Self {
            io,
            gate,
            last: None,
        }
    }

    /// Sends `report` (report id first) as an output report, or as a feature
    /// report, at least `gap` after the last one. The only place this driver
    /// writes to a device: the allow-list checks every report right before.
    fn send(&mut self, report: &[u8], gap: Duration, feature: bool) -> DeviceResult<()> {
        self.gate.check(report).map_err(DeviceError::Protocol)?;
        if let Some(last) = self.last {
            let since = last.elapsed();
            if since < gap {
                pause(gap - since);
            }
        }
        let sent = if feature {
            self.io.send_feature_report(report)
        } else {
            self.io.write(report).map(drop)
        };
        self.last = Some(Instant::now());
        sent.map_err(classify)
    }

    /// Reads an input report, waiting at most `wait`.
    fn read(&mut self, buf: &mut [u8], wait: Duration) -> DeviceResult<usize> {
        let ms = wait.as_millis().min(i32::MAX as u128) as i32;
        self.io.read_timeout(buf, ms)
    }

    /// Asks for feature report 0 (`buf[0]` must be 0).
    fn get_feature(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        self.io.get_feature_report(buf)
    }
}

/// What the opened interface is called and where it is.
#[derive(Clone, Debug)]
struct Meta {
    id: String,
    location: String,
    serial: Option<String>,
}

impl Meta {
    fn of(info: &hidapi::DeviceInfo) -> Self {
        Self {
            id: hid_util::device_id(DRIVER, info),
            location: info.path().to_string_lossy().into_owned(),
            serial: info
                .serial_number()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from),
        }
    }

    fn info(&self, name: &str, kind: DeviceKind, firmware: Option<String>) -> DeviceInfo {
        DeviceInfo {
            id: self.id.clone(),
            name: name.to_string(),
            vendor: "Corsair".into(),
            kind,
            driver: DRIVER.into(),
            location: self.location.clone(),
            serial: self.serial.clone(),
            firmware,
            product: None,
        }
    }
}

fn device_kind(kind: Kind) -> DeviceKind {
    match kind {
        Kind::Keyboard => DeviceKind::Keyboard,
        Kind::Mouse => DeviceKind::Mouse,
        Kind::Mousemat => DeviceKind::Mousepad,
        Kind::Headset => DeviceKind::Headset,
        Kind::Stand | Kind::Receiver => DeviceKind::Other,
    }
}

/// A lit device's LEDs as Candela shows them (one zone) and, for each, its index
/// in the device's own frame: the key's index on keyboards (section 9), the zone
/// number on older mice (4.3), its place in the list elsewhere.
#[derive(Clone, Debug, PartialEq)]
struct Lamps {
    index: Vec<u16>,
    zone: ZoneInfo,
}

impl Lamps {
    /// The LEDs of `lights` on a keyboard with layout `region`, in a zone called
    /// `name`; `None` for a device without lighting.
    fn of(lights: Lights, region: Region, name: &str) -> Option<Lamps> {
        let (index, names, places) = match lights {
            Lights::None => return None,
            Lights::OlderKeys(board) => split(keys::older(board, region)),
            Lights::NewerKeys { shape, slots } => split(keys::newer(
                shape,
                region,
                slots.unwrap_or(keys::NEWER_BASE_SLOTS),
            )),
            Lights::MappedKeys { map, .. } => split(keys::mapped(map, region)),
            Lights::Leds(names) | Lights::Padded { names, .. } | Lights::WithMuteLight(names) => (
                (0..names.len() as u16).collect(),
                names.iter().map(|n| n.to_string()).collect(),
                None,
            ),
            Lights::Zones(zones) => (
                zones.iter().map(|&(z, _)| u16::from(z)).collect(),
                zones.iter().map(|&(_, n)| n.to_string()).collect(),
                None,
            ),
        };
        let layout = match (places, index.len()) {
            (Some(points), _) => ZoneLayout::Points { points },
            (None, 1) => ZoneLayout::Single,
            (None, _) => ZoneLayout::Linear,
        };
        let mut zone = ZoneInfo::new(name, index.len(), layout);
        zone.led_names = names;
        Some(Lamps { index, zone })
    }
}

type Split = (Vec<u16>, Vec<String>, Option<Vec<[f32; 2]>>);

fn split(keys: Vec<keys::Key>) -> Split {
    let index = keys.iter().map(|k| k.index).collect();
    let places = keys.iter().map(|k| k.place).collect();
    let names = keys.into_iter().map(|k| k.name).collect();
    (index, names, Some(places))
}

/// The zone name for a device's own lighting.
fn zone_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Keyboard => "Keys",
        _ => "Lighting",
    }
}

// ---- Opening: which collection, which protocol (section 7.1) ----

/// What `open` found on the interface section 2 names.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Choice {
    /// The older protocol on collection `at`, as `variant` lit as `lights`.
    Older {
        at: usize,
        variant: Older,
        lights: Lights,
    },
    /// The newer protocol on collection `at`, lit as `lights`.
    Newer { at: usize, lights: Lights },
    /// Report 02 on whichever of these collections (FF42:0001) has it as an
    /// output report, in order (3.4; corsair-headsets.md 2.1, 3.2).
    Report02 { candidates: Vec<usize> },
    /// The Void family on collection `at`.
    Void { at: usize },
}

/// The collection and protocol for `model`, given the (usage page, usage) of
/// each collection of its interface. The id never decides alone (2.10, 2.11): an
/// interface without the page its protocol needs is left alone, and an id
/// reported with both protocols goes by the page it has.
fn choose(model: &Model, collections: &[(u16, u16)]) -> Result<Choice, String> {
    let find = |page: u16| collections.iter().position(|&(p, _)| p == page);
    // FFC2:0004 takes the older protocol's messages, on interface 1 or 2 by firmware;
    // FFC2:0003, on the interface of the key events, only brings answers
    // (corsair-keyboard-keys.md 2.1, question 17).
    let find_older = || {
        let is = |wanted: fn(u16) -> bool| {
            collections
                .iter()
                .position(|&(p, usage)| p == PAGE_OLDER && wanted(usage))
        };
        is(|usage| usage == 0x0004).or_else(|| is(|usage| usage != 0x0003))
    };
    let place = match model.link {
        // Found by its collections, whatever its number (corsair-headsets.md 2.1,
        // 2.12).
        Link::Report02 { .. }
        | Link::Board { .. }
        | Link::Older { .. }
        | Link::Either { .. } => "any of its USB interfaces".to_string(),
        _ => format!("USB interface {}", model.interface()),
    };
    let missing = |what: &str| {
        let found: Vec<String> = collections
            .iter()
            .map(|&(p, u)| format!("{p:04X}:{u:04X}"))
            .collect();
        format!(
            "no {what} on {place} (its collections, usage page:usage: {}); Candela leaves it alone",
            if found.is_empty() {
                "none".to_string()
            } else {
                found.join(", ")
            }
        )
    };
    match model.link {
        Link::Older { variant, .. } => match find_older() {
            Some(at) => Ok(Choice::Older {
                at,
                variant,
                lights: model.lights,
            }),
            None => Err(missing("collection with usage page FFC2 (older protocol)")),
        },
        Link::Newer { .. } | Link::Receiver => match find(PAGE_NEWER) {
            Some(at) => Ok(Choice::Newer {
                at,
                lights: model.lights,
            }),
            None => Err(missing("collection with usage page FF42 (newer protocol)")),
        },
        // 2.12: usage 01 takes requests; 02, on the next interface, only gives
        // notifications.
        Link::Board { .. } => match collections.iter().position(|&c| c == (PAGE_NEWER, 0x0001)) {
            Some(at) => Ok(Choice::Newer {
                at,
                lights: model.lights,
            }),
            None => Err(missing("collection FF42:0001 (newer protocol)")),
        },
        Link::Either {
            older,
            older_lights,
        } => match (find_older(), find(PAGE_NEWER)) {
            (Some(at), None) => Ok(Choice::Older {
                at,
                variant: older,
                lights: older_lights,
            }),
            (None, Some(at)) => Ok(Choice::Newer {
                at,
                lights: model.lights,
            }),
            // The description doesn't say which to take then (question 13).
            (Some(_), Some(_)) => Err(format!(
                "{} has both an FFC2 and an FF42 collection; the description doesn't say which protocol \
                 to use then, so Candela leaves it alone",
                model.name
            )),
            (None, None) => Err(missing("collection with usage page FFC2 or FF42")),
        },
        // corsair-headsets.md 2.1 and 2.3: only an interface with both FF42:0001
        // (requests and replies) and FF42:0002 (notifications); the requests go to
        // the first. Any other vendor page, FF58 and FF13 among them, is left alone.
        Link::Report02 { .. } => {
            let has = |usage: u16| collections.contains(&(PAGE_NEWER, usage));
            let candidates: Vec<usize> = (0..collections.len())
                .filter(|&i| collections[i] == (PAGE_NEWER, 0x0001))
                .collect();
            if has(0x0001) && has(0x0002) {
                Ok(Choice::Report02 { candidates })
            } else {
                Err(missing("pair of collections FF42:0001 and FF42:0002"))
            }
        }
        Link::Void { .. } => match collections.iter().position(|&c| c == (PAGE_VOID, 0x0001)) {
            Some(at) => Ok(Choice::Void { at }),
            None => Err(missing(
                "collection with usage page FFC5, usage 01 (Void family)",
            )),
        },
    }
}

/// The interface of a headset or its receiver (corsair-headsets.md 2.1): the
/// lowest-numbered one with both FF42:0001 and FF42:0002, given each
/// collection's interface number, usage page and usage.
fn headset_interface(collections: &[(i32, u16, u16)]) -> Option<i32> {
    let mut numbers: Vec<i32> = collections.iter().map(|c| c.0).collect();
    numbers.sort_unstable();
    numbers.dedup();
    numbers.into_iter().find(|&n| {
        [0x0001, 0x0002]
            .iter()
            .all(|&usage| collections.contains(&(n, PAGE_NEWER, usage)))
    })
}

/// The length, without the report id, of output report `id` in an application
/// collection whose usage page `page` accepts, from report descriptor `desc`.
fn output_len(desc: &[u8], id: u8, page: impl Fn(u16) -> bool) -> Result<Option<usize>, String> {
    let fields = descriptor::parse(desc).map_err(|e| format!("its report descriptor: {e}"))?;
    let bits = fields
        .iter()
        .filter(|f| {
            f.kind == descriptor::Kind::Output
                && f.report == id
                && f.collections
                    .first()
                    .is_some_and(|c| c.kind == APPLICATION && page((c.usage >> 16) as u16))
        })
        .map(|f| f.end())
        .max();
    Ok(bits.map(|b| b.div_ceil(8) as usize))
}

fn report_descriptor(dev: &hid_util::HidHandle) -> Result<Vec<u8>, String> {
    let mut desc = vec![0u8; DESCRIPTOR_MAX];
    let n = dev
        .get_report_descriptor(&mut desc)
        .map_err(|e| format!("reading its report descriptor: {e}"))?;
    desc.truncate(n);
    Ok(desc)
}

/// A reason a device is left alone in plain words; the details (what of its
/// description it lacks) go to the log, for a report.
pub(crate) fn left_alone(detail: impl std::fmt::Display) -> String {
    tracing::info!("Corsair peripheral left alone: {detail}");
    "it answers in a way Candela doesn't know, so it is left alone".into()
}

/// The newer protocol's message length S: the output report without report id of
/// the FF42 collection (3.2).
fn newer_len(desc: &[u8]) -> Result<usize, String> {
    match output_len(desc, 0, |p| p == PAGE_NEWER)? {
        Some(len) if len >= gate::MIN_LEN => Ok(len),
        Some(len) => Err(left_alone(format!("its FF42 output report is only {len} bytes long"))),
        None => Err(left_alone("its FF42 collection has no output report without a report id (section 3.2)")),
    }
}

/// The Void family's report lengths with their report id (4.8); 0 where the
/// descriptor has no such output report.
fn void_lens(desc: &[u8], leds: u8) -> Result<gate::Void, String> {
    let len = |id: u8| -> Result<usize, String> {
        Ok(output_len(desc, id, |p| p == PAGE_VOID)?.map_or(0, |n| n + 1))
    };
    Ok(gate::Void {
        c8: len(0xC8)?,
        cb: len(0xCB)?,
        c9: len(0xC9)?,
        leds,
    })
}

/// The model for an interface `vid:pid` that matched an entry for `entry_pid`.
/// The entry's id decides: a device rule opens a new id as the device it names,
/// and then without the settings the device keeps ([`models::find_for_rule`]).
/// Neither id may be one this driver never opens (2.10, 2.7, 2.9).
fn model_for(vid: u16, pid: u16, entry_pid: Option<u16>) -> Result<&'static Model, String> {
    let id = entry_pid.unwrap_or(pid);
    if models::never_opened(vid, pid) || models::never_opened(VID, id) {
        tracing::info!("{vid:04x}:{pid:04x} is never opened (section 2.10 of the description)");
        return Err(format!("{vid:04x}:{pid:04x} is a device this driver never opens"));
    }
    let model = if (vid, pid) == (VID, id) { models::find(id) } else { models::find_for_rule(id) };
    model.ok_or_else(|| format!("no Corsair peripheral with id 1b1c:{id:04x}"))
}

/// What [`open`] makes of a device with the real ids `vid`:`pid` that `entry`
/// matched, by its own checks before anything is opened: `None`, refused; else
/// whether settings are offered and written (`crate::rules`' table of drivers
/// with settings).
#[cfg(test)]
pub(crate) fn settings_for(vid: u16, pid: u16, entry: &SupportedDevice) -> Option<bool> {
    let model = model_for(vid, pid, entry.pid).ok()?;
    Some(matches!(model.link, Link::Report02 { audio, .. } if audio.settings))
}

/// Opens one matched interface: picks its collection and protocol (section 7.1),
/// reads what the protocol needs and builds the device.
pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, entry: &'static SupportedDevice) -> Opened {
    let fail = |e: String| (Err(e), Vec::new());
    let model = match model_for(info.vendor_id(), info.product_id(), entry.pid) {
        Ok(m) => m,
        Err(e) => return fail(e),
    };
    let number = match (entry.interface, model.link) {
        // An older device's: the one with FFC2:0004, which depends on its firmware
        // (corsair-keyboard-keys.md question 17).
        (_, Link::Older { .. } | Link::Either { .. }) => None,
        (Some(n), _) => Some(n),
        // A headset's: the one with the FF42 pair, whatever its number
        // (corsair-headsets.md 2.1).
        (None, Link::Report02 { .. }) => None,
        // A keyboard's of 2.12: the one with FF42:0001.
        (None, Link::Board { .. }) => None,
        (None, _) => Some(model.interface()),
    };
    let key = hid_util::physical_key(info);
    let whole: Vec<&hidapi::DeviceInfo> = api
        .device_list()
        .filter(|i| {
            i.vendor_id() == info.vendor_id()
                && i.product_id() == info.product_id()
                && hid_util::physical_key(i) == key
        })
        .collect();
    // Where a keyboard reports its keys (corsair-keyboard-keys.md 2.1).
    let events = |at: (u16, u16)| {
        whole
            .iter()
            .find(|i| (i.usage_page(), i.usage()) == at)
            .map(|i| i.path())
    };
    let all: Vec<&hidapi::DeviceInfo> = whole
        .iter()
        .copied()
        .filter(|i| number.is_none_or(|n| i.interface_number() == n))
        .collect();
    let siblings: Vec<&hidapi::DeviceInfo> = match (number, model.link) {
        (Some(_), _) | (None, Link::Board { .. }) => all,
        // Section 2's interface first, for a device whose usages say nothing.
        (None, Link::Older { .. } | Link::Either { .. }) => {
            let mut all = all;
            all.sort_by_key(|i| i.interface_number() != model.interface());
            all
        }
        (None, _) => {
            let listed: Vec<(i32, u16, u16)> = all
                .iter()
                .map(|i| (i.interface_number(), i.usage_page(), i.usage()))
                .collect();
            match headset_interface(&listed) {
                Some(n) => all
                    .into_iter()
                    .filter(|i| i.interface_number() == n)
                    .collect(),
                // `choose` names every collection it has.
                None => all,
            }
        }
    };
    let collections: Vec<(u16, u16)> = siblings
        .iter()
        .map(|i| (i.usage_page(), i.usage()))
        .collect();
    let choice = match choose(model, &collections) {
        Ok(c) => c,
        Err(e) => {
            tracing::info!("Corsair {}: {e}", model.name);
            return fail(e);
        }
    };
    let opened = match choice {
        Choice::Older {
            at,
            variant,
            lights,
        } => {
            let io = match hid_util::open_path(api, siblings[at].path()) {
                Ok(io) => io,
                Err(e) => return fail(e),
            };
            older::OlderDevice::connect(
                io,
                model,
                variant,
                lights,
                Meta::of(siblings[at]),
                Timing::REAL,
                Clock::default(),
            )
            .map(|(mut d, notes)| {
                d.hear_keys(model.pid, events(extra::EVENTS_OLDER));
                (Box::new(d) as Box<dyn candela_core::Device>, notes)
            })
        }
        Choice::Newer { at, lights } => {
            let events = events(extra::EVENTS_NEWER);
            open_newer(api, siblings[at], model, lights, events)
        }
        Choice::Report02 { candidates } => open_report02(api, &siblings, &candidates, model),
        Choice::Void { at } => open_void(api, siblings[at], model),
    };
    match opened {
        Ok((device, notes)) => (Ok(device), notes),
        Err(e) => fail(format!("{}: {e}", model.name)),
    }
}

type Built = Result<(Box<dyn candela_core::Device>, Vec<String>), String>;

fn open_newer(
    api: &HidApi,
    info: &hidapi::DeviceInfo,
    model: &'static Model,
    lights: Lights,
    events: Option<&std::ffi::CStr>,
) -> Built {
    let io = hid_util::open_path(api, info.path())?;
    let len = newer_len(&report_descriptor(&io)?)?;
    let shape = newer::Framing {
        report_id: 0x00,
        len,
    };
    newer::NewerDevice::connect(
        io,
        shape,
        model,
        lights,
        Meta::of(info),
        Timing::REAL,
        Clock::default(),
    )
    .map(|(mut d, notes)| {
        d.hear_keys(events);
        (Box::new(d) as Box<dyn candela_core::Device>, notes)
    })
}

fn open_report02(
    api: &HidApi,
    siblings: &[&hidapi::DeviceInfo],
    candidates: &[usize],
    model: &'static Model,
) -> Built {
    if !matches!(model.link, Link::Report02 { .. }) {
        return Err("not a headset".into());
    }
    let mut tried: Vec<&std::ffi::CStr> = Vec::new();
    for &at in candidates {
        let info = siblings[at];
        // On Linux every collection of the interface is one hidraw node.
        if tried.contains(&info.path()) {
            continue;
        }
        tried.push(info.path());
        let io = hid_util::open_path(api, info.path())?;
        let desc = report_descriptor(&io)?;
        let accept = |p: u16| p == PAGE_NEWER;
        if let Some(len) = output_len(&desc, 0x02, accept)?.filter(|&n| n >= gate::MIN_LEN) {
            let shape = newer::Framing {
                report_id: 0x02,
                len,
            };
            return newer::NewerDevice::connect(
                io,
                shape,
                model,
                model.lights,
                Meta::of(info),
                Timing::REAL,
                Clock::default(),
            )
            .map(|(d, notes)| (Box::new(d) as Box<dyn candela_core::Device>, notes));
        }
    }
    Err(left_alone("its FF42:0001 collection has no output report 02 (section 3.4)"))
}

fn open_void(api: &HidApi, info: &hidapi::DeviceInfo, model: &'static Model) -> Built {
    let Link::Void { leds, battery } = model.link else {
        return Err("not a Void-family headset".into());
    };
    let io = hid_util::open_path(api, info.path())?;
    let lens = void_lens(&report_descriptor(&io)?, leds)?;
    void::VoidDevice::connect(
        io,
        lens,
        model,
        battery,
        Meta::of(info),
        Timing::REAL,
        Clock::default(),
    )
    .map(|(d, notes)| (Box::new(d) as Box<dyn candela_core::Device>, notes))
}
