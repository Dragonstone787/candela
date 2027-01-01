//! What the lighting drivers for one maker's graphics cards share: the card's
//! entry in a list, the way to its controller's one address through an allow-list
//! ([`Link`]), and the [`Device`] around a protocol's commands ([`CardLight`]).
//! Used by [`crate::gigabyte_gpu`] and the drivers in [`crate::gpu_cards`] next to
//! it; the ENE cards ([`crate::ene`]) work differently.
//!
//! The rules of `docs/protocols/gpu-lighting.md` they have in common: nothing goes
//! out but the protocol's own commands, to the address that identified itself; a
//! colour goes out only when it changes; nothing is sent while another program
//! writes to the card; after a failed write the whole state goes out again.
//!
//! A card for still lighting ([`STILL`]) may play one of its own effects instead
//! ([`Lighting::play`]). It is started once and runs on in the card. One that keeps
//! every change for good ([`Lighting::keeps_every_change`]) is asked what it has before
//! each change, and told only what differs.

use crate::bus::{Checked, CheckedReplies, Op, Reply, SharedBus};
use crate::conflicts;
use crate::pci::PciIds;
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceOption, DeviceResult,
    OPTION_GROUP_LIGHTING, OutputMode, OwnEffect, OwnKind, OwnPlay, Resend, Rgb, StillWear,
    ZoneInfo,
};
use serde_json::Value;
use std::cell::Cell;
use std::time::{Duration, Instant};

/// At most this many changes a second on a graphics card's bus (section 8).
pub const MAX_FPS: f32 = 10.0;
/// A card known not to save the colours it is told: it gets live lighting.
pub(crate) const LIVE: OutputMode = OutputMode::Live { max_fps: MAX_FPS };
/// A card whose maker's program streams colours to it, but nobody has shown that
/// they aren't saved: it only gets lighting that stands still.
pub(crate) const STILL: OutputMode = OutputMode::Still {
    min_interval_ms: 1000,
};

/// A card that flashes at each change ([`Lighting::flashes`]) with moving effects
/// turned on: one change a second at most.
pub(crate) const SLOW_LIVE: OutputMode = OutputMode::Live { max_fps: 1.0 };
/// The option that lets such a card have moving effects anyway.
const OPT_MOVING: &str = "moving_effects";
const MOVING_HELP: &str = "The card's lights flash white for an instant at each change, so \
    it gets still colours. Turn this on for moving effects anyway, at one change a second.";
const FLASHES: &str = "Still colours only: the card flashes white at each change.";

/// How long a look at the running programs counts.
pub(crate) const LOOK_EVERY: Duration = Duration::from_secs(3);

/// The [`Card::device`] of a card known by its maker's subsystem id alone.
pub(crate) const ANY_GPU: u16 = 0;

/// A card of a driver's list: its four PCI ids, which must all match, and the only
/// address its controller has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Card {
    pub name: &'static str,
    /// PCI vendor and device id of the GPU ([`ANY_GPU`] where no source gives it).
    pub vendor: u16,
    pub device: u16,
    /// The card maker's PCI subsystem ids.
    pub subsystem_vendor: u16,
    pub subsystem: u16,
    pub address: u8,
}

impl Card {
    pub(crate) fn is(&self, ids: &PciIds) -> bool {
        (self.device == ANY_GPU || self.device == ids.device)
            && (self.vendor, self.subsystem_vendor, self.subsystem)
                == (ids.vendor, ids.subsystem_vendor, ids.subsystem_device)
    }
}

/// Whether the transfers, taken together, are one of a protocol's commands at the
/// address: the protocol's allow-list.
pub(crate) type Allowed = fn(u8, &[Op]) -> bool;

/// The controller of one card: the bus, narrowed to its address, behind the
/// protocol's allow-list.
pub(crate) struct Link {
    pub bus: SharedBus,
    pub addr: u8,
    allowed: Allowed,
    /// The least time between two sequences.
    pub gap: Duration,
    last: Cell<Option<Instant>>,
}

impl Link {
    pub fn new(bus: &SharedBus, addr: u8, allowed: Allowed, gap: Duration) -> Self {
        Self {
            bus: bus.restricted(&[addr]),
            addr,
            allowed,
            gap,
            last: Cell::new(None),
        }
    }

    /// The only way to the bus: refuses whatever isn't on the allow-list, and sends
    /// the rest as one sequence, not sooner than [`Link::gap`] after the last.
    pub fn run(&self, ops: Vec<Op>) -> DeviceResult<Vec<Reply>> {
        if ops.is_empty() || !(self.allowed)(self.addr, &ops) {
            return Err(DeviceError::Protocol(
                "not sent: not a command Candela uses on this card".into(),
            ));
        }
        if let Some(last) = self.last.get() {
            std::thread::sleep(self.gap.saturating_sub(last.elapsed()));
        }
        let result = self.bus.execute_all(ops);
        self.last.set(Some(Instant::now()));
        result
    }

    /// [`Link::run`] for a sequence that checks what it reads
    /// ([`SharedBus::execute_checked`]): the allow-list sees its steps as one
    /// sequence and its tail, when it has one, as another, and nothing goes out
    /// unless it allows both.
    pub fn run_checked(&self, seq: Checked) -> DeviceResult<CheckedReplies> {
        let steps: Vec<Op> = seq.steps.iter().map(|step| step.op.clone()).collect();
        let tail_allowed = seq.tail.is_empty() || (self.allowed)(self.addr, &seq.tail);
        if steps.is_empty() || !(self.allowed)(self.addr, &steps) || !tail_allowed {
            return Err(DeviceError::Protocol(
                "not sent: not a command Candela uses on this card".into(),
            ));
        }
        if let Some(last) = self.last.get() {
            std::thread::sleep(self.gap.saturating_sub(last.elapsed()));
        }
        let result = self.bus.execute_checked(seq);
        self.last.set(Some(Instant::now()));
        result
    }

    /// [`Link::run`], with the bytes the sequence read.
    pub fn read(&self, ops: Vec<Op>) -> DeviceResult<Vec<u8>> {
        let mut bytes = Vec::new();
        for reply in self.run(ops)? {
            match reply {
                Reply::Byte(b) => bytes.push(b),
                Reply::Block(b) => bytes.extend(b),
                Reply::Done | Reply::Word(_) => {}
            }
        }
        Ok(bytes)
    }
}

/// What a protocol sends once the card is identified. Each inner list is one
/// sequence on the bus.
pub(crate) trait Lighting: Send {
    /// At start, and after a failed write, before the colours.
    fn begin(&self) -> Vec<Vec<Op>> {
        Vec::new()
    }

    /// The commands that change what the card shows from `shown` (`None`: not
    /// known) to `colours`.
    fn show(&self, colours: &[Rgb], shown: Option<&[Rgb]>) -> Vec<Vec<Op>>;

    /// At stop: what puts back what the card showed when it was opened. Empty
    /// where that can't be read; the card then keeps the last colours.
    fn end(&self) -> Vec<Vec<Op>> {
        Vec::new()
    }

    /// The card's own effects ([`own`]) that some lighting of Candela's stands for, at
    /// most one of a kind. Only a card for still lighting plays them.
    fn own_effects(&self) -> Vec<OwnEffect> {
        Vec::new()
    }

    /// All the commands that play the effect of this kind, and the same ones for
    /// whatever comes to the same on the card. For the other way round
    /// ([`OwnPlay::reverse`]) every driver takes the second of the description's two
    /// directions: which one that is on a card, nobody has seen.
    fn play(&self, _kind: OwnKind, _play: &OwnPlay) -> Vec<Vec<Op>> {
        Vec::new()
    }

    /// What has to go out before other lighting while the effect of the commands
    /// `playing` runs (`None`: it isn't known what the card shows).
    fn leave(&self, _playing: Option<&[Vec<Op>]>) -> Vec<Vec<Op>> {
        Vec::new()
    }

    /// Whether the card's lights flash at each change: it then gets lighting that
    /// stands still unless the user asks for moving effects ([`SLOW_LIVE`]).
    fn flashes(&self) -> bool {
        false
    }

    /// Whether the card keeps every change, also without power, and so may wear out.
    /// Then the commands of [`Lighting::show`] and [`Lighting::play`] each stand for a
    /// part of what it keeps, and only those go out that it doesn't have yet.
    fn keeps_every_change(&self) -> bool {
        false
    }

    /// How many stored transfers one change of lighting is at most, on a card that
    /// keeps every change: what the service counts it as ([`StillWear::costing`]).
    fn stored_per_change(&self) -> u32 {
        1
    }

    /// The commands that would give a card that keeps every change what it has now, as
    /// far as that can be read. An error when the card is to be left alone.
    fn look(&self, _link: &Link) -> DeviceResult<Vec<Vec<Op>>> {
        Ok(Vec::new())
    }

    /// Sends one sequence.
    fn send(&self, link: &Link, ops: &[Op]) -> DeviceResult<()> {
        link.run(ops.to_vec()).map(|_| ())
    }

    /// Notes for the user about the card as it is now, after the device's own (a
    /// part that gets nothing any more).
    fn notes(&self) -> Vec<String> {
        Vec::new()
    }
}

/// One of a card's own effects, named after what it looks like. `colours`: how many it
/// takes at most.
pub(crate) fn own(kind: OwnKind, colours: usize) -> OwnEffect {
    let label = match kind {
        OwnKind::Breathing => "Breathing",
        OwnKind::Flashing => "Flashing",
        OwnKind::Cycle => "Colour cycle",
        OwnKind::RainbowWave => "Rainbow wave",
        OwnKind::Wave => "Colour wave",
        OwnKind::Chase => "Meteor",
        OwnKind::Twinkle => "Twinkle",
        OwnKind::Fire => "Fire",
    };
    OwnEffect::new(label, kind, colours)
}

/// How long a round of `round` seconds is next to the usual one of Candela's effects.
pub(crate) fn pace(kind: OwnKind, round: f32) -> f32 {
    round
        / match kind {
            OwnKind::Cycle => 10.0,
            OwnKind::Twinkle => 2.4,
            _ => 4.0,
        }
}

/// The speed byte for a round of `round` seconds, for an effect whose seconds nobody
/// knows, from the maker's slowest, default and fastest. A guess: the default stands
/// for Candela's usual round, the slowest for four times that and more, the fastest
/// for a quarter and less, and in between each doubling counts the same.
pub(crate) fn speed(kind: OwnKind, round: f32, [slowest, usual, fastest]: [u8; 3]) -> u8 {
    let slower = pace(kind, round).log(4.0).clamp(-1.0, 1.0);
    let end = if slower > 0.0 { slowest } else { fastest };
    let (usual, end) = (f32::from(usual), f32::from(end));
    (usual + (end - usual) * slower.abs()).round() as u8
}

/// The brightness byte of an effect, `full` at most and never 0.
pub(crate) fn level(brightness: f32, full: u8) -> u8 {
    (brightness * f32::from(full))
        .round()
        .clamp(1.0, f32::from(full)) as u8
}

/// Reads one-byte registers.
pub(crate) fn register_reads(addr: u8, registers: &[u8]) -> Vec<Op> {
    registers
        .iter()
        .map(|&cmd| Op::ReadByteData { addr, cmd })
        .collect()
}

/// Writes one-byte registers.
pub(crate) fn register_writes(addr: u8, values: &[(u8, u8)]) -> Vec<Op> {
    values
        .iter()
        .map(|&(cmd, value)| Op::WriteByteData { addr, cmd, value })
        .collect()
}

/// A controller of one-byte registers that shows one colour: the static mode once,
/// then only the colour.
pub(crate) struct ColourRegisters {
    pub addr: u8,
    /// Red, green and blue.
    pub colour: [u8; 3],
    /// Registers and values that make the card static.
    pub mode: Vec<(u8, u8)>,
    /// Those that put back what it showed before; empty when that isn't known.
    pub before: Vec<(u8, u8)>,
}

impl Lighting for ColourRegisters {
    fn begin(&self) -> Vec<Vec<Op>> {
        vec![register_writes(self.addr, &self.mode)]
    }

    fn show(&self, colours: &[Rgb], _shown: Option<&[Rgb]>) -> Vec<Vec<Op>> {
        let [r, g, b] = self.colour;
        colours
            .iter()
            .map(|c| register_writes(self.addr, &[(r, c.r), (g, c.g), (b, c.b)]))
            .collect()
    }

    fn end(&self) -> Vec<Vec<Op>> {
        if self.before.is_empty() {
            return Vec::new();
        }
        vec![register_writes(self.addr, &self.before)]
    }
}

/// The note for a card whose controller gave no proof of what it is.
pub(crate) fn unidentified(name: &str, why: Option<&DeviceError>) -> String {
    let why = why.map_or_else(String::new, |e| format!(" ({e})"));
    format!("{name}: its lighting controller didn't identify itself{why}; left alone")
}

/// The note for a Radeon card whose controller Windows can't reach.
pub(crate) fn too_long_on_windows(name: &str) -> String {
    format!(
        "{name}: its lighting controller's messages are longer than AMD's Windows driver takes; \
         Candela lights this card on Linux only"
    )
}

/// What [`CardLight::new`] needs to know of an identified card.
pub(crate) struct Identified<'a> {
    pub driver: &'static str,
    pub maker: &'static str,
    pub name: &'static str,
    /// The stable part of the device id (`pci-01:00.0`).
    pub key: &'a str,
    /// Where the card's I²C port is.
    pub location: &'a str,
    pub firmware: Option<String>,
    pub zones: Vec<ZoneInfo>,
    /// [`LIVE`] (or live at another rate), or [`STILL`].
    pub output: OutputMode,
    /// The programs among the running ones that write to such a card too.
    pub clash: fn(&[String]) -> Vec<&'static str>,
}

/// A graphics card's lighting.
pub struct CardLight {
    info: DeviceInfo,
    zones: Vec<ZoneInfo>,
    output: OutputMode,
    /// A card that flashes at each change: the user asked for moving effects anyway.
    moving: bool,
    pub(crate) link: Link,
    lighting: Box<dyn Lighting>,
    started: bool,
    /// [`Lighting::begin`] went out, and no write failed since.
    ready: bool,
    /// The colours the card shows; `None` when not known.
    shown: Option<Vec<Rgb>>,
    /// The commands of the effect that the card plays, or, on one that keeps every
    /// change, of whatever it was asked for last. `None` when not known.
    told: Option<Vec<Vec<Op>>>,
    /// See [`CardLight::found_showing`]; the first start takes it.
    found: Option<Vec<Rgb>>,
    /// The names of the running processes.
    pub(crate) running: Box<dyn Fn() -> Vec<String> + Send>,
    clash: fn(&[String]) -> Vec<&'static str>,
    /// The last look for programs that write to the card too, and what it found.
    pub(crate) looked: Option<(Instant, Vec<&'static str>)>,
}

impl CardLight {
    pub(crate) fn new(card: Identified, link: Link, lighting: Box<dyn Lighting>) -> Self {
        // Tests name the running programs themselves.
        let running: Box<dyn Fn() -> Vec<String> + Send> = if cfg!(test) {
            Box::new(Vec::new)
        } else {
            Box::new(conflicts::running_processes)
        };
        Self {
            info: DeviceInfo {
                id: format!("{}:{}", card.driver, card.key),
                name: card.name.to_string(),
                vendor: card.maker.into(),
                kind: DeviceKind::Gpu,
                driver: card.driver.into(),
                location: format!("{}, address 0x{:02X}", card.location, link.addr),
                serial: None,
                firmware: card.firmware,
                product: None,
            },
            zones: card.zones,
            output: card.output,
            moving: false,
            link,
            lighting,
            started: false,
            ready: false,
            shown: None,
            told: None,
            found: None,
            running,
            clash: card.clash,
            looked: None,
        }
    }

    /// `colours` are what the card shows already as it is opened, in the mode Candela
    /// uses: a card for still lighting isn't told them again.
    pub(crate) fn found_showing(mut self, colours: Vec<Rgb>) -> Self {
        self.found = Some(colours);
        self
    }

    /// What the card shows, and in which mode, isn't known any more.
    fn forget(&mut self) {
        self.ready = false;
        self.shown = None;
        self.told = None;
    }

    /// Fails while another program writes to the card too. A look counts for
    /// [`LOOK_EVERY`], unless a new one is asked for.
    fn alone(&mut self, look_now: bool) -> DeviceResult<()> {
        let clash = match self.looked.take() {
            Some((at, clash)) if !look_now && at.elapsed() < LOOK_EVERY => (at, clash),
            _ => (Instant::now(), (self.clash)(&(self.running)())),
        };
        let names = clash.1.join(", ");
        self.looked = Some(clash);
        if names.is_empty() {
            return Ok(());
        }
        // It may have changed the mode and the colour.
        self.forget();
        Err(DeviceError::Io(format!(
            "{names} is running and lights this card too; Candela sends nothing until it is closed"
        )))
    }

    /// Whether the card only gets lighting that stands still, or its own effects.
    fn still(&self) -> bool {
        self.output().still().is_some()
    }

    /// How the card is driven: a card that flashes at each change stands still unless
    /// the user asks for moving effects.
    fn output(&self) -> OutputMode {
        match (self.lighting.flashes(), self.moving) {
            (false, _) => self.output,
            (true, false) => STILL,
            (true, true) => SLOW_LIVE,
        }
    }

    fn send(&mut self, sequences: Vec<Vec<Op>>) -> DeviceResult<()> {
        let sent = sequences
            .iter()
            .try_for_each(|ops| self.lighting.send(&self.link, ops));
        if sent.is_err() {
            self.forget();
        }
        sent
    }

    /// `next`, after what has to come before it when the card plays an effect, or may.
    fn on_from_here(&self, next: Vec<Vec<Op>>) -> Vec<Vec<Op>> {
        if self.ready {
            return next;
        }
        let mut all = self.lighting.leave(self.told.as_deref());
        // It may begin with the same itself.
        if all.last() == next.first() {
            all.pop();
        }
        all.extend(next);
        all
    }

    /// Gives a card that keeps every change `wanted`, but for what it has already:
    /// reading that costs nothing but time.
    fn change_to(&mut self, wanted: Vec<Vec<Op>>) -> DeviceResult<()> {
        if self.told.as_ref() == Some(&wanted) {
            return Ok(());
        }
        self.alone(false)?;
        self.told = None;
        let has = self.lighting.look(&self.link)?;
        let missing = wanted
            .iter()
            .filter(|ops| !has.contains(ops))
            .cloned()
            .collect();
        self.send(missing)?;
        self.told = Some(wanted);
        Ok(())
    }

    /// What puts the card's earlier lighting back; nothing for a card that may save
    /// each write.
    fn back(&self) -> Vec<Vec<Op>> {
        if self.still() {
            return Vec::new();
        }
        self.lighting.end()
    }
}

impl Device for CardLight {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    /// A card that keeps every change gets the slower pace, by what a change costs.
    fn still_wear(&self) -> StillWear {
        if self.lighting.keeps_every_change() {
            StillWear::STORES.costing(self.lighting.stored_per_change())
        } else {
            StillWear::MAY_STORE
        }
    }

    fn capabilities(&self) -> Capabilities {
        let after = if self.back().is_empty() {
            "Keeps the last colour when Candela stops."
        } else {
            "Shows its earlier lighting again when Candela stops."
        };
        let shows = if self.own_effects().is_empty() {
            "Still colours only"
        } else {
            "Still colours or an effect of its own"
        };
        let note = if self.lighting.flashes() {
            if self.moving {
                format!("{after} Nothing is saved on the card. It flashes white at each change.")
            } else {
                format!("{after} {FLASHES}")
            }
        } else if self.lighting.keeps_every_change() {
            format!("{shows}: the card keeps every change.")
        } else if self.still() {
            format!("{after} {shows}: whether the card saves them isn't known.")
        } else {
            format!("{after} Nothing is saved on the card.")
        };
        let caps = Capabilities {
            output: self.output(),
            keepalive_ms: None,
            notes: Vec::new(),
        }
        .with_note("Experimental.")
        .with_note(note);
        self.lighting.notes().into_iter().fold(caps, |caps, note| caps.with_note(note))
    }

    fn own_effects(&self) -> Vec<OwnEffect> {
        if !self.still() {
            return Vec::new();
        }
        self.lighting.own_effects()
    }

    fn options(&self) -> Vec<DeviceOption> {
        if !self.lighting.flashes() {
            return Vec::new();
        }
        vec![
            DeviceOption::boolean(OPT_MOVING, "Moving effects", MOVING_HELP, self.moving, false)
                .in_group(OPTION_GROUP_LIGHTING),
        ]
    }

    fn set_option(&mut self, key: &str, value: &Value) -> DeviceResult<()> {
        let Some(option) = self.options().into_iter().find(|o| o.key == key) else {
            return Err(DeviceError::Unsupported(format!("no option {key}")));
        };
        self.moving = option.check(value)?.as_bool() == Some(true);
        Ok(())
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.forget();
        let found = self.found.take();
        self.alone(true)?;
        // A card for still lighting keeps its own until a colour comes for it.
        if self.lighting.keeps_every_change() {
            // One that is to be left alone says so now.
            self.lighting.look(&self.link)?;
        } else if self.still() {
            self.ready = found.is_some();
            self.shown = found;
        } else {
            if let Err(e) = self.send(self.lighting.begin()) {
                // A failed start is not followed by stop().
                let _ = self.send(self.back());
                return Err(e);
            }
            self.ready = true;
        }
        self.started = true;
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        let leds = self.total_leds();
        if colors.len() != leds {
            return Err(DeviceError::Protocol(format!(
                "frame has {} colours for {leds} LEDs",
                colors.len()
            )));
        }
        if !self.started {
            return Err(DeviceError::Protocol("not started".into()));
        }
        if self.lighting.keeps_every_change() {
            return self.change_to(self.lighting.show(colors, None));
        }
        if self.ready && self.shown.as_deref() == Some(colors) {
            return Ok(());
        }
        self.alone(false)?;
        let mut changes = self.lighting.show(colors, self.shown.as_deref());
        if !self.ready {
            let begin = self.lighting.begin();
            changes = self.on_from_here(begin.into_iter().chain(changes).collect());
        }
        self.send(changes)?;
        self.ready = true;
        self.shown = Some(colors.to_vec());
        self.told = None;
        Ok(())
    }

    fn play_own(&mut self, play: &OwnPlay) -> DeviceResult<()> {
        let effects = self.own_effects();
        let Some(effect) = effects.iter().find(|e| e.id == play.id) else {
            return Err(DeviceError::Unsupported(format!(
                "no effect {} of its own",
                play.id
            )));
        };
        if !self.started {
            return Err(DeviceError::Protocol("not started".into()));
        }
        let commands = self.lighting.play(effect.kind, play);
        if self.lighting.keeps_every_change() {
            return self.change_to(commands);
        }
        if self.told.as_ref() == Some(&commands) {
            return Ok(());
        }
        self.alone(false)?;
        self.send(self.on_from_here(commands.clone()))?;
        // A colour after it needs the static mode again.
        self.forget();
        self.told = Some(commands);
        Ok(())
    }

    /// Never: a colour goes out only when it changes.
    fn resend(&self) -> Resend {
        Resend::NEVER
    }

    fn forget_shown(&mut self) {
        self.forget();
    }

    fn lost_because(&self) -> Option<String> {
        self.link.bus.lost_because()
    }

    /// Puts back what the card showed before, where that is known, unless another
    /// program lights it now.
    fn stop(&mut self) -> DeviceResult<()> {
        let started = std::mem::take(&mut self.started);
        self.forget();
        let back = self.back();
        if !started || back.is_empty() || self.alone(true).is_err() {
            return Ok(());
        }
        self.send(back)
    }
}

#[cfg(test)]
pub(crate) mod testing;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock::MockBus;
    use candela_core::ZoneLayout;

    const ADDR: u8 = 0x49;
    const RED: Rgb = Rgb::new(0xFF, 0, 0);
    const BLUE: Rgb = Rgb::new(0, 0, 0xFF);

    /// A checked sequence goes through the allow-list whole: its steps as one
    /// sequence, its tail as another; nothing goes out unless both are allowed.
    #[test]
    fn a_checked_sequence_passes_the_allow_list_whole() {
        use crate::bus::Step;
        fn only_0e(_: u8, ops: &[Op]) -> bool {
            ops.iter().all(|op| matches!(op, Op::WriteByteData { cmd: 0x0E, .. }))
        }
        let mock = MockBus::new("port");
        mock.attach(ADDR, testing::Registers::default());
        let bus = SharedBus::spawn(Box::new(mock.clone()), &[ADDR]).unwrap();
        let link = Link::new(&bus, ADDR, only_0e, Duration::ZERO);
        let w = |cmd, value| Op::WriteByteData { addr: ADDR, cmd, value };
        let seq = |steps: Vec<Op>, tail: Vec<Op>| Checked {
            steps: steps.into_iter().map(Step::plain).collect(),
            tail,
        };
        assert!(link.run_checked(seq(vec![w(0x0E, 0xE5)], vec![w(0x08, 0x01)])).is_err(), "the tail");
        assert!(link.run_checked(seq(vec![w(0x08, 0x01)], Vec::new())).is_err(), "a step");
        assert!(link.run_checked(seq(Vec::new(), vec![w(0x0E, 0xE0)])).is_err(), "no steps");
        assert_eq!(mock.log(), []);
        assert_eq!(
            link.run_checked(seq(vec![w(0x0E, 0xE5)], vec![w(0x0E, 0xE0)])).unwrap(),
            CheckedReplies::Done(vec![Reply::Done])
        );
        assert_eq!(mock.log(), [w(0x0E, 0xE5)]);
    }

    fn card(output: OutputMode) -> (MockBus, CardLight) {
        let mock = MockBus::new("port");
        mock.attach(ADDR, testing::Registers::default());
        let bus = SharedBus::spawn(Box::new(mock.clone()), &[ADDR]).unwrap();
        let identified = Identified {
            driver: "test-gpu",
            maker: "Test",
            name: "Test card",
            key: "pci-01:00.0",
            location: "port",
            firmware: None,
            zones: vec![ZoneInfo::new("Card", 1, ZoneLayout::Single)],
            output,
            clash: |_| Vec::new(),
        };
        let lighting = ColourRegisters {
            addr: ADDR,
            colour: [2, 3, 4],
            mode: vec![(1, 1)],
            before: vec![(1, 7)],
        };
        let link = Link::new(&bus, ADDR, |_, _| true, Duration::ZERO);
        (mock, CardLight::new(identified, link, Box::new(lighting)))
    }

    fn colour(c: Rgb) -> Vec<Op> {
        register_writes(ADDR, &[(2, c.r), (3, c.g), (4, c.b)])
    }

    /// Each write may be one to the card's memory: nothing goes out before a colour
    /// comes, none that the card shows already, and nothing at stop.
    #[test]
    fn a_card_for_still_lighting_is_only_told_new_colours() {
        let (mock, mut dev) = card(STILL);
        assert_eq!(dev.capabilities().output, STILL);
        dev.start().unwrap();
        assert_eq!(mock.take_log(), []);
        dev.write_frame(&[RED]).unwrap();
        assert_eq!(
            mock.take_log(),
            [register_writes(ADDR, &[(1, 1)]), colour(RED)].concat()
        );
        dev.write_frame(&[RED]).unwrap();
        assert_eq!(mock.take_log(), []);
        dev.write_frame(&[BLUE]).unwrap();
        assert_eq!(mock.take_log(), colour(BLUE));
        dev.stop().unwrap();
        assert_eq!(mock.take_log(), []);
    }

    /// The colour a card kept from before, too: only the first start can know it.
    #[test]
    fn a_card_for_still_lighting_isnt_told_what_it_was_found_showing() {
        let (mock, dev) = card(STILL);
        let mut dev = dev.found_showing(vec![RED]);
        dev.start().unwrap();
        dev.write_frame(&[RED]).unwrap();
        assert_eq!(mock.take_log(), []);
        dev.write_frame(&[BLUE]).unwrap();
        assert_eq!(mock.take_log(), colour(BLUE), "its mode is right already");
        dev.start().unwrap();
        dev.write_frame(&[RED]).unwrap();
        assert_eq!(
            mock.take_log(),
            [register_writes(ADDR, &[(1, 1)]), colour(RED)].concat()
        );
    }

    #[test]
    fn a_live_card_gets_its_mode_at_start_and_its_own_lighting_back() {
        let (mock, mut dev) = card(LIVE);
        dev.start().unwrap();
        assert_eq!(mock.take_log(), register_writes(ADDR, &[(1, 1)]));
        dev.write_frame(&[RED]).unwrap();
        assert_eq!(mock.take_log(), colour(RED));
        dev.stop().unwrap();
        assert_eq!(mock.take_log(), register_writes(ADDR, &[(1, 7)]));
    }
}
