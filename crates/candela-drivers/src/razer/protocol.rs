//! Razer's 90-byte HID feature report (`docs/protocols/razer.md`, sections 3 to 6,
//! and `docs/protocols/razer-2.md`, sections 3 to 6, for the laptops, speakers and
//! accessories): the requests this driver builds, the allow-list every report
//! passes before it is sent ([`allowed`], [`allowed_argb`]; section 11 of both
//! files lists what it keeps out), and the replies.

use candela_core::Rgb;

/// The message (section 4).
pub(super) const MESSAGE_LEN: usize = 90;
/// A hidapi feature report: report id 0, then the message.
pub(super) const REPORT_LEN: usize = MESSAGE_LEN + 1;
/// Argument bytes in a message.
pub(super) const ARGS_LEN: usize = 80;
/// The ARGB controller's colour report on interface 1, report id 0 first.
pub(super) const ARGB_REPORT_LEN: usize = 321;
/// LEDs that fit one frame-row message: 5 + 25 × 3 = 80 argument bytes.
pub(super) const MAX_ROW_LEDS: usize = 25;
/// The one-row frame's fixed data size (razer-2.md, G12), and the LEDs that fit
/// it: 2 + 16 × 3 = 50 bytes.
pub(super) const ONE_ROW_SIZE: u8 = 0x32;
pub(super) const ONE_ROW_MAX: usize = 16;
/// LEDs one ARGB channel drives (section 4).
pub(super) const ARGB_MAX_LEDS: usize = 80;
/// The ARGB controller's channels.
pub(super) const ARGB_CHANNELS: usize = 6;

// Offsets in a hidapi buffer: the message's plus one.
const AT_STATUS: usize = 1;
const AT_TID: usize = 2;
const AT_PACKETS: usize = 3;
const AT_PROTOCOL: usize = 5;
const AT_SIZE: usize = 6;
const AT_CLASS: usize = 7;
const AT_ID: usize = 8;
const AT_ARGS: usize = 9;
const AT_CHECKSUM: usize = 89;
const AT_RESERVED: usize = 90;

/// The storage byte that saves nothing (section 4), the only one Candela sends.
pub(super) const NOT_SAVED: u8 = 0x00;
/// "Custom frame": show what the frame rows put in the device's buffer.
pub(super) const EFFECT_CUSTOM_FRAME: u8 = 0x08;
/// The highest effect id section 4 names (wheel).
pub(super) const EFFECT_LAST: u8 = 0x0A;
/// Device modes (section 10).
pub(super) const MODE_NORMAL: u8 = 0x00;
pub(super) const MODE_DRIVER: u8 = 0x03;
/// The profile bytes the saved-lighting reads take: 01 is profile 1 (section 4).
pub(super) const FIRST_PROFILE: u8 = 0x01;
const LAST_PROFILE: u8 = 0x05;
/// Transaction ids (section 5).
pub(super) const TID_1F: u8 = 0x1F;
pub(super) const TID_3F: u8 = 0x3F;
pub(super) const TID_9F: u8 = 0x9F;
pub(super) const TID_FF: u8 = 0xFF;
/// The report id in front of the message: 00, and 07 on the Leviathan V2 and V2 X
/// (razer-2.md section 3).
pub(super) const REPORT_ID: u8 = 0x00;
pub(super) const REPORT_ID_SOUNDBAR: u8 = 0x07;
/// The LED id of the standard-set brightness read `03 83 01 05` (razer-2.md 6.1,
/// 6.2) and of most products' `03 03`.
pub(super) const BACKLIGHT: u8 = 0x05;
/// The ARGB colour report's first byte: channels 1 to 5, and channel 6 (section 4).
const ARGB_ROW: u8 = 0x04;
const ARGB_LAST_ROW: u8 = 0x84;

/// The status byte of a reply (section 5).
pub(super) mod status {
    /// The device hasn't handled the command yet.
    pub(in crate::razer) const NEW: u8 = 0x00;
    /// Still working, or a receiver still relaying.
    pub(in crate::razer) const BUSY: u8 = 0x01;
    pub(in crate::razer) const OK: u8 = 0x02;
    /// Refused.
    pub(in crate::razer) const FAILED: u8 = 0x03;
    /// The device behind a receiver didn't answer: asleep, off or out of range.
    pub(in crate::razer) const TIMEOUT: u8 = 0x04;
    pub(in crate::razer) const UNSUPPORTED: u8 = 0x05;
}

/// The products that take the device-mode commands (sections 6 and 7): the Mouse
/// Dock Pro, the Charging Pad Chroma and the Chroma Mug Holder (razer-2.md 7.2).
/// Section 11 of both files forbids them to every other device, the Tartarus Pro
/// (`1532:0244`), the laptops and the Kraken Kitty Edition above all.
pub(super) const DEVICE_MODE_PIDS: [u16; 3] = [0x00A4, 0x0F26, 0x0F07];

/// A command class and id (section 4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Cmd {
    pub(super) class: u8,
    pub(super) id: u8,
}

impl Cmd {
    pub(super) const fn new(class: u8, id: u8) -> Self {
        Self { class, id }
    }

    pub(super) const FRAME_ROW: Cmd = Cmd::new(0x0F, 0x03);
    /// Show the frame, and the effect put back at stop.
    pub(super) const EFFECT: Cmd = Cmd::new(0x0F, 0x02);
    pub(super) const STANDARD_ROW: Cmd = Cmd::new(0x03, 0x0B);
    pub(super) const STANDARD_SHOW: Cmd = Cmd::new(0x03, 0x0A);
    /// The one-row frame of the Chroma Mug Holder (razer-2.md 6.2) and a few old
    /// devices (razer.md 16.4 to 16.7).
    pub(super) const ONE_ROW: Cmd = Cmd::new(0x03, 0x0C);
    /// The standard set's brightness, not saved, and its read (razer-2.md 6.1, 6.2).
    pub(super) const SET_STANDARD_BRIGHTNESS: Cmd = Cmd::new(0x03, 0x03);
    pub(super) const STANDARD_BRIGHTNESS: Cmd = Cmd::new(0x03, 0x83);
    /// One LED's colour and effect in the early Chroma devices, and their reads
    /// (section 16.12).
    pub(super) const LED_COLOUR: Cmd = Cmd::new(0x03, 0x01);
    pub(super) const LED_EFFECT: Cmd = Cmd::new(0x03, 0x02);
    pub(super) const READ_LED_COLOUR: Cmd = Cmd::new(0x03, 0x81);
    pub(super) const READ_LED_EFFECT: Cmd = Cmd::new(0x03, 0x82);
    /// The laptops' backlight brightness read (razer-2.md 6.1).
    pub(super) const LAPTOP_BRIGHTNESS: Cmd = Cmd::new(0x0E, 0x84);
    pub(super) const FIRMWARE: Cmd = Cmd::new(0x00, 0x81);
    pub(super) const SERIAL: Cmd = Cmd::new(0x00, 0x82);
    pub(super) const LAYOUT: Cmd = Cmd::new(0x00, 0x86);
    pub(super) const MODE: Cmd = Cmd::new(0x00, 0x84);
    pub(super) const SET_MODE: Cmd = Cmd::new(0x00, 0x04);
    pub(super) const PAIRED: Cmd = Cmd::new(0x00, 0xBF);
    pub(super) const REGIONS: Cmd = Cmd::new(0x0F, 0x80);
    pub(super) const REGION_EFFECTS: Cmd = Cmd::new(0x0F, 0x81);
    pub(super) const ACTIVE_PROFILE: Cmd = Cmd::new(0x05, 0x84);
    pub(super) const SAVED_EFFECT: Cmd = Cmd::new(0x0F, 0x82);
    pub(super) const BRIGHTNESS: Cmd = Cmd::new(0x0F, 0x84);
    pub(super) const SET_BRIGHTNESS: Cmd = Cmd::new(0x0F, 0x04);
    pub(super) const BATTERY: Cmd = Cmd::new(0x07, 0x80);
    pub(super) const CHARGING: Cmd = Cmd::new(0x07, 0x84);
    pub(super) const ARGB_SIZES: Cmd = Cmd::new(0x0F, 0x88);
}

impl Cmd {
    /// A read: bit 7 of the command id is set (section 4).
    pub(super) fn is_read(self) -> bool {
        self.id & 0x80 != 0
    }
}

impl std::fmt::Display for Cmd {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:02X} {:02X}", self.class, self.id)
    }
}

/// One request: transaction id, command, data size and arguments. Status, packet
/// count and protocol type are always 0 (section 6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Request {
    pub(super) tid: u8,
    pub(super) cmd: Cmd,
    pub(super) size: u8,
    pub(super) args: [u8; ARGS_LEN],
}

impl Request {
    fn new(tid: u8, cmd: Cmd, size: usize, args: &[u8]) -> Self {
        debug_assert!(args.len() <= size && size <= ARGS_LEN);
        let mut a = [0u8; ARGS_LEN];
        let n = args.len().min(ARGS_LEN);
        a[..n].copy_from_slice(&args[..n]);
        Self {
            tid,
            cmd,
            size: size.min(ARGS_LEN) as u8,
            args: a,
        }
    }

    /// The hidapi buffer: report id 0, then the message with its checksum.
    #[cfg(test)]
    pub(super) fn report(&self) -> [u8; REPORT_LEN] {
        self.report_as(REPORT_ID)
    }

    /// The hidapi buffer with report id `report_id` first; the checksum doesn't
    /// cover it (razer-2.md section 3).
    pub(super) fn report_as(&self, report_id: u8) -> [u8; REPORT_LEN] {
        let mut b = [0u8; REPORT_LEN];
        b[0] = report_id;
        b[AT_TID] = self.tid;
        b[AT_SIZE] = self.size;
        b[AT_CLASS] = self.cmd.class;
        b[AT_ID] = self.cmd.id;
        b[AT_ARGS..AT_ARGS + ARGS_LEN].copy_from_slice(&self.args);
        b[AT_CHECKSUM] = checksum(&b);
        b
    }
}

/// XOR of message bytes 2 to 87 (buffer bytes 3 to 88): the status, the
/// transaction id and the reserved last byte are not in it (section 5).
pub(super) fn checksum(report: &[u8]) -> u8 {
    report[AT_PACKETS..AT_CHECKSUM].iter().fold(0, |x, b| x ^ b)
}

fn rgb(colors: &[Rgb]) -> impl Iterator<Item = u8> + '_ {
    colors.iter().flat_map(|c| [c.r, c.g, c.b])
}

/// One frame row of the extended set, `colors` from column `first` on (at most
/// [`MAX_ROW_LEDS`]): `0F 03`, data size 5 + 3n (section 4).
pub(super) fn frame_row(tid: u8, row: u8, first: u8, colors: &[Rgb]) -> Request {
    debug_assert!((1..=MAX_ROW_LEDS).contains(&colors.len()));
    let last = first + (colors.len() as u8).saturating_sub(1);
    let args: Vec<u8> = [0x00, 0x00, row, first, last]
        .into_iter()
        .chain(rgb(colors))
        .collect();
    Request::new(tid, Cmd::FRAME_ROW, args.len(), &args)
}

/// Show the frame, extended set, not saved: `0F 02`, size 0C, `00 00 08` (G2).
pub(super) fn show_frame(tid: u8) -> Request {
    Request::new(
        tid,
        Cmd::EFFECT,
        0x0C,
        &[NOT_SAVED, 0x00, EFFECT_CUSTOM_FRAME],
    )
}

/// One frame row of the standard set: `03 0B`, size 4 + 3n, `FF rr ff ll` (section 4).
pub(super) fn standard_row(tid: u8, row: u8, first: u8, colors: &[Rgb]) -> Request {
    debug_assert!((1..=MAX_ROW_LEDS).contains(&colors.len()));
    let last = first + (colors.len() as u8).saturating_sub(1);
    let args: Vec<u8> = [0xFF, row, first, last]
        .into_iter()
        .chain(rgb(colors))
        .collect();
    Request::new(tid, Cmd::STANDARD_ROW, args.len(), &args)
}

/// Show the frame, standard set: `03 0A`, size 02, `05 00` (G4).
pub(super) fn standard_show(tid: u8) -> Request {
    Request::new(tid, Cmd::STANDARD_SHOW, 0x02, &[0x05, 0x00])
}

/// The one-row frame (the Chroma Mug Holder's and a few old devices'): `03 0C`, size 32 whatever the LED
/// count, `ff ll` + RGB × n (razer-2.md 6.2, G12). At most [`ONE_ROW_MAX`] LEDs.
pub(super) fn one_row(tid: u8, first: u8, colors: &[Rgb]) -> Request {
    debug_assert!((1..=ONE_ROW_MAX).contains(&colors.len()));
    let last = first + (colors.len() as u8).saturating_sub(1);
    let args: Vec<u8> = [first, last].into_iter().chain(rgb(colors)).collect();
    Request::new(tid, Cmd::ONE_ROW, ONE_ROW_SIZE as usize, &args)
}

/// A laptop's backlight brightness: `0E 84`, size 02, `01` (razer-2.md G4).
pub(super) fn laptop_brightness(tid: u8) -> Request {
    Request::new(tid, Cmd::LAPTOP_BRIGHTNESS, 0x02, &[0x01])
}

/// The standard set's brightness read: `03 83`, size 03, `01 05` (razer-2.md 6.1,
/// 6.2).
pub(super) fn standard_brightness(tid: u8) -> Request {
    Request::new(tid, Cmd::STANDARD_BRIGHTNESS, 0x03, &[0x01, BACKLIGHT])
}

/// The standard set's brightness, not saved: `03 03`, size 03, `00 id bb`
/// (razer-2.md G3).
pub(super) fn set_standard_brightness(tid: u8, led: u8, value: u8) -> Request {
    Request::new(
        tid,
        Cmd::SET_STANDARD_BRIGHTNESS,
        0x03,
        &[NOT_SAVED, led, value],
    )
}

/// The static effect an LED takes its colour in (section 16.12).
pub(super) const LED_STATIC: u8 = 0x00;

/// One LED's effect, not saved: `03 02`, size 03, `00 id ee` (section 16.12).
pub(super) fn led_effect(tid: u8, led: u8, effect: u8) -> Request {
    Request::new(tid, Cmd::LED_EFFECT, 0x03, &[NOT_SAVED, led, effect])
}

/// One LED's colour, not saved: `03 01`, size 05, `00 id rr gg bb` (section 16.12).
pub(super) fn led_colour(tid: u8, led: u8, c: Rgb) -> Request {
    Request::new(tid, Cmd::LED_COLOUR, 0x05, &[NOT_SAVED, led, c.r, c.g, c.b])
}

/// Reads one LED's effect. The arguments aren't described (section 14): the write's
/// size, with the first argument of the described brightness read `03 83`.
pub(super) fn read_led_effect(tid: u8, led: u8) -> Request {
    Request::new(tid, Cmd::READ_LED_EFFECT, 0x03, &[0x01, led])
}

/// Reads one LED's colour, as [`read_led_effect`].
pub(super) fn read_led_colour(tid: u8, led: u8) -> Request {
    Request::new(tid, Cmd::READ_LED_COLOUR, 0x05, &[0x01, led])
}

pub(super) fn firmware(tid: u8) -> Request {
    Request::new(tid, Cmd::FIRMWARE, 0x02, &[])
}

pub(super) fn serial(tid: u8) -> Request {
    Request::new(tid, Cmd::SERIAL, 0x16, &[])
}

pub(super) fn layout(tid: u8) -> Request {
    Request::new(tid, Cmd::LAYOUT, 0x02, &[])
}

pub(super) fn mode(tid: u8) -> Request {
    Request::new(tid, Cmd::MODE, 0x02, &[])
}

/// `00 04 mm 00`: [`MODE_DRIVER`] at start, the mode read before at stop.
pub(super) fn set_mode(tid: u8, mode: u8) -> Request {
    Request::new(tid, Cmd::SET_MODE, 0x02, &[mode, 0x00])
}

pub(super) fn paired(tid: u8) -> Request {
    Request::new(tid, Cmd::PAIRED, 0x50, &[])
}

pub(super) fn regions(tid: u8) -> Request {
    Request::new(tid, Cmd::REGIONS, 0x50, &[])
}

pub(super) fn region_effects(tid: u8, led: u8) -> Request {
    Request::new(tid, Cmd::REGION_EFFECTS, 0x50, &[led])
}

/// Always with transaction id 0x1F (section 10).
pub(super) fn active_profile() -> Request {
    Request::new(TID_1F, Cmd::ACTIVE_PROFILE, 0x01, &[])
}

pub(super) fn saved_effect(tid: u8, profile: u8, led: u8) -> Request {
    Request::new(tid, Cmd::SAVED_EFFECT, 0x0C, &[profile, led])
}

pub(super) fn brightness(tid: u8, profile: u8, led: u8) -> Request {
    Request::new(tid, Cmd::BRIGHTNESS, 0x03, &[profile, led])
}

/// An effect put back, not saved: `0F 02`, size 6 + 3c, `00 id ee aa ss cc` + RGB × c.
pub(super) fn put_back(tid: u8, e: &Effect) -> Request {
    let args: Vec<u8> = [
        NOT_SAVED,
        e.led,
        e.effect,
        e.param,
        e.speed,
        e.colors.len() as u8,
    ]
    .into_iter()
    .chain(e.colors.iter().flatten().copied())
    .collect();
    Request::new(tid, Cmd::EFFECT, args.len(), &args)
}

/// A brightness, not saved: `0F 04`, size 03, `00 id bb`.
pub(super) fn set_brightness(tid: u8, led: u8, value: u8) -> Request {
    Request::new(tid, Cmd::SET_BRIGHTNESS, 0x03, &[NOT_SAVED, led, value])
}

pub(super) fn battery(tid: u8) -> Request {
    Request::new(tid, Cmd::BATTERY, 0x02, &[])
}

pub(super) fn charging(tid: u8) -> Request {
    Request::new(tid, Cmd::CHARGING, 0x02, &[])
}

/// The ARGB controller's channel sizes, with transaction id 0x1F (section 10).
pub(super) fn argb_sizes() -> Request {
    Request::new(TID_1F, Cmd::ARGB_SIZES, 0x0D, &[0x06])
}

/// The colours of ARGB channel `channel` (0 to 5): the 321-byte buffer for
/// interface 1 (section 4, G20). `colors` holds at most [`ARGB_MAX_LEDS`].
pub(super) fn argb_frame(channel: u8, colors: &[Rgb]) -> [u8; ARGB_REPORT_LEN] {
    debug_assert!((channel as usize) < ARGB_CHANNELS);
    debug_assert!((1..=ARGB_MAX_LEDS).contains(&colors.len()));
    let mut b = [0u8; ARGB_REPORT_LEN];
    b[1] = if channel as usize == ARGB_CHANNELS - 1 {
        ARGB_LAST_ROW
    } else {
        ARGB_ROW
    };
    b[2] = channel;
    b[3] = channel;
    b[5] = (colors.len() as u8).saturating_sub(1);
    for (slot, byte) in b[6..].iter_mut().zip(rgb(colors)) {
        *slot = byte;
    }
    b
}

/// What one device may be sent beyond the commands every device may get, by its
/// real USB id: a device rule that opens another product as one of these doesn't
/// bring the commands along.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Permits {
    /// The device-mode commands `00 84` and `00 04`.
    device_mode: bool,
    /// The device-mode read `00 84` alone: the Blade 14's keep-alive (razer-2.md
    /// 7.1).
    mode_read: bool,
    /// The one-row frame `03 0C` (the Chroma Mug Holder and a few old devices).
    one_row: bool,
    /// The laptops' brightness read `0E 84 01`.
    laptop: bool,
    /// The standard set's brightness read `03 83 01 05` and its unsaved form
    /// `03 03 00 id bb`, with this LED id (the laptops, the Core and the Mug
    /// Holder).
    standard_brightness: Option<u8>,
    /// The LED ids that take the per-LED colour and effect (section 16.12).
    leds: &'static [u8],
    /// Lighting frames and reads only, no other write: the Laptop Cooling Pad,
    /// which is also a fan controller (section 16.7).
    frames_only: bool,
    /// The report id in front of the message (razer-2.md section 3).
    report_id: u8,
}

impl Permits {
    /// The permits of the product with id `pid`: the device-mode commands for
    /// [`DEVICE_MODE_PIDS`] only, the device-mode read also for the laptops that
    /// need a keep-alive, the rest as the product's entry in section 2 of
    /// razer-2.md says.
    pub(super) fn for_pid(pid: u16) -> Self {
        let model = super::models::find(pid);
        let device_mode = DEVICE_MODE_PIDS.contains(&pid);
        Self {
            device_mode,
            mode_read: device_mode || model.is_some_and(|m| m.keep_awake),
            one_row: model.is_some_and(|m| m.set == super::models::Set::OneRow),
            laptop: model.is_some_and(|m| m.kind == super::models::Kind::Laptop),
            standard_brightness: model.and_then(|m| m.standard_brightness),
            leds: model.map_or(&[], |m| m.leds),
            frames_only: model.is_some_and(|m| m.frames_only),
            report_id: model.map_or(REPORT_ID, |m| m.report_id),
        }
    }

    /// The same, with the report id of the product the device is opened as.
    pub(super) fn with_report_id(self, report_id: u8) -> Self {
        Self { report_id, ..self }
    }

    pub(super) fn device_mode(self) -> bool {
        self.device_mode
    }

    pub(super) fn mode_read(self) -> bool {
        self.mode_read
    }

    pub(super) fn standard_brightness(self) -> Option<u8> {
        self.standard_brightness
    }

    pub(super) fn laptop(self) -> bool {
        self.laptop
    }

    pub(super) fn report_id(self) -> u8 {
        self.report_id
    }

    /// Every permit at once, for the tests that try every command.
    #[cfg(test)]
    pub(super) fn widest(standard_led: u8) -> Self {
        Self {
            device_mode: true,
            mode_read: true,
            one_row: true,
            laptop: true,
            standard_brightness: Some(standard_led),
            leds: &[0x05],
            frames_only: false,
            report_id: REPORT_ID,
        }
    }
}

/// The LEDs a frame row covers: last column − first column + 1.
fn span(first: u8, last: u8) -> Option<usize> {
    (last >= first).then(|| (last - first) as usize + 1)
}

/// Whether section 6 describes `report` (a 91-byte hidapi buffer), with storage
/// byte 00 wherever the command has one, so it may go to a device with `permits`.
/// The error says why not. Everything else, section 11 included, is refused: this
/// is the only gate to the device.
pub(super) fn allowed(report: &[u8], permits: Permits) -> Result<(), String> {
    if report.len() != REPORT_LEN {
        return Err(format!("{} bytes instead of {REPORT_LEN}", report.len()));
    }
    if report[0] != permits.report_id {
        return Err(format!("report id {:02X}", report[0]));
    }
    let header = [
        report[AT_STATUS],
        report[AT_PACKETS],
        report[AT_PACKETS + 1],
        report[AT_PROTOCOL],
        report[AT_RESERVED],
    ];
    if header != [0; 5] {
        return Err("status, packet count, protocol type or reserved byte not 00".into());
    }
    let size = report[AT_SIZE] as usize;
    if size > ARGS_LEN {
        return Err(format!("data size {size:#04X}"));
    }
    let args = &report[AT_ARGS..AT_ARGS + ARGS_LEN];
    if args[size..].iter().any(|&b| b != 0) {
        return Err("bytes past the data size".into());
    }
    if report[AT_CHECKSUM] != checksum(report) {
        return Err("wrong checksum".into());
    }
    let cmd = Cmd::new(report[AT_CLASS], report[AT_ID]);
    let a = &args[..size];
    let zero = |from: usize| {
        a.get(from..)
            .is_some_and(|rest| rest.iter().all(|&b| b == 0))
    };
    let read_of = |n: usize| size == n && zero(0);
    let profile = |b: u8| (FIRST_PROFILE..=LAST_PROFILE).contains(&b);
    let ok = match cmd {
        Cmd::FRAME_ROW => {
            size >= 8
                && a[0] == 0x00
                && a[1] == 0x00
                && span(a[3], a[4]).is_some_and(|n| n <= MAX_ROW_LEDS && size == 5 + 3 * n)
        }
        Cmd::EFFECT => {
            let show = size == 0x0C && a[..3] == [NOT_SAVED, 0x00, EFFECT_CUSTOM_FRAME] && zero(3);
            let put_back = size >= 6
                && a[0] == NOT_SAVED
                && a[2] <= EFFECT_LAST
                && size == 6 + 3 * a[5] as usize;
            show || put_back
        }
        Cmd::STANDARD_ROW => {
            size >= 7
                && a[0] == 0xFF
                && span(a[2], a[3]).is_some_and(|n| n <= MAX_ROW_LEDS && size == 4 + 3 * n)
        }
        Cmd::STANDARD_SHOW => a == [0x05, 0x00],
        Cmd::ONE_ROW => {
            permits.one_row
                && size == ONE_ROW_SIZE as usize
                && span(a[0], a[1]).is_some_and(|n| n <= ONE_ROW_MAX && zero(2 + 3 * n))
        }
        Cmd::SET_STANDARD_BRIGHTNESS => permits
            .standard_brightness
            .is_some_and(|led| size == 0x03 && a[0] == NOT_SAVED && a[1] == led),
        Cmd::STANDARD_BRIGHTNESS => {
            permits.standard_brightness.is_some() && size == 0x03 && a == [0x01, BACKLIGHT, 0x00]
        }
        Cmd::LED_COLOUR => size == 0x05 && a[0] == NOT_SAVED && permits.leds.contains(&a[1]),
        Cmd::LED_EFFECT => size == 0x03 && a[0] == NOT_SAVED && permits.leds.contains(&a[1]),
        Cmd::READ_LED_COLOUR => {
            size == 0x05 && a[0] == 0x01 && permits.leds.contains(&a[1]) && zero(2)
        }
        Cmd::READ_LED_EFFECT => {
            size == 0x03 && a[0] == 0x01 && permits.leds.contains(&a[1]) && zero(2)
        }
        Cmd::LAPTOP_BRIGHTNESS => permits.laptop && size == 0x02 && a == [0x01, 0x00],
        Cmd::FIRMWARE | Cmd::LAYOUT | Cmd::BATTERY | Cmd::CHARGING => read_of(0x02),
        Cmd::SERIAL => read_of(0x16),
        Cmd::PAIRED | Cmd::REGIONS => read_of(0x50),
        Cmd::REGION_EFFECTS => size == 0x50 && zero(1),
        Cmd::ACTIVE_PROFILE => read_of(0x01),
        Cmd::SAVED_EFFECT => size == 0x0C && profile(a[0]) && zero(2),
        Cmd::BRIGHTNESS => size == 0x03 && profile(a[0]) && a[2] == 0x00,
        Cmd::SET_BRIGHTNESS => size == 0x03 && a[0] == NOT_SAVED,
        Cmd::ARGB_SIZES => size == 0x0D && a[0] == 0x06 && zero(1),
        Cmd::MODE => (permits.device_mode || permits.mode_read) && read_of(0x02),
        Cmd::SET_MODE => {
            permits.device_mode
                && size == 0x02
                && matches!(a[0], MODE_NORMAL | MODE_DRIVER)
                && a[1] == 0x00
        }
        _ => false,
    };
    let frame = cmd == Cmd::FRAME_ROW
        || (cmd == Cmd::EFFECT && a.starts_with(&[NOT_SAVED, 0x00, EFFECT_CUSTOM_FRAME]));
    if ok && permits.frames_only && !cmd.is_read() && !frame {
        return Err(format!("{cmd}: this device gets lighting frames only"));
    }
    if ok {
        Ok(())
    } else if matches!(cmd, Cmd::MODE | Cmd::SET_MODE) && !permits.device_mode {
        Err(format!(
            "{cmd}: the device mode is only for the Mouse Dock Pro, the Charging Pad Chroma and the Chroma \
             Mug Holder"
        ))
    } else {
        Err(format!(
            "{cmd} with these arguments is not in the allow-list"
        ))
    }
}

/// Whether `report` is an ARGB colour report as section 4 lays it out: 321 bytes,
/// report id 0, `04` (`84` for channel 6), the channel twice, `00`, the last LED's
/// index (at most 79), then colours, unused bytes 00.
pub(super) fn allowed_argb(report: &[u8]) -> Result<(), String> {
    if report.len() != ARGB_REPORT_LEN {
        return Err(format!(
            "{} bytes instead of {ARGB_REPORT_LEN}",
            report.len()
        ));
    }
    let row = report[2];
    let first = if row as usize == ARGB_CHANNELS - 1 {
        ARGB_LAST_ROW
    } else {
        ARGB_ROW
    };
    let last = report[5] as usize;
    let ok = report[0] == 0x00
        && (row as usize) < ARGB_CHANNELS
        && report[1] == first
        && report[3] == row
        && report[4] == 0x00
        && last < ARGB_MAX_LEDS
        && report[6 + 3 * (last + 1)..].iter().all(|&b| b == 0);
    if ok {
        Ok(())
    } else {
        Err("not an ARGB colour report".into())
    }
}

/// A reply read back with a get-feature request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Reply {
    pub(super) status: u8,
    pub(super) tid: u8,
    pub(super) size: u8,
    pub(super) cmd: Cmd,
    pub(super) args: [u8; ARGS_LEN],
}

impl Reply {
    /// The reply in a hidapi buffer (report id first); `None` when it is too short
    /// or its data size is above 0x50, which means it is broken (section 5).
    pub(super) fn parse(buf: &[u8]) -> Option<Self> {
        if buf.len() < REPORT_LEN || buf[AT_SIZE] as usize > ARGS_LEN {
            return None;
        }
        let mut args = [0u8; ARGS_LEN];
        args.copy_from_slice(&buf[AT_ARGS..AT_ARGS + ARGS_LEN]);
        Some(Self {
            status: buf[AT_STATUS],
            tid: buf[AT_TID],
            size: buf[AT_SIZE],
            cmd: Cmd::new(buf[AT_CLASS], buf[AT_ID]),
            args,
        })
    }

    /// Whether it answers `req`: the same command class, id and transaction id
    /// (section 5). Anything else is stale.
    pub(super) fn answers(&self, req: &Request) -> bool {
        self.cmd == req.cmd && self.tid == req.tid
    }

    /// Whether the device is done with the command (status neither new nor busy).
    pub(super) fn is_final(&self) -> bool {
        !matches!(self.status, status::NEW | status::BUSY)
    }
}

/// The firmware version, `major.minor` (section 10).
pub(super) fn firmware_version(r: &Reply) -> String {
    format!("{}.{}", r.args[0], r.args[1])
}

/// The serial number: ASCII in args 0 to 21, padded with 00.
pub(super) fn serial_number(r: &Reply) -> Option<String> {
    let text: String = r.args[..22]
        .iter()
        .take_while(|&&b| b != 0)
        .filter(|b| b.is_ascii_graphic() || **b == b' ')
        .map(|&b| b as char)
        .collect();
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}

/// ANSI, ISO or not known, from the keyboard-layout reply's layout id (section 10).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum KeyStandard {
    Ansi,
    Iso,
    Japanese,
    /// Neither said: the three cells that differ are all lit.
    Unknown,
}

pub(super) fn key_standard(r: &Reply) -> KeyStandard {
    match r.args[0] {
        // US, US for Mac.
        0x01 | 0x81 => KeyStandard::Ansi,
        // Greek, German, French, UK, Nordic, Swiss, Spanish, Italian, Portuguese:
        // the European ones, ISO.
        0x02 | 0x03 | 0x04 | 0x06 | 0x07 | 0x0F | 0x10 | 0x11 | 0x12 => KeyStandard::Iso,
        0x0C => KeyStandard::Japanese,
        // The others' shape isn't given (section 14).
        _ => KeyStandard::Unknown,
    }
}

/// The device mode and its parameter.
pub(super) fn device_mode(r: &Reply) -> (u8, u8) {
    (r.args[0], r.args[1])
}

/// One slot of the paired-device list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Paired {
    pub(super) pid: u16,
    pub(super) connected: bool,
}

/// The paired devices (section 10): arg 0 the number of slots, then per slot a
/// connection flag and the product id, big-endian; 0xFFFF and 0x0000 are empty.
pub(super) fn paired_devices(r: &Reply) -> Vec<Paired> {
    let slots = r.args[0] as usize;
    r.args[1..]
        .chunks_exact(3)
        .take(slots)
        .filter_map(|s| {
            let pid = u16::from_be_bytes([s[1], s[2]]);
            (pid != 0xFFFF && pid != 0x0000).then_some(Paired {
                pid,
                connected: s[0] == 0x01,
            })
        })
        .collect()
}

/// The region list (section 10): 5-byte records from arg 0, each starting with an
/// LED id; a record starting with 00 ends the list.
pub(super) fn regions_of(r: &Reply) -> Vec<[u8; 5]> {
    r.args
        .chunks_exact(5)
        .map(|c| [c[0], c[1], c[2], c[3], c[4]])
        .take_while(|c| c[0] != 0x00)
        .collect()
}

/// The effect ids a region supports: args 1 up to the data size.
pub(super) fn region_effects_of(r: &Reply) -> Vec<u8> {
    let end = (r.size as usize).min(ARGS_LEN);
    r.args.get(1..end).map(<[u8]>::to_vec).unwrap_or_default()
}

/// The active profile's byte, when it is one of 01 to 05.
pub(super) fn active_profile_of(r: &Reply) -> Option<u8> {
    Some(r.args[0]).filter(|p| (FIRST_PROFILE..=LAST_PROFILE).contains(p))
}

/// An effect as `0F 02` takes it after the storage byte.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Effect {
    pub(super) led: u8,
    pub(super) effect: u8,
    /// Direction, or the kind of breathing.
    pub(super) param: u8,
    pub(super) speed: u8,
    pub(super) colors: Vec<[u8; 3]>,
}

/// The saved effect of `led` in profile `profile`. The reply's layout isn't
/// described (section 14, question 1); the guess of section 10 is that it mirrors
/// `0F 02`'s arguments: profile, LED id, effect, direction, speed, number of
/// colours, colours. It is only used when the profile and LED id echo the request,
/// the effect id is one section 4 names and the colours fit the reply's data size;
/// otherwise there is nothing to put back.
pub(super) fn saved_effect_of(r: &Reply, profile: u8, led: u8) -> Option<Effect> {
    let a = &r.args;
    let count = a[5] as usize;
    let size = r.size as usize;
    let fits = 6 + 3 * count <= size.min(ARGS_LEN);
    (a[0] == profile && a[1] == led && a[2] <= EFFECT_LAST && fits).then(|| Effect {
        led,
        effect: a[2],
        param: a[3],
        speed: a[4],
        colors: a[6..6 + 3 * count]
            .chunks_exact(3)
            .map(|c| [c[0], c[1], c[2]])
            .collect(),
    })
}

/// The brightness in a `0F 84` reply: arg 2.
pub(super) fn brightness_of(r: &Reply) -> u8 {
    r.args[2]
}

/// The brightness in a `0E 84` reply: arg 1 (razer-2.md 6.1, G4).
pub(super) fn laptop_brightness_of(r: &Reply) -> u8 {
    r.args[1]
}

/// The brightness in a `03 83` reply: arg 2 (razer-2.md 6.1, 6.2).
pub(super) fn standard_brightness_of(r: &Reply) -> u8 {
    r.args[2]
}

/// The effect of `led` in a `03 82` reply, which is taken to carry the write's
/// arguments (its layout isn't described, section 14): only when it echoes the
/// request, else there is nothing to put back.
pub(super) fn led_effect_of(r: &Reply, led: u8) -> Option<u8> {
    (r.args[..2] == [0x01, led]).then_some(r.args[2])
}

/// The colour in a `03 81` reply, as [`led_effect_of`].
pub(super) fn led_colour_of(r: &Reply, led: u8) -> Option<Rgb> {
    (r.args[..2] == [0x01, led]).then(|| Rgb::new(r.args[2], r.args[3], r.args[4]))
}

/// The battery level in percent: arg 1 × 100 / 255, rounded (section 10).
pub(super) fn battery_percent(r: &Reply) -> u8 {
    ((u32::from(r.args[1]) * 100 + 127) / 255) as u8
}

pub(super) fn charging_of(r: &Reply) -> bool {
    r.args[1] == 0x01
}

/// The ARGB controller's channel sizes: args 2, 4, …, 12 (section 10), at most
/// [`ARGB_MAX_LEDS`] each.
pub(super) fn argb_sizes_of(r: &Reply) -> [u8; ARGB_CHANNELS] {
    std::array::from_fn(|i| r.args[2 + 2 * i].min(ARGB_MAX_LEDS as u8))
}
