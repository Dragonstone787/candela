//! Live pictures on the X870E Extreme's panel when it runs the community's patched
//! firmware 0109, from
//! [docs/protocols/asus-rog-lcd-streaming.md](../../../../../docs/protocols/asus-rog-lcd-streaming.md).
//! The driver ([`super::AsusRogLcd`]) does the sending; this holds what streaming
//! adds: the record of patched panels, the packets and the frame layout.
//!
//! The panel can't be asked whether it runs the patch (it reports 0109 either
//! way), and on stock firmware the live mode tears and runs the panel out of image
//! memory. So the live mode exists only for a panel in the service's record
//! ([`set_patched_panels`]): Candela's own firmware update put the patched file on
//! it. Never for the Glacial's panel.
//!
//! Frames: 720×1280 portrait, blue-green-red-alpha (alpha `FF`), top row first,
//! exactly 3 686 400 bytes, announced with `7F 03 <length LE>` (reply `EC 7F 00`
//! within 500 ms) and sent as one bulk transfer on endpoint `0x02`, with no
//! acknowledgement; at least 200 ms between one frame's data and the next
//! announcement.

use super::firmware::is_extreme;
use super::{CMD_SET_MODE, CMD_SIZE, DRIVER, HEIGHT, REPORT_LEN, WIDTH, report};
use crate::device::{FrameFormat, LcdInfo, LiveCaps};
use crate::frame::Frame;
use crate::transport::stable_tail;
use std::sync::Mutex;
use std::time::Duration;

/// Mode byte of `51`: live frames.
pub(super) const MODE_LIVE: u8 = 0x20;
/// Kind byte of `7F`: one live frame.
pub(super) const SIZE_FRAME: u8 = 0x03;
/// Bytes of one frame.
pub const FRAME_LEN: usize = WIDTH as usize * HEIGHT as usize * 4;
/// Pause after entering the live mode, before the queue is emptied.
pub(super) const ENTER_PAUSE: Duration = Duration::from_millis(100);
/// How long the panel may take to answer a frame's announcement.
pub(super) const ANNOUNCE_WAIT: Duration = Duration::from_millis(500);
/// Timeout of one frame's bulk transfer.
pub(super) const FRAME_TIMEOUT: Duration = Duration::from_secs(2);
/// Least time from one frame's data to the next announcement: the description's
/// tear-free pause; nothing faster is documented.
pub(super) const FRAME_GAP: Duration = Duration::from_millis(200);
/// The default rate: the description's 250 ms pause plus about the transfer.
pub(super) const DEFAULT_FPS: f32 = 3.0;
pub(super) const MAX_FPS: f32 = 4.0;

/// An unchanged picture is sent again after this long. The panel says nothing when
/// it leaves the live mode by itself (a USB suspend, a reset of its own); a picture
/// is the only thing the description allows sending meanwhile, and one that fails is
/// noticed. Long enough to be no load: a picture takes about 0.3 s.
pub const LIVE_REFRESH: Duration = Duration::from_secs(30);

/// What a panel in the record can do. The service also reads it to keep the settings
/// of a dashboard editable on a panel that isn't in the record (now).
pub fn live_caps() -> LiveCaps {
    LiveCaps {
        max_fps: MAX_FPS,
        default_fps: DEFAULT_FPS,
        format: FrameFormat::Raw,
    }
}

/// The key of a panel without a serial number: the one Extreme on this PC.
const ANY_PANEL: &str = "panel";

/// The Extreme's panel's USB ids as screen ids have them.
const EXTREME_IDS: &str = "0b05:1c83";

/// Panels (by [`panel_key`]) the service's record says run the patched firmware.
static PATCHED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// The key a panel is recorded under: its USB serial number when it has one, else
/// the one Extreme on this PC.
pub fn panel_key(serial: Option<&str>) -> String {
    match serial.map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) => format!("serial:{s}"),
        None => ANY_PANEL.into(),
    }
}

/// The service's record of patched panels; drivers opened afterwards read it.
pub fn set_patched_panels(keys: &[String]) {
    *PATCHED.lock().unwrap_or_else(|e| e.into_inner()) = keys.to_vec();
}

/// Ids of the screens with saved settings (see [`set_saved_screens`]).
static SAVED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// The ids of the screens with saved settings: how a panel whose serial number can't
/// be read keeps its id when the record doesn't name it by a serial number.
pub fn set_saved_screens(ids: impl IntoIterator<Item = String>) {
    *SAVED.lock().unwrap_or_else(|e| e.into_inner()) = ids.into_iter().collect();
}

/// Who a panel is: what its id and the record go by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    /// The last part of its id.
    pub tail: String,
    /// Its serial number, as read now or, if that failed, as the record has it.
    pub serial: Option<String>,
    /// Its serial number couldn't be read now; who it is comes from what was saved.
    pub recalled: bool,
}

/// Who the Extreme's panel at `location` is. Windows sometimes gives no serial number
/// for a while (the panel busy or still starting, as at boot). Without help it would
/// be a stranger then: another id, so none of its settings, and not in the record, so
/// no live pictures. When it is the only Extreme here (`only`) it is the one Candela
/// knows: the one the record names by its serial number, else the one with saved
/// settings under a serial number. A serial number that was read always counts as it
/// is, so another panel never passes for the recorded one.
///
/// `usb` is the serial number Windows noted when the panel was plugged in
/// ([`usb_serial`]). It comes before the one the panel is asked for each time (`read`):
/// on the owner's PC that answer was another one once, while Windows' was the
/// recorded one all along, so the panel passed for a stranger. The two may differ in
/// upper and lower case, so the spelling known from before is kept.
pub fn identify(read: Option<&str>, usb: Option<&str>, location: &str, only: bool) -> Identity {
    let record = PATCHED.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let saved = SAVED.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let read = clean(read);
    let known = clean(usb).map(|usb| spelled(usb, read, &record, &saved));
    identify_among(known.as_deref().or(read), location, only, &record, &saved)
}

fn clean(serial: Option<&str>) -> Option<&str> {
    serial.map(str::trim).filter(|s| !s.is_empty())
}

/// Windows' serial number `usb` as it was spelled before: by the record, a saved
/// screen's id or the panel itself.
fn spelled(usb: &str, read: Option<&str>, record: &[String], saved: &[String]) -> String {
    let recorded = record.iter().filter_map(|k| k.strip_prefix("serial:"));
    let before = saved.iter().filter_map(|id| extreme_tail(id));
    recorded.chain(before).chain(read).find(|s| s.eq_ignore_ascii_case(usb)).unwrap_or(usb).to_string()
}

/// The serial number in the instance id Windows gave a panel's USB device
/// (`USB\VID_0B05&PID_1C83\0123456789AB`). `None` for a device without one, whose
/// last part names its port and has an `&`, and for a USB port as Linux names it.
pub fn usb_serial(instance: &str) -> Option<&str> {
    let mut parts = instance.split('\\');
    let (bus, _, tail) = (parts.next()?, parts.next()?, parts.next()?);
    let serial = bus.eq_ignore_ascii_case("USB") && !tail.is_empty() && !tail.contains('&') && parts.next().is_none();
    serial.then_some(tail)
}

fn identify_among(read: Option<&str>, location: &str, only: bool, record: &[String], saved: &[String]) -> Identity {
    let read = clean(read);
    let as_read = Identity {
        tail: stable_tail(read, location),
        serial: read.map(str::to_string),
        recalled: false,
    };
    if read.is_some() || !only {
        return as_read;
    }
    if let [one] = record
        && let Some(serial) = one.strip_prefix("serial:")
    {
        return Identity {
            tail: stable_tail(Some(serial), location),
            serial: Some(serial.to_string()),
            recalled: true,
        };
    }
    // A tail made from a path begins with what stands for its leading slashes; it
    // says where a panel sat, not which one it is.
    let mut tails = saved
        .iter()
        .filter_map(|id| extreme_tail(id))
        .filter(|t| !t.is_empty() && !t.starts_with('_'));
    match (tails.next(), tails.next()) {
        (Some(tail), None) => Identity { tail: tail.to_string(), serial: None, recalled: true },
        _ => as_read,
    }
}

/// Whether a screen id is an Extreme's panel's.
pub fn is_extreme_id(id: &str) -> bool {
    extreme_tail(id).is_some()
}

/// Whether an Extreme's panel's id was made from its path, its serial number unread.
pub fn is_path_id(id: &str) -> bool {
    extreme_tail(id).is_some_and(|t| t.starts_with('_'))
}

fn extreme_tail(id: &str) -> Option<&str> {
    id.strip_prefix(DRIVER)?.strip_prefix(':')?.strip_prefix(EXTREME_IDS)?.strip_prefix(':')
}

/// Whether this screen is an Extreme's panel the record lists. The Glacial's never
/// is.
pub fn recorded_patched(info: &LcdInfo) -> bool {
    if !is_extreme(info) {
        return false;
    }
    let keys = PATCHED.lock().unwrap_or_else(|e| e.into_inner());
    let key = panel_key(info.serial.as_deref());
    keys.iter().any(|k| *k == key || k == ANY_PANEL)
}

/// What the record says of a panel, for the log: a lost record and one that names
/// another panel are different troubles.
pub(super) fn record_note(patched: bool) -> &'static str {
    if patched {
        "in the record of streaming firmware"
    } else if PATCHED.lock().unwrap_or_else(|e| e.into_inner()).is_empty() {
        "not in the record of streaming firmware, which is empty"
    } else {
        "not in the record of streaming firmware, which names another panel"
    }
}

/// Packet builders, for the driver and the tests.
pub mod packets {
    use super::*;

    pub fn enter_live() -> [u8; REPORT_LEN] {
        report(CMD_SET_MODE, &[MODE_LIVE])
    }

    pub fn announce_frame() -> [u8; REPORT_LEN] {
        let mut p = report(CMD_SIZE, &[SIZE_FRAME]);
        p[3..7].copy_from_slice(&(FRAME_LEN as u32).to_le_bytes());
        p
    }
}

/// A 720×1280 frame as the panel takes it: blue, green, red, alpha `FF`, top row
/// first. `None` for any other size.
pub fn to_bgra(frame: &Frame) -> Option<Vec<u8>> {
    if (frame.width(), frame.height()) != (WIDTH, HEIGHT) {
        return None;
    }
    let mut out = Vec::with_capacity(FRAME_LEN);
    for px in frame.rgba().chunks_exact(4) {
        out.extend_from_slice(&[px[2], px[1], px[0], 0xFF]);
    }
    (out.len() == FRAME_LEN).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PATH: &str = "/dev/hidraw3";

    fn who(read: Option<&str>, only: bool, record: &[&str], saved: &[&str]) -> (String, Option<String>, bool) {
        let own = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let i = identify_among(read, PATH, only, &own(record), &own(saved));
        (i.tail, i.serial, i.recalled)
    }

    #[test]
    fn a_panel_whose_serial_cannot_be_read_keeps_its_id() {
        let by_path = ("_dev_hidraw3".to_string(), None, false);
        // From the record, in full.
        assert_eq!(who(None, true, &["serial:A B"], &[]), ("A_B".into(), Some("A B".into()), true));
        // Recorded as "the one Extreme" (updated from update mode), or not at all:
        // from the settings saved for it.
        let saved = ["asus_rog_lcd:0b05:1c83:ABC", "asus_rog_lcd:0b05:1c83:_dev_hidraw1", "lianli_hid_lcd:0416:7391:Z"];
        assert_eq!(who(None, true, &["panel"], &saved), ("ABC".into(), None, true));
        assert_eq!(who(Some(""), true, &[], &saved), ("ABC".into(), None, true));
        // Settings of two panels, of a Glacial, or none: who it is stays open.
        assert_eq!(who(None, true, &[], &["asus_rog_lcd:0b05:1c83:ABC", "asus_rog_lcd:0b05:1c83:DEF"]), by_path);
        assert_eq!(who(None, true, &[], &["asus_rog_lcd:0b05:1d93:ABC"]), by_path);
        assert_eq!(who(None, true, &["serial:A", "serial:B"], &[]), by_path);
        // Two panels here.
        assert_eq!(who(None, false, &["serial:A"], &saved), by_path);
        // One that was read counts as it is.
        assert_eq!(who(Some(" XYZ "), true, &["serial:ABC"], &saved), ("XYZ".into(), Some("XYZ".into()), false));
    }
}
