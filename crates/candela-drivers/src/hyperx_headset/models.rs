//! The headsets, by their dongles' USB ids, and which settings Candela offers on
//! each line.
//!
//! The ids are HyperHeadset's (<https://github.com/LennardKittner/HyperHeadset>,
//! commit 45757661fdd7bfcd53601f4ca347c5cf7b505a9d, MIT, see the module docs of
//! [`super`]): the `VENDOR_IDS` and `PRODUCT_IDS` of its model files in
//! `src/devices/`, taken as the vendor and product pairs its udev rules
//! (`99-HyperHeadset.rules`) list, plus 0951:0b92, which its Cloud II Wireless
//! file and `old_cloud_2_doc/Headset_protocol.md` name. The pairs its tables only
//! make by crossing every vendor with every product id (03f0:1718,
//! 03f0:1749, 03f0:16c4, 03f0:1723 and 0951:0e90) belong to no known headset and
//! are left out: HP's vendor id has keyboards and mice of its own.
//!
//! The settings are those HyperHeadset sends on each line and shows working: its
//! testers' reports (issues 13, 26 and 27), `old_cloud_2_doc/` and the packet
//! captures its Cloud III S Wireless commits describe.

use super::protocol::Line;

/// Kingston's vendor id, on HyperX products until HP bought HyperX.
pub(super) const KINGSTON: u16 = 0x0951;
/// HP's vendor id, on HyperX products since.
pub(super) const HP: u16 = 0x03F0;

/// One dongle (or headset on its cable) by its USB ids.
#[derive(Clone, Copy, Debug)]
pub(super) struct Model {
    pub vid: u16,
    pub pid: u16,
    /// Without "HyperX".
    pub name: &'static str,
    pub line: Line,
}

const fn m(vid: u16, pid: u16, name: &'static str, line: Line) -> Model {
    Model {
        vid,
        pid,
        name,
        line,
    }
}

/// Every headset Candela opens.
pub(super) const MODELS: [Model; 20] = [
    m(KINGSTON, 0x1718, "Cloud II Wireless", Line::CloudII),
    m(KINGSTON, 0x0B92, "Cloud II Wireless", Line::CloudII),
    m(KINGSTON, 0x16EA, "Cloud Flight S", Line::CloudII),
    m(KINGSTON, 0x16EB, "Cloud Flight S", Line::CloudII),
    m(HP, 0x018B, "Cloud II Wireless", Line::CloudIIDts),
    m(HP, 0x0696, "Cloud II Wireless", Line::CloudIIDts),
    m(HP, 0x0D93, "Cloud Stinger 2 Wireless", Line::CloudIIDts),
    m(HP, 0x069F, "Cloud II Core Wireless", Line::CloudIICore),
    m(HP, 0x0995, "Cloud II Core Wireless", Line::CloudIICore),
    m(HP, 0x05B7, "Cloud III Wireless", Line::CloudIII),
    m(HP, 0x0C9D, "Cloud III Wireless", Line::CloudIII),
    // On Linux this dongle passes on no reports unless the kernel's USB quirk `r`
    // is set for it (Linux 7.2 and later; HyperHeadset's issue 36): see
    // docs/linux-permissions.md and the device's notes.
    m(HP, 0x06BE, "Cloud III S Wireless", Line::CloudIIIS),
    m(HP, 0x02CC, "Cloud III S Wireless", Line::CloudIIIS),
    m(HP, 0x1743, "Cloud Alpha Wireless", Line::CloudAlpha),
    m(HP, 0x1765, "Cloud Alpha Wireless", Line::CloudAlpha),
    m(HP, 0x098D, "Cloud Alpha Wireless", Line::CloudAlpha),
    m(HP, 0x0E90, "Cloud Flight Wireless", Line::CloudFlight),
    m(KINGSTON, 0x1749, "Cloud Flight Wireless", Line::CloudFlight),
    m(KINGSTON, 0x16C4, "Cloud Flight Wireless", Line::CloudFlight),
    m(KINGSTON, 0x1723, "Cloud Flight Wireless", Line::CloudFlight),
];

/// The model with these USB ids.
pub(super) fn find(vid: u16, pid: u16) -> Option<&'static Model> {
    MODELS.iter().find(|m| m.vid == vid && m.pid == pid)
}

/// A setting Candela offers, by its option key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Setting {
    Sidetone,
    SidetoneLevel,
    AutoOff,
    MicMute,
    VoicePrompts,
    NoiseGate,
    /// A band of the Cloud III S' equaliser, 0 to 9.
    EqBand(u8),
}

impl Line {
    /// The settings Candela offers on this line, in the order they are shown:
    ///
    /// - Cloud II Wireless (Kingston era) and Cloud Flight S: sidetone on or off
    ///   and the auto-off, the two settings `FEATURE_CAPABILITIES.md` lists as
    ///   writable (the microphone's mute is its button's alone there).
    /// - Cloud II Wireless (HP era) and Cloud Stinger 2 Wireless: sidetone, its
    ///   level and the auto-off. The source's mute command is left out: its own
    ///   `FEATURE_CAPABILITIES.md` says the mute is the button's alone, and no
    ///   tester reports it working.
    /// - Cloud II Core Wireless: sidetone, its level (-5 to 5), the auto-off, the
    ///   microphone's mute and the noise gate (issue 27).
    /// - Cloud III Wireless: sidetone, its level, the auto-off and the
    ///   microphone's mute (issue 13).
    /// - Cloud III S Wireless: sidetone, the auto-off, the microphone's mute,
    ///   voice prompts and the 10-band equaliser (captures of NGENUITY).
    /// - Cloud Alpha Wireless: sidetone, the auto-off, the microphone's mute and
    ///   voice prompts (issue 26; its sidetone level doesn't work there).
    /// - Cloud Flight Wireless: none; it only reports.
    pub(super) fn settings(self) -> Vec<Setting> {
        use Setting::*;
        let mut v = match self {
            Line::CloudII => vec![Sidetone, AutoOff],
            Line::CloudIIDts => vec![Sidetone, SidetoneLevel, AutoOff],
            Line::CloudIICore => vec![Sidetone, SidetoneLevel, AutoOff, MicMute, NoiseGate],
            Line::CloudIII => vec![Sidetone, SidetoneLevel, AutoOff, MicMute],
            Line::CloudIIIS => vec![Sidetone, AutoOff, MicMute, VoicePrompts],
            Line::CloudAlpha => vec![Sidetone, AutoOff, MicMute, VoicePrompts],
            Line::CloudFlight => Vec::new(),
        };
        if self == Line::CloudIIIS {
            v.extend((0..super::protocol::EQ_BANDS).map(EqBand));
        }
        v
    }

    /// Whether the headset is asked for this setting. Where it isn't (the Cloud
    /// II Wireless' and Cloud III Wireless' sidetone, the equaliser), Candela
    /// shows what it last sent, or what the headset answered to that.
    pub(super) fn asks(self, s: Setting) -> bool {
        use super::protocol::Query;
        let q = match s {
            Setting::Sidetone => Query::Sidetone,
            Setting::SidetoneLevel => Query::SidetoneLevel,
            Setting::AutoOff => Query::AutoOff,
            Setting::MicMute => Query::Mute,
            Setting::VoicePrompts => Query::VoicePrompts,
            Setting::NoiseGate => Query::NoiseGate,
            Setting::EqBand(_) => return false,
        };
        self.queries().contains(&q)
    }

    /// The auto-off choices, in minutes (HyperHeadset's, up to the line's
    /// limit); 0: never.
    pub(super) fn auto_off_minutes(self) -> Vec<u8> {
        [0, 5, 10, 15, 20, 30, 40, 60]
            .into_iter()
            .filter(|&m| m <= self.max_minutes())
            .collect()
    }

    /// Whether the headset reports that its microphone is plugged in.
    pub(super) fn reports_mic(self) -> bool {
        self.queries()
            .contains(&super::protocol::Query::MicConnected)
    }
}
