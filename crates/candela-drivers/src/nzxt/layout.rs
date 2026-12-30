//! The LEDs (sections 4 and 9): a device's zones, and which LEDs of a frame go to
//! which of its messages. Zones are in frame order: each target's zones together,
//! in chain order.

use super::models::{self, KRAKEN_LOGO, KRAKEN_RING};
use super::variant_a;
use super::variant_c::{self, Strand};
use super::variant_de::{self, MAX_LEDS, SLOTS};
use candela_core::{Rgb, ZoneInfo, ZoneLayout};

/// Where a frame's LEDs go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    /// A's one frame: the logo, then the ring.
    LogoRing,
    /// C's chain, in two halves.
    Chain,
    /// One per-LED channel (BX, BZ, D, the 2024 Elite, and the 2024 Plus's
    /// `26 14`), by its mask.
    Channel(u8),
}

/// One zone, and the target its LEDs go to (an index into [`Lights::targets`]).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Zone {
    pub info: ZoneInfo,
    pub target: usize,
}

/// A device's lighting.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Lights {
    pub targets: Vec<Target>,
    pub zones: Vec<Zone>,
    /// What the user should know about it.
    pub notes: Vec<String>,
}

impl Lights {
    pub(crate) fn infos(&self) -> Vec<ZoneInfo> {
        self.zones.iter().map(|z| z.info.clone()).collect()
    }

    /// LEDs of target `t`.
    fn leds_of(&self, t: usize) -> usize {
        self.zones
            .iter()
            .filter(|z| z.target == t)
            .map(|z| z.info.led_count)
            .sum()
    }

    /// Each target with its LEDs out of a whole frame (`colors` holds every
    /// zone's LEDs, in zone order).
    pub(crate) fn split<'a>(&self, colors: &'a [Rgb]) -> Vec<(Target, &'a [Rgb])> {
        let mut at = 0;
        self.targets
            .iter()
            .enumerate()
            .map(|(t, &target)| {
                let n = self.leds_of(t);
                let end = (at + n).min(colors.len());
                let part = &colors[at.min(end)..end];
                at += n;
                (target, part)
            })
            .collect()
    }

    /// Sets the LED count of a resizable zone; its channel keeps to its limit.
    pub(crate) fn resize(&mut self, zone: usize, leds: usize) -> Result<(), String> {
        let z = self
            .zones
            .get(zone)
            .ok_or_else(|| format!("no zone {zone}"))?;
        let Some([min, max]) = z.info.resizable else {
            return Err(format!("{} has a fixed number of LEDs", z.info.name));
        };
        if !(min..=max).contains(&leds) {
            return Err(format!("{}: {min} to {max} LEDs", z.info.name));
        }
        let others = self.leds_of(z.target) - z.info.led_count;
        if others + leds > MAX_LEDS {
            return Err(format!(
                "{}: its channel takes {MAX_LEDS} LEDs, and {others} are taken",
                z.info.name
            ));
        }
        self.zones[zone].info.led_count = leds;
        Ok(())
    }
}

/// A's logo and ring: one frame, the logo first (section 9).
pub(crate) fn logo_ring() -> Lights {
    Lights {
        targets: vec![Target::LogoRing],
        zones: vec![
            Zone {
                info: ZoneInfo::new("Logo", 1, ZoneLayout::Single),
                target: 0,
            },
            Zone {
                info: ZoneInfo::new("Ring", variant_a::RING, ZoneLayout::Ring),
                target: 0,
            },
        ],
        notes: Vec::new(),
    }
}

/// C's chain, from the status (bytes 16 and 17): one zone per HUE+ strip or Aer
/// RGB fan. Without a status, or with a type the description doesn't name, one
/// zone whose LED count the user sets.
pub(crate) fn chain(found: Option<(Strand, u8)>) -> Lights {
    let mut lights = Lights {
        targets: vec![Target::Chain],
        ..Lights::default()
    };
    let Some((strand, count)) = found else {
        lights.zones.push(Zone {
            info: unknown_zone("LED channel", 0, variant_c::MAX_LEDS),
            target: 0,
        });
        lights.notes.push(
            "The controller didn't report what is on its LED channel: set the number of LEDs in \
             LED layout."
                .into(),
        );
        return lights;
    };
    let Some((each, most)) = strand.size() else {
        lights.zones.push(Zone {
            info: unknown_zone(strand.name(), 0, variant_c::MAX_LEDS),
            target: 0,
        });
        lights.notes.push(
            "The controller reported a kind of accessory Candela doesn't know: set the number of \
             LEDs in LED layout."
                .into(),
        );
        return lights;
    };
    let n = usize::from(count);
    if n > most {
        lights.notes.push(format!(
            "The controller reported {n} accessories; its channel takes {most}, so Candela lights \
             {most}."
        ));
    }
    let name = match strand {
        Strand::HuePlus => "HUE+ strip",
        _ => "Aer RGB fan",
    };
    for k in 1..=n.min(most) {
        lights.zones.push(Zone {
            info: ZoneInfo::new(format!("{name} {k}"), each, ZoneLayout::Linear),
            target: 0,
        });
    }
    if lights.zones.is_empty() {
        lights.targets.clear();
        lights
            .notes
            .push("Nothing is plugged into its LED channel.".into());
    }
    lights
}

/// A zone whose LED count the user sets, `leds` to start with, at most `max`.
fn unknown_zone(name: impl Into<String>, leds: usize, max: usize) -> ZoneInfo {
    ZoneInfo::new(name, leds, ZoneLayout::Linear).resizable(0, max)
}

/// Per-LED channels (D, BZ), from the `21 03` reply:
/// one zone per accessory, in chain order from slot 0, at most `max` channels and
/// 40 LEDs on each. Channels with nothing plugged in have no zones.
pub(crate) fn channels(accessories: &[[u8; SLOTS]], max: u8) -> Lights {
    let mut lights = Lights::default();
    for (c, ids) in accessories.iter().take(usize::from(max)).enumerate() {
        add_channel(&mut lights, c, ids, &format!("Channel {}", c + 1));
    }
    lights
}

/// An NZXT motherboard's controller (part 2, section 2.5): as [`channels`], but a
/// channel that reports nothing is a port of up to 40 LEDs that the user sizes, as a
/// plain ARGB strip on a 5 V header reports nothing (question 26); nothing goes to it
/// before it has LEDs. Where the reply has another number of channels than `max`,
/// the smaller one counts, and the user is told (question 25).
pub(crate) fn board(accessories: &[[u8; SLOTS]], max: u8) -> Lights {
    let mut lights = Lights::default();
    let mut empty = false;
    for (c, ids) in accessories.iter().take(usize::from(max)).enumerate() {
        let label = format!("Channel {}", c + 1);
        if ids.iter().any(|&id| id != 0) {
            add_channel(&mut lights, c, ids, &label);
            continue;
        }
        lights.zones.push(Zone {
            info: unknown_zone(label, 0, MAX_LEDS),
            target: lights.targets.len(),
        });
        lights.targets.push(Target::Channel(variant_de::mask(c)));
        empty = true;
    }
    let reported = accessories.len();
    if reported != usize::from(max) {
        lights.notes.push(format!(
            "It reports {reported} lighting channels, not {max}: Candela uses {}.",
            reported.min(usize::from(max))
        ));
    }
    if empty {
        lights.notes.push(
            "A channel that reports nothing may hold a plain ARGB strip: set its LEDs in LED \
             layout."
                .into(),
        );
    }
    lights
}

/// BZ: the RGB connector, its one per-LED channel.
pub(crate) fn connector(accessories: &[[u8; SLOTS]]) -> Lights {
    let mut lights = Lights::default();
    if let Some(ids) = accessories.first() {
        add_channel(&mut lights, 0, ids, "RGB connector");
    }
    lights
}

/// Channel `c`'s accessories as zones named after `label`.
fn add_channel(lights: &mut Lights, c: usize, ids: &[u8; SLOTS], label: &str) {
    let present: Vec<u8> = ids.iter().copied().filter(|&id| id != 0).collect();
    if present.is_empty() {
        return;
    }
    let t = lights.targets.len();
    lights.targets.push(Target::Channel(variant_de::mask(c)));
    let known: usize = present
        .iter()
        .filter_map(|&id| models::find_accessory(id).and_then(|a| a.leds))
        .map(usize::from)
        .sum();
    let mut left = MAX_LEDS;
    for (k, &id) in present.iter().enumerate() {
        let accessory = models::find_accessory(id);
        let what = accessory.map_or_else(|| format!("accessory {id:02X}"), |a| a.name.to_string());
        let name = if present.len() > 1 {
            format!("{label}, {what} {}", k + 1)
        } else {
            format!("{label}, {what}")
        };
        // An Ultra RGB fan's track, hubs and lines are zones of their own.
        if let Some(parts) = models::ultra_parts(id)
            && parts.iter().map(|p| p.1).sum::<usize>() <= left
        {
            for &(part, leds) in parts {
                left -= leds;
                lights.zones.push(Zone {
                    info: ZoneInfo::new(format!("{name}, {part}"), leds, ZoneLayout::Linear),
                    target: t,
                });
            }
            continue;
        }
        let info = match accessory.and_then(|a| a.leds).map(usize::from) {
            Some(leds) => {
                if accessory.is_some_and(|a| a.guessed) {
                    lights.notes.push(format!(
                        "{name}: its {leds} LEDs are a guess; tell us if they don't match."
                    ));
                }
                if leds > left {
                    lights.notes.push(format!(
                        "{label} reports more than {MAX_LEDS} LEDs; Candela lights the first \
                         {MAX_LEDS}."
                    ));
                }
                let leds = leds.min(left);
                left -= leds;
                ZoneInfo::new(name, leds, ZoneLayout::Linear)
            }
            None => {
                lights.notes.push(format!(
                    "{name}: Candela doesn't know how many LEDs it has; set them in LED layout."
                ));
                unknown_zone(name, 0, MAX_LEDS.saturating_sub(known))
            }
        };
        lights.zones.push(Zone { info, target: t });
    }
}

/// BX: the RGB connector on channel 1, the ring on channel 2 and the logo on
/// channel 3. When the reply doesn't put the ring and the logo there, as LC also
/// refuses to go on, nothing is lit.
pub(crate) fn kraken_x(accessories: &[[u8; SLOTS]]) -> Lights {
    let fixed = |c: usize, id: u8| accessories.get(c).is_some_and(|ids| ids[0] == id);
    if !(fixed(1, KRAKEN_RING) && fixed(2, KRAKEN_LOGO)) {
        return Lights {
            notes: vec![
                "Its accessory reply didn't show the ring and the logo where this cooler has them, \
                 so Candela leaves its lighting alone."
                    .into(),
            ],
            ..Lights::default()
        };
    }
    let mut lights = Lights::default();
    if let Some(connector) = accessories.first() {
        add_channel(&mut lights, 0, connector, "RGB connector");
    }
    for (c, name, leds, layout) in [
        (1, "Ring", variant_a::RING, ZoneLayout::Ring),
        (2, "Logo", 1, ZoneLayout::Single),
    ] {
        lights.zones.push(Zone {
            info: ZoneInfo::new(name, leds, layout),
            target: lights.targets.len(),
        });
        lights.targets.push(Target::Channel(variant_de::mask(c)));
    }
    lights
}

/// Accessory ids of part 2, section 9: the 2024 Elite's ring and the 2024 Plus's
/// three fans.
const ELITE_RING: u8 = 0x1E;
const PLUS_FANS: u8 = 0x2A;
/// The ring's LEDs, and each of the 2024 Plus's fans' (part 2, section 9).
const RING_LEDS: usize = 24;
const PLUS_FAN_LEDS: usize = 8;
const PLUS_FAN_COUNT: usize = 3;

/// The Kraken 2024 Elite (part 2, sections 4.5 and 9): its ring of 24 LEDs on
/// channel 1 (LED 0 at about 5 o'clock, then clockwise †), and on channel 2 its RGB
/// header with the HUE 2 accessories of the `21 03` reply, in chain order. The ring
/// is part of the cooler, so it is lit even when the reply doesn't come or lists
/// nothing on channel 1; where the reply puts something else there, the reply is
/// followed. Without a reply the header is left alone.
pub(crate) fn elite_2024(accessories: Option<&[[u8; SLOTS]]>) -> Lights {
    let mut lights = Lights::default();
    let ring = accessories.and_then(|a| a.first());
    let listed: Vec<u8> = ring
        .map(|ids| ids.iter().copied().filter(|&id| id != 0).collect())
        .unwrap_or_default();
    if listed.is_empty() || listed == [ELITE_RING] {
        lights.zones.push(Zone {
            info: ZoneInfo::new("Ring", RING_LEDS, ZoneLayout::Ring),
            target: 0,
        });
        lights.targets.push(Target::Channel(variant_de::mask(0)));
    } else if let Some(ids) = ring {
        add_channel(&mut lights, 0, ids, "Channel 1");
    }
    match accessories.and_then(|a| a.get(1)) {
        Some(ids) => add_channel(&mut lights, 1, ids, "RGB header"),
        None if accessories.is_none() => lights.notes.push(
            "It didn't say what is plugged into its RGB header, so Candela lights only its ring."
                .into(),
        ),
        None => {}
    }
    lights
}

/// The Kraken 2024 Plus (part 2, sections 4.5 and 9): one channel, its three
/// radiator fans of 8 LEDs each (LEDs 0–7 the first fan, 8–15 the second, 16–23
/// the third). It may list nothing for them, or not answer: then, as OR does, its
/// three fans are assumed. Where the reply lists something else, it is followed.
pub(crate) fn plus_2024(accessories: Option<&[[u8; SLOTS]]>) -> Lights {
    let mut lights = Lights::default();
    let first = accessories.and_then(|a| a.first());
    let listed: Vec<u8> = first
        .map(|ids| ids.iter().copied().filter(|&id| id != 0).collect())
        .unwrap_or_default();
    if listed.is_empty() || listed == [PLUS_FANS] {
        for k in 1..=PLUS_FAN_COUNT {
            lights.zones.push(Zone {
                info: ZoneInfo::new(format!("Fan {k}"), PLUS_FAN_LEDS, ZoneLayout::Linear),
                target: 0,
            });
        }
        lights.targets.push(Target::Channel(variant_de::mask(0)));
    } else if let Some(ids) = first {
        add_channel(&mut lights, 0, ids, "Channel 1");
    }
    lights
}
