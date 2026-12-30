//! The card maker's own modes, such as ASUS GPU Tweak III's Default and OC
//! modes, as values Candela can set, for the cards whose values are known.
//!
//! A mode is a set of values for settings Candela already changes: the power
//! limit, the core and memory clock offsets, and no core clock limit (a limit
//! left by the automatic tuning would hold the card below the mode's clocks). The website applies a mode like
//! any other change, through `PUT /api/gpu/{id}`: the same checks against the
//! card's own limits, the crash marker and the 15-second "Keep these values?"
//! trial. Nothing is stored here, and nothing is written by this module.
//!
//! [`TABLE`] holds only numbers the card maker published, each mode with where
//! its numbers come from. A card or mode whose values aren't public isn't listed:
//! no value is guessed. Cards are recognised by their PCI subsystem ids.

use crate::model::{GpuReading, Pci, Setting};
use serde::Serialize;
use std::collections::BTreeMap;

/// How a mode states a value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Amount {
    /// A clock offset in MHz, as Candela counts it.
    Mhz(f64),
    /// The power limit in percent of the card's default (GPU Tweak III's "Power
    /// Target").
    PercentOfDefault(f64),
    /// No limit ([`crate::NO_LIMIT`], `null` to the website). Left out on a card
    /// that doesn't take one; the mode stays.
    NoLimit,
}

/// One mode of one card.
#[derive(Clone, Copy, Debug)]
pub struct ModeDef {
    /// `default`, `oc`, `silent`.
    pub id: &'static str,
    pub name: &'static str,
    pub values: &'static [(Setting, Amount)],
    /// What the mode does, in the maker's terms.
    pub about: &'static str,
    /// Where the numbers come from.
    pub source: &'static str,
}

/// The modes of one card model.
#[derive(Clone, Copy, Debug)]
pub struct CardDef {
    pub subsystem_vendor: u16,
    pub subsystem_device: u16,
    pub card: &'static str,
    pub modes: &'static [ModeDef],
}

const ASUS: u16 = 0x1043;

/// ASUS's specifications for the ROG-ASTRAL-RTX5090-O32G-GAMING (subsystem
/// 1043:89E3), on rog.asus.com: "OC mode: 2610 MHz, Default mode: 2580 MHz"
/// (boost clock). That is +30 MHz core clock, with memory clock and power target
/// unchanged. Silent mode isn't listed: ASUS gives no values for it on RTX 50 cards.
const ASTRAL_5090_OC_SPEC: &str = "ASUS's specifications for the ROG Astral RTX 5090 OC (ROG-ASTRAL-RTX5090-O32G-GAMING) on rog.asus.com: boost clock 2580 MHz in Default mode, 2610 MHz in OC mode. OC mode is +30 MHz core clock, with memory clock and power target unchanged.";

/// The cards and modes with published values.
pub const TABLE: &[CardDef] = &[CardDef {
    subsystem_vendor: ASUS,
    subsystem_device: 0x89E3,
    card: "ASUS ROG Astral RTX 5090 OC",
    modes: &[
        ModeDef {
            id: "default",
            name: "Default mode",
            values: &[
                (Setting::PowerLimit, Amount::PercentOfDefault(100.0)),
                (Setting::CoreOffset, Amount::Mhz(0.0)),
                (Setting::MemOffset, Amount::Mhz(0.0)),
                (Setting::CoreClockMax, Amount::NoLimit),
            ],
            about: "The card's own values: no clock offsets and power target 100 %. Boost clock 2580 MHz.",
            source: ASTRAL_5090_OC_SPEC,
        },
        ModeDef {
            id: "oc",
            name: "OC mode",
            values: &[
                (Setting::PowerLimit, Amount::PercentOfDefault(100.0)),
                (Setting::CoreOffset, Amount::Mhz(30.0)),
                (Setting::MemOffset, Amount::Mhz(0.0)),
                (Setting::CoreClockMax, Amount::NoLimit),
            ],
            about: "Boost clock 2610 MHz: the core clock 30 MHz above Default mode. Memory clock and power target as in Default mode.",
            source: ASTRAL_5090_OC_SPEC,
        },
    ],
}];

/// A mode as the website gets it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CardMode {
    pub id: &'static str,
    pub name: &'static str,
    /// The card model the values are for.
    pub card: &'static str,
    /// The `PUT /api/gpu/{id}` fields the mode sets, in this card's units;
    /// `null`: no limit.
    pub values: BTreeMap<&'static str, Option<f64>>,
    pub about: &'static str,
    pub source: &'static str,
}

/// The model's modes, if its values are known.
pub fn find(pci: &Pci) -> Option<&'static CardDef> {
    TABLE.iter().find(|c| {
        c.subsystem_vendor == pci.subsystem_vendor && c.subsystem_device == pci.subsystem_device
    })
}

/// The modes for `gpu`, in the units its reading states. A mode whose values
/// can't be stated for this reading (the driver doesn't report the default power
/// limit) is left out.
pub fn for_reading(gpu: &GpuReading) -> Vec<CardMode> {
    let Some(def) = gpu.pci.as_ref().and_then(find) else {
        return Vec::new();
    };
    def.modes
        .iter()
        .filter_map(|m| {
            let mut values = BTreeMap::new();
            for &(setting, amount) in m.values {
                let value = match amount {
                    Amount::Mhz(v) => Some(v),
                    Amount::PercentOfDefault(pct) => {
                        let default = gpu.control(setting)?.range()?.default?;
                        // Whole watts, as the page sets them.
                        Some((default * pct / 100.0).round())
                    }
                    Amount::NoLimit => {
                        let takes = gpu.takes_no_limit(setting)
                            && gpu.control(setting).and_then(crate::model::Control::range).is_some();
                        if !takes {
                            continue;
                        }
                        None
                    }
                };
                values.insert(gpu.field(setting), value);
            }
            Some(CardMode {
                id: m.id,
                name: m.name,
                card: def.card,
                values,
                about: m.about,
                source: m.source,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::FakeGpu;

    pub(crate) const ASTRAL_OC: Pci = Pci {
        bus: 1,
        device: 0,
        function: 0,
        vendor: 0x10DE,
        device_id: 0x2B85,
        subsystem_vendor: ASUS,
        subsystem_device: 0x89E3,
    };

    #[test]
    fn modes_of_a_known_card_in_its_units() {
        let mut gpu = FakeGpu::nvidia("nvml:GPU-1", "NVIDIA GeForce RTX 5090");
        gpu.pci = Some(ASTRAL_OC);
        let modes = for_reading(&gpu.reading());
        let ids: Vec<&str> = modes.iter().map(|m| m.id).collect();
        assert_eq!(ids, ["default", "oc"]);
        // The fake's default power limit is 575 W.
        let oc = &modes[1];
        assert_eq!(oc.card, "ASUS ROG Astral RTX 5090 OC");
        assert_eq!(
            oc.values,
            BTreeMap::from([
                ("core_clock_max_mhz", None),
                ("core_offset_mhz", Some(30.0)),
                ("mem_offset_mhz", Some(0.0)),
                ("power_limit_w", Some(575.0)),
            ])
        );
        assert!(oc.source.contains("2610 MHz"));
    }

    #[test]
    fn both_modes_take_the_clock_limit_off_where_the_card_has_one() {
        let mut gpu = FakeGpu::nvidia("nvml:GPU-1", "NVIDIA GeForce RTX 5090");
        gpu.pci = Some(ASTRAL_OC);
        for m in for_reading(&gpu.reading()) {
            assert_eq!(m.values.get("core_clock_max_mhz"), Some(&None), "{}", m.id);
        }
        let json = serde_json::to_value(&for_reading(&gpu.reading())[0]).unwrap();
        assert_eq!(json["values"]["core_clock_max_mhz"], serde_json::Value::Null);
        // A card without that setting keeps its modes, without it.
        gpu.extra.retain(|(s, _, _)| *s != Setting::CoreClockMax);
        let modes = for_reading(&gpu.reading());
        assert_eq!(modes.len(), 2);
        assert!(modes.iter().all(|m| !m.values.contains_key("core_clock_max_mhz")));
    }

    #[test]
    fn unknown_cards_and_unstated_defaults_have_none() {
        let mut gpu = FakeGpu::nvidia("nvml:GPU-1", "NVIDIA GeForce RTX 5090");
        assert!(for_reading(&gpu.reading()).is_empty(), "no PCI ids");
        gpu.pci = Some(Pci {
            subsystem_device: 0x89E4,
            ..ASTRAL_OC
        });
        assert!(for_reading(&gpu.reading()).is_empty(), "values not public");
        gpu.pci = Some(ASTRAL_OC);
        gpu.power.no_default = true;
        assert!(for_reading(&gpu.reading()).is_empty());
    }

    #[test]
    fn every_mode_names_its_source() {
        for card in TABLE {
            for m in card.modes {
                assert!(!m.source.is_empty() && !m.about.is_empty(), "{}", m.name);
                assert!(!m.values.is_empty());
            }
        }
    }
}
