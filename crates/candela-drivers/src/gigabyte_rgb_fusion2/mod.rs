//! Gigabyte RGB Fusion 2.0 (USB): the lighting controller on Gigabyte motherboards
//! (ITE IT8297, IT5702/IT5701, IT5711 and IT82950, under ITE's vendor id 048d) and
//! Gigabyte's GC-USB module (0414:a100).
//!
//! # Clean room
//!
//! Built from Candela's protocol description,
//! `docs/protocols/gigabyte-rgb-fusion2.md`, and Candela's own code only. Section
//! numbers in comments are that description's; "question N" is one of its open
//! questions (section 14).
//!
//! # What it sends
//!
//! Feature report 0xCC, 64 bytes, on the HID collection FF89:00CC and nowhere else
//! (sections 2 and 3). Every report goes through one allow-list (`gate.rs`) right
//! before the only write ([`Port::send`]):
//!
//! - open (section 7.1): the identification, checked (section 5), with one more try
//!   50 ms after a failed read; on the IT5711 the second block too. A block that
//!   doesn't check out closes the device before anything else went out. Before it,
//!   under ITE's ids, the board's maker: on a board the system says another maker
//!   made, the device isn't opened at all, as ITE's ids are on other makers'
//!   devices too ([`open_admitted`]);
//! - start (7.2): every slot cleared, all applied, the per-LED switch for the
//!   addressable outputs that have LEDs, then 50 ms before the first frame;
//! - each frame (7.3): per-LED data for the outputs whose colours changed, a static
//!   colour for each single-colour zone that changed, one apply for those slots;
//! - stop (7.5): what the user chose: keep the last colours (default), off, or the
//!   controller's colour cycle, run from RAM.
//!
//! Nothing is ever saved: the save, the persistent-lighting switch, the colour-order
//! calibration, the LED-count range, the Dynamic Lighting switch, the beat switch
//! and the Gen2 scan are not on the allow-list (section 11). The board's own
//! lighting comes back at the next boot.
//!
//! # Layout
//!
//! Every board gets the generic layout of its variant and controller number
//! (section 9.3): addressable headers that the user sizes, at most the LED-count
//! range the controller reports and section 8's limit, and one single-colour zone
//! per slot, with neutral names. The board's DMI name only names the device. On the
//! IT5711 the built-in strips of section 9.7 are opt-in zones in place of slots 9
//! and 10, with the length the firmware's "other" row gives (question 24). Colour
//! order comes from the words the controller reports (4.8), with a choice per zone
//! for LEDs that want another; the calibration on the chip is never written.
//!
//! # Lamps only Windows reaches
//!
//! Firmware with Windows' Dynamic Lighting (flag bit 1) has a LampArray interface on
//! the same USB device. A maker's driver takes the whole device
//! ([`crate::claimed`]), so Candela's LampArray driver leaves that interface alone
//! too: lamps only Dynamic Lighting reaches (an Aorus logo, OR issue 6157) stay with
//! Windows (question 26). This driver never sends 0x48, the switch between the two.

mod gate;
mod identify;
mod layout;
mod messages;
#[cfg(test)]
mod tests;

use crate::SupportedDevice;
use crate::descriptors::Opened;
use crate::hid_util::{self, HidIo, classify};
use candela_core::with_parts::{Ports, WithParts};
use candela_core::sleep::{SleepLighting, SleepShow};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceOption, DeviceResult,
    OPTION_GROUP_LAYOUT, Resend, Rgb, ZoneInfo, ZoneLayout,
};
use gate::Gate;
use hidapi::HidApi;
use identify::{Block, Identity, Second};
use layout::{Chip, ChipCheck, Lane, Output, Variant};
/// ITE's update mode, for the rules' registry ([`crate::rules::NEVER_OPEN`]).
pub(crate) use layout::{ITE, UPDATE_MODE};
use messages::{LEN, Message, Order};
use std::collections::HashMap;
use std::time::Duration;

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "gigabyte_rgb_fusion2";

/// One product of section 2's first table, on its lighting collection only.
const fn entry(vid: u16, pid: u16, name: &'static str) -> SupportedDevice {
    SupportedDevice {
        driver: DRIVER,
        vendor: "Gigabyte",
        name,
        vid,
        pid: Some(pid),
        // The collection is on interface 0 or 1, and on Windows the second of its
        // interface: matched by its usage only (section 2).
        interface: None,
        usage_page: Some(layout::PAGE_VENDOR),
        usage: Some(layout::USAGE_LIGHTING),
        collection: None,
        experimental: true,
    }
}

/// Section 2's first table: four ITE products and the GC-USB module, each on the
/// collection FF89:00CC only. Never ITE's update mode (048d:57db), the LampArray
/// or usage-0x10 collections, or any other product of vendor 048d.
pub const SUPPORTED: &[SupportedDevice] = &[
    entry(
        layout::ITE,
        0x8297,
        "RGB Fusion 2.0 motherboard controller (IT8297)",
    ),
    entry(
        layout::ITE,
        0x5702,
        "RGB Fusion 2.0 motherboard controller (IT5702 or IT5701)",
    ),
    entry(
        layout::ITE,
        0x5711,
        "RGB Fusion 2.0 motherboard controller (IT5711)",
    ),
    entry(
        layout::ITE,
        0x8950,
        "RGB Fusion 2.0 motherboard controller (IT82950)",
    ),
    entry(layout::GIGABYTE, 0xA100, "GC-USB RGB module"),
];

/// Its option keys.
const OPTION_ON_EXIT: &str = "on_exit";
const OPTION_STRIPS: [&str; 2] = ["strip_1", "strip_2"];
const OPTION_ORDER: &str = "colour_order_";

/// No source gives a maximum message rate (section 8). jackun streamed two headers
/// of 32 LEDs, four messages, every 10 ms: Candela stays at that rate, and at most
/// 30 frames a second (question 28).
const MESSAGES_PER_SECOND: f32 = 400.0;
const MAX_FPS: f32 = 30.0;

/// The waits of sections 5 and 8.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Timing {
    /// Before the identification goes out again after a failed read (section 5).
    retry: Duration,
    /// After a per-LED switch message, before relying on it (section 8).
    settle: Duration,
}

impl Timing {
    const REAL: Timing = Timing {
        retry: Duration::from_millis(50),
        settle: Duration::from_millis(50),
    };
    #[cfg(test)]
    const ZERO: Timing = Timing {
        retry: Duration::ZERO,
        settle: Duration::ZERO,
    };
}

fn pause(d: Duration) {
    if !d.is_zero() {
        std::thread::sleep(d);
    }
}

/// What the lights do when Candela stops (section 7.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Exit {
    /// Send nothing: the last colours stay.
    Keep,
    /// Every output and slot black.
    Off,
    /// The controller's colour cycle in every slot, from RAM.
    ColourCycle,
}

impl Exit {
    const ALL: [Exit; 3] = [Exit::Keep, Exit::Off, Exit::ColourCycle];

    fn label(self) -> &'static str {
        match self {
            Exit::Keep => "Keep the last colours",
            Exit::Off => "Off",
            Exit::ColourCycle => "Colour cycle (hardware effect)",
        }
    }

    fn from_label(label: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|e| e.label() == label)
    }
}

/// The controller behind its allow-list. [`Port::send`] is the only place in this
/// driver that writes to the controller, and the gate checks every report right
/// before it goes out.
struct Port<I> {
    io: I,
    gate: Gate,
    /// The request just sent, whose block may be read next (section 3: a read
    /// returns what the last command prepared).
    awaiting: Option<u8>,
}

impl<I: HidIo> Port<I> {
    fn new(io: I, gate: Gate) -> Self {
        Self {
            io,
            gate,
            awaiting: None,
        }
    }

    /// Sends `report` if the allow-list lets it out.
    fn send(&mut self, report: &Message) -> DeviceResult<()> {
        self.awaiting = None;
        self.gate.check(report).map_err(DeviceError::Protocol)?;
        self.io.send_feature_report(report).map_err(classify)?;
        self.awaiting = Some(report[1]);
        Ok(())
    }

    /// Reads the block that the identification or the second-block request just
    /// sent prepared; only those two are followed by a read (section 6). A block
    /// shorter than 64 bytes counts as a failed read.
    fn read_block(&mut self) -> DeviceResult<Message> {
        if !matches!(
            self.awaiting.take(),
            Some(messages::IDENTIFY | messages::SECOND_BLOCK)
        ) {
            return Err(DeviceError::Protocol("no block was asked for".into()));
        }
        let mut block = [0; LEN];
        block[0] = messages::REPORT_ID;
        // hidapi's feature-report read takes no timeout (the system's own for
        // control transfers applies, not the 500 ms section 8 suggests), and on
        // Windows it counts one byte more when byte 0 comes back as 0x00, as the
        // IT8297's does: anything past byte 63 is ignored (section 3).
        let n = self.io.get_feature_report(&mut block).map_err(classify)?;
        if n < LEN {
            return Err(DeviceError::Io(format!(
                "the controller's block has {n} bytes, not 64"
            )));
        }
        Ok(block)
    }
}

/// Section 7.1, steps 2 to 4: the identification block, checked as section 5 says,
/// with one more try 50 ms after a failed read; on the IT5711 the second block
/// (question 21: section 4.3 gives it no checks and no retry, so a failed read or
/// check closes the device). Leaves the gate unarmed: nothing but these requests
/// goes out until the caller arms it.
fn identify_controller<I: HidIo>(
    port: &mut Port<I>,
    chip: Chip,
    timing: Timing,
) -> DeviceResult<Identity> {
    port.gate.disarm();
    port.send(&messages::identify())?;
    let raw = match port.read_block() {
        Ok(raw) => raw,
        Err(DeviceError::Disconnected) => return Err(DeviceError::Disconnected),
        Err(_) => {
            pause(timing.retry);
            port.send(&messages::identify())?;
            port.read_block()?
        }
    };
    let block = Block::parse(&raw).map_err(DeviceError::Protocol)?;
    // A chip id that names another known chip: the device isn't what its USB ids
    // say, so nothing is written (question 22).
    if chip.check_id(block.chip_id) == ChipCheck::Contradicts {
        return Err(DeviceError::Protocol(format!(
            "the controller reports chip id {:08X}, which isn't an {}",
            block.chip_id,
            chip.label()
        )));
    }
    let second = if chip.variant() == Variant::B {
        port.send(&messages::second_block())?;
        let raw = port.read_block()?;
        Some(Second::parse(&raw).map_err(DeviceError::Protocol)?)
    } else {
        None
    };
    Ok(Identity { block, second })
}

/// The most LEDs each output of `lanes` may take (by [`Output::index`]; 0 for the
/// others): a header the LED-count range the controller reports, never above
/// section 8's limit for the chip (sections 8 and 9.6); a built-in strip the longest
/// section 9.7 gives for its firmware (`strips`: 0 where it has none).
fn output_limits(chip: Chip, block: &Block, lanes: &[Lane], strips: [u16; 2]) -> [u16; 6] {
    let mut limits = [0; 6];
    for &lane in lanes {
        if let Lane::Output(o) = lane
            && let Some(code) = block.range_code(o)
        {
            limits[o.index()] = layout::range_leds(code).min(chip.header_cap());
        }
    }
    limits[Output::Strip1.index()] = strips[0];
    limits[Output::Strip2.index()] = strips[1];
    limits
}

/// What `open` knows besides the handle.
struct Meta {
    id: String,
    location: String,
    /// The board's DMI name, when the board is a Gigabyte.
    board: Option<String>,
}

/// An RGB Fusion 2.0 controller, identified and with its layout.
struct Fusion<I: HidIo> {
    port: Port<I>,
    chip: Chip,
    timing: Timing,
    info: DeviceInfo,
    /// What the controller reported, last time it was identified.
    identity: Identity,
    /// What drives each zone, in zone order.
    lanes: Vec<Lane>,
    zones: Vec<ZoneInfo>,
    /// The most LEDs each output's zone may have, by [`Output::index`].
    limits: [u16; 6],
    /// The LEDs the user set on each output, by [`Output::index`].
    sizes: [usize; 6],
    /// The built-in strips' lengths in the firmware's "other" row of section 9.7 (0:
    /// no strip there), and their longest on any board with that firmware.
    strip_default: [u16; 2],
    strip_most: [u16; 2],
    /// The built-in strips the user turned on.
    strips: [bool; 2],
    /// The colour orders the user chose where they differ from the reported ones.
    orders: HashMap<Lane, Order>,
    exit: Exit,
    /// Identified at open and not started yet: the first start needn't ask again.
    fresh: bool,
    /// Started, and not stopped or put to sleep since.
    started: bool,
    /// The per-LED switch bits sent since start.
    switch: Option<u8>,
    /// What each zone was last sent; `None`: unknown, sent with the next frame.
    shown: Vec<Option<Vec<Rgb>>>,
}

impl<I: HidIo> Fusion<I> {
    /// Identifies the controller (section 7.1) and builds its layout. Nothing else
    /// is sent at open (step 7).
    fn connect(io: I, chip: Chip, meta: Meta, timing: Timing) -> DeviceResult<Self> {
        let variant = chip.variant();
        let mut port = Port::new(io, Gate::new(variant));
        let identity = identify_controller(&mut port, chip, timing)?;
        let block = &identity.block;
        // Section 9.7: on the IT5711's main controller, the strips of the firmware's
        // "other" row, as Candela can't read the board's value (question 24).
        let (series, revision) = block.series();
        let strip_default = match (variant, block.controller) {
            (Variant::B, 0) => layout::strip_lengths(series, revision, None).unwrap_or([0, 0]),
            _ => [0, 0],
        };
        let most = layout::strip_max(series, revision);
        let strip_most = [0, 1].map(|k| {
            if strip_default[k] > 0 {
                most[k].max(strip_default[k])
            } else {
                0
            }
        });
        let base = layout::generic(variant, block.controller);
        let limits = output_limits(chip, block, &base, strip_most);
        port.gate.arm(limits);
        let info = DeviceInfo {
            id: meta.id,
            name: device_name(chip, meta.board.as_deref(), block),
            vendor: "Gigabyte".into(),
            kind: match chip {
                Chip::GcUsb => DeviceKind::Controller,
                _ => DeviceKind::Motherboard,
            },
            driver: DRIVER.into(),
            location: meta.location,
            // No serial number string, and the chip id is the same on every board
            // with that chip (section 2).
            serial: None,
            firmware: Some(format!("{} ({})", block.version(), block.chip_name())),
            product: None,
        };
        let mut dev = Self {
            port,
            chip,
            timing,
            info,
            identity,
            lanes: Vec::new(),
            zones: Vec::new(),
            limits,
            sizes: [0; 6],
            strip_default,
            strip_most,
            strips: [false; 2],
            orders: HashMap::new(),
            exit: Exit::Keep,
            fresh: true,
            started: false,
            switch: None,
            shown: Vec::new(),
        };
        dev.build_zones();
        Ok(dev)
    }

    fn variant(&self) -> Variant {
        self.chip.variant()
    }

    /// The zones the layout can have: the generic ones, and the built-in strips the
    /// firmware may have.
    fn possible_lanes(&self) -> Vec<Lane> {
        let mut lanes = layout::generic(self.variant(), self.identity.block.controller);
        for (k, strip) in [Output::Strip1, Output::Strip2].into_iter().enumerate() {
            if self.strip_default[k] > 0 {
                lanes.push(Lane::Output(strip));
            }
        }
        lanes
    }

    /// The generic layout (section 9.3), with the built-in strips the user turned on
    /// in place of slots 9 and 10, which feed them (section 9.7).
    fn build_zones(&mut self) {
        let variant = self.variant();
        self.lanes = layout::generic(variant, self.identity.block.controller)
            .into_iter()
            .map(|lane| match lane {
                Lane::Slot(9) if self.strips[0] => Lane::Output(Output::Strip1),
                Lane::Slot(10) if self.strips[1] => Lane::Output(Output::Strip2),
                lane => lane,
            })
            .collect();
        self.zones = self
            .lanes
            .iter()
            .map(|&lane| {
                let name = layout::lane_name(variant, lane);
                match lane {
                    Lane::Output(o) => {
                        ZoneInfo::new(name, self.sizes[o.index()], ZoneLayout::Linear)
                            .resizable(0, usize::from(self.limits[o.index()]))
                    }
                    Lane::Slot(_) => ZoneInfo::new(name, 1, ZoneLayout::Single),
                }
            })
            .collect();
        self.shown = vec![None; self.zones.len()];
    }

    /// The order the controller reports for a zone: an output's byte-order word, G,
    /// R, B where it reports none (4.8); B, G, R for a slot (4.4).
    fn reported_order(&self, lane: Lane) -> Order {
        match lane {
            Lane::Output(o) => self
                .identity
                .word(o)
                .and_then(Order::from_word)
                .unwrap_or(Order::ADDRESSABLE),
            Lane::Slot(_) => Order::SLOT,
        }
    }

    fn order(&self, lane: Lane) -> Order {
        self.orders
            .get(&lane)
            .copied()
            .unwrap_or_else(|| self.reported_order(lane))
    }

    /// The per-LED switch bits for the zones as they are: the outputs that have
    /// LEDs. An output without any keeps its bit clear and shows its slot, which
    /// start cleared (sections 7.2 and 9.2; question 27).
    fn switch_bits(&self) -> u8 {
        self.lanes
            .iter()
            .zip(&self.zones)
            .fold(0, |bits, (lane, zone)| match lane {
                Lane::Output(o) if zone.led_count > 0 => bits | o.switch_bit(),
                _ => bits,
            })
    }

    /// Section 7.2, after identifying the controller again unless it was just
    /// identified: after a wake it may have been reset (section 7.6).
    fn take_over(&mut self) -> DeviceResult<()> {
        self.started = false;
        self.switch = None;
        self.forget_shown();
        if !std::mem::take(&mut self.fresh) {
            self.identify_again()?;
        }
        let variant = self.variant();
        self.started = true;
        for slot in 0..variant.slot_count() {
            if let Some(code) = variant.code(slot) {
                self.port.send(&messages::clear_slot(code))?;
            }
        }
        self.port.send(&messages::apply(variant.all_slots()))?;
        self.send_switch()
    }

    /// Identifies the controller again and keeps its layout: a controller that now
    /// reports another controller number isn't the one Candela opened. The gate
    /// lets per-LED data reach no further than both identifications allow.
    fn identify_again(&mut self) -> DeviceResult<()> {
        let identity = identify_controller(&mut self.port, self.chip, self.timing)?;
        if identity.block.controller != self.identity.block.controller {
            return Err(DeviceError::Protocol(format!(
                "the controller now reports controller number {}, not {}",
                identity.block.controller, self.identity.block.controller
            )));
        }
        let now = output_limits(
            self.chip,
            &identity.block,
            &self.possible_lanes(),
            self.strip_most,
        );
        let mut armed = self.limits;
        for (limit, now) in armed.iter_mut().zip(now) {
            *limit = (*limit).min(now);
        }
        self.port.gate.arm(armed);
        self.identity = identity;
        Ok(())
    }

    /// The per-LED switch for the outputs that have LEDs, then the 50 ms section 8
    /// asks for before relying on it.
    fn send_switch(&mut self) -> DeviceResult<()> {
        let bits = self.switch_bits();
        self.switch = None;
        self.port.send(&messages::per_led_switch(bits))?;
        self.switch = Some(bits);
        pause(self.timing.settle);
        Ok(())
    }

    /// Section 7.3: per-LED data for the outputs whose colours changed, a static
    /// colour for each single-colour zone that changed and one apply for those
    /// slots, never one with mask 0.
    fn send_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        // A header resized while running takes per-LED data from this frame on, or
        // goes back to its (dark) slot.
        if self.switch != Some(self.switch_bits()) {
            self.send_switch()?;
        }
        let variant = self.variant();
        let mut mask = 0u32;
        let mut at = 0;
        for z in 0..self.zones.len() {
            let n = self.zones[z].led_count;
            let part = &colors[at..at + n];
            at += n;
            if self.shown[z].as_deref() == Some(part) {
                continue;
            }
            let lane = self.lanes[z];
            let order = self.order(lane);
            match lane {
                Lane::Output(o) => {
                    let reach = usize::from(self.port.gate.limit(o)).min(n);
                    let packed: Vec<[u8; 3]> =
                        part[..reach].iter().map(|&c| order.pack(c)).collect();
                    for m in messages::per_led_chain(o.byte(), &packed) {
                        self.port.send(&m)?;
                    }
                }
                Lane::Slot(slot) => {
                    let Some(code) = variant.code(slot) else {
                        continue;
                    };
                    let bit = 1u32 << slot;
                    self.port
                        .send(&messages::static_colour(code, bit, order.pack(part[0])))?;
                    mask |= bit;
                }
            }
            self.shown[z] = Some(part.to_vec());
        }
        if mask != 0 {
            self.port.send(&messages::apply(mask))?;
        }
        Ok(())
    }

    /// "Off" of section 7.5: zeros on every output that shows per-LED data, then
    /// every slot static black and an apply of all of them.
    fn show_off(&mut self) -> DeviceResult<()> {
        let switched = self.switch.unwrap_or(0);
        for z in 0..self.zones.len() {
            let Lane::Output(o) = self.lanes[z] else {
                continue;
            };
            let n = usize::from(self.port.gate.limit(o)).min(self.zones[z].led_count);
            if switched & o.switch_bit() == 0 || n == 0 {
                continue;
            }
            for m in messages::per_led_chain(o.byte(), &vec![[0; 3]; n]) {
                self.port.send(&m)?;
            }
        }
        let all = self.variant().all_slots();
        self.port
            .send(&messages::static_colour(messages::EVERY_SLOT, all, [0; 3]))?;
        self.port.send(&messages::apply(all))
    }

    /// "Colour cycle" of section 7.5: the colour cycle in every slot, an apply of
    /// all of them, and the per-LED switch with no bits, so the addressable outputs
    /// show their slots again.
    fn show_colour_cycle(&mut self) -> DeviceResult<()> {
        let all = self.variant().all_slots();
        self.port
            .send(&messages::colour_cycle(messages::EVERY_SLOT, all))?;
        self.port.send(&messages::apply(all))?;
        self.switch = None;
        self.port.send(&messages::per_led_switch(0))?;
        self.switch = Some(0);
        Ok(())
    }

    /// Let go after the exit or sleep look: the next start takes the controller
    /// afresh.
    fn released(&mut self) {
        self.started = false;
        self.switch = None;
        self.forget_shown();
    }

    fn exit_option(&self) -> DeviceOption {
        let labels = Exit::ALL.map(Exit::label);
        DeviceOption::choice(
            OPTION_ON_EXIT,
            "When Candela stops",
            "What the lights do when Candela stops or pauses. Candela never saves \
             anything on the controller, so the board's own lighting comes back at the \
             next boot whatever you choose; the colour cycle runs from the controller's \
             memory until then.",
            &labels,
            self.exit.label(),
            Exit::Keep.label(),
        )
    }

    fn strip_option(&self, k: usize) -> DeviceOption {
        DeviceOption::boolean(
            OPTION_STRIPS[k],
            format!("Built-in LED strip {}", k + 1),
            format!(
                "Some boards with this controller have an addressable LED strip on the \
                 board itself, fed by slot {slot}. Candela can't tell which boards have \
                 one, so it shows slot {slot} as a single-colour light until you turn \
                 this on. The strip is {n} LEDs long on most boards with this firmware: \
                 set the zone's size if yours differs.",
                slot = 9 + k,
                n = self.strip_default[k],
            ),
            self.strips[k],
            false,
        )
        .in_group(OPTION_GROUP_LAYOUT)
    }

    fn order_option(&self, lane: Lane) -> DeviceOption {
        let labels = Order::ALL.map(Order::label);
        DeviceOption::choice(
            format!("{OPTION_ORDER}{}", layout::lane_key(lane)),
            format!("Colour order: {}", layout::lane_name(self.variant(), lane)),
            "The order in which this zone's LEDs take red, green and blue. The default \
             is what the controller reports; some LEDs want another order, which shows \
             as swapped colours. Candela only changes how it packs the colours and \
             writes nothing to the controller.",
            &labels,
            self.order(lane).label(),
            self.reported_order(lane).label(),
        )
        .in_group(OPTION_GROUP_LAYOUT)
    }

    /// The notes `open` returns: what this driver leaves to others.
    fn open_notes(&self) -> Vec<String> {
        let mut notes = Vec::new();
        if self.identity.block.dynamic_lighting() {
            notes.push(dynamic_lighting_note().to_string());
        }
        notes
    }
}

fn dynamic_lighting_note() -> &'static str {
    "This controller's firmware also has Windows Dynamic Lighting, through a LampArray \
     interface on the same USB device. Candela drives the lighting through Gigabyte's \
     own interface and leaves that one alone, so lights only Dynamic Lighting reaches \
     (an Aorus logo on some boards) stay with Windows."
}

impl<I: HidIo> Device for Fusion<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        let per_frame: usize = self
            .lanes
            .iter()
            .zip(&self.zones)
            .map(|(lane, zone)| match lane {
                Lane::Output(_) => zone.led_count.div_ceil(messages::LEDS_PER_MESSAGE),
                Lane::Slot(_) => 1,
            })
            .sum::<usize>()
            + usize::from(self.lanes.iter().any(|l| matches!(l, Lane::Slot(_))));
        let fps = (MESSAGES_PER_SECOND / per_frame.max(1) as f32).clamp(1.0, MAX_FPS);
        let mut caps = Capabilities::live(fps).with_note(
            "Zones have neutral names (the board's layout isn't known to Candela): find \
             out which light is which with Identify in LED layout, then rename them.",
        );
        let headers: Vec<String> = self
            .lanes
            .iter()
            .filter_map(|&lane| match lane {
                Lane::Output(o) if !o.is_strip() => Some(format!(
                    "{}: {}",
                    layout::lane_name(self.variant(), lane),
                    self.limits[o.index()]
                )),
                _ => None,
            })
            .collect();
        if !headers.is_empty() {
            caps = caps.with_note(format!(
                "Addressable headers can't tell how many LEDs are connected: set each \
                 one's size in LED layout. Each takes at most as many LEDs as its range on \
                 the controller allows ({}); a longer chain repeats its first LEDs. \
                 Candela leaves the range as it is, as the controller may save it.",
                headers.join(", ")
            ));
        }
        // Candela can't warn while Gigabyte's apps run: their process names aren't
        // known yet (question 25).
        caps = caps.with_note(
            "Nothing is saved on the controller: the board's own lighting comes back at \
             the next boot. Quit Gigabyte Control Center and RGB Fusion (and their \
             background services) while Candela runs, or the two overwrite each other's \
             colours.",
        );
        if self.identity.block.dynamic_lighting() {
            caps = caps.with_note(dynamic_lighting_note());
        }
        caps
    }

    /// The LED count only says how many colours go out: nothing is written for it.
    fn lend_ports(&self) -> Result<usize, String> {
        Ok(usize::MAX)
    }

    fn set_zone_size(&mut self, zone: usize, led_count: usize) -> DeviceResult<()> {
        let Some(&Lane::Output(o)) = self.lanes.get(zone) else {
            return Err(DeviceError::Unsupported("zone is not resizable".into()));
        };
        let max = usize::from(self.limits[o.index()]);
        if led_count > max {
            return Err(DeviceError::Unsupported(format!(
                "{} takes at most {max} LEDs",
                self.zones[zone].name
            )));
        }
        self.sizes[o.index()] = led_count;
        self.zones[zone].led_count = led_count;
        self.shown[zone] = None;
        Ok(())
    }

    fn start(&mut self) -> DeviceResult<()> {
        // After a failed start the service stops the device, which then sends the
        // exit choice if the lights were taken over at all.
        self.take_over()
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        let expected = self.total_leds();
        if colors.len() != expected {
            return Err(DeviceError::Protocol(format!(
                "frame has {} colours, expected {expected}",
                colors.len()
            )));
        }
        // One writer: frames only between start and stop (section 7.3).
        if !self.started {
            return Err(DeviceError::Protocol("the lighting isn't started".into()));
        }
        let result = self.send_frame(colors);
        if result.is_err() {
            // Section 5: drop the frame, send the full state with the next one.
            self.switch = None;
            self.forget_shown();
        }
        result
    }

    /// Every report is a control transfer the controller acknowledges (a failed
    /// write is the only error there is, section 3), and section 7.3 sends nothing
    /// for zones that didn't change: a still frame goes out once more, not over and
    /// over.
    fn resend(&self) -> Resend {
        Resend {
            first: Resend::DEFAULT.first,
            every: None,
        }
    }

    fn forget_shown(&mut self) {
        self.shown.iter_mut().for_each(|s| *s = None);
    }

    fn options(&self) -> Vec<DeviceOption> {
        let mut options = vec![self.exit_option()];
        for k in 0..2 {
            if self.strip_default[k] > 0 {
                options.push(self.strip_option(k));
            }
        }
        options.extend(self.lanes.iter().map(|&lane| self.order_option(lane)));
        options
    }

    fn set_option(&mut self, key: &str, value: &serde_json::Value) -> DeviceResult<()> {
        let unknown = || DeviceError::Unsupported(format!("no option {key}"));
        let invalid = || DeviceError::Unsupported(format!("invalid value {value} for {key}"));
        if key == OPTION_ON_EXIT {
            let value = self.exit_option().check(value)?;
            self.exit = Exit::from_label(value.as_str().unwrap_or_default()).ok_or_else(invalid)?;
            return Ok(());
        }
        if let Some(k) = OPTION_STRIPS.iter().position(|&s| s == key) {
            if self.strip_default[k] == 0 {
                return Err(unknown());
            }
            let on = self
                .strip_option(k)
                .check(value)?
                .as_bool()
                .ok_or_else(invalid)?;
            if on != self.strips[k] {
                self.strips[k] = on;
                let strip = [Output::Strip1, Output::Strip2][k];
                self.sizes[strip.index()] = if on {
                    usize::from(self.strip_default[k])
                } else {
                    0
                };
                self.build_zones();
            }
            return Ok(());
        }
        // Any zone the layout can have, so saved choices come back whatever order
        // the options are restored in.
        if let Some(lane_key) = key.strip_prefix(OPTION_ORDER) {
            let lane = self
                .possible_lanes()
                .into_iter()
                .find(|&l| layout::lane_key(l) == lane_key)
                .ok_or_else(unknown)?;
            let value = self.order_option(lane).check(value)?;
            let order =
                Order::from_label(value.as_str().unwrap_or_default()).ok_or_else(invalid)?;
            if order == self.reported_order(lane) {
                self.orders.remove(&lane);
            } else {
                self.orders.insert(lane, order);
            }
            if let Some(z) = self.lanes.iter().position(|&l| l == lane) {
                self.shown[z] = None;
            }
            return Ok(());
        }
        Err(unknown())
    }

    fn detection(&self) -> candela_core::Detection {
        // Nothing to read: what is on its ARGB headers only a scan finds, which
        // Candela never runs (attached-device-detection.md 4.9 and 11). The headers
        // (its resizable zones) are set up step by step, by lighting their LEDs with
        // ordinary frames.
        if self.zones().iter().any(|z| z.resizable.is_some()) {
            candela_core::Detection::GUIDED
        } else {
            candela_core::Detection::NONE
        }
    }

    fn sleep_lighting(&self) -> SleepLighting {
        SleepLighting::off_and_dim()
            .with_effect("colour-cycle", "Colour cycle")
            .with_note(
                "Boards that keep their headers powered while the PC sleeps or is off \
                 show this until it wakes; others go dark. After a wake Candela takes the \
                 controller afresh.",
            )
    }

    /// Off and the colour cycle as at stop (section 7.6), dimmed as frames. The
    /// controller is then let go: at the wake, stop sends nothing and start
    /// identifies it again.
    fn show_sleep(&mut self, show: &SleepShow<'_>) -> DeviceResult<()> {
        if !self.started {
            return Err(DeviceError::Unsupported(
                "the lighting isn't started".into(),
            ));
        }
        let result = match *show {
            SleepShow::Off => self.show_off(),
            SleepShow::Effect("colour-cycle") => self.show_colour_cycle(),
            _ => candela_core::sleep::show_as_frames(self, show),
        };
        if result.is_ok() {
            self.released();
        }
        result
    }

    fn stop(&mut self) -> DeviceResult<()> {
        if !self.started {
            return Ok(());
        }
        let result = match self.exit {
            Exit::Keep => Ok(()),
            Exit::Off => self.show_off(),
            Exit::ColourCycle => self.show_colour_cycle(),
        };
        self.released();
        result
    }
}

/// "Gigabyte X570 AORUS ELITE", or the chip's name where the board isn't known; a
/// board's second controller says so (section 4.2, byte 2).
fn device_name(chip: Chip, board: Option<&str>, block: &Block) -> String {
    let name = match (chip, board) {
        (Chip::GcUsb, _) => "Gigabyte GC-USB RGB module".to_string(),
        (_, Some(board)) => format!("Gigabyte {board}"),
        (_, None) => format!("Gigabyte RGB Fusion 2.0 ({})", block.chip_name()),
    };
    match block.controller {
        0 => name,
        n => format!("{name} (controller {})", u16::from(n) + 1),
    }
}

/// "Gigabyte Technology Co., Ltd." and "Giga-Byte Technology Co., Ltd".
fn is_gigabyte(vendor: &str) -> bool {
    let letters: String = vendor.chars().filter(char::is_ascii_alphanumeric).collect();
    letters.to_ascii_uppercase().contains("GIGABYTE")
}

/// The board's name from DMI (section 7.1, step 5), when the board is a Gigabyte.
#[cfg(target_os = "linux")]
fn board_name() -> Option<String> {
    let read = |field: &str| {
        std::fs::read_to_string(format!("/sys/class/dmi/id/{field}"))
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    };
    if !is_gigabyte(&read("board_vendor")?) {
        return None;
    }
    read("board_name")
}

/// The board's name from the SMBIOS copy in the registry, read as the ASUS driver
/// reads it (section 7.1, step 5), when the board is a Gigabyte.
#[cfg(windows)]
fn board_name() -> Option<String> {
    use crate::asus_aura_usb::windows_bios_value;
    if !is_gigabyte(&windows_bios_value("BaseBoardManufacturer")?) {
        return None;
    }
    windows_bios_value("BaseBoardProduct")
}

#[cfg(not(any(target_os = "linux", windows)))]
fn board_name() -> Option<String> {
    None
}

/// The board's maker from DMI, as [`board_name`] reads it.
#[cfg(target_os = "linux")]
fn board_maker() -> Option<String> {
    std::fs::read_to_string("/sys/class/dmi/id/board_vendor").ok()
}

/// The board's maker from the SMBIOS copy in the registry, as [`board_name`] reads it.
#[cfg(windows)]
fn board_maker() -> Option<String> {
    crate::asus_aura_usb::windows_bios_value("BaseBoardManufacturer")
}

#[cfg(not(any(target_os = "linux", windows)))]
fn board_maker() -> Option<String> {
    None
}

/// The board's maker for a controller under one of ITE's ids, from `read`; `None`
/// where the system doesn't tell, also where its field says nothing ([`says_nothing`]),
/// so that a Gigabyte board whose BIOS left the field unfilled keeps its lighting.
/// The GC-USB module sits on any board, so for it the maker is never asked.
fn maker_for(chip: Chip, read: impl FnOnce() -> Option<String>) -> Option<String> {
    if chip == Chip::GcUsb {
        return None;
    }
    read().map(|m| m.trim().to_string()).filter(|m| !says_nothing(m))
}

/// What BIOSes leave in a maker's field nobody filled, by letters and digits only,
/// in capitals: "Default string", "To be filled by O.E.M.", "System manufacturer",
/// "Not Applicable", "Not Specified", "Unknown", "None", "OEM" and "O.E.M.", "N/A".
const SAYS_NOTHING: [&str; 9] = [
    "DEFAULTSTRING",
    "TOBEFILLEDBYOEM",
    "SYSTEMMANUFACTURER",
    "NOTAPPLICABLE",
    "NOTSPECIFIED",
    "UNKNOWN",
    "NONE",
    "OEM",
    "NA",
];

/// Whether a maker's field names no maker: empty, only zeros, dashes or spaces, or one
/// of [`SAYS_NOTHING`], compared by letters and digits only, without case.
fn says_nothing(maker: &str) -> bool {
    let letters: String = maker
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_ascii_uppercase();
    letters.chars().all(|c| c == '0') || SAYS_NOTHING.contains(&letters.as_str())
}

/// Why a controller under one of ITE's ids is left alone: its board's maker is known
/// and isn't Gigabyte. ITE's ids are on other makers' devices too, among them a light
/// of some Tuxedo laptops under `048d:8297` (docs/protocols/ite-laptop-keyboards.md,
/// section 2.1), whose answer to the identification could pass section 5's checks,
/// as nothing in them is Gigabyte's own. An unknown maker, or a field that names
/// none, changes nothing.
fn not_gigabyte(maker: Option<&str>) -> Option<String> {
    let maker = maker?;
    (!is_gigabyte(maker)).then(|| format!("not a Gigabyte board (its maker is {maker})"))
}

/// Behind [`SUPPORTED`], once more: only the lighting collection of the five
/// products, never ITE's update mode or another collection or product (section 2),
/// whatever entry or device rule matched.
fn admit(vid: u16, pid: u16, usage_page: u16, usage: u16) -> Result<Chip, String> {
    let ids = format!("{vid:04x}:{pid:04x}");
    if (vid, pid) == (layout::ITE, layout::UPDATE_MODE) {
        return Err(format!(
            "{ids} is ITE's update mode, which Candela never opens"
        ));
    }
    let chip = Chip::of(vid, pid)
        .ok_or_else(|| format!("{ids} isn't an RGB Fusion 2.0 controller Candela knows"))?;
    if (usage_page, usage) != (layout::PAGE_VENDOR, layout::USAGE_LIGHTING) {
        return Err(format!(
            "{ids}: collection {usage_page:04X}:{usage:04X} isn't the lighting collection \
             FF89:00CC"
        ));
    }
    Ok(chip)
}

/// Opens one matched HID collection. Nothing but the identification goes out until
/// its block checks out (section 7.1).
pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, _entry: &'static SupportedDevice) -> Opened {
    let chip = match admit(
        info.vendor_id(),
        info.product_id(),
        info.usage_page(),
        info.usage(),
    ) {
        Ok(chip) => chip,
        Err(why) => return (Err(why), Vec::new()),
    };
    let meta = Meta {
        id: hid_util::device_id(DRIVER, info),
        location: info.path().to_string_lossy().into_owned(),
        // The GC-USB module sits on any board.
        board: (chip != Chip::GcUsb).then(board_name).flatten(),
    };
    match open_admitted(chip, board_maker, || hid_util::open_device(api, info), meta, Timing::REAL) {
        Ok(dev) => {
            let notes = dev.open_notes();
            // Parts on the ARGB headers and strips: the shared channel setup, each
            // output's LED count set by `set_zone_size` with its limit (nothing
            // else is sent).
            (Ok(WithParts::wrap(Box::new(dev), Ports::resizable())), notes)
        }
        Err(e) => (Err(e), Vec::new()),
    }
}

/// [`open`] once the ids are admitted: the board's maker first (for the ITE ids,
/// from `read_maker`), then the device (`open_io`), then its identification. On a
/// board of another maker the device isn't opened and nothing is sent to it.
fn open_admitted<I: HidIo>(
    chip: Chip,
    read_maker: impl FnOnce() -> Option<String>,
    open_io: impl FnOnce() -> Result<I, String>,
    meta: Meta,
    timing: Timing,
) -> Result<Fusion<I>, String> {
    if let Some(why) = not_gigabyte(maker_for(chip, read_maker).as_deref()) {
        return Err(why);
    }
    let io = open_io()?;
    Fusion::connect(io, chip, meta, timing).map_err(|e| e.to_string())
}
