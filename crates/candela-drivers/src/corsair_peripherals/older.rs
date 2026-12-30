//! The older protocol (sections 3.1, 4.1–4.3, 6.1, 7.2–7.6, 8.1, 9.1, 10.2):
//! 64-byte messages without report id on the FFC2 collection, frames as stream packets
//! followed by a "show" message, no replies except to reads.

use super::extra::{self, Listener};
use super::gate::{
    self, NINE_PACKETS, OLDER_LEN, OlderFrame, PLANE_PACKETS, ROUTING, Special,
};
use super::keys::Region;
use super::models::{Kind, Lights, Model, Older};
use super::{
    Clock, FPS, Lamps, Meta, NOTE_MOUSE_BUTTONS, NOTE_NOTHING_SAVED, NOTE_SIDE_BUTTONS,
    NOTE_SPECIAL_KEYS, Port, Timing, device_kind, models, pause, zone_name,
};
use crate::hid_util::HidIo;
use candela_core::device::{Battery, Resend};
use candela_core::heard::HearsKeys;
use candela_core::sleep::{self, SleepLighting, SleepShow};
use candela_core::{Capabilities, Device, DeviceError, DeviceInfo, DeviceResult, Rgb, ZoneInfo};
use std::ffi::CStr;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Fields of a read (4.1).
const IDENTIFY: u8 = 0x01;
const BATTERY: u8 = 0x50;

/// An older wireless device's battery is read this often (7.5).
const BATTERY_EVERY: Duration = Duration::from_secs(60);
/// Attempts at the identification when the device is opened (8.1: CK makes 5,
/// OR 10; each of these waits a second and tries the feature reports too).
const IDENTIFY_ATTEMPTS: usize = 3;
/// Input reports skipped while waiting for one reply (key events, 3.1).
const MAX_SKIPPED: usize = 64;

/// A full-colour plane: one level per LED index (4.3).
pub(super) const PLANE: usize = 168;
/// LEDs a 9-bit buffer holds: 72 bytes per colour, two LEDs a byte (4.3).
pub(super) const NINE_LEDS: usize = 144;

/// A 64-byte message starting with `head`, with hidapi's report id 00 in front.
pub(super) fn message(head: &[u8]) -> Vec<u8> {
    let mut m = vec![0u8; 1 + OLDER_LEN];
    m[1..1 + head.len()].copy_from_slice(head);
    m
}

/// `0E ff`: a read of field `ff` (identification 01, battery 50).
pub(super) fn read_request(field: u8) -> Vec<u8> {
    message(&[0x0E, field])
}

/// `07 05 02 00 vv`: lighting under host control, `vv` by kind (6.1). Keyboards
/// always get 03, as CK sends; whether that changes a K95 Platinum's brightness
/// once handed back is open (question 12).
pub(super) fn host_control(value: u8) -> Vec<u8> {
    message(&[0x07, 0x05, 0x02, 0x00, value])
}

/// `07 04 02`: special keys and buttons to the host (7.2). A keyboard gets the key
/// routing list right after it ([`gate::ROUTING`]).
pub(super) fn special_keys() -> Vec<u8> {
    message(&[0x07, 0x04, 0x02])
}

/// `07 04 01`: hand back (7.4).
pub(super) fn hand_back() -> Vec<u8> {
    message(&[0x07, 0x04, 0x01])
}

/// Stream packets `7F nn ll 00` carrying `data` in pieces of `lengths` (4.1).
fn stream(data: &[u8], lengths: &[u8]) -> Vec<Vec<u8>> {
    let mut at = 0;
    lengths
        .iter()
        .enumerate()
        .map(|(k, &len)| {
            let n = usize::from(len);
            let mut m = message(&[0x7F, k as u8 + 1, len, 0x00]);
            m[5..5 + n].copy_from_slice(&data[at..at + n]);
            at += n;
            m
        })
        .collect()
}

/// A full-colour frame: red, green and blue planes, each as three packets and
/// its show message `07 28 pp 03 ff` (4.3).
pub(super) fn full_frame(planes: &[[u8; PLANE]; 3]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    for (p, plane) in planes.iter().enumerate() {
        out.extend(stream(plane, &PLANE_PACKETS));
        let more = if p < 2 { 0x01 } else { 0x02 };
        out.push(message(&[0x07, 0x28, p as u8 + 1, 0x03, more]));
    }
    out
}

/// A single-colour frame: the red plane and `07 28 01 03 01` (4.3).
pub(super) fn red_frame(plane: &[u8; PLANE]) -> Vec<Vec<u8>> {
    let mut out = stream(plane, &PLANE_PACKETS);
    out.push(message(&[0x07, 0x28, 0x01, 0x03, 0x01]));
    out
}

/// A 9-bit frame from 8-bit levels of red, green and blue per LED index: the
/// 216-byte buffer in four packets, then `07 27 00 00 D8` (4.3).
pub(super) fn nine_frame(levels: &[[u8; NINE_LEDS]; 3]) -> Vec<Vec<u8>> {
    let mut buffer = [0u8; 3 * NINE_LEDS / 2];
    for (c, plane) in levels.iter().enumerate() {
        for (i, &level) in plane.iter().enumerate() {
            // 7 minus the level 0–7: 7 is off, 0 full.
            let value = 7 - level / 32;
            let byte = &mut buffer[c * NINE_LEDS / 2 + i / 2];
            *byte |= if i % 2 == 0 { value } else { value << 4 };
        }
    }
    let mut out = stream(&buffer, &NINE_PACKETS);
    out.push(message(&[0x07, 0x27, 0x00, 0x00, 0xD8]));
    out
}

/// The K55 RGB's zones, left, middle, right (4.3).
pub(super) fn zones3(colors: &[Rgb; 3]) -> Vec<u8> {
    let mut head = vec![0x07, 0x25, 0x00, 0x00];
    for c in colors {
        head.extend([c.r, c.g, c.b]);
    }
    message(&head)
}

/// Mouse zones: `07 22 nn 01` and a zone number with R, G, B per zone (4.3).
pub(super) fn mouse_zones(groups: &[(u8, Rgb)]) -> Vec<u8> {
    let mut head = vec![0x07, 0x22, groups.len() as u8, 0x01];
    for &(zone, c) in groups {
        head.extend([zone, c.r, c.g, c.b]);
    }
    message(&head)
}

/// Pad and stand colours: `07 22 nn 00` and R, G, B per LED (4.3).
pub(super) fn pad_colors(colors: &[Rgb]) -> Vec<u8> {
    let mut head = vec![0x07, 0x22, colors.len() as u8, 0x00];
    for c in colors {
        head.extend([c.r, c.g, c.b]);
    }
    message(&head)
}

/// A single-colour board's level for `c`: its brightest channel.
pub(super) fn level(c: Rgb) -> u8 {
    c.r.max(c.g).max(c.b)
}

/// What the identification reply says (4.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Identity {
    pub firmware: u16,
    /// Byte 20: C0 keyboard, C1 mouse, C2 mousemat or stand.
    pub kind: u8,
    /// Byte 23: a keyboard's layout.
    pub layout: u8,
}

impl Identity {
    pub fn parse(reply: &[u8; 64]) -> Result<Self, String> {
        let firmware = u16::from_le_bytes([reply[8], reply[9]]);
        // Byte 1 00 or firmware 0: the bootloader (4.2).
        if reply[1] == 0 || firmware == 0 {
            return Err(
                "it is in its bootloader (firmware update) mode; Candela leaves it alone".into(),
            );
        }
        Ok(Self {
            firmware,
            kind: reply[20],
            layout: reply[23],
        })
    }

    /// The firmware version as Corsair writes it: 0x0205 is 2.05.
    pub fn version(&self) -> String {
        format!("{:x}.{:02x}", self.firmware >> 8, self.firmware & 0xFF)
    }
}

/// The kind byte of the identification for a model's kind (4.2).
fn kind_byte(kind: Kind) -> Option<u8> {
    match kind {
        Kind::Keyboard => Some(0xC0),
        Kind::Mouse => Some(0xC1),
        Kind::Mousemat | Kind::Stand => Some(0xC2),
        Kind::Headset | Kind::Receiver => None,
    }
}

/// The lighting-control value of 6.1 for a kind.
fn control_value(kind: Kind) -> u8 {
    match kind {
        Kind::Mouse => 0x01,
        Kind::Mousemat => 0x04,
        _ => 0x03,
    }
}

/// The older wireless battery reply (10.2): a level 0–4 in byte 4, shown as five
/// steps, and the state in byte 5 (2 charging).
pub(super) fn parse_battery(reply: &[u8; 64]) -> Option<Battery> {
    let level = reply[4];
    (level <= 4).then(|| Battery {
        percent: level * 25,
        charging: reply[5] == 0x02,
    })
}

/// Sends the read `0E field` and waits for its reply (3.1, 8.1): on the input
/// pipe for up to `timing.older_reply`, skipping key events; then the reply to a
/// get-feature request (early firmware, which takes the read as an output report
/// and answers that way); then the read sent as a feature report with a
/// get-feature request (OR's route). `attempts` times, 100 ms apart.
pub(super) fn query<I: HidIo>(
    port: &mut Port<I>,
    timing: &Timing,
    field: u8,
    attempts: usize,
) -> DeviceResult<Option<[u8; 64]>> {
    let request = read_request(field);
    for attempt in 0..attempts {
        if attempt > 0 {
            pause(timing.older_retry);
        }
        port.send(&request, timing.setup, false)?;
        if let Some(r) = input_reply(port, field, timing.older_reply)? {
            return Ok(Some(r));
        }
        if let Some(r) = feature_reply(port, field)? {
            return Ok(Some(r));
        }
        port.send(&request, timing.setup, true)?;
        if let Some(r) = feature_reply(port, field)? {
            return Ok(Some(r));
        }
    }
    Ok(None)
}

/// Whether `r` answers a read of `field`: 0E, then the field (or 00 from a
/// device in its bootloader, 4.2).
fn answers(r: &[u8], field: u8) -> bool {
    r.len() >= 2 && r[0] == 0x0E && (r[1] == field || r[1] == 0x00)
}

fn reply_of(r: &[u8]) -> [u8; 64] {
    let mut out = [0u8; 64];
    let n = r.len().min(64);
    out[..n].copy_from_slice(&r[..n]);
    out
}

fn input_reply<I: HidIo>(
    port: &mut Port<I>,
    field: u8,
    wait: Duration,
) -> DeviceResult<Option<[u8; 64]>> {
    let deadline = Instant::now() + wait;
    let mut buf = [0u8; 1 + OLDER_LEN];
    for _ in 0..MAX_SKIPPED {
        let left = deadline.saturating_duration_since(Instant::now());
        match port.read(&mut buf, left) {
            Ok(n) if answers(&buf[..n], field) => return Ok(Some(reply_of(&buf[..n]))),
            // Key events (01, 02, 03) and anything else.
            Ok(_) => continue,
            Err(DeviceError::Timeout) => return Ok(None),
            Err(e) => return Err(e),
        }
    }
    Ok(None)
}

/// The reply to a get-feature request for report 0: hidapi puts the report id in
/// front, so the reply starts at byte 1 (3.1). A device that refuses the request
/// gives none.
fn feature_reply<I: HidIo>(port: &mut Port<I>, field: u8) -> DeviceResult<Option<[u8; 64]>> {
    let mut buf = [0u8; 1 + OLDER_LEN];
    match port.get_feature(&mut buf) {
        Ok(n) if n > 1 && answers(&buf[1..n], field) => Ok(Some(reply_of(&buf[1..n]))),
        Ok(_) => Ok(None),
        Err(DeviceError::Disconnected) => Err(DeviceError::Disconnected),
        Err(_) => Ok(None),
    }
}

/// The allow-list of a device on the older protocol.
pub(super) fn gate_for(kind: Kind, variant: Older, special: bool) -> gate::Older {
    let frame = match variant {
        Older::Full => OlderFrame::Full,
        Older::Nine | Older::NineRed => OlderFrame::Nine,
        Older::Red => OlderFrame::Red,
        Older::Zones3 => OlderFrame::Zones3,
        Older::Mouse(zones) => OlderFrame::Mouse(zones),
        Older::Pad(n) => OlderFrame::Pad(n),
        Older::Wireless => OlderFrame::None,
    };
    let lit = variant != Older::Wireless;
    let step = match kind {
        Kind::Keyboard if lit && special => Special::Routed,
        Kind::Mouse | Kind::Mousemat | Kind::Stand if lit => Special::Alone,
        _ => Special::None,
    };
    gate::Older::new(frame, lit.then(|| control_value(kind)), step, !lit)
}

/// A device on the older protocol.
pub(super) struct OlderDevice<I: HidIo> {
    port: Port<I>,
    timing: Timing,
    clock: Clock,
    kind: Kind,
    variant: Older,
    special: bool,
    info: DeviceInfo,
    zones: Vec<ZoneInfo>,
    /// For each Candela LED, its index in the device's frame.
    index: Vec<u16>,
    /// What the device shows, as far as Candela knows; `None`: send everything.
    shown: Option<Vec<Rgb>>,
    /// Under host control (started).
    taken: bool,
    battery: Option<Battery>,
    battery_due: Instant,
    notes: Vec<String>,
    /// Its extra keys, which it reports while started.
    extra: Option<Arc<Listener>>,
}

impl<I: HidIo> OlderDevice<I> {
    /// Identifies the device (7.1 step 3) and builds it. Refuses a device in its
    /// bootloader, and one whose kind byte names another kind of device.
    pub(super) fn connect(
        io: I,
        model: &'static Model,
        variant: Older,
        lights: Lights,
        meta: Meta,
        timing: Timing,
        clock: Clock,
    ) -> Result<(Self, Vec<String>), String> {
        let permits = gate_for(model.kind, variant, model.special);
        let mut port = Port::new(io, super::Gate::Older(permits));
        let reply = query(&mut port, &timing, IDENTIFY, IDENTIFY_ATTEMPTS)
            .map_err(|e| e.to_string())?
            .ok_or("it didn't answer the identification request (0E 01)")?;
        let id = Identity::parse(&reply)?;
        let lit = variant != Older::Wireless;
        if let Some(want) = kind_byte(model.kind).filter(|_| lit)
            && matches!(id.kind, 0xC0..=0xC2)
            && id.kind != want
        {
            return Err(format!(
                "it says it is another kind of device (identification byte 20 = {:02X}, expected {want:02X})",
                id.kind
            ));
        }
        let region = Region::older(id.layout).unwrap_or(Region::Ansi);
        let (index, zones) = match Lamps::of(lights, region, zone_name(model.kind)) {
            Some(l) => (l.index, vec![l.zone]),
            None => (Vec::new(), Vec::new()),
        };
        let mut notes = Vec::new();
        if lit && model.special && model.kind == Kind::Keyboard {
            notes.push(format!(
                "Corsair {}: {NOTE_SPECIAL_KEYS}",
                model.device_name()
            ));
        }
        if lit && model.kind == Kind::Mouse {
            let side = if models::has_side_buttons(model.pid) {
                NOTE_SIDE_BUTTONS
            } else {
                ""
            };
            let note = format!(
                "Corsair {}: {NOTE_MOUSE_BUTTONS} {side}",
                model.device_name()
            );
            notes.push(note.trim_end().to_string());
        }
        let info = meta.info(
            model.device_name(),
            device_kind(model.kind),
            Some(id.version()),
        );
        let now = clock.now();
        let mut device = Self {
            port,
            timing,
            clock,
            kind: model.kind,
            variant,
            special: model.special,
            info,
            zones,
            index,
            shown: None,
            taken: false,
            battery: None,
            battery_due: now,
            notes: notes.clone(),
            extra: None,
        };
        if !lit {
            // 7.5: read once when the device appears.
            device.read_battery().map_err(|e| e.to_string())?;
        }
        Ok((device, notes))
    }

    /// The collection at `path` is where the keyboard with product id `pid` reports its
    /// keys. Only the +S boards report any (corsair-keyboard-keys.md 7.3).
    pub(super) fn hear_keys(&mut self, pid: u16, path: Option<&CStr>) {
        if self.special {
            self.extra = extra::listener(path, extra::Layout::Older, [(0x00, pid)].into_iter());
        }
    }

    fn lit(&self) -> bool {
        self.variant != Older::Wireless
    }

    /// The gap between the messages of a frame (8.1).
    fn frame_gap(&self) -> Duration {
        match self.variant {
            Older::Full | Older::Red => self.timing.planes,
            Older::Nine | Older::NineRed => self.timing.nine,
            _ => self.timing.single,
        }
    }

    /// Host control (7.2).
    fn take(&mut self) -> DeviceResult<()> {
        let t = self.timing;
        let value = control_value(self.kind);
        match self.kind {
            Kind::Keyboard if self.special => {
                self.port.send(&special_keys(), t.setup, false)?;
                // From here until the list is complete no key reaches the computer
                // (corsair-keyboard-keys.md 7.3).
                for (i, m) in ROUTING.iter().enumerate() {
                    let gap = if i == 0 { t.settle } else { t.setup };
                    self.port.send(&message(m), gap, false)?;
                }
                self.port.send(&host_control(value), t.setup, false)
            }
            Kind::Keyboard => self.port.send(&host_control(value), t.setup, false),
            _ => {
                self.port.send(&special_keys(), t.setup, false)?;
                self.port.send(&host_control(value), t.setup, false)
            }
        }
    }

    /// Hand back (7.4): twice, 30 ms apart, on keyboards.
    fn give_back(&mut self) -> DeviceResult<()> {
        let t = self.timing;
        self.port.send(&hand_back(), t.setup, false)?;
        if self.kind == Kind::Keyboard {
            self.port.send(&hand_back(), t.settle, false)?;
        }
        Ok(())
    }

    /// The messages of a frame of `colors` (4.3).
    fn frame(&self, colors: &[Rgb]) -> Vec<Vec<u8>> {
        let lit = || {
            self.index
                .iter()
                .map(|&i| usize::from(i))
                .zip(colors.iter().copied())
        };
        match self.variant {
            Older::Full => {
                let mut planes = [[0u8; PLANE]; 3];
                for (i, c) in lit().filter(|&(i, _)| i < PLANE) {
                    planes[0][i] = c.r;
                    planes[1][i] = c.g;
                    planes[2][i] = c.b;
                }
                full_frame(&planes)
            }
            Older::Red => {
                let mut plane = [0u8; PLANE];
                for (i, c) in lit().filter(|&(i, _)| i < PLANE) {
                    plane[i] = level(c);
                }
                red_frame(&plane)
            }
            Older::Nine | Older::NineRed => {
                let mut levels = [[0u8; NINE_LEDS]; 3];
                for (i, c) in lit().filter(|&(i, _)| i < NINE_LEDS) {
                    if self.variant == Older::NineRed {
                        levels[0][i] = level(c);
                    } else {
                        levels[0][i] = c.r;
                        levels[1][i] = c.g;
                        levels[2][i] = c.b;
                    }
                }
                nine_frame(&levels)
            }
            Older::Zones3 => {
                let mut zones = [Rgb::BLACK; 3];
                for (i, c) in lit().filter(|&(i, _)| i < 3) {
                    zones[i] = c;
                }
                vec![zones3(&zones)]
            }
            Older::Mouse(sent) => {
                let groups: Vec<(u8, Rgb)> = sent
                    .iter()
                    .map(|&z| {
                        let c = lit()
                            .find(|&(i, _)| i == usize::from(z))
                            .map_or(Rgb::BLACK, |(_, c)| c);
                        (z, c)
                    })
                    .collect();
                vec![mouse_zones(&groups)]
            }
            Older::Pad(n) => {
                let mut out = vec![Rgb::BLACK; usize::from(n)];
                for (i, c) in lit().filter(|&(i, _)| i < usize::from(n)) {
                    out[i] = c;
                }
                vec![pad_colors(&out)]
            }
            Older::Wireless => Vec::new(),
        }
    }

    fn read_battery(&mut self) -> DeviceResult<()> {
        self.battery_due = self.clock.now() + BATTERY_EVERY;
        if let Some(reply) = query(&mut self.port, &self.timing, BATTERY, 1)?
            && reply[1] == BATTERY
        {
            self.battery = parse_battery(&reply);
        }
        Ok(())
    }

    /// The battery of an older wireless device, every 60 s (7.5).
    fn tick(&mut self) -> DeviceResult<()> {
        if !self.lit() && self.clock.now() >= self.battery_due {
            self.read_battery()?;
        }
        Ok(())
    }
}

impl<I: HidIo> Device for OlderDevice<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        let mut caps = Capabilities::live(FPS);
        if self.lit() {
            caps = caps.with_note(NOTE_NOTHING_SAVED);
        } else {
            // Only so that the battery is read while nothing else happens.
            caps = caps
                .with_keepalive(2 * BATTERY_EVERY)
                .with_note("Candela reads its battery only; its lighting stays its own.");
        }
        for note in &self.notes {
            caps = caps.with_note(note.clone());
        }
        caps
    }

    fn start(&mut self) -> DeviceResult<()> {
        if self.lit() {
            // Taken before the messages go out, so that a start that fails half way
            // is still handed back.
            self.taken = true;
            self.take()?;
        }
        // A complete frame goes out next (7.2).
        self.shown = None;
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
        self.tick()?;
        // Only when a colour changed (7.3).
        if !self.taken || self.shown.as_deref() == Some(colors) {
            return Ok(());
        }
        self.shown = None;
        let gap = self.frame_gap();
        for m in self.frame(colors) {
            self.port.send(&m, gap, false)?;
        }
        self.shown = Some(colors.to_vec());
        Ok(())
    }

    fn keepalive(&mut self) -> DeviceResult<()> {
        // No source sends these devices a keepalive (7.3); only the battery.
        self.tick()
    }

    fn resend(&self) -> Resend {
        // A frame goes out only when a colour changed (7.3).
        Resend::NEVER
    }

    fn forget_shown(&mut self) {
        self.shown = None;
    }

    fn refresh(&mut self) -> DeviceResult<()> {
        if !self.lit() {
            self.read_battery()?;
        }
        Ok(())
    }

    fn battery(&self) -> Option<Battery> {
        self.battery
    }

    fn hears_keys(&self) -> Option<Arc<dyn HearsKeys>> {
        self.extra.clone().map(|e| e as Arc<dyn HearsKeys>)
    }

    fn sleep_lighting(&self) -> SleepLighting {
        if !self.lit() {
            return SleepLighting::none("Candela doesn't drive its lighting.");
        }
        // 7.6: its own effect by handing back; off and dimmed as frames, which
        // these devices hold without a keepalive.
        SleepLighting::off_and_dim()
            .with_effect("own", "Its own lighting")
            // Question 8.
            .with_note("What it shows while the computer's USB ports sleep isn't known.")
    }

    fn show_sleep(&mut self, show: &SleepShow<'_>) -> DeviceResult<()> {
        match *show {
            SleepShow::Effect("own") => self.stop(),
            _ => sleep::show_as_frames(self, show),
        }
    }

    fn stop(&mut self) -> DeviceResult<()> {
        self.shown = None;
        if !std::mem::take(&mut self.taken) {
            return Ok(());
        }
        self.give_back()
    }
}
