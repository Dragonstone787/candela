//! Where a model's keys are, and which of its LEDs each colours report carries.
//!
//! Candela's own: msi-perkeyrgb has no positions, only the keys each model has
//! (`keymaps.rs`). Every key goes to its cell on Candela's 6 × 22 keyboard grid,
//! by its name, as the other keyboards' keys do; the LEDs are in row order. The
//! reports follow the source's order (`messages::by_region`).

use super::keymaps::Keymap;
use super::messages;
use crate::hid_lamparray::key_name;
use candela_core::chroma::razer_key;
use candela_core::{ZoneInfo, ZoneLayout};

/// Fn's code: not a Keyboard-page usage.
pub(crate) const FN: u8 = 0xF0;

/// A key's name as Candela's keyboards name keys.
pub(crate) fn label(code: u8) -> String {
    match code {
        FN => "Fn".to_string(),
        c => key_name(u32::from(c)).unwrap_or_else(|| format!("Key {c:02X}")),
    }
}

/// A key's cell (row, column) on the grid.
pub(crate) fn cell(code: u8) -> Option<(u8, u8)> {
    razer_key(&label(code))
}

/// One colours report of a model: its region and the LEDs it carries, in the
/// order of their entries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Report {
    pub region: u8,
    pub leds: Vec<usize>,
}

/// A model's keys as Candela lights them.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Layout {
    /// One matrix zone, "Keys".
    pub zone: ZoneInfo,
    /// Each LED's key code, in LED order.
    pub codes: Vec<u8>,
    /// The colours reports of a whole frame, in the order they go out.
    pub reports: Vec<Report>,
}

impl Layout {
    pub(crate) fn of(keymap: &Keymap) -> Self {
        let mut keys: Vec<(u8, u8, u8)> = keymap
            .keys
            .iter()
            .filter_map(|&(_, code)| cell(code).map(|(row, col)| (row, col, code)))
            .collect();
        keys.sort_unstable();
        let width = keys.iter().map(|k| k.1 + 1).max().unwrap_or(1);
        let height = keys.iter().map(|k| k.0 + 1).max().unwrap_or(1);
        let mut map = vec![None; usize::from(width) * usize::from(height)];
        for (i, &(row, col, _)) in keys.iter().enumerate() {
            map[usize::from(row) * usize::from(width) + usize::from(col)] = Some(i as u16);
        }
        let codes: Vec<u8> = keys.iter().map(|k| k.2).collect();
        let mut zone = ZoneInfo::new(
            "Keys",
            codes.len(),
            ZoneLayout::Matrix {
                width: u16::from(width),
                height: u16::from(height),
                map,
            },
        );
        zone.led_names = codes.iter().map(|&c| label(c)).collect();
        let led = |code: u8| codes.iter().position(|&c| c == code);
        let reports = messages::by_region(keymap.keys.iter().map(|k| k.1))
            .into_iter()
            .map(|(region, keys)| Report {
                region,
                leds: keys.into_iter().filter_map(led).collect(),
            })
            .collect();
        Self {
            zone,
            codes,
            reports,
        }
    }

    /// The reports' regions with their keys' codes in entry order: the only
    /// colours reports the allow-list lets out for this model.
    pub(crate) fn shapes(&self) -> Vec<(u8, Vec<u8>)> {
        self.reports
            .iter()
            .map(|r| (r.region, r.leds.iter().map(|&i| self.codes[i]).collect()))
            .collect()
    }
}
