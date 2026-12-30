//! Linux: the ALSA control interface of USB sound cards (`/dev/snd/controlC*`).
//!
//! The USB audio driver makes a USB audio device's feature-unit and mixer-unit
//! controls ALSA mixer controls, named the ALSA way (source, direction,
//! function: "Sidetone Playback Volume", "Mic Capture Switch", "Auto Gain
//! Control"); alsamixer shows the same ones. This lists a USB card's mixer
//! controls with their ranges, values and decibels (from the control's TLV), and
//! reads and writes one, through the control device's ioctls as the kernel's
//! `sound/asound.h` defines them, called through libc: no alsa-lib. Cards that
//! aren't on USB (onboard, HDMI, Bluetooth) are never opened.
//!
//! Whether a USB device is a headset comes from its own descriptors, which sysfs
//! shows to everyone (`descriptors` of the USB device): the terminal types of its
//! audio control interface ([`super::HEADSET_TERMINALS`]). Looking for the devices
//! ([`super::System::find`]) reads sysfs only; listing their controls opens each
//! USB card's control device to read.
//!
//! The names, the decibels, the terminals and the port are worked out by plain
//! functions, tested everywhere; the ioctls only run on Linux.

use super::{Flow, Kind, Range, words};
use std::path::Path;

/// TLV types (`sound/tlv.h`).
const TLVT_CONTAINER: u32 = 0;
const TLVT_DB_SCALE: u32 = 1;
const TLVT_DB_RANGE: u32 = 3;
const TLVT_DB_MINMAX: u32 = 4;
const TLVT_DB_MINMAX_MUTE: u32 = 5;
/// The step of a dB scale is its low 16 bits; bit 16 says its bottom is mute.
const TLV_DB_SCALE_MASK: u32 = 0xffff;

/// Which way a control's sound goes, from its name: the direction it names, else
/// what it is (automatic gain is the mic's, a sidetone the headphones'). `None`
/// for a control that names neither (a card-wide one).
pub(super) fn flow_of(name: &str) -> Option<Flow> {
    let w = words(name);
    let has = |x: &str| w.iter().any(|y| y == x);
    if has("capture") {
        Some(Flow::Capture)
    } else if has("playback") {
        Some(Flow::Playback)
    } else if has("agc") || (has("auto") && has("gain")) {
        Some(Flow::Capture)
    } else if has("sidetone") || (has("side") && has("tone")) {
        Some(Flow::Playback)
    } else {
        None
    }
}

/// What a control does, from its name and type (`boolean`, else integer with
/// `range`): a boolean "Switch" or automatic gain, an integer "Volume". `None`
/// for anything else (tone controls, routes, selectors).
pub(super) fn kind_of(name: &str, boolean: bool, range: Option<Range>) -> Option<Kind> {
    let w = words(name);
    let has = |x: &str| w.iter().any(|y| y == x);
    if boolean {
        if has("agc") || (has("auto") && has("gain")) {
            Some(Kind::Agc)
        } else if has("switch") {
            Some(Kind::Switch)
        } else {
            None
        }
    } else if has("volume") {
        range.map(Kind::Level)
    } else {
        None
    }
}

/// The decibels at a control's raw `min` and `max`, from its TLV (`tlv`: type,
/// length in bytes, data), when they are linear in its steps: a dB scale, or a
/// minimum and maximum (with mute or without), also inside a container or as a
/// dB range of one part. `None` for the rest (a linear volume, ranges of several
/// parts), which then shows as percent.
pub(super) fn db_range(tlv: &[u32], min: i64, max: i64) -> Option<(f64, f64)> {
    let kind = *tlv.first()?;
    let len = (*tlv.get(1)? as usize).div_ceil(4);
    let data = tlv.get(2..2 + len)?;
    // Hundredths of a decibel, signed.
    let centi = |v: u32| f64::from(v as i32) / 100.0;
    match kind {
        TLVT_CONTAINER => {
            let mut at = 0;
            while at + 2 <= data.len() {
                if let Some(found) = db_range(&data[at..], min, max) {
                    return Some(found);
                }
                at += 2 + (data[at + 1] as usize).div_ceil(4);
            }
            None
        }
        TLVT_DB_SCALE if data.len() >= 2 => {
            let lo = centi(data[0]);
            let step = f64::from(data[1] & TLV_DB_SCALE_MASK) / 100.0;
            Some((lo, lo + step * (max - min) as f64))
        }
        TLVT_DB_MINMAX | TLVT_DB_MINMAX_MUTE if data.len() >= 2 => Some((centi(data[0]), centi(data[1]))),
        TLVT_DB_RANGE if data.len() >= 4 => {
            // Parts of [raw min, raw max, TLV]: only one that covers it all.
            let inner = 2 + 2 + (data[3] as usize).div_ceil(4);
            let whole = i64::from(data[0] as i32) == min && i64::from(data[1] as i32) == max;
            (whole && inner == data.len()).then(|| db_range(&data[2..], min, max)).flatten()
        }
        _ => None,
    }
}

/// What stays the same for a USB device across restarts: its host controller and
/// port chain (`0000:00:14.0-4.2` for `/sys/devices/pci0000:00/0000:00:14.0/usb1/1-4/1-4.2`;
/// the bus number depends on the order things were found in). The whole path when
/// it doesn't read that way.
pub(super) fn port_key(usb: &Path) -> String {
    let parts: Vec<&str> = usb.iter().filter_map(|c| c.to_str()).collect();
    let root = parts.iter().position(|p| {
        p.strip_prefix("usb").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    });
    let chain = parts.last().and_then(|p| p.split_once('-')).map(|(_, chain)| chain);
    match (root.and_then(|r| r.checked_sub(1)).map(|h| parts[h]), chain) {
        (Some(host), Some(chain)) => format!("{host}-{chain}"),
        _ => usb.display().to_string(),
    }
}

/// The terminal types (`wTerminalType`) of the audio control interfaces in a USB
/// device's raw descriptors (sysfs `descriptors`: the device descriptor, then its
/// configurations): the input and output terminals of USB Audio Class 1, 2 and 3,
/// whose type sits at the same place in all three. Stops at a descriptor that
/// makes no sense.
pub(super) fn terminal_types(raw: &[u8]) -> Vec<u16> {
    const INTERFACE: u8 = 4;
    const CS_INTERFACE: u8 = 0x24;
    const AUDIO: u8 = 1;
    const AUDIO_CONTROL: u8 = 1;
    const INPUT_TERMINAL: u8 = 2;
    const OUTPUT_TERMINAL: u8 = 3;
    let mut out = Vec::new();
    let mut control = false;
    let mut at = 0;
    while at + 2 <= raw.len() {
        let len = usize::from(raw[at]);
        if len < 2 || at + len > raw.len() {
            break;
        }
        let d = &raw[at..at + len];
        match d[1] {
            INTERFACE if len >= 9 => control = d[5] == AUDIO && d[6] == AUDIO_CONTROL,
            CS_INTERFACE if control && len >= 6 && matches!(d[2], INPUT_TERMINAL | OUTPUT_TERMINAL) => {
                let kind = u16::from_le_bytes([d[4], d[5]]);
                if !out.contains(&kind) {
                    out.push(kind);
                }
            }
            _ => {}
        }
        at += len;
    }
    out
}

/// Gives the devices whose keys are the same (two of one model that report one
/// serial number) their port instead: `(key, port)` each.
pub(super) fn keys_apart(keys: &mut [(String, String)]) {
    let twice: Vec<String> = keys
        .iter()
        .enumerate()
        .filter(|(i, (k, _))| keys.iter().enumerate().any(|(j, (o, _))| j != *i && o == k))
        .map(|(_, (k, _))| k.clone())
        .collect();
    for (key, port) in keys.iter_mut() {
        if twice.contains(key) {
            *key = port.clone();
        }
    }
}

/// The key of a USB device with a serial number: what Candela remembers it by, on
/// any port. Only letters, digits, `-` and `_` (ids are split at `:`).
pub(super) fn serial_key(serial: &str) -> Option<String> {
    let s: String = serial.trim().chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')).collect();
    (s.len() >= 2 && !s.bytes().all(|b| b == b'0')).then(|| format!("sn-{s}"))
}

/// A control's id: the USB device and the control's ALSA id (device, subdevice,
/// index and name), which stay the same while it is plugged in (card numbers may
/// change when it is plugged in again).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(super) fn control_id(usb: &Path, device: u32, subdevice: u32, index: u32, name: &str) -> String {
    format!("{}|{device}|{subdevice}|{index}|{name}", usb.display())
}

/// The parts of a [`control_id`].
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(super) fn parse_id(id: &str) -> Option<(&Path, u32, u32, u32, &str)> {
    let mut parts = id.splitn(5, '|');
    let usb = Path::new(parts.next()?);
    let device = parts.next()?.parse().ok()?;
    let subdevice = parts.next()?.parse().ok()?;
    let index = parts.next()?.parse().ok()?;
    let name = parts.next()?;
    Some((usb, device, subdevice, index, name))
}

#[cfg(target_os = "linux")]
pub(super) use sys::Alsa;

#[cfg(target_os = "linux")]
mod sys {
    use super::super::{Control, Feed, Function, HEADSET_TERMINALS, Link, Range, Reading, System};
    use super::{control_id, db_range, flow_of, keys_apart, kind_of, parse_id, port_key, serial_key, terminal_types};
    use std::fs::File;
    use std::os::fd::AsRawFd;
    use std::path::{Path, PathBuf};

    /// The control device's structures and ioctls (`sound/asound.h`).
    mod abi {
        use libc::{c_int, c_long, c_uint};

        pub const ELEM_TYPE_BOOLEAN: c_int = 1;
        pub const ELEM_TYPE_INTEGER: c_int = 2;
        pub const ELEM_IFACE_MIXER: c_int = 2;
        pub const ACCESS_READ: c_uint = 1 << 0;
        pub const ACCESS_WRITE: c_uint = 1 << 1;
        pub const ACCESS_TLV_READ: c_uint = 1 << 4;
        pub const ACCESS_INACTIVE: c_uint = 1 << 8;
        pub const NAME_LEN: usize = 44;
        /// Values an element holds at most (one per channel).
        pub const MAX_VALUES: usize = 128;

        /// `struct snd_ctl_elem_id`.
        #[repr(C)]
        #[derive(Clone, Copy)]
        pub struct ElemId {
            pub numid: c_uint,
            pub iface: c_int,
            pub device: c_uint,
            pub subdevice: c_uint,
            pub name: [u8; NAME_LEN],
            pub index: c_uint,
        }

        /// `struct snd_ctl_card_info`.
        #[repr(C)]
        pub struct CardInfo {
            pub card: c_int,
            pub pad: c_int,
            pub id: [u8; 16],
            pub driver: [u8; 16],
            pub name: [u8; 32],
            pub longname: [u8; 80],
            pub reserved: [u8; 16],
            pub mixername: [u8; 80],
            pub components: [u8; 128],
        }

        /// `struct snd_ctl_elem_list`.
        #[repr(C)]
        pub struct ElemList {
            pub offset: c_uint,
            pub space: c_uint,
            pub used: c_uint,
            pub count: c_uint,
            pub pids: *mut ElemId,
            pub reserved: [u8; 50],
        }

        #[repr(C)]
        #[derive(Clone, Copy)]
        pub struct IntegerInfo {
            pub min: c_long,
            pub max: c_long,
            pub step: c_long,
        }

        #[repr(C)]
        #[derive(Clone, Copy)]
        pub struct Integer64Info {
            pub min: i64,
            pub max: i64,
            pub step: i64,
        }

        #[repr(C)]
        #[derive(Clone, Copy)]
        pub struct EnumeratedInfo {
            pub items: c_uint,
            pub item: c_uint,
            pub name: [u8; 64],
            pub names_ptr: u64,
            pub names_length: c_uint,
        }

        #[repr(C)]
        #[derive(Clone, Copy)]
        pub union InfoValue {
            pub integer: IntegerInfo,
            pub integer64: Integer64Info,
            pub enumerated: EnumeratedInfo,
            pub reserved: [u8; 128],
        }

        /// `struct snd_ctl_elem_info`.
        #[repr(C)]
        pub struct ElemInfo {
            pub id: ElemId,
            pub kind: c_int,
            pub access: c_uint,
            pub count: c_uint,
            pub owner: libc::pid_t,
            pub value: InfoValue,
            pub reserved: [u8; 64],
        }

        #[repr(C)]
        #[derive(Clone, Copy)]
        pub union ValueData {
            pub integer: [c_long; MAX_VALUES],
            pub integer64: [i64; 64],
            pub enumerated: [c_uint; MAX_VALUES],
            pub bytes: [u8; 512],
        }

        /// `struct snd_ctl_elem_value` (`indirect` is a one-bit field in an
        /// `unsigned int`).
        #[repr(C)]
        pub struct ElemValue {
            pub id: ElemId,
            pub indirect: c_uint,
            pub value: ValueData,
            pub reserved: [u8; 128],
        }

        const fn ior<T>(nr: u32) -> libc::Ioctl {
            libc::_IOR::<T>(b'U' as u32, nr)
        }

        const fn iowr<T>(nr: u32) -> libc::Ioctl {
            libc::_IOWR::<T>(b'U' as u32, nr)
        }

        pub const CARD_INFO: libc::Ioctl = ior::<CardInfo>(0x01);
        pub const ELEM_LIST: libc::Ioctl = iowr::<ElemList>(0x10);
        pub const ELEM_INFO: libc::Ioctl = iowr::<ElemInfo>(0x11);
        pub const ELEM_READ: libc::Ioctl = iowr::<ElemValue>(0x12);
        pub const ELEM_WRITE: libc::Ioctl = iowr::<ElemValue>(0x13);
        /// `struct snd_ctl_tlv` is its numid and length; the data follows.
        pub const TLV_READ: libc::Ioctl = iowr::<[c_uint; 2]>(0x1a);

        // The sizes the kernel's ioctl numbers carry on 64-bit systems.
        #[cfg(target_pointer_width = "64")]
        const _: () = {
            assert!(size_of::<ElemId>() == 64);
            assert!(size_of::<CardInfo>() == 376);
            assert!(size_of::<ElemList>() == 80);
            assert!(size_of::<ElemInfo>() == 272);
            assert!(size_of::<ElemValue>() == 1224);
        };
    }

    use abi::{ElemId, ElemInfo, ElemValue};

    /// Linux's controls: the ALSA control devices of USB sound cards.
    pub(in super::super) struct Alsa;

    /// A sound card on USB.
    struct Card {
        number: u32,
        /// Its USB device's directory in sysfs.
        usb: PathBuf,
    }

    /// The text of a fixed-size, NUL-padded field.
    fn text(bytes: &[u8]) -> String {
        let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
        String::from_utf8_lossy(&bytes[..end]).trim().to_string()
    }

    fn os_error(what: &str) -> String {
        format!("{what}: {}", std::io::Error::last_os_error())
    }

    /// The sound cards whose device sits on USB, from sysfs (nothing opened).
    fn usb_cards() -> Vec<Card> {
        let Ok(dir) = std::fs::read_dir("/sys/class/sound") else {
            return Vec::new();
        };
        let mut cards: Vec<Card> = dir
            .filter_map(|e| e.ok())
            .filter_map(|e| e.file_name().to_str()?.strip_prefix("controlC")?.parse().ok())
            .filter_map(|number: u32| {
                let device = std::fs::canonicalize(format!("/sys/class/sound/card{number}/device")).ok()?;
                match Link::usb(&device)? {
                    Link::Usb(usb) => Some(Card { number, usb }),
                    Link::Container(_) => None,
                }
            })
            .collect();
        cards.sort_by_key(|c| c.number);
        cards
    }

    /// Whether card `number` has a playback (`'p'`) or capture (`'c'`) PCM device.
    fn has_pcm(number: u32, end: char) -> bool {
        let prefix = format!("pcmC{number}D");
        std::fs::read_dir("/sys/class/sound").is_ok_and(|dir| {
            dir.filter_map(|e| e.ok())
                .any(|e| e.file_name().to_str().is_some_and(|n| n.starts_with(&prefix) && n.ends_with(end)))
        })
    }

    /// A text file of a USB device in sysfs, trimmed; `None` when missing or empty.
    fn sysfs_text(usb: &Path, file: &str) -> Option<String> {
        let s = std::fs::read_to_string(usb.join(file)).ok()?;
        Some(s.trim().to_string()).filter(|s| !s.is_empty())
    }

    /// The USB device's audio terminals say "headset".
    fn says_headset(usb: &Path) -> bool {
        let raw = std::fs::read(usb.join("descriptors")).unwrap_or_default();
        let types = terminal_types(&raw);
        let headset = types.iter().any(|t| HEADSET_TERMINALS.contains(t));
        tracing::debug!("{:?}: audio terminals {types:04x?}; a headset: {headset:?}", usb.display());
        headset
    }

    /// The USB sound devices as sysfs tells them, without their controls.
    fn found() -> Vec<(Card, Function)> {
        let cards = usb_cards();
        let mut keys: Vec<(String, String)> = Vec::new();
        let mut out = Vec::new();
        for card in cards {
            let ids = usb_ids(&card.usb);
            let serial = sysfs_text(&card.usb, "serial");
            let port = port_key(&card.usb);
            keys.push((serial.as_deref().and_then(serial_key).unwrap_or_else(|| port.clone()), port));
            let name = sysfs_text(&card.usb, "product").unwrap_or_else(|| format!("USB sound card {}", card.number));
            let place = match ids {
                Some((vid, pid)) => format!(
                    "usb:{vid:04x}:{pid:04x}:{}",
                    card.usb.file_name().and_then(|n| n.to_str()).unwrap_or_default()
                ),
                None => card.usb.display().to_string(),
            };
            let function = Function {
                link: Link::Usb(card.usb.clone()),
                key: String::new(),
                name,
                ids,
                serial,
                place,
                headset: says_headset(&card.usb),
                playback: has_pcm(card.number, 'p'),
                capture: has_pcm(card.number, 'c'),
                controls: Vec::new(),
            };
            out.push((card, function));
        }
        keys_apart(&mut keys);
        for ((_, f), (key, _)) in out.iter_mut().zip(keys) {
            f.key = key;
        }
        out
    }

    /// A USB device's vendor and product ids from sysfs.
    fn usb_ids(usb: &Path) -> Option<(u16, u16)> {
        let id = |file: &str| {
            let s = std::fs::read_to_string(usb.join(file)).ok()?;
            u16::from_str_radix(s.trim(), 16).ok()
        };
        Some((id("idVendor")?, id("idProduct")?))
    }

    fn open(card: u32, write: bool) -> Result<File, String> {
        let path = format!("/dev/snd/controlC{card}");
        std::fs::OpenOptions::new()
            .read(true)
            .write(write)
            .open(&path)
            .map_err(|e| format!("opening {path}: {e}"))
    }

    /// Runs one ioctl on the control device.
    ///
    /// # Safety
    /// `arg` must be the structure `request` expects, valid for its whole size.
    unsafe fn ioctl<T>(file: &File, request: libc::Ioctl, arg: *mut T, what: &str) -> Result<(), String> {
        // SAFETY: the caller hands the structure this request takes; the file
        // descriptor stays open for the call.
        let r = unsafe { libc::ioctl(file.as_raw_fd(), request, arg) };
        if r < 0 { Err(os_error(what)) } else { Ok(()) }
    }

    fn card_name(file: &File) -> Option<String> {
        // SAFETY: plain data; all zeroes is a valid value.
        let mut info: abi::CardInfo = unsafe { std::mem::zeroed() };
        // SAFETY: CARD_INFO fills a `CardInfo`.
        unsafe { ioctl(file, abi::CARD_INFO, &mut info, "reading the card") }.ok()?;
        Some(text(&info.name)).filter(|n| !n.is_empty())
    }

    /// The ids of the card's controls.
    fn element_ids(file: &File) -> Result<Vec<ElemId>, String> {
        // SAFETY: plain data; all zeroes is a valid value (a null `pids` with no space).
        let mut list: abi::ElemList = unsafe { std::mem::zeroed() };
        // SAFETY: ELEM_LIST takes an `ElemList`; with no space it only counts.
        unsafe { ioctl(file, abi::ELEM_LIST, &mut list, "counting the controls") }?;
        let count = list.count.min(4096);
        // SAFETY: as above.
        let mut ids: Vec<ElemId> = vec![unsafe { std::mem::zeroed() }; count as usize];
        list.offset = 0;
        list.space = count;
        list.pids = ids.as_mut_ptr();
        // SAFETY: `pids` points at room for `space` ids, alive for the call.
        unsafe { ioctl(file, abi::ELEM_LIST, &mut list, "listing the controls") }?;
        ids.truncate(list.used.min(count) as usize);
        Ok(ids)
    }

    fn element_info(file: &File, id: &ElemId) -> Result<ElemInfo, String> {
        // SAFETY: plain data; all zeroes is a valid value.
        let mut info: ElemInfo = unsafe { std::mem::zeroed() };
        info.id = *id;
        // SAFETY: ELEM_INFO takes an `ElemInfo`.
        unsafe { ioctl(file, abi::ELEM_INFO, &mut info, "reading a control's description") }?;
        Ok(info)
    }

    fn element_read(file: &File, id: &ElemId) -> Result<ElemValue, String> {
        // SAFETY: plain data; all zeroes is a valid value.
        let mut value: ElemValue = unsafe { std::mem::zeroed() };
        value.id = *id;
        // SAFETY: ELEM_READ takes an `ElemValue`.
        unsafe { ioctl(file, abi::ELEM_READ, &mut value, "reading a control") }?;
        Ok(value)
    }

    /// The control's TLV data (type, length, data), if it has one.
    fn element_tlv(file: &File, numid: u32) -> Option<Vec<u32>> {
        const ROOM: usize = 64;
        let mut buf = [0u32; 2 + ROOM];
        buf[0] = numid;
        buf[1] = (ROOM * 4) as u32;
        // SAFETY: TLV_READ takes a `snd_ctl_tlv` (numid, length) followed by
        // `length` bytes, which `buf` has.
        unsafe { ioctl(file, abi::TLV_READ, buf.as_mut_ptr(), "reading a control's decibels") }.ok()?;
        Some(buf[2..].to_vec())
    }

    /// A control's range, with its decibels when it states them.
    fn range_of(file: &File, info: &ElemInfo) -> Range {
        // SAFETY: an integer control's description holds the integer part.
        let i = unsafe { info.value.integer };
        // `long` is 32 bits on 32-bit systems.
        #[allow(clippy::useless_conversion)]
        let (min, max, step) = (i64::from(i.min), i64::from(i.max), i64::from(i.step));
        let db = if info.access & abi::ACCESS_TLV_READ != 0 {
            element_tlv(file, info.id.numid).and_then(|tlv| db_range(&tlv, min, max))
        } else {
            None
        };
        Range::Steps { min, max, step, db }
    }

    /// A read control's value: its first channel's.
    fn reading_of(info: &ElemInfo, value: &ElemValue) -> Reading {
        // SAFETY: booleans and integers both hold `long`s (32 bits on 32-bit
        // systems).
        #[allow(clippy::useless_conversion)]
        let first = i64::from(unsafe { value.value.integer[0] });
        if info.kind == abi::ELEM_TYPE_BOOLEAN { Reading::On(first != 0) } else { Reading::Level(first as f64) }
    }

    /// The card's mixer controls Candela may use: booleans and integers it can
    /// read and write, named for a direction and a function it knows.
    fn card_controls(file: &File, card: &Card, endpoint: &str) -> Result<Vec<Control>, String> {
        let mut out = Vec::new();
        for id in element_ids(file)? {
            if id.iface != abi::ELEM_IFACE_MIXER {
                continue;
            }
            let name = text(&id.name);
            let Ok(info) = element_info(file, &id) else { continue };
            let usable = info.access & (abi::ACCESS_READ | abi::ACCESS_WRITE) == (abi::ACCESS_READ | abi::ACCESS_WRITE)
                && info.access & abi::ACCESS_INACTIVE == 0
                && info.count >= 1;
            let boolean = info.kind == abi::ELEM_TYPE_BOOLEAN;
            if !usable || !(boolean || info.kind == abi::ELEM_TYPE_INTEGER) {
                continue;
            }
            let Some(flow) = flow_of(&name) else { continue };
            let range = (!boolean).then(|| range_of(file, &info));
            let Some(kind) = kind_of(&name, boolean, range) else { continue };
            let value = element_read(file, &info.id).ok().map(|v| reading_of(&info, &v));
            out.push(Control {
                id: control_id(&card.usb, id.device, id.subdevice, id.index, &name),
                endpoint: endpoint.to_string(),
                flow,
                name,
                part: if boolean { "boolean".into() } else { "integer".into() },
                kind,
                feed: Feed::Unknown,
                value,
            });
        }
        Ok(out)
    }

    /// The card a control id names, opened, and the control's description.
    fn resolve(id: &str, write: bool) -> Result<(File, ElemInfo), String> {
        let (usb, device, subdevice, index, name) = parse_id(id).ok_or_else(|| format!("not a control id: {id}"))?;
        let card = usb_cards()
            .into_iter()
            .find(|c| c.usb == usb)
            .ok_or_else(|| "the headset isn't there (unplugged?)".to_string())?;
        let file = open(card.number, write)?;
        let mut elem = ElemId { numid: 0, iface: abi::ELEM_IFACE_MIXER, device, subdevice, name: [0; abi::NAME_LEN], index };
        let bytes = name.as_bytes();
        if bytes.len() >= abi::NAME_LEN {
            return Err(format!("{name:?}: name too long"));
        }
        elem.name[..bytes.len()].copy_from_slice(bytes);
        let info = element_info(&file, &elem).map_err(|e| format!("{name:?}: {e}"))?;
        Ok((file, info))
    }

    impl System for Alsa {
        fn find(&mut self) -> Result<Vec<Function>, String> {
            Ok(found().into_iter().map(|(_, f)| f).collect())
        }

        fn list(&mut self) -> Result<Vec<Function>, String> {
            let mut out = Vec::new();
            for (card, mut f) in found() {
                match open(card.number, false) {
                    Ok(file) => {
                        if f.name.starts_with("USB sound card")
                            && let Some(name) = card_name(&file)
                        {
                            f.name = name;
                        }
                        match card_controls(&file, &card, &f.name) {
                            Ok(c) => f.controls = c,
                            Err(e) => tracing::debug!("sound controls of {:?}: {e}", f.name),
                        }
                    }
                    Err(e) => tracing::debug!("sound controls: {e}"),
                }
                for c in &f.controls {
                    tracing::debug!("{:?}: control {:?} ({:?}, {:?}, {:?}) = {:?}", f.name, c.name, c.part, c.flow, c.kind, c.value);
                }
                out.push(f);
            }
            Ok(out)
        }

        fn read(&mut self, id: &str) -> Result<Reading, String> {
            let (file, info) = resolve(id, false)?;
            let value = element_read(&file, &info.id)?;
            Ok(reading_of(&info, &value))
        }

        fn write(&mut self, id: &str, value: Reading) -> Result<(), String> {
            let (file, info) = resolve(id, true)?;
            // SAFETY: plain data; all zeroes is a valid value.
            let mut v: ElemValue = unsafe { std::mem::zeroed() };
            v.id = info.id;
            let raw: libc::c_long = match (info.kind, value) {
                (abi::ELEM_TYPE_BOOLEAN, Reading::On(on)) => libc::c_long::from(on),
                (abi::ELEM_TYPE_INTEGER, Reading::Level(level)) => {
                    // SAFETY: an integer control's description holds the integer part.
                    let i = unsafe { info.value.integer };
                    (level.round() as libc::c_long).clamp(i.min.min(i.max), i.max.max(i.min))
                }
                _ => return Err("the value doesn't fit the control".into()),
            };
            let channels = (info.count as usize).clamp(1, abi::MAX_VALUES);
            // SAFETY: booleans and integers both hold `long`s; writing the union's
            // array in place.
            unsafe { v.value.integer[..channels].fill(raw) };
            // SAFETY: ELEM_WRITE takes an `ElemValue`.
            unsafe { ioctl(&file, abi::ELEM_WRITE, &mut v, "setting a control") }
        }

        fn link_of_hid(&mut self, path: &str) -> Option<Link> {
            let node = path.strip_prefix("/dev/")?;
            if !node.starts_with("hidraw") || node.contains('/') {
                return None;
            }
            let device = std::fs::canonicalize(format!("/sys/class/hidraw/{node}/device")).ok()?;
            Link::usb(&device)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_say_the_direction_and_the_function() {
        assert_eq!(flow_of("Sidetone Playback Volume"), Some(Flow::Playback));
        assert_eq!(flow_of("Mic Capture Switch"), Some(Flow::Capture));
        assert_eq!(flow_of("Capture Volume"), Some(Flow::Capture));
        assert_eq!(flow_of("Auto Gain Control"), Some(Flow::Capture));
        assert_eq!(flow_of("Sidetone Volume"), Some(Flow::Playback));
        assert_eq!(flow_of("Clock Source 10 Validity"), None);
        let r = Some(Range::Steps { min: 0, max: 31, step: 1, db: None });
        assert_eq!(kind_of("Mic Capture Volume", false, r), r.map(Kind::Level));
        assert_eq!(kind_of("Mic Capture Switch", true, None), Some(Kind::Switch));
        assert_eq!(kind_of("Auto Gain Control", true, None), Some(Kind::Agc));
        assert_eq!(kind_of("Mic AGC Capture Switch", true, None), Some(Kind::Agc));
        assert_eq!(kind_of("Tone Control - Bass", false, r), None);
        assert_eq!(kind_of("Mic Capture Volume", true, None), None, "a boolean volume is nothing known");
    }

    #[test]
    fn decibels_come_from_the_tlv() {
        // A dB scale: -40.00 dB at the bottom, 0.50 dB a step, bottom is mute.
        let scale = [TLVT_DB_SCALE, 8, (-4000i32) as u32, 50 | 0x1_0000];
        assert_eq!(db_range(&scale, 0, 80), Some((-40.0, 0.0)));
        // Min and max, with mute or without.
        let minmax = [TLVT_DB_MINMAX, 8, (-3600i32) as u32, 600];
        assert_eq!(db_range(&minmax, 0, 24), Some((-36.0, 6.0)));
        let mute = [TLVT_DB_MINMAX_MUTE, 8, (-12750i32) as u32, 0];
        assert_eq!(db_range(&mute, -32767, 0), Some((-127.5, 0.0)));
        // Inside a container, after something else.
        let chmap = [0x101, 8, 3, 4];
        let container: Vec<u32> = [TLVT_CONTAINER, 32].into_iter().chain(chmap).chain(minmax).collect();
        assert_eq!(db_range(&container, 0, 24), Some((-36.0, 6.0)));
        // A dB range of one part covering it all; two parts aren't linear.
        let one: Vec<u32> = [TLVT_DB_RANGE, 24, 0, 24].into_iter().chain(minmax).collect();
        assert_eq!(db_range(&one, 0, 24), Some((-36.0, 6.0)));
        let two: Vec<u32> = [TLVT_DB_RANGE, 48, 0, 12].into_iter().chain(minmax).chain([13, 24]).chain(minmax).collect();
        assert_eq!(db_range(&two, 0, 24), None);
        let part: Vec<u32> = [TLVT_DB_RANGE, 24, 0, 12].into_iter().chain(minmax).collect();
        assert_eq!(db_range(&part, 0, 24), None, "a part that doesn't cover it all");
        // A linear volume, something unknown, or data cut short: none.
        assert_eq!(db_range(&[2, 8, 0, 100], 0, 100), None);
        assert_eq!(db_range(&[0x77, 8, 0, 100], 0, 100), None);
        assert_eq!(db_range(&[TLVT_DB_MINMAX, 8, 0], 0, 100), None);
        assert_eq!(db_range(&[TLVT_DB_SCALE], 0, 100), None);
        assert_eq!(db_range(&[], 0, 100), None);
        assert_eq!(db_range(&[TLVT_CONTAINER, 400, 1], 0, 1), None);
    }

    #[test]
    fn a_usb_device_is_known_by_its_port() {
        let p = |s: &str| port_key(Path::new(s));
        assert_eq!(p("/sys/devices/pci0000:00/0000:00:14.0/usb1/1-4/1-4.2"), "0000:00:14.0-4.2");
        assert_eq!(p("/sys/devices/pci0000:00/0000:00:1e.0/0000:02:1b.0/usb2/2-1"), "0000:02:1b.0-1");
        assert_eq!(p("/somewhere/else"), "/somewhere/else");
    }

    /// A UAC 1 headset's descriptors as sysfs has them: the device, a
    /// configuration, the audio control interface with its terminals (the stream
    /// in, headphones out, a headset mic in, the PC's recording out), and a HID
    /// interface whose class descriptor follows.
    fn headset_descriptors(output: u16, input: u16) -> Vec<u8> {
        let [o0, o1] = output.to_le_bytes();
        let [i0, i1] = input.to_le_bytes();
        let mut d = vec![18, 1, 0, 2, 0, 0, 0, 64, 0x09, 0x12, 2, 0, 0, 1, 1, 2, 3, 1];
        d.extend([9, 2, 0, 0, 3, 1, 0, 0x80, 50]);
        d.extend([9, 4, 0, 0, 0, 1, 1, 0, 0]);
        d.extend([10, 0x24, 1, 0, 1, 0, 0, 2, 1, 2]);
        d.extend([12, 0x24, 2, 1, 0x01, 0x01, 0, 2, 3, 0, 0, 0]);
        d.extend([9, 0x24, 3, 2, o0, o1, 0, 1, 0]);
        d.extend([12, 0x24, 2, 3, i0, i1, 0, 1, 0, 0, 0, 0]);
        d.extend([9, 0x24, 3, 4, 0x01, 0x01, 0, 3, 0]);
        // A HID interface: a class descriptor of its own type, never a terminal.
        d.extend([9, 4, 3, 0, 1, 3, 0, 0, 0]);
        d.extend([9, 0x21, 0x11, 1, 0, 1, 0x22, 40, 0]);
        d
    }

    #[test]
    fn a_device_says_it_is_a_headset_by_its_terminals() {
        let headset = headset_descriptors(0x0402, 0x0402);
        assert_eq!(terminal_types(&headset), [0x0101, 0x0402]);
        // Headphones and a plain microphone (a sound card with jacks, or a webcam
        // beside headphones): no headset terminal.
        assert_eq!(terminal_types(&headset_descriptors(0x0302, 0x0201)), [0x0101, 0x0302, 0x0201]);
        // A speakerphone.
        assert_eq!(terminal_types(&headset_descriptors(0x0405, 0x0405)), [0x0101, 0x0405]);
        // Cut short, or a length of 0: what came before counts, nothing after.
        assert_eq!(terminal_types(&headset[..headset.len() - 20]), [0x0101, 0x0402]);
        let mut broken = headset.clone();
        broken[18] = 0;
        assert!(terminal_types(&broken).is_empty());
        assert!(terminal_types(&[]).is_empty());
        // A class descriptor outside an audio control interface is no terminal.
        let mut hid = vec![9, 4, 0, 0, 1, 3, 0, 0, 0];
        hid.extend([12, 0x24, 2, 1, 0x02, 0x04, 0, 2, 3, 0, 0, 0]);
        assert!(terminal_types(&hid).is_empty());
    }

    #[test]
    fn two_headsets_with_one_serial_number_keep_apart_by_their_ports() {
        assert_eq!(serial_key(" AB12-x_9 "), Some("sn-AB12-x_9".into()));
        assert_eq!(serial_key("0000"), None, "a made-up serial");
        assert_eq!(serial_key("1"), None);
        assert_eq!(serial_key("::"), None);
        let mut keys = vec![
            ("sn-A".to_string(), "0000:00:14.0-1".to_string()),
            ("sn-A".to_string(), "0000:00:14.0-2".to_string()),
            ("sn-B".to_string(), "0000:00:14.0-3".to_string()),
        ];
        keys_apart(&mut keys);
        let got: Vec<&str> = keys.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(got, ["0000:00:14.0-1", "0000:00:14.0-2", "sn-B"]);
    }

    #[test]
    fn control_ids_come_apart_again() {
        let usb = Path::new("/sys/devices/pci0000:00/0000:00:14.0/usb1/1-4");
        let id = control_id(usb, 0, 1, 2, "Mic Capture | Volume");
        assert_eq!(parse_id(&id), Some((usb, 0, 1, 2, "Mic Capture | Volume")));
        assert_eq!(parse_id("nothing"), None);
        assert_eq!(parse_id("/x|a|0|0|name"), None);
    }
}
