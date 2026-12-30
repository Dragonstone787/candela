//! One device per stick (1.1), and one for the HyperX chip that drives every
//! stick of its kit (2.5): it takes the stick (7.2), sets its colours, and hands
//! the stick back to its own effect when Candela stops with it (6.4). Every
//! request goes through the stick's own [`Port`], which reaches only its address.

use super::DRIVER;
use super::detect::{self, CorsairIdentity, FoundStick, Identity};
use super::gate::{Chip, Port};
use super::kingston::{self, BACK_BUDGET, EndFirst, FirstTry, KingstonOwn, Kit, SERVICE_STOPS, StopTimes, WriteError};
use super::makers::Maker;
use super::protocol as p;
use crate::bus::{HoldError, Op};
use crate::conflicts;
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, Resend, Rgb,
    SleepLighting, ZoneInfo, ZoneLayout,
};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// How often the programs that drive memory lighting too are looked for while a
/// stick is lit.
pub(crate) const LOOK_EVERY: Duration = Duration::from_secs(3);

/// How many frames in a row may fail at a Corsair stick that still reads right.
const FAILED_FRAMES: u8 = 3;

/// Lists the running programs' names (the conflict check, 12).
pub(crate) type Running = Arc<dyn Fn() -> Vec<String> + Send + Sync>;

/// What every stick shares with the driver's run.
#[derive(Clone)]
pub(crate) struct Shared {
    pub running: Running,
    pub own: OwnStates,
    pub left_alone: LeftAlone,
    /// Counts the PC's wake-ups ([`super::woke`]).
    pub wakes: Arc<AtomicU64>,
    /// [`LOOK_EVERY`], or none in the tests.
    pub look_every: Duration,
    /// What the Kingston sticks share.
    pub kit: Kit,
}

/// A DDR5 stick's own state (section 10), read when Candela first takes it: what
/// hand-back restores.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OwnState {
    pub effect: u8,
    pub speed: u8,
    pub direction: u8,
    /// Read, not written back: 6.4's hand-back doesn't name it (section 14,
    /// question 18).
    pub direct: u8,
    /// The effect colours, 3 bytes per LED (red, blue, green).
    pub colors: Vec<u8>,
}

/// The sticks' own states by address (ENE DDR5, Kingston), kept for the life of
/// the service: a stick opened again (after a new search) still hands back what
/// it showed before Candela first took it.
pub(crate) struct OwnStates<T = OwnState>(Arc<Mutex<BTreeMap<u8, T>>>);

impl<T> Clone for OwnStates<T> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<T> Default for OwnStates<T> {
    fn default() -> Self {
        Self(Arc::default())
    }
}

impl<T: Clone> OwnStates<T> {
    pub(crate) fn get(&self, addr: u8) -> Option<T> {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&addr)
            .cloned()
    }

    fn keep(&self, addr: u8, state: T) {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(addr)
            .or_insert(state);
    }
}

/// Sticks that get nothing more, by address, and why: the Corsair DDR4 sticks
/// that can't be lit live or stopped answering, until Candela restarts (2.9.2:
/// such a stick isn't tried in a loop); the Kingston sticks a write failed at five
/// times, until the next search (7.3).
#[derive(Clone, Default)]
pub(crate) struct LeftAlone(Arc<Mutex<BTreeMap<u8, String>>>);

impl LeftAlone {
    fn all(&self) -> MutexGuard<'_, BTreeMap<u8, String>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn add(&self, addr: u8, why: String) {
        self.all().insert(addr, why);
    }

    pub(crate) fn has(&self, addr: u8) -> bool {
        self.all().contains_key(&addr)
    }

    pub(crate) fn why(&self, addr: u8) -> Option<String> {
        self.all().get(&addr).cloned()
    }

    pub(crate) fn notes(&self) -> Vec<String> {
        self.all().values().cloned().collect()
    }

    pub(crate) fn clear(&self) {
        self.all().clear();
    }
}

/// The HyperX chip's sticks, by the SPD slot of each, in the order of 2.5 (slots
/// 0, 2, 1, 3).
pub(crate) fn hyperx_sticks(blocks: u8) -> Vec<usize> {
    [0, 2, 1, 3]
        .into_iter()
        .filter(|&n| blocks & (1 << n) != 0)
        .collect()
}

/// The LEDs of a stick (2.3.4, 2.6, 2.9.1).
pub(crate) fn led_count(chip: Chip) -> usize {
    match chip {
        Chip::EneDdr4 { leds, .. } | Chip::EneDdr5 { leds } => leds,
        Chip::Xtreem => p::XTREEM_LEDS,
        Chip::CorsairDdr4 { line } => line.leds,
        Chip::Kingston { ddr5, .. } => p::kingston_leds(ddr5),
        Chip::Hyperx { blocks } => p::HYPERX_LEDS * hyperx_sticks(blocks).len(),
    }
}

/// The product and its maker, from the chip, its version and the maker the
/// sources named (2.3.1). A G.Skill DDR5 stick may be a Trident Z5 RGB or a Z5 Neo
/// RGB: the description gives no way to tell them apart.
fn product(stick: &FoundStick) -> (&'static str, &'static str) {
    match (stick.chip, stick.version.as_str(), stick.maker) {
        (Chip::CorsairDdr4 { line }, ..) => (stick.named.unwrap_or(line.name), "Corsair"),
        (Chip::Xtreem, ..) => ("T-Force Xtreem ARGB", "TeamGroup"),
        (Chip::EneDdr4 { .. }, "DIMM_LED-0102", _) => ("G.Skill Trident Z RGB", "G.Skill"),
        (Chip::EneDdr4 { .. }, "DIMM_LED-0103", _) => ("T-Force Delta RGB", "TeamGroup"),
        (Chip::EneDdr4 { .. }, ..) => ("GeIL Super Luce RGB", "GeIL"),
        (Chip::EneDdr5 { .. }, _, Some(Maker::GSkill)) => {
            ("G.Skill Trident Z5 RGB / Z5 Neo RGB", "G.Skill")
        }
        (Chip::EneDdr5 { .. }, ..) => ("ENE DDR5 RGB memory", "ENE"),
        (Chip::Kingston { .. }, ..) => (stick.named.unwrap_or("Kingston FURY RGB"), "Kingston"),
        // Fury or Predator isn't read (2.5.2).
        (Chip::Hyperx { .. }, ..) => ("HyperX / Kingston FURY DDR4", "Kingston"),
    }
}

/// A full frame of `stick` (every LED, every byte), as the holds of the bus it
/// takes: for pacing.
pub(crate) fn full_frame(stick: &FoundStick) -> Vec<Vec<Op>> {
    let a = stick.addr;
    let leds = led_count(stick.chip);
    match stick.chip {
        Chip::EneDdr4 { generation, .. } => {
            p::block_frame(a, generation.direct_colors(), &vec![[0; 3]; leds])
        }
        Chip::Xtreem => p::block_frame(a, p::XTREEM_COLORS, &vec![[0; 3]; leds]),
        Chip::CorsairDdr4 { .. } => vec![p::corsair_frame(a, &vec![Rgb::BLACK; leds], false)],
        Chip::EneDdr5 { .. } => {
            let mut holds: Vec<Vec<Op>> = (0..3 * leds as u16)
                .map(|i| p::write_register(a, p::EFFECT_COLORS_GEN2 + i, 0))
                .collect();
            holds.push(p::write_register(a, p::APPLY_REG, p::APPLY));
            holds
        }
        // 7.3, the first frame: begin, effect, brightness, every colour, end.
        Chip::Kingston { .. } => {
            let mut regs = vec![
                (p::KINGSTON_BRACKET, p::KINGSTON_BEGIN),
                (p::KINGSTON_EFFECT, p::KINGSTON_LIVE),
                (p::KINGSTON_BRIGHTNESS, p::MAX_BRIGHTNESS),
            ];
            regs.extend((0..3 * leds as u8).map(|i| (p::KINGSTON_COLORS + i, 0)));
            regs.push((p::KINGSTON_BRACKET, p::KINGSTON_END));
            regs.into_iter().map(|(r, v)| vec![p::write_plain(a, r, v)]).collect()
        }
        // 7.4: every LED of every stick, then the closing pair.
        Chip::Hyperx { blocks } => {
            let mut holds = Vec::new();
            for n in hyperx_sticks(blocks) {
                for i in 0..p::HYPERX_LEDS {
                    holds.extend(hyperx_led(a, n, i, [0; 3]).into_iter().map(|op| vec![op]));
                }
            }
            holds.extend(hyperx_close(a).into_iter().map(|op| vec![op]));
            holds
        }
    }
}

/// One LED of the HyperX stick in slot `n` (7.4 step 2, G10): its own start of
/// the transaction, red, green and blue, and brightness 100.
fn hyperx_led(a: u8, n: usize, i: usize, rgb: [u8; 3]) -> Vec<Op> {
    hyperx_led_writes(n, i, rgb)
        .into_iter()
        .map(|(reg, value)| p::write_plain(a, reg, value))
        .collect()
}

/// [`hyperx_led`]'s registers and values.
fn hyperx_led_writes(n: usize, i: usize, rgb: [u8; 3]) -> [(u8, u8); 5] {
    let base = p::HYPERX_BLOCKS[n] + 3 * i as u8;
    [
        (p::HYPERX_TRANSACTION, 0x01),
        (base, rgb[0]),
        (base + 1, rgb[1]),
        (base + 2, rgb[2]),
        (base + 0x10, p::MAX_BRIGHTNESS),
    ]
}

/// The pair that closes a HyperX frame, once after its last LED (7.4 step 3).
fn hyperx_close(a: u8) -> Vec<Op> {
    HYPERX_CLOSE.iter().map(|&(reg, value)| p::write_plain(a, reg, value)).collect()
}

/// The closing pair's registers and values.
const HYPERX_CLOSE: [(u8, u8); 2] = [(p::HYPERX_TRANSACTION, 0x02), (p::HYPERX_TRANSACTION, 0x03)];

/// The HyperX chip's hand-back: its power-on rainbow (2.5.5, G18), with its
/// start and its closing pair.
fn hyperx_rainbow() -> Vec<(u8, u8)> {
    let mut regs = vec![(p::HYPERX_TRANSACTION, 0x01)];
    regs.extend(p::HYPERX_RAINBOW);
    regs.extend(HYPERX_CLOSE);
    regs
}

/// What ended a bracket's writes before their end ([`MemoryStick::cut_short`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cut {
    /// A stick of the kit saw a lighting program: the end, then nothing (12).
    Seen,
    /// In a frame, the service began its stop ([`kingston::Ending`]).
    Ending,
}

/// What a Kingston stick holds as far as Candela wrote it since it took the
/// stick (`None`: not known). The end it is owed is the kit's
/// ([`kingston::Owed`]).
#[derive(Clone, Copy, Debug, Default)]
struct KingstonShown {
    effect: Option<u8>,
    brightness: Option<u8>,
}

/// One memory stick.
pub(crate) struct MemoryStick {
    info: DeviceInfo,
    zones: Vec<ZoneInfo>,
    port: Port,
    addr: u8,
    chip: Chip,
    leds: usize,
    fps: f32,
    /// The colours the stick holds, per colour slot in the chip's order (red, blue,
    /// green); `None` when not known.
    shown: Option<Vec<[u8; 3]>>,
    /// Whether the adapter does block writes (ENE DDR4 falls back to one byte per
    /// pointer write when it doesn't).
    block_writes: bool,
    /// Candela took the stick and hasn't handed it back.
    taken: bool,
    /// When the programs that drive memory lighting were last looked for.
    looked: Option<Instant>,
    /// Handed back to such a program: why, until the stick is taken again.
    left: Option<String>,
    /// The count of wake-ups when Candela last took the stick.
    taken_after: u64,
    /// Frames in a row a Corsair stick didn't take.
    failed_frames: u8,
    /// A Kingston stick's effect, brightness and bracket.
    kingston: KingstonShown,
    shared: Shared,
}

impl MemoryStick {
    pub(crate) fn new(
        port: Port,
        bus_key: &str,
        stick: FoundStick,
        fps: f32,
        shared: Shared,
    ) -> Self {
        let addr = stick.addr;
        let (name, vendor) = product(&stick);
        let leds = led_count(stick.chip);
        Self {
            info: DeviceInfo {
                id: format!("{DRIVER}:{bus_key}:{addr:02x}"),
                name: format!("{name} (0x{addr:02X})"),
                vendor: vendor.into(),
                kind: DeviceKind::Memory,
                driver: DRIVER.into(),
                location: format!("{}, address 0x{addr:02X}", port.label()),
                serial: None,
                firmware: (!stick.version.is_empty()).then(|| stick.version.clone()),
                product: None,
            },
            // A straight line in register (or logical) order; which end LED 1 is at
            // isn't known (9). The HyperX chip: one line per stick, in the order of
            // 2.5.
            zones: match stick.chip {
                Chip::Hyperx { blocks } => hyperx_sticks(blocks)
                    .into_iter()
                    .map(|n| ZoneInfo::new(format!("Slot {n}"), p::HYPERX_LEDS, ZoneLayout::Linear))
                    .collect(),
                _ => vec![ZoneInfo::new("Stick", leds, ZoneLayout::Linear)],
            },
            port,
            addr,
            chip: stick.chip,
            leds,
            fps,
            shown: None,
            block_writes: true,
            taken: false,
            looked: None,
            left: None,
            taken_after: 0,
            failed_frames: 0,
            kingston: KingstonShown::default(),
            shared,
        }
    }

    /// The programs that drive memory lighting too, running now (12). The kit
    /// keeps what the look found, for every Kingston and HyperX stick.
    fn look(&self) -> Vec<&'static str> {
        let clash = conflicts::dram_clash(&(self.shared.running)());
        self.shared.kit.seen.looked(&clash);
        clash
    }

    /// Kingston and HyperX, before each begin (a frame's, a hand-back's, an owed
    /// end's): when a stick of the kit saw a lighting program, this one sends
    /// nothing either, without a look of its own.
    fn check_seen(&mut self) -> DeviceResult<()> {
        match self.shared.kit.seen.get() {
            Some(clash) => {
                self.leave_to(&clash);
                Err(DeviceError::Io(left_because(&clash)))
            }
            None => Ok(()),
        }
    }

    /// Refuses while a program that drives memory lighting runs (12).
    fn check_alone(&self) -> DeviceResult<()> {
        let clash = self.look();
        if clash.is_empty() {
            Ok(())
        } else {
            Err(DeviceError::Unsupported(format!(
                "memory stick lighting doesn't start while {} runs",
                clash.join(", ")
            )))
        }
    }

    /// Hands the stick back, once, when a program that drives memory lighting
    /// started since Candela took it. A look counts for [`LOOK_EVERY`]. The stick
    /// is taken again by the next start, once that program is gone.
    fn step_aside(&mut self) -> DeviceResult<()> {
        if let Some(why) = &self.left {
            return Err(DeviceError::Io(why.clone()));
        }
        if !self.taken || self.looked.is_some_and(|at| at.elapsed() < self.shared.look_every) {
            return Ok(());
        }
        self.looked = Some(Instant::now());
        let clash = self.look();
        if clash.is_empty() {
            return Ok(());
        }
        let clash = clash.join(", ");
        if matches!(self.chip, Chip::Kingston { .. } | Chip::Hyperx { .. }) {
            self.leave_to(&clash);
        } else {
            tracing::warn!("{}: {clash} started; handing the stick's lighting back", self.info.name);
            if let Err(e) = self.stop() {
                tracing::warn!("{}: {e}", self.info.name);
            }
            self.left = Some(left_because(&clash));
        }
        Err(DeviceError::Io(left_because(&clash)))
    }

    /// Kingston and HyperX, once another lighting program runs: nothing at all
    /// while it does, not even an end Candela still owes; its own brackets take
    /// the sticks over (12, question 43.5). The next take starts afresh: the
    /// identity test, then the first frame whole.
    fn leave_to(&mut self, clash: &str) {
        tracing::warn!("{}: {clash} started; Candela sends the stick nothing while it runs", self.info.name);
        self.shared.kit.owed.clear(self.addr);
        self.port.session().forget(self.addr);
        self.taken = false;
        self.forget_shown();
        self.left = Some(left_because(clash));
    }

    /// The identity test again, at this stick's address only (7.5): after the PC
    /// woke up, or after the bus's state became unknown. Kingston's and the HyperX
    /// chip's reads stop at a stop (`stop`) once the service's time is over, and
    /// in a take once the service stops.
    fn identify(&self, stop: bool) -> DeviceResult<()> {
        let a = self.addr;
        let kit = &self.shared.kit;
        let late = || if stop { kit.too_late() } else { kit.ending.get().is_some() };
        let same = match self.chip {
            Chip::EneDdr4 { generation, leds } => matches!(
                detect::ene_ddr4_identity(&self.port, a),
                Identity::Ene { generation: g, leds: n, .. } if g == generation && n == leds
            ),
            Chip::EneDdr5 { leds } => {
                matches!(detect::ene_ddr5_identity(&self.port, a), Ok(Some((_, n))) if n == leds)
            }
            Chip::Xtreem => detect::xtreem_signature(&self.port, a),
            Chip::Kingston { model, .. } => {
                kingston::identity(&self.port, a, kit, &late) == kingston::Identity::Fury(model)
            }
            Chip::Hyperx { .. } => detect::hyperx_identity(&self.port, &late).is_ok(),
            Chip::CorsairDdr4 { line } => {
                match detect::corsair_identity(&self.port, a, crate::corsair_dram::PROBE_GAP) {
                    CorsairIdentity::Live { line: now, .. } => now == line,
                    CorsairIdentity::Unread(e) => return Err(e),
                    CorsairIdentity::LeaveAlone(why) => return Err(self.leave_alone(why)),
                    CorsairIdentity::NotThere => false,
                }
            }
        };
        if same {
            self.port.session().verify(a, self.chip);
            Ok(())
        } else if matches!(self.chip, Chip::Kingston { .. } | Chip::Hyperx { .. }) && late() {
            // Its reads were cut short: by the time the service has left, or in a
            // take by the service's stop.
            Err(DeviceError::Io(if stop {
                format!(
                    "the stick at 0x{a:02X} couldn't be identified again before the time Candela has to stop ran out"
                )
            } else {
                SERVICE_STOPS.into()
            }))
        } else {
            self.port.session().forget(a);
            Err(DeviceError::Protocol(format!(
                "the stick at 0x{a:02X} no longer passes its identity test; Candela leaves it alone until \
                 a new search"
            )))
        }
    }

    /// The Corsair stick gets nothing more until Candela restarts (2.9.2).
    fn leave_alone(&self, why: String) -> DeviceError {
        let a = self.addr;
        tracing::warn!("{}: {why}; nothing more is sent to it until Candela restarts", self.info.name);
        self.port.session().shut(a);
        self.shared.left_alone.add(a, why.clone());
        DeviceError::Io(why)
    }

    /// A whole frame (2.9.4), both blocks in one hold. When the stick doesn't take
    /// it, one more look at its signature (reads only) tells whether it still
    /// answers; if not, or after [`FAILED_FRAMES`] in a row, it is left alone.
    fn write_corsair(&mut self, line: &p::CorsairLine, colors: &[Rgb]) -> DeviceResult<()> {
        let a = self.addr;
        let sent = match self.port.hold(p::corsair_frame(a, colors, line.reversed)) {
            // Nothing reached the bus (a paused memory bus, PawnIO that couldn't be
            // opened again): not the stick's doing, and no failed frame.
            Err(HoldError::NotRun(e)) => return Err(e),
            held => held
                .map_err(DeviceError::from)
                .and_then(|replies| replies.into_iter().try_for_each(|r| r.into_done())),
        };
        let e = match sent {
            Ok(()) => {
                self.failed_frames = 0;
                return Ok(());
            }
            // The bus was busy or is gone, or its state became unknown: not the
            // stick's doing.
            Err(e @ (DeviceError::Timeout | DeviceError::Disconnected)) => return Err(e),
            Err(e) if !self.port.session().verified(a) => return Err(e),
            Err(e) => e,
        };
        self.failed_frames += 1;
        let answers = match detect::corsair_signature(&self.port, a) {
            Err(e @ (DeviceError::Timeout | DeviceError::Disconnected)) => return Err(e),
            other => other.unwrap_or(false),
        };
        if answers && self.failed_frames < FAILED_FRAMES {
            return Err(e);
        }
        Err(self.leave_alone(format!("the Corsair stick at 0x{a:02X} stopped answering ({e})")))
    }

    /// Takes the stick (7.2): its identity test if it's due, then the mode Candela
    /// drives it in. When the SMBus mutex came from a program that ended holding
    /// it during this, the hold that met it wrote nothing: the identity test and
    /// the mode once more (7.5).
    fn take(&mut self) -> DeviceResult<()> {
        let before = self.port.session().abandons();
        match self.take_once() {
            Err(_) if self.port.session().abandons() != before => self.take_once(),
            other => other,
        }
    }

    fn take_once(&mut self) -> DeviceResult<()> {
        if let Some(why) = self.shared.left_alone.why(self.addr) {
            return Err(DeviceError::Io(why));
        }
        if let Some(why) = self.shared.kit.given_up.why(self.addr) {
            return Err(DeviceError::Io(why));
        }
        self.not_stopping()?;
        self.check_alone()?;
        self.looked = Some(Instant::now());
        self.taken_after = self.shared.wakes.load(Ordering::Acquire);
        if !self.port.session().verified(self.addr) {
            self.identify(false)?;
        }
        self.shown = None;
        let a = self.addr;
        match self.chip {
            Chip::EneDdr4 { .. } => {
                self.port.send(p::write_register(a, p::DIRECT_MODE, 1))?;
                self.port
                    .send(p::write_register(a, p::APPLY_REG, p::APPLY))?;
                let back = self.port.read_register(a, p::DIRECT_MODE)?;
                if back != 1 {
                    return Err(DeviceError::Protocol(format!(
                        "direct mode didn't take at 0x{a:02X}: 0x8020 reads {back}"
                    )));
                }
            }
            Chip::EneDdr5 { leds } => {
                if self.shared.own.get(a).is_none() {
                    let state = self.read_state(leds)?;
                    self.shared.own.keep(a, state);
                }
                self.port.send(p::write_register(a, p::DIRECT_MODE, 0))?;
                self.port.send(p::write_register(a, p::EFFECT, p::STATIC))?;
                let direct = self.port.read_register(a, p::DIRECT_MODE)?;
                let effect = self.port.read_register(a, p::EFFECT)?;
                if (direct, effect) != (0, p::STATIC) {
                    return Err(DeviceError::Protocol(format!(
                        "the static effect didn't take at 0x{a:02X}: 0x8020 reads {direct}, 0x8021 reads {effect}"
                    )));
                }
            }
            Chip::Xtreem => {
                // The description names no read-back for the Xtreem (section 14,
                // question 17): none is sent.
                self.port.send(p::write_register(a, p::XTREEM_DIRECT, 1))?;
                self.port
                    .send(p::write_register(a, p::XTREEM_APPLY, p::APPLY))?;
            }
            // There is no mode to enter: frames take effect directly (2.9.4).
            Chip::CorsairDdr4 { .. } => {}
            // Reads only (7.3 step 1); the first frame enters live colours. An end
            // the stick is owed goes first, after the identity reads.
            Chip::Kingston { ddr5, .. } => {
                if self.shared.kit.own.get(a).is_none() {
                    let state = self.read_kingston_state(ddr5)?;
                    self.shared.kit.own.keep(a, state);
                }
                self.kingston.effect = None;
                self.kingston.brightness = None;
                let kit = self.shared.kit.clone();
                if !kit.owed.get(a).is_empty() {
                    let _turn = kit.alone(a);
                    self.not_stopping()?;
                    self.send_owed(None)?;
                }
            }
            // The per-LED mode (7.4 step 1), also after every wake-up, after what
            // the chip is owed.
            Chip::Hyperx { .. } => {
                self.hyperx_writes(
                    &[(p::HYPERX_TRANSACTION, 0x01), p::HYPERX_PER_LED, HYPERX_CLOSE[0], HYPERX_CLOSE[1]],
                    None,
                )?;
            }
        }
        self.taken = true;
        self.left = None;
        Ok(())
    }

    /// A Kingston stick's state (section 10): effect and brightness, and the
    /// colours when the effect shows another program's per-LED colours (0x10, or
    /// 0x13 with breathing). Reads only.
    /// The effect handed back is the gate's start value, which it keeps only now
    /// that the whole state was read (one source, 2.4.6).
    fn read_kingston_state(&self, ddr5: bool) -> DeviceResult<KingstonOwn> {
        let a = self.addr;
        let kit = &self.shared.kit;
        // Read in a take: none once the service stops.
        let late = || kit.ending.get().is_some();
        let read = |cmd: u8| {
            kingston::read(&self.port, a, cmd, kit, &late).ok_or_else(|| {
                // Cut off by the service's stop, as the identity reads are.
                DeviceError::Io(if late() {
                    SERVICE_STOPS.into()
                } else {
                    format!("register 0x{cmd:02X} of the stick at 0x{a:02X} couldn't be read")
                })
            })
        };
        let effect = read(p::KINGSTON_EFFECT)?;
        let brightness = read(p::KINGSTON_BRIGHTNESS)?;
        let colors = if matches!(effect, 0x10 | 0x13) {
            let mut colors = Vec::new();
            for i in 0..p::kingston_leds(ddr5) as u8 {
                let reg = p::KINGSTON_COLORS + 3 * i;
                colors.push([read(reg)?, read(reg + 1)?, read(reg + 2)?]);
            }
            Some(colors)
        } else {
            None
        };
        let effect = self.port.session().keep_start(a).ok_or_else(|| {
            DeviceError::Protocol(format!("the effect of the stick at 0x{a:02X} wasn't seen answered"))
        })?;
        Ok(KingstonOwn { effect, brightness, colors })
    }

    /// One write to this chip: for Kingston tried as 7.3 says, for the HyperX
    /// chip one hold (2.5.4). A hold that never got the SMBus lock is
    /// [`WriteError::Busy`] for both; at a stop (`until`) it is tried again
    /// until then. Its first try as `first` says.
    fn put(&self, reg: u8, value: u8, until: Option<Instant>, first: FirstTry) -> Result<(), WriteError> {
        let kit = &self.shared.kit;
        if matches!(self.chip, Chip::Kingston { .. }) {
            return kingston::write(&self.port, self.addr, reg, value, kit, until, first);
        }
        kingston::write_hyperx(&self.port, self.addr, reg, value, kit, until, first)
    }

    /// Once the service stops, no frame or take of a Kingston stick or the HyperX
    /// chip starts a hold: the stop's hand-back comes, in the stop's time. The
    /// other families' sticks go on as before (a Corsair DDR4 stick keeps the last
    /// frame it got, as nothing hands it back).
    fn not_stopping(&self) -> DeviceResult<()> {
        let kit_chip = matches!(self.chip, Chip::Kingston { .. } | Chip::Hyperx { .. });
        match self.shared.kit.ending.get() {
            Some(_) if kit_chip => Err(DeviceError::Io(SERVICE_STOPS.into())),
            _ => Ok(()),
        }
    }

    /// An end, or a write of the HyperX closing pair. At a stop (`until`), when
    /// the epoch moved since this chip's identity (an SMBus mutex that came
    /// abandoned during the hand-back: the bus's state isn't known, and the gate
    /// lets nothing through before the identity passed again, 7.5), the identity
    /// goes first, while there is time ([`Self::identify_for_end`]); once more
    /// when this write's own hold met such a mutex. `first`: its first try's
    /// rule; a closing try ([`FirstTry::Closing`]) is one, not given again.
    fn put_end(&self, reg: u8, value: u8, until: Option<Instant>, mut first: FirstTry) -> Result<(), WriteError> {
        let mut again = until.is_some();
        loop {
            if let Err(e) = self.identify_for_end(until) {
                return Err(WriteError::Stopped { e, sent: false });
            }
            let put = self.put(reg, value, until, first);
            if first == FirstTry::Closing {
                first = FirstTry::Usual;
            }
            let abandoned = matches!(put, Err(WriteError::Stopped { sent: true, .. }))
                && !self.port.session().verified(self.addr);
            if !(abandoned && std::mem::take(&mut again)) {
                return put;
            }
        }
    }

    /// At a stop (`until`), before an end: the identity again when this chip
    /// isn't identified in this epoch, unless the time is up (until `until`, and
    /// the service's [`kingston::LAST_TRY`]). A given-up stick's identity reads
    /// the gate refuses: none.
    fn identify_for_end(&self, until: Option<Instant>) -> DeviceResult<()> {
        let a = self.addr;
        let kit = &self.shared.kit;
        let Some(until) = until else {
            return Ok(());
        };
        if self.port.session().verified(a) || kit.given_up.has(a) {
            return Ok(());
        }
        if kit.clock.now() >= until || kit.too_late() {
            return Err(DeviceError::Io(format!(
                "the stick at 0x{a:02X} couldn't be identified again before the time Candela has to stop ran out"
            )));
        }
        self.identify(true)
    }

    /// At a stop, a hand-back the time ran out for at its first write (`e`): one
    /// log line that says why.
    fn not_handed_back(&self, e: &WriteError) {
        let keeps = if matches!(self.chip, Chip::Hyperx { .. }) { "the sticks keep" } else { "it keeps" };
        if e.lock_kept() {
            tracing::warn!(
                "{}: not handed back: another program kept the SMBus lock until the time Candela has to stop ran \
                 out, so {keeps} Candela's colours",
                self.info.name
            );
        } else {
            tracing::warn!(
                "{}: not handed back: the time Candela has to stop ran out, so {keeps} Candela's colours",
                self.info.name
            );
        }
    }

    /// Nothing more to this Kingston stick until the next search but the end it
    /// owes (7.3), while it is identified in this epoch, tried up to five times in
    /// all, with one log line.
    fn give_up(&mut self, e: DeviceError) -> DeviceError {
        let a = self.addr;
        if let Some(why) = self.shared.kit.given_up.why(a) {
            return DeviceError::Io(why);
        }
        let why = format!(
            "a write to the Kingston stick at 0x{a:02X} failed five times ({e}); Candela sends it nothing more \
             until the next search but the end of its bracket, tried up to five times"
        );
        tracing::warn!("{}: {why}", self.info.name);
        self.port.session().shut(a);
        self.shared.kit.given_up.add(a, why.clone());
        self.taken = false;
        DeviceError::Io(why)
    }

    /// What this chip is owed, first and alone (an end, or the rest of a HyperX
    /// closing pair), after a look at the kit's mark ([`Self::check_seen`]); see
    /// [`Self::send_owed_now`]. A Kingston stick's caller holds its turn on the
    /// kit. `until`: at a stop, the time a missed lock is tried again until.
    fn send_owed(&mut self, until: Option<Instant>) -> DeviceResult<()> {
        if self.shared.kit.owed.get(self.addr).is_empty() {
            return Ok(());
        }
        self.check_seen()?;
        self.send_owed_now(until)
    }

    /// What this chip is owed, without a look at the kit's mark: also the end of
    /// a bracket a lighting program was seen in the middle of (12). Each write is
    /// no longer owed once it went out; at a stop after the identity again when
    /// the epoch moved ([`Self::put_end`]). The HyperX pair's first write starts
    /// only while its second still can ([`FirstTry::OpensPair`]); at a stop the
    /// second gets its closing try once this call sent the first
    /// ([`FirstTry::Closing`]). An end tried five times without a reply is owed
    /// no more: the stick is given up. A given-up stick's end that the gate
    /// refuses (it isn't identified in this epoch) is dropped
    /// ([`Self::end_dropped`]).
    fn send_owed_now(&mut self, until: Option<Instant>) -> DeviceResult<()> {
        let a = self.addr;
        let owed = self.shared.kit.owed.get(a);
        let hyperx = matches!(self.chip, Chip::Hyperx { .. });
        for (i, &(reg, value)) in owed.iter().enumerate() {
            let first = if hyperx && i + 1 < owed.len() {
                FirstTry::OpensPair
            } else if hyperx && i > 0 && until.is_some() {
                FirstTry::Closing
            } else {
                FirstTry::Usual
            };
            match self.put_end(reg, value, until, first) {
                Ok(()) => self.shared.kit.owed.set(a, &owed[i + 1..]),
                Err(WriteError::Failed(e)) => {
                    self.shared.kit.owed.clear(a);
                    return Err(self.give_up(e));
                }
                Err(e) if e.refused() && self.shared.kit.given_up.has(a) => return Err(self.end_dropped()),
                Err(e) => return Err(e.into_error()),
            }
        }
        Ok(())
    }

    /// A given-up stick whose end can't go out before the next search: the gate
    /// lets it through only after the identity in this epoch, and refuses that
    /// stick's identity reads. Owed no more, with one line in the log, so no later
    /// stop tries it again.
    fn end_dropped(&mut self) -> DeviceError {
        let a = self.addr;
        self.shared.kit.owed.clear(a);
        let why = format!(
            "the end of the bracket at 0x{a:02X} can't go out before the next search (the stick was given up), so the \
             stick's bracket may be open"
        );
        tracing::warn!("{}: {why}", self.info.name);
        DeviceError::Io(why)
    }

    /// Between two writes of a bracket: whether the rest is left out and the end
    /// goes at once. A stick of the kit saw a lighting program meanwhile (12);
    /// in a frame (`stop` none), the service began its stop.
    fn cut_short(&self, stop: Option<StopTimes>) -> Option<Cut> {
        let kit = &self.shared.kit;
        if kit.seen.get().is_some() {
            Some(Cut::Seen)
        } else if stop.is_none() && kit.ending.get().is_some() {
            Some(Cut::Ending)
        } else {
            None
        }
    }

    /// After the end of a bracket that was cut short (`cut`): a lighting program
    /// seen gets the stick with nothing more from Candela (12); a frame the
    /// service's stop ended says so. `sent`: how the bracket went.
    fn after_cut(&mut self, cut: Option<Cut>, sent: DeviceResult<()>) -> DeviceResult<()> {
        match cut {
            Some(Cut::Seen) => self.check_seen().and(sent),
            Some(Cut::Ending) => sent.and(Err(DeviceError::Io(SERVICE_STOPS.into()))),
            None => sent,
        }
    }

    /// One Kingston frame (7.3): `writes` between a begin and an end, in the kit's
    /// pace, one stick at a time. An end the stick is owed goes first, in a turn
    /// of its own: it is a bracket's end, and the begin waits a whole gap after
    /// it. Once the service stops, and while a stick of the kit is being
    /// stopped, no frame begins.
    fn kingston_frame(&mut self, writes: &[(u8, u8)]) -> DeviceResult<()> {
        let a = self.addr;
        let kit = self.shared.kit.clone();
        if kit.ending.get().is_some() {
            return Err(DeviceError::Io(SERVICE_STOPS.into()));
        }
        if !kit.owed.get(a).is_empty() {
            let _turn = kit.alone(a);
            self.not_stopping()?;
            self.send_owed(None)?;
        }
        let _turn = kit.frame(a).map_err(|why| DeviceError::Io(why.into()))?;
        self.kingston_bracket(writes, None)
    }

    /// One bracket, in the turn the caller holds: the begin, `writes` and the
    /// end, after a look at the kit's mark. From the begin on, the end is owed
    /// until it went out. A begin whose every try missed the SMBus lock or was
    /// refused by the gate sent nothing and owes nothing; once a try of it may
    /// have reached the chip, the end is always tried, at once, whatever happened
    /// to the writes between (7.3, 7.5). In a frame a hold that missed the SMBus
    /// lock ends the writes there and isn't counted; the end, if it misses the
    /// lock too, goes first at the next take. At a stop (`stop`) missed locks are
    /// tried again until the stop's times: the begin only while the whole bracket
    /// still fits before [`StopTimes::back`] ([`Kit::need`]), the writes until
    /// `back`, whose passing leaves the rest out (one log line, not an error),
    /// the end until [`StopTimes::last`], its first try even after it
    /// ([`FirstTry::Closing`]). A lighting program seen part way, and in a frame
    /// the service's stop, leave the rest of the writes out: the end goes at
    /// once ([`Self::cut_short`]). A write that failed five times gives the
    /// stick up; the end starts with no failed tries.
    fn kingston_bracket(&mut self, writes: &[(u8, u8)], stop: Option<StopTimes>) -> DeviceResult<()> {
        let a = self.addr;
        let kit = self.shared.kit.clone();
        self.check_seen()?;
        if stop.is_none() && kit.ending.get().is_some() {
            return Err(DeviceError::Io(SERVICE_STOPS.into()));
        }
        let began = kit.clock.now();
        let back = stop.map(|s| s.back);
        let fits = stop.map(|s| s.back.checked_sub(kit.need(writes.len() + 2)).unwrap_or(began));
        kit.owed.set(a, &[(p::KINGSTON_BRACKET, p::KINGSTON_END)]);
        let mut sent = self.put(p::KINGSTON_BRACKET, p::KINGSTON_BEGIN, fits, FirstTry::Usual);
        if let Err(e) = &sent
            && stop.is_some()
            && matches!(e, WriteError::Busy { .. })
        {
            self.not_handed_back(e);
        }
        if let Err(e) = &sent
            && !e.went_out()
        {
            // Nothing went out.
            kit.owed.clear(a);
            if stop.is_some() && matches!(e, WriteError::Busy { .. }) {
                return Ok(());
            }
            return sent.map_err(WriteError::into_error);
        }
        // At a stop a begin the time ran out for after a try that may have reached
        // the chip: not handed back, but the end goes.
        let not_back = stop.is_some() && matches!(sent, Err(WriteError::Busy { .. }));
        let mut count = 1;
        let mut cut = None;
        if sent.is_ok() {
            for &(reg, value) in writes {
                cut = self.cut_short(stop);
                if cut.is_some() {
                    break;
                }
                if back.is_some_and(|d| kit.clock.now() >= d) {
                    sent = Err(WriteError::Busy { sent: false, kept: false });
                } else {
                    sent = self.put(reg, value, back, FirstTry::Usual);
                    count += 1;
                }
                if stop.is_some() && matches!(sent, Err(WriteError::Busy { .. })) {
                    tracing::warn!(
                        "{}: the time for the hand-back ran out; its bracket ends here",
                        self.info.name
                    );
                    sent = Ok(());
                    break;
                }
                if sent.is_err() {
                    break;
                }
            }
        }
        if !kit.given_up.has(a) {
            // The bracket's own end gets five tries, whatever its writes used; an
            // end owed from it and sent later goes on counting.
            kit.fails.clear(a);
        }
        // At a stop it is tried once even when the service's time is over.
        let first = if stop.is_some() { FirstTry::Closing } else { FirstTry::Usual };
        let end = self.put_end(p::KINGSTON_BRACKET, p::KINGSTON_END, stop.map(|s| s.last), first);
        match &end {
            Ok(()) => {
                kit.owed.clear(a);
                kit.paced(began, count + 1);
            }
            // Five tries in all: the end is owed no more.
            Err(WriteError::Failed(_)) => kit.owed.clear(a),
            Err(_) => {}
        }
        let failed = match (&sent, &end) {
            (Err(WriteError::Failed(e)), _) | (_, Err(WriteError::Failed(e))) => Some(e.clone()),
            _ => None,
        };
        if let Some(e) = failed {
            let e = self.give_up(e);
            if matches!(&end, Err(e @ WriteError::Stopped { .. }) if e.went_out()) {
                // That end is one of the five tries it gets in all (7.3).
                kit.fails.add(a);
            }
            return Err(e);
        }
        // At a stop an end that didn't go out says why.
        let sent = if not_back || (stop.is_some() && end.is_err()) { end } else { sent.and(end) };
        self.after_cut(cut, sent.map_err(WriteError::into_error))
    }

    /// Kingston (7.3): what changed since the last frame, in one bracket; the
    /// first frame after a take also enters live colours at full brightness.
    /// Nothing when nothing changed.
    fn write_kingston(&mut self, wanted: &[[u8; 3]]) -> DeviceResult<()> {
        let before = self.shown.take();
        let mut writes = Vec::new();
        if self.kingston.effect != Some(p::KINGSTON_LIVE) {
            writes.push((p::KINGSTON_EFFECT, p::KINGSTON_LIVE));
        }
        if self.kingston.brightness != Some(p::MAX_BRIGHTNESS) {
            writes.push((p::KINGSTON_BRIGHTNESS, p::MAX_BRIGHTNESS));
        }
        for (i, rgb) in wanted.iter().enumerate() {
            for (j, &byte) in rgb.iter().enumerate() {
                if before.as_ref().is_some_and(|b| b[i][j] == byte) {
                    continue;
                }
                writes.push((p::KINGSTON_COLORS + (3 * i + j) as u8, byte));
            }
        }
        if writes.is_empty() {
            self.shown = before;
            return Ok(());
        }
        // After an error the next frame sends every register again.
        self.kingston.effect = None;
        self.kingston.brightness = None;
        self.kingston_frame(&writes)?;
        self.kingston.effect = Some(p::KINGSTON_LIVE);
        self.kingston.brightness = Some(p::MAX_BRIGHTNESS);
        self.shown = Some(wanted.to_vec());
        Ok(())
    }

    /// HyperX (7.4): each LED that changed with its own start of the transaction
    /// and its four writes, then the closing pair once. Nothing when nothing
    /// changed; after an error the next frame sends every LED.
    fn write_hyperx(&mut self, blocks: u8, wanted: &[[u8; 3]]) -> DeviceResult<()> {
        let before = self.shown.take();
        let mut writes = Vec::new();
        for (k, n) in hyperx_sticks(blocks).into_iter().enumerate() {
            for i in 0..p::HYPERX_LEDS {
                let at = k * p::HYPERX_LEDS + i;
                if before.as_ref().is_some_and(|b| b[at] == wanted[at]) {
                    continue;
                }
                writes.extend(hyperx_led_writes(n, i, wanted[at]));
            }
        }
        if !writes.is_empty() {
            writes.extend(HYPERX_CLOSE);
            self.hyperx_writes(&writes, None)?;
        }
        self.shown = Some(wanted.to_vec());
        Ok(())
    }

    /// HyperX writes that end with the closing pair (7.4), each in a hold of its
    /// own, after what the chip is owed and a look at the kit's mark. Once one
    /// may have reached the chip, the closing pair is owed until it went out,
    /// and is always tried: an error ends the other writes there, not the pair.
    /// A pair that doesn't go out goes first at the next take. A first write
    /// that never got the SMBus lock, or that the gate refused, sent nothing and
    /// owes nothing. At a stop (`stop`) missed locks are tried again: the writes
    /// until [`StopTimes::hyperx_back`], whose passing leaves the rest out (one
    /// log line, not an error), the closing pair until [`StopTimes::last`]
    /// ([`Self::send_owed_now`]). A lighting program seen part way, and in a frame
    /// the service's stop, leave the rest out: the pair goes at once
    /// ([`Self::cut_short`]). Once the service stops no frame begins.
    fn hyperx_writes(&mut self, writes: &[(u8, u8)], stop: Option<StopTimes>) -> DeviceResult<()> {
        let a = self.addr;
        let kit = self.shared.kit.clone();
        if stop.is_none() && kit.ending.get().is_some() {
            return Err(DeviceError::Io(SERVICE_STOPS.into()));
        }
        self.send_owed(stop.map(|s| s.last))?;
        self.check_seen()?;
        let Some(body) = writes.strip_suffix(&HYPERX_CLOSE) else {
            return Err(DeviceError::Protocol("HyperX writes end with the closing pair".into()));
        };
        if stop.is_none() {
            kit.framed();
        }
        let back = stop.map(|s| s.hyperx_back());
        let mut sent = Ok(());
        let mut cut = None;
        for (i, &(reg, value)) in body.iter().enumerate() {
            if i > 0 {
                cut = self.cut_short(stop);
                if cut.is_some() {
                    break;
                }
            }
            let put = if i > 0 && back.is_some_and(|d| kit.clock.now() >= d) {
                Err(WriteError::Busy { sent: false, kept: false })
            } else {
                self.put(reg, value, back, FirstTry::Usual)
            };
            match put {
                Ok(()) => kit.owed.set(a, &HYPERX_CLOSE),
                Err(e @ WriteError::Busy { .. }) if i == 0 && stop.is_some() && !e.went_out() => {
                    self.not_handed_back(&e);
                    return Ok(());
                }
                Err(e) if i == 0 && !e.went_out() => return Err(e.into_error()),
                Err(WriteError::Busy { .. }) if stop.is_some() => {
                    tracing::warn!(
                        "{}: the time for the hand-back ran out; its closing pair goes now",
                        self.info.name
                    );
                    break;
                }
                Err(e) => {
                    kit.owed.set(a, &HYPERX_CLOSE);
                    sent = Err(e.into_error());
                    break;
                }
            }
        }
        // The closing pair, once a write may have reached the chip: at once, also
        // when a lighting program was seen part way.
        self.send_owed_now(stop.map(|s| s.last))?;
        self.after_cut(cut, sent)
    }

    /// A DDR5 stick's state (section 10). Reads only.
    fn read_state(&self, leds: usize) -> DeviceResult<OwnState> {
        let a = self.addr;
        Ok(OwnState {
            effect: self.port.read_register(a, p::EFFECT)?,
            speed: self.port.read_register(a, p::SPEED)?,
            direction: self.port.read_register(a, p::DIRECTION)?,
            direct: self.port.read_register(a, p::DIRECT_MODE)?,
            colors: self
                .port
                .read_registers(a, p::EFFECT_COLORS_GEN2, 3 * leds as u16)?,
        })
    }

    /// The frame's colours per colour slot, in the chip's byte order.
    fn slots(&self, colors: &[Rgb]) -> Vec<[u8; 3]> {
        match self.chip {
            Chip::Xtreem => {
                let mut slots = vec![[0; 3]; p::XTREEM_LEDS];
                for (k, c) in colors.iter().enumerate() {
                    slots[p::xtreem_slot(k)] = p::rbg(*c);
                }
                slots
            }
            // Red, green, blue (4.2, 2.5).
            Chip::Kingston { .. } | Chip::Hyperx { .. } => colors.iter().map(|c| [c.r, c.g, c.b]).collect(),
            _ => colors.iter().map(|c| p::rbg(*c)).collect(),
        }
    }

    /// The whole colour block, a pointer write and a 3-byte block write per slot
    /// (6.4). With `fallback`, an adapter without block writes gets one byte per
    /// pointer write instead.
    fn write_blocks(&mut self, base: u16, slots: &[[u8; 3]], fallback: bool) -> DeviceResult<()> {
        let a = self.addr;
        for (k, rbg) in slots.iter().enumerate() {
            let reg = base + 3 * k as u16;
            if self.block_writes {
                match self
                    .port
                    .send(vec![p::pointer(a, reg), p::block_here(a, rbg)])
                {
                    Ok(_) => continue,
                    Err(DeviceError::Unsupported(why)) if fallback => {
                        tracing::info!(
                            "{}: no SMBus block writes ({why}); one byte per pointer write from now on",
                            self.info.name
                        );
                        self.block_writes = false;
                    }
                    Err(e) => return Err(e),
                }
            }
            for hold in p::byte_frame(a, reg, *rbg) {
                self.port.send(hold)?;
            }
        }
        Ok(())
    }

    /// DDR5 (7.2): the effect colours that changed since the last frame, one byte
    /// per pointer write, then the apply. Nothing when nothing changed.
    fn write_changed(&mut self, slots: &[[u8; 3]]) -> DeviceResult<()> {
        let a = self.addr;
        // Taken out: after an error the next frame sends every byte.
        let before = self.shown.take();
        let mut now = before.clone().unwrap_or_else(|| vec![[0; 3]; slots.len()]);
        let mut wrote = false;
        for (k, rbg) in slots.iter().enumerate() {
            for (j, &byte) in rbg.iter().enumerate() {
                if before.as_ref().is_some_and(|b| b[k][j] == byte) {
                    continue;
                }
                let reg = p::EFFECT_COLORS_GEN2 + (3 * k + j) as u16;
                self.port.send(p::write_register(a, reg, byte))?;
                now[k][j] = byte;
                wrote = true;
            }
        }
        if wrote {
            self.port
                .send(p::write_register(a, p::APPLY_REG, p::APPLY))?;
        }
        self.shown = Some(now);
        Ok(())
    }

    /// Sends the frame `colors`, whole or what changed, as the chip takes it.
    fn write_colors(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        if let Chip::CorsairDdr4 { line } = self.chip {
            // Always whole, also a repeated one: the stick drops a frame that
            // reaches it damaged, and nothing reads back whether it did.
            return self.write_corsair(line, colors);
        }
        let slots = self.slots(colors);
        self.write_slots(&slots)
    }

    fn write_slots(&mut self, slots: &[[u8; 3]]) -> DeviceResult<()> {
        let (base, fallback) = match self.chip {
            Chip::EneDdr4 { generation, .. } => (generation.direct_colors(), true),
            Chip::Xtreem => (p::XTREEM_COLORS, false),
            Chip::EneDdr5 { .. } => return self.write_changed(slots),
            Chip::CorsairDdr4 { .. } => return Ok(()),
            Chip::Kingston { .. } => return self.write_kingston(slots),
            Chip::Hyperx { blocks } => return self.write_hyperx(blocks, slots),
        };
        // The keepalive repeats a still frame; the stick has it.
        if self.shown.as_deref() == Some(slots) {
            return Ok(());
        }
        self.shown = None;
        self.write_blocks(base, slots, fallback)?;
        self.shown = Some(slots.to_vec());
        Ok(())
    }

    /// Hand-back (6.4): the stick shows its own effect again.
    fn hand_back(&mut self) -> DeviceResult<()> {
        let a = self.addr;
        match self.chip {
            Chip::EneDdr4 { .. } => {
                self.port.send(p::write_register(a, p::DIRECT_MODE, 0))?;
                self.port
                    .send(p::write_register(a, p::APPLY_REG, p::APPLY))?;
                let back = self.port.read_register(a, p::DIRECT_MODE)?;
                if back != 0 {
                    return Err(DeviceError::Protocol(format!(
                        "hand-back didn't take at 0x{a:02X}: 0x8020 reads {back}"
                    )));
                }
            }
            Chip::EneDdr5 { .. } => {
                // Nothing to restore without the state read at start.
                let Some(own) = self.shared.own.get(a) else {
                    return Ok(());
                };
                for (reg, value) in [
                    (p::EFFECT, own.effect),
                    (p::SPEED, own.speed),
                    (p::DIRECTION, own.direction),
                ] {
                    self.port.send(p::write_register(a, reg, value))?;
                }
                for (i, &value) in own.colors.iter().enumerate() {
                    self.port.send(p::write_register(
                        a,
                        p::EFFECT_COLORS_GEN2 + i as u16,
                        value,
                    ))?;
                }
                self.port
                    .send(p::write_register(a, p::APPLY_REG, p::APPLY))?;
            }
            Chip::Xtreem => {
                self.port.send(p::write_register(a, p::XTREEM_DIRECT, 0))?;
                self.port
                    .send(p::write_register(a, p::XTREEM_APPLY, p::APPLY))?;
            }
            // No way back is known but a power cut (2.9.4): the last frame stays.
            Chip::CorsairDdr4 { .. } => {}
            // Handed back by `stop_kit_stick`, in the kit's stop round.
            Chip::Kingston { .. } | Chip::Hyperx { .. } => {}
        }
        Ok(())
    }

    /// The HyperX chip's hand-back, its power-on rainbow (`writes`, see
    /// [`hyperx_rainbow`]); nothing reads back what it showed before. What the
    /// chip is owed goes first; the rainbow doesn't once the kit's hand-back time
    /// is used up.
    fn hyperx_back(&mut self, writes: &[(u8, u8)], stop: StopTimes) -> DeviceResult<()> {
        self.send_owed(Some(stop.last))?;
        if self.shared.kit.clock.now() >= stop.hyperx_back() {
            tracing::warn!(
                "{}: not handed back: the {} s Candela has to stop were used up, so the sticks keep Candela's \
                 colours",
                self.info.name,
                BACK_BUDGET.as_secs()
            );
            return Ok(());
        }
        self.hyperx_writes(writes, Some(stop))
    }

    /// What Kingston's hand-back writes (2.4.6), in one bracket: the effect and
    /// the brightness read at start, and the colours read at start when the
    /// effect was another program's per-LED colours; only what differs from what
    /// Candela last wrote. An effect that can lock the stick (0x03, 0x04, 0x13) or
    /// one 4.2.1 doesn't name isn't written back; the stick keeps live colours.
    fn kingston_back_writes(&self) -> Vec<(u8, u8)> {
        let mut writes = Vec::new();
        let Some(own) = self.shared.kit.own.get(self.addr) else {
            return writes;
        };
        if !p::kingston_returnable(own.effect) {
            tracing::info!(
                "{}: its own effect 0x{:02X} isn't written back: it can leave the stick refusing other modes until a \
                 power-off, or it isn't a known effect",
                self.info.name,
                own.effect
            );
        } else if self.kingston.effect != Some(own.effect) {
            writes.push((p::KINGSTON_EFFECT, own.effect));
        }
        if let Some(colors) = &own.colors {
            for (i, rgb) in colors.iter().enumerate() {
                for (j, &byte) in rgb.iter().enumerate() {
                    if self.shown.as_ref().is_some_and(|s| s.get(i).is_some_and(|c| c[j] == byte)) {
                        continue;
                    }
                    writes.push((p::KINGSTON_COLORS + (3 * i + j) as u8, byte));
                }
            }
        }
        if own.brightness <= p::MAX_BRIGHTNESS && self.kingston.brightness != Some(own.brightness) {
            writes.push((p::KINGSTON_BRIGHTNESS, own.brightness));
        }
        writes
    }

    /// Kingston's hand-back (2.4.6): `writes` ([`Self::kingston_back_writes`]) in
    /// one bracket. An end the stick is owed goes first, in a turn of its own;
    /// `end_first` counts it among the kit's owed ends until then, which go before
    /// any hand-back bracket of the kit ([`Kit::end_first`]). The kit's hand-back
    /// has [`BACK_BUDGET`] from the service's moment or the pause round's first
    /// stop call on: a stick waits only for the rest of its own gap and for those
    /// ends, and one whose bracket wouldn't end in time keeps Candela's colours,
    /// with one log line, and gets no begin.
    fn kingston_back(
        &mut self,
        writes: &[(u8, u8)],
        stop: StopTimes,
        end_first: Option<EndFirst<'_>>,
    ) -> DeviceResult<()> {
        let a = self.addr;
        let kit = self.shared.kit.clone();
        if !kit.owed.get(a).is_empty() {
            let _turn = kit.alone(a);
            self.send_owed(Some(stop.last))?;
        }
        drop(end_first);
        // The begin, the writes and the end.
        let all = writes.len() + 2;
        let Some(_turn) = kit.back_turn(a, all, stop.back) else {
            tracing::warn!(
                "{}: not handed back: its {all} writes wouldn't end within the {} s Candela has to stop, so it \
                 keeps Candela's colours",
                self.info.name,
                BACK_BUDGET.as_secs()
            );
            return Ok(());
        };
        self.kingston_bracket(writes, Some(stop))
    }
}

/// Why a stick is left alone while another lighting program runs.
fn left_because(clash: &str) -> String {
    format!("{clash} is running and drives memory lighting too; Candela sends this stick nothing until it is closed")
}

impl Device for MemoryStick {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn lost_because(&self) -> Option<String> {
        self.port.lost_because()
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        // Kingston: what the chip keeps over a power cut isn't known (2.4.4), so
        // only still colours, as for Candela's other devices that may store them.
        let caps = match self.chip {
            Chip::Kingston { .. } => Capabilities::still(kingston::KIT_GAP),
            _ => Capabilities::live(self.fps),
        };
        // Kingston and HyperX sticks get nothing more once another program runs,
        // not even the hand-back: that program may be writing to them (43.5).
        let clash = match self.chip {
            Chip::Kingston { .. } | Chip::Hyperx { .. } => {
                "Shares the memory SMBus with sensor tools through the global SMBus mutex. Candela doesn't \
                 start it while OpenRGB, SignalRGB, iCUE, Open Link Hub or a memory or board maker's lighting \
                 app runs, and sends it nothing more when one starts."
            }
            _ => {
                "Shares the memory SMBus with sensor tools through the global SMBus mutex. Candela doesn't \
                 start it while OpenRGB, SignalRGB, iCUE, Open Link Hub or a memory or board maker's lighting \
                 app runs, and hands it back when one starts."
            }
        };
        let caps = caps
            // For the look for other programs while the lighting stands still: the
            // service calls at half this time. Nothing is sent.
            .with_keepalive(LOOK_EVERY * 2)
            .with_note("Experimental: not yet tested on real hardware.")
            .with_note("Which end of the stick LED 1 sits at isn't known yet.")
            .with_note(clash);
        match self.chip {
            Chip::EneDdr5 { .. } => caps.with_note(
                "Colours go out through the stick's static effect, the form the tools that drive these sticks \
                 use; when Candela stops, the stick gets back the effect it showed before. Nothing is saved: \
                 after a power-off it shows its stored effect.",
            ),
            Chip::CorsairDdr4 { .. } => caps.with_note(
                "The stick can't go back to its own effect without a write to its flash, so it keeps the last \
                 colours when Candela stops; after a power-off it shows its stored effect.",
            ),
            Chip::Kingston { .. } => caps.with_note(
                "Still colours only, at most one change a second for the whole kit: whether the stick keeps what \
                 it is sent over a power-off isn't known. When Candela stops, the stick gets back the effect and \
                 brightness it showed before where it can. Kingston FURY CTRL must not run at the same time.",
            ),
            Chip::Hyperx { .. } => caps.with_note(
                "One chip drives every stick of the kit. When Candela stops, the sticks go back to their rainbow, \
                 the effect they start with, where they can. Nothing is saved.",
            ),
            _ => caps.with_note(
                "When Candela stops, the stick goes back to its own effect. Nothing is saved: after a power-off \
                 it shows its stored effect.",
            ),
        }
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.take()
    }

    /// The SMBus is slow and shared with the sensors: a still frame goes out again
    /// a second after the last change, then every 30 s.
    fn resend(&self) -> Resend {
        if matches!(self.chip, Chip::Kingston { .. }) {
            // Each frame is a bracket whose end may store: never one more than
            // the lighting needs (2.4.4).
            return Resend::NEVER;
        }
        Resend::SLOW
    }

    fn forget_shown(&mut self) {
        self.shown = None;
        self.kingston.effect = None;
        self.kingston.brightness = None;
    }

    fn keepalive(&mut self) -> DeviceResult<()> {
        self.step_aside()
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        if colors.len() != self.leds {
            return Err(DeviceError::Protocol(format!(
                "frame has {} colours for {} LEDs",
                colors.len(),
                self.leds
            )));
        }
        if let Some(why) = self.shared.kit.given_up.why(self.addr) {
            return Err(DeviceError::Io(why));
        }
        self.not_stopping()?;
        self.step_aside()?;
        if !self.taken {
            return Err(DeviceError::Protocol("the stick wasn't started".into()));
        }
        if !self.port.session().verified(self.addr) {
            // The bus's state became unknown (an abandoned mutex): identity and
            // mode again before any colour (7.5).
            self.take()?;
        }
        match self.write_colors(colors) {
            // It became unknown during this frame: the hold that met the abandoned
            // mutex wrote nothing, and the gate refuses the rest. The identity test
            // and the mode again, then the whole frame.
            Err(DeviceError::Protocol(_)) if !self.port.session().verified(self.addr) => {
                self.take()?;
                self.write_colors(colors)
            }
            other => other,
        }
    }

    /// While the PC sleeps the sticks keep power and the last colours (7.5); they
    /// get their own effect back when Candela stops at the end of the session.
    fn sleep_lighting(&self) -> SleepLighting {
        if matches!(self.chip, Chip::CorsairDdr4 { .. }) {
            return SleepLighting::none(
                "Corsair DDR4 sticks keep the last colours while the PC sleeps; after a power-off they show \
                 their stored effect.",
            );
        }
        if matches!(self.chip, Chip::Hyperx { .. }) {
            return SleepLighting::none(
                "HyperX sticks may go back to their rainbow while the PC sleeps; Candela sets their colours again \
                 when it wakes, and gives them their rainbow back when it stops.",
            );
        }
        SleepLighting::none(
            "Memory sticks keep the last colours while the PC sleeps, and get their own effect back when \
             Candela stops before a restart or shutdown.",
        )
    }

    fn stop(&mut self) -> DeviceResult<()> {
        if matches!(self.chip, Chip::Kingston { .. } | Chip::Hyperx { .. }) {
            return self.stop_kit_stick();
        }
        if !std::mem::take(&mut self.taken) {
            return Ok(());
        }
        // A Kingston hand-back sends only what differs from the last frame.
        let stopped = self.stop_taken();
        self.shown = None;
        stopped
    }
}

impl MemoryStick {
    /// [`Device::stop`] of a Kingston stick or the HyperX chip. Nothing to hand
    /// back and nothing owed: back at once. A program that drives memory
    /// lighting, seen now (one more look, as the last may be up to
    /// [`LOOK_EVERY`] old) or before, gets the sticks with nothing from Candela
    /// (question 43.5). Otherwise, once what to send is known, in the stop's time
    /// ([`Kit::stopping`]), which the identity reads count in (a Kingston stick's
    /// in a turn of the kit's, [`Kit::reads_turn`]): the hand-back of a
    /// stick Candela took, or the end it is owed, also when it isn't taken, after
    /// a wake-up and when it was given up; after this epoch's identity there,
    /// through the gate. An end that still didn't go out is said, in the log and
    /// the error.
    fn stop_kit_stick(&mut self) -> DeviceResult<()> {
        let a = self.addr;
        let taken = std::mem::take(&mut self.taken);
        if self.left.is_some() {
            return Ok(());
        }
        let kit = self.shared.kit.clone();
        let owes = |kit: &Kit| !kit.owed.get(a).is_empty();
        let given_up = kit.given_up.has(a);
        let mut hand_back = taken && !given_up;
        if !hand_back && !owes(&kit) {
            self.shown = None;
            return Ok(());
        }
        let clash = self.look();
        if !clash.is_empty() {
            self.leave_to(&clash.join(", "));
            return Ok(());
        }
        let verified = self.port.session().verified(a);
        if given_up && !verified {
            self.shown = None;
            return Err(self.end_dropped());
        }
        if !verified && hand_back && self.shared.wakes.load(Ordering::Acquire) != self.taken_after {
            // The PC woke up since Candela took the stick: the service starts it
            // again right after this, which tests its identity (7.5, question
            // 43.4). Nothing is handed back in between; an end it is owed goes
            // now, after the identity.
            tracing::info!("{}: not handed back after the wake-up; it is taken again", self.info.name);
            hand_back = false;
            if !owes(&kit) {
                self.shown = None;
                return Ok(());
            }
        }
        // What the hand-back writes is known before the stop's time starts: with
        // nothing to send, no stop round begins (4).
        let writes = match self.chip {
            _ if !hand_back => Vec::new(),
            Chip::Hyperx { .. } => hyperx_rainbow(),
            _ => self.kingston_back_writes(),
        };
        if writes.is_empty() && !owes(&kit) {
            self.shown = None;
            return Ok(());
        }
        let stopping = kit.stopping();
        let stop = stopping.times;
        // A Kingston stick's owed end goes before any hand-back bracket of the kit.
        let end_first = (matches!(self.chip, Chip::Kingston { .. }) && owes(&kit)).then(|| kit.end_first());
        // A Kingston stick reads its identity in a turn of the kit's own, as no
        // other stick of the kit may use the bus meanwhile.
        let reads = match self.chip {
            Chip::Kingston { .. } if !verified => match kit.reads_turn(end_first.is_some(), stop.back) {
                Some(turn) => Some(turn),
                None => {
                    // The time went to the ends the kit owes; this stick owes none.
                    self.not_handed_back(&WriteError::Busy { sent: false, kept: false });
                    self.shown = None;
                    return Ok(());
                }
            },
            _ => None,
        };
        let identified = if verified { Ok(()) } else { self.identify(true) };
        drop(reads);
        let done = identified.and_then(|()| {
            if writes.is_empty() {
                let _turn = kit.alone(a);
                self.send_owed(Some(stop.last))
            } else if matches!(self.chip, Chip::Hyperx { .. }) {
                self.hyperx_back(&writes, stop)
            } else {
                self.kingston_back(&writes, stop, end_first)
            }
        });
        drop(stopping);
        self.shown = None;
        if self.left.is_some() {
            // A lighting program seen part way has the sticks now, as at the look.
            return Ok(());
        }
        if owes(&kit) {
            let e = done.as_ref().err().map(|e| format!(" ({e})")).unwrap_or_default();
            let why = if matches!(self.chip, Chip::Hyperx { .. }) {
                format!("the HyperX chip's closing pair didn't go out{e}, so its last frame may be open")
            } else {
                format!("the end of the bracket at 0x{a:02X} didn't go out{e}, so the stick's bracket may be open")
            };
            tracing::warn!("{}: {why}", self.info.name);
            return Err(DeviceError::Io(why));
        }
        done
    }

    /// [`Device::stop`] of a stick Candela took.
    fn stop_taken(&mut self) -> DeviceResult<()> {
        if matches!(self.chip, Chip::CorsairDdr4 { .. }) {
            return Ok(()); // Nothing to hand back, so nothing to identify first.
        }
        if !self.port.session().verified(self.addr) {
            if self.shared.wakes.load(Ordering::Acquire) != self.taken_after {
                // The PC woke up since Candela took the stick: the service starts it
                // again right after this, which tests its identity and enters the
                // mode again (7.5). Nothing is handed back in between.
                tracing::info!(
                    "{}: not handed back after the wake-up; it is taken again",
                    self.info.name
                );
                return Ok(());
            }
            // The bus's state became unknown (an abandoned SMBus mutex): the
            // identity test again before the hand-back's writes (7.5).
            self.identify(true)?;
        }
        self.hand_back()
    }
}
