//! The headsets' packets, line by line: the queries and settings Candela sends,
//! what their replies and the headsets' own reports say, and the allow-list every
//! packet passes right before it goes out.
//!
//! Ported from HyperHeadset (<https://github.com/LennardKittner/HyperHeadset>,
//! commit 45757661fdd7bfcd53601f4ca347c5cf7b505a9d, MIT, Copyright (c) 2023
//! Lennard Kittner; the licence is in the module docs of [`super`]): the packet
//! layouts, command ids and reply parsers of `src/devices/cloud_ii_wireless.rs`,
//! `cloud_ii_wireless_dts.rs`, `cloud_ii_core_wireless.rs`,
//! `cloud_iii_wireless.rs`, `cloud_iii_s_wireless.rs`, `cloud_alpha_wireless.rs`
//! and `cloud_flight_wireless.rs` (the Cloud Flight's battery table among them),
//! the charging states and the order of the queries of `src/devices/mod.rs`.
//! Value ranges HyperHeadset leaves open come from its `old_cloud_2_doc/`
//! (sidetone level 0 to 100, the Cloud II Wireless' auto-off up to 30 minutes).
//!
//! Only what Candela sends is built here; every other message of those files
//! (pairing, the identity key, colours, firmware, playback mute, the settings
//! HyperHeadset doesn't show working) has no builder, and the allow-list refuses
//! it.

use std::fmt;

/// The HID report the source reads replies into: longer than any of them.
pub(super) const READ_LEN: usize = 256;

/// The highest auto-off any line takes, in minutes (HyperHeadset's choices go up
/// to an hour).
const MAX_MINUTES: u8 = 60;
/// The Cloud II Wireless' auto-off: 0 to 30 minutes (`FEATURE_CAPABILITIES.md`).
const MAX_MINUTES_CLOUD_II: u8 = 30;
/// The equaliser's range, in hundredths of a dB (`cloud_iii_s_wireless.rs`).
pub(super) const EQ_LIMIT: i16 = 1200;
/// The Cloud III S' equaliser bands.
pub(super) const EQ_BANDS: u8 = 10;

/// The Kingston-era Cloud II Wireless' packet: report 06, then a fixed header up
/// to byte 14, the command at byte 15 and its value at byte 16.
const CLOUD_II_HEADER: [u8; 15] = [
    0x06, 0x00, 0x02, 0x00, 0x9A, 0x00, 0x00, 0x68, 0x4A, 0x8E, 0x0A, 0x00, 0x00, 0x00, 0xBB,
];
/// The Cloud III S' header for a query (byte 3 is 1) and for a setting (0).
const CLOUD_III_S_GET: [u8; 5] = [0x0C, 0x02, 0x03, 0x01, 0x00];
const CLOUD_III_S_SET: [u8; 5] = [0x0C, 0x02, 0x03, 0x00, 0x00];

/// The Cloud Flight's battery voltages (mV) and the charge they stand for.
const FLIGHT_MILLIVOLTS: [u16; 20] = [
    3328, 3584, 3674, 3704, 3732, 3744, 3754, 3764, 3774, 3784, 3794, 3804, 3824, 3840, 3860, 3890,
    3910, 3940, 3960, 3970,
];
const FLIGHT_PERCENT: [u8; 20] = [
    5, 10, 15, 20, 25, 30, 35, 40, 45, 50, 55, 60, 65, 70, 75, 80, 85, 90, 95, 100,
];

/// The protocol families, one per model file of HyperHeadset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Line {
    /// `cloud_ii_wireless.rs`: the Cloud II Wireless of the Kingston era and the
    /// Cloud Flight S. 62-byte output report 06; replies on report 0B. An input
    /// report 06 is asked for before every write.
    CloudII,
    /// `cloud_ii_wireless_dts.rs`: the Cloud II Wireless of the HP era and the
    /// Cloud Stinger 2 Wireless. 20-byte report `06 FF BB`.
    CloudIIDts,
    /// `cloud_ii_core_wireless.rs`: the Cloud II Core Wireless. 64-byte report 66.
    CloudIICore,
    /// `cloud_iii_wireless.rs`: the Cloud III Wireless. 62-byte report 66.
    CloudIII,
    /// `cloud_iii_s_wireless.rs`: the Cloud III S Wireless. 64-byte report 0C;
    /// it also reports on 0D (notifications) and 05 (the microphone).
    CloudIIIS,
    /// `cloud_alpha_wireless.rs`: the Cloud Alpha Wireless. 64-byte report `21 BB`.
    CloudAlpha,
    /// `cloud_flight_wireless.rs`: the Cloud Flight Wireless. 64-byte report
    /// `21 FF`; it reports power on 64 and the microphone on 65.
    CloudFlight,
}

/// What Candela asks a headset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Query {
    /// Whether the headset is connected to its dongle. On the Cloud II Wireless
    /// (Kingston era) this is the source's "get mute" query (command 1), whose
    /// reply carries the connection.
    Status,
    Charging,
    Battery,
    AutoOff,
    Mute,
    MicConnected,
    Sidetone,
    SidetoneLevel,
    VoicePrompts,
    NoiseGate,
}

/// A setting Candela writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Write {
    Sidetone(bool),
    /// 0 to 100, or -5 to 5 on the Cloud II Core Wireless.
    SidetoneLevel(i16),
    /// Minutes; 0: never.
    AutoOff(u8),
    Mute(bool),
    VoicePrompts(bool),
    NoiseGate(bool),
    /// One band (0 is 32 Hz, 9 is 16 kHz) of the Cloud III S' equaliser, in
    /// hundredths of a dB.
    EqBand {
        band: u8,
        centi_db: i16,
    },
}

/// A headset's charging state (`ChargingStatus` in the source).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Charge {
    NotCharging,
    Charging,
    Full,
    Error,
}

impl Charge {
    fn from_byte(b: u8) -> Self {
        match b {
            0 => Charge::NotCharging,
            1 => Charge::Charging,
            2 => Charge::Full,
            _ => Charge::Error,
        }
    }
}

/// What a report from the headset says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Event {
    Connected(bool),
    Battery(u8),
    Charging(Charge),
    Muted(bool),
    MicConnected(bool),
    /// Minutes; 0: never.
    AutoOff(u16),
    Sidetone(bool),
    SidetoneLevel(i16),
    VoicePrompts(bool),
    NoiseGate(bool),
}

impl Line {
    /// The length of every packet Candela sends on this line, report id included.
    pub(super) fn len(self) -> usize {
        match self {
            Line::CloudII | Line::CloudIII => 62,
            Line::CloudIIDts => 20,
            Line::CloudIICore | Line::CloudIIIS | Line::CloudAlpha | Line::CloudFlight => 64,
        }
    }

    /// The id of the report Candela writes (its first byte).
    pub(super) fn report_id(self) -> u8 {
        match self {
            Line::CloudII | Line::CloudIIDts => 0x06,
            Line::CloudIICore | Line::CloudIII => 0x66,
            Line::CloudIIIS => 0x0C,
            Line::CloudAlpha | Line::CloudFlight => 0x21,
        }
    }

    /// The source asks for input report 06 before every write
    /// (`CloudIIWireless::prepare_write`), and ignores whether that works.
    pub(super) fn asks_input_first(self) -> bool {
        self == Line::CloudII
    }

    /// The queries of a status round, in the source's order
    /// (`Device::get_query_packets`), without those Candela never sends: the Cloud
    /// II Wireless DTS's connection query (it resets the headset, unmuting it),
    /// pairing, colour, the identity key, playback mute and surround, the Cloud
    /// III Wireless' sidetone queries (the source reads nothing from their
    /// replies) and the Cloud Alpha Wireless' sidetone level (not offered).
    pub(super) fn queries(self) -> &'static [Query] {
        use Query::*;
        match self {
            Line::CloudII => &[Charging, Battery, AutoOff, Status],
            Line::CloudIIDts => &[
                Charging,
                Battery,
                AutoOff,
                Mute,
                MicConnected,
                Sidetone,
                SidetoneLevel,
            ],
            Line::CloudIICore => &[
                Status,
                Charging,
                Battery,
                AutoOff,
                Mute,
                MicConnected,
                Sidetone,
                SidetoneLevel,
                NoiseGate,
            ],
            Line::CloudIII => &[Status, Charging, Battery, AutoOff, Mute],
            Line::CloudIIIS => &[
                Status,
                Charging,
                Battery,
                AutoOff,
                Mute,
                Sidetone,
                VoicePrompts,
            ],
            Line::CloudAlpha => &[
                Status,
                Charging,
                Battery,
                AutoOff,
                Mute,
                MicConnected,
                Sidetone,
                VoicePrompts,
            ],
            Line::CloudFlight => &[Battery],
        }
    }

    /// Whether the headset's connection to its dongle is asked for and answered
    /// (the status query); otherwise a reply to any query says it is there.
    pub(super) fn reports_status(self) -> bool {
        self.queries().contains(&Query::Status)
    }

    /// The query that asks whether a headset that went away is back: the status
    /// query, else the battery.
    pub(super) fn probe(self) -> Query {
        if self.reports_status() {
            Query::Status
        } else {
            Query::Battery
        }
    }

    /// The highest auto-off this line takes, in minutes.
    pub(super) fn max_minutes(self) -> u8 {
        if self == Line::CloudII {
            MAX_MINUTES_CLOUD_II
        } else {
            MAX_MINUTES
        }
    }

    /// The sidetone level's range, where the line offers one.
    pub(super) fn level_range(self) -> Option<(i16, i16)> {
        match self {
            Line::CloudIIDts | Line::CloudIII => Some((0, 100)),
            Line::CloudIICore => Some((-5, 5)),
            _ => None,
        }
    }

    /// The packet of a query, if this line has it.
    pub(super) fn query(self, q: Query) -> Option<Vec<u8>> {
        use Query::*;
        let cmd = match (self, q) {
            (Line::CloudII, Charging) => 3,
            (Line::CloudII, Battery) => 2,
            (Line::CloudII, AutoOff) => 26,
            (Line::CloudII, Status) => 1,
            (Line::CloudIIDts, Charging) => 3,
            (Line::CloudIIDts, Battery) => 2,
            (Line::CloudIIDts, AutoOff) => 7,
            (Line::CloudIIDts, Mute) => 5,
            (Line::CloudIIDts, MicConnected) => 8,
            (Line::CloudIIDts, Sidetone) => 6,
            (Line::CloudIIDts, SidetoneLevel) => 11,
            (Line::CloudIICore | Line::CloudIII, Status) => 130,
            (Line::CloudIICore | Line::CloudIII, Charging) => 138,
            (Line::CloudIICore | Line::CloudIII, Battery) => 137,
            (Line::CloudIICore | Line::CloudIII, AutoOff) => 133,
            (Line::CloudIICore | Line::CloudIII, Mute) => 134,
            (Line::CloudIICore, MicConnected) => 140,
            (Line::CloudIICore, Sidetone) => 132,
            (Line::CloudIICore, SidetoneLevel) => 136,
            (Line::CloudIICore, NoiseGate) => 141,
            (Line::CloudIIIS, Status) => 0x02,
            (Line::CloudIIIS, Charging) => 0x48,
            (Line::CloudIIIS, Battery) => 0x06,
            (Line::CloudIIIS, AutoOff) => 0x4B,
            (Line::CloudIIIS, Mute) => 0x04,
            (Line::CloudIIIS, Sidetone) => 0x16,
            (Line::CloudIIIS, VoicePrompts) => 0x14,
            (Line::CloudAlpha, Status) => 3,
            (Line::CloudAlpha, Charging) => 12,
            (Line::CloudAlpha, Battery) => 11,
            (Line::CloudAlpha, AutoOff) => 7,
            (Line::CloudAlpha, Mute) => 10,
            (Line::CloudAlpha, MicConnected) => 8,
            (Line::CloudAlpha, Sidetone) => 5,
            (Line::CloudAlpha, VoicePrompts) => 9,
            (Line::CloudFlight, Battery) => 5,
            _ => return None,
        };
        Some(self.packet(cmd, &[]))
    }

    /// The packet of a setting, if this line offers it and the value is in range.
    pub(super) fn write(self, w: Write) -> Option<Vec<u8>> {
        let on = |b: bool| u8::from(b);
        let (cmd, value): (u8, Vec<u8>) = match (self, w) {
            (_, Write::AutoOff(m)) if m > self.max_minutes() => return None,
            (_, Write::SidetoneLevel(l)) => {
                let (lo, hi) = self.level_range()?;
                if !(lo..=hi).contains(&l) {
                    return None;
                }
                let cmd = match self {
                    Line::CloudIIDts => 35,
                    _ => 5,
                };
                // The Cloud II Core takes a signed byte.
                (cmd, vec![l as i8 as u8])
            }
            (Line::CloudII, Write::AutoOff(m)) => (24, vec![m]),
            (Line::CloudII, Write::Sidetone(b)) => (25, vec![on(b)]),
            (Line::CloudIIDts, Write::AutoOff(m)) => (34, vec![m]),
            (Line::CloudIIDts, Write::Sidetone(b)) => (33, vec![on(b)]),
            (Line::CloudIICore | Line::CloudIII, Write::Sidetone(b)) => (1, vec![on(b)]),
            (Line::CloudIICore | Line::CloudIII, Write::AutoOff(m)) => (2, vec![m]),
            (Line::CloudIICore | Line::CloudIII, Write::Mute(b)) => (3, vec![on(b)]),
            (Line::CloudIICore, Write::NoiseGate(b)) => (15, vec![on(b)]),
            (Line::CloudIIIS, Write::Mute(b)) => (0x01, vec![on(b)]),
            (Line::CloudIIIS, Write::Sidetone(b)) => (0x0D, vec![on(b)]),
            (Line::CloudIIIS, Write::VoicePrompts(b)) => (0x0B, vec![on(b)]),
            (Line::CloudIIIS, Write::AutoOff(m)) => {
                // Seconds, big-endian.
                (0x4A, (u16::from(m) * 60).to_be_bytes().to_vec())
            }
            (Line::CloudIIIS, Write::EqBand { band, centi_db }) => {
                if band >= EQ_BANDS || !(-EQ_LIMIT..=EQ_LIMIT).contains(&centi_db) {
                    return None;
                }
                let [hi, lo] = centi_db.to_be_bytes();
                (0x5F, vec![band, hi, lo])
            }
            (Line::CloudAlpha, Write::AutoOff(m)) => (18, vec![m]),
            (Line::CloudAlpha, Write::Mute(b)) => (21, vec![on(b)]),
            (Line::CloudAlpha, Write::Sidetone(b)) => (16, vec![on(b)]),
            (Line::CloudAlpha, Write::VoicePrompts(b)) => (19, vec![on(b)]),
            _ => return None,
        };
        Some(self.packet_set(cmd, &value))
    }

    /// A query's packet: the line's header, the command and zeros.
    fn packet(self, cmd: u8, value: &[u8]) -> Vec<u8> {
        let mut p = vec![0u8; self.len()];
        let at = match self {
            Line::CloudII => {
                p[..15].copy_from_slice(&CLOUD_II_HEADER);
                15
            }
            Line::CloudIIDts => {
                p[..3].copy_from_slice(&[0x06, 0xFF, 0xBB]);
                3
            }
            Line::CloudIICore | Line::CloudIII => {
                p[0] = 0x66;
                1
            }
            Line::CloudIIIS => {
                p[..5].copy_from_slice(&CLOUD_III_S_GET);
                5
            }
            Line::CloudAlpha => {
                p[..2].copy_from_slice(&[0x21, 0xBB]);
                2
            }
            Line::CloudFlight => {
                p[..2].copy_from_slice(&[0x21, 0xFF]);
                2
            }
        };
        p[at] = cmd;
        p[at + 1..at + 1 + value.len()].copy_from_slice(value);
        p
    }

    /// A setting's packet: as a query's, but the Cloud III S marks it a setting.
    fn packet_set(self, cmd: u8, value: &[u8]) -> Vec<u8> {
        let mut p = self.packet(cmd, value);
        if self == Line::CloudIIIS {
            p[..5].copy_from_slice(&CLOUD_III_S_SET);
        }
        p
    }

    /// What a report from the headset says (the source's
    /// `get_event_from_device_response`). Reports it reads nothing from (firmware
    /// version, pairing, colour, surround, buttons) say nothing.
    pub(super) fn parse(self, r: &[u8]) -> Vec<Event> {
        // The source reads into a zeroed buffer longer than any report.
        let at = |i: usize| r.get(i).copied().unwrap_or(0);
        let minutes = |m: u8| Event::AutoOff(u16::from(m));
        let ev = match self {
            Line::CloudII => match at(0) {
                0x0B if at(2) == 0xBB => match at(3) {
                    1 => Event::Connected(matches!(at(4), 1 | 4)),
                    2 => Event::Battery(at(7)),
                    3 => Event::Charging(Charge::from_byte(at(4))),
                    8 => Event::Muted(at(4) == 1),
                    25 => Event::Sidetone(at(4) == 1),
                    26 => minutes(at(4)),
                    _ => return Vec::new(),
                },
                _ => return Vec::new(),
            },
            Line::CloudIIDts => {
                if (at(0), at(1), at(2)) != (0x06, 0xFF, 0xBB) {
                    return Vec::new();
                }
                match at(3) {
                    3 => Event::Charging(Charge::from_byte(at(4))),
                    8 => Event::MicConnected(at(4) == 1),
                    2 => Event::Battery(at(7)),
                    7 => minutes(at(4)),
                    32 | 5 => Event::Muted(at(4) == 1),
                    6 | 33 => Event::Sidetone(at(4) == 1),
                    11 => Event::SidetoneLevel(i16::from(at(4))),
                    1 => Event::Connected(matches!(at(4), 1 | 4)),
                    _ => return Vec::new(),
                }
            }
            Line::CloudIICore => {
                if at(0) != 0x66 {
                    return Vec::new();
                }
                match at(1) {
                    138 | 12 => Event::Charging(Charge::from_byte(at(2))),
                    140 | 7 => Event::MicConnected(at(2) == 1),
                    137 | 13 if at(2) != 0 || at(3) != 0 => Event::Battery(at(4)),
                    133 | 2 => minutes(at(2)),
                    3 | 134 | 10 => Event::Muted(at(2) == 1),
                    132 | 1 | 9 => Event::Sidetone(at(2) == 1),
                    136 | 5 => {
                        // A signed byte, -5 to 5; anything else reads as 0.
                        let v = at(2);
                        Event::SidetoneLevel(if v >= 251 || v <= 5 {
                            i16::from(v as i8)
                        } else {
                            0
                        })
                    }
                    130 | 11 => Event::Connected(at(2) == 1),
                    141 | 15 => Event::NoiseGate(at(2) == 1),
                    _ => return Vec::new(),
                }
            }
            Line::CloudIII => {
                if at(0) != 0x66 {
                    return Vec::new();
                }
                match at(1) {
                    134 | 10 => Event::Muted(at(2) == 1),
                    130 | 11 => Event::Connected(at(2) == 1),
                    138 | 12 => Event::Charging(Charge::from_byte(at(2))),
                    137 | 13 if at(2) != 0 || at(3) != 0 => Event::Battery(at(4)),
                    133 => minutes(at(2)),
                    _ => return Vec::new(),
                }
            }
            Line::CloudIIIS => match at(0) {
                0x05 => Event::Muted(at(1) & 0x02 != 0),
                // A reply; FF: the dongle had no answer.
                0x0C if at(6) != 0xFF => match at(5) {
                    0x02 => Event::Connected(at(6) == 2),
                    0x04 => Event::Muted(at(6) == 1),
                    0x06 => Event::Battery(at(6)),
                    0x14 => Event::VoicePrompts(at(6) == 1),
                    0x16 => Event::Sidetone(at(6) == 1),
                    0x48 => Event::Charging(Charge::from_byte(at(6))),
                    // Seconds, big-endian; shown in whole minutes, as the source does.
                    0x4B => Event::AutoOff(u16::from_be_bytes([at(6), at(7)]) / 60),
                    _ => return Vec::new(),
                },
                // A notification.
                0x0D => match at(4) {
                    1 => Event::Battery(at(5)),
                    3 => Event::Muted(at(5) == 1),
                    5 => Event::Sidetone(at(5) == 1),
                    10 => Event::Charging(Charge::from_byte(at(5))),
                    12 => Event::Connected(at(5) == 1),
                    _ => return Vec::new(),
                },
                _ => return Vec::new(),
            },
            Line::CloudAlpha => {
                if (at(0), at(1)) != (0x21, 0xBB) {
                    return Vec::new();
                }
                match at(2) {
                    38 | 12 => Event::Charging(Charge::from_byte(at(3))),
                    8 => Event::MicConnected(at(3) == 1),
                    37 | 11 => Event::Battery(at(3)),
                    18 | 7 => minutes(at(3)),
                    21 | 35 | 10 => Event::Muted(at(3) == 1),
                    16 | 34 | 5 => Event::Sidetone(at(3) == 1),
                    36 | 3 => Event::Connected(at(3) == 2),
                    19 | 9 => Event::VoicePrompts(at(3) == 1),
                    _ => return Vec::new(),
                }
            }
            Line::CloudFlight => match (at(0), at(1), at(2)) {
                (0x64, 1 | 3, _) => Event::Connected(true),
                (0x65, m, _) => Event::Muted(m == 4),
                (0x21, 0xFF, 5) => return flight_battery(at(3), at(4)),
                _ => return Vec::new(),
            },
        };
        vec![ev]
    }
}

/// The Cloud Flight's battery reply: charging above a voltage, else the charge
/// from the voltage table.
fn flight_battery(hi: u8, lo: u8) -> Vec<Event> {
    if (hi == 16 && lo >= 20) || hi >= 17 {
        return vec![Event::Charging(Charge::Charging)];
    }
    let mv = u16::from_be_bytes([hi, lo]);
    let i = match FLIGHT_MILLIVOLTS.binary_search(&mv) {
        Ok(i) => i,
        Err(0) => 0,
        Err(i) => i - 1,
    };
    vec![
        Event::Battery(FLIGHT_PERCENT[i]),
        Event::Charging(Charge::NotCharging),
    ]
}

/// What a packet is, for the allow-list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Message {
    Query(Query),
    Write(Write),
}

impl fmt::Display for Message {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Message::Query(q) => write!(f, "query {q:?}"),
            Message::Write(w) => write!(f, "setting {w:?}"),
        }
    }
}

/// Every setting a line could carry in `bytes`, read from where its value sits:
/// the allow-list rebuilds each and keeps the one that matches byte for byte.
fn candidates(line: Line, bytes: &[u8]) -> Vec<Write> {
    let at = |i: usize| bytes.get(i).copied().unwrap_or(0);
    let value = match line {
        Line::CloudII => at(16),
        Line::CloudIIDts => at(4),
        Line::CloudIICore | Line::CloudIII => at(2),
        Line::CloudIIIS => at(6),
        Line::CloudAlpha | Line::CloudFlight => at(3),
    };
    let mut v = vec![
        Write::Sidetone(value == 1),
        Write::Mute(value == 1),
        Write::VoicePrompts(value == 1),
        Write::NoiseGate(value == 1),
        Write::AutoOff(value),
        Write::SidetoneLevel(if line == Line::CloudIICore {
            i16::from(value as i8)
        } else {
            i16::from(value)
        }),
    ];
    if line == Line::CloudIIIS {
        let seconds = u16::from_be_bytes([at(6), at(7)]);
        if seconds % 60 == 0 && seconds / 60 <= u16::from(MAX_MINUTES) {
            v.push(Write::AutoOff((seconds / 60) as u8));
        }
        v.push(Write::EqBand {
            band: at(6),
            centi_db: i16::from_be_bytes([at(7), at(8)]),
        });
    }
    v
}

/// The allow-list: `bytes` must be, byte for byte, one of the queries of the
/// line's round or one of the settings Candela offers on it, with a value in
/// range. Called by the only write, right before it.
pub(super) fn allowed(line: Line, bytes: &[u8]) -> Result<Message, String> {
    if bytes.len() != line.len() {
        return Err(format!(
            "{} bytes where the {line:?} line takes {}",
            bytes.len(),
            line.len()
        ));
    }
    if let Some(q) = line
        .queries()
        .iter()
        .find(|&&q| line.query(q).as_deref() == Some(bytes))
    {
        return Ok(Message::Query(*q));
    }
    candidates(line, bytes)
        .into_iter()
        .find(|&w| line.write(w).as_deref() == Some(bytes))
        .map(Message::Write)
        .ok_or_else(|| format!("{} isn't on the {line:?} line's allow-list", hex(bytes)))
}

/// The first bytes of a packet in hex, for messages.
pub(super) fn hex(bytes: &[u8]) -> String {
    let end = bytes
        .iter()
        .rposition(|&b| b != 0)
        .map_or(1, |i| i + 1)
        .min(bytes.len());
    let mut s: Vec<String> = bytes[..end].iter().map(|b| format!("{b:02x}")).collect();
    if end < bytes.len() {
        s.push(format!("(+{} zeros)", bytes.len() - end));
    }
    s.join(" ")
}
