//! Recognition (section 7, Open, steps 1 to 6): what Candela may do with an
//! FF60/61 interface before it sends anything, and whether the version reply
//! makes it a board this driver knows.
//!
//! Nothing on this interface proves that a device runs VIA: QMK boards use raw
//! HID for other tools too, and other firmware shares the usage page (section
//! 11). So the version read goes only to boards that carry the Vial marker in
//! their serial number, to boards on the list of known VIA boards (the Sharkoon
//! entries of [`super::SUPPORTED`]), and to boards the user turned on with a
//! device rule. Every other FF60/61 device is only named as a possible VIA
//! keyboard.

use super::port::{Reply, UNHANDLED, hex};
use crate::SupportedDevice;
use crate::hid_lamparray::descriptor::{self, APPLICATION, Kind};

/// In the serial-number string of every Vial build (section 7, Open, step 3).
pub(super) const VIAL_MARKER: &str = "vial:f64c2b3c";
/// In the serial-number string of the Vial bootloader, which is never opened.
pub(super) const BOOTLOADER_MARKER: &str = "vibl:d4f8159c";
/// QMK's raw HID usage page and usage (section 3).
pub(super) const PAGE: u16 = 0xFF60;
pub(super) const USAGE: u16 = 0x61;
/// The bits of each report: 32 bytes.
const REPORT_BITS: u32 = 32 * 8;

/// What can be read of a device without opening it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Seen<'a> {
    pub vid: u16,
    pub pid: u16,
    pub serial: Option<&'a str>,
    pub bluetooth: bool,
}

impl Seen<'_> {
    pub(super) fn vial_marker(&self) -> bool {
        self.serial.is_some_and(|s| s.contains(VIAL_MARKER))
    }
}

/// Why Candela may send a board the version read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Probe {
    /// Its serial number carries the Vial marker.
    VialMarker,
    /// Its USB ids are on the list of known VIA boards.
    Listed,
    /// The user turned it on: a device rule has it opened as a listed board.
    Chosen,
}

/// What may be done with an interface before anything is sent (steps 1 and 3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Before {
    /// Never open it, and why.
    Refuse(String),
    /// Possibly a VIA keyboard: send it nothing until the user turns it on.
    Unprobed,
    /// Probe it with the version read.
    Probe(Probe),
}

/// Whether `vid:pid` is on the list of known VIA boards.
pub(super) fn listed(vid: u16, pid: u16) -> bool {
    super::SUPPORTED
        .iter()
        .any(|e| !e.any_vendor() && e.vid == vid && e.pid == Some(pid))
}

/// Steps 1 and 3. `entry` is the entry the device is opened as: this driver's
/// entry for any maker, a listed board's, or a listed board's that a device rule
/// names (then the device's own ids differ from it).
pub(super) fn before_sending(seen: &Seen<'_>, entry: &SupportedDevice) -> Before {
    if seen.serial.is_some_and(|s| s.contains(BOOTLOADER_MARKER)) {
        return Before::Refuse(
            "this is the Vial bootloader, not a keyboard; Candela never opens it".into(),
        );
    }
    if seen.bluetooth {
        return Before::Refuse(
            "it is connected over Bluetooth, where no source describes VIA; connect the USB \
             cable"
                .into(),
        );
    }
    if seen.vial_marker() {
        Before::Probe(Probe::VialMarker)
    } else if listed(seen.vid, seen.pid) {
        Before::Probe(Probe::Listed)
    } else if !entry.any_vendor() {
        Before::Probe(Probe::Chosen)
    } else {
        Before::Unprobed
    }
}

/// Step 2: in its FF60/61 collection the interface must have one input and one
/// output report, both 32 bytes and without a report id, and nothing else
/// (section 3). Anything else isn't QMK's raw interface. The description doesn't
/// say whether more may share the collection (section 14, question 15), so this
/// is the stricter reading.
pub(super) fn check_reports(desc: &[u8]) -> Result<(), String> {
    let fields = descriptor::parse(desc).map_err(|e| format!("its report descriptor: {e}"))?;
    let usage = (u32::from(PAGE) << 16) | u32::from(USAGE);
    // Each report's kind, id and length in bits.
    let mut reports: Vec<(Kind, u8, u32)> = Vec::new();
    for f in fields.iter().filter(|f| {
        f.collections
            .first()
            .is_some_and(|c| c.kind == APPLICATION && c.usage == usage)
    }) {
        match reports
            .iter_mut()
            .find(|(kind, id, _)| *kind == f.kind && *id == f.report)
        {
            Some((_, _, bits)) => *bits = (*bits).max(f.end()),
            None => reports.push((f.kind, f.report, f.end())),
        }
    }
    reports.sort_unstable();
    if reports
        == [
            (Kind::Input, 0, REPORT_BITS),
            (Kind::Output, 0, REPORT_BITS),
        ]
    {
        return Ok(());
    }
    if reports.is_empty() {
        return Err("its report descriptor has no FF60/61 collection".into());
    }
    let found: Vec<String> = reports
        .iter()
        .map(|(kind, id, bits)| {
            let id = if *id == 0 {
                String::new()
            } else {
                format!(" with report id {id}")
            };
            format!("{kind:?} report of {} bits{id}", bits)
        })
        .collect();
    Err(format!(
        "its FF60/61 collection has {}, not QMK's 32-byte input and output reports",
        found.join(", ")
    ))
}

/// The lighting layout a version brings (step 6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Layout {
    /// Protocol 11 to 13: channels (4.2).
    Channels,
    /// Protocol 9 with the Vial marker: Vial's layout (4.3).
    Vial,
}

/// Steps 5 and 6: the version reply (`None`: none came, after one retry), and
/// what it makes of the board. `Err` says why Candela sends nothing more.
pub(super) fn judge_version(
    reply: Option<&Reply>,
    vial_marker: bool,
) -> Result<(u16, Layout), String> {
    let Some(r) = reply else {
        return Err(
            "no reply to the protocol-version read (01), sent twice: not a VIA board".into(),
        );
    };
    if r[0] == UNHANDLED {
        return Err(format!(
            "it answers QMK's raw interface but not VIA (reply {})",
            hex(r)
        ));
    }
    if r[0] != super::gate::VERSION {
        return Err(format!(
            "its reply to the version read isn't VIA's (reply {})",
            hex(r)
        ));
    }
    let version = u16::from_be_bytes([r[1], r[2]]);
    match version {
        0x000B..=0x000D => Ok((version, Layout::Channels)),
        0x0009 if vial_marker => Ok((version, Layout::Vial)),
        0x0009 => Err(
            "it speaks VIA protocol 9 without the Vial marker: older QMK, whose lighting requests \
             may reach the board's own code, so Candela leaves it alone"
                .into(),
        ),
        v => Err(format!(
            "it speaks VIA protocol {v}, which this version of Candela doesn't know (reply {})",
            hex(r)
        )),
    }
}
