//! The OLED screens in the base stations of SteelSeries' Arctis Nova Pro headsets:
//! the Nova Pro Wireless base (`1038:12e0`, `12e5`, `225d`; 128 × 64) and the wired
//! Nova Pro's GameDAC (`12cb`, `12fa`, `12cd`; 128 × 52 below its status line).
//!
//! **Experimental**, untested on real hardware. Written from the protocol
//! description `docs/protocols/steelseries-base-screen.md` (its variants B1 and B2;
//! the sections named here are its sections) and Candela's own code only, without
//! reading another program's code.
//!
//! - **Pictures** are live only; none is ever stored on a base. The panel has no
//!   greys and no colour: every pixel is lit or dark ([`reports::Bits`]). A picture
//!   is two feature reports, one per half (section 4.1), as long as the report
//!   descriptor says (section 3). The last one goes out again every second
//!   (section 7).
//! - **The base's own screen** (the device mode, and every stop) is the hand-back
//!   `06 95`. Without it the base keeps the last picture for good, so it also goes
//!   out when Candela starts in the device mode and when the PC goes to sleep
//!   ([`suspending`]; Windows only, as nothing reports it elsewhere).
//! - **Off** is a black picture.
//! - **Burn-in** (section 9.3): the "Burn-in protection" option, on by default,
//!   moves the picture by a pixel every minute, and darkens the panel while the PC is
//!   locked or its screen is off ([`set_away`]; Windows only) and after half an
//!   hour with the same picture.
//! - **The headset's driver** (`candela_drivers::steelseries`) has the same
//!   interface open for the audio settings and the battery. Each handle gets every
//!   input report in a queue of its own; this driver never reads and sends nothing
//!   the base answers, so neither can take the other's replies, and the two take
//!   turns so that one message is in flight at a time
//!   ([`candela_drivers::steelseries::Turns`]).
//! - **Failures** (section 5): a failed message goes out up to three times more,
//!   and the other half goes out all the same. After three failed pictures in a row
//!   the driver leaves the live mode, and the service says so and tries again after
//!   a pause.
//! - **The allow-list** ([`port::allowed`]) passes this panel's two draws and the
//!   hand-back and nothing else, right before the driver's only write.
//!
//! Left out: the **brightness** (`06 85`): nobody knows whether a base keeps it by
//! itself (open question 1), and Candela writes nothing to a device's memory. The
//! base's screen settings are neither read nor written. Never opened: the
//! bootloaders, the Arena 9 (`1a05`) and the Nova Elite and Omni GameHubs (`2244`,
//! `2270`, `2272`, `2290`), whose screen messages reset ChatMix (sections 2 and 11),
//! and the older bases (`1290`, `1280`), whose messages differ.

pub mod port;
pub mod reports;

#[cfg(test)]
mod tests;

use self::port::Port;
use self::reports::{Bits, Panel, WIRED, WIRELESS};
use super::SupportedLcd;
use crate::clock::{Clock, SystemClock};
use crate::device::{
    FrameFormat, LcdCapabilities, LcdDevice, LcdInfo, LcdMode, LcdShape, LiveCaps,
};
use crate::frame::{Fit, Frame};
use crate::transport::hid::{open_error, physical_key, stable_id};
use candela_core::{DeviceError, DeviceOption, DeviceResult, OptionKind};
use candela_drivers::hid_util;
use candela_drivers::steelseries::base_turns;
use hidapi::HidApi;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

/// Driver name used in [`SupportedLcd::driver`].
pub const DRIVER: &str = "steelseries_base_screen";

const VENDOR: &str = "SteelSeries";
const VID: u16 = 0x1038;
const INTERFACE: i32 = 4;
/// The collection that takes the screen messages (section 2); the interface's
/// other one, FF00:0001, only sends.
const USAGE: (u16, u16) = (0xFFC0, 0x0001);

const HOLDERS: &str = "SteelSeries GG may hold the base station; quit it and retry";

/// Pictures a second at most, and for dashboards (section 6).
const MAX_FPS: f32 = 10.0;
const DASHBOARD_FPS: f32 = 2.0;
/// The service calls [`LcdDevice::keepalive`] every half of this.
const KEEPALIVE_MS: u32 = 1000;
/// The last picture goes out again when it is this old: every second (section 7)
/// at the keepalive's pace.
const RESEND_AFTER: Duration = Duration::from_millis(900);
/// Before the first message to a base that just appeared (section 7).
const APPEAR_WAIT: Duration = Duration::from_secs(5);
/// Failed pictures in a row before the driver leaves the live mode (section 5).
const MAX_FAILURES: u32 = 3;
/// The picture moves on by a pixel this often (section 9.3).
const SHIFT_EVERY: Duration = Duration::from_secs(60);
/// The nine places it moves through: the centre and the eight around it.
const SHIFTS: [(i64, i64); 9] = [
    (0, 0),
    (1, 0),
    (1, 1),
    (0, 1),
    (-1, 1),
    (-1, 0),
    (-1, -1),
    (0, -1),
    (1, -1),
];
/// The same picture for this long: the panel goes dark. Candela's own choice: no
/// source gives a time (section 9.3).
const DARK_AFTER: Duration = Duration::from_secs(30 * 60);

const GUARD: &str = "burn_in_protection";

/// Largest report descriptor read (hidapi's own limit).
const DESCRIPTOR_MAX: usize = 4096;

const fn entry(pid: u16, name: &'static str) -> SupportedLcd {
    SupportedLcd {
        driver: DRIVER,
        vendor: VENDOR,
        name,
        vid: VID,
        pid,
        hid_interface: Some(INTERFACE),
        usb_bulk: false,
        experimental: true,
    }
}

/// Devices handled by this driver (section 2).
pub const SUPPORTED: &[SupportedLcd] = &[
    entry(0x12E0, "Arctis Nova Pro Wireless base station"),
    entry(0x12E5, "Arctis Nova Pro Wireless base station (Xbox)"),
    entry(
        0x225D,
        "Arctis Nova Pro Wireless base station (Xbox, white)",
    ),
    entry(0x12CB, "Arctis Nova Pro GameDAC"),
    entry(0x12FA, "Arctis Nova Pro GameDAC (v2)"),
    entry(0x12CD, "Arctis Nova Pro GameDAC (Xbox)"),
];

/// The panel of a product: told apart by the product id alone (section 7).
fn panel_of(pid: u16) -> Option<&'static Panel> {
    match pid {
        0x12E0 | 0x12E5 | 0x225D => Some(&WIRELESS),
        0x12CB | 0x12FA | 0x12CD => Some(&WIRED),
        _ => None,
    }
}

/// Whether detection may open this HID collection: only the one of interface 4 that
/// takes the screen messages.
pub fn admits(info: &hidapi::DeviceInfo) -> bool {
    is_screen(info.interface_number(), info.usage_page(), info.usage())
}

fn is_screen(interface: i32, page: u16, usage: u16) -> bool {
    interface == INTERFACE && (page, usage) == USAGE
}

fn lock<T: ?Sized>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The open screens' ports, for [`suspending`].
static OPEN: Mutex<Vec<Weak<Mutex<Port>>>> = Mutex::new(Vec::new());

/// Nobody looks: the PC is locked or its screen is off.
static AWAY: LazyLock<Arc<AtomicBool>> = LazyLock::new(Arc::default);

/// The PC was locked or its screen turned off (`true`), or both are over: with the
/// burn-in protection on, the panels are dark meanwhile.
pub fn set_away(away: bool) {
    AWAY.store(away, Ordering::SeqCst);
}

/// The PC goes to sleep: hands every base its own screen back, as many keep their
/// power and would show the last picture all the while. The service starts the
/// screens afresh after waking.
pub fn suspending() {
    let ports: Vec<_> = {
        let mut open = lock(&OPEN);
        open.retain(|p| p.strong_count() > 0);
        open.iter().filter_map(Weak::upgrade).collect()
    };
    for port in ports {
        if let Err(e) = lock(&port).sleep() {
            tracing::warn!("a SteelSeries base's screen wasn't handed back for the sleep: {e}");
        }
    }
}

/// One base's screen under Candela's control.
pub struct BaseScreen {
    info: LcdInfo,
    panel: &'static Panel,
    port: Arc<Mutex<Port>>,
    clock: Arc<dyn Clock>,
    away: Arc<AtomicBool>,
    /// No message before this: the base may just have appeared.
    ready_at: Instant,
    started: bool,
    mode: Option<LcdMode>,
    guard: bool,
    /// The last live picture, and since when it has been the same.
    picture: Option<(Bits, Instant)>,
    /// The moving's start.
    moving_since: Instant,
    /// The last picture sent, as it went out, and when.
    sent: Option<(Bits, Instant)>,
    /// Pictures that failed in a row, and the last error once the live mode was
    /// left for them.
    failures: u32,
    gave_up: Option<String>,
}

impl BaseScreen {
    fn on(
        info: LcdInfo,
        panel: &'static Panel,
        port: Port,
        clock: Arc<dyn Clock>,
        away: Arc<AtomicBool>,
    ) -> Self {
        let now = clock.now();
        Self {
            info,
            panel,
            port: Arc::new(Mutex::new(port)),
            clock,
            away,
            ready_at: now + APPEAR_WAIT,
            started: false,
            mode: None,
            guard: true,
            picture: None,
            moving_since: now,
            sent: None,
            failures: 0,
            gave_up: None,
        }
    }

    /// What the panel should show now; `None` when there is nothing to show.
    fn wanted(&self) -> Option<Bits> {
        let now = self.clock.now();
        match (&self.mode, &self.picture) {
            (Some(LcdMode::Off), _) => Some(Bits::dark(self.panel)),
            (Some(LcdMode::Live), Some((bits, since))) => {
                if !self.guard {
                    return Some(bits.clone());
                }
                if self.away.load(Ordering::SeqCst)
                    || now.saturating_duration_since(*since) >= DARK_AFTER
                {
                    return Some(Bits::dark(self.panel));
                }
                let steps = now.saturating_duration_since(self.moving_since).as_secs()
                    / SHIFT_EVERY.as_secs();
                let (dx, dy) = SHIFTS[(steps % SHIFTS.len() as u64) as usize];
                Some(bits.moved(dx, dy))
            }
            _ => None,
        }
    }

    /// Sends what the panel should show, unless it got just that a moment ago.
    fn update(&mut self) -> DeviceResult<()> {
        let Some(bits) = self.wanted() else {
            return Ok(());
        };
        let now = self.clock.now();
        if self
            .sent
            .as_ref()
            .is_some_and(|(b, at)| *b == bits && now.saturating_duration_since(*at) < RESEND_AFTER)
        {
            return Ok(());
        }
        match lock(&self.port).draw(&bits) {
            Ok(()) => {
                self.failures = 0;
                self.sent = Some((bits, now));
                Ok(())
            }
            Err(e) => {
                self.sent = None;
                self.failures += 1;
                if self.failures >= MAX_FAILURES && !matches!(e, DeviceError::Disconnected) {
                    self.mode = None;
                    self.gave_up = Some(e.to_string());
                }
                Err(e)
            }
        }
    }

    fn stopped(why: &str) -> DeviceError {
        DeviceError::Io(format!(
            "the base takes no pictures ({why}); another program may be using it"
        ))
    }
}

impl LcdDevice for BaseScreen {
    fn info(&self) -> &LcdInfo {
        &self.info
    }

    fn capabilities(&self) -> LcdCapabilities {
        LcdCapabilities {
            live: Some(LiveCaps {
                max_fps: MAX_FPS,
                default_fps: DASHBOARD_FPS,
                // One bit a pixel.
                format: FrameFormat::Raw,
            }),
            can_turn_off: true,
            has_device_mode: true,
            keepalive_ms: Some(KEEPALIVE_MS),
            notes: vec![
                "Experimental: not yet tested on real hardware.".into(),
                "The panel has no colours and no greys: every pixel is lit or dark.".into(),
                "SteelSeries GG draws on this screen too: quit it, or turn its screen features \
                 off, while Candela draws."
                    .into(),
                "The base shows its own screen again when Candela stops. Its brightness is set \
                 in its own menu."
                    .into(),
            ],
            ..Default::default()
        }
    }

    /// Nothing to send (section 7): the first picture takes the panel over. Waits
    /// until the base has had time to start.
    fn start(&mut self) -> DeviceResult<()> {
        self.clock
            .sleep(self.ready_at.saturating_duration_since(self.clock.now()));
        lock(&self.port).wake();
        self.started = true;
        self.mode = Some(LcdMode::Live);
        self.sent = None;
        self.failures = 0;
        self.gave_up = None;
        Ok(())
    }

    fn show_frame(&mut self, frame: &Frame) -> DeviceResult<()> {
        if !self.started {
            return Err(DeviceError::Protocol("not started".into()));
        }
        if let Some(why) = &self.gave_up {
            return Err(Self::stopped(why));
        }
        if self.mode != Some(LcdMode::Live) {
            self.set_mode(&LcdMode::Live)?;
        }
        let (w, h) = (self.panel.width, self.panel.height);
        let bits = if (frame.width(), frame.height()) == (w, h) {
            Bits::of(frame)
        } else {
            Bits::of(&frame.resized(w, h, Fit::Cover))
        };
        if self.picture.as_ref().is_none_or(|(b, _)| *b != bits) {
            self.picture = Some((bits, self.clock.now()));
        }
        self.update()
    }

    fn set_mode(&mut self, mode: &LcdMode) -> DeviceResult<()> {
        match mode {
            LcdMode::Live | LcdMode::Off => {
                self.mode = Some(mode.clone());
                self.sent = None;
                self.failures = 0;
                self.gave_up = None;
                if *mode == LcdMode::Off && self.started {
                    self.update()?;
                }
            }
            LcdMode::Device => {
                if self.started && self.mode != Some(LcdMode::Device) {
                    lock(&self.port).hand_back()?;
                }
                self.mode = Some(LcdMode::Device);
                self.sent = None;
                self.gave_up = None;
            }
            other => return Err(DeviceError::Unsupported(format!("mode {other:?}"))),
        }
        Ok(())
    }

    fn mode(&self) -> Option<LcdMode> {
        self.mode.clone()
    }

    /// Sends the picture again when it is a second old, moved or to go dark. Once
    /// the live mode was left for failures it says so instead, without sending.
    fn keepalive(&mut self) -> DeviceResult<()> {
        if !self.started || lock(&self.port).asleep() {
            return Ok(());
        }
        if let Some(why) = &self.gave_up {
            return Err(Self::stopped(why));
        }
        self.update()
    }

    fn options(&self) -> Vec<DeviceOption> {
        vec![DeviceOption {
            key: GUARD.into(),
            label: "Burn-in protection".into(),
            help: "Moves the picture by a pixel every minute, and darkens the screen while the PC \
                   is locked or its screen is off (Windows) and after 30 minutes with the same \
                   picture."
                .into(),
            kind: OptionKind::Bool,
            value: self.guard.into(),
            default: true.into(),
            group: None,
            on_device: false,
            for_now: false,
        }]
    }

    fn set_option(&mut self, key: &str, value: &serde_json::Value) -> DeviceResult<()> {
        let option = self
            .options()
            .into_iter()
            .find(|o| o.key == key)
            .ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?;
        self.guard = option.check(value)?.as_bool().unwrap_or(true);
        Ok(())
    }

    /// Hands the panel back to the base, unless it has it already. It goes out also
    /// after failures: the base would keep the last picture for good.
    fn stop(&mut self) -> DeviceResult<()> {
        if !self.started {
            return Ok(());
        }
        self.started = false;
        self.sent = None;
        if self.mode == Some(LcdMode::Device) {
            return Ok(());
        }
        lock(&self.port).hand_back()?;
        self.mode = Some(LcdMode::Device);
        Ok(())
    }
}

/// Opens the screen `info` belongs to (`entry` matched it). Nothing is sent. A base
/// whose report descriptor can't be read, or doesn't declare the screen's reports,
/// stays closed.
pub fn open(
    api: &HidApi,
    info: &hidapi::DeviceInfo,
    entry: &'static SupportedLcd,
) -> DeviceResult<Box<dyn LcdDevice>> {
    let panel = panel_of(info.product_id())
        .filter(|_| info.vendor_id() == VID && admits(info))
        .ok_or_else(|| {
            DeviceError::Unsupported(format!(
                "{:04x}:{:04x} is no screen of this driver",
                info.vendor_id(),
                info.product_id()
            ))
        })?;
    let hid = hid_util::open_device(api, info).map_err(|e| open_error(e, HOLDERS))?;
    let mut desc = vec![0u8; DESCRIPTOR_MAX];
    let n = hid
        .get_report_descriptor(&mut desc)
        .map_err(|e| DeviceError::Io(format!("reading its report descriptor: {e}")))?;
    let draw_len = reports::draw_len(panel, &desc[..n])
        .map_err(|e| DeviceError::Unsupported(format!("not the screen Candela knows: {e}")))?;
    if draw_len != panel.expected_len {
        tracing::info!(
            "{}: its draw report is {draw_len} bytes, not the {} its description expects; \
             Candela uses the length it declares",
            entry.name,
            panel.expected_len
        );
    }
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let port = Port::new(
        Box::new(hid),
        panel,
        draw_len,
        base_turns(&physical_key(info)),
        Arc::clone(&clock),
    );
    let lcd_info = LcdInfo {
        id: stable_id(DRIVER, info),
        name: entry.name.into(),
        vendor: VENDOR.into(),
        driver: DRIVER.into(),
        location: info.path().to_string_lossy().into_owned(),
        serial: info
            .serial_number()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        firmware: None,
        width: panel.width,
        height: panel.height,
        shape: LcdShape::Rectangle,
    };
    let screen = BaseScreen::on(lcd_info, panel, port, clock, Arc::clone(&AWAY));
    lock(&OPEN).push(Arc::downgrade(&screen.port));
    Ok(Box::new(screen))
}
