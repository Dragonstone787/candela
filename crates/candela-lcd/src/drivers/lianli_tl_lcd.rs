//! The screens of Lian Li's UNI FAN TL LCD fans (`04fc:7393`): a 400×400 screen per
//! fan, each fan a HID device of its own.
//!
//! **Experimental**, untested on real hardware. Ported from lian-li-linux
//! (<https://github.com/sgtaziz/lian-li-linux>, commit 09b7ffecc8; Copyright (c) 2026
//! sgtaziz, MIT licence, see the NOTICE file of this crate):
//! `crates/lianli-devices/src/tl_lcd.rs` (the reports, the start-up, the settings
//! command, live frames and the lock every fan shares), with the screen's size, JPEG
//! quality and size limit from `crates/lianli-shared/src/screen.rs`.
//!
//! Reports are HID output report 2, 512 bytes: `02 cmd size(4, BE) packet#(3, BE)
//! len(2, BE) payload(<=501)`; replies are 64-byte input reports with the same header.
//! - Start-up, as lian-li-linux's: the fan's id (62), the handshake (60) and the
//!   product information (61, two replies: version and date), each answered within
//!   3 s; then the settings (64, mode 5: brightness, 30, rotation), answered within
//!   200 ms. lian-li-linux writes the fan a new id when it reports none (63);
//!   Candela only reads it.
//! - Frames: a JPEG in packets of 501 bytes, command `46`, without replies. The
//!   screen goes back to its own picture when frames stop coming, so an unchanged
//!   frame is sent again every second (lian-li-linux's renderers do the same).
//! - Brightness goes out with the settings when the user changes it; rotation is
//!   done on the frames (the settings always say 0).
//!
//! The fans of one chain answer one at a time, so every exchange with any of them
//! holds one lock (lian-li-linux's `CHAIN_LOCK`). Nothing is sent when Candela stops,
//! as with lian-li-linux. Every report passes [`check`] right before the only write.

use super::SupportedLcd;
use crate::clock::{Clock, SystemClock};
use crate::device::{
    FrameFormat, LcdCapabilities, LcdDevice, LcdInfo, LcdMode, LcdShape, LiveCaps,
};
use crate::encode::{JpegEncoder, JpegSettings, Subsampling};
use crate::frame::{Fit, Frame};
use crate::transport::HidIo;
use crate::transport::hid::HidapiIo;
use candela_core::{DeviceError, DeviceOption, DeviceResult, OptionKind};
use hidapi::HidApi;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Driver name used in [`SupportedLcd::driver`].
pub const DRIVER: &str = "lianli_tl_lcd";

const HOLDERS: &str = "L-Connect 3 or lian-li-linux may hold the fan; quit it and retry";

/// The fans whose screens Candela drives.
pub const SUPPORTED: &[SupportedLcd] = &[SupportedLcd {
    driver: DRIVER,
    vendor: "Lian Li",
    name: "UNI FAN TL LCD",
    vid: 0x04FC,
    pid: 0x7393,
    hid_interface: None,
    usb_bulk: false,
    experimental: true,
}];

pub const SIZE: u32 = 400;
const MAX_FPS: f32 = 30.0;
const DEFAULT_FPS: f32 = 10.0;

const REPORT_ID: u8 = 0x02;
const REPORT_LEN: usize = 512;
const HEADER_LEN: usize = 11;
const MAX_CHUNK: usize = REPORT_LEN - HEADER_LEN;
const REPLY_LEN: usize = 64;

const CMD_HANDSHAKE: u8 = 60;
const CMD_PRODUCT_INFO: u8 = 61;
const CMD_READ_ID: u8 = 62;
const CMD_LCD_CONTROL: u8 = 64;
const CMD_SYNC_JPG: u8 = 0x46;

/// The settings mode of the LCD-control command, and its fixed fifth byte.
const MODE_SETTING: u8 = 5;
const SETTING_30: u8 = 30;
const CONTROL_LEN: usize = 11;

const REPLY_WAIT: Duration = Duration::from_millis(200);
const START_REPLY_WAIT: Duration = Duration::from_secs(3);
/// Stale replies are read off before the start-up, this long each.
const FLUSH_READ: Duration = Duration::from_millis(5);
/// An unchanged frame goes out again this often.
const FRAME_KEEPALIVE: Duration = Duration::from_secs(1);

/// lian-li-linux's settings for this screen: quality 90 within 65,535 bytes.
pub const JPEG: JpegSettings = JpegSettings {
    quality: 90,
    subsampling: Subsampling::S420,
    jfif_component_ids: true,
    max_bytes: Some(65_535),
};

/// Every exchange with any of the fans holds this.
static CHAIN: Mutex<()> = Mutex::new(());

fn chain() -> MutexGuard<'static, ()> {
    CHAIN.lock().unwrap_or_else(|e| e.into_inner())
}

/// One report: the header, then `payload` (at most [`MAX_CHUNK`] bytes of it).
fn report(cmd: u8, total: usize, packet: usize, payload: &[u8]) -> Vec<u8> {
    let len = payload.len().min(MAX_CHUNK);
    let mut r = vec![0u8; REPORT_LEN];
    r[0] = REPORT_ID;
    r[1] = cmd;
    r[2..6].copy_from_slice(&(total as u32).to_be_bytes());
    r[6..9].copy_from_slice(&(packet as u32).to_be_bytes()[1..]);
    r[9..11].copy_from_slice(&(len as u16).to_be_bytes());
    r[HEADER_LEN..HEADER_LEN + len].copy_from_slice(&payload[..len]);
    r
}

/// A command without a payload.
fn bare(cmd: u8) -> Vec<u8> {
    report(cmd, 0, 0, &[])
}

/// The settings: brightness and rotation (Candela always sends 0).
fn settings(brightness: u8) -> Vec<u8> {
    let mut p = [0u8; CONTROL_LEN];
    p[0] = MODE_SETTING;
    p[4] = brightness.min(100);
    p[5] = SETTING_30;
    report(CMD_LCD_CONTROL, CONTROL_LEN, 0, &p)
}

/// A JPEG as its reports.
fn frame_reports(jpeg: &[u8]) -> Vec<Vec<u8>> {
    jpeg.chunks(MAX_CHUNK)
        .enumerate()
        .map(|(i, chunk)| report(CMD_SYNC_JPG, jpeg.len(), i, chunk))
        .collect()
}

/// The allow-list: the reports above and nothing else. Never the fan's new id (63),
/// still pictures (`41`), videos (`45`) or start-up pictures (`47`, `48`).
pub fn check(r: &[u8]) -> Result<(), String> {
    if r.len() != REPORT_LEN || r[0] != REPORT_ID {
        return Err(format!("{} bytes aren't one of the fan's reports", r.len()));
    }
    let cmd = r[1];
    let total = u32::from_be_bytes([r[2], r[3], r[4], r[5]]) as usize;
    let packet = u32::from_be_bytes([0, r[6], r[7], r[8]]) as usize;
    let len = usize::from(u16::from_be_bytes([r[9], r[10]]));
    if len > MAX_CHUNK || r[HEADER_LEN + len..].iter().any(|&b| b != 0) {
        return Err(format!(
            "command {cmd}: payload length {len} doesn't match the report"
        ));
    }
    let payload = &r[HEADER_LEN..HEADER_LEN + len];
    let ok = match cmd {
        CMD_HANDSHAKE | CMD_PRODUCT_INFO | CMD_READ_ID => (total, packet, len) == (0, 0, 0),
        CMD_LCD_CONTROL => {
            (total, packet, len) == (CONTROL_LEN, 0, CONTROL_LEN)
                && payload[0] == MODE_SETTING
                && payload[1..4] == [0, 0, 0]
                && payload[4] <= 100
                && payload[5] == SETTING_30
                && payload[6..].iter().all(|&b| b == 0)
        }
        CMD_SYNC_JPG => {
            let offset = packet * MAX_CHUNK;
            total > 0
                && JPEG.max_bytes.is_some_and(|max| total <= max)
                && offset < total
                && len == MAX_CHUNK.min(total - offset)
                && (packet > 0 || payload.starts_with(&[0xFF, 0xD8]))
        }
        _ => false,
    };
    if ok {
        Ok(())
    } else {
        Err(format!(
            "command {cmd} with these parameters isn't on the allow-list"
        ))
    }
}

/// Sends one report if the allow-list lets it: the only write to the fan.
fn send(hid: &mut dyn HidIo, r: &[u8]) -> DeviceResult<()> {
    check(r).map_err(|why| DeviceError::Protocol(format!("not sent: {why}")))?;
    hid.write(r)
}

/// A reply's payload as text (zeros cut off).
fn reply_text(reply: &[u8]) -> Option<String> {
    let len = usize::from(u16::from_be_bytes([*reply.get(9)?, *reply.get(10)?]));
    let data = reply.get(HEADER_LEN..)?;
    let data = &data[..len.min(data.len())];
    let text = String::from_utf8_lossy(data)
        .trim_end_matches('\0')
        .trim()
        .to_string();
    (!text.is_empty()).then_some(text)
}

/// An open UNI FAN TL LCD screen.
pub struct LianLiTlLcd {
    info: LcdInfo,
    hid: Box<dyn HidIo>,
    clock: Arc<dyn Clock>,
    jpeg: JpegEncoder,
    brightness: u8,
    rotation: u16,
    started: bool,
    mode: Option<LcdMode>,
    /// The last frame and when it went out, for the keepalive.
    last: Option<(Vec<u8>, Instant)>,
}

impl LianLiTlLcd {
    pub fn new(info: LcdInfo, hid: Box<dyn HidIo>, clock: Arc<dyn Clock>) -> Self {
        Self {
            info,
            hid,
            clock,
            jpeg: JpegEncoder::new(JPEG),
            brightness: 50,
            rotation: 0,
            started: false,
            mode: None,
            last: None,
        }
    }

    fn flush(&mut self) {
        let mut buf = [0u8; REPLY_LEN];
        for _ in 0..16 {
            if self.hid.read(&mut buf, FLUSH_READ).is_err() {
                break;
            }
        }
    }

    /// One command and its reply (`None` when none came in time).
    fn ask(&mut self, r: &[u8], wait: Duration) -> DeviceResult<Option<Vec<u8>>> {
        send(self.hid.as_mut(), r)?;
        let mut buf = [0u8; REPLY_LEN];
        match self.hid.read(&mut buf, wait) {
            Ok(n) if n > 0 => Ok(Some(buf[..n].to_vec())),
            Ok(_) | Err(DeviceError::Timeout) => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn send_settings(&mut self) -> DeviceResult<()> {
        let _chain = chain();
        let r = settings(self.brightness);
        match self.ask(&r, REPLY_WAIT)? {
            Some(_) => Ok(()),
            None => Err(DeviceError::Timeout),
        }
    }

    fn send_jpeg(&mut self, jpeg: &[u8]) -> DeviceResult<()> {
        let _chain = chain();
        for r in frame_reports(jpeg) {
            send(self.hid.as_mut(), &r)?;
        }
        Ok(())
    }
}

impl LcdDevice for LianLiTlLcd {
    fn info(&self) -> &LcdInfo {
        &self.info
    }

    fn capabilities(&self) -> LcdCapabilities {
        LcdCapabilities {
            live: Some(LiveCaps {
                max_fps: MAX_FPS,
                default_fps: DEFAULT_FPS,
                format: FrameFormat::Jpeg,
            }),
            brightness: true,
            keepalive_ms: Some(1000),
            notes: vec![
                "Experimental: not yet tested on real hardware.".into(),
                "When Candela stops, nothing is sent: the fan keeps the last frame or goes \
                 back to its own picture. Don't run L-Connect 3 or lian-li-linux at the \
                 same time."
                    .into(),
                "The fans' lighting and speed are on their controller, which this screen \
                 driver leaves alone."
                    .into(),
            ],
            ..Default::default()
        }
    }

    fn start(&mut self) -> DeviceResult<()> {
        {
            let _chain = chain();
            self.flush();
            // Read-only: the fan's id and handshake, as lian-li-linux's start-up.
            for cmd in [CMD_READ_ID, CMD_HANDSHAKE] {
                if self.ask(&bare(cmd), START_REPLY_WAIT)?.is_none() {
                    tracing::warn!("{}: no answer to command {cmd}", self.info.name);
                }
            }
            // The version, then the date (read too, so it isn't taken for the next
            // reply).
            match self.ask(&bare(CMD_PRODUCT_INFO), START_REPLY_WAIT)? {
                Some(reply) => {
                    if self.info.firmware.is_none() {
                        self.info.firmware = reply_text(&reply);
                    }
                    let mut buf = [0u8; REPLY_LEN];
                    let _ = self.hid.read(&mut buf, START_REPLY_WAIT);
                }
                None => tracing::warn!("{}: no firmware version", self.info.name),
            }
        }
        self.send_settings()?;
        self.started = true;
        self.mode = Some(LcdMode::Live);
        self.last = None;
        Ok(())
    }

    fn show_frame(&mut self, frame: &Frame) -> DeviceResult<()> {
        if !self.started {
            return Err(DeviceError::Protocol("not started".into()));
        }
        let fitted;
        let mut f = frame;
        if f.width() != SIZE || f.height() != SIZE {
            fitted = f.resized(SIZE, SIZE, Fit::Cover);
            f = &fitted;
        }
        let rotated;
        if self.rotation != 0 {
            rotated = f.rotated(self.rotation);
            f = &rotated;
        }
        let jpeg = self.jpeg.encode(f)?;
        self.send_jpeg(&jpeg)?;
        self.last = Some((jpeg, self.clock.now()));
        Ok(())
    }

    fn set_brightness(&mut self, percent: u8) -> DeviceResult<()> {
        self.brightness = percent.min(100);
        if self.started {
            self.send_settings()?;
        }
        Ok(())
    }

    fn set_mode(&mut self, mode: &LcdMode) -> DeviceResult<()> {
        match mode {
            LcdMode::Live => {
                self.mode = Some(LcdMode::Live);
                Ok(())
            }
            other => Err(DeviceError::Unsupported(format!("mode {other:?}"))),
        }
    }

    fn mode(&self) -> Option<LcdMode> {
        self.mode.clone()
    }

    fn keepalive(&mut self) -> DeviceResult<()> {
        if !self.started {
            return Ok(());
        }
        let now = self.clock.now();
        let Some((jpeg, at)) = &self.last else {
            return Ok(());
        };
        if now.saturating_duration_since(*at) < FRAME_KEEPALIVE {
            return Ok(());
        }
        let jpeg = jpeg.clone();
        self.send_jpeg(&jpeg)?;
        self.last = Some((jpeg, now));
        Ok(())
    }

    fn options(&self) -> Vec<DeviceOption> {
        vec![DeviceOption {
            key: "rotation".into(),
            label: "Rotation".into(),
            help: "Rotates the picture (degrees clockwise).".into(),
            kind: OptionKind::Choice {
                options: ["0", "90", "180", "270"].map(String::from).to_vec(),
            },
            value: self.rotation.to_string().into(),
            default: "0".into(),
            group: None,
            on_device: false,
            for_now: false,
        }]
    }

    fn set_option(&mut self, key: &str, value: &serde_json::Value) -> DeviceResult<()> {
        let opt = self
            .options()
            .into_iter()
            .find(|o| o.key == key)
            .ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?;
        let v = opt.check(value)?;
        self.rotation = v.as_str().unwrap_or_default().parse().unwrap_or(0);
        Ok(())
    }

    fn stop(&mut self) -> DeviceResult<()> {
        // Nothing is sent, as with lian-li-linux.
        self.started = false;
        self.last = None;
        Ok(())
    }
}

/// Opens one matched fan. Fans of one chain may report the same serial number, so
/// the id follows the USB port (Linux) or the HID path (Windows).
pub fn open(
    api: &HidApi,
    info: &hidapi::DeviceInfo,
    entry: &'static SupportedLcd,
) -> DeviceResult<Box<dyn LcdDevice>> {
    let hid = HidapiIo::open(api, info, HOLDERS)?;
    let lcd_info = LcdInfo {
        id: candela_drivers::hid_util::port_id(DRIVER, info),
        name: entry.name.into(),
        vendor: entry.vendor.into(),
        driver: DRIVER.into(),
        location: info.path().to_string_lossy().into_owned(),
        serial: info.serial_number().map(str::to_string),
        firmware: None,
        width: SIZE,
        height: SIZE,
        shape: LcdShape::Rectangle,
    };
    Ok(Box::new(LianLiTlLcd::new(
        lcd_info,
        Box::new(hid),
        Arc::new(SystemClock),
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encode::jpeg_info;
    use crate::transport::mock::{Event, Fail, MockBus, Reply};

    fn info() -> LcdInfo {
        LcdInfo {
            id: "lianli_tl_lcd:04fc:7393:test".into(),
            name: "UNI FAN TL LCD".into(),
            vendor: "Lian Li".into(),
            driver: DRIVER.into(),
            location: "mock".into(),
            serial: None,
            firmware: None,
            width: SIZE,
            height: SIZE,
            shape: LcdShape::Rectangle,
        }
    }

    /// A fan that answers every command but frames; the product information twice.
    fn fan(bus: &MockBus) {
        bus.respond(|e| match e {
            Event::HidWrite(r) if r[1] != CMD_SYNC_JPG => {
                let mut reply = vec![0u8; REPLY_LEN];
                reply[0] = REPORT_ID;
                reply[1] = r[1];
                if r[1] == CMD_PRODUCT_INFO {
                    let mut date = reply.clone();
                    reply[9..11].copy_from_slice(&10u16.to_be_bytes());
                    reply[11..21].copy_from_slice(b"TL_LCDV0.1");
                    date[9..11].copy_from_slice(&10u16.to_be_bytes());
                    date[11..21].copy_from_slice(b"2024-01-01");
                    return vec![Reply::Hid(reply), Reply::Hid(date)];
                }
                vec![Reply::Hid(reply)]
            }
            _ => vec![],
        });
    }

    fn lcd(bus: &MockBus) -> LianLiTlLcd {
        LianLiTlLcd::new(info(), Box::new(bus.hid()), bus.clock())
    }

    fn commands(bus: &MockBus) -> Vec<u8> {
        bus.hid_writes().iter().map(|r| r[1]).collect()
    }

    #[test]
    fn reports_match_lian_li_linux() {
        // lian-li-linux's own example of the layout (a start-up picture's packet).
        let r = report(0x48, 0x10000, 0x0102, &[0xab; 501]);
        assert_eq!(&r[..11], &[2, 0x48, 0, 1, 0, 0, 0, 1, 2, 1, 245]);
        assert_eq!(&r[11..], &[0xab; 501]);
        // The settings, as its tests expect them (rotation 0).
        let s = settings(37);
        assert_eq!(&s[..HEADER_LEN], &[2, 64, 0, 0, 0, 11, 0, 0, 0, 0, 11]);
        assert_eq!(
            &s[HEADER_LEN..HEADER_LEN + 11],
            &[5, 0, 0, 0, 37, 30, 0, 0, 0, 0, 0]
        );
        assert_eq!(settings(255)[HEADER_LEN + 4], 100);
        // A frame of 1003 bytes: 501, 501, 1.
        let mut jpeg = vec![0xFF, 0xD8];
        jpeg.resize(1003, 7);
        let reports = frame_reports(&jpeg);
        assert_eq!(reports.len(), 3);
        for (i, r) in reports.iter().enumerate() {
            assert_eq!(&r[..9], &[2, 0x46, 0, 0, 0x03, 0xEB, 0, 0, i as u8]);
            check(r).unwrap();
        }
        assert_eq!(&reports[2][9..12], &[0, 1, 7]);
    }

    #[test]
    fn nothing_else_goes_out() {
        let jpeg = {
            let mut j = vec![0xFF, 0xD8];
            j.resize(600, 7);
            j
        };
        let first = frame_reports(&jpeg)[0].clone();
        let mut bad = vec![
            // The fan's new id, still pictures, videos, start-up pictures.
            report(63, 32, 0, &[b'x'; 32]),
            report(0x41, 600, 0, &jpeg),
            report(0x45, 600, 0, &jpeg),
            report(0x47, 600, 0, &jpeg),
            report(0x48, 600, 0, &jpeg),
            // The LCD control in any other mode (show a picture, a video, the app's,
            // the test screen), or with a rotation.
            report(CMD_LCD_CONTROL, 11, 0, &[1, 0, 0, 0, 50, 30, 0, 0, 0, 0, 0]),
            report(CMD_LCD_CONTROL, 11, 0, &[3, 0, 0, 0, 50, 30, 0, 0, 0, 0, 0]),
            report(CMD_LCD_CONTROL, 11, 0, &[4, 0, 0, 0, 50, 30, 0, 0, 0, 0, 0]),
            report(CMD_LCD_CONTROL, 11, 0, &[6, 0, 0, 0, 50, 30, 0, 0, 0, 0, 0]),
            report(CMD_LCD_CONTROL, 11, 0, &[5, 0, 0, 0, 50, 30, 1, 0, 0, 0, 0]),
            report(
                CMD_LCD_CONTROL,
                11,
                0,
                &[5, 0, 0, 0, 101, 30, 0, 0, 0, 0, 0],
            ),
            report(CMD_LCD_CONTROL, 11, 0, &[5, 0, 0, 0, 50, 31, 0, 0, 0, 0, 0]),
            // Queries with a payload.
            report(CMD_HANDSHAKE, 1, 0, &[1]),
            report(CMD_READ_ID, 0, 1, &[]),
            // Frames: not a JPEG, too large, a packet past the end, a wrong length.
            report(CMD_SYNC_JPG, 600, 0, &[7; 501]),
            report(CMD_SYNC_JPG, 65_536, 0, &jpeg[..501]),
            report(CMD_SYNC_JPG, 600, 2, &[7; 1]),
            report(CMD_SYNC_JPG, 600, 1, &[7; 98]),
            report(CMD_SYNC_JPG, 0, 0, &[]),
            // Not one of the fan's reports.
            first[..511].to_vec(),
            [&first[..], &[0]].concat(),
            Vec::new(),
        ];
        let mut other_id = first.clone();
        other_id[0] = 1;
        bad.push(other_id);
        let mut trailing = frame_reports(&jpeg)[1].clone();
        trailing[HEADER_LEN + 99] = 1;
        bad.push(trailing);
        let bus = MockBus::new();
        let mut hid = bus.hid();
        for r in &bad {
            assert!(check(r).is_err(), "{:02x?}", &r[..r.len().min(12)]);
            assert!(matches!(send(&mut hid, r), Err(DeviceError::Protocol(_))));
        }
        assert!(bus.events().is_empty(), "nothing reached the fan");
        for r in frame_reports(&jpeg) {
            check(&r).unwrap();
        }
    }

    #[test]
    fn start_reads_and_sets_like_lian_li_linux() {
        let bus = MockBus::new();
        fan(&bus);
        let mut d = lcd(&bus);
        d.start().unwrap();
        assert_eq!(
            commands(&bus),
            vec![
                CMD_READ_ID,
                CMD_HANDSHAKE,
                CMD_PRODUCT_INFO,
                CMD_LCD_CONTROL
            ]
        );
        assert_eq!(d.info().firmware.as_deref(), Some("TL_LCDV0.1"));
        assert_eq!(bus.hid_writes()[3], settings(50));
        // Start-up replies are awaited 3 s, the settings' 200 ms; both product
        // replies are read.
        let reads: Vec<(Duration, bool)> = bus
            .events()
            .iter()
            .filter_map(|e| match e {
                Event::HidRead { timeout, data } if *timeout != FLUSH_READ => {
                    Some((*timeout, data.is_some()))
                }
                _ => None,
            })
            .collect();
        let s3 = START_REPLY_WAIT;
        assert_eq!(
            reads,
            vec![
                (s3, true),
                (s3, true),
                (s3, true),
                (s3, true),
                (REPLY_WAIT, true)
            ]
        );
        assert_eq!(d.mode(), Some(LcdMode::Live));
    }

    #[test]
    fn a_fan_that_doesnt_answer_the_settings_fails_to_start() {
        let bus = MockBus::new();
        let mut d = lcd(&bus);
        assert!(d.start().is_err());
        assert!(d.show_frame(&Frame::solid(SIZE, SIZE, [1, 2, 3])).is_err());
    }

    #[test]
    fn frames_are_chunked_jpegs_resent_while_unchanged() {
        let bus = MockBus::new();
        fan(&bus);
        let mut d = lcd(&bus);
        d.start().unwrap();
        bus.clear_events();
        d.show_frame(&Frame::solid(200, 100, [200, 10, 10]))
            .unwrap();
        let writes = bus.hid_writes();
        assert!(
            writes
                .iter()
                .all(|r| r[1] == CMD_SYNC_JPG && r.len() == REPORT_LEN)
        );
        let total =
            u32::from_be_bytes([writes[0][2], writes[0][3], writes[0][4], writes[0][5]]) as usize;
        let jpeg: Vec<u8> = writes
            .iter()
            .flat_map(|r| {
                let len = usize::from(u16::from_be_bytes([r[9], r[10]]));
                r[HEADER_LEN..HEADER_LEN + len].to_vec()
            })
            .collect();
        assert_eq!(jpeg.len(), total);
        let i = jpeg_info(&jpeg).unwrap();
        assert_eq!(
            (u32::from(i.width), u32::from(i.height)),
            (SIZE, SIZE),
            "fitted to the screen"
        );
        assert!(
            !bus.events()
                .iter()
                .any(|e| matches!(e, Event::HidRead { .. })),
            "frames get no replies"
        );
        // Unchanged: again after a second, not before.
        bus.clear_events();
        bus.clock().sleep(Duration::from_millis(500));
        d.keepalive().unwrap();
        assert!(bus.hid_writes().is_empty());
        bus.clock().sleep(Duration::from_millis(500));
        d.keepalive().unwrap();
        assert_eq!(bus.hid_writes(), writes);
        // Stopped: nothing is sent, now or later.
        bus.clear_events();
        d.stop().unwrap();
        bus.clock().sleep(FRAME_KEEPALIVE);
        d.keepalive().unwrap();
        assert!(bus.hid_writes().is_empty());
    }

    #[test]
    fn brightness_and_rotation() {
        let bus = MockBus::new();
        fan(&bus);
        let mut d = lcd(&bus);
        d.set_brightness(80).unwrap();
        assert!(bus.events().is_empty(), "kept until the start");
        d.start().unwrap();
        assert_eq!(bus.hid_writes().last(), Some(&settings(80)));
        bus.clear_events();
        d.set_brightness(255).unwrap();
        assert_eq!(bus.hid_writes(), vec![settings(100)]);
        // Rotation turns the frames; the fan's own setting stays 0.
        let rgba: Vec<u8> = (0..SIZE * SIZE)
            .flat_map(|i| {
                if i % SIZE < SIZE / 2 {
                    [255; 4]
                } else {
                    [0, 0, 0, 255]
                }
            })
            .collect();
        let frame = Frame::from_rgba(SIZE, SIZE, rgba).unwrap();
        bus.clear_events();
        d.show_frame(&frame).unwrap();
        let straight = bus.hid_writes();
        d.set_option("rotation", &serde_json::json!("90")).unwrap();
        bus.clear_events();
        d.show_frame(&frame).unwrap();
        let turned = bus.hid_writes();
        assert!(
            turned.iter().all(|r| r[1] == CMD_SYNC_JPG),
            "no setting for it"
        );
        assert_ne!(turned, straight);
        assert!(d.set_option("rotation", &serde_json::json!("45")).is_err());
        assert!(d.set_mode(&LcdMode::Off).is_err());
    }

    #[test]
    fn write_failures_are_reported() {
        let bus = MockBus::new();
        fan(&bus);
        let mut d = lcd(&bus);
        d.start().unwrap();
        bus.fail_hid_writes(1, Fail::Disconnected);
        let r = d.show_frame(&Frame::solid(SIZE, SIZE, [9, 9, 9]));
        assert!(matches!(r, Err(DeviceError::Disconnected)), "{r:?}");
    }
}
