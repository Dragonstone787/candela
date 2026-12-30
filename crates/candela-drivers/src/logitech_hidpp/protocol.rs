//! HID++ framing, the requests Candela builds, the gate every report passes on its
//! way out, and how incoming reports are told apart (sections 3 to 6 and 10 of
//! `docs/protocols/logitech-hidpp.md`).
//!
//! The gate ([`Gate::check`]) holds the allow-list: the requests of section 6 that
//! this driver uses, and nothing else. It knows which feature sits at which index
//! on each device (learned from the device's own answers) and whether Candela holds
//! the lighting claim there, so a colour write without a claim, a write with a
//! persistence byte other than RAM only, or any function of a feature that isn't
//! listed can't be sent at all.
//!
//! A headset's gate ([`Gate::headset`]) also lets out the audio requests of section
//! 6 of `docs/protocols/logitech-headsets.md`, on the feature versions that
//! description names, and nothing else of those features: no equaliser write, no
//! sidetone mute, no auto power-off write below 0x1F20 version 2.

use candela_core::Rgb;
use candela_core::device::Battery;
use std::collections::HashMap;

/// Short report: receiver registers and notifications, HID++ 1.0 errors.
pub(super) const SHORT: u8 = 0x10;
/// Long report: every HID++ 2.0 request, reply and event.
pub(super) const LONG: u8 = 0x11;
pub(super) const SHORT_LEN: usize = 7;
pub(super) const LONG_LEN: usize = 20;

/// Candela's software id, the low nibble of byte 3 of every request. A choice
/// that avoids the values other programs use (section 3).
pub(super) const SW_ID: u8 = 0x0C;
/// Device index of a corded device, and of the receiver itself.
pub(super) const CORDED: u8 = 0xFF;
/// The root feature always sits at index 0.
pub(super) const ROOT: u8 = 0x00;

/// Byte 2 of a HID++ 2.0 error.
const ERROR_2: u8 = 0xFF;
/// Byte 2 of a HID++ 1.0 error.
const ERROR_1: u8 = 0x8F;
/// Receiver register access (HID++ 1.0): read a short or a long register.
const READ_SHORT_REGISTER: u8 = 0x81;
const READ_LONG_REGISTER: u8 = 0x83;

/// Receiver notifications (byte 2 of a short report).
const UNPAIRED: u8 = 0x40;
const CONNECTION: u8 = 0x41;
const PAIRING_LOCK: u8 = 0x4A;
const RECEIVER_READY: u8 = 0x4B;

/// Receiver registers Candela reads.
pub(super) const REG_NOTIFICATIONS: u8 = 0x00;
pub(super) const REG_CONNECTIONS: u8 = 0x02;
pub(super) const REG_PAIRING: u8 = 0xB5;
/// Sub-address of slot 1's pairing record in [`REG_PAIRING`] (slot n: + n − 1).
pub(super) const PAIRING_RECORD: u8 = 0x20;
/// The serial number and name records of the same register. Section 6 lists their
/// reads; this driver doesn't use them, so the gate refuses them.
#[cfg(test)]
pub(super) const PAIRING_SERIAL: u8 = 0x30;

/// Feature numbers. The names are this driver's own.
pub(super) mod feature {
    pub const IDENTITY: u16 = 0x0003;
    pub const NAME: u16 = 0x0005;
    pub const RECONNECTED: u16 = 0x1D4B;
    pub const BATTERY_LEVEL: u16 = 0x1000;
    pub const BATTERY_VOLTAGE: u16 = 0x1001;
    pub const BATTERY_UNIFIED: u16 = 0x1004;
    pub const HEADSET_BATTERY: u16 = 0x1F20;
    pub const ZONES: u16 = 0x8070;
    pub const CLUSTERS: u16 = 0x8071;
    pub const PER_KEY: u16 = 0x8081;
    /// The older per-key feature (variant D). Looked up only to recognise it; no
    /// request to it can pass the gate.
    pub const OLD_PER_KEY: u16 = 0x8080;
    pub const BRIGHTNESS: u16 = 0x8040;
    pub const ONBOARD: u16 = 0x8100;
    /// Headset audio (`logitech-headsets.md`): sidetone and the equaliser. 0x1F20
    /// ([`HEADSET_BATTERY`]) also carries the auto power-off timer.
    pub const SIDETONE: u16 = 0x8300;
    pub const EQUALISER: u16 = 0x8310;

    /// What the root lookup may ask for, in the order Candela asks (section 7,
    /// step 5). The feature list 0x0001 is left out: nothing here needs the whole
    /// list, so it isn't asked for.
    pub const LOOKUP: [u16; 13] = [
        IDENTITY,
        NAME,
        RECONNECTED,
        BATTERY_LEVEL,
        BATTERY_VOLTAGE,
        BATTERY_UNIFIED,
        HEADSET_BATTERY,
        ZONES,
        CLUSTERS,
        PER_KEY,
        OLD_PER_KEY,
        BRIGHTNESS,
        ONBOARD,
    ];

    /// What a headset's root lookup also asks for (`logitech-headsets.md`, section
    /// 7, "Open", step 3), after [`LOOKUP`]. Nothing else's lookup asks for these.
    pub const AUDIO_LOOKUP: [u16; 2] = [SIDETONE, EQUALISER];

    /// Battery features in the order section 10 prefers them.
    pub const BATTERIES: [u16; 4] = [
        BATTERY_UNIFIED,
        BATTERY_LEVEL,
        BATTERY_VOLTAGE,
        HEADSET_BATTERY,
    ];
}

use feature::*;

/// Functions of 0x8070 (zone effects) Candela uses.
pub(super) mod zones {
    pub const INFO: u8 = 0;
    pub const ZONE_INFO: u8 = 1;
    pub const EFFECT_INFO: u8 = 2;
    pub const SET_EFFECT: u8 = 3;
    pub const READ_CONTROL: u8 = 7;
    pub const SET_CONTROL: u8 = 8;
}

/// Functions of 0x8071 (cluster effects) Candela uses.
pub(super) mod clusters {
    pub const INFO: u8 = 0;
    pub const SET_EFFECT: u8 = 1;
    pub const CONTROL: u8 = 5;
}

/// Functions of 0x8081 (per-key colours) Candela uses.
pub(super) mod keys {
    pub const PRESENT: u8 = 0;
    pub const FOUR: u8 = 1;
    pub const RUN: u8 = 2;
    pub const SAME: u8 = 6;
    pub const FRAME_END: u8 = 7;
}

/// Functions of the headset features Candela uses (`logitech-headsets.md`,
/// sections 4.2 to 4.4 and 6).
pub(super) mod audio {
    /// 0x8300: read and set the level.
    pub const READ_LEVEL: u8 = 0;
    pub const SET_LEVEL: u8 = 1;
    /// 0x8310: information, frequencies from a band, gains.
    pub const EQ_INFO: u8 = 0;
    pub const EQ_FREQUENCIES: u8 = 1;
    pub const EQ_GAINS: u8 = 2;
    /// 0x1F20: voltage and state, read and set the auto power-off minutes.
    pub const VOLTAGE: u8 = 0;
    pub const READ_TIMER: u8 = 1;
    pub const SET_TIMER: u8 = 2;
    /// The sidetone level's top (section 4.2): above it the headset answers error 2.
    pub const LEVEL_MAX: u8 = 100;
    /// The auto power-off choices, in minutes, 0 = never (section 1).
    pub const TIMER_CHOICES: [u8; 7] = [0, 1, 2, 5, 10, 15, 30];
    /// The sidetone versions section 4.2 describes: 0 (every dumped headset) and 1
    /// (Logitech's document). Functions 0 and 1 are the same on both.
    pub const SIDETONE_VERSIONS: [u8; 2] = [0, 1];
    /// The equaliser versions section 4.3 describes.
    pub const EQ_VERSION_MAX: u8 = 2;
    /// 0x1F20 has the timer from version 2 on (section 4.4).
    pub const TIMER_FROM: u8 = 2;
    /// Gains read: version 0 reads the stored set (`00`, its only one), version 1
    /// on the active set (`01`).
    pub fn gains_from(version: u8) -> u8 {
        u8::from(version >= 1)
    }
    /// Most bands one frequency read may start from: a reply holds at most 16
    /// parameter bytes, and the document allows 15 bands per message.
    pub const BANDS_MAX: u8 = 15;
}

/// 0x8300 function 1: set the sidetone level.
pub(super) fn set_sidetone(index: u8, level: u8) -> Vec<u8> {
    request(CORDED, index, audio::SET_LEVEL, &[level])
}

/// 0x1F20 function 2: set the auto power-off minutes (0 = never).
pub(super) fn set_timer(index: u8, minutes: u8) -> Vec<u8> {
    request(CORDED, index, audio::SET_TIMER, &[minutes])
}

/// 0x8310 function 2: the gains, `01` (active set) from version 1 on, `00`
/// (stored set) on version 0.
pub(super) fn read_gains(index: u8, version: u8) -> Vec<u8> {
    request(
        CORDED,
        index,
        audio::EQ_GAINS,
        &[audio::gains_from(version)],
    )
}

/// Effect ids (section 4.5).
pub(super) const EFFECT_OFF: u16 = 0x0000;
pub(super) const EFFECT_STEADY: u16 = 0x0001;
/// Offset 9 of a steady colour: change at once, as Solaar and OpenRGB send it.
const AT_ONCE: u8 = 0x02;
/// Offset 16 of a 0x8071 effect: RAM only, full power.
const RAM_FULL_POWER: u8 = 0x01;

/// A long HID++ 2.0 request, `11 dev index fs params… 00…`.
pub(super) fn request(dev: u8, index: u8, function: u8, params: &[u8]) -> Vec<u8> {
    let mut m = vec![0u8; LONG_LEN];
    m[0] = LONG;
    m[1] = dev;
    m[2] = index;
    m[3] = (function << 4) | SW_ID;
    m[4..4 + params.len()].copy_from_slice(params);
    m
}

/// Root function 0: where `feature` sits on device `dev`.
pub(super) fn find_feature(dev: u8, feature: u16) -> Vec<u8> {
    request(dev, ROOT, 0, &feature.to_be_bytes())
}

/// Root function 1: protocol version and ping, with ping byte `ping`.
pub(super) fn ping(dev: u8, ping: u8) -> Vec<u8> {
    request(dev, ROOT, 1, &[0, 0, ping])
}

/// `10 FF 81 rr 00 00 00`: read a short receiver register.
pub(super) fn read_register(register: u8) -> Vec<u8> {
    vec![SHORT, CORDED, READ_SHORT_REGISTER, register, 0, 0, 0]
}

/// `10 FF 83 rr p0 00 00`: read a long receiver register.
pub(super) fn read_long_register(register: u8, sub: u8) -> Vec<u8> {
    vec![SHORT, CORDED, READ_LONG_REGISTER, register, sub, 0, 0]
}

/// 0x8070 function 3: steady colour `c` on `zone` with effect index `effect`,
/// changed at once, RAM only (offset 16 stays 0).
pub(super) fn zone_colour(dev: u8, index: u8, zone: u8, effect: u8, c: Rgb) -> Vec<u8> {
    request(
        dev,
        index,
        zones::SET_EFFECT,
        &[zone, effect, c.r, c.g, c.b, AT_ONCE],
    )
}

/// 0x8070 function 8: take software control with sync events on (`01 01`), or give
/// it back (`00 00`).
pub(super) fn zone_control(dev: u8, index: u8, take: bool) -> Vec<u8> {
    let v = u8::from(take);
    request(dev, index, zones::SET_CONTROL, &[v, v])
}

/// 0x8071 function 1: steady colour `c` on `cluster` (0xFF: every cluster),
/// RAM only and full power.
pub(super) fn cluster_colour(dev: u8, index: u8, cluster: u8, effect: u8, c: Rgb) -> Vec<u8> {
    let mut p = [0u8; 13];
    p[..6].copy_from_slice(&[cluster, effect, c.r, c.g, c.b, AT_ONCE]);
    p[12] = RAM_FULL_POWER;
    request(dev, index, clusters::SET_EFFECT, &p)
}

/// 0x8071 function 1 with nothing but the effect index: the "off" effect, or a
/// steady black with offset 9 = 0 for a cluster without one (section 7). RAM only.
pub(super) fn cluster_dark(dev: u8, index: u8, cluster: u8, effect: u8) -> Vec<u8> {
    let mut p = [0u8; 13];
    p[0] = cluster;
    p[1] = effect;
    p[12] = RAM_FULL_POWER;
    request(dev, index, clusters::SET_EFFECT, &p)
}

/// 0x8071 function 5: read the software-control flags (`00`), take control of the
/// clusters with the firmware keeping power management and no notifications
/// (`01 01 00`, option A), or give it back (`01 00 00`).
pub(super) fn cluster_control(dev: u8, index: u8, write: Option<bool>) -> Vec<u8> {
    let p = match write {
        None => [0, 0, 0],
        Some(take) => [1, u8::from(take), 0],
    };
    request(dev, index, clusters::CONTROL, &p)
}

/// 0x8081 function 1: up to four keys with their own colours; unused places carry
/// id 0, which ends the list.
pub(super) fn four_keys(dev: u8, index: u8, keys: &[(u8, Rgb)]) -> Vec<u8> {
    let mut p = [0u8; 16];
    for (slot, (id, c)) in p.chunks_exact_mut(4).zip(keys.iter().take(4)) {
        slot.copy_from_slice(&[*id, c.r, c.g, c.b]);
    }
    request(dev, index, keys::FOUR, &p)
}

/// 0x8081 function 2: five keys with neighbouring ids from `first`.
pub(super) fn key_run(dev: u8, index: u8, first: u8, colours: &[Rgb; 5]) -> Vec<u8> {
    let mut p = [0u8; 16];
    p[0] = first;
    for (slot, c) in p[1..].chunks_exact_mut(3).zip(colours) {
        slot.copy_from_slice(&[c.r, c.g, c.b]);
    }
    request(dev, index, keys::RUN, &p)
}

/// 0x8081 function 6: one colour for up to 13 keys; unused ids are 0.
pub(super) fn same_colour(dev: u8, index: u8, c: Rgb, ids: &[u8]) -> Vec<u8> {
    let mut p = [0u8; 16];
    p[..3].copy_from_slice(&[c.r, c.g, c.b]);
    for (slot, id) in p[3..].iter_mut().zip(ids.iter().take(13)) {
        *slot = *id;
    }
    request(dev, index, keys::SAME, &p)
}

/// 0x8081 function 7: frame end, persistence 0 (RAM), live streaming.
pub(super) fn frame_end(dev: u8, index: u8) -> Vec<u8> {
    request(dev, index, keys::FRAME_END, &[])
}

/// What may go out on one HID interface (section 6), and what Candela learned
/// from the device that the rules depend on.
#[derive(Debug, Default)]
pub(super) struct Gate {
    /// Device indexes HID++ 2.0 requests may go to.
    devices: Vec<u8>,
    /// On a receiver: the slots whose pairing records may be read.
    receiver_slots: Option<u8>,
    /// Feature number at each (device index, feature index), from the device's
    /// answers to the root lookup.
    features: HashMap<(u8, u8), u16>,
    /// Device indexes whose lighting Candela holds, and the feature it was claimed
    /// through (0x8070 or 0x8071).
    claims: HashMap<u8, u16>,
    /// A headset's interface: the audio lookups and requests are allowed.
    audio: bool,
    /// Feature version at each (device index, feature index), from the same
    /// answers; the audio rows depend on it.
    versions: HashMap<(u8, u8), u8>,
    /// The auto power-off minutes each device reported, outside the usual choices:
    /// the user may choose that value again.
    timer_read: HashMap<u8, u8>,
}

impl Gate {
    /// A corded device: index 0xFF, and 1 for the devices one source drives there
    /// (open question 7).
    pub(super) fn corded() -> Self {
        Self {
            devices: vec![CORDED, 1],
            ..Self::default()
        }
    }

    /// A headset (rule H): index 0xFF only, on a cable and behind its receiver
    /// alike (`logitech-headsets.md`, section 3), with the audio requests.
    pub(super) fn headset() -> Self {
        Self {
            devices: vec![CORDED],
            audio: true,
            ..Self::default()
        }
    }

    /// A receiver with pairing slots 1 to `slots`.
    pub(super) fn receiver(slots: u8) -> Self {
        Self {
            devices: (1..=slots).collect(),
            receiver_slots: Some(slots),
            ..Self::default()
        }
    }

    /// Feature `number` answered at `index` on device `dev`.
    pub(super) fn learn(&mut self, dev: u8, index: u8, number: u16) {
        self.features.insert((dev, index), number);
    }

    /// The feature at `index` on `dev` has version `version`.
    pub(super) fn learn_version(&mut self, dev: u8, index: u8, version: u8) {
        self.versions.insert((dev, index), version);
    }

    /// `dev` reported `minutes` of auto power-off.
    pub(super) fn timer_read(&mut self, dev: u8, minutes: u8) {
        self.timer_read.insert(dev, minutes);
    }

    /// Everything learned about `dev` is stale (it reconnected, or a reply said an
    /// index is wrong); its claim goes with it.
    pub(super) fn forget(&mut self, dev: u8) {
        self.features.retain(|&(d, _), _| d != dev);
        self.versions.retain(|&(d, _), _| d != dev);
        self.claims.remove(&dev);
    }

    /// Candela now holds the lighting of `dev` through `feature`.
    pub(super) fn claimed(&mut self, dev: u8, feature: u16) {
        self.claims.insert(dev, feature);
    }

    /// Candela no longer holds the lighting of `dev`.
    pub(super) fn released(&mut self, dev: u8) {
        self.claims.remove(&dev);
    }

    /// Whether Candela holds the lighting of `dev`.
    #[cfg(test)]
    pub(super) fn holds(&self, dev: u8) -> bool {
        self.claims.contains_key(&dev)
    }

    /// `Ok` when `m` is one of the requests Candela uses (section 6) and the state
    /// it needs holds; otherwise why it is refused.
    pub(super) fn check(&self, m: &[u8]) -> Result<(), String> {
        let ok = match m.first() {
            Some(&SHORT) => self.short_ok(m),
            Some(&LONG) => self.long_ok(m),
            _ => false,
        };
        if ok {
            Ok(())
        } else {
            Err(format!(
                "refused {}: not a request Candela sends to Logitech devices",
                hex(m)
            ))
        }
    }

    /// Short reports: register reads at the receiver itself.
    fn short_ok(&self, m: &[u8]) -> bool {
        let Some(slots) = self.receiver_slots else {
            return false;
        };
        if m.len() != SHORT_LEN || m[1] != CORDED || m[5] != 0 || m[6] != 0 {
            return false;
        }
        match (m[2], m[3]) {
            (READ_SHORT_REGISTER, REG_NOTIFICATIONS | REG_CONNECTIONS) => m[4] == 0,
            (READ_LONG_REGISTER, REG_PAIRING) => {
                (PAIRING_RECORD..PAIRING_RECORD + slots).contains(&m[4])
            }
            _ => false,
        }
    }

    /// Long reports: HID++ 2.0 requests with Candela's software id.
    fn long_ok(&self, m: &[u8]) -> bool {
        if m.len() != LONG_LEN || m[3] & 0x0F != SW_ID || !self.devices.contains(&m[1]) {
            return false;
        }
        let (dev, index, function) = (m[1], m[2], m[3] >> 4);
        let zero = |from: usize| m[from..].iter().all(|&b| b == 0);
        if index == ROOT {
            let wanted = u16::from_be_bytes([m[4], m[5]]);
            return match function {
                0 => {
                    (LOOKUP.contains(&wanted) || self.audio && AUDIO_LOOKUP.contains(&wanted))
                        && zero(6)
                }
                1 => m[4] == 0 && m[5] == 0 && m[6] != 0 && zero(7),
                _ => false,
            };
        }
        let Some(&feature) = self.features.get(&(dev, index)) else {
            return false;
        };
        if matches!(feature, SIDETONE | EQUALISER)
            || (feature == HEADSET_BATTERY && function != audio::VOLTAGE)
        {
            return self.audio_ok(m, dev, index, feature, function);
        }
        let claim = self.claims.get(&dev).copied();
        match (feature, function) {
            (IDENTITY | NAME, 0 | 2) => zero(4),
            (IDENTITY | NAME, 1) => zero(5),
            (BATTERY_LEVEL | BATTERY_VOLTAGE | HEADSET_BATTERY, 0) => zero(4),
            (BATTERY_UNIFIED, 1) => zero(4),
            (BRIGHTNESS, 0 | 1) => zero(4),
            (ONBOARD, 2) => zero(4),
            (ZONES, zones::INFO | zones::READ_CONTROL) => zero(4),
            (ZONES, zones::ZONE_INFO) => zero(5),
            (ZONES, zones::EFFECT_INFO) => zero(6),
            (ZONES, zones::SET_CONTROL) => matches!((m[4], m[5]), (1, 1) | (0, 0)) && zero(6),
            // Steady colour, persistence 0 (offset 16), only while the claim is held:
            // that also covers versions 0 and 1, which have no persistence byte.
            (ZONES, zones::SET_EFFECT) => claim == Some(ZONES) && m[9] == AT_ONCE && zero(10),
            // `FF FF 00`, `cc FF 00` or `cc ee 00`.
            (CLUSTERS, clusters::INFO) => m[6] == 0 && (m[4] != 0xFF || m[5] == 0xFF) && zero(7),
            (CLUSTERS, clusters::CONTROL) => {
                matches!((m[4], m[5], m[6]), (0, 0, 0) | (1, 1, 0) | (1, 0, 0)) && zero(7)
            }
            // A steady colour, or a dark effect without parameters; offset 16 = RAM
            // only and full power, never a bit that stores.
            (CLUSTERS, clusters::SET_EFFECT) => {
                let dark = m[9] == 0 && m[6..9] == [0, 0, 0];
                claim == Some(CLUSTERS)
                    && (m[9] == AT_ONCE || dark)
                    && m[10..16].iter().all(|&b| b == 0)
                    && m[16] == RAM_FULL_POWER
                    && zero(17)
            }
            (PER_KEY, keys::PRESENT) => m[4] == 0 && m[5] <= 2 && zero(6),
            // Colour data only: shown after the frame end, which stores nothing.
            (PER_KEY, keys::FOUR | keys::RUN | keys::SAME) => claim.is_some(),
            (PER_KEY, keys::FRAME_END) => claim.is_some() && zero(4),
            _ => false,
        }
    }

    /// The headset rows of `logitech-headsets.md` section 6, on a headset's gate
    /// only and on the feature versions sections 4.2 to 4.4 describe. Section 11:
    /// the equaliser writes (function 3), noise reduction (functions 4 and 5),
    /// the sidetone mute (functions 2 and 3) and every other function of these
    /// features can't be sent; nor can the timer below 0x1F20 version 2.
    fn audio_ok(&self, m: &[u8], dev: u8, index: u8, feature: u16, function: u8) -> bool {
        let Some(&version) = self.versions.get(&(dev, index)) else {
            return false;
        };
        if !self.audio {
            return false;
        }
        let zero = |from: usize| m[from..].iter().all(|&b| b == 0);
        match (feature, function) {
            (SIDETONE, audio::READ_LEVEL) => audio::SIDETONE_VERSIONS.contains(&version) && zero(4),
            (SIDETONE, audio::SET_LEVEL) => {
                audio::SIDETONE_VERSIONS.contains(&version) && m[4] <= audio::LEVEL_MAX && zero(5)
            }
            (EQUALISER, audio::EQ_INFO) => version <= audio::EQ_VERSION_MAX && zero(4),
            (EQUALISER, audio::EQ_FREQUENCIES) => {
                version <= audio::EQ_VERSION_MAX && m[4] < audio::BANDS_MAX && zero(5)
            }
            (EQUALISER, audio::EQ_GAINS) => {
                version <= audio::EQ_VERSION_MAX && m[4] == audio::gains_from(version) && zero(5)
            }
            (HEADSET_BATTERY, audio::READ_TIMER) => version >= audio::TIMER_FROM && zero(4),
            (HEADSET_BATTERY, audio::SET_TIMER) => {
                version >= audio::TIMER_FROM
                    && (audio::TIMER_CHOICES.contains(&m[4])
                        || self.timer_read.get(&dev) == Some(&m[4]))
                    && zero(5)
            }
            _ => false,
        }
    }
}

/// Hex bytes for messages and logs.
pub(super) fn hex(m: &[u8]) -> String {
    m.iter()
        .map(|b| format!("{b:02x}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// What an incoming report is to a request Candela is waiting on (section 5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Incoming {
    /// Its reply.
    Reply,
    /// A HID++ 2.0 error for it, with the code.
    Error2(u8),
    /// A HID++ 1.0 error for it (from a receiver), with the code.
    Error1(u8),
    /// An event or receiver notification, for the device logic.
    Event,
    /// Another program's traffic, a late reply, or input reports.
    Other,
}

/// Sorts `msg` against the request `req`.
pub(super) fn classify(req: &[u8], msg: &[u8]) -> Incoming {
    if msg.len() < SHORT_LEN || req.len() < SHORT_LEN || !matches!(msg[0], SHORT | LONG) {
        return Incoming::Other;
    }
    // A reply to 0xFF may carry 0x00 (seen over Bluetooth).
    let same_device = msg[1] == req[1] || (req[1] == CORDED && msg[1] == 0x00);
    if same_device {
        if msg[2] == req[2] && msg[3] == req[3] {
            // The ping byte and a long register's sub-address are echoed: a reply
            // that carries another one answered an earlier request.
            let echo = if req[0] == LONG && req[2] == ROOT && req[3] >> 4 == 1 {
                6
            } else if req[0] == SHORT && req[2] == READ_LONG_REGISTER {
                4
            } else {
                0
            };
            // What a long report asked is answered in one, and so is a long register's
            // read: one that is cut short isn't the reply, as its data is missing.
            let long = req[0] == LONG || req[2] == READ_LONG_REGISTER;
            let whole = !long || (msg[0] == LONG && msg.len() >= LONG_LEN);
            return if whole && msg[echo] == req[echo] {
                Incoming::Reply
            } else {
                Incoming::Other
            };
        }
        if msg[3] == req[2] && msg[4] == req[3] {
            match msg[2] {
                ERROR_2 => return Incoming::Error2(msg[5]),
                ERROR_1 => return Incoming::Error1(msg[5]),
                _ => {}
            }
        }
    }
    if is_event(msg) {
        Incoming::Event
    } else {
        Incoming::Other
    }
}

/// Whether `msg` is something nobody asked for that Candela acts on: a receiver
/// notification, or a HID++ 2.0 event (software id 0).
pub(super) fn is_event(msg: &[u8]) -> bool {
    match msg.first() {
        Some(&SHORT) => {
            msg.len() >= SHORT_LEN
                && matches!(
                    msg[2],
                    UNPAIRED | CONNECTION | PAIRING_LOCK | RECEIVER_READY
                )
        }
        Some(&LONG) => {
            msg.len() >= LONG_LEN && msg[2] != ERROR_2 && msg[2] < 0x80 && msg[3] & 0x0F == 0
        }
        _ => false,
    }
}

/// Whether the 0x8081 reply `reply` belongs to the colour write `req`: function 1
/// echoes the four ids (0xFF for a refused one), 2 the first id, 6 the colour and
/// the first id. Several writes of one frame may wait at once.
pub(super) fn echoes(req: &[u8], reply: &[u8]) -> bool {
    if reply.len() < 8 || req.len() < LONG_LEN {
        return false;
    }
    match req[3] >> 4 {
        keys::FOUR => (0..4).all(|k| reply[4 + k] == req[4 + 4 * k] || reply[4 + k] == 0xFF),
        keys::RUN => reply[4] == req[4],
        keys::SAME => reply[4..8] == req[4..8],
        _ => true,
    }
}

/// A root lookup's answer: index and version, `None` when the feature is absent or
/// flagged hidden (0x40) or engineering (0x20), which host software leaves alone.
pub(super) fn lookup(reply: &[u8]) -> Option<(u8, u8)> {
    let (index, flags, version) = (reply[4], reply[5], reply[6]);
    (index != 0 && flags & 0x60 == 0).then_some((index, version))
}

/// Big-endian 16 bits at `at`.
pub(super) fn be16(m: &[u8], at: usize) -> u16 {
    u16::from_be_bytes([m[at], m[at + 1]])
}

/// A receiver's pairing record (register 0xB5, 0x20 + slot − 1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Pairing {
    pub wireless_id: u16,
    /// The receiver's numbering: 1 keyboard, 2 mouse, …
    pub kind: u8,
}

pub(super) fn pairing(reply: &[u8]) -> Option<Pairing> {
    (reply.len() >= LONG_LEN).then(|| Pairing {
        wireless_id: be16(reply, 7),
        kind: reply[11],
    })
}

/// A receiver's 0x41 notification, `10 slot 41 protocol flags id-low id-high`.
///
/// The offsets of section 4.10: radio protocol 3, flags 4, wireless id 5 and 6
/// (question 20, answered).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Connection {
    pub slot: u8,
    /// Radio protocol (0x04 Unifying; the LIGHTSPEED value is unknown).
    pub protocol: u8,
    /// Bit 6: the device is off or out of range.
    pub link_down: bool,
    /// Bits 0 to 3, the receiver's numbering.
    pub kind: u8,
    /// Little-endian in the notification.
    pub wireless_id: u16,
}

pub(super) fn connection(msg: &[u8]) -> Option<Connection> {
    (msg.len() >= SHORT_LEN && msg[0] == SHORT && msg[2] == CONNECTION).then(|| Connection {
        slot: msg[1],
        protocol: msg[3],
        link_down: msg[4] & 0x40 != 0,
        kind: msg[4] & 0x0F,
        wireless_id: u16::from_le_bytes([msg[5], msg[6]]),
    })
}

/// The slot of a 0x40 notification: byte 3 is 0x02 when the device is unpaired or
/// gone. The slot is checked again rather than given up for a single report.
pub(super) fn unpaired(msg: &[u8]) -> Option<u8> {
    (msg.len() >= SHORT_LEN && msg[0] == SHORT && msg[2] == UNPAIRED).then_some(msg[1])
}

/// Battery from 0x1004 function 1: percent, and charging when offset 6 isn't 0
/// (its other values are open question 12).
pub(super) fn battery_unified(r: &[u8]) -> Battery {
    Battery {
        percent: r[4].min(100),
        charging: r[6] != 0,
    }
}

/// Battery from 0x1000 function 0 (or its event): `None` while the level is
/// unknown (0). Statuses 1, 2 and 4 are charging; 3 is charged.
pub(super) fn battery_level(r: &[u8]) -> Option<Battery> {
    (r[4] != 0).then(|| Battery {
        percent: r[4].min(100),
        charging: matches!(r[6], 1 | 2 | 4),
    })
}

/// Battery from 0x1001 function 0: millivolts, and charging when external power
/// is present (bit 7) and bits 0 to 1 are 0. Section 10 shows "charging" instead
/// of a percent then; Candela's battery always has a percent, so the estimate goes
/// with the charging flag and reads high.
pub(super) fn battery_voltage(r: &[u8]) -> Battery {
    let flags = r[6];
    Battery {
        percent: percent_from_millivolts(be16(r, 4)),
        charging: flags & 0x80 != 0 && flags & 0x03 == 0,
    }
}

/// Battery from 0x1F20 function 0 (headsets): `None` when the reading isn't valid.
pub(super) fn headset_battery(r: &[u8]) -> Option<Battery> {
    (r[6] & 0x01 != 0).then(|| Battery {
        percent: percent_from_millivolts(be16(r, 4)),
        charging: r[6] & 0x02 != 0,
    })
}

/// The reader's rough lithium-ion curve: 3.50 V is 0 %, 3.75 V 50 %, 4.20 V 100 %,
/// linear between.
pub(super) fn percent_from_millivolts(mv: u16) -> u8 {
    let mv = f32::from(mv);
    let p = if mv <= 3750.0 {
        (mv - 3500.0) / 250.0 * 50.0
    } else {
        50.0 + (mv - 3750.0) / 450.0 * 50.0
    };
    p.clamp(0.0, 100.0).round() as u8
}

/// Main firmware from 0x0003 function 1, as dumps print it ("U1 09.00.B0006");
/// `None` for other entities.
pub(super) fn firmware(r: &[u8]) -> Option<String> {
    if r[4] != 0 {
        return None;
    }
    let prefix: String = r[5..8]
        .iter()
        .filter(|b| b.is_ascii_graphic())
        .map(|&b| char::from(b))
        .collect();
    Some(format!(
        "{prefix} {:02X}.{:02X}.B{:04X}",
        r[8],
        r[9],
        be16(r, 10)
    ))
}

/// ASCII text in a reply, up to the first NUL.
pub(super) fn text(bytes: &[u8]) -> String {
    bytes
        .iter()
        .take_while(|&&b| b != 0)
        .filter(|b| b.is_ascii() && !b.is_ascii_control())
        .map(|&b| char::from(b))
        .collect()
}

/// What a HID++ 2.0 error code means (section 5), for logs and notes.
pub(super) fn error_text(code: u8) -> &'static str {
    match code {
        1 => "failure",
        2 => "invalid argument",
        3 => "value out of range",
        4 => "hardware failure",
        5 => "not allowed now",
        6 => "no feature at that index",
        7 => "no such function",
        8 => "busy",
        9 => "unsupported",
        _ => "unknown error",
    }
}
