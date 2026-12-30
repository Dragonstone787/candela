//! Thermalright's cooler screens that are a USB disk to the system, `0402:3922`:
//! 240×240, 320×240 or 320×320 pixels, among them the Frozen Warframe 420 Black ARGB's
//! and the Elite Vision 360's.
//! Live pictures only; the commands that store one in the screen are never sent. That
//! the live ones only pass through its working memory is likely, not proven (section 14,
//! question 15).
//!
//! **Experimental**, untested on real hardware. Written from
//! `docs/protocols/thermalright.md` (sections 2.5, 3, 4 F, 6 F and 7); turning and
//! pixels are shared with the other screens in [`super::thermalright_screens`].
//!
//! The pictures travel as SCSI commands of the maker's own, so a mistake here could
//! reach a real disk. What rules that out:
//! - The disk is the one behind the USB device with exactly this id ([`system::open`]).
//!   Drive letters, names and numbers are never looked at. Once a disk is open, the
//!   screen's is looked up again, and it must be this one.
//! - Nothing is written before every check of section 3 has passed: one USB storage
//!   interface, the inquiry, and the maker's poll, which names the screen
//!   ([`Screen::open`]). All of them only read.
//! - Only the four commands of [`gate`] can go out at all.
//! - After an error, a stop or sleep the disk is closed, and the next start begins with
//!   the first check.
//!
//! Protocol: the inquiry and the poll, the poll again every 3 s while the screen is
//! starting; 1 s later the begin, with zeros; 100 ms later pictures, each as two to four
//! pieces of raw pixels, a still one again every second. At the end nothing is sent.
//!
//! On real screens the poll ends with an error although its answer came ([`gate::RESET`]):
//! the system then resets the USB link, and a begin that runs into that is lost, which
//! leaves the screen black. Hence the second before the begin.
//!
//! What the screen shows after the last picture is known of one model only (section 14,
//! question 16), so it can't be handed back: it isn't even opened until the user gives it
//! a dashboard.

// Elsewhere there is no way to the disk.
#![cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code))]

mod gate;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(test)]
mod tests;
#[cfg(any(windows, test))]
mod windows;

#[cfg(target_os = "linux")]
use self::linux as system;
#[cfg(windows)]
use self::windows as system;

use self::gate::{BEGIN_LEN, Block, Command, Disk, INQUIRY_LEN, POLL_LEN, Picture};
use super::thermalright_screens::{Painter, Panel, Pixels};
use super::{DetectOptions, DetectedLcd, SupportedLcd, allowed};
use crate::clock::{Clock, SystemClock};
use crate::device::{
    FrameFormat, LcdCapabilities, LcdDevice, LcdInfo, LcdMode, LcdShape, LiveCaps,
};
use crate::frame::Frame;
use crate::transport::{stable_tail, usb};
use candela_core::{DeviceError, DeviceOption, DeviceResult};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Driver name used in [`SupportedLcd::driver`].
pub const DRIVER: &str = "thermalright_disk_lcd";

const VID: u16 = 0x0402;
const PID: u16 = 0x3922;

/// Devices handled by this driver.
pub const SUPPORTED: &[SupportedLcd] = &[SupportedLcd {
    driver: DRIVER,
    vendor: "Thermalright",
    name: "Cooler screen (USB disk)",
    vid: VID,
    pid: PID,
    hid_interface: None,
    usb_bulk: false,
    experimental: true,
}];

const MAX_FPS: f32 = 30.0;
const DEFAULT_FPS: f32 = 10.0;
const STILL_FRAME: Duration = Duration::from_secs(1);
/// For every command.
const TIMEOUT: Duration = Duration::from_secs(10);
/// While the screen says that it is starting, for about a minute. How long that may last
/// isn't known, and the maker's program has no limit (section 14, question 19).
const POLL_PAUSE: Duration = Duration::from_secs(3);
const MAX_POLLS: u32 = 20;
/// Before and after the begin.
const BEGIN_PAUSES: [Duration; 2] = [Duration::from_secs(1), Duration::from_millis(100)];
/// The system needs a moment to put a disk behind a device just plugged in.
const DISK_PAUSE: Duration = Duration::from_secs(1);
const MAX_LOOKS: u32 = 5;

/// USB storage, SCSI commands, bulk-only transport.
const INTERFACE: (u8, u8, u8) = (0x08, 0x06, 0x50);
/// Bytes 4 to 7 of the poll's answer while the screen is starting.
const STARTING: [u8; 4] = [0xA1, 0xA2, 0xA3, 0xA4];

const NO_DISK: &str = "the system has no disk for it (on Linux: is the sg module loaded?)";
/// A screen has one, as far as is known (section 14, question 20).
const NOT_ONE_DISK: &str = "it isn't one single disk, as this screen is";

/// Finds a screen's disk and opens it; `None` while the system has none for it.
type OpenDisk = Box<dyn FnMut() -> DeviceResult<Option<Box<dyn Disk>>> + Send>;

#[cfg(not(any(target_os = "linux", windows)))]
mod system {
    use super::{DeviceError, DeviceResult, Disk};

    pub fn open(_: &nusb::DeviceInfo) -> DeviceResult<Option<Box<dyn Disk>>> {
        let why = "Candela reaches this screen on Linux and Windows only";
        Err(DeviceError::Unsupported(why.into()))
    }
}

/// Whether a USB device with these interfaces (class, subclass, protocol) can be the
/// screen.
fn check_interfaces(interfaces: &[(u8, u8, u8)]) -> DeviceResult<()> {
    if interfaces == [INTERFACE] {
        return Ok(());
    }
    Err(DeviceError::Unsupported(format!(
        "not the USB interface of this screen: {interfaces:02x?}"
    )))
}

/// Refuses a disk whose answer to the inquiry isn't the screen's. Only byte 3 tells:
/// screens that work call themselves "USBLCD" or "Xsail" and "USB PRC System", which is
/// also what the chip's flash programmer says; that one has another USB id.
fn check_inquiry(answer: &[u8; INQUIRY_LEN]) -> DeviceResult<()> {
    if answer[3] != 1 {
        return Err(DeviceError::Unsupported(
            "it doesn't answer like this screen".into(),
        ));
    }
    Ok(())
}

/// The screen by byte 0 of its answer to the poll (hex, as in the description).
fn screen_of(code: u8) -> Option<(Picture, Panel)> {
    let wide = |pixels| {
        let panel = Panel::new("320×240 cooler screen", (320, 240), pixels, 90);
        (Picture::P320x240, panel)
    };
    match code {
        0x24 => {
            let panel = Panel::new("240×240 cooler screen", (240, 240), Pixels::Rgb565Le, 0);
            Some((Picture::P240x240, panel))
        }
        0x32 => Some(wide(Pixels::Rgb565Le)),
        0x33 => Some(wide(Pixels::Rgb565Be)),
        0x64 | 0x65 => {
            let panel = Panel::new("320×320 cooler screen", (320, 320), Pixels::Rgb565Be, 0);
            Some((Picture::P320x320, panel))
        }
        _ => None,
    }
}

/// A disk that proved to be a screen and was told that pictures come. There is no other
/// way to one than [`Screen::open`], so nothing is written to any other disk.
struct Screen {
    disk: Box<dyn Disk>,
    picture: Picture,
    panel: Panel,
}

impl Screen {
    /// Asks a disk just opened what it is, and gives up at the first answer that isn't
    /// the screen's; only then sends the one begin.
    fn open(mut disk: Box<dyn Disk>, clock: &dyn Clock) -> DeviceResult<Self> {
        let mut answer = [0; INQUIRY_LEN];
        disk.run(Block::new(Command::Inquiry, &mut answer)?)?;
        // All of it: only two screens' answers are known (section 14, questions 17, 21).
        tracing::info!(
            "Thermalright {VID:04x}:{PID:04x}: inquiry {answer:02x?}, {:?}",
            String::from_utf8_lossy(&answer[8..])
        );
        check_inquiry(&answer)?;

        let mut answer = vec![0; POLL_LEN];
        for polls in 1.. {
            // The system may call it well or not, whatever came: the answer decides, so
            // none from before may be in its place.
            answer.fill(0);
            disk.run(Block::new(Command::Poll, &mut answer)?)?;
            if answer[4..8] != STARTING {
                break;
            }
            if polls == MAX_POLLS {
                return Err(DeviceError::Io("the screen is still starting".into()));
            }
            clock.sleep(POLL_PAUSE);
        }
        let (picture, panel) = screen_of(answer[0]).ok_or_else(|| {
            DeviceError::Unsupported(format!(
                "screen type {:02x}, which Candela doesn't know yet; please report it",
                answer[0]
            ))
        })?;

        clock.sleep(BEGIN_PAUSES[0]);
        disk.run(Block::new(Command::Begin, &mut vec![0; BEGIN_LEN])?)?;
        clock.sleep(BEGIN_PAUSES[1]);
        Ok(Self {
            disk,
            picture,
            panel,
        })
    }

    /// Sends one picture: its pieces in order, nothing in between.
    fn show(&mut self, payload: &mut [u8]) -> DeviceResult<()> {
        self.panel
            .check_payload(payload)
            .map_err(DeviceError::Protocol)?;
        let mut rest = payload;
        for (index, &len) in (0..).zip(self.picture.pieces()) {
            let (piece, after) = rest.split_at_mut(len);
            let of = self.picture;
            self.disk
                .run(Block::new(Command::Piece { of, index }, piece)?)?;
            rest = after;
        }
        Ok(())
    }
}

/// A Thermalright screen that is a USB disk to the system.
pub struct ThermalrightDiskLcd {
    info: LcdInfo,
    open: OpenDisk,
    clock: Arc<dyn Clock>,
    painter: Painter,
    /// From a start until an error or a stop.
    screen: Option<Screen>,
    mode: Option<LcdMode>,
    /// The last frame shown, not yet turned, and the pixels it became.
    last: Option<(Frame, Vec<u8>)>,
    sent_at: Option<Instant>,
}

impl ThermalrightDiskLcd {
    /// `open` is asked for the disk at every start. Which size the screen has is known
    /// only then; until it has started once, it counts as the one product known.
    fn new(info: LcdInfo, open: OpenDisk, clock: Arc<dyn Clock>) -> Self {
        let (_, panel) = screen_of(0x33).expect("in the table");
        let mut s = Self {
            info,
            open,
            clock,
            painter: Painter::new(panel),
            screen: None,
            mode: None,
            last: None,
            sent_at: None,
        };
        s.take_size();
        s
    }

    fn take_size(&mut self) {
        (self.info.width, self.info.height) = self.painter.size();
    }

    /// Closes the disk. What was known about it is void: only a start opens it again.
    fn close(&mut self) {
        self.screen = None;
        self.last = None;
    }

    /// The only way a picture reaches the screen: at most 30 a second. After an error the
    /// service starts the screen afresh, from the first check on.
    fn send(&mut self, payload: &mut [u8]) -> DeviceResult<()> {
        let Some(screen) = &mut self.screen else {
            return Err(DeviceError::Protocol("not started".into()));
        };
        if let Some(t) = self.sent_at {
            let gap = Duration::from_secs_f32(1.0 / MAX_FPS);
            let wait = gap.saturating_sub(self.clock.now().saturating_duration_since(t));
            if !wait.is_zero() {
                self.clock.sleep(wait);
            }
        }
        if let Err(e) = screen.show(payload) {
            tracing::warn!("{}: a picture failed ({e})", self.info.name);
            self.close();
            return Err(DeviceError::Disconnected);
        }
        self.sent_at = Some(self.clock.now());
        Ok(())
    }
}

impl LcdDevice for ThermalrightDiskLcd {
    fn info(&self) -> &LcdInfo {
        &self.info
    }

    fn capabilities(&self) -> LcdCapabilities {
        LcdCapabilities {
            live: Some(LiveCaps {
                max_fps: MAX_FPS,
                default_fps: DEFAULT_FPS,
                format: FrameFormat::Raw,
            }),
            keepalive_ms: Some(1000),
            notes: vec![
                "Experimental: not yet tested on real hardware.".into(),
                "When Candela stops, the screen gets no more pictures.".into(),
                "On Windows it needs administrator rights, and TRCC closed.".into(),
            ],
            ..Default::default()
        }
    }

    fn start(&mut self) -> DeviceResult<()> {
        // It may have been started before, such as before the PC slept.
        self.close();
        for looks in 1.. {
            if let Some(disk) = (self.open)()? {
                let screen = Screen::open(disk, self.clock.as_ref())?;
                self.painter.panel = screen.panel;
                self.screen = Some(screen);
                self.take_size();
                break;
            }
            if looks == MAX_LOOKS {
                return Err(DeviceError::Io(NO_DISK.into()));
            }
            self.clock.sleep(DISK_PAUSE);
        }
        Ok(())
    }

    fn show_frame(&mut self, frame: &Frame) -> DeviceResult<()> {
        let mut payload = self.painter.payload(frame)?;
        self.send(&mut payload)?;
        self.last = Some((frame.clone(), payload));
        self.mode = Some(LcdMode::Live);
        Ok(())
    }

    fn set_mode(&mut self, mode: &LcdMode) -> DeviceResult<()> {
        if *mode != LcdMode::Live {
            return Err(DeviceError::Unsupported(format!("mode {mode:?}")));
        }
        self.mode = Some(LcdMode::Live);
        Ok(())
    }

    fn mode(&self) -> Option<LcdMode> {
        self.mode.clone()
    }

    fn keepalive(&mut self) -> DeviceResult<()> {
        let now = self.clock.now();
        let fresh = |t: Instant| now.saturating_duration_since(t) < STILL_FRAME;
        if self.sent_at.is_some_and(fresh) {
            return Ok(());
        }
        let Some((frame, mut payload)) = self.last.take() else {
            return Ok(());
        };
        self.send(&mut payload)?;
        self.last = Some((frame, payload));
        Ok(())
    }

    fn options(&self) -> Vec<DeviceOption> {
        self.painter.options()
    }

    fn set_option(&mut self, key: &str, value: &serde_json::Value) -> DeviceResult<()> {
        if !self.painter.set_option(key, value)? {
            return Ok(());
        }
        let before = (self.info.width, self.info.height);
        self.take_size();
        // On its side now: the next frame comes in the new size.
        let same = before == (self.info.width, self.info.height);
        match self.last.take() {
            Some((frame, _)) if same => self.show_frame(&frame),
            _ => Ok(()),
        }
    }

    fn stop(&mut self) -> DeviceResult<()> {
        // The screen simply gets no more pictures.
        self.close();
        Ok(())
    }
}

/// The disk of the screen plugged in at `place` (a [`usb::location`]), opened.
fn open_disk(place: &str) -> DeviceResult<Option<Box<dyn Disk>>> {
    let dev = usb::find_at(VID, PID, place)?;
    let kinds = |i: &nusb::InterfaceInfo| (i.class(), i.subclass(), i.protocol());
    check_interfaces(&dev.interfaces().map(kinds).collect::<Vec<_>>())?;
    system::open(&dev)
}

/// Finds the screens, by their exact USB id, but for those at `opts.skip_locations`. No
/// disk is opened here: a screen proves what it is each time it starts.
pub fn detect(opts: &DetectOptions) -> Vec<DetectedLcd> {
    let devices = usb::list(&[(VID, PID)]).unwrap_or_else(|e| {
        tracing::warn!("cannot list USB devices for LCD detection: {e}");
        Vec::new()
    });
    let entry = &SUPPORTED[0];
    let mut out = Vec::new();
    for dev in devices {
        let location = usb::location(&dev);
        if opts.skip_locations.contains(&location) || !allowed(entry, opts) {
            continue;
        }
        let serial = dev.serial_number().map(str::to_string);
        let release = dev.device_version();
        let info = LcdInfo {
            id: format!(
                "{DRIVER}:{VID:04x}:{PID:04x}:{}",
                stable_tail(serial.as_deref(), &location)
            ),
            name: entry.name.into(),
            vendor: entry.vendor.into(),
            driver: DRIVER.into(),
            location: location.clone(),
            serial,
            firmware: (release != 0).then(|| format!("{release:04x}")),
            width: 0,
            height: 0,
            shape: LcdShape::Rectangle,
        };
        // "USBLCD" or "Xsail" on the screens known.
        tracing::info!(
            "{} {} at {location}: {:?}",
            entry.vendor,
            entry.name,
            dev.product_string()
        );
        let place = location.clone();
        let open = Box::new(move || open_disk(&place));
        out.push(DetectedLcd {
            supported: entry,
            location,
            result: Ok(Box::new(ThermalrightDiskLcd::new(
                info,
                open,
                Arc::new(SystemClock),
            ))),
        });
    }
    out
}
