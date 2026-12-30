//! The allow-list: what may reach a Centurion device (sections 6 and 11).
//!
//! [`super::port::Port::send`] is the driver's only write, and it asks
//! [`Gate::check`] first, with the reports exactly as they are about to be
//! written. The gate joins them again, checks that they are what the framing of
//! section 3 makes of one message, and lets the message out only if it is one of
//! the requests of section 6 this driver uses, with the parameters stated there,
//! to a feature found by a root lookup. Everything else is refused: a lookup of
//! a feature the model doesn't use, any function or parameter not listed, an
//! index no lookup found, another report id or address, another software id.
//!
//! The gate learns indexes and the values some checks need from the answers
//! themselves ([`Gate::observe`]), not from the driver's reading of them.

use super::equaliser;
use super::frame::{self, Report, Variant};
use super::protocol::{FRAME_END, SIDETONE_V1_TOP, SLEEP_CHOICES, SW, feature, fs, valid_ranges};

/// What may go out to one device.
#[derive(Debug)]
pub(super) struct Gate {
    variant: Variant,
    /// The features the model may look up on its headset.
    lookups: &'static [u16],
    /// Bridged (a receiver or transmitter) or direct (the A20 X cable).
    bridged: bool,
    /// The bridge's index, from its lookup.
    bridge: Option<u8>,
    /// The headset's features found by lookup: index, feature id, version.
    found: Vec<(u8, u16, u8)>,
    /// Sidetone version 2's top level, as function 2 read it.
    sidetone_top: Option<u8>,
    /// Auto sleep as last read (or reported by its event): one byte on version 1,
    /// three on version 4, whose two timers are written back as read.
    sleep: Option<Vec<u8>>,
    /// Battery protection as last read: written only to change it.
    protection: Option<u8>,
    /// Whether Candela has the lighting (host mode): colours only then.
    lighting: bool,
}

impl Gate {
    pub(super) fn new(variant: Variant, bridged: bool, lookups: &'static [u16]) -> Self {
        Self {
            variant,
            lookups,
            bridged,
            bridge: None,
            found: Vec::new(),
            sidetone_top: None,
            sleep: None,
            protection: None,
            lighting: false,
        }
    }

    /// The bridge's index, once its lookup answered.
    pub(super) fn bridge(&self) -> Option<u8> {
        self.bridge.filter(|_| self.bridged)
    }

    /// The headset went away (or came back): what was learned about it is stale.
    pub(super) fn forget_headset(&mut self) {
        self.found.clear();
        self.sidetone_top = None;
        self.sleep = None;
        self.protection = None;
        self.lighting = false;
    }

    /// Lets `reports` out, or says why not.
    pub(super) fn check(&self, reports: &[Report]) -> Result<(), String> {
        let m = frame::message_of(self.variant, reports)
            .ok_or("not one message as section 3 frames it")?;
        self.message(&m)
            .map_err(|why| format!("{why} (refused: {})", hex(&m)))
    }

    fn message(&self, m: &[u8]) -> Result<(), String> {
        // The device's own root: only the bridge's lookup (the cable answers it
        // with error 0x05).
        if lookup(m) == Some(feature::BRIDGE) {
            return Ok(());
        }
        if !self.bridged {
            return self.headset(m);
        }
        let Some(bridge) = self.bridge else {
            return Err("nothing goes out before the bridge is found".into());
        };
        match m {
            // The bridge's status.
            [b, f] if *b == bridge && *f == fs(0) => Ok(()),
            // A message to the headset: its length in the low 12 bits.
            [b, f, high, low, inner @ ..] if *b == bridge && *f == fs(1) => {
                if high & 0xF0 != 0 || usize::from(u16::from_be_bytes([*high, *low])) != inner.len()
                {
                    return Err("a bridge header that doesn't fit its message".into());
                }
                match inner {
                    [0x00, rest @ ..] => self.headset(rest),
                    _ => Err("an inner message that doesn't start with 0x00".into()),
                }
            }
            _ => Err("not a request of section 6 to the receiver".into()),
        }
    }

    /// A request to the headset: `[index, function and software id, parameters]`.
    fn headset(&self, m: &[u8]) -> Result<(), String> {
        let [index, f, params @ ..] = m else {
            return Err("too short".into());
        };
        if f & 0x0F != SW {
            return Err("not Candela's software id".into());
        }
        let function = f >> 4;
        if *index == 0 {
            return match (function, params) {
                (0, [high, low]) if self.lookups.contains(&u16::from_be_bytes([*high, *low])) => {
                    Ok(())
                }
                (0, _) => Err("a lookup of a feature this model doesn't use".into()),
                _ => Err(format!("root function {function} isn't used")),
            };
        }
        let Some(&(_, id, version)) = self.found.iter().find(|f| f.0 == *index) else {
            return Err(format!("index {index:#04x} wasn't found by a lookup"));
        };
        if self.allowed(id, version, function, params) {
            Ok(())
        } else {
            Err(format!(
                "feature {id:#06x} version {version}, function {function}: not in section 6"
            ))
        }
    }

    /// Section 6, row by row, for the features this driver uses.
    fn allowed(&self, id: u16, version: u8, function: u8, params: &[u8]) -> bool {
        use feature::*;
        match (id, version, function, params) {
            // The versions of section 4.5 only (others: question 17).
            (INFO, 5 | 6, 0 | 1, []) => true,
            (BATTERY, 2 | 3, 0, []) => true,
            (SIDETONE, 1 | 2, 0, []) => true,
            (SIDETONE, 1, 1, [0x01, level]) => *level <= SIDETONE_V1_TOP,
            (SIDETONE, 2, 2, []) => true,
            (SIDETONE, 2, 1, [0x01, 0xFF, level]) => self.sidetone_top.is_some_and(|t| *level <= t),
            (SLEEP, 1 | 4, 0, []) => true,
            (SLEEP, 1, 1, [minutes]) => self.sleep_choice(*minutes),
            (SLEEP, 4, 1, [minutes, t1, t2]) => {
                matches!(self.sleep.as_deref(), Some([_, a, b]) if a == t1 && b == t2)
                    && self.sleep_choice(*minutes)
            }
            (MUTE, 2, 0 | 3, []) => true,
            (MUTE, 2, 2, [0x00 | 0x01]) => true,
            (PROMPTS, 2, 4, []) => true,
            (PROMPTS, 2, 5, [0x00, 0x00 | 0x01]) => true,
            (PROTECTION, 1, 0, []) => true,
            // Never the value it has (error 0x0B), never without knowing it.
            (PROTECTION, 1, 1, [state @ (0x00 | 0x01)]) => {
                self.protection.is_some_and(|p| p != *state)
            }
            (EQUALISER, 1, 0, []) => true,
            (EQUALISER, 1, 1, [equaliser::WORKING_SLOT]) => true,
            (EQUALISER, 1, 2, p) => equaliser::is_slot_write(p),
            (LIGHTING, 1, 1 | 7, []) => true,
            (LIGHTING, 1, 8, [0x00 | 0x01]) => true,
            (LIGHTING, 1, 4, p) => self.lighting && valid_ranges(p),
            (LIGHTING, 1, 6, p) => self.lighting && p == FRAME_END,
            _ => false,
        }
    }

    /// The minutes Candela offers: the usual choices and the value read.
    fn sleep_choice(&self, minutes: u8) -> bool {
        SLEEP_CHOICES.contains(&minutes)
            || self.sleep.as_ref().and_then(|s| s.first()) == Some(&minutes)
    }

    /// Learns from the answer `data` to the request `m`, as it was let out.
    pub(super) fn observe(&mut self, m: &[u8], data: &[u8]) {
        if lookup(m) == Some(feature::BRIDGE) {
            if self.bridged
                && let [index, _, _, ..] = *data
                && index != 0
            {
                self.bridge = Some(index);
            }
            return;
        }
        let inner = match (self.bridged, m) {
            (true, [_, _, _, _, 0x00, inner @ ..]) => inner,
            (true, _) => return,
            (false, m) => m,
        };
        let [index, f, params @ ..] = inner else {
            return;
        };
        if *index == 0 {
            // Only the features the model looks up are ever learned.
            if let ([high, low], [found, _, version, ..]) = (params, data)
                && *found != 0
                && self.lookups.contains(&u16::from_be_bytes([*high, *low]))
            {
                let id = u16::from_be_bytes([*high, *low]);
                self.found.retain(|f| f.0 != *found && f.1 != id);
                self.found.push((*found, id, *version));
            }
            return;
        }
        let Some(&(_, id, version)) = self.found.iter().find(|f| f.0 == *index) else {
            return;
        };
        use feature::*;
        match (id, version, f >> 4, params) {
            (SIDETONE, 2, 2, []) => {
                self.sidetone_top = data.get(1).copied().filter(|t| (1..=100).contains(t));
            }
            (SLEEP, 1, 0, []) => self.sleep = data.get(..1).map(<[u8]>::to_vec),
            (SLEEP, 4, 0, []) => self.sleep = data.get(..3).map(<[u8]>::to_vec),
            (PROTECTION, 1, 0, []) => self.protection = data.first().copied(),
            // Written: the headset restarts, and is read again when it is back.
            (PROTECTION, 1, 1, _) => self.protection = None,
            (LIGHTING, 1, 8, [on]) => self.lighting = *on == 0x01,
            _ => {}
        }
    }

    /// Learns from an event of the headset's feature at `index`: auto sleep
    /// reports its new value with its timers.
    pub(super) fn observe_event(&mut self, index: u8, function: u8, data: &[u8]) {
        let Some(&(_, id, version)) = self.found.iter().find(|f| f.0 == index) else {
            return;
        };
        match (id, version, function) {
            (feature::SLEEP, 1, 0) => self.sleep = data.get(..1).map(<[u8]>::to_vec),
            (feature::SLEEP, 4, 0) => self.sleep = data.get(..3).map(<[u8]>::to_vec),
            _ => {}
        }
    }
}

/// The feature a root lookup asks for: `00 0C hh ll`.
fn lookup(m: &[u8]) -> Option<u16> {
    match *m {
        [0x00, f, high, low] if f == fs(0) => Some(u16::from_be_bytes([high, low])),
        _ => None,
    }
}

/// `bytes` in hex, for the log.
pub(super) fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}
