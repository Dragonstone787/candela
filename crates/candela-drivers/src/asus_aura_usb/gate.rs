//! The allow-list. Every packet this driver sends passes [`Gate::check`] in
//! `AuraUsb::write`, the only place that writes, and whatever the gate doesn't know
//! is refused. It lets out the requests of the description's section 6 in the shapes
//! this driver builds them, and nothing else. A packet is 65 bytes: report `EC`, the
//! bytes below, then zeros.
//!
//! - the queries `EC 82` (firmware name) and `EC B0` (config table);
//! - the channel description `EC 31 cc` with `cc` 00 to 0F, and `EC B1`;
//! - `EC 35 cc 00 00 mm` with `cc` 00 to 0F: direct mode (`mm` FF) and the effects
//!   from RAM off (00), colour cycle (04) and rainbow (05);
//! - direct colours `EC 40 ff oo nn` + RGB × `nn`: direct channel 0 to 4 in the low
//!   nibble of `ff`, besides it only the bits 0x10 (start + 256) and 0x80 (show),
//!   1 to 20 LEDs;
//! - the Gen 1 switch `EC 52 53 00 01`, only while the user's option allows it (on,
//!   and not sent since it was turned on: [`Gate::allow_gen1`]) and the last config
//!   table read says an ARGB header is in Gen 2 mode ([`Gate::set_gen2`]).
//!
//! Section 11 is refused because none of it is in this list: the stores `EC 3F 55`,
//! `EC 3F AA` and `EC 3E 52 53`, the soft-off effect `EC 35 cc 00 01 mm` and the
//! effect colours `EC 36`, the output switch `EC 38`, the queries `EC C1`, `EC 83`,
//! `EC 32`/`EC B2` and `EC 3D`/`EC BD`, Gen 2 effect channels (0x10 and up), the Gen 2
//! count flag, every other command byte and anything that isn't report `EC`.

use super::{
    CMD_CONFIG, CMD_DESCRIBE, CMD_DIRECT, CMD_EFFECT, CMD_FIRMWARE, CMD_SELECT, DIRECT_APPLY,
    DIRECT_HIGH_START, EFFECT_CHANNELS, GEN1_PACKET, LEDS_PER_PACKET, MODE_COLOR_CYCLE,
    MODE_DIRECT, MODE_OFF, MODE_RAINBOW, ONBOARD_DIRECT_CHANNEL, PACKET_LEN, REPORT_ID,
};

/// Why a packet was refused, with its first bytes.
fn refused(packet: &[u8], why: &str) -> String {
    let head: Vec<String> = packet.iter().take(8).map(|b| format!("{b:02X}")).collect();
    format!("not on the allow-list ({why}): {}…", head.join(" "))
}

/// What may go out.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Gate {
    /// The last config table read says an ARGB header is in Gen 2 mode: the Gen 1
    /// switch may go out.
    gen2: bool,
    /// The user's option allows one Gen 1 switch (closed again once it went out).
    gen1_allowed: bool,
}

impl Gate {
    pub(super) fn new() -> Self {
        Self::default()
    }

    /// Whether the user's option allows the Gen 1 switch now.
    pub(super) fn allow_gen1(&mut self, allowed: bool) {
        self.gen1_allowed = allowed;
    }

    /// A config table was read: whether it says an ARGB header is in Gen 2 mode.
    pub(super) fn set_gen2(&mut self, reported: bool) {
        self.gen2 = reported;
    }

    /// Lets `packet` through, or says why not.
    pub(super) fn check(&self, packet: &[u8]) -> Result<(), String> {
        if packet.len() != PACKET_LEN {
            return Err(refused(packet, "a packet is 65 bytes: report EC, then 64"));
        }
        if packet[0] != REPORT_ID {
            return Err(refused(packet, "only report EC goes out"));
        }
        // Bytes from `from` on must be zero.
        let zeros = |from: usize| packet[from..].iter().all(|&b| b == 0);
        let ok = match packet[1] {
            CMD_FIRMWARE | CMD_CONFIG | CMD_DESCRIBE => zeros(2),
            CMD_SELECT => packet[2] < EFFECT_CHANNELS && zeros(3),
            CMD_EFFECT => {
                packet[2] < EFFECT_CHANNELS
                    && packet[3] == 0
                    && packet[4] == 0
                    && [MODE_DIRECT, MODE_OFF, MODE_COLOR_CYCLE, MODE_RAINBOW].contains(&packet[5])
                    && zeros(6)
            }
            CMD_DIRECT => {
                let flags = packet[2];
                let leds = usize::from(packet[4]);
                (flags & 0x0F) <= ONBOARD_DIRECT_CHANNEL
                    && (flags & !(0x0F | DIRECT_HIGH_START | DIRECT_APPLY)) == 0
                    && (1..=LEDS_PER_PACKET).contains(&leds)
                    && zeros(5 + 3 * leds)
            }
            _ if packet[..GEN1_PACKET.len()] == GEN1_PACKET && zeros(GEN1_PACKET.len()) => {
                if !self.gen1_allowed {
                    return Err(refused(
                        packet,
                        "the Gen 1 switch goes out only once the user turns it on",
                    ));
                }
                if !self.gen2 {
                    return Err(refused(
                        packet,
                        "the Gen 1 switch goes out only while a header reports Gen 2",
                    ));
                }
                true
            }
            _ => {
                return Err(refused(
                    packet,
                    "only 82, B0, 31, B1, 35, 40 and the Gen 1 switch go out; the stores (3F, 3E), \
                     36, 38 and the other queries never do",
                ));
            }
        };
        if ok {
            Ok(())
        } else {
            Err(refused(packet, "not in a shape section 6 gives"))
        }
    }
}
