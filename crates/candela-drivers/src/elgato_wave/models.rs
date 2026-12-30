//! The Wave models Candela opens, by USB product id, and how each one is reached
//! (description sections 2 and 3.1).

/// Elgato's USB vendor id.
pub const VID: u16 = 0x0FD9;

/// Ids a Wave device has while its firmware is being updated (the Wave:3's update
/// mode, the Dock MK.2 during an update). Candela never opens them (section 11).
pub const UPDATE_MODE: [u16; 2] = [0x0071, 0x00C8];

/// The models of section 2 whose ids are confirmed. Ids only one source names (007C,
/// 0088, 00A2, 008F) are left out, and so are the other Elgato devices nearby (0084
/// Stream Deck+, 00C6, 00AC).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Model {
    Wave1,
    Wave3,
    Neo,
    WaveXlr,
    XlrDock,
    Wave3Mk2,
    XlrMk2,
    DockMk2,
    Pro,
}

/// How a model's settings travel (section 3.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// Form A: class requests to interface 3, index 3303, the block in the value.
    ClassInterface,
    /// Form B: class requests to the device, index 3300, value 0000 (the Neo).
    ClassDevice,
    /// Form C: vendor requests to interface 3, index bank × 256 + 03, the block in
    /// the value.
    Vendor,
}

impl Model {
    pub const ALL: [Model; 9] = [
        Model::Wave1,
        Model::Wave3,
        Model::Neo,
        Model::WaveXlr,
        Model::XlrDock,
        Model::Wave3Mk2,
        Model::XlrMk2,
        Model::DockMk2,
        Model::Pro,
    ];

    pub const fn pid(self) -> u16 {
        match self {
            Model::Wave1 => 0x006E,
            Model::Wave3 => 0x0070,
            Model::Neo => 0x0098,
            Model::WaveXlr => 0x007D,
            Model::XlrDock => 0x00A6,
            Model::Wave3Mk2 => 0x00CA,
            Model::XlrMk2 => 0x00B6,
            Model::DockMk2 => 0x00C7,
            Model::Pro => 0x00B4,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Model::Wave1 => "Wave:1",
            Model::Wave3 => "Wave:3",
            Model::Neo => "Wave Neo",
            Model::WaveXlr => "Wave XLR",
            Model::XlrDock => "XLR Dock",
            Model::Wave3Mk2 => "Wave:3 MK.2",
            Model::XlrMk2 => "Wave XLR MK.2",
            Model::DockMk2 => "XLR Dock MK.2",
            Model::Pro => "Wave XLR Pro",
        }
    }

    pub fn from_pid(pid: u16) -> Option<Model> {
        Model::ALL.into_iter().find(|m| m.pid() == pid)
    }

    pub const fn form(self) -> Form {
        match self {
            Model::Wave1 | Model::Wave3 | Model::WaveXlr | Model::XlrDock => Form::ClassInterface,
            Model::Neo => Form::ClassDevice,
            Model::Wave3Mk2 | Model::XlrMk2 | Model::DockMk2 | Model::Pro => Form::Vendor,
        }
    }

    /// The banks its vendor requests may use, in the order they are tried: the Dock
    /// MK.2 moved from 01 to 02 with firmware 1.0.15, so it is probed (section 7.1).
    pub const fn banks(self) -> &'static [u8] {
        match self {
            Model::XlrMk2 => &[0x02],
            Model::DockMk2 => &[0x01, 0x02],
            Model::Wave3Mk2 | Model::Pro => &[0x01],
            _ => &[],
        }
    }

    /// Interface 3 is claimed on every model but the Neo, whose interface 3 belongs
    /// to the HID driver; its requests go to the device and claim nothing.
    pub const fn claims_interface(self) -> bool {
        !matches!(self, Model::Neo)
    }

    /// The MK.2 family (not the Pro).
    pub const fn mk2(self) -> bool {
        matches!(self, Model::Wave3Mk2 | Model::XlrMk2 | Model::DockMk2)
    }

    /// The models Candela reaches on Windows, through Elgato's driver library: the
    /// first generation. The MK.2 family's and the Pro's requests (form C) would
    /// need a call of the library nobody has used on a Wave, so they are left out
    /// in this version (`elgato-wave-windows.md` sections 1 and 3.6).
    pub const fn on_windows(self) -> bool {
        matches!(self, Model::Wave1 | Model::Wave3 | Model::Neo | Model::WaveXlr | Model::XlrDock)
    }
}

/// The model a USB device is, if Candela opens it: Elgato's vendor id, a confirmed
/// product id, and never an update-mode id.
pub fn opened(vid: u16, pid: u16) -> Option<Model> {
    if vid != VID || UPDATE_MODE.contains(&pid) {
        return None;
    }
    Model::from_pid(pid)
}

/// A firmware version: major, minor, patch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Firmware(pub u8, pub u8, pub u8);

impl std::fmt::Display for Firmware {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

/// From 1.0.15 the XLR MK.2 and Dock MK.2 run the equaliser and dynamics on the
/// unit, and ClipGuard moved within settings byte 2 (section 4.7).
pub const MK2_NEW: Firmware = Firmware(1, 0, 15);
/// The Wave:3 MK.2's own numbering for the same step.
pub const WAVE3_MK2_NEW: Firmware = Firmware(0, 2, 3);
/// The Pro's firmware the description was made with: its equaliser is described
/// from this version on, its ClipGuard bit on this version only (section 14,
/// questions 14 and 19).
pub const PRO_DESCRIBED: Firmware = Firmware(1, 0, 14);

impl Model {
    /// Whether the equaliser and the dynamics run on the unit with this firmware,
    /// so that Candela offers them (section 4.7).
    pub fn processing_on_unit(self, fw: Option<Firmware>) -> bool {
        let Some(fw) = fw else { return false };
        match self {
            Model::XlrMk2 | Model::DockMk2 => fw >= MK2_NEW,
            Model::Wave3Mk2 => fw >= WAVE3_MK2_NEW,
            Model::Pro => fw >= PRO_DESCRIBED,
            _ => false,
        }
    }

    /// Whether Candela offers the expander's and compressor's own settings
    /// (settings bytes 3–9 and 11–17): on the MK.2 family where the dynamics run on
    /// the unit, the table of section 1 says, all three models alike (section 14,
    /// question 28). Not on the Pro, whose table offers only the two switches
    /// (question 29).
    pub fn dynamics_settings(self, fw: Option<Firmware>) -> bool {
        self.mk2() && self.processing_on_unit(fw)
    }
}
