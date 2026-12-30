//! What a key types: for the picture of the keyboard, alone, with Shift, with AltGr and
//! with both; and accents that type at once instead of waiting for a letter.

use crate::layout::{ACCENT_ROW, CharTable, DEAD, LIGATURE, Layout, NO_COLUMN, NOTHING};

const SHIFT: u8 = 1;
/// Ctrl and Alt together, which is what AltGr sends.
const ALTGR: u8 = 2 | 4;

/// What pressing a key types.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Typed {
    #[default]
    Nothing,
    Text(String),
    /// An accent that waits for the next letter (`´` and `e` make `é`).
    Accent(char),
}

/// What a key types with each modifier.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Legend {
    pub plain: Typed,
    pub shift: Typed,
    pub altgr: Typed,
    pub shift_altgr: Typed,
}

impl Layout {
    /// What the key at a place types, or `None` when there is no key.
    pub fn legend(&self, scan: u8) -> Option<Legend> {
        let key = self.key_at(scan)?;
        Some(Legend {
            plain: self.typed(key, 0),
            shift: self.typed(key, SHIFT),
            altgr: self.typed(key, ALTGR),
            shift_altgr: self.typed(key, ALTGR | SHIFT),
        })
    }

    /// Whether any key here is an accent that waits for the next letter.
    pub fn has_accents(&self) -> bool {
        self.characters.iter().flat_map(|t| &t.rows).any(|r| r.key != ACCENT_ROW && r.characters.contains(&DEAD))
    }

    /// Makes the accent keys type their own sign at once, as programming wants them,
    /// instead of waiting for the next letter.
    pub fn accents_at_once(&mut self) {
        for table in &mut self.characters {
            for at in 1..table.rows.len() {
                let (before, rest) = table.rows.split_at_mut(at);
                if rest[0].key == ACCENT_ROW {
                    let row = &mut before[at - 1];
                    for (typed, accent) in row.characters.iter_mut().zip(&rest[0].characters).filter(|(typed, _)| **typed == DEAD) {
                        *typed = *accent;
                    }
                }
            }
            table.rows.retain(|r| r.key != ACCENT_ROW);
        }
        // What accents and letters make together, and the accents' names: nothing asks now.
        (self.accents, self.accent_names) = (None, None);
    }

    fn typed(&self, key: u8, modifiers: u8) -> Typed {
        let column = match self.columns.get(usize::from(modifiers)) {
            Some(c) if *c != NO_COLUMN => usize::from(*c),
            _ => return Typed::Nothing,
        };
        // The first row with the key counts, as in Windows.
        let row = |t: &CharTable| t.rows.iter().position(|r| r.key == key);
        let Some((table, row)) = self.characters.iter().find_map(|t| Some((t, row(t)?))) else {
            return Typed::Nothing;
        };
        match table.rows[row].characters.get(column).copied() {
            None | Some(NOTHING) => Typed::Nothing,
            Some(DEAD) => {
                let accents = table.rows.get(row + 1).filter(|r| r.key == ACCENT_ROW);
                let accent = accents.and_then(|r| r.characters.get(column));
                accent.and_then(|c| char::from_u32(u32::from(*c))).map_or(Typed::Nothing, Typed::Accent)
            }
            Some(LIGATURE) => {
                let rows = self.ligatures.iter().flat_map(|l| &l.rows);
                let text = rows.filter(|r| r.key == key && usize::from(r.column) == column).map(|r| &r.characters).next();
                text.map_or(Typed::Nothing, |units| {
                    let units: Vec<u16> = units.iter().copied().take_while(|u| *u != NOTHING && *u != 0).collect();
                    shown(String::from_utf16_lossy(&units))
                })
            }
            Some(unit) => shown(String::from_utf16_lossy(&[unit])),
        }
    }
}

/// Text a key can be labelled with: not Tab, Escape and the other control characters.
fn shown(text: String) -> Typed {
    if text.is_empty() || text.chars().any(char::is_control) { Typed::Nothing } else { Typed::Text(text) }
}
