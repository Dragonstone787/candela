//! `maker.json`: who made the package, and its products.

use crate::messages::{Allowed, MAX_MESSAGES, Message, Report, bytes, check_lengths};
use crate::update::Update;
use crate::version::Version;
use candela_core::page::{Item, Section};
use candela_core::{DeviceKind, FanKind};
use candela_drivers::rules::{DeviceRule, UsbId};
use serde::{Deserialize, Serialize};

/// The first format. Packages in it stay as they are.
pub const FORMAT: &str = "candela.maker/1";
/// The second one, with pictures, drawings, pages, other connections and screens.
pub const FORMAT_2: &str = "candela.maker/2";
const MAX_PRODUCTS: usize = 200;
const MAX_FANS: usize = 16;
/// A pump never runs below this, whatever its package says.
const PUMP_FLOOR: f32 = 20.0;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub format: String,
    /// The manufacturer's id in Candela: `example`. It never changes.
    pub maker: String,
    /// As people read it: `Example Lighting`.
    pub name: String,
    pub version: Version,
    #[serde(default)]
    pub about: String,
    #[serde(default)]
    pub website: String,
    #[serde(default)]
    pub support: String,
    /// The package's file with the manufacturer's logo. Shown only while the package is
    /// verified: anybody can draw a logo.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logo: Option<String>,
    pub products: Vec<Product>,
}

/// One product.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Product {
    /// Its id in the package: `hub_pro`.
    pub id: String,
    pub name: String,
    #[serde(default = "controller")]
    pub kind: DeviceKind,
    /// The interfaces it is driven by; any one of them that fits is opened. A device with
    /// entries for HID and for another connection ([`By`]) is opened by both.
    pub usb: Vec<UsbMatch>,
    /// All units have the same serial number: Candela tells them apart by their USB port.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub same_serial: bool,
    /// The package's file with a photo of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
    /// The package's file that says where on the product its LEDs are
    /// ([`crate::drawing`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drawing: Option<String>,
    /// Its page: what stands together there, drawn by Candela.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub page: Vec<Section>,
    /// The package's file with the code that drives it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub module: Option<String>,
    /// Or a device Candela drives already and that this one speaks exactly like.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub like: Option<UsbId>,
    /// Everything the module may send.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub messages: Vec<Message>,
    /// The fans and pumps the module drives.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fans: Vec<Fan>,
    /// Its screens, for pictures from Candela.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub screens: Vec<Screen>,
    /// How its firmware is installed, if Candela can do it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update: Option<Update>,
}

fn controller() -> DeviceKind {
    DeviceKind::Controller
}

/// How a device is talked to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum By {
    #[default]
    Hid,
    /// Raw USB, by bulk endpoints of an interface of the maker's own class. Windows needs
    /// its WinUSB driver there, which the device can ask for itself (its firmware names
    /// WINUSB in the descriptors Microsoft calls "OS 2.0").
    Bulk,
    /// Its serial port.
    Serial,
}

impl By {
    fn is_hid(&self) -> bool {
        *self == By::Hid
    }
}

/// How an interface of the product is recognised.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UsbMatch {
    #[serde(with = "hex4")]
    pub vid: u16,
    #[serde(with = "hex4")]
    pub pid: u16,
    #[serde(default, skip_serializing_if = "By::is_hid")]
    pub by: By,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interface: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "hex4_option")]
    pub usage_page: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "hex4_option")]
    pub usage: Option<u16>,
    /// The bulk endpoints, `"01"` out and `"81"` in; the interface's first ones without.
    #[serde(default, skip_serializing_if = "Option::is_none", with = "hex2_option")]
    pub out: Option<u8>,
    #[serde(default, rename = "in", skip_serializing_if = "Option::is_none", with = "hex2_option")]
    pub inp: Option<u8>,
    /// The serial port's speed; 115200 without.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub baud: Option<u32>,
}

/// USB ids that boards of many makers have: a chip's or a development board's own. Nothing
/// says what is behind one, a 3D printer or a home-made sensor.
const SHARED: &[(u16, &[u16])] = &[
    // WCH's, Silicon Labs', FTDI's and Prolific's serial chips.
    (0x1A86, &[0x5523, 0x7522, 0x7523, 0x55D2, 0x55D3, 0x55D4]),
    (0x10C4, &[0xEA60, 0xEA61, 0xEA63, 0xEA70, 0xEA71]),
    (0x0403, &[0x6001, 0x6010, 0x6011, 0x6014, 0x6015]),
    (0x067B, &[0x2303, 0x23A3, 0x23B3, 0x23C3, 0x23D3, 0x23E3, 0x23F3]),
    // STM32, Raspberry Pi and Espressif chips with their makers' examples or boot loaders.
    (0x0483, &[0x5740, 0xDF11]),
    (0x2E8A, &[0x0003, 0x0005, 0x0009, 0x000A, 0x000F]),
    (0x303A, &[0x0002, 0x1001, 0x1002]),
    // Shared on purpose: V-USB and Teensy.
    (0x16C0, &[0x0478, 0x0482, 0x0483, 0x0486, 0x05DC, 0x05DF, 0x05E1]),
    // LUFA's and Microchip's examples.
    (0x03EB, &[0x2044, 0x2045]),
    (0x04D8, &[0x000A]),
];

/// Arduino's boards, whatever runs on them.
const ARDUINO: [u16; 2] = [0x2341, 0x2A03];

/// A screen of the product. Candela draws, the module sends the pictures
/// (`candela_picture`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Screen {
    pub id: String,
    pub name: String,
    /// In pixels, as people look at it.
    pub width: u32,
    pub height: u32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub round: bool,
    pub format: PictureFormat,
    /// The quality of its JPEGs, 1 to 100; 85 without.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quality: Option<u8>,
    /// The largest JPEG it takes, in bytes: one that would be larger gets a lower quality.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub most_bytes: Option<u32>,
    /// How far the picture is turned to the right before it is sent, for a panel that is
    /// built in turned: 90, 180 or 270.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub turned: u16,
    /// The most pictures a second it takes.
    pub fps: f32,
    /// Its brightness can be set (`candela_screen`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub brightness: bool,
    /// It goes back to its own picture unless it gets one this often, in milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub again_every_ms: Option<u32>,
}

fn is_zero(n: &u16) -> bool {
    *n == 0
}

/// What a picture for a screen is made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PictureFormat {
    Jpeg,
    /// Two bytes a pixel, the lower one first.
    Rgb565,
    /// Two bytes a pixel, the higher one first.
    Rgb565HighFirst,
    /// Red, green, blue.
    Rgb888,
    /// Blue, green, red.
    Bgr888,
}

impl PictureFormat {
    /// Bytes for each pixel, if that is fixed.
    fn pixel(self) -> Option<u32> {
        match self {
            PictureFormat::Jpeg => None,
            PictureFormat::Rgb565 | PictureFormat::Rgb565HighFirst => Some(2),
            PictureFormat::Rgb888 | PictureFormat::Bgr888 => Some(3),
        }
    }
}

const MAX_SCREENS: usize = 4;
/// The most pixels along one side of a screen.
const MAX_SIDE: u32 = 2560;
/// The largest picture a module gets: its memory has 8 MB.
const MAX_PICTURE: u32 = 3 << 20;

impl Screen {
    fn check(&self) -> Result<(), String> {
        check_id("screen", &self.id)?;
        let at = |e: String| format!("screen {}: {e}", self.id);
        check_text("its name", &self.name, 40, true).map_err(at)?;
        if !(16..=MAX_SIDE).contains(&self.width) || !(16..=MAX_SIDE).contains(&self.height) {
            return Err(at(format!("width and height: 16 to {MAX_SIDE} pixels")));
        }
        if self.format.pixel().is_some_and(|n| n * self.width * self.height > MAX_PICTURE) {
            return Err(at(format!("a picture has at most {} MB: let it take JPEGs", MAX_PICTURE >> 20)));
        }
        if self.format != PictureFormat::Jpeg && (self.quality.is_some() || self.most_bytes.is_some()) {
            return Err(at("quality and most_bytes belong to JPEGs".into()));
        }
        if self.quality.is_some_and(|q| !(1..=100).contains(&q)) || self.most_bytes.is_some_and(|n| !(4096..=MAX_PICTURE).contains(&n)) {
            return Err(at(format!("quality: 1 to 100; most_bytes: 4096 to {MAX_PICTURE}")));
        }
        if ![0, 90, 180, 270].contains(&self.turned) {
            return Err(at("turned: 90, 180 or 270".into()));
        }
        if !(0.2..=60.0).contains(&self.fps) {
            return Err(at("fps: 0.2 to 60 pictures a second".into()));
        }
        if self.again_every_ms.is_some_and(|ms| !(100..=600_000).contains(&ms)) {
            return Err(at("again_every_ms: 100 to 600000".into()));
        }
        Ok(())
    }
}

/// A fan or pump channel.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fan {
    pub id: String,
    pub name: String,
    #[serde(default = "fan")]
    pub kind: FanKind,
    /// The lowest speed the hardware runs at, in percent; for a pump the lowest it
    /// may ever run at.
    pub lowest: f32,
    /// The device tells its speed.
    #[serde(default = "yes")]
    pub rpm: bool,
    /// 0 % stops it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub can_stop: bool,
    /// The module can give it back to the device's own control.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hands_back: bool,
    /// What makes it safe without the module: full speed, or the device's own
    /// control. Candela sends these when the module crashes, and its emergency service
    /// after a crash of Candela.
    pub safe: Vec<SafeMessage>,
}

fn fan() -> FanKind {
    FanKind::Fan
}

fn yes() -> bool {
    true
}

/// A message written out.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SafeMessage {
    pub report: Report,
    /// Its bytes in hexadecimal, the report id first; the rest up to `length` is zero.
    pub data: String,
    pub length: usize,
}

impl SafeMessage {
    /// As an entry of a list that allows nothing but it.
    pub(crate) fn as_message(&self) -> Result<Message, String> {
        let data = self.bytes()?;
        Ok(Message {
            report: self.report,
            starts: data.iter().map(|b| format!("{b:02x} ")).collect(),
            length: data.len(),
            stores: false,
            speeds: Vec::new(),
            frees: Vec::new(),
            about: String::new(),
        })
    }

    pub fn bytes(&self) -> Result<Vec<u8>, String> {
        let mut data = bytes(&self.data)?;
        if data.is_empty() || !(data.len()..=self.report.longest()).contains(&self.length) {
            return Err(format!("length {}: at least its own bytes", self.length));
        }
        data.resize(self.length, 0);
        Ok(data)
    }
}

/// USB ids as people write them: `"1b1c"`.
mod hex4 {
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    pub fn read<E: Error>(s: &str) -> Result<u16, E> {
        let digits = s.strip_prefix("0x").unwrap_or(s);
        if digits.len() != 4 {
            return Err(E::custom(format!("{s:?}: four hexadecimal digits")));
        }
        u16::from_str_radix(digits, 16).map_err(|_| E::custom(format!("{s:?}: four hexadecimal digits")))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<u16, D::Error> {
        read(&String::deserialize(d)?)
    }

    pub fn serialize<S: Serializer>(v: &u16, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&format!("{v:04x}"))
    }
}

mod hex4_option {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u16>, D::Error> {
        Option::<String>::deserialize(d)?.map(|s| super::hex4::read(&s)).transpose()
    }

    pub fn serialize<S: Serializer>(v: &Option<u16>, s: S) -> Result<S::Ok, S::Error> {
        match v {
            Some(v) => s.serialize_str(&format!("{v:04x}")),
            None => s.serialize_none(),
        }
    }
}

/// The number of an endpoint: `"81"`.
mod hex2_option {
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u8>, D::Error> {
        let read = |s: String| match s.strip_prefix("0x").unwrap_or(&s) {
            digits if digits.len() == 2 => u8::from_str_radix(digits, 16).map_err(|_| s.clone()),
            _ => Err(s),
        };
        let given = Option::<String>::deserialize(d)?;
        given.map(|s| read(s).map_err(|s| D::Error::custom(format!("{s:?}: two hexadecimal digits")))).transpose()
    }

    pub fn serialize<S: Serializer>(v: &Option<u8>, s: S) -> Result<S::Ok, S::Error> {
        match v {
            Some(v) => s.serialize_str(&format!("{v:02x}")),
            None => s.serialize_none(),
        }
    }
}

/// An id: small letters, digits and `_`, beginning with a letter.
pub fn check_id(what: &str, id: &str) -> Result<(), String> {
    let fits = (2..=32).contains(&id.len())
        && id.bytes().next().is_some_and(|b| b.is_ascii_lowercase())
        && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
    if fits { Ok(()) } else { Err(format!("{what} {id:?}: 2 to 32 small letters, digits or _, a letter first")) }
}

/// Characters that don't show, turn the reading direction or look like a space: with
/// them a name could read as another one.
fn unseen(c: char) -> bool {
    (c.is_whitespace() && c != ' ')
        || matches!(c, '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}'..='\u{1160}' | '\u{17b4}'..='\u{17b5}'
            | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}'
            | '\u{2800}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}' | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}'
            | '\u{e0000}'..='\u{e0fff}')
}

/// A manufacturer's name: plain letters, so that no letter of another alphabet and no
/// sign passes for one of them.
pub(crate) fn check_name(name: &str) -> Result<(), String> {
    check_text("name", name, 60, true)?;
    let fits = |c: char| c.is_ascii_alphanumeric() || " .,-&+'!".contains(c);
    if name.chars().all(fits) && name.bytes().any(|b| b.is_ascii_alphabetic()) {
        Ok(())
    } else {
        Err(format!("name {name:?}: letters from A to Z, digits, spaces and . , - & + ' !; its own spelling can go into about"))
    }
}

/// What is left of a name when all that looks alike is the same: `Exarnp1e  Ltd.` and
/// `example ltd`.
pub(crate) fn looks_like(name: &str) -> String {
    let same = |c: char| match c.to_ascii_lowercase() {
        '0' => 'o',
        '1' | 'l' | '!' => 'i',
        '2' => 'z',
        '3' => 'e',
        '4' => 'a',
        '5' => 's',
        '7' | '+' => 't',
        '6' | '8' | '9' | 'b' | 'q' => 'g',
        c => c,
    };
    let plain: String = name.chars().map(same).filter(char::is_ascii_alphanumeric).collect();
    plain.replace("rn", "m").replace("vv", "w").replace("ci", "d")
}

pub(crate) fn check_text(what: &str, text: &str, max: usize, needed: bool) -> Result<(), String> {
    if needed && text.trim().is_empty() {
        return Err(format!("{what} is missing"));
    }
    if text.chars().count() > max {
        return Err(format!("{what} is longer than {max} characters"));
    }
    if text.chars().any(|c| c.is_control() || unseen(c)) {
        return Err(format!("{what} has characters that can't be seen"));
    }
    Ok(())
}

pub(crate) fn check_link(what: &str, link: &str) -> Result<(), String> {
    check_text(what, link, 200, false)?;
    let plain = link.bytes().all(|b| b.is_ascii_graphic() && !b"\"'<>\\`".contains(&b));
    if link.is_empty() || (link.starts_with("https://") && link.len() > 8 && plain) {
        Ok(())
    } else {
        Err(format!("{what} {link:?}: an address beginning with https://"))
    }
}

impl UsbMatch {
    pub fn id(&self) -> UsbId {
        UsbId { vid: self.vid, pid: self.pid }
    }

    /// Whether an interface could be both.
    fn overlaps(&self, o: &Self) -> bool {
        fn may<T: PartialEq>(a: Option<T>, b: Option<T>) -> bool {
            a.is_none() || b.is_none() || a == b
        }
        // (Only HID interfaces tell two products with one id apart.)
        let hid = self.by == By::Hid && o.by == By::Hid;
        self.id() == o.id()
            && (!hid
                || (may(self.interface, o.interface) && may(self.usage_page, o.usage_page) && may(self.usage, o.usage)))
    }

    /// Neither one where typing is read nor one that is left alone on purpose, such as a
    /// device whose firmware is being written.
    pub(crate) fn check(&self) -> Result<(), String> {
        if closed(self.usage_page, self.usage) {
            return Err("the interface of a security key, scanner or card reader, or where typing is read, can't be a package's".into());
        }
        if let Some((_, _, why)) = candela_drivers::rules::never_opened().find(|(_, id, _)| *id == self.id()) {
            return Err(format!("usb {}: {why}; it isn't opened", self.id()));
        }
        self.check_way().map_err(|e| format!("usb {}: {e}", self.id()))
    }

    /// Whether what it says belongs to its kind of connection.
    fn check_way(&self) -> Result<(), String> {
        if self.by != By::Hid {
            if self.usage_page.is_some() || self.usage.is_some() {
                return Err("usage_page and usage belong to a HID interface".into());
            }
            if ARDUINO.contains(&self.vid) || SHARED.iter().any(|(vid, pids)| *vid == self.vid && pids.contains(&self.pid)) {
                return Err("many different devices have this id: the product needs one of its own".into());
            }
        }
        if self.by != By::Bulk && (self.out.is_some() || self.inp.is_some()) {
            return Err("out and in belong to a bulk connection".into());
        }
        if self.out.is_some_and(|e| e & 0x80 != 0) || self.inp.is_some_and(|e| e & 0x80 == 0) {
            return Err("an endpoint out is below 80, one in above".into());
        }
        // (A port opened at 1200 baud is how some boards are told to erase themselves.)
        match self.baud {
            Some(_) if self.by != By::Serial => Err("baud belongs to a serial connection".into()),
            Some(n) if !(9600..=4_000_000).contains(&n) => Err("baud: 9600 to 4000000".into()),
            _ => Ok(()),
        }
    }

    /// Whether it is the HID interface `i`.
    fn matches(&self, i: &candela_drivers::Interface) -> bool {
        self.by == By::Hid
            && (self.vid, self.pid) == (i.vid, i.pid)
            && self.interface.is_none_or(|n| n == i.number)
            && self.usage_page.is_none_or(|u| u == i.usage_page)
            && self.usage.is_none_or(|u| u == i.usage)
    }
}

/// An interface no package gets, as HID names it: where a mouse, a keyboard or a keypad
/// tells what is typed, a security key (page F1D0), a scanner and a card reader (8C, 8E).
fn closed(page: Option<u16>, usage: Option<u16>) -> bool {
    match page {
        Some(1) => matches!(usage, Some(2 | 6 | 7)),
        Some(page) => candela_drivers::PRIVATE_PAGES.contains(&page),
        None => false,
    }
}

impl Fan {
    fn check(&self) -> Result<(), String> {
        check_id("fan", &self.id)?;
        let at = |e: String| format!("fan {}: {e}", self.id);
        check_text("its name", &self.name, 40, true).map_err(at)?;
        if !self.lowest.is_finite() || !(0.0..=100.0).contains(&self.lowest) {
            return Err(at("lowest is a speed from 0 to 100 %".into()));
        }
        if self.kind == FanKind::Pump && (self.lowest < PUMP_FLOOR || self.can_stop) {
            return Err(at(format!("a pump never stops, and its lowest speed is at least {PUMP_FLOOR} %")));
        }
        if self.safe.is_empty() || self.safe.len() > 8 {
            return Err(at("safe: one to eight messages that make it safe without the module".into()));
        }
        self.safe.iter().try_for_each(|m| m.bytes().map(|_| ())).map_err(at)
    }
}

impl Product {
    fn check(&self) -> Result<(), String> {
        check_id("product", &self.id)?;
        let at = |e: String| format!("product {}: {e}", self.id);
        check_text("its name", &self.name, 80, true).map_err(at)?;
        self.check_looks().map_err(at)?;
        if self.usb.is_empty() || self.usb.len() > 32 {
            return Err(at("usb: 1 to 32 ids".into()));
        }
        self.usb.iter().try_for_each(UsbMatch::check).map_err(at)?;
        let two = |u: &UsbMatch| u.by != By::Hid && self.usb.iter().any(|o| o.id() == u.id() && o.by != By::Hid && o.by != u.by);
        if let Some(u) = self.usb.iter().find(|u| two(u)) {
            return Err(at(format!("usb {}: besides HID it has one other connection, bulk or serial", u.id())));
        }
        match (&self.module, self.like) {
            (Some(_), Some(_)) => Err(at("either module or like, not both".into())),
            (None, None) => Err(at("module, or like (a device Candela drives already) is missing".into())),
            (None, Some(_)) => {
                if !self.messages.is_empty() || !self.fans.is_empty() || self.update.is_some() || !self.screens.is_empty() {
                    return Err(at("messages, fans, screens and update belong to a module".into()));
                }
                if self.usb.iter().any(|u| u.by != By::Hid) {
                    return Err(at("like: only for HID devices".into()));
                }
                self.rules("check", "").iter().try_for_each(DeviceRule::validate).map_err(at)
            }
            (Some(module), None) => {
                if !module.ends_with(".wasm") {
                    return Err(at(format!("module {module:?}: a .wasm file")));
                }
                if self.messages.is_empty() || self.messages.len() > MAX_MESSAGES {
                    return Err(at(format!("messages: 1 to {MAX_MESSAGES} kinds of message the module sends")));
                }
                self.messages.iter().try_for_each(Message::check).map_err(at)?;
                let serial = self.every_usb().any(|u| u.by == By::Serial);
                let begin = self.update.iter().filter_map(|u| u.begin.as_ref()?.as_message().ok());
                let every: Vec<Message> =
                    self.messages.iter().chain(self.update.iter().flat_map(|u| &u.messages)).cloned().chain(begin).collect();
                check_lengths(&every, serial).map_err(at)?;
                self.reach("the message", self.messages.iter().map(|m| (m.report, m.starts.as_str())), false).map_err(at)?;
                if self.screens.len() > MAX_SCREENS {
                    return Err(at(format!("at most {MAX_SCREENS} screens")));
                }
                self.screens.iter().try_for_each(Screen::check).map_err(at)?;
                no_twins("screen", self.screens.iter().map(|s| s.id.as_str())).map_err(at)?;
                if self.fans.len() > MAX_FANS {
                    return Err(at(format!("at most {MAX_FANS} fans")));
                }
                self.fans.iter().try_for_each(Fan::check).map_err(at)?;
                no_twins("fan", self.fans.iter().map(|f| f.id.as_str())).map_err(at)?;
                self.check_speeds().map_err(at)?;
                self.update.iter().try_for_each(|u| u.check(self)).map_err(|e| at(format!("update: {e}")))
            }
        }
    }

    /// Its picture, its drawing and its page.
    fn check_looks(&self) -> Result<(), String> {
        if let Some(p) = self.picture.as_ref().filter(|p| !crate::pictures::is_name(p)) {
            return Err(format!("picture {p:?}: a .png or .webp file"));
        }
        if let Some(d) = self.drawing.as_ref().filter(|d| !d.ends_with(".json")) {
            return Err(format!("drawing {d:?}: a .json file"));
        }
        if self.module.is_none() && (self.drawing.is_some() || !self.page.is_empty()) {
            return Err("a drawing and a page belong to a module".into());
        }
        crate::page::check(&self.page)?;
        let fan = |id: &str| self.fans.iter().any(|f| f.id == id);
        for i in self.page.iter().flat_map(|s| &s.items) {
            if let Item::Fan { id } = i
                && !fan(id)
            {
                return Err(format!("page: there is no fan {id:?}"));
            }
        }
        Ok(())
    }

    /// Its interfaces, those in update mode too.
    pub fn every_usb(&self) -> impl Iterator<Item = &UsbMatch> {
        self.usb.iter().chain(self.update.iter().flat_map(|u| &u.usb))
    }

    /// Whether there is a connection for each of these messages. `updating`: those of update
    /// mode count too.
    pub(crate) fn reach<'a>(
        &self,
        what: &str,
        mut messages: impl Iterator<Item = (Report, &'a str)>,
        updating: bool,
    ) -> Result<(), String> {
        let has = |hid: bool| {
            let there = |u: &UsbMatch| (u.by == By::Hid) == hid;
            self.usb.iter().any(there) || (updating && self.every_usb().any(there))
        };
        let (hid, raw) = (has(true), has(false));
        match messages.find(|(r, _)| if *r == Report::Data { !raw } else { !hid }) {
            Some((Report::Data, starts)) => Err(format!("{what} {starts:?} is data: usb needs an entry with \"by\": \"bulk\" or \"serial\"")),
            Some((_, starts)) => Err(format!("{what} {starts:?} is a report: usb needs a HID interface, or it is \"data\"")),
            None => Ok(()),
        }
    }

    /// Whether anything of it needs the second format.
    fn newer(&self) -> bool {
        self.picture.is_some()
            || self.drawing.is_some()
            || !self.page.is_empty()
            || !self.screens.is_empty()
            || self.update.is_some()
            || self.usb.iter().any(|u| u.by != By::Hid)
    }

    /// Every fan is set by a listed message that says where its speed is, and what makes it
    /// safe is a listed message with a speed it may have.
    fn check_speeds(&self) -> Result<(), String> {
        let allowed = Allowed::new(&self.messages, &self.fans, true)?;
        for f in &self.fans {
            if !self.messages.iter().any(|m| m.speeds.iter().any(|s| s.fan == f.id)) {
                return Err(format!("fan {}: no message says where its speed is (speeds)", f.id));
            }
            for m in &f.safe {
                allowed.clone().admit(m.report, &m.bytes()?, std::time::Instant::now()).map_err(|e| {
                    format!("fan {}: its safe message {:?}: {e}", f.id, m.data)
                })?;
                // (It is sent after those of the other fans.)
                if !allowed.slows_nothing_but(m.report, &m.bytes()?, &f.id) {
                    return Err(format!("fan {}: its safe message {:?} slows another fan down", f.id, m.data));
                }
            }
            // The last word counts.
            let safe = |m: &SafeMessage| m.bytes().is_ok_and(|b| allowed.makes_safe(m.report, &b, &f.id));
            if !f.safe.last().is_some_and(safe) {
                return Err(format!(
                    "fan {}: its last safe message has to set it to full speed or give it back (speeds, frees)",
                    f.id
                ));
            }
        }
        Ok(())
    }

    /// The device rules that have Candela's own driver open it (none for a product
    /// with a module).
    pub fn rules(&self, maker: &str, maker_name: &str) -> Vec<DeviceRule> {
        let Some(like) = self.like else { return Vec::new() };
        self.usb
            .iter()
            .map(|u| DeviceRule {
                format: candela_drivers::rules::FORMAT.into(),
                id: format!("maker.{maker}.{}", self.id),
                name: self.name.clone(),
                vendor: maker_name.chars().take(60).collect(),
                usb: u.id(),
                like,
                description: String::new(),
                author: String::new(),
                version: 1,
            })
            .collect()
    }
}

fn no_twins<'a>(what: &str, ids: impl Iterator<Item = &'a str>) -> Result<(), String> {
    let mut seen = std::collections::BTreeSet::new();
    for id in ids {
        if !seen.insert(id) {
            return Err(format!("two {what}s are called {id}"));
        }
    }
    Ok(())
}

impl Manifest {
    /// Reads and checks `maker.json`.
    pub fn parse(json: &[u8]) -> Result<Self, String> {
        #[derive(Deserialize)]
        struct Format {
            format: String,
        }
        // First the format alone: a newer one may have fields this version doesn't know.
        let f: Format = serde_json::from_slice(json).map_err(|e| format!("maker.json: {e}"))?;
        if f.format != FORMAT && f.format != FORMAT_2 {
            return Err(format!("the package needs a newer version of Candela (it is {:?})", crate::plain(&f.format, 40)));
        }
        let m: Manifest = serde_json::from_slice(json).map_err(|e| format!("maker.json: {e}"))?;
        m.check().map_err(|e| format!("maker.json: {e}"))?;
        Ok(m)
    }

    fn check(&self) -> Result<(), String> {
        check_id("maker", &self.maker)?;
        check_name(&self.name)?;
        check_text("about", &self.about, 600, false)?;
        check_link("website", &self.website)?;
        check_link("support", &self.support)?;
        if self.format == FORMAT && (self.logo.is_some() || self.products.iter().any(Product::newer)) {
            return Err(format!("logo, picture, drawing, page, screens, update and by need \"format\": \"{FORMAT_2}\""));
        }
        if let Some(l) = self.logo.as_ref().filter(|l| !crate::pictures::is_name(l)) {
            return Err(format!("logo {l:?}: a .png or .webp file"));
        }
        if self.products.is_empty() || self.products.len() > MAX_PRODUCTS {
            return Err(format!("products: 1 to {MAX_PRODUCTS}"));
        }
        self.products.iter().try_for_each(Product::check)?;
        for (i, p) in self.products.iter().enumerate() {
            let both = |o: &&Product| p.every_usb().any(|u| o.every_usb().any(|v| u.overlaps(v)));
            if let Some(o) = self.products[..i].iter().find(both) {
                return Err(format!("products {} and {}: the same USB id and interface; which one is it?", o.id, p.id));
            }
        }
        no_twins("product", self.products.iter().map(|p| p.id.as_str()))
    }

    /// Which of the HID interfaces `listed` (each with the path it is opened by) the
    /// package's modules drive: places in the list, with the product.
    ///
    /// No module gets to see what is typed, nor a security key: a path is left out when
    /// anything behind it is [`closed`]. (On Linux and macOS all parts of an interface have one path,
    /// and whoever opens it reads them all, whichever part was asked for.)
    pub fn driven<'a>(&'a self, listed: &[(String, candela_drivers::Interface)]) -> Vec<(usize, &'a Product)> {
        self.interfaces(listed, |p| &p.usb)
    }

    /// The same for devices in update mode.
    pub fn updating<'a>(&'a self, listed: &[(String, candela_drivers::Interface)]) -> Vec<(usize, &'a Product)> {
        self.interfaces(listed, |p| p.update.as_ref().map_or(&[], |u| &u.usb))
    }

    fn interfaces<'a>(
        &'a self,
        listed: &[(String, candela_drivers::Interface)],
        usb: impl Fn(&Product) -> &[UsbMatch],
    ) -> Vec<(usize, &'a Product)> {
        let kept: std::collections::HashSet<&str> =
            listed.iter().filter(|(_, i)| closed(Some(i.usage_page), Some(i.usage))).map(|(path, _)| path.as_str()).collect();
        let product = |i| self.products.iter().find(|p| p.module.is_some() && usb(p).iter().any(|u| u.matches(i)));
        listed
            .iter()
            .enumerate()
            .filter(|(_, (path, _))| !kept.contains(path.as_str()))
            .filter_map(|(at, (_, i))| Some((at, product(i)?)))
            .collect()
    }

    /// The products driven by raw USB or a serial port, with that entry of theirs. `updating`:
    /// those in update mode.
    pub fn by_wire(&self, updating: bool) -> impl Iterator<Item = (&Product, &UsbMatch)> {
        self.products.iter().filter(|p| p.module.is_some()).flat_map(move |p| {
            let usb = if updating { p.update.as_ref().map_or(&[][..], |u| &u.usb) } else { &p.usb[..] };
            usb.iter().filter(|u| u.by != By::Hid).map(move |u| (p, u))
        })
    }

    /// The device rules of the products that need no module.
    pub fn rules(&self) -> Vec<DeviceRule> {
        self.products.iter().flat_map(|p| p.rules(&self.maker, &self.name)).collect()
    }

    /// What this version may do that `old` may not: any device, message or fan that isn't
    /// there the same or with a stricter limit, or another name. A version with any of it
    /// is never installed without the user.
    pub fn more_than(&self, old: &Self) -> Vec<More> {
        let message = |m: &Message, o: &Message| {
            let same = |t: &str| t.split_whitespace().map(str::to_lowercase).collect::<Vec<_>>();
            m.report == o.report
                && same(&m.starts) == same(&o.starts)
                && m.length <= o.length
                && (m.stores, &m.speeds, &m.frees) == (o.stores, &o.speeds, &o.frees)
        };
        let fan = |f: &Fan, o: &Fan| {
            (&f.id, f.kind, &f.safe, f.hands_back) == (&o.id, o.kind, &o.safe, o.hands_back)
                && f.lowest >= o.lowest
                && (o.can_stop || !f.can_stop)
        };
        let mut more = Vec::new();
        if self.name != old.name {
            more.push(More::Name { name: old.name.clone() });
        }
        for p in &self.products {
            let Some(o) = old.products.iter().find(|o| o.id == p.id) else {
                more.push(More::Product { name: p.name.clone() });
                continue;
            };
            if (p.module.is_some(), p.like) != (o.module.is_some(), o.like) {
                more.push(More::Driver { name: p.name.clone() });
            }
            let new = p.usb.iter().filter(|u| !o.usb.contains(u));
            let waiting = p.update.iter().flat_map(|u| &u.usb).filter(|u| !o.every_usb().any(|v| v == *u));
            more.extend(new.chain(waiting).map(|u| More::Usb { id: u.id().to_string() }));
            let new = p.messages.iter().filter(|m| !o.messages.iter().any(|x| message(m, x)));
            more.extend(new.map(|m| More::Message { starts: m.starts.clone(), about: m.about.clone() }));
            // An entry with a limit that is gone would leave only the wider ones.
            let gone = o.messages.iter().filter(|x| x.limits() && !p.messages.iter().any(|m| message(m, x)));
            more.extend(gone.map(|x| More::Limit { starts: x.starts.clone(), about: x.about.clone() }));
            let new = p.fans.iter().filter(|f| !o.fans.iter().any(|x| fan(f, x)));
            more.extend(new.map(|f| More::Fan { name: f.name.clone() }));
            if p.update.is_some() && p.update != o.update {
                more.push(More::Firmware { name: p.name.clone() });
            }
        }
        more
    }

    /// Every text in it that people read, for its translations. (Names of products and of the
    /// manufacturer stay as they are.)
    pub fn texts(&self) -> std::collections::BTreeSet<&str> {
        let mut out = std::collections::BTreeSet::from([self.about.as_str()]);
        for p in &self.products {
            out.extend(p.fans.iter().map(|f| f.name.as_str()));
            out.extend(p.screens.iter().map(|s| s.name.as_str()));
            let updates = p.update.iter().flat_map(|u| &u.messages);
            out.extend(p.messages.iter().chain(updates).map(|m| m.about.as_str()));
            out.extend(crate::page::texts(&p.page));
        }
        out.remove("");
        out
    }

    /// Every USB id the package names, those in update mode too.
    pub fn usb_ids(&self) -> std::collections::BTreeSet<(u16, u16)> {
        self.products.iter().flat_map(Product::every_usb).map(|u| (u.vid, u.pid)).collect()
    }
}

/// One thing a version may do that another may not ([`Manifest::more_than`]).
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum More {
    /// It has another name than this one so far.
    Name { name: String },
    /// A product more.
    Product { name: String },
    /// A product is driven another way.
    Driver { name: String },
    /// Another USB id, or another interface of one.
    Usb { id: String },
    /// A message that is new or no longer the same.
    Message { starts: String, about: String },
    /// A message that no longer has its limit.
    Limit { starts: String, about: String },
    /// A fan that is new, or whose limits aren't the same.
    Fan { name: String },
    /// It can install firmware, or does it another way.
    Firmware { name: String },
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::{Value, json};

    pub fn sample() -> Value {
        json!({
            "format": FORMAT, "maker": "example", "name": "Example Lighting", "version": "1.0.0",
            "about": "Hubs.", "website": "https://example.com", "support": "https://example.com/support",
            "products": [{
                "id": "hub_pro", "name": "Hub Pro", "kind": "controller",
                "usb": [{ "vid": "1209", "pid": "0001", "usage_page": "ff00" }],
                "module": "hub.wasm",
                "messages": [{ "report": "output", "starts": "00 A0", "length": 65 },
                             { "report": "output", "starts": "00 F0", "length": 65, "speeds": [{ "fan": "pump", "at": 2 }] }],
                "fans": [{ "id": "pump", "name": "Pump", "kind": "pump", "lowest": 40,
                           "safe": [{ "report": "output", "data": "00 F0 64", "length": 65 }] }]
            }]
        })
    }

    fn parse(v: &Value) -> Result<Manifest, String> {
        Manifest::parse(v.to_string().as_bytes())
    }

    /// The sample with the value at `path` replaced.
    fn with(path: &str, v: Value) -> Value {
        let mut m = sample();
        let (parent, key) = path.rsplit_once('/').unwrap();
        m.pointer_mut(parent).unwrap()[key] = v;
        m
    }

    #[test]
    fn a_package_is_described() {
        let m = parse(&sample()).unwrap();
        assert_eq!(m.usb_ids().into_iter().collect::<Vec<_>>(), [(0x1209, 1)]);
        assert_eq!(m.products[0].fans[0].safe[0].bytes().unwrap().len(), 65);
        assert_eq!(serde_json::from_value::<Manifest>(serde_json::to_value(&m).unwrap()).unwrap(), m);
        let driven = m.driven(&[listed("a", 0xFF01, 1), listed("b", 0xFF00, 1)]);
        assert_eq!(driven, [(1, &m.products[0])]);
    }

    fn listed(path: &str, page: u16, usage: u16) -> (String, candela_drivers::Interface) {
        (path.into(), candela_drivers::Interface::new(0x1209, 1, 0, page, usage, ""))
    }

    #[test]
    fn typing_and_security_keys_are_no_packages() {
        let mut m = parse(&sample()).unwrap();
        m.products[0].usb[0].usage_page = None;
        for (page, usage) in [(1, 2), (1, 6), (1, 7), (0xF1D0, 1), (0x8C, 2), (0x8E, 1)] {
            // As Windows lists a keyboard, a path for each part, and as Linux does.
            let own = [listed("typing", page, usage), listed("own", 0xFF00, 1)];
            assert_eq!(m.driven(&own).iter().map(|(at, _)| *at).collect::<Vec<_>>(), [1]);
            let shared = [listed("hidraw3", 0xFF00, 1), listed("hidraw3", page, usage), listed("hidraw4", 0x0C, 1)];
            assert_eq!(m.driven(&shared).iter().map(|(at, _)| *at).collect::<Vec<_>>(), [2]);
        }
        let typing = json!([{ "vid": "1209", "pid": "0001", "usage_page": "0001", "usage": "0006" }]);
        assert!(parse(&with("/products/0/usb", typing)).is_err());
        for page in ["f1d0", "008c", "008e"] {
            let usb = json!([{ "vid": "1209", "pid": "0001", "usage_page": page }]);
            assert!(parse(&with("/products/0/usb", usb)).is_err(), "{page}");
        }
    }

    #[test]
    fn mistakes_are_named() {
        let err = |path: &str, v: Value| parse(&with(path, v)).unwrap_err();
        assert!(err("/format", json!("candela.maker/9")).contains("newer version"));
        for id in ["", "a", "Example", "exa-mple", "1example", "../x", "a b"] {
            assert!(err("/maker", json!(id)).contains("maker"), "{id:?}");
        }
        for name in ["Exa\u{202e}mple", "Exam\u{200b}ple", "Example\u{a0}Lighting", "Ex\u{430}mple", "Examp|e", "Ex@mple", "..."] {
            assert!(parse(&with("/name", json!(name))).is_err(), "{name:?}");
        }
        for name in ["be quiet!", "G.SKILL", "Example & Sons, Ltd.", "8BitDo"] {
            assert!(check_name(name).is_ok(), "{name}");
        }
        for text in ["Hub\u{200b}", "Hub\nPro", "Hub\u{3000}Pro"] {
            assert!(err("/products/0/name", json!(text)).contains("can't be seen"), "{text:?}");
        }
        assert!(parse(&with("/about", json!("灯光控制器, Größe"))).is_ok());
        for link in ["http://example.com", "javascript:alert(1)", "https://", "https://a\"b"] {
            assert!(err("/website", json!(link)).contains("https://"), "{link}");
        }
        assert!(err("/products", json!([])).contains("products"));
        assert!(err("/products/0/usb/0/vid", json!("1b1")).contains("four hexadecimal"));
        assert!(err("/products/0/messages", json!([])).contains("messages"));
        assert!(err("/products/0/module", json!("hub.exe")).contains(".wasm"));
        assert!(err("/products/0/module", Value::Null).contains("module, or like"));
        assert!(err("/products/0/fans/0/lowest", json!(5)).contains("pump"));
        assert!(err("/products/0/fans/0/safe", json!([])).contains("safe"));
        let safe = |data: &str| json!([{ "report": "output", "data": data, "length": 65 }]);
        assert!(err("/products/0/fans/0/safe", safe("00 F0 10")).contains("speed"), "too slow to be safe");
        assert!(err("/products/0/fans/0/safe", safe("00 EE 64")).contains("isn't on the package's list"));
        assert!(err("/products/0/fans/0/safe", safe("00 A0 64")).contains("full speed or give it back"), "a colour");
        assert!(err("/products/0/fans/0/safe", safe("00 F0 32")).contains("full speed or give it back"), "half speed");
        assert!(err("/products/0/messages/1/speeds", json!([])).contains("where its speed is"));
        assert!(err("/products/0/messages/1/speeds/0/fan", json!("other")).contains("no fan"));
        assert!(err("/products/0/surprise", json!(1)).contains("surprise"));
        let twice = json!([sample()["products"][0], sample()["products"][0]]);
        assert!(err("/products", twice).contains("which one is it"));
        let mut two = json!([sample()["products"][0], sample()["products"][0]]);
        two[1]["usb"][0]["usage_page"] = json!("ff01");
        assert!(err("/products", two.clone()).contains("two products"));
        two[1]["id"] = json!("hub_two");
        assert!(parse(&with("/products", two.clone())).is_ok(), "another interface of the same device");
        two[1]["usb"][0]["usage_page"] = Value::Null;
        assert!(err("/products", two).contains("which one is it"));
        // A device being written new firmware is nobody's.
        let (_, id, _) = candela_drivers::rules::never_opened().next().unwrap();
        let usb = json!([{ "vid": format!("{:04x}", id.vid), "pid": format!("{:04x}", id.pid) }]);
        assert!(err("/products/0/usb", usb).contains("isn't opened"));
    }

    #[test]
    fn a_version_that_reaches_further_is_noticed() {
        let old = parse(&sample()).unwrap();
        let further = |path: &str, v: Value| !parse(&with(path, v)).unwrap().more_than(&old).is_empty();
        assert!(!further("/version", json!("2.0.0")));
        assert!(!further("/products/0/fans/0/lowest", json!(50)), "a pump that runs faster");
        assert!(!further("/products/0/messages/0/length", json!(33)));
        assert!(!further("/products/0/messages/0/about", json!("colours")));
        assert!(further("/products/0/fans/0/lowest", json!(30)));
        assert!(further("/name", json!("Somebody Else")));
        assert!(further("/products/0/messages/0/length", json!(100)));
        assert!(further("/products/0/messages/0/starts", json!("00 A1")));
        assert!(further("/products/0/messages/0/report", json!("feature")));
        let mut finer = with("/products/0/messages/1/speeds/0/full", json!(200));
        finer["products"][0]["fans"][0]["safe"][0]["data"] = json!("00 F0 C8");
        assert!(!parse(&finer).unwrap().more_than(&old).is_empty(), "the same number is a lower speed");
        assert!(further("/products/0/usb/0/usage_page", Value::Null), "another interface of the device");
        assert!(further("/products/0/id", json!("hub_two")));
        assert!(further("/products/0/messages/0/stores", json!(true)));
        assert!(further("/products/0/usb/0/pid", json!("0009")));
        let mut fan = sample()["products"][0]["fans"][0].clone();
        fan["id"] = json!("other");
        let mut more = sample();
        more["products"][0]["fans"] = json!([sample()["products"][0]["fans"][0], fan]);
        more["products"][0]["messages"][1]["speeds"] = json!([{ "fan": "pump", "at": 2 }, { "fan": "other", "at": 2 }]);
        assert!(parse(&more).unwrap().more_than(&old).contains(&More::Fan { name: "Pump".into() }));
        // Any limit that is gone, also where a wider entry takes the message now.
        let list = |entries: &[Value]| {
            let mut m = sample();
            m["products"][0]["fans"][0]["hands_back"] = json!(true);
            m["products"][0]["messages"].as_array_mut().unwrap().extend(entries.iter().cloned());
            parse(&m).unwrap()
        };
        let wide = json!({ "report": "output", "starts": "00 A7", "length": 65 });
        for limit in [("frees", json!(["pump"])), ("stores", json!(true))] {
            let mut entry = json!({ "report": "output", "starts": "00 A7 01", "length": 65 });
            entry[limit.0] = limit.1;
            let limited = list(&[wide.clone(), entry]);
            let more = list(std::slice::from_ref(&wide)).more_than(&limited);
            assert_eq!(more, [More::Limit { starts: "00 A7 01".into(), about: String::new() }], "{}", limit.0);
            assert!(limited.more_than(&limited).is_empty());
        }
    }

    #[test]
    fn a_fans_safe_messages_leave_the_other_fans_alone() {
        let mut m = sample();
        let p = &mut m["products"][0];
        p["messages"][1]["speeds"] = json!([{ "fan": "pump", "at": 2 }, { "fan": "fan", "at": 3 }]);
        let sends = |data: &[&str]| -> Vec<Value> {
            data.iter().map(|d| json!({ "report": "output", "data": d, "length": 65 })).collect()
        };
        p["fans"][0]["safe"] = json!(sends(&["00 F0 64 64"]));
        p["fans"].as_array_mut().unwrap().push(json!({ "id": "fan", "name": "Fan", "kind": "fan", "lowest": 20,
            "safe": sends(&["00 F0 64 32", "00 F0 64 64"]) }));
        parse(&m).unwrap();
        m["products"][0]["fans"][1]["safe"] = json!(sends(&["00 F0 32 64", "00 F0 64 64"]));
        assert!(parse(&m).unwrap_err().contains("slows another fan"));
    }

    #[test]
    fn a_product_like_a_known_one_needs_no_code() {
        let like = |vid: &str, pid: &str| {
            let mut m = sample();
            m["products"][0] = json!({ "id": "strip", "name": "Strip", "usb": [{ "vid": "1209", "pid": "0002" }],
                "like": { "vid": vid, "pid": pid } });
            parse(&m)
        };
        let m = like("0b05", "19af").unwrap();
        let rules = m.rules();
        assert_eq!((rules.len(), rules[0].id.as_str()), (1, "maker.example.strip"));
        let hid = ("a".to_string(), candela_drivers::Interface::new(0x1209, 2, 0, 0, 0, ""));
        assert!(m.driven(&[hid]).is_empty(), "Candela's own driver has it");
        assert!(like("0cf2", "a102").unwrap_err().contains("fans"), "a hub with fans");
    }

    #[test]
    fn other_connections_than_hid() {
        let raw = |usb: Value, report: &str| {
            let mut m = sample();
            m["format"] = json!(FORMAT_2);
            m["products"][0]["usb"] = usb;
            m["products"][0]["fans"] = json!([]);
            m["products"][0]["messages"] = json!([{ "report": report, "starts": "A0", "length": 65 }]);
            m
        };
        let bulk = json!({ "vid": "1209", "pid": "0001", "by": "bulk", "interface": 1, "out": "01", "in": "81" });
        let m = parse(&raw(json!([bulk]), "data")).unwrap();
        let (p, u) = m.by_wire(false).next().unwrap();
        assert_eq!((p.id.as_str(), u.by, u.out, u.inp), ("hub_pro", By::Bulk, Some(1), Some(0x81)));
        assert!(m.driven(&[listed("a", 0xFF00, 1)]).is_empty(), "its HID interface isn't the package's");
        assert_eq!(serde_json::from_value::<Manifest>(serde_json::to_value(&m).unwrap()).unwrap(), m);
        let both = json!([bulk, { "vid": "1209", "pid": "0001", "usage_page": "ff00" }]);
        assert!(parse(&raw(both.clone(), "output")).is_ok());
        let err = |usb: Value, report: &str| parse(&raw(usb, report)).unwrap_err();
        assert!(err(json!([bulk]), "output").contains("needs a HID interface"));
        assert!(err(json!([{ "vid": "1209", "pid": "0001" }]), "data").contains("\"bulk\" or \"serial\""));
        let serial = |vid: &str, pid: &str| json!([{ "vid": vid, "pid": pid, "by": "serial", "baud": 115200 }]);
        assert!(parse(&raw(serial("1209", "0001"), "data")).is_ok());
        for (vid, pid) in [("1a86", "7523"), ("2341", "0043"), ("0483", "5740")] {
            assert!(err(serial(vid, pid), "data").contains("many different devices"), "{vid}:{pid}");
        }
        let odd = [json!({ "by": "bulk", "usage": "0001" }), json!({ "by": "bulk", "out": "81" }), json!({ "by": "serial", "in": "81" }),
                   json!({ "by": "serial", "baud": 1200 }), json!({ "by": "bulk", "baud": 9600 })];
        for mut o in odd {
            (o["vid"], o["pid"]) = (json!("1209"), json!("0001"));
            assert!(parse(&raw(json!([o]), "data")).is_err(), "{o}");
        }
        let two = json!([bulk, { "vid": "1209", "pid": "0001", "by": "serial" }]);
        assert!(err(two, "data").contains("one other connection"));
        let mut old = raw(json!([bulk]), "data");
        old["format"] = json!(FORMAT);
        assert!(parse(&old).unwrap_err().contains(FORMAT_2));
    }

    #[test]
    fn screens_are_described() {
        let screen = |change: Value| {
            let mut s = json!({ "id": "round", "name": "Screen", "width": 240, "height": 240, "round": true, "format": "jpeg", "fps": 20 });
            change.as_object().unwrap().iter().for_each(|(k, v)| s[k] = v.clone());
            let mut m = sample();
            (m["format"], m["products"][0]["screens"]) = (json!(FORMAT_2), json!([s]));
            parse(&m)
        };
        let m = screen(json!({ "quality": 90, "most_bytes": 65536, "turned": 90, "brightness": true, "again_every_ms": 1000 })).unwrap();
        assert!(m.texts().contains("Screen"));
        assert!(screen(json!({ "format": "rgb565" })).is_ok());
        for wrong in [json!({ "width": 5000 }), json!({ "fps": 0 }), json!({ "turned": 45 }), json!({ "format": "rgb888", "quality": 9 }),
                      json!({ "format": "rgb888", "width": 2000, "height": 2000 }), json!({ "id": "A b" }), json!({ "format": "png" })] {
            assert!(screen(wrong.clone()).is_err(), "{wrong}");
        }
    }
}
