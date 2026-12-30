//! What the bases and rims say they are (sections 2.1, 2.2 and 7.1).

use super::frame::{ES_RIM, RIM};

/// What is on the wheel base.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Rim {
    /// Live colours over the rim's own address (variant A).
    Colours {
        name: String,
        rpm: u8,
        buttons: Buttons,
        /// Its name is in the table: an unknown rim gets its rev lights only.
        known: bool,
    },
    /// The ES and ESX: ten LEDs in their stored colours, on or off (variant B).
    Es { name: String },
    /// A rim Candela sends nothing to, and why.
    LeftAlone {
        name: String,
        why: &'static str,
        /// The address it answered at, asked once a second whether it is still
        /// there. `None` where even that is too much (section 7.1, step 4).
        watched: Option<u8>,
    },
    /// Nothing answered.
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Buttons {
    /// The index of each button light.
    pub(super) leds: &'static [u8],
    /// The bitmask's window: 0, or exactly the lights on a rim with gaps.
    pub(super) window: u32,
}

const RUN: [u8; 18] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17];

const fn run(n: usize) -> Buttons {
    Buttons {
        leds: RUN.split_at(n).0,
        window: 0,
    }
}

const NO_BUTTONS: Buttons = run(0);
/// The CS V2's six lights, and the window that names them (section 4.3).
const CS_V2: Buttons = Buttons {
    leds: &[0, 1, 3, 6, 8, 9],
    window: 0x34B,
};

const NO_REV_LIGHTS: &str = "it has no rev lights";
const UPSET: &str = "its firmware is easily upset";

/// (name begins with, rim, RPM lights, button lights), longer beginnings first.
const COLOUR_RIMS: &[(&str, &str, u8, Buttons)] = &[
    ("GS V2P", "GS V2 Pro", 10, run(10)),
    ("CS V2.1", "CS V2", 10, CS_V2),
    ("VGS", "Vision GS", 10, run(8)),
    ("TSW", "TSW", 10, run(14)),
    ("W17", "CS Pro", 16, run(8)),
    ("W18", "KS Pro", 18, run(10)),
    ("W20", "Mustang GTD", 16, run(12)),
    ("W13", "FSR V2", 16, run(10)),
    ("W06", "ESSENZA SCV12", 10, NO_BUTTONS),
    ("RS ", "RS", 10, run(10)),
    ("GS", "GS V2 Pro", 10, run(10)),
    ("KS", "KS", 10, run(10)),
];

/// The rest of the table: named, never driven. `CS` is the original CS; any other
/// CS than the V2.1 is left alone with it, and so is an ES at the other rims'
/// address, where its lights must never be sent (section 7.3).
const LEFT_ALONE: &[(&str, &str, &str)] = &[
    ("W11", "Revuelto", NO_REV_LIGHTS),
    ("W05", "Mission R", NO_REV_LIGHTS),
    ("FSR", "FSR", UPSET),
    ("CS", "CS", UPSET),
    ("ES", "ES", UPSET),
    ("RSX", "ESX", UPSET),
];

fn begins(name: &str, with: &str) -> bool {
    name.get(..with.len())
        .is_some_and(|s| s.eq_ignore_ascii_case(with))
}

/// The rim at the usual address, by the model name it reports.
pub(super) fn rim(name: &str) -> Rim {
    if let Some(&(_, rim, rpm, buttons)) = COLOUR_RIMS.iter().find(|r| begins(name, r.0)) {
        return Rim::Colours {
            name: rim.into(),
            rpm,
            buttons,
            known: true,
        };
    }
    if let Some(&(_, rim, why)) = LEFT_ALONE.iter().find(|r| begins(name, r.0)) {
        return Rim::LeftAlone {
            name: rim.into(),
            why,
            watched: (rim != "FSR").then_some(RIM),
        };
    }
    Rim::Colours {
        name: name.into(),
        rpm: 10,
        buttons: NO_BUTTONS,
        known: false,
    }
}

/// The rim at the ES's address.
pub(super) fn es_rim(name: &str) -> Rim {
    if begins(name, "ES") || begins(name, "RSX") {
        Rim::Es {
            name: if begins(name, "RSX") { "ESX" } else { "ES" }.into(),
        }
    } else {
        Rim::LeftAlone {
            name: name.into(),
            why: "Candela doesn't know it",
            watched: Some(ES_RIM),
        }
    }
}

/// The hardware code, such as D12, in a base's part string (ending in MC WB) or
/// hardware version (ending in HW BM): the D and digits after `RS21-`.
pub(super) fn hardware_code(text: &str) -> Option<String> {
    let text = text.trim();
    if !(text.ends_with("MC WB") || text.ends_with("HW BM")) {
        return None;
    }
    let rest = text.split_once("RS21-D")?.1;
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    (!digits.is_empty()).then(|| format!("D{digits}"))
}

/// How many LEDs each of the base's two light bars has; 0 without bars. The name
/// alone doesn't say it: only the Ultras have bars, and only the code tells them.
pub(super) fn bar_leds(base: &str, code: Option<&str>) -> u8 {
    match (base, code) {
        ("R25" | "R27", _) | ("R21", Some("D11")) => 9,
        ("R16", Some("D12")) => 6,
        _ => 0,
    }
}
