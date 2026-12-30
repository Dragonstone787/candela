//! Numbers of the protocol (sections 3, 4 and 6) that more than one part of the
//! driver needs.

use std::time::Duration;

/// Candela's software id, as in its HID++ driver (section 3). Id 0 marks events.
pub(super) const SW: u8 = 0x0C;

/// The function/software-id byte of Candela's request for `function`.
pub(super) const fn fs(function: u8) -> u8 {
    (function << 4) | SW
}

/// Feature ids (sections 4.3 to 4.13).
pub(super) mod feature {
    /// The receiver's bridge to its headset.
    pub(in super::super) const BRIDGE: u16 = 0x0003;
    pub(in super::super) const INFO: u16 = 0x0100;
    pub(in super::super) const BATTERY: u16 = 0x0104;
    pub(in super::super) const SLEEP: u16 = 0x0108;
    pub(in super::super) const MUTE: u16 = 0x0601;
    pub(in super::super) const SIDETONE: u16 = 0x0604;
    pub(in super::super) const PROMPTS: u16 = 0x060B;
    pub(in super::super) const PROTECTION: u16 = 0x0618;
    pub(in super::super) const LIGHTING: u16 = 0x0620;
    pub(in super::super) const EQUALISER: u16 = 0x0636;
}

/// The error a root lookup gives for a feature the device doesn't have.
pub(super) const ABSENT: u8 = 0x05;

/// How long a direct request (to the receiver itself, or the A20 X cable) and a
/// bridged one (to the headset) may take (section 5).
pub(super) const DIRECT_WAIT: Duration = Duration::from_millis(250);
pub(super) const BRIDGED_WAIT: Duration = Duration::from_millis(500);

/// Sidetone version 1: level 0 to 100 (section 4.6).
pub(super) const SIDETONE_V1_TOP: u8 = 100;
/// Auto sleep: the minutes Logitech's app was seen writing, 0 for never
/// (section 4.7); a value read from the headset is offered too.
pub(super) const SLEEP_CHOICES: [u8; 4] = [0, 15, 30, 60];

/// The G522's zone ids (sections 4.13 and 9), as its zone list must report them.
pub(super) const ZONES: [u8; 8] = [1, 2, 3, 4, 5, 6, 7, 8];
/// The most ranges one colour request carries (section 7, "Lighting").
pub(super) const RANGES_MAX: usize = 10;
/// The frame end Candela sends: type 1, shown and not saved. Type 2 asks for a
/// saved frame and is forbidden (section 11).
pub(super) const FRAME_END: [u8; 4] = [0x01, 0x00, 0x00, 0x00];

/// Whether `params` are colour ranges a lighting request may carry: a count of 1
/// to 10, then that many `first last R G B` with `first <= last`, both zone ids.
pub(super) fn valid_ranges(params: &[u8]) -> bool {
    let [n, ranges @ ..] = params else {
        return false;
    };
    let n = usize::from(*n);
    (1..=RANGES_MAX).contains(&n)
        && ranges.len() == 5 * n
        && ranges
            .chunks(5)
            .all(|r| ZONES.contains(&r[0]) && ZONES.contains(&r[1]) && r[0] <= r[1])
}
