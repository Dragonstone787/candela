//! What can hang on an IO Controller (section 2.2): each accessory's name by the model
//! it reports, and the sensors of the one that is read (section 6.2).

use candela_core::SensorKind::{self, Fan, Power, Temperature};

/// A sensor worth showing: its index, key, label and kind (section 6.2).
pub(crate) type Known = (u8, &'static str, &'static str, SensorKind);

/// The Light Loop's sensors.
const LIGHT_LOOP: &[Known] = &[
    (0, "coolant", "coolant", Temperature),
    (1, "pump", "pump", Fan),
    (2, "fans", "fans", Fan),
    (4, "power", "power", Power),
];

/// An accessory's name by the model number it reports.
pub(crate) fn name(model: u16) -> Option<&'static str> {
    Some(match model {
        0x8000..=0x8003 => "Light Loop",
        0x8800 => "Dark Rock Pro 6",
        0x9C00..=0x9C0B => "Light Wings",
        _ => return None,
    })
}

/// The sensors that are read of an accessory: only of the white Light Loop IO LCD 360
/// (`8003`), the one model a public driver was tried on (question 23). The others are
/// named from their device information and sent nothing more.
pub(crate) fn sensors(model: u16) -> Option<&'static [Known]> {
    (model == 0x8003).then_some(LIGHT_LOOP)
}
