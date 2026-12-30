//! The products of section 2: their USB ids, the collections Candela opens, which
//! part of the frame grid they use (section 9), and the ids that are never opened.

use crate::SupportedDevice;

/// Wooting's vendor id, on current firmware.
pub(super) const VID_WOOTING: u16 = 0x31E3;
/// Atmel's vendor id, which the old firmware of the One and the Two uses. Many
/// other products share it (section 2), so only FF01 and FF02 are Wooting's.
pub(crate) const VID_ATMEL: u16 = 0x03EB;
/// The old firmware's update mode, under Atmel's vendor id (section 2): never opened.
pub(crate) const UPDATE_MODE: [u16; 2] = [0x2402, 0x2403];

/// The settings collection of G1 and G2 boards (section 2).
pub(super) const PAGE_SETTINGS: u16 = 0x1337;
/// The settings collection of G3 boards.
pub(super) const PAGE_SETTINGS_G3: u16 = 0xFF55;
/// The press-depth collections (section 10.1): for later, never opened.
#[cfg(test)]
pub(super) const PAGES_DEPTH: [u16; 2] = [0xFF54, 0xFF53];

/// How many product ids a current board has: its base id plus 0, 1 or 2 for its
/// gamepad setting (section 2). Low digits 3 to F are never accepted.
pub(super) const GAMEPAD_IDS: u16 = 3;

/// Which part of the 6 × 21 frame grid a board uses (section 9).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Form {
    /// 9.1: the Two family.
    Full,
    /// 9.2: the One.
    Tenkeyless,
    /// 9.3: the 60HE family.
    Sixty,
    /// 9.4: the 80HE, and the 80HE+ (assumed the same, open question 14).
    Eighty,
    /// 9.5: the UwU RGB keypad.
    Keypad,
}

/// One product of section 2.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Model {
    /// Its name after "Wooting".
    pub name: &'static str,
    /// Its name in the hardware list, which also tells the old firmware apart.
    pub listed: &'static str,
    pub vid: u16,
    /// Its product id; on current firmware the base id (section 2).
    pub pid: u16,
    pub form: Form,
    /// Section 2's "split" mark: on G2, when no descriptor tells, a frame goes
    /// out in four pieces (section 4.4).
    pub split: bool,
    /// It has LEDs. The plain UwU hasn't, and isn't opened for lighting.
    pub lit: bool,
    /// It comes with the split-space-bar layouts too (layout codes 3 and 4).
    pub split_space: bool,
}

impl Model {
    const fn new(name: &'static str, pid: u16, form: Form) -> Self {
        Self {
            name,
            listed: name,
            vid: VID_WOOTING,
            pid,
            form,
            split: false,
            lit: true,
            split_space: false,
        }
    }

    /// The same product on old firmware, under Atmel's vendor id.
    const fn old(self, pid: u16, listed: &'static str) -> Self {
        Self {
            vid: VID_ATMEL,
            pid,
            listed,
            ..self
        }
    }

    const fn split(self) -> Self {
        Self {
            split: true,
            ..self
        }
    }

    const fn unlit(self) -> Self {
        Self { lit: false, ..self }
    }

    const fn split_space(self) -> Self {
        Self {
            split_space: true,
            ..self
        }
    }

    /// Its product ids: one on old firmware, three on current firmware.
    pub fn pids(&self) -> std::ops::RangeInclusive<u16> {
        if self.vid == VID_ATMEL {
            self.pid..=self.pid
        } else {
            self.pid..=self.pid + (GAMEPAD_IDS - 1)
        }
    }

    /// The number of G1 colour parts it takes (section 4.5): the One's LED
    /// numbers end at 95, in part 3, as the SDK sends them; the Two's at 116.
    pub fn g1_parts(&self) -> u8 {
        if self.form == Form::Tenkeyless { 4 } else { 5 }
    }
}

/// Section 2's table, old firmware first.
pub(super) const MODELS: &[Model] = &[
    Model::new("One", 0x1100, Form::Tenkeyless).old(0xFF01, "One (old firmware)"),
    Model::new("Two", 0x1200, Form::Full).old(0xFF02, "Two (old firmware)"),
    Model::new("One", 0x1100, Form::Tenkeyless),
    Model::new("Two", 0x1200, Form::Full),
    Model::new("Two Lekker Edition", 0x1210, Form::Full),
    Model::new("Two HE", 0x1220, Form::Full),
    Model::new("Two HE (ARM)", 0x1230, Form::Full).split(),
    Model::new("60HE", 0x1300, Form::Sixty),
    Model::new("60HE (ARM)", 0x1310, Form::Sixty).split(),
    Model::new("60HE+", 0x1320, Form::Sixty).split(),
    Model::new("60HE v2", 0x1340, Form::Sixty).split_space(),
    Model::new("80HE", 0x1400, Form::Eighty),
    Model::new("80HE+", 0x1410, Form::Eighty),
    Model::new("UwU", 0x1500, Form::Keypad).unlit(),
    Model::new("UwU RGB", 0x1510, Form::Keypad).split(),
];

/// The product with these USB ids: exactly section 2's ids, no other low digit.
pub(super) fn find(vid: u16, pid: u16) -> Option<&'static Model> {
    MODELS
        .iter()
        .find(|m| m.vid == vid && m.pids().contains(&pid))
}

/// Why a device with these USB ids is never opened, if it is one of them (section
/// 2, last table, and section 11): update mode, other products under Atmel's
/// vendor id, unknown Wooting ids (perhaps a bootloader), and the plain UwU,
/// which has no LEDs. Checked against the real ids, also when a device rule
/// matched them.
pub(super) fn never_open(vid: u16, pid: u16) -> Option<String> {
    match (vid, find(vid, pid)) {
        (_, Some(m)) if m.lit => None,
        (_, Some(m)) => Some(format!(
            "{vid:04x}:{pid:04x} is the Wooting {}, which has no LEDs; Candela doesn't open it for \
             lighting",
            m.name
        )),
        (VID_ATMEL, None) if UPDATE_MODE.contains(&pid) => Some(format!(
            "{vid:04x}:{pid:04x} is a Wooting keyboard in firmware-update mode; Candela never \
             opens it"
        )),
        (VID_ATMEL, None) => Some(format!(
            "{vid:04x}:{pid:04x} is not a Wooting keyboard (Atmel's vendor id is shared with many \
             other products); Candela never opens it"
        )),
        (VID_WOOTING, None) => Some(format!(
            "{vid:04x}:{pid:04x} is no Wooting product Candela knows, perhaps one in update mode; \
             Candela never opens it"
        )),
        _ => Some(format!(
            "{vid:04x}:{pid:04x} is not a Wooting id; this driver never opens it"
        )),
    }
}

/// Entries in [`supported`]: one per id and settings page of every lit product.
pub(super) const ENTRIES: usize = count();

const fn count() -> usize {
    let mut n = 0;
    let mut i = 0;
    while i < MODELS.len() {
        let m = &MODELS[i];
        if m.lit {
            n += if m.vid == VID_ATMEL {
                1
            } else {
                2 * GAMEPAD_IDS as usize
            };
        }
        i += 1;
    }
    n
}

const fn entry(driver: &'static str, m: &Model, pid: u16, page: u16) -> SupportedDevice {
    SupportedDevice {
        driver,
        vendor: "Wooting",
        name: m.listed,
        vid: m.vid,
        pid: Some(pid),
        interface: None,
        usage_page: Some(page),
        usage: None,
        collection: None,
        experimental: true,
    }
}

/// The detection entries: every lit product's ids, each on its settings page
/// only (section 2: match on the usage page; no source gives interface
/// numbers). Old firmware has the G1 page alone; current firmware is G2 or G3
/// by its firmware version, so both pages. The press-depth pages never match.
pub(super) const fn supported(driver: &'static str) -> [SupportedDevice; ENTRIES] {
    let blank = entry(driver, &MODELS[0], 0, PAGE_SETTINGS);
    let mut out = [blank; ENTRIES];
    let mut n = 0;
    let mut i = 0;
    while i < MODELS.len() {
        let m = &MODELS[i];
        if m.lit && m.vid == VID_ATMEL {
            out[n] = entry(driver, m, m.pid, PAGE_SETTINGS);
            n += 1;
        } else if m.lit {
            let mut k = 0;
            while k < GAMEPAD_IDS {
                out[n] = entry(driver, m, m.pid + k, PAGE_SETTINGS);
                out[n + 1] = entry(driver, m, m.pid + k, PAGE_SETTINGS_G3);
                n += 2;
                k += 1;
            }
        }
        i += 1;
    }
    out
}
