//! The allow-list. Every report this driver writes passes [`Gate::check`] first, in
//! [`super::Port::send`], the only place it writes; whatever the gate doesn't know
//! is refused before anything goes out. It lets through the requests of section 6
//! for the model it guards, and nothing else:
//!
//! - A: output report 02 of 65 bytes, nothing else (never reports 01, 03, 10 or
//!   F0). The static frame `02 4C 00 00 02 <logo> <ring> 00×33` on a model with
//!   lighting. Table points `02 4D <80+i or C0+i> <TEMPS[i]> <duty>` once the
//!   firmware is known to take tables (4 or later, never on the M22): never below
//!   the pump floor (50 %) or the fan minimum (25 %), 100 % at 60 °C, and each
//!   channel's points in order from point 0, so that a table always goes out whole
//!   from its start. The older direct duty (`02 4D 00 00 …`, `02 4D 40 00 …`) can't
//!   pass: its channel byte is no table point.
//! - B, D, E and H: messages of exactly 64 bytes, the command first (nothing in
//!   front of the command), each exactly as section 6 has it: the firmware read;
//!   the accessory read where the model has per-LED lighting; on the Krakens the
//!   start messages, the status and screen-information reads where the model has
//!   them, and duty tables with the model's flag bytes, the pump never below 20 %,
//!   0 % only on fans the user let stop, 100 % at 59 °C; on the controllers with
//!   fans the 1 s update interval (code 03 on D, 01 on the H1 V2, question 30), fan
//!   detection and one channel's duty per message (0 % only where the user let it
//!   stop); per-LED colours and the apply message with mode 01, to one lighting
//!   channel of the model at a time.
//! - The third check (part 1, section 11): on the Krakens whose screens Candela
//!   streams (the 2023, the 2023 Elite, the 2024 Elite and the 2024 Plus), a duty
//!   table only while the driver holds the unit's frame lock, so never while the
//!   screen's frame data is on its way ([`Gate::between_frames`]).
//! - Part 2 (`docs/protocols/nzxt-2.md`): on the Kraken 2024 Plus `26 14` instead of
//!   the per-LED messages, to one of its channels at a time, its mask twice, at most
//!   40 LEDs, and never `22 10`, `22 11` or `22 A0` (section 11). On the Kraken 2024
//!   Elite the per-LED messages, never `26 14`, a channel's set (`22 10`, `22 11`
//!   where it has more than 20 LEDs, `22 A0`) whole and in that order, a new set no
//!   sooner than [`PACED_GAP`] after the last one began (counted from when its first
//!   message went out, [`Gate::wrote`]), only while the driver holds the frame lock,
//!   and no sooner than [`FRAME_QUIET`] after the screen's last frame ended
//!   ([`Gate::last_frame`]; question 31). On the Control Hub (H) the firmware read
//!   `10 02`, the accessory read, the start line `60 02 01 E8 01 01 E8 01` and one
//!   fan's duty per message; nothing else: no `10 01`, no `60 03` or `66 01`, and no
//!   lighting at all (question 30). Nothing goes to the Kraken Plus 360 RGB or the
//!   Control Hub Lite, which are never opened (questions 28 and 29).
//! - Sizes (part 2, section 3): the models whose reports are 512 bytes (the 2024
//!   Krakens and the hub) take exactly 512 bytes on Windows, zero after the message;
//!   elsewhere every message is 64 bytes, but a `26 14` is the 512-byte report on
//!   every system (question 32). No other size goes out.
//! - C: report 01 with 5C or 5D only (2 bytes); report 02 with a fan duty for one
//!   of the model's channels (0 % only where the user let it stop) or the first
//!   half of a static frame (mode 00, no flags, step 0); report 03 only as the
//!   second half straight after a first.
//!
//! Nothing at all goes to an id that section 2.1 doesn't list or that section 2.4
//! names, even if a model for it were made up. Section 11 lists what must never go
//! out; the tests try each of its rows.

use super::cooling::{FAN_MIN_A, FULL, PUMP_FLOOR_A, PUMP_FLOOR_B};
use super::frames::STREAMED;
use super::models::{self, Cooling, LONG_REPORT, Lighting, Model, NZXT, Variant};
use super::{variant_a, variant_b, variant_c, variant_de, variant_h, variant_live};
use std::time::{Duration, Instant};

/// The index in [`Gate::let_stop`] of a Kraken's fan channel.
pub(crate) const KRAKEN_FAN: usize = 0;

/// The Kraken 2024 Elite: one per-LED set a second at most, counted from the start
/// of one to the start of the next (part 2, question 31).
pub(crate) const PACED_GAP: Duration = Duration::from_secs(1);
/// The Kraken 2024 Elite drops its sets while its screen takes frame data and for
/// about half a second after (part 2, question 31).
pub(crate) const FRAME_QUIET: Duration = Duration::from_millis(500);

/// Why a report was refused, with its first bytes.
fn refused(report: &[u8], why: &str) -> String {
    let head: Vec<String> = report.iter().take(6).map(|b| format!("{b:02X}")).collect();
    format!(
        "refused to send {} ({} bytes): {why}",
        head.join(" "),
        report.len()
    )
}

/// Whether every byte from `from` on is zero.
fn zeros(report: &[u8], from: usize) -> bool {
    report.iter().skip(from).all(|&b| b == 0)
}

/// `msg` is exactly `expected`, the one form section 6 allows.
fn exact(msg: &[u8], expected: &[u8]) -> Result<(), String> {
    if msg == expected {
        Ok(())
    } else {
        Err(refused(
            msg,
            "it differs from the only form section 6 allows",
        ))
    }
}

/// What may go out to one device, given what went out before.
#[derive(Clone, Debug)]
pub(crate) struct Gate {
    model: Model,
    /// Every write is the 512-byte report ([`Model::whole_reports`]).
    full: bool,
    /// A: the firmware takes duty tables (4 or later) on a model with cooling.
    tables: bool,
    /// Per-LED lighting channels frames may go to: the model's, or fewer once its
    /// accessory reply said so.
    channels: u8,
    /// Fan channels that may get 0 %: the user let them stop. A Kraken's fan is
    /// [`KRAKEN_FAN`].
    may_stop: [bool; 8],
    /// C: a frame's first half went out just before.
    half: bool,
    /// A: the point each channel's table goes on with, fan then pump.
    next_point: [usize; 2],
    /// The driver holds the unit's frame lock: no frame data is on its way to the
    /// screen ([`super::frame_lock`]).
    between_frames: bool,
    /// When the screen's last frame ended, as the driver read it with the lock.
    last_frame: Option<Instant>,
    /// The Kraken 2024 Elite: when the last per-LED set began (its first message went
    /// out), and the set under way (its mask, and the second byte of its last
    /// message).
    set_at: Option<Instant>,
    set: Option<(u8, u8)>,
}

impl Gate {
    /// A gate for `model` on this system.
    #[cfg(test)]
    pub(crate) fn new(model: Model) -> Self {
        Self::on(model, cfg!(windows))
    }

    /// A gate for `model` with the report sizes of Windows where `windows`, of
    /// other systems otherwise (part 2, section 3).
    pub(crate) fn on(model: Model, windows: bool) -> Self {
        Gate {
            model,
            full: model.whole_reports(windows),
            tables: false,
            channels: model.lighting.channels(),
            may_stop: [false; 8],
            half: false,
            next_point: [0; 2],
            between_frames: false,
            last_frame: None,
            set_at: None,
            set: None,
        }
    }

    /// Whether the driver holds the unit's frame lock now.
    pub(crate) fn between_frames(&mut self, held: bool) {
        self.between_frames = held;
    }

    /// When the screen's last frame ended ([`super::last_frame_end`]).
    pub(crate) fn last_frame(&mut self, ended: Option<Instant>) {
        self.last_frame = ended;
    }

    /// `report`, which the gate let through, went out at `now`: the 2024 Elite's next
    /// set counts from the start of this one only once it really went (question 31).
    pub(crate) fn wrote(&mut self, report: &[u8], now: Instant) {
        if self.model.lighting.paced() && report.len() >= 2 && report[..2] == [0x22, 0x10] {
            self.set_at = Some(now);
        }
    }

    /// A: the status showed firmware that takes tables (section 2.2). Never on a
    /// model without cooling (the M22).
    pub(crate) fn allow_tables(&mut self) {
        self.tables = self.model.variant == Variant::A
            && matches!(self.model.cooling, Cooling::Kraken { .. });
    }

    /// The lighting channels the accessory reply leaves (never more than the
    /// model's).
    pub(crate) fn light_channels(&mut self, n: u8) {
        self.channels = n.min(self.model.lighting.channels());
    }

    /// Whether fan channel `n` may get 0 %.
    pub(crate) fn let_stop(&mut self, n: usize, may: bool) {
        if let Some(s) = self.may_stop.get_mut(n) {
            *s = may;
        }
    }

    /// Lets `report` (as written, with its report id) through, or says why not.
    pub(crate) fn check(&mut self, report: &[u8]) -> Result<(), String> {
        self.check_at(report, Instant::now())
    }

    /// [`Gate::check`] at `now`.
    pub(crate) fn check_at(&mut self, report: &[u8], now: Instant) -> Result<(), String> {
        if let Some(why) = models::never_opened(NZXT, self.model.pid) {
            return Err(refused(
                report,
                &format!(
                    "{NZXT:04x}:{:04x} is never written to: {why}",
                    self.model.pid
                ),
            ));
        }
        if models::find(self.model.pid) != Some(&self.model) {
            return Err(refused(report, "the device isn't a model of section 2.1"));
        }
        match self.model.variant {
            Variant::A => self.check_a(report),
            Variant::C => self.check_c(report),
            _ => self.check_sized(report, now),
        }
    }

    /// B, D, E and H: the report's size (part 2, section 3), then its message.
    fn check_sized(&mut self, r: &[u8], now: Instant) -> Result<(), String> {
        // Whatever comes next ends the 2024 Elite's set under way, unless it goes on
        // with it.
        let set = self.set.take();
        let live = r.len() >= 2 && r[..2] == variant_live::COMMAND;
        let len = r.len();
        // The 2024 Plus's `26 14` is the whole report on every system (part 2,
        // question 32).
        if live {
            if !self.model.lighting.live() {
                return Err(refused(
                    r,
                    "only the Kraken 2024 Plus is lit with `26 14` (part 2, section 11)",
                ));
            }
            if len != LONG_REPORT {
                return Err(refused(
                    r,
                    "a `26 14` is the 512-byte report on every system",
                ));
            }
            if !zeros(r, variant_live::MAX_LEN) {
                return Err(refused(r, "a `26 14` carries at most 40 LEDs"));
            }
            return self.check_live(&r[..variant_live::MAX_LEN]);
        }
        if self.full {
            if len != LONG_REPORT {
                return Err(refused(
                    r,
                    "every write to this device is its 512-byte report",
                ));
            }
        } else if len != variant_de::LEN {
            return Err(refused(
                r,
                "messages to this device are 64 bytes, the command first",
            ));
        }
        if !zeros(r, variant_de::LEN) {
            return Err(refused(r, "the bytes after the 64-byte message are zero"));
        }
        self.check_message(&r[..variant_de::LEN], set, now)
    }

    /// Part 2, section 4.5: `26 14 <mask> <mask>` and the colours, to one of the
    /// lighting channels of a model lit with it.
    fn check_live(&self, m: &[u8]) -> Result<(), String> {
        self.light_channel(m)?;
        if m[3] != m[2] {
            return Err(refused(m, "byte 3 of a `26 14` repeats the mask"));
        }
        Ok(())
    }

    fn check_a(&mut self, r: &[u8]) -> Result<(), String> {
        if r.len() != variant_a::LEN || r[0] != variant_a::REQUEST {
            return Err(refused(r, "only output report 02 of 65 bytes goes out"));
        }
        match r[1] {
            variant_a::FRAME => {
                if self.model.lighting != Lighting::LogoRing {
                    return Err(refused(r, "this model has no lighting"));
                }
                if r[2..5] != [0x00, 0x00, variant_a::FRAME_STEP] {
                    return Err(refused(
                        r,
                        "only the static frame for logo and ring together goes out, never an \
                         animation",
                    ));
                }
                if !zeros(r, 8 + 3 * variant_a::RING) {
                    return Err(refused(r, "the bytes after the ring are zero"));
                }
                Ok(())
            }
            variant_a::POINT => self.point_a(r),
            _ => Err(refused(r, "not a request of section 6")),
        }
    }

    fn point_a(&mut self, r: &[u8]) -> Result<(), String> {
        if !self.tables {
            return Err(refused(
                r,
                "duty tables go out only on firmware 4 or later, and the M22 has no cooling",
            ));
        }
        let (slot, i, low) = match r[2] {
            b @ 0x80..=0xA3 => (0, usize::from(b - variant_a::FAN_POINTS), FAN_MIN_A),
            b @ 0xC0..=0xE3 => (1, usize::from(b - variant_a::PUMP_POINTS), PUMP_FLOOR_A),
            _ => {
                return Err(refused(
                    r,
                    "only table points (80–A3, C0–E3) go out; the direct duty is forbidden",
                ));
            }
        };
        if r[3] != variant_a::TEMPS[i] {
            return Err(refused(
                r,
                &format!("point {i} is at {} °C", variant_a::TEMPS[i]),
            ));
        }
        let duty = r[4];
        if duty > FULL {
            return Err(refused(r, "a duty above 100 %"));
        }
        if duty < low {
            return Err(refused(
                r,
                &format!("a point below {low} %, this channel's lowest"),
            ));
        }
        if i == variant_a::POINTS - 1 && duty != FULL {
            return Err(refused(r, "a table ends at 100 % at 60 °C"));
        }
        if !zeros(r, 5) {
            return Err(refused(r, "the bytes after the duty are zero"));
        }
        if i != 0 && self.next_point[slot] != i {
            return Err(refused(r, "a table's points go out in order from point 0"));
        }
        self.next_point[slot] = (i + 1) % variant_a::POINTS;
        Ok(())
    }

    fn check_c(&mut self, r: &[u8]) -> Result<(), String> {
        // Whatever comes next ends a frame's first half.
        let half = std::mem::take(&mut self.half);
        if variant_c::START.iter().any(|s| r == s) {
            return Ok(());
        }
        if r.len() != variant_c::LEN {
            return Err(refused(
                r,
                "reports 02 and 03 are 65 bytes; report 01 only starts the device",
            ));
        }
        let lit = self.model.lighting == Lighting::Chain;
        match (r[0], r[1]) {
            (variant_c::FIRST, variant_c::DUTY) => self.duty_c(r),
            (variant_c::FIRST, variant_c::FRAME) if lit => {
                if r[2..5] != [0x00, 0x00, variant_c::FRAME_STEP] {
                    return Err(refused(r, "only static frames go out, never an animation"));
                }
                if !zeros(r, 5 + 3 * variant_c::FIRST_LEDS) {
                    return Err(refused(r, "the bytes after LED 19 are zero"));
                }
                self.half = true;
                Ok(())
            }
            (variant_c::SECOND, _) if lit => {
                if !half {
                    return Err(refused(r, "a frame's second half follows its first"));
                }
                if r[variant_c::LEN - 1] != 0 {
                    return Err(refused(r, "the last byte is zero"));
                }
                Ok(())
            }
            _ => Err(refused(r, "not a request of section 6 for this device")),
        }
    }

    fn duty_c(&self, r: &[u8]) -> Result<(), String> {
        let n = usize::from(r[2]);
        if n >= usize::from(self.model.cooling.fans()) || r[3] != 0 {
            return Err(refused(r, "not one of this device's fan channels"));
        }
        self.duty_ok(r, n, r[4])?;
        if !zeros(r, 5) {
            return Err(refused(r, "the bytes after the duty are zero"));
        }
        Ok(())
    }

    /// A duty for fan channel `n`: at most 100 %, and 0 % only where the user let
    /// the fan stop.
    fn duty_ok(&self, report: &[u8], n: usize, duty: u8) -> Result<(), String> {
        if duty > FULL {
            return Err(refused(report, "a duty above 100 %"));
        }
        if duty == 0 && !self.may_stop.get(n).copied().unwrap_or(false) {
            return Err(refused(report, "0 % for fans the user hasn't let stop"));
        }
        Ok(())
    }

    fn check_message(
        &mut self,
        m: &[u8],
        set: Option<(u8, u8)>,
        now: Instant,
    ) -> Result<(), String> {
        let v = self.model.variant;
        let hub = v == Variant::H;
        let fans = matches!(v, Variant::D | Variant::E | Variant::H) && self.model.cooling.fans() > 0;
        let lit = self.model.lighting.per_led() && self.channels > 0;
        match (m[0], m[1]) {
            // Part 2, section 11 and question 30: no lighting message goes to a hub.
            (0x22 | 0x26 | 0x28 | 0x2A, _) if hub => Err(refused(
                m,
                "the hub gets no lighting message (part 2, section 11)",
            )),
            // Part 2, section 11: throttled and dropped where `26 14` lights.
            (0x22, _) if self.model.lighting.live() => Err(refused(
                m,
                "the HUE 2 per-LED messages never go to a Kraken lit with `26 14` (part 2, \
                 section 11)",
            )),
            (0x10, 0x01) if !hub => exact(m, &variant_de::firmware_request()),
            (0x10, 0x02) if hub => exact(m, &variant_h::firmware_request()),
            (0x20, 0x03) if hub || self.model.lighting.asks_accessories() => {
                exact(m, &variant_de::accessories_request())
            }
            (0x70, 0x02) if v.kraken_b() => exact(m, &variant_b::start()[0]),
            (0x70, 0x01) if v.kraken_b() => exact(m, &variant_b::start()[1]),
            (0x74, 0x01) if v.asks_status() => exact(m, &variant_b::status_request()),
            (0x30, 0x01) if v.kraken_b() && self.model.screen.is_some() => {
                exact(m, &variant_b::screen_request())
            }
            // Section 11, third check: never while the screen's frame data is on its way.
            (variant_b::TABLE, _) if v.kraken_b() => {
                if STREAMED.contains(&self.model.pid) && !self.between_frames {
                    return Err(refused(
                        m,
                        "a duty table goes to this Kraken only between its screen's frames \
                         (section 11)",
                    ));
                }
                self.table_b(m)
            }
            (0x60, 0x02) if hub => exact(m, &variant_h::start()),
            (0x60, 0x02) if fans => exact(m, &variant_de::interval(v)),
            (0x60, 0x03) if fans && !hub => exact(m, &variant_de::detection()),
            (0x62, 0x01) if fans => self.duty_d(m),
            (0x22, 0x10) | (0x22, 0x11) if lit => {
                self.light_channel(m)?;
                if m[3] != 0 {
                    return Err(refused(m, "byte 3 of a colour message is zero"));
                }
                self.paced(m, set, now)
            }
            (0x22, 0xA0) if lit => {
                self.light_channel(m)?;
                exact(m, &variant_de::apply(m[2]))?;
                self.paced(m, set, now)
            }
            _ => Err(refused(m, "not a request of section 6 for this device")),
        }
    }

    /// The Kraken 2024 Elite's per-LED messages (part 2, question 31): only while the
    /// driver holds the frame lock, and [`FRAME_QUIET`] after the screen's last frame
    /// ended; a set whole and in order (`22 10`, then `22 11` at most once, then
    /// `22 A0`, all to one channel); a new set no sooner than [`PACED_GAP`] after the
    /// last one began. `set` is the set under way.
    fn paced(&mut self, m: &[u8], set: Option<(u8, u8)>, now: Instant) -> Result<(), String> {
        if !self.model.lighting.paced() {
            return Ok(());
        }
        if !self.between_frames {
            return Err(refused(
                m,
                "this Kraken's colours go out only between its screen's frames (part 2, \
                 question 31)",
            ));
        }
        if self.last_frame.is_some_and(|t| now.saturating_duration_since(t) < FRAME_QUIET) {
            return Err(refused(
                m,
                "this Kraken's colours wait half a second after its screen's frame data \
                 (part 2, question 31)",
            ));
        }
        let (mask, step) = (m[2], m[1]);
        match step {
            0x10 => {
                if self.set_at.is_some_and(|at| now.saturating_duration_since(at) < PACED_GAP) {
                    return Err(refused(
                        m,
                        "this Kraken takes one set of colours a second at most (part 2, \
                         question 31)",
                    ));
                }
                self.set = Some((mask, step));
            }
            0x11 if set == Some((mask, 0x10)) => self.set = Some((mask, step)),
            0xA0 if matches!(set, Some((k, 0x10 | 0x11)) if k == mask) => {}
            _ => {
                return Err(refused(
                    m,
                    "a set of colours goes out whole, in order, to one channel",
                ));
            }
        }
        Ok(())
    }

    /// The lighting channel a per-LED or `26 14` message goes to: one bit, one of
    /// the model's channels.
    fn light_channel(&self, m: &[u8]) -> Result<(), String> {
        let mask = m[2];
        if mask.count_ones() != 1 || mask.trailing_zeros() >= u32::from(self.channels) {
            return Err(refused(
                m,
                "the mask names one of this device's lighting channels",
            ));
        }
        Ok(())
    }

    fn table_b(&self, m: &[u8]) -> Result<(), String> {
        let channel = m[1];
        let fan = match channel {
            variant_b::PUMP => false,
            variant_b::FAN if self.model.cooling == (Cooling::Kraken { fan: true }) => true,
            _ => {
                return Err(refused(
                    m,
                    "a table goes to the pump, or to the fan of a cooler that has one",
                ));
            }
        };
        if m[2..4] != variant_b::flags(self.model.variant, channel) {
            return Err(refused(m, "other flag bytes than this cooler's"));
        }
        let duties = &m[variant_b::DUTIES..variant_b::DUTIES + variant_b::POINTS];
        if duties.iter().any(|&d| d > FULL) {
            return Err(refused(m, "a duty above 100 %"));
        }
        if !fan && duties.iter().any(|&d| d < PUMP_FLOOR_B) {
            return Err(refused(m, "a pump point below the 20 % floor"));
        }
        if fan && !self.may_stop[KRAKEN_FAN] && duties.contains(&0) {
            return Err(refused(m, "0 % for fans the user hasn't let stop"));
        }
        if duties[variant_b::POINTS - 1] != FULL {
            return Err(refused(m, "a table ends at 100 % at 59 °C"));
        }
        if !zeros(m, variant_b::DUTIES + variant_b::POINTS) {
            return Err(refused(m, "the bytes after the duties are zero"));
        }
        Ok(())
    }

    fn duty_d(&self, m: &[u8]) -> Result<(), String> {
        let mask = m[2];
        let n = mask.trailing_zeros() as usize;
        if mask.count_ones() != 1 || n >= usize::from(self.model.cooling.fans()) {
            return Err(refused(m, "one of this device's fan channels per message"));
        }
        self.duty_ok(m, n, m[3 + n])?;
        if m.iter()
            .enumerate()
            .skip(3)
            .any(|(i, &b)| i != 3 + n && b != 0)
        {
            return Err(refused(m, "the other channels' slots are zero"));
        }
        Ok(())
    }
}
