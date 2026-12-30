//! The LINK devices Candela knows, by the type and model the hub reports
//! (research note `corsair-icue-link.md`, §4.2: OpenLinkHub, OpenRGB and
//! FanControl.CorsairLink agree on these unless marked). The layouts that draw and
//! light them are components ([`candela_core::products::icue_link`]); this table
//! says what each device is, how many LEDs it takes in the colour stream and
//! whether its speed is set.
//!
//! Only the models the public drivers list have their own entries (section 14, item
//! 15 of `docs/protocols/corsair-icue-link.md`). Any other model of a type gets its
//! type's catch-all: nobody knows its LEDs. A fan or pump type keeps a fan's or a
//! pump's speed (the lead's decision: while Candela holds the hub in software mode, a
//! fan or pump that gets no speed may run slow or stop, and the speed write is the
//! hub's own message, the same for every model of a type). Any other type's unlisted
//! models get no speed.

use candela_core::products::icue_link::types;

/// What a device is, for its fan channel, its temperature's name and the hub's kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Fan,
    /// An AIO's pump head or a custom loop's pump.
    Pump,
    /// A water block.
    Block,
    /// Lighting only (strips, case lighting, a GPU block's lights).
    Lighting,
    /// A screen module (its picture goes over its own USB cable).
    Screen,
    /// A power supply: nothing goes to its address.
    Psu,
    /// A controller with devices of its own behind it: only its ARGB ports are lit.
    Controller,
    Unknown,
}

/// How many LEDs a device takes in the colour stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leds {
    /// Always this many (0: none).
    Fixed(u16),
    /// As many as hang on it, set in the hub's LED layout (a LINK adapter's strips).
    Adapter,
    /// As many as it says itself (type `1A`).
    Described,
    /// As many as the hub measured on its channel (a COMMANDER DUO's ports).
    Measured,
    /// Not known: only a layout of the user's can say.
    Unknown,
}

/// Whether and how a device's speed is set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    None,
    Fan,
    /// Percent only, never below the pump floor.
    Pump,
    /// A power supply's fan: by Candela alone, on its own temperature, never below
    /// half speed (section 14, item 14 of the description). Not a fan channel.
    Psu,
}

/// One known device type (and model).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Known {
    pub kind: u8,
    /// `None`: every model the table doesn't list on its own, which no public driver
    /// knows.
    pub model: Option<u8>,
    pub name: &'static str,
    pub role: Role,
    pub leds: Leds,
    pub control: Control,
    /// Made in 120 and 140 mm, which the hub doesn't tell apart: the layout chosen
    /// for the device names it.
    pub sized: bool,
}

const fn known(kind: u8, model: Option<u8>, name: &'static str, role: Role, leds: Leds, control: Control) -> Known {
    Known {
        kind,
        model,
        name,
        role,
        leds,
        control,
        sized: false,
    }
}

const fn fan(kind: u8, name: &'static str, leds: u16) -> Known {
    Known {
        sized: true,
        ..known(kind, Some(0), name, Role::Fan, Leds::Fixed(leds), Control::Fan)
    }
}

/// A type's other models: nobody knows their LEDs.
const fn other_models(kind: u8, name: &'static str, role: Role, control: Control) -> Known {
    known(kind, None, name, role, Leds::Unknown, control)
}

const fn aio(kind: u8, model: Option<u8>, name: &'static str) -> Known {
    known(kind, model, name, Role::Pump, Leds::Fixed(20), Control::Pump)
}

/// Every device type Candela knows.
pub const KNOWN: &[Known] = &[
    fan(types::QX_RGB, "QX RGB", 34),
    other_models(types::QX_RGB, "QX RGB", Role::Fan, Control::Fan),
    fan(types::LX_RGB, "LX RGB", 18),
    other_models(types::LX_RGB, "LX RGB", Role::Fan, Control::Fan),
    fan(types::RX_RGB_MAX, "RX RGB MAX", 8),
    other_models(types::RX_RGB_MAX, "RX RGB MAX", Role::Fan, Control::Fan),
    fan(0x04, "RX MAX", 0),
    other_models(0x04, "RX MAX", Role::Fan, Control::Fan),
    fan(types::RX_RGB, "RX RGB", 8),
    other_models(types::RX_RGB, "RX RGB", Role::Fan, Control::Fan),
    fan(0x13, "RX", 0),
    other_models(0x13, "RX", Role::Fan, Control::Fan),
    known(types::ADAPTER, Some(0), "LINK adapter", Role::Lighting, Leds::Adapter, Control::None),
    known(types::ADAPTER, Some(1), "9000D RGB AIRFLOW lighting", Role::Lighting, Leds::Fixed(22), Control::None),
    // 204 from OpenLinkHub's preset and a capture; OpenRGB says 160.
    known(types::ADAPTER, Some(2), "5000T RGB lighting", Role::Lighting, Leds::Fixed(204), Control::None),
    other_models(types::ADAPTER, "LINK adapter", Role::Lighting, Control::None),
    known(types::LCD_MODULE, Some(0), "LCD screen module", Role::Screen, Leds::Fixed(24), Control::None),
    other_models(types::LCD_MODULE, "LCD screen module", Role::Screen, Control::None),
    aio(types::AIO, Some(0), "H100i pump head"),
    aio(types::AIO, Some(1), "H115i pump head"),
    aio(types::AIO, Some(2), "H150i pump head"),
    aio(types::AIO, Some(3), "H170i pump head"),
    aio(types::AIO, Some(4), "H100i pump head (white)"),
    aio(types::AIO, Some(5), "H150i pump head (white)"),
    other_models(types::AIO, "LINK AIO pump head", Role::Pump, Control::Pump),
    known(types::XC7, Some(0), "XC7 RGB ELITE", Role::Block, Leds::Fixed(24), Control::None),
    known(types::XC7, Some(1), "XC7 RGB ELITE", Role::Block, Leds::Fixed(24), Control::None),
    other_models(types::XC7, "XC7 RGB ELITE", Role::Block, Control::None),
    // The sources disagree on its LEDs (22, 18 or 0).
    known(0x0A, Some(0), "XG3 HYBRID", Role::Fan, Leds::Unknown, Control::Fan),
    other_models(0x0A, "XG3 HYBRID", Role::Fan, Control::Fan),
    // Their fan follows their own temperature; nothing goes to their address.
    known(0x0B, Some(0), "HX1000i", Role::Psu, Leds::Fixed(0), Control::Psu),
    known(0x0B, Some(1), "HX1200i", Role::Psu, Leds::Fixed(0), Control::Psu),
    known(0x0B, Some(2), "HX1500i", Role::Psu, Leds::Fixed(0), Control::Psu),
    other_models(0x0B, "HXi power supply", Role::Psu, Control::None),
    known(types::XD5, Some(0), "XD5 RGB ELITE", Role::Pump, Leds::Fixed(22), Control::Pump),
    known(types::XD5, Some(1), "XD5 RGB ELITE", Role::Pump, Leds::Fixed(22), Control::Pump),
    other_models(types::XD5, "XD5 RGB ELITE", Role::Pump, Control::Pump),
    known(types::XG7, Some(0), "XG7 RGB", Role::Lighting, Leds::Fixed(16), Control::None),
    other_models(types::XG7, "XG7 RGB", Role::Lighting, Control::None),
    // The XD5 ELITE LCD's screen, listed after the XD5; its LEDs are the XD5's.
    known(0x0E, Some(0), "XD5 RGB ELITE LCD", Role::Screen, Leds::Fixed(0), Control::None),
    other_models(0x0E, "XD5 RGB ELITE LCD", Role::Screen, Control::None),
    known(0x10, Some(0), "VRM fan", Role::Fan, Leds::Fixed(0), Control::Fan),
    other_models(0x10, "VRM fan", Role::Fan, Control::Fan),
    aio(types::TITAN, Some(0), "TITAN 240 pump head"),
    aio(types::TITAN, Some(1), "TITAN 280 pump head"),
    aio(types::TITAN, Some(2), "TITAN 360 pump head"),
    aio(types::TITAN, Some(3), "TITAN 420 pump head"),
    aio(types::TITAN, Some(4), "TITAN 240 pump head (white)"),
    aio(types::TITAN, Some(5), "TITAN 360 pump head (white)"),
    other_models(types::TITAN, "TITAN pump head", Role::Pump, Control::Pump),
    // The sources disagree on its LEDs (0 or 32).
    known(0x14, Some(0), "ORIGIN OA", Role::Lighting, Leds::Unknown, Control::None),
    other_models(0x14, "ORIGIN OA", Role::Lighting, Control::None),
    known(types::XD6, Some(0), "XD6 RGB ELITE", Role::Pump, Leds::Fixed(22), Control::Pump),
    known(types::XD6, Some(1), "XD6 RGB ELITE", Role::Pump, Leds::Fixed(22), Control::Pump),
    other_models(types::XD6, "XD6 RGB ELITE", Role::Pump, Control::Pump),
    // They name themselves; these names are for lists.
    known(types::SELF_DESCRIBED, Some(0), "RX II and newer fans", Role::Fan, Leds::Described, Control::Fan),
    known(types::SELF_DESCRIBED, Some(1), "TITAN II and newer pump heads", Role::Pump, Leds::Described, Control::Pump),
    known(types::SELF_DESCRIBED, Some(8), "5″ LCD screen module", Role::Screen, Leds::Described, Control::Fan),
    other_models(types::SELF_DESCRIBED, "newer LINK device", Role::Unknown, Control::None),
    // Its LEDs are whatever hangs on its two ports, each a channel of the hub; the hub
    // runs the fans on its headers (section 14, item 11 of the description).
    known(types::COMMANDER_DUO, Some(0), "COMMANDER DUO", Role::Controller, Leds::Measured, Control::Fan),
    other_models(types::COMMANDER_DUO, "COMMANDER DUO", Role::Controller, Control::None),
    // No public driver knows it: nothing goes to its address, and its LEDs count as
    // unknown (section 14, item 13 of the description).
    known(types::CRYSTAL, Some(0), "HX1000i SHIFT CRYSTAL", Role::Psu, Leds::Unknown, Control::None),
    other_models(types::CRYSTAL, "HXi SHIFT CRYSTAL", Role::Psu, Control::None),
];

/// What the table knows of a device: its own model's entry, else its type's.
pub fn lookup(kind: u8, model: u8) -> Option<&'static Known> {
    KNOWN
        .iter()
        .find(|k| k.kind == kind && k.model == Some(model))
        .or_else(|| KNOWN.iter().find(|k| k.kind == kind && k.model.is_none()))
}

/// A device's name: the table's, or its type and model.
pub fn name(kind: u8, model: u8) -> String {
    lookup(kind, model).map_or_else(
        || format!("LINK device (type {kind}, model {model})"),
        |k| k.name.to_string(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn models_find_their_own_entry_then_their_types() {
        assert_eq!(lookup(0x07, 2).unwrap().name, "H150i pump head");
        assert_eq!(lookup(0x07, 9).unwrap().name, "LINK AIO pump head");
        assert_eq!(lookup(0x01, 0).unwrap().leds, Leds::Fixed(34));
        assert_eq!(lookup(0x05, 0).unwrap().leds, Leds::Adapter);
        assert_eq!(lookup(0x05, 7).unwrap().leds, Leds::Unknown);
        assert!(lookup(0x42, 0).is_none());
        assert_eq!(name(0x42, 3), "LINK device (type 66, model 3)");
        // Every type and model appears once.
        for (i, k) in KNOWN.iter().enumerate() {
            assert!(KNOWN[..i].iter().all(|o| (o.kind, o.model) != (k.kind, k.model)), "{}", k.name);
        }
    }

    /// Section 14, item 15: only the models the public drivers list (it was every
    /// model of a type, a self-describing one lit from its description).
    #[test]
    fn models_no_public_driver_lists_have_unknown_leds() {
        let listed: &[(u8, &[u8])] = &[
            (0x05, &[0, 1, 2]),
            (0x07, &[0, 1, 2, 3, 4, 5]),
            (0x11, &[0, 1, 2, 3, 4, 5]),
            (0x09, &[0, 1]),
            (0x0C, &[0, 1]),
            (0x19, &[0, 1]),
            (0x0B, &[0, 1, 2]),
            (0x1A, &[0, 1, 8]),
        ];
        let types: std::collections::BTreeSet<u8> = KNOWN.iter().map(|k| k.kind).collect();
        for kind in types {
            let models = listed.iter().find(|(t, _)| *t == kind).map_or(&[0u8][..], |(_, m)| m);
            for model in 0..=255u8 {
                let k = lookup(kind, model).unwrap();
                if models.contains(&model) {
                    assert_eq!(k.model, Some(model), "{kind:02x}:{model}");
                    continue;
                }
                assert_eq!((k.model, k.leds), (None, Leds::Unknown), "{kind:02x}:{model}");
                // A pump type keeps the pump's speed, a fan type the fan's (the lead's
                // decision); nothing else gets one.
                let pump = [0x07, 0x0C, 0x11, 0x19].contains(&kind);
                let fan = [0x01, 0x02, 0x03, 0x04, 0x0A, 0x0F, 0x10, 0x13].contains(&kind);
                let want = match (pump, fan) {
                    (true, _) => Control::Pump,
                    (_, true) => Control::Fan,
                    _ => Control::None,
                };
                assert_eq!(k.control, want, "{kind:02x}:{model}");
            }
        }
        assert_eq!(lookup(0x01, 3).unwrap().leds, Leds::Unknown, "a QX model nobody lists");
        assert_eq!(lookup(0x01, 3).unwrap().control, Control::Fan, "it keeps a fan's speed");
        assert_eq!(lookup(0x1A, 5).unwrap().leds, Leds::Unknown, "not lit from its description");
        // These still get nothing: the power supply type's, the self-describing type's
        // and the DUO's other models.
        for (kind, model) in [(0x0B, 3), (0x1A, 5), (types::COMMANDER_DUO, 1)] {
            assert_eq!(lookup(kind, model).unwrap().control, Control::None, "{kind:02x}:{model}");
        }
    }

    #[test]
    fn pumps_are_controlled_as_pumps_and_power_supplies_only_on_their_own_temperature() {
        for k in KNOWN {
            if k.role == Role::Pump {
                assert_eq!(k.control, Control::Pump, "{}", k.name);
            }
            if matches!(k.role, Role::Lighting | Role::Block) {
                assert_eq!(k.control, Control::None, "{}", k.name);
            }
            // The HXi SHIFT's listed models: their fan on their own temperature.
            if k.role == Role::Psu {
                let listed = k.kind == 0x0B && k.model.is_some();
                assert_eq!(k.control, if listed { Control::Psu } else { Control::None }, "{}", k.name);
            }
            assert_eq!(k.control == Control::Psu, k.role == Role::Psu && k.model.is_some() && k.kind == 0x0B);
        }
        // The COMMANDER DUO's records: fan channels (item 11).
        assert_eq!(lookup(types::COMMANDER_DUO, 0).unwrap().control, Control::Fan);
        // The CRYSTAL: switched off (item 13).
        let crystal = lookup(types::CRYSTAL, 0).unwrap();
        assert_eq!((crystal.leds, crystal.control), (Leds::Unknown, Control::None));
    }
}
