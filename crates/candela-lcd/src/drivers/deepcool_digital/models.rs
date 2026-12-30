//! The displays of section 2.1, the ids that are never opened (sections 2.1 and
//! 2.4), and how a unit's message form is decided when it is opened (2.2, 7.1).

use super::{DRIVER, VENDOR};
use crate::drivers::SupportedLcd;
use candela_drivers::hid_lamparray::descriptor::{self, Kind};

/// DeepCool's USB vendor id (section 2).
pub const DEEPCOOL: u16 = 0x3633;
/// The CH510 Mesh Digital's vendor and product id, a chip maker's (2.3).
pub const FMD: u16 = 0x34D3;
pub const CH510: u16 = 0x1100;
/// The only product string 34D3:1100 is opened with (2.1, 7.1 step 3).
pub const CH510_PRODUCT: &str = "FMD FT072 IAP";
/// The usage pages of the displays' collection, checked where the system reports
/// them (hidapi gives 0 when it can't tell). Section 2.2 says FF00; the descriptor
/// it publishes starts `06 FF 00`, which is usage page 00FF, as HID items are
/// little-endian and as Candela's reader and the systems read it. Both are taken
/// (question 17 of section 14), so the published unit isn't refused.
pub const USAGE_PAGES: [u16; 2] = [0xFF00, 0x00FF];
/// The usage of the displays' collection (2.2).
pub const USAGE: u16 = 0x0001;
/// The report id of every message but A-SE's and T's (section 3).
pub const REPORT_ID: u8 = 0x10;
/// The longest text a CH510 gets (4.10: `HLXDATA(100,999,0,0,F)` with CR LF).
pub const TEXT_MAX: usize = 24;

/// The message form a display takes: this description's variant letters (2.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    /// Three digits and a bar, report id 10 (4.1).
    A,
    /// The same message without a report id (4.1, decided by 2.2).
    ASe,
    /// Two digits (4.2).
    G,
    /// Two displays of three digits and a bar (4.3).
    C,
    /// Framed: power, temperature and load (4.5).
    L,
    /// Framed: power, temperature, load and clock (4.6).
    P,
    /// Framed: the same as P without its second constant (4.7).
    Q,
    /// Framed pages of a case (4.8).
    H,
    /// Framed 14 × 14 dots (4.9).
    M,
    /// A line of text (4.10).
    T,
}

impl Variant {
    /// The length byte (offset 4) of a framed message: the bytes from the command
    /// up to the checksum (4.4).
    pub fn length(self) -> Option<u8> {
        match self {
            Variant::L => Some(0x0B),
            Variant::P => Some(0x0D),
            Variant::Q => Some(0x0C),
            Variant::H => Some(0x23),
            Variant::M => Some(0x1D),
            _ => None,
        }
    }
}

/// One row of section 2.1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Model {
    pub vid: u16,
    pub pid: u16,
    pub name: &'static str,
    /// The variant the product id gives. The variant-A ids take A or A-SE by
    /// their report descriptor (2.2): see [`Form::new`].
    pub variant: Variant,
    /// The device kind of a framed message (offset 3, 4.4); 0 for the others.
    pub kind: u8,
    /// The LS SE: mode 4C shows a power in watts instead of a load (4.1).
    pub watts: bool,
}

const fn model(pid: u16, name: &'static str, variant: Variant, kind: u8) -> Model {
    Model {
        vid: DEEPCOOL,
        pid,
        name,
        variant,
        kind,
        watts: false,
    }
}

/// Section 2.1 in its order, with section 2.5's two variant-A ids after 2.1's.
pub const MODELS: &[Model] = &[
    model(0x0001, "AK400 Digital, AK400 Digital SE", Variant::A, 0),
    model(0x0002, "AK620 Digital, AK620 Digital SE", Variant::A, 0),
    model(0x0003, "AK500 Digital", Variant::A, 0),
    model(0x0004, "AK500S Digital, AK500S Digital SE", Variant::A, 0),
    Model {
        watts: true,
        ..model(0x0006, "LS520 SE Digital, LS720 SE Digital", Variant::A, 0)
    },
    // No public driver has these two (2.5).
    model(0x003B, "AK400 Digital (second id)", Variant::A, 0),
    model(0x003F, "Nebula AK400 Digital SE", Variant::A, 0),
    model(0x0008, "AG300, AG400, AG400 Plus, AG500, AG620 Digital", Variant::G, 0),
    model(0x0005, "CH560 Digital", Variant::C, 0),
    model(0x0007, "MORPHEUS", Variant::C, 0),
    model(0x0015, "CH360 Digital", Variant::C, 0),
    model(0x000A, "LD240, LD360", Variant::L, 0x01),
    model(0x0010, "AK400 Digital Pro", Variant::L, 0x02),
    model(0x0011, "AK500 Digital Pro", Variant::P, 0x04),
    model(0x0012, "AK620 Digital Pro", Variant::P, 0x04),
    model(0x000D, "LQ240, LQ360", Variant::Q, 0x08),
    model(0x000F, "ASSASSIN IV VC VISION", Variant::Q, 0x08),
    // In one project's list only, no owner report (2.3, question 12).
    model(
        0x001F,
        "ASSASSIN IV VC VISION (second id)",
        Variant::Q,
        0x08,
    ),
    model(0x0029, "AK620 G2 Digital Nyx", Variant::Q, 0x08),
    model(0x002A, "AK700 Digital Nyx", Variant::Q, 0x08),
    model(0x002B, "AK400 G2 Digital Nyx", Variant::Q, 0x08),
    model(0x002C, "AK500 G2 Digital Nyx", Variant::Q, 0x08),
    model(0x0013, "CH170 Digital", Variant::H, 0x06),
    model(0x0016, "CH270 Digital", Variant::H, 0x06),
    model(0x001B, "CH690 Digital", Variant::H, 0x06),
    model(0x000C, "LP240, LP360", Variant::M, 0x05),
    Model {
        vid: FMD,
        ..model(CH510, "CH510 Mesh Digital", Variant::T, 0)
    },
];

/// Ids this driver never opens and never writes to, with why: the picture screens
/// (two of them are [`super::super::deepcool_lcd`]'s, on raw USB) and the SPARTACUS controller of section 2.4, and the second CH560 id
/// (2.1). DeepCool ids that aren't in [`MODELS`] aren't opened
/// either: [`find`] doesn't know them.
pub const NEVER_OPENED: &[(u16, u16, &str)] = &[
    (DEEPCOOL, 0x0009, "the MYSTIQUE's picture screen"),
    (DEEPCOOL, 0x0026, "the LM series' picture screen"),
    (DEEPCOOL, 0x0027, "the SPARTACUS' picture screen"),
    (
        DEEPCOOL,
        0x002D,
        "the SPARTACUS controller drives a pump, fans and LEDs, not a display",
    ),
    (
        0x2E3C,
        0x4382,
        "a second CH560 id: another chip maker's id with no product string to check it by",
    ),
];

const COUNT: usize = MODELS.len();

/// [`MODELS`] as the LCD layer's detection table: DeepCool's displays on HID
/// interface 0 (2.1), the CH510 on whichever interface it has (not published).
pub const ENTRIES: [SupportedLcd; COUNT] = entries();

const fn entries() -> [SupportedLcd; COUNT] {
    let blank = SupportedLcd {
        driver: DRIVER,
        vendor: VENDOR,
        name: "",
        vid: 0,
        pid: 0,
        hid_interface: None,
        usb_bulk: false,
        experimental: true,
    };
    let mut out = [blank; COUNT];
    let mut i = 0;
    while i < COUNT {
        let m = &MODELS[i];
        out[i] = SupportedLcd {
            name: m.name,
            vid: m.vid,
            pid: m.pid,
            hid_interface: if m.vid == DEEPCOOL { Some(0) } else { None },
            ..blank
        };
        i += 1;
    }
    out
}

/// Why an id is never opened, if it is one of [`NEVER_OPENED`].
pub fn never_opened(vid: u16, pid: u16) -> Option<&'static str> {
    NEVER_OPENED
        .iter()
        .find(|&&(v, p, _)| (v, p) == (vid, pid))
        .map(|&(_, _, why)| why)
}

/// The display with these ids; never one of [`NEVER_OPENED`].
pub fn find(vid: u16, pid: u16) -> Option<&'static Model> {
    if never_opened(vid, pid).is_some() {
        return None;
    }
    MODELS.iter().find(|m| (m.vid, m.pid) == (vid, pid))
}

/// Whether an enumerated HID collection is a display this driver opens (7.1
/// steps 1 and 3): its ids are in section 2.1; on DeepCool's ids its usage page
/// and usage are FF00 (or 00FF, [`USAGE_PAGES`]) and 01 where the system reports
/// them; 34D3:1100 only with the product string [`CH510_PRODUCT`], exactly.
pub fn admit(
    vid: u16,
    pid: u16,
    usage_page: u16,
    usage: u16,
    product: Option<&str>,
) -> Result<&'static Model, String> {
    if let Some(why) = never_opened(vid, pid) {
        return Err(format!("{vid:04x}:{pid:04x} is never opened: {why}"));
    }
    let model = find(vid, pid)
        .ok_or_else(|| format!("{vid:04x}:{pid:04x} is not a display this driver knows"))?;
    if model.vid == DEEPCOOL
        && usage_page != 0
        && !(USAGE_PAGES.contains(&usage_page) && usage == USAGE)
    {
        return Err(format!(
            "collection {usage_page:04x}:{usage:04x} is not the display's (ff00:0001)"
        ));
    }
    if model.variant == Variant::T && product != Some(CH510_PRODUCT) {
        return Err(format!(
            "{vid:04x}:{pid:04x} is a chip maker's id: it is only taken for a CH510 Mesh Digital \
             with the product string {CH510_PRODUCT:?}, and this one has {product:?}"
        ));
    }
    Ok(model)
}

/// Everything about one opened unit that decides which messages it may get.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Form {
    pub vid: u16,
    pub pid: u16,
    pub variant: Variant,
    pub kind: u8,
    pub watts: bool,
    /// T: the length of the output report the text goes in (without the 00 in
    /// front, section 3). 0 for the others.
    pub text_len: usize,
}

impl Form {
    /// The form of a unit of `model` whose report descriptor is `desc`. The
    /// variant-A ids take A or A-SE by it (2.2), the CH510 the length of its
    /// output report (section 3); the others don't need it.
    pub fn new(model: &Model, desc: &[u8]) -> Result<Self, String> {
        let (variant, text_len) = match model.variant {
            Variant::A => (digits_variant(desc)?, 0),
            Variant::T => (Variant::T, text_report_len(desc)?),
            v => (v, 0),
        };
        Ok(Form {
            vid: model.vid,
            pid: model.pid,
            variant,
            kind: model.kind,
            watts: model.watts,
            text_len,
        })
    }

    /// Whether the unit needs its report descriptor read to know its form.
    pub fn needs_descriptor(model: &Model) -> bool {
        matches!(model.variant, Variant::A | Variant::T)
    }
}

/// The variant of a unit with a variant-A id, from its report descriptor, read
/// item by item as section 2.2 says: a Report ID item with the value 10 means A,
/// no Report ID item at all means A-SE, and report ids without 10 leave the unit
/// closed (no such unit is known).
///
/// Where 2.2 is silent (question 21), the safest choice: a descriptor that can't be
/// read, or that declares no output report for that form (report 10 for A; for
/// A-SE, one without a report id), leaves the unit closed too, so nothing goes to a
/// device whose reports aren't the ones described.
pub fn digits_variant(desc: &[u8]) -> Result<Variant, String> {
    let (fields, ids) = descriptor::parse_with_ids(desc)
        .map_err(|e| format!("its report descriptor can't be read: {e}"))?;
    let (variant, report) = if ids.is_empty() {
        (Variant::ASe, 0)
    } else if ids.contains(&REPORT_ID) {
        (Variant::A, REPORT_ID)
    } else {
        let listed: Vec<String> = ids.iter().map(|id| format!("{id:02X}")).collect();
        return Err(format!(
            "its report descriptor has report ids ({}) but not 10, which no known unit has, \
             so it is left closed",
            listed.join(", ")
        ));
    };
    if !fields
        .iter()
        .any(|f| f.kind == Kind::Output && f.report == report)
    {
        return Err(format!(
            "its report descriptor has no output report {report:02X} for the display's messages"
        ));
    }
    Ok(variant)
}

/// The length of the CH510's text report: its output report, which has no report
/// id (section 3). Where the description is silent (questions 8 and 18), the safest
/// choice: a descriptor that declares report ids, or whose output report is too
/// short for the longest text ([`TEXT_MAX`]), leaves the case closed.
pub fn text_report_len(desc: &[u8]) -> Result<usize, String> {
    let (fields, ids) = descriptor::parse_with_ids(desc)
        .map_err(|e| format!("its report descriptor can't be read: {e}"))?;
    if !ids.is_empty() {
        return Err(
            "its report descriptor declares report ids, and the text is known to go without \
             one (section 3), so it is left closed"
                .into(),
        );
    }
    let bits = fields
        .iter()
        .filter(|f| f.kind == Kind::Output)
        .map(|f| f.end())
        .max()
        .unwrap_or(0);
    let len = bits.div_ceil(8) as usize;
    if len < TEXT_MAX {
        return Err(format!(
            "its output report has {len} bytes, fewer than the longest text ({TEXT_MAX})"
        ));
    }
    Ok(len)
}
