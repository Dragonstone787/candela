//! HyperX microphones, keyboards, mice and mousepads, and the lights of the Cloud
//! Flight 2 headset, over HID (and on Linux,
//! for the microphones whose lighting interface has no hidraw node, over USB
//! control transfers).
//!
//! Written from the clean-room description `docs/protocols/hyperx.md` (the
//! section numbers below are that file's) and Candela's own code. Every product
//! is experimental until it has been tried on hardware.
//!
//! # Protocol
//!
//! Five message families (section 4), none with a checksum:
//!
//! | Variant | Products | Messages |
//! |---|---|---|
//! | F | QuadCast S, DuoCast, QuadCast 2, Alloy Elite 2, Origins, Origins 60 and 65, Pulsefire Haste, Fury Ultra, Pulsefire Mats | feature reports: start `04 F2 … NN`, then NN colour messages of sixteen slots `81 R G B` ([`variant_f`]) |
//! | R | QuadCast 2 S, SoloCast 2 Pro, FlipCast, Origins 2 65, 2 Pro 65 and 2 1800, Eve 1800, Alloy Rise and Rise 75 (wired), Pulsefire Haste 2, 2 S, 2 Pro, 2 Mini and 2 Core Wireless, Saga, Saga Pro, Cloud Flight 2 | output reports: identity `10 01`, start `44 01 NN 00`, chunks `44 02 II 00` of 20 colours, each acknowledged ([`variant_r`]) |
//! | P | Alloy Elite RGB, FPS RGB, Pulsefire Surge, FPS Pro, Core, Raid | feature report 7: key planes `07 16 CC A0`, the Elite RGB's extra block, the Surge's ring `07 14 00 A0`, the mice's colours `07 0A … A0` ([`variant_p`]) |
//! | D | Pulsefire Dart, Haste Wireless | output reports: zone colour `D2 ZZ 00 08 RGB RGB 64 00`; the Dart's battery `51` ([`variant_d`]) |
//! | C | Alloy Origins Core | output reports: identity `10`, then a 380-byte planar buffer in chunks `A2 SS 00 LL` ([`variant_c`]) |
//!
//! # Nothing is saved
//!
//! Every message Candela sends is live (section 6). Every report passes
//! [`gate::Gate::check`] right before the one write in [`Port::send`]: the port's
//! ids must be the product's (never a microphone's audio device, never an id the
//! driver doesn't open), and the report must be one of the variant's messages of
//! section 11's first paragraph, in the product's own shape. The stored
//! animations, profiles, brightness, DPI and save commands of section 11 can't
//! get through. The audio devices whose mute report is read are held behind
//! [`mute::InputOnly`], which can't write at all.
//!
//! # Sequences (section 7)
//!
//! Opening matches exact USB ids only (vendor ids 0951 and 03F0 are shared with
//! other products), leaves a device with a LampArray collection to the
//! Dynamic Lighting driver, and reads the identity of variants R and C: the
//! LED count and ids (R) and the layout (C) are checked before any colour, and a
//! device that doesn't match isn't driven. Frames go out whole, as often as
//! section 7.4 asks; stopping sends nothing, so each device shows its own
//! lighting again (the Dart and Haste Wireless keep Candela's last colour until
//! they lose power: section 7.5).
//!
//! # Guesses and quirks
//!
//! - Where the sources differ, open questions 1 to 4 choose: SR's Haste form,
//!   OR's Fury Ultra start message, two corners on the Pulsefire Mats, A0.
//! - On Linux the keyboards, the Haste and the Kingston mat use their vendor
//!   collection's hidraw node, else OR's interface (open questions 6 and 22).
//!   The microphones use interface 0's hidraw node when it has an interrupt IN
//!   endpoint, else control transfers on interface 0 (open question 7).
//! - A wireless mouse of variant R that doesn't acknowledge sleeps: frames pause
//!   and it is asked every 3 seconds (section 7.6).
//! - The products of section 16.2 are found by their collection alone, on any
//!   interface, and like every variant R device they get no colour until their
//!   identity names them and their LED count. An update mode's collection
//!   (000C:0001) never matches.
//! - Yen and Ro have no cell of their own next to a wide Backspace and right
//!   Shift: their slots show the colour of those keys ([`layout::Lamps`]).
//! - While a QuadCast 2 or 2 S is muted, its lights are sent black.

use crate::SupportedDevice;
use crate::descriptors::Opened;
use crate::hid_lamparray::descriptor;
use crate::hid_util::{self, HidIo, classify};
use candela_core::device::Battery;
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, Resend, Rgb, ZoneInfo,
};
use hidapi::HidApi;
use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

mod gate;
mod layout;
mod models;
mod mute;
#[cfg(test)]
mod tests;
mod usb;
mod variant_c;
mod variant_d;
mod variant_f;
mod variant_p;
mod variant_r;

use models::{Fallback, Id, Kind, Planes, Product, Reach, Variant};
/// The ids this driver never opens, for the rules' registry ([`crate::rules::NEVER_OPEN`]).
pub(crate) use models::NEVER_OPEN;

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "hyperx";

const SUPPORTED_ALL: [SupportedDevice; models::IDS.len()] = models::supported();

/// Devices handled by this driver (section 2), one entry per USB id.
pub const SUPPORTED: &[SupportedDevice] = &SUPPORTED_ALL;

const LAMP_ARRAY_PAGE: u16 = 0x59;
/// Input reports read while waiting for one reply, skipping the others.
const READS: usize = 32;
/// The longest input report read (longer ones are cut; nothing past byte 64 is
/// read).
const READ_LEN: usize = 256;
/// Section 5's back-off: this many failed frames within [`FAILURE_WINDOW`]...
const FAILURES_DRAIN: usize = 5;
const FAILURES_PAUSE: usize = 10;
const FAILURE_WINDOW: Duration = Duration::from_secs(10);

const NOTE_NGENUITY: &str = "HyperX NGENUITY (and NGENUITY Legacy) drive this device too: while \
    one of them runs, the lights flicker between the two. Quit it while Candela drives the lights.";
const NOTE_RETURNS: &str = "Candela saves nothing on the device. When Candela stops, the device \
    shows its own lighting again after a moment.";
const NOTE_KEEPS: &str = "Candela saves nothing on the mouse, but the mouse has no timeout of its \
    own: when Candela stops, it keeps Candela's last colour until it loses power.";
const NOTE_MUTE: &str = "While the microphone is muted, Candela shows its lights dark. It knows \
    the mute state from the first change the microphone reports.";
const NOTE_NO_MUTE: &str = "The mute state isn't shown: Candela didn't find this microphone's \
    audio device, couldn't open it, or can't tell which one it is (with several of these \
    microphones).";
const NOTE_BRIGHTNESS: &str = "The QuadCast 2's light has no colour: it shows the brightness of \
    Candela's colours.";
/// A wireless mouse of variant R on battery: once its frame hasn't changed for
/// this long, it goes out this often only, well within the gaps of about 5 s that
/// let a device's own lighting back in (section 7.4).
const SETTLED: Duration = Duration::from_secs(5);
const SETTLED_EVERY: Duration = Duration::from_secs(1);
const NOTE_HEADSET: &str = "Candela drives this headset's lights only: its battery, microphone and \
    audio settings aren't supported.";
const NOTE_SLEEP_HEADSET: &str = "Wireless: while the headset is off or out of range, updates pause; \
    Candela asks it every 3 seconds and sends the current colours as soon as it answers.";
const NOTE_SLEEP: &str = "Wireless: while the mouse sleeps, updates pause; Candela asks it every \
    3 seconds and sends the current colours as soon as it answers.";

/// The two kinds of report Candela sends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pipe {
    Output,
    Feature,
}

/// One report as hidapi takes it: byte 0 is the report id (00 without one).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Report {
    pipe: Pipe,
    bytes: Vec<u8>,
}

/// Pauses between messages and how long replies may take (section 8).
#[derive(Clone, Copy, Debug)]
struct Timing {
    /// After each variant F and C message (SR pauses 1 ms for the Origins 65).
    stream_gap: Duration,
    /// Between the Elite RGB's planes (OR: 5 ms) ...
    elite_gap: Duration,
    /// ... and between the FPS RGB's (OR: 10 ms) and the P mice's messages.
    plane_gap: Duration,
    /// After each variant D message (OR: 2 ms).
    zone_gap: Duration,
    /// How long a variant R mouse may take to acknowledge ...
    ack_mouse: Duration,
    /// ... and everything else.
    ack_other: Duration,
    /// How often a sleeping variant R mouse is asked again (section 7.6).
    probe: Duration,
    /// How long frames pause after ten failed ones (section 5).
    pause: Duration,
    /// How often the Dart's battery is read (Candela's choice).
    battery: Duration,
}

impl Timing {
    const REAL: Timing = Timing {
        stream_gap: Duration::from_millis(1),
        elite_gap: Duration::from_millis(5),
        plane_gap: Duration::from_millis(10),
        zone_gap: Duration::from_millis(2),
        ack_mouse: models::ACK_MOUSE,
        ack_other: models::ACK_OTHER,
        probe: Duration::from_secs(3),
        pause: Duration::from_secs(5),
        battery: Duration::from_secs(60),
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

/// Time source for the sleep, back-off and battery timers; tests swap in a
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

/// A HID handle (or the microphones' control link) with the pacing and the
/// allow-list.
struct Port<I: HidIo> {
    io: I,
    gate: gate::Gate,
    gap: Duration,
    last_tx: Option<Instant>,
}

impl<I: HidIo> Port<I> {
    fn new(io: I, gate: gate::Gate) -> Self {
        Self {
            io,
            gate,
            gap: Duration::ZERO,
            last_tx: None,
        }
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

    /// The only write: `r` must pass the allow-list right before it goes out.
    fn send(&mut self, r: &Report) -> DeviceResult<()> {
        self.gate
            .check(r)
            .map_err(|why| DeviceError::Protocol(format!("Candela refused to send it: {why}")))?;
        self.pace();
        let sent = match r.pipe {
            Pipe::Output => self.io.write(&r.bytes).map(drop),
            Pipe::Feature => self.io.send_feature_report(&r.bytes),
        }
        .map_err(classify);
        self.last_tx = Some(Instant::now());
        if sent.is_err() {
            self.gate.reset();
        }
        sent
    }

    /// Reads input reports until `accept` takes one, for at most `wait` (and
    /// [`READS`] reports); the others are skipped (section 3.2: `FB` reports,
    /// other replies and acknowledgements).
    fn read_until<T>(
        &mut self,
        wait: Duration,
        mut accept: impl FnMut(&[u8]) -> Option<T>,
    ) -> DeviceResult<Option<T>> {
        let deadline = Instant::now() + wait;
        let mut buf = [0u8; READ_LEN];
        for _ in 0..READS {
            let left = deadline.saturating_duration_since(Instant::now());
            match self
                .io
                .read_timeout(&mut buf, millis(left))
                .map_err(classify)
            {
                Ok(n) => {
                    if let Some(t) = accept(&buf[..n.min(buf.len())]) {
                        return Ok(Some(t));
                    }
                }
                Err(DeviceError::Timeout) => return Ok(None),
                Err(e) => return Err(e),
            }
        }
        Ok(None)
    }

    /// The input reports waiting, without waiting for more.
    fn drain(&mut self) -> DeviceResult<Vec<Vec<u8>>> {
        let mut out = Vec::new();
        let mut buf = [0u8; READ_LEN];
        for _ in 0..READS {
            match self.io.read_timeout(&mut buf, 0).map_err(classify) {
                Ok(n) => out.push(buf[..n.min(buf.len())].to_vec()),
                Err(DeviceError::Timeout) => break,
                Err(e) => return Err(e),
            }
        }
        Ok(out)
    }
}

/// Where the device was found.
struct Meta {
    id: String,
    location: String,
    serial: Option<String>,
    /// The USB release number (bcdDevice).
    release: u16,
}

/// Why a variant R frame didn't get through.
enum Failed {
    /// No acknowledgement in time: asleep, busy or gone (section 5).
    Silent,
    /// The device answered with this result code.
    Refused(u8),
    Io(DeviceError),
}

/// One HyperX device.
pub struct HyperX<I: HidIo> {
    port: Port<I>,
    product: &'static Product,
    info: DeviceInfo,
    zones: Vec<ZoneInfo>,
    /// The address of each LED of the frame (see [`layout`]).
    addresses: Vec<u16>,
    /// Addresses that show another address's colour ([`layout::Lamps::follow`]).
    follow: Vec<(u16, u16)>,
    /// The length of the colour list the messages are built from.
    space: usize,
    /// Variant R: the LED count the device reported; the slots past it stay 00.
    reported: Option<u8>,
    lengths: variant_r::Lengths,
    timing: Timing,
    clock: Clock,
    /// The last frame the service gave.
    last: Option<Vec<Rgb>>,
    /// When the frame last changed.
    changed_at: Option<Instant>,
    /// When a whole frame last went out.
    sent_at: Option<Instant>,
    /// The service asked for the next frame to go out even if unchanged.
    forced: bool,
    /// Variant R mice: no acknowledgement came, and when to ask again.
    asleep: bool,
    next_probe: Option<Instant>,
    /// Variant R mice that were asleep at open: their identity is read first.
    identity_pending: bool,
    /// Why the device mustn't be driven, when its identity, read once it woke,
    /// didn't match: nothing more is sent.
    refused: Option<String>,
    /// Variant R: when recent frames failed, and how long frames pause.
    failures: Vec<Instant>,
    paused_until: Option<Instant>,
    mute: Option<mute::Mute>,
    /// The QuadCast 2 and 2 S without a mute reader.
    mute_missing: bool,
    battery: Option<Battery>,
    next_battery: Option<Instant>,
    /// A battery read went out and no reply came yet.
    battery_asked: bool,
}

impl<I: HidIo> HyperX<I> {
    /// Runs the open sequence (section 7.1) and builds the device. `Err` when it
    /// mustn't be driven: an identity that doesn't match, or none where one is
    /// needed.
    fn connect(
        port: Port<I>,
        row: &'static Id,
        meta: Meta,
        lengths: variant_r::Lengths,
        timing: Timing,
        clock: Clock,
        mute: Option<mute::Mute>,
    ) -> Result<(Self, Vec<String>), String> {
        let product = row.product;
        let kind = match product.kind {
            Kind::Microphone => DeviceKind::Other,
            Kind::Keyboard => DeviceKind::Keyboard,
            Kind::Mouse => DeviceKind::Mouse,
            Kind::Mousepad => DeviceKind::Mousepad,
            Kind::Headset => DeviceKind::Headset,
        };
        let info = DeviceInfo {
            id: meta.id,
            name: format!("HyperX {}", product.name),
            vendor: "HyperX".into(),
            kind,
            driver: DRIVER.into(),
            location: meta.location,
            serial: meta.serial,
            firmware: None,
            product: None,
        };
        let mut port = port;
        port.gap = match product.variant {
            Variant::F(_) | Variant::C => timing.stream_gap,
            Variant::P(Planes::Keys { extra: true }) => timing.elite_gap,
            Variant::P(_) => timing.plane_gap,
            Variant::D(_) => timing.zone_gap,
            Variant::R(_) => Duration::ZERO,
        };
        let mut d = Self {
            port,
            product,
            info,
            zones: Vec::new(),
            addresses: Vec::new(),
            follow: Vec::new(),
            space: 0,
            reported: None,
            lengths,
            timing,
            clock,
            last: None,
            changed_at: None,
            sent_at: None,
            forced: false,
            asleep: false,
            next_probe: None,
            identity_pending: false,
            refused: None,
            failures: Vec::new(),
            paused_until: None,
            mute_missing: product.mute_from.is_some() && mute.is_none(),
            mute,
            battery: None,
            next_battery: None,
            battery_asked: false,
        };
        let mut notes = Vec::new();
        let mut abnt2 = false;
        match product.variant {
            Variant::R(_) => d.open_identity()?,
            Variant::C => {
                abnt2 = d.open_layout(&mut notes)?;
                d.info.firmware = Some(format!(
                    "{:02X}.{:02X}",
                    meta.release >> 8,
                    meta.release & 0xFF
                ));
            }
            Variant::D(z) if z.battery => {
                if let Err(e) = d.read_battery() {
                    tracing::debug!("{}: battery not read at open: {e}", d.info.name);
                }
            }
            _ => {}
        }
        let lamps = layout::lamps(product.board, abnt2);
        d.space = lamps.space();
        d.zones = lamps.zones;
        d.addresses = lamps.addresses;
        d.follow = lamps.follow;
        Ok((d, notes))
    }

    fn ack_wait(&self) -> Duration {
        if self.product.kind == Kind::Mouse {
            self.timing.ack_mouse
        } else {
            self.timing.ack_other
        }
    }

    /// Section 7.1 step 3: the identity, checked before any colour. A wireless
    /// mouse that doesn't answer sleeps: it is asked again before its first frame.
    fn open_identity(&mut self) -> Result<(), String> {
        match self.read_identity() {
            Ok(Some(ident)) => self.accept_identity(&ident),
            Ok(None) if self.product.wireless => {
                tracing::info!(
                    "{}: no identity reply; it probably sleeps, it is asked again",
                    self.info.name
                );
                self.asleep = true;
                self.identity_pending = true;
                Ok(())
            }
            // Not driven unchecked; whether the Origins 2 65 answers at all isn't
            // described (OR reads nothing from it: open question 27).
            Ok(None) => Err(format!(
                "{} didn't answer its identity request; Candela doesn't drive it without \
                 checking its LED count",
                self.info.name
            )),
            Err(e) => Err(format!("{}: identity request: {e}", self.info.name)),
        }
    }

    fn read_identity(&mut self) -> DeviceResult<Option<variant_r::Identity>> {
        let request = variant_r::identity(&self.lengths);
        self.port.send(&request)?;
        let wait = self.ack_wait();
        self.port.read_until(wait, variant_r::identity_reply)
    }

    /// Whether the identity is this product's: its vendor and product id (any of
    /// the product's ids: a receiver may report the mouse's, open question 25)
    /// and its LED count.
    fn accept_identity(&mut self, ident: &variant_r::Identity) -> Result<(), String> {
        let Variant::R(a) = self.product.variant else {
            return Ok(());
        };
        if !models::reports_as(self.product, ident.vid, ident.pid) {
            return Err(format!(
                "{} reports the ids {:04x}:{:04x}, which aren't this product's; Candela doesn't \
                 drive it",
                self.info.name, ident.vid, ident.pid
            ));
        }
        if ident.leds != a.leds && Some(ident.leds) != a.leds_or {
            return Err(format!(
                "{} reports {} LEDs where Candela knows {}; Candela doesn't drive it",
                self.info.name, ident.leds, a.leds
            ));
        }
        self.info.firmware = Some(ident.firmware_text());
        self.reported = Some(ident.leds);
        self.identity_pending = false;
        tracing::info!(
            "{}: firmware {}, {} LEDs, layout {:02X}",
            self.info.name,
            ident.firmware_text(),
            ident.leds,
            ident.layout
        );
        Ok(())
    }

    /// Section 7.1 step 4: the Origins Core's layout byte. Returns whether it is
    /// an ABNT2 board.
    fn open_layout(&mut self, notes: &mut Vec<String>) -> Result<bool, String> {
        let name = self.info.name.clone();
        let reply = self
            .port
            .send(&variant_c::identity())
            .and_then(|()| {
                let wait = self.timing.ack_other;
                self.port.read_until(wait, variant_c::identity_reply)
            })
            .map_err(|e| format!("{name}: identity request: {e}"))?;
        let Some(ident) = reply else {
            return Err(format!(
                "{name} didn't answer its identity request; Candela doesn't drive it without \
                 knowing its layout"
            ));
        };
        tracing::info!("{name}: {:?}, layout {:02X}", ident.name, ident.layout);
        match ident.layout {
            variant_c::ANSI => Ok(false),
            variant_c::ABNT2 => Ok(true),
            other => {
                notes.push(format!(
                    "{name} reports layout {other:02X}, which Candela doesn't know; it is lit \
                     as a US board"
                ));
                Ok(false)
            }
        }
    }

    /// The colours by address for `frame`: black while the microphone is muted;
    /// the QuadCast 2's brightness in the red byte.
    fn by_address(&self, frame: &[Rgb]) -> Vec<Rgb> {
        let mut out = vec![Rgb::BLACK; self.space];
        if self.mute.as_ref().is_some_and(mute::Mute::muted) {
            return out;
        }
        for (&address, &c) in self.addresses.iter().zip(frame) {
            if let Some(slot) = out.get_mut(usize::from(address)) {
                *slot = if self.product.brightness_only {
                    variant_f::brightness(c)
                } else {
                    c
                };
            }
        }
        for &(address, from) in &self.follow {
            out[usize::from(address)] = out[usize::from(from)];
        }
        if let Some(leds) = self.reported {
            out.truncate(usize::from(leds));
        }
        out
    }

    /// Sends `frame` whole, as its variant does.
    fn send_frame(&mut self, frame: &[Rgb]) -> DeviceResult<()> {
        let colours = self.by_address(frame);
        let reports = match self.product.variant {
            Variant::F(s) => std::iter::once(variant_f::start(&s))
                .chain((0..s.messages).map(|n| variant_f::colours(&s, n, &colours)))
                .collect(),
            Variant::R(a) => return self.send_acked(&a, &colours),
            Variant::P(p) => variant_p::frame(&p, &colours),
            Variant::D(z) => variant_d::frame(&z, &colours),
            Variant::C => variant_c::chunks(&variant_c::buffer(&colours)),
        };
        for r in &reports {
            self.port.send(r)?;
        }
        self.sent_at = Some(self.clock.now());
        Ok(())
    }

    /// A variant R frame (section 7.3): the start message, then each chunk,
    /// each acknowledged. A sleeping mouse is only asked every few seconds; ten
    /// failed frames within 10 s pause the frames for 5 s (section 5). Only
    /// silence means asleep: what a receiver answers for a sleeping mouse isn't
    /// described, and a refusal counts as a failed frame (open question 34).
    fn send_acked(&mut self, a: &models::Acked, colours: &[Rgb]) -> DeviceResult<()> {
        let now = self.clock.now();
        if let Some(until) = self.paused_until {
            if now < until {
                return Ok(());
            }
            self.paused_until = None;
        }
        if self.asleep {
            if self.next_probe.is_some_and(|t| now < t) {
                return Ok(());
            }
            self.next_probe = Some(now + self.timing.probe);
            if self.identity_pending {
                match self.read_identity()? {
                    Some(ident) => {
                        if let Err(why) = self.accept_identity(&ident) {
                            // For good: the service ends the session after a few
                            // of these errors, and nothing more goes out.
                            tracing::warn!("{why}");
                            self.refused = Some(why.clone());
                            return Err(DeviceError::Unsupported(why));
                        }
                    }
                    None => return Ok(()),
                }
            }
        }
        match self.acked_frame(a, colours) {
            Ok(()) => {
                if self.asleep {
                    tracing::info!("{}: answers again", self.info.name);
                }
                self.asleep = false;
                self.sent_at = Some(self.clock.now());
                Ok(())
            }
            Err(Failed::Silent) if self.product.wireless => {
                if !self.asleep {
                    tracing::info!("{}: no acknowledgement, it probably sleeps", self.info.name);
                }
                self.asleep = true;
                self.next_probe = Some(now + self.timing.probe);
                Ok(())
            }
            Err(failed) => {
                self.failed(now)?;
                Err(match failed {
                    Failed::Silent => DeviceError::Timeout,
                    Failed::Refused(code) => DeviceError::Protocol(format!(
                        "the frame was refused (result {code:02X}); it goes out whole again"
                    )),
                    Failed::Io(e) => e,
                })
            }
        }
    }

    fn acked_frame(&mut self, a: &models::Acked, colours: &[Rgb]) -> Result<(), Failed> {
        // A late acknowledgement of an earlier frame isn't one of this frame's.
        self.port.drain().map_err(Failed::Io)?;
        let start = variant_r::start(a, &self.lengths);
        self.acked(&start)?;
        for i in 0..a.chunks {
            let chunk = variant_r::chunk(a, i, colours, &self.lengths);
            self.acked(&chunk)?;
        }
        Ok(())
    }

    /// Sends `request` and waits for its acknowledgement.
    fn acked(&mut self, request: &Report) -> Result<(), Failed> {
        self.port.send(request).map_err(Failed::Io)?;
        let wait = self.ack_wait();
        let head = [request.bytes[0], request.bytes[1]];
        match self
            .port
            .read_until(wait, |r| variant_r::ack(r, &head))
            .map_err(Failed::Io)?
        {
            Some(variant_r::Ack::Accepted) => Ok(()),
            Some(variant_r::Ack::Refused(code)) => Err(Failed::Refused(code)),
            None => Err(Failed::Silent),
        }
    }

    /// Counts a failed variant R frame (section 5): after five within 10 s the
    /// reports waiting are dropped, after ten the frames pause for 5 s (another
    /// program, NGENUITY most likely, probably drives the device).
    fn failed(&mut self, now: Instant) -> DeviceResult<()> {
        self.failures
            .retain(|&t| now.saturating_duration_since(t) < FAILURE_WINDOW);
        self.failures.push(now);
        if self.failures.len() == FAILURES_DRAIN {
            self.port.drain()?;
        }
        if self.failures.len() >= FAILURES_PAUSE {
            tracing::warn!(
                "{}: ten frames failed within 10 s; pausing 5 s (does NGENUITY drive it?)",
                self.info.name
            );
            self.failures.clear();
            self.paused_until = Some(now + self.timing.pause);
        }
        Ok(())
    }

    /// The Dart's events and replies that came by themselves; whether it woke.
    fn read_events(&mut self) -> DeviceResult<bool> {
        let mut woke = false;
        for report in self.port.drain()? {
            if let Some(b) = variant_d::battery_reply(&report) {
                self.battery = Some(b);
                self.battery_asked = false;
            }
            match variant_d::event(&report) {
                Some(variant_d::Event::Wakes) => woke = true,
                Some(variant_d::Event::Sleeps) => {
                    tracing::debug!("{}: going to sleep", self.info.name);
                    // No old level while it sleeps; the next read brings it back.
                    self.battery = None;
                }
                None => {}
            }
        }
        Ok(woke)
    }

    /// Reads the Dart's battery (section 10.3) and waits for the reply; no reply
    /// means it is asleep or off, and its level unknown.
    fn read_battery(&mut self) -> DeviceResult<()> {
        self.next_battery = Some(self.clock.now() + self.timing.battery);
        self.port.send(&variant_d::read(variant_d::BATTERY))?;
        let wait = self.timing.ack_mouse;
        self.battery = self.port.read_until(wait, variant_d::battery_reply)?;
        self.battery_asked = false;
        Ok(())
    }

    /// The Dart while it runs: its events and the battery replies that came in,
    /// and a battery read when one is due, whose reply is picked up next time
    /// (so no frame waits for it). Returns whether the mouse woke.
    fn poll_dart(&mut self) -> DeviceResult<bool> {
        let woke = self.read_events()?;
        let now = self.clock.now();
        if self.next_battery.is_none_or(|t| now >= t) {
            self.next_battery = Some(now + self.timing.battery);
            if std::mem::replace(&mut self.battery_asked, true) {
                // The last read got no reply: off or out of range.
                self.battery = None;
            }
            self.port.send(&variant_d::read(variant_d::BATTERY))?;
        }
        Ok(woke)
    }

    fn has_battery(&self) -> bool {
        matches!(self.product.variant, Variant::D(z) if z.battery)
    }

    /// Whether the last frame is due to go out again (section 7.4).
    fn resend_due(&self) -> bool {
        let Some(mut every) = self.product.resend else {
            return false;
        };
        let now = self.clock.now();
        let past = |t: Option<Instant>, d| t.is_none_or(|t| now.saturating_duration_since(t) >= d);
        if self.product.wireless && matches!(self.product.variant, Variant::R(_)) && past(self.changed_at, SETTLED) {
            every = every.max(SETTLED_EVERY);
        }
        past(self.sent_at, every)
    }

    fn look_mute(&mut self) -> bool {
        self.mute.as_mut().is_some_and(mute::Mute::look)
    }

    fn check_refused(&self) -> DeviceResult<()> {
        match &self.refused {
            Some(why) => Err(DeviceError::Unsupported(why.clone())),
            None => Ok(()),
        }
    }
}

impl<I: HidIo> Device for HyperX<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        let p = self.product;
        let mut caps = Capabilities::live(p.max_fps);
        if let Some(tick) = p.tick {
            // The service calls the keepalive at half this.
            caps = caps.with_keepalive(tick * 2);
        }
        caps = caps.with_note(if p.keeps_colour {
            NOTE_KEEPS
        } else {
            NOTE_RETURNS
        });
        if p.brightness_only {
            caps = caps.with_note(NOTE_BRIGHTNESS);
        }
        if self.mute.is_some() {
            caps = caps.with_note(NOTE_MUTE);
        } else if self.mute_missing {
            caps = caps.with_note(NOTE_NO_MUTE);
        }
        if p.wireless && matches!(p.variant, Variant::R(_)) {
            caps = caps.with_note(if p.kind == Kind::Headset {
                NOTE_SLEEP_HEADSET
            } else {
                NOTE_SLEEP
            });
        }
        if p.kind == Kind::Headset {
            caps = caps.with_note(NOTE_HEADSET);
        }
        if let Some(note) = p.note {
            caps = caps.with_note(note);
        }
        caps.with_note(NOTE_NGENUITY)
    }

    fn start(&mut self) -> DeviceResult<()> {
        // No variant has a take-over command: the first frame takes the lighting
        // (section 7.2), and it follows at once.
        self.sent_at = None;
        self.paused_until = None;
        self.failures.clear();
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
        self.check_refused()?;
        let changed = self.last.as_deref() != Some(colors);
        self.last = Some(colors.to_vec());
        if changed {
            self.changed_at = Some(self.clock.now());
        }
        let mut due = self.look_mute() | changed | std::mem::take(&mut self.forced);
        due |= self.sent_at.is_none() || self.asleep || self.resend_due();
        if self.has_battery() {
            due |= self.poll_dart()?;
        }
        if !due {
            // Section 7.4: an unchanged frame goes out again only once nothing
            // was sent for the device's time (never on the Dart and Haste
            // Wireless, which keep their colour), however often the service
            // offers it.
            return Ok(());
        }
        self.send_frame(colors)
    }

    fn keepalive(&mut self) -> DeviceResult<()> {
        self.check_refused()?;
        let Some(last) = self.last.clone() else {
            return Ok(());
        };
        // A sleeping R mouse is asked again by the frame, when its time comes.
        let mut due = self.look_mute() | self.resend_due() | self.asleep;
        if self.has_battery() {
            // The Dart keeps its colour: its events and battery are read, and the
            // colours go out again when it wakes.
            due |= self.poll_dart()?;
        }
        if due {
            self.send_frame(&last)?;
        }
        Ok(())
    }

    fn resend(&self) -> Resend {
        if self.product.keeps_colour {
            // Once more after the lighting stops changing, in case a report was
            // lost; no more, as the mouse keeps what it got.
            Resend {
                first: Resend::DEFAULT.first,
                every: None,
            }
        } else {
            Resend::DEFAULT
        }
    }

    fn forget_shown(&mut self) {
        self.forced = true;
    }

    fn refresh(&mut self) -> DeviceResult<()> {
        if self.has_battery() {
            self.read_battery()?;
        }
        Ok(())
    }

    fn battery(&self) -> Option<Battery> {
        self.battery
    }

    fn stop(&mut self) -> DeviceResult<()> {
        // Section 7.5: no release command and no black; the device shows its own
        // lighting again after its timeout (the Dart and Haste Wireless keep the
        // last colour).
        Ok(())
    }
}

/// One top-level collection of the device as hidapi lists it (on Linux, each
/// hidraw node once per collection).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Node {
    interface: i32,
    usage_page: u16,
    usage: u16,
}

/// How the lighting interface is reached.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Way {
    /// One of these nodes, best first: on Windows the interface's collections,
    /// told apart by their descriptors.
    Nodes(Vec<usize>),
    /// A microphone's interface 0 through control transfers (Linux).
    Control,
}

/// Whether one of the device's collections is a LampArray (section 7.1 step 2).
fn has_lamp_array(nodes: &[Node]) -> bool {
    nodes.iter().any(|n| n.usage_page == LAMP_ARRAY_PAGE)
}

fn fits(n: &Node, number: i32, page: Option<u16>, usage: Option<u16>) -> bool {
    n.interface == number
        && page.is_none_or(|p| p == n.usage_page)
        && usage.is_none_or(|u| u == n.usage)
}

/// Which of the device's `nodes` carries the lighting (sections 2 and 3.1).
/// `interrupt_in`: whether a microphone's interface 0 has an interrupt IN
/// endpoint (Linux; `None` when unknown).
fn way(
    reach: Reach,
    nodes: &[Node],
    linux: bool,
    interrupt_in: Option<bool>,
) -> Result<Way, String> {
    let all = |f: &dyn Fn(&Node) -> bool| -> Vec<usize> {
        nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| f(n))
            .map(|(i, _)| i)
            .collect()
    };
    let first = |found: Vec<usize>| found.first().map(|&i| Way::Nodes(vec![i]));
    let found = match reach {
        Reach::Interface {
            number,
            page,
            usage,
        } => {
            let found = all(&|n| fits(n, number, page, usage));
            if linux {
                first(found)
            } else {
                (!found.is_empty()).then_some(Way::Nodes(found))
            }
        }
        Reach::VendorFirst {
            number,
            page,
            usage,
            fallback,
        } => {
            let found = all(&|n| fits(n, number, page, usage));
            if !linux {
                (!found.is_empty()).then_some(Way::Nodes(found))
            } else {
                first(found).or_else(|| {
                    first(match fallback {
                        Fallback::Interface0 => all(&|n| n.interface == 0),
                        Fallback::Collection(page, usage) => {
                            all(&|n| n.usage_page == page && n.usage == usage)
                        }
                    })
                })
            }
        }
        Reach::Collection(page, usage) => first(all(&|n| n.usage_page == page && n.usage == usage)),
        Reach::Microphone if !linux => {
            let found = all(&|n| n.interface == 0);
            (!found.is_empty()).then_some(Way::Nodes(found))
        }
        Reach::Microphone => match (interrupt_in, first(all(&|n| n.interface == 0))) {
            (Some(false), _) => Some(Way::Control),
            (_, Some(node)) => Some(node),
            (Some(true), None) => {
                return Err("interface 0 has an interrupt IN endpoint but no hidraw node".into());
            }
            (None, None) => Some(Way::Control),
        },
    };
    found.ok_or_else(|| "its lighting interface isn't there".to_string())
}

/// What a collection must declare to be the lighting one, on Windows where an
/// interface's collections are devices of their own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Want {
    Feature(u8, usize),
    Output(u8),
}

fn want(v: &Variant) -> Want {
    match v {
        Variant::F(_) => Want::Feature(0, variant_f::LEN + 1),
        Variant::P(_) => Want::Feature(0x07, variant_p::LEN),
        Variant::R(_) => Want::Output(variant_r::FRAME),
        Variant::D(_) | Variant::C => Want::Output(0),
    }
}

/// The report lengths a descriptor declares, as hidapi buffer lengths (the
/// report id byte included), by kind and id.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Declared(Vec<(descriptor::Kind, u8, usize)>);

impl Declared {
    fn from_descriptor(desc: &[u8]) -> Self {
        let Ok(fields) = descriptor::parse(desc) else {
            return Self::default();
        };
        let mut out: Vec<(descriptor::Kind, u8, usize)> = Vec::new();
        for f in &fields {
            let len = 1 + (f.end() as usize).div_ceil(8);
            match out
                .iter_mut()
                .find(|(k, id, _)| *k == f.kind && *id == f.report)
            {
                Some(e) => e.2 = e.2.max(len),
                None => out.push((f.kind, f.report, len)),
            }
        }
        Self(out)
    }

    fn len(&self, kind: descriptor::Kind, id: u8) -> Option<usize> {
        self.0
            .iter()
            .find(|&&(k, i, _)| k == kind && i == id)
            .map(|&(_, _, n)| n)
    }

    fn known(&self) -> bool {
        !self.0.is_empty()
    }

    fn declares(&self, want: Want) -> bool {
        match want {
            Want::Feature(id, len) => self.len(descriptor::Kind::Feature, id) == Some(len),
            Want::Output(id) => self.len(descriptor::Kind::Output, id).is_some(),
        }
    }

    /// Variant R's lengths (section 3.2): what the collection declares, at
    /// least the 64 bytes a chunk needs.
    fn acked(&self) -> variant_r::Lengths {
        let frame = self
            .len(descriptor::Kind::Output, variant_r::FRAME)
            .unwrap_or(variant_r::DEFAULT_LEN)
            .max(variant_r::DEFAULT_LEN);
        let identity = self
            .len(descriptor::Kind::Output, variant_r::IDENTITY)
            .unwrap_or(frame)
            .max(2);
        variant_r::Lengths { identity, frame }
    }
}

/// Which of the collections to drive, by what each declares: the only one; else
/// the first that declares the variant's report; else, when none says, the
/// first whose descriptor couldn't be read (the gate still checks every report).
/// Section 2 names no collection for some interfaces (open question 30).
fn pick(wanted: Want, decls: &[&Declared]) -> Option<usize> {
    if decls.len() == 1 {
        return Some(0);
    }
    decls
        .iter()
        .position(|d| d.declares(wanted))
        .or_else(|| decls.iter().position(|d| !d.known()))
}

fn declared(dev: &hid_util::HidHandle) -> Declared {
    let mut desc = vec![0u8; 4096];
    dev.get_report_descriptor(&mut desc)
        .ok()
        .map(|n| Declared::from_descriptor(&desc[..n.min(desc.len())]))
        .unwrap_or_default()
}

/// The device's other collections and interfaces, `info` among them.
fn siblings<'a>(api: &'a HidApi, info: &hidapi::DeviceInfo) -> Vec<&'a hidapi::DeviceInfo> {
    let key = hid_util::physical_key(info);
    api.device_list()
        .filter(|i| {
            i.vendor_id() == info.vendor_id()
                && i.product_id() == info.product_id()
                && hid_util::physical_key(i) == key
        })
        .collect()
}

/// The audio device whose mute report the microphone of `row` sends (section
/// 10.1): only when exactly one such microphone and one such audio device are
/// there, as nothing described tells which belongs to which (open question 33).
fn open_mute(api: &HidApi, row: &Id) -> Option<mute::Mute> {
    let audio_pid = row.product.mute_from?;
    let audio: Vec<&hidapi::DeviceInfo> = api
        .device_list()
        .filter(|i| {
            (i.vendor_id(), i.product_id()) == (models::HP, audio_pid)
                && i.usage_page() == mute::PAGE
        })
        .collect();
    let mics: HashSet<String> = api
        .device_list()
        .filter(|i| {
            models::find(i.vendor_id(), i.product_id())
                .is_some_and(|r| r.product.name == row.product.name)
        })
        .map(hid_util::physical_key)
        .collect();
    let audios: HashSet<String> = audio.iter().map(|i| hid_util::physical_key(i)).collect();
    if mics.len() != 1 || audios.len() != 1 {
        tracing::info!(
            "HyperX {}: mute state not read ({} microphones, {} audio devices)",
            row.product.name,
            mics.len(),
            audios.len()
        );
        return None;
    }
    match hid_util::open_device(api, audio[0]) {
        Ok(dev) => Some(mute::Mute::new(Box::new(dev))),
        Err(e) => {
            tracing::warn!("HyperX {}: mute state not read: {e}", row.product.name);
            None
        }
    }
}

fn meta(info: &hidapi::DeviceInfo) -> Meta {
    Meta {
        id: hid_util::device_id(DRIVER, info),
        location: info.path().to_string_lossy().into_owned(),
        serial: info
            .serial_number()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from),
        release: info.release_number(),
    }
}

fn finish<I: HidIo + 'static>(
    port: Port<I>,
    row: &'static Id,
    meta: Meta,
    lengths: variant_r::Lengths,
    mute: Option<mute::Mute>,
) -> Opened {
    match HyperX::connect(
        port,
        row,
        meta,
        lengths,
        Timing::REAL,
        Clock::default(),
        mute,
    ) {
        Ok((device, notes)) => (Ok(Box::new(device)), notes),
        Err(e) => (Err(e), Vec::new()),
    }
}

/// Opens one matched HID interface (any of the device's, on Linux: the
/// lighting interface is chosen here).
///
/// The product is found from the device's own USB ids, never from the entry
/// (section 2.6: exact ids only), so nothing but the ids in [`SUPPORTED`] opens.
pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, _entry: &'static SupportedDevice) -> Opened {
    let (vid, pid) = (info.vendor_id(), info.product_id());
    let row = match models::admit(vid, pid) {
        Ok(row) => row,
        Err(e) => return (Err(e), Vec::new()),
    };
    let product = row.product;
    let list = siblings(api, info);
    let nodes: Vec<Node> = list
        .iter()
        .map(|i| Node {
            interface: i.interface_number(),
            usage_page: i.usage_page(),
            usage: i.usage(),
        })
        .collect();
    // Section 7.1 step 2.
    if has_lamp_array(&nodes) {
        return (
            Err(format!(
                "HyperX {} has a Dynamic Lighting (LampArray) collection; this driver leaves \
                 it to that standard",
                product.name
            )),
            Vec::new(),
        );
    }
    let linux = cfg!(target_os = "linux");
    #[cfg(target_os = "linux")]
    let interrupt_in = match row.reach {
        Reach::Microphone => usb::interface0_interrupt_in(&info.path().to_string_lossy()),
        _ => None,
    };
    #[cfg(not(target_os = "linux"))]
    let interrupt_in = None;
    let candidates = match way(row.reach, &nodes, linux, interrupt_in) {
        Ok(Way::Nodes(c)) => c,
        Ok(Way::Control) => return open_control(api, info, row),
        Err(e) => return (Err(format!("HyperX {}: {e}", product.name)), Vec::new()),
    };
    let wanted = want(&product.variant);
    // Opening sends nothing: each candidate is opened to read its descriptor.
    let mut opened = Vec::new();
    let mut first_error = None;
    for &n in &candidates {
        match hid_util::open_device(api, list[n]) {
            Ok(dev) => {
                let decl = declared(&dev);
                opened.push((n, dev, decl));
            }
            Err(e) => {
                first_error.get_or_insert(e);
            }
        }
    }
    if opened.is_empty() {
        let why = first_error.unwrap_or_else(|| "it couldn't be opened".into());
        return (Err(why), Vec::new());
    }
    let decls: Vec<&Declared> = opened.iter().map(|(_, _, d)| d).collect();
    let Some(at) = pick(wanted, &decls) else {
        return (
            Err(format!(
                "HyperX {}: none of the interface's collections declares the report it takes",
                product.name
            )),
            Vec::new(),
        );
    };
    let (n, dev, decl) = opened.swap_remove(at);
    let mut lengths = variant_r::Lengths::DEFAULT;
    if let Variant::R(_) = product.variant {
        // HO's rule: the collection declares report 44 (section 2.2).
        if decl.known() && !decl.declares(wanted) {
            return (
                Err(format!(
                    "HyperX {}: this interface declares no output report 44",
                    product.name
                )),
                Vec::new(),
            );
        }
        lengths = decl.acked();
    }
    let mute = open_mute(api, row);
    let chosen = list[n];
    let port = Port::new(dev, gate::Gate::new(vid, pid, product, lengths));
    finish(port, row, meta(chosen), lengths, mute)
}

/// A microphone whose interface 0 has no hidraw node (Linux, section 3.1).
#[cfg(target_os = "linux")]
fn open_control(api: &HidApi, info: &hidapi::DeviceInfo, row: &'static Id) -> Opened {
    let (vid, pid) = (info.vendor_id(), info.product_id());
    let path = info.path().to_string_lossy().into_owned();
    let link = match usb::UsbLink::open(&path, vid, pid) {
        Ok(link) => link,
        Err(e) => return (Err(format!("HyperX {}: {e}", row.product.name)), Vec::new()),
    };
    tracing::info!(
        "HyperX {}: interface 0 has no hidraw node; its reports go out as control transfers",
        row.product.name
    );
    let lengths = variant_r::Lengths::DEFAULT;
    let port = Port::new(link, gate::Gate::new(vid, pid, row.product, lengths));
    finish(port, row, meta(info), lengths, open_mute(api, row))
}

#[cfg(not(target_os = "linux"))]
fn open_control(_api: &HidApi, _info: &hidapi::DeviceInfo, row: &'static Id) -> Opened {
    (
        Err(format!(
            "HyperX {}: its interface 0 can't be reached",
            row.product.name
        )),
        Vec::new(),
    )
}
