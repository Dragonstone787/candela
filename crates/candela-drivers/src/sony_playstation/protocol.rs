//! The pads' reports: the light reports Candela builds, and the parts of the
//! pads' input reports it reads (their mode, the battery, the DualSense's sensor
//! clock, whether the wireless adapter has a pad).
//!
//! Ported from SDL (<https://github.com/libsdl-org/SDL>, commit
//! b08d543fe2fc7995e51dceb481cbc71fc7ad609c, zlib licence, see the module docs of
//! [`super`]), altered: rewritten in Rust and cut down to what sets the lights.
//! - `src/joystick/hidapi/SDL_hidapi_ps4.c`: the report ids, `DS4EffectsState_t`
//!   and its effect mask, the Bluetooth header (`0xC0` with the report interval),
//!   `PS4StatePacket_t`'s battery byte, `HIDAPI_DriverPS4_IsPacketValid` (the
//!   adapter's connection bit, and how many bad CRCs it lets through), and the
//!   battery levels of `HIDAPI_DriverPS4_HandleStatePacket`;
//! - `src/joystick/hidapi/SDL_hidapi_ps5.c`: the report ids, `DS5EffectsState_t`
//!   and its enable bits, the Bluetooth header (`0x00`, `0x10`), the player-light
//!   patterns of `SetLightsForPlayerIndex`, `PS5StatePacket_t`'s sensor clock and
//!   battery byte, `VerifyCRC`, and when the connection animation is over
//!   (`HIDAPI_DriverPS5_CheckPendingLEDReset`);
//! - `src/stdlib/SDL_crc32.c`: the CRC-32 that Bluetooth reports carry, and from
//!   both drivers the hidp header byte it starts with (`0xA2` out, `0xA1` in).
//!
//! # Output reports
//!
//! DualShock 4, on a cable (and through the wireless adapter): report `0x05`, 32
//! bytes: `[0x05, mask, 0, 0]`, then the effects. Over Bluetooth: report `0x11`,
//! 78 bytes: `[0x11, 0xC0 | interval, 0, mask, 0, 0]`, the effects, and the CRC in
//! the last four bytes. The effects (`DS4EffectsState_t`): right and left rumble,
//! red, green, blue, the blink's on and off times, 8 unused bytes, then the
//! headset, microphone and speaker volumes. The mask says which effects count:
//! `0x01` rumble, `0x02` the light bar's colour, `0x04` the blink. Candela's
//! light report has mask `0x02` and nothing but the colour; SDL's switch to the
//! full reports has mask 0 and sets nothing.
//!
//! DualSense, on a cable: report `0x02`, 48 bytes: `[0x02]` and the effects.
//! Over Bluetooth: report `0x31`, 78 bytes: `[0x31, 0x00, 0x10]`, the effects,
//! zeros, and the CRC in the last four bytes. The effects (`DS5EffectsState_t`,
//! 47 bytes): enable bits 1 (rumble), enable bits 2 (`0x01` mute light, `0x04`
//! light bar colour, `0x08` reset of the light state, `0x10` player lights),
//! rumble, volumes and audio switches, the mute light's mode (byte 8), the two
//! trigger effects, enable bits 3, the light bar's animation and brightness, the
//! player lights (byte 43) and the colour (bytes 44 to 46).
//!
//! # Input reports
//!
//! On a cable both send report `0x01` with the full state: the DualShock 4's 64
//! bytes, battery at byte 30, the adapter's "no pad" bit (`0x04`) at byte 31; the
//! DualSense's 64 bytes, its sensor clock at bytes 28 to 31, battery at byte 53.
//! Over Bluetooth they start with a short report `0x01` (10 bytes, or padded by
//! Windows), and send full ones once switched: the DualShock 4 `0x11` to `0x19`
//! (byte 1 bit `0x80`: the state follows, from byte 3, so the battery is at byte
//! 32), the DualSense `0x31` (the state from byte 2: clock at 29 to 32, battery at
//! byte 54), each with its CRC in its last four bytes.

use candela_core::device::Battery;

/// Sony's USB vendor id (`USB_VENDOR_SONY`).
pub(super) const SONY: u16 = 0x054C;

/// Which of SDL's drivers drives the pad.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Family {
    /// `SDL_hidapi_ps4.c`: the DualShock 4 and its wireless adapter.
    DualShock4,
    /// `SDL_hidapi_ps5.c`: the DualSense and the DualSense Edge.
    DualSense,
}

/// How the pad is connected (SDL's `is_bluetooth`, from hidapi's bus type).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Link {
    Usb,
    Bluetooth,
}

/// The longest report Candela reads (SDL's buffer: twice a USB packet).
pub(super) const READ_LEN: usize = 128;
/// Bluetooth output reports of both pads.
pub(super) const BT_LEN: usize = 78;
/// The CRC at the end of a Bluetooth report.
pub(super) const CRC_LEN: usize = 4;
/// The hidp header byte an output report's CRC starts with.
pub(super) const HIDP_OUT: u8 = 0xA2;
/// The hidp header byte an input report's CRC starts with.
pub(super) const HIDP_IN: u8 = 0xA1;

// --- DualShock 4 --------------------------------------------------------------

/// The full state on a cable, or the short report over Bluetooth.
pub(super) const DS4_STATE: u8 = 0x01;
/// The full states over Bluetooth (`k_EPS4ReportIdBluetoothState1` to `9`).
pub(super) const DS4_BT_STATES: std::ops::RangeInclusive<u8> = 0x11..=0x19;
/// The effects report on a cable.
pub(super) const DS4_USB_EFFECTS: u8 = 0x05;
/// The effects report over Bluetooth.
pub(super) const DS4_BT_EFFECTS: u8 = 0x11;
pub(super) const DS4_USB_LEN: usize = 32;
/// Where the mask and the effects start in the report on a cable.
pub(super) const DS4_USB_MASK_AT: usize = 1;
pub(super) const DS4_USB_EFFECTS_AT: usize = 4;
/// Where the mask and the effects start over Bluetooth.
pub(super) const DS4_BT_MASK_AT: usize = 3;
pub(super) const DS4_BT_EFFECTS_AT: usize = 6;
/// Byte 1 over Bluetooth: `0xC0` ("Magic value HID + CRC"), which "also sets
/// update interval" in its low bits: 4 ms, SDL's default ("to match the behavior
/// over USB").
pub(super) const DS4_BT_HEADER: u8 = 0xC0 | 4;
/// The mask bit of the light bar's colour (`k_EPS4EffectLED`).
pub(super) const DS4_LED: u8 = 0x02;
/// Where red, green and blue sit in the effects (after the two rumble bytes).
pub(super) const DS4_COLOUR: usize = 2;
/// The bytes of a full state that Candela reads: up to the adapter's bit.
const DS4_FULL_LEN: usize = 64;
/// The battery byte in the full state on a cable, and over Bluetooth.
const DS4_USB_BATTERY: usize = 30;
const DS4_BT_BATTERY: usize = 32;
/// The adapter's byte and bit that say no pad is connected to it.
const DS4_ADAPTER_BYTE: usize = 31;
const DS4_NO_PAD: u8 = 0x04;
/// Over Bluetooth: byte 1's bit that says a state follows (SDL then checks the
/// CRC over the report's first 78 bytes).
const DS4_BT_HID: u8 = 0x80;

// --- DualSense ----------------------------------------------------------------

/// The full state on a cable, or the short report over Bluetooth.
pub(super) const DS5_STATE: u8 = 0x01;
/// The full state over Bluetooth.
pub(super) const DS5_BT_STATE: u8 = 0x31;
/// The effects report on a cable.
pub(super) const DS5_USB_EFFECTS: u8 = 0x02;
/// The effects report over Bluetooth.
pub(super) const DS5_BT_EFFECTS: u8 = 0x31;
pub(super) const DS5_USB_LEN: usize = 48;
pub(super) const DS5_USB_EFFECTS_AT: usize = 1;
pub(super) const DS5_BT_EFFECTS_AT: usize = 3;
/// Bytes 1 and 2 over Bluetooth: "Tag and sequence", and a "Magic value".
pub(super) const DS5_BT_TAG: u8 = 0x00;
pub(super) const DS5_BT_MAGIC: u8 = 0x10;
/// `DS5EffectsState_t`'s length, and the bytes Candela sets in it.
pub(super) const DS5_EFFECTS_LEN: usize = 47;
pub(super) const DS5_ENABLE_1: usize = 0;
pub(super) const DS5_ENABLE_2: usize = 1;
pub(super) const DS5_MIC_LIGHT_MODE: usize = 8;
pub(super) const DS5_PAD_LIGHTS: usize = 43;
pub(super) const DS5_COLOUR: usize = 44;
/// Enable bits 2: "Enable microphone light".
pub(super) const DS5_MIC_LIGHT: u8 = 0x01;
/// Enable bits 2: "Enable LED color".
pub(super) const DS5_LED_COLOUR: u8 = 0x04;
/// Enable bits 2: "Reset LED state".
pub(super) const DS5_LED_RESET: u8 = 0x08;
/// Enable bits 2: "Enable touchpad lights" (the player lights).
pub(super) const DS5_PLAYER_LIGHTS: u8 = 0x10;
/// The mute light's modes ("0x00 = off, 0x01 = solid, 0x02 = pulse").
pub(super) const DS5_MIC_OFF: u8 = 0;
pub(super) const DS5_MIC_ON: u8 = 1;
pub(super) const DS5_MIC_PULSE: u8 = 2;
/// The player lights' bit that "changes instantly instead of fade".
pub(super) const DS5_INSTANT: u8 = 0x20;
/// The player lights of players 1 to 7, as SDL shows them (one bit per light,
/// `0x1F` all five).
pub(super) const DS5_PLAYERS: [u8; 7] = [0x04, 0x0A, 0x15, 0x1B, 0x1F, 0x11, 0x0E];
/// The sensor clock (1/3 µs since the pad connected) past which "the Bluetooth
/// connection LED animation is complete": about 3.4 seconds.
pub(super) const DS5_CONNECTION_DONE: u32 = 10_200_000;
/// The state's bytes that Candela reads (`PS5StatePacket_t` up to its battery
/// and connection bytes).
const DS5_PACKET_LEN: usize = 54;
/// Where the state starts on a cable and over Bluetooth.
const DS5_USB_PACKET_AT: usize = 1;
const DS5_BT_PACKET_AT: usize = 2;
/// In the state: the sensor clock (little-endian) and the battery.
const DS5_CLOCK: usize = 27;
const DS5_BATTERY: usize = 52;
/// The short report's lengths: 10 bytes, or 78 where Windows pads it.
const DS5_SIMPLE_LENS: [usize; 2] = [10, 78];

// --- CRC ----------------------------------------------------------------------

/// SDL's `SDL_crc32`: the reflected CRC-32 with polynomial `0xEDB88320` (zlib's),
/// carried on from `crc`.
pub(super) fn crc32(mut crc: u32, data: &[u8]) -> u32 {
    for &b in data {
        crc = crc32_for_byte(u32::from(crc as u8 ^ b)) ^ (crc >> 8);
    }
    crc
}

/// SDL's `crc32_for_byte`.
fn crc32_for_byte(mut r: u32) -> u32 {
    for _ in 0..8 {
        r = (if r & 1 != 0 { 0 } else { 0xEDB8_8320 }) ^ (r >> 1);
    }
    r ^ 0xFF00_0000
}

/// The CRC of a Bluetooth report: over the hidp header `header` and everything
/// before the report's last four bytes.
pub(super) fn crc_of(report: &[u8], header: u8) -> u32 {
    let end = report.len().saturating_sub(CRC_LEN);
    crc32(crc32(0, &[header]), &report[..end])
}

/// Writes an output report's CRC into its last four bytes (little-endian).
fn seal(report: &mut [u8]) {
    let crc = crc_of(report, HIDP_OUT);
    let end = report.len() - CRC_LEN;
    report[end..].copy_from_slice(&crc.to_le_bytes());
}

/// Whether a Bluetooth report ends with its CRC (`header`: [`HIDP_OUT`] for
/// output reports, [`HIDP_IN`] for input reports).
pub(super) fn sealed(report: &[u8], header: u8) -> bool {
    report.len() > CRC_LEN
        && report[report.len() - CRC_LEN..] == crc_of(report, header).to_le_bytes()
}

// --- What Candela sends -------------------------------------------------------

/// What a light report sets. The DualShock 4 has the colour only.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Lights {
    pub colour: [u8; 3],
    /// The DualSense's player lights byte: `0x00` off, or a pattern of
    /// [`DS5_PLAYERS`] with [`DS5_INSTANT`]. `None`: left as they are.
    pub players: Option<u8>,
    /// The DualSense's mute light mode ([`DS5_MIC_OFF`], [`DS5_MIC_ON`] or
    /// [`DS5_MIC_PULSE`]). `None`: left as it is.
    pub mute: Option<u8>,
}

/// The DualShock 4's light report: the light bar's colour and nothing else
/// (SDL's `SetJoystickLED`, mask `k_EPS4EffectLED`), without the rumble SDL
/// fills in beside it (the mask makes the pad ignore it).
pub(super) fn ds4_lights(link: Link, colour: [u8; 3]) -> Vec<u8> {
    ds4_report(link, DS4_LED, colour)
}

/// SDL's switch of a DualShock 4 on Bluetooth to its full reports ("Switch into
/// enhanced report mode"): an effects report with an empty mask, which sets
/// nothing. Candela leaves out the colours SDL fills in beside the empty mask.
pub(super) fn ds4_switch() -> Vec<u8> {
    ds4_report(Link::Bluetooth, 0, [0; 3])
}

fn ds4_report(link: Link, mask: u8, colour: [u8; 3]) -> Vec<u8> {
    match link {
        Link::Usb => {
            let mut r = vec![0; DS4_USB_LEN];
            r[0] = DS4_USB_EFFECTS;
            r[DS4_USB_MASK_AT] = mask;
            r[DS4_USB_EFFECTS_AT + DS4_COLOUR..][..3].copy_from_slice(&colour);
            r
        }
        Link::Bluetooth => {
            let mut r = vec![0; BT_LEN];
            r[0] = DS4_BT_EFFECTS;
            r[1] = DS4_BT_HEADER;
            r[DS4_BT_MASK_AT] = mask;
            r[DS4_BT_EFFECTS_AT + DS4_COLOUR..][..3].copy_from_slice(&colour);
            seal(&mut r);
            r
        }
    }
}

/// The DualSense's light report: the colour, and the player lights and mute
/// light when they are set (SDL's `UpdateEffects` with `k_EDS5EffectLED`,
/// `k_EDS5EffectPadLights` and `k_EDS5EffectMicLight`). Its rumble switches stay
/// off, as SDL leaves them while nothing rumbles.
pub(super) fn ds5_lights(link: Link, lights: Lights) -> Vec<u8> {
    let mut e = [0; DS5_EFFECTS_LEN];
    e[DS5_ENABLE_2] = DS5_LED_COLOUR;
    e[DS5_COLOUR..][..3].copy_from_slice(&lights.colour);
    if let Some(players) = lights.players {
        e[DS5_ENABLE_2] |= DS5_PLAYER_LIGHTS;
        e[DS5_PAD_LIGHTS] = players;
    }
    if let Some(mode) = lights.mute {
        e[DS5_ENABLE_2] |= DS5_MIC_LIGHT;
        e[DS5_MIC_LIGHT_MODE] = mode;
    }
    ds5_report(link, &e)
}

/// SDL's reset of a DualSense's light state over Bluetooth, once its connection
/// animation is over (`k_EDS5EffectLEDReset`): enable bit `0x08` alone.
pub(super) fn ds5_reset() -> Vec<u8> {
    let mut e = [0; DS5_EFFECTS_LEN];
    e[DS5_ENABLE_2] = DS5_LED_RESET;
    ds5_report(Link::Bluetooth, &e)
}

/// SDL's switch of a DualSense on Bluetooth to its full reports: an effects
/// report without enable bits, which sets nothing.
pub(super) fn ds5_switch() -> Vec<u8> {
    ds5_report(Link::Bluetooth, &[0; DS5_EFFECTS_LEN])
}

fn ds5_report(link: Link, effects: &[u8; DS5_EFFECTS_LEN]) -> Vec<u8> {
    match link {
        Link::Usb => {
            let mut r = vec![0; DS5_USB_LEN];
            r[0] = DS5_USB_EFFECTS;
            r[DS5_USB_EFFECTS_AT..][..DS5_EFFECTS_LEN].copy_from_slice(effects);
            r
        }
        Link::Bluetooth => {
            let mut r = vec![0; BT_LEN];
            r[0] = DS5_BT_EFFECTS;
            r[1] = DS5_BT_TAG;
            r[2] = DS5_BT_MAGIC;
            r[DS5_BT_EFFECTS_AT..][..DS5_EFFECTS_LEN].copy_from_slice(effects);
            seal(&mut r);
            r
        }
    }
}

// --- What the pads send -------------------------------------------------------

/// What one input report says, as far as Candela reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Heard {
    /// The short report a pad sends over Bluetooth until it is switched: no
    /// battery in it.
    Simple,
    /// A full report: on Bluetooth the pad has been switched (by anyone). The
    /// battery (`None`: a state SDL doesn't know), and the DualSense's sensor clock.
    Full {
        battery: Option<Battery>,
        clock: Option<u32>,
    },
    /// The wireless adapter's report while no pad is connected to it.
    NoPad,
}

/// SDL's count of DualShock 4 Bluetooth reports whose CRC checked out
/// (`valid_crc_packets`: one up for a good CRC, one down for a bad one). A report
/// with a bad CRC is let through while the count is below three: SDL drops one
/// only from a pad that is "generally getting valid CRC".
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct CrcCount(u32);

impl CrcCount {
    /// Counts one report; whether it is taken.
    fn take(&mut self, good: bool) -> bool {
        if good {
            self.0 += 1;
            return true;
        }
        self.0 = self.0.saturating_sub(1);
        self.0 < 3
    }
}

/// A DualShock 4's (or its adapter's) input report (`IsPacketValid`); `None`:
/// one Candela doesn't read, or a damaged one.
pub(super) fn ds4_heard(report: &[u8], link: Link, crc: &mut CrcCount) -> Option<Heard> {
    match *report.first()? {
        DS4_STATE if report.len() == 10 => Some(Heard::Simple),
        DS4_STATE if report.len() >= DS4_FULL_LEN => {
            if report[DS4_ADAPTER_BYTE] & DS4_NO_PAD != 0 {
                return Some(Heard::NoPad);
            }
            Some(match link {
                Link::Usb => Heard::Full {
                    battery: ds4_battery(report[DS4_USB_BATTERY]),
                    clock: None,
                },
                // A long report 0x01 over Bluetooth still isn't the full mode,
                // and SDL takes no battery from it.
                Link::Bluetooth => Heard::Simple,
            })
        }
        id if DS4_BT_STATES.contains(&id)
            && report.len() >= BT_LEN
            && report[1] & DS4_BT_HID != 0 =>
        {
            crc.take(sealed(&report[..BT_LEN], HIDP_IN))
                .then(|| Heard::Full {
                    battery: ds4_battery(report[DS4_BT_BATTERY]),
                    clock: None,
                })
        }
        _ => None,
    }
}

/// A DualSense's input report; `None`: one Candela doesn't read, or a damaged one.
pub(super) fn ds5_heard(report: &[u8]) -> Option<Heard> {
    let full = |packet: &[u8]| Heard::Full {
        battery: ds5_battery(packet[DS5_BATTERY]),
        clock: Some(u32::from_le_bytes([
            packet[DS5_CLOCK],
            packet[DS5_CLOCK + 1],
            packet[DS5_CLOCK + 2],
            packet[DS5_CLOCK + 3],
        ])),
    };
    match *report.first()? {
        DS5_STATE if DS5_SIMPLE_LENS.contains(&report.len()) => Some(Heard::Simple),
        DS5_STATE if report.len() >= DS5_USB_PACKET_AT + DS5_PACKET_LEN => {
            Some(full(&report[DS5_USB_PACKET_AT..]))
        }
        DS5_BT_STATE
            if report.len() >= DS5_BT_PACKET_AT + DS5_PACKET_LEN + CRC_LEN
                && sealed(report, HIDP_IN) =>
        {
            Some(full(&report[DS5_BT_PACKET_AT..]))
        }
        _ => None,
    }
}

/// The DualShock 4's battery byte: the level in tenths in its low four bits, and
/// bit `0x10` while the cable is in (level 11: charged).
pub(super) fn ds4_battery(b: u8) -> Option<Battery> {
    let level = b & 0x0F;
    let percent = (level * 10 + 5).min(100);
    if b & 0x10 == 0 {
        return Some(Battery {
            percent,
            charging: false,
        });
    }
    match level {
        0..=10 => Some(Battery {
            percent,
            charging: true,
        }),
        11 => Some(Battery {
            percent: 100,
            charging: false,
        }),
        _ => None,
    }
}

/// The DualSense's battery byte: the level in tenths in its low four bits, and
/// the state in its high ones (0 on battery, 1 charging, 2 charged).
pub(super) fn ds5_battery(b: u8) -> Option<Battery> {
    let level = b & 0x0F;
    let percent = (level * 10 + 5).min(100);
    match b >> 4 {
        0 => Some(Battery {
            percent,
            charging: false,
        }),
        1 => Some(Battery {
            percent,
            charging: true,
        }),
        2 => Some(Battery {
            percent: 100,
            charging: false,
        }),
        _ => None,
    }
}
