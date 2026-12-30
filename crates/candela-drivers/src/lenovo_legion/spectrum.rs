//! The Spectrum per-key keyboards of 2022 to 2025, with their light bar, vents and
//! lid logo: live frames through the active profile's screen-sync effect.

use super::keys::{self, Keys};
use super::messages::{self, Gate, LIGHTS_MAX, PROFILES, ROWS_MAX, SLOTS, Speaks};
use super::{Port, RETRY, frame_of};
use crate::hid_util::HidIo;
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceOption, DeviceResult, Resend, Rgb,
    ZoneInfo, ZoneLayout,
};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug)]
pub(super) struct Timing {
    pub retry: Duration,
    /// How often the active profile is looked at: Fn+Space changes it.
    pub look: Duration,
}

pub(super) const TIMING: Timing = Timing {
    retry: RETRY,
    look: LOOK,
};

const LOOK: Duration = Duration::from_secs(3);
/// Lenovo's own screen sync sends a frame about every 60 ms.
const MAX_FPS: f32 = 15.0;

/// The profile effect that shows live frames, and what an effect's property 01 is.
const SCREEN_SYNC: u8 = 0x0D;
const EFFECT_TYPE: u8 = 0x01;

const NOTE: &str = "Candela changes no profile on the keyboard. It lights the keyboard only while \
    the active profile has an Aurora Sync (screen sync) effect; the profile's effects come back \
    when Candela stops. If Lenovo's own screen sync runs too, the two take turns.";
const NOTE_GEN10: &str = "Nobody has confirmed that the 2025 models show live colours.";
const NO_SYNC: &str = "The keyboard's active profile has no Aurora Sync effect, so Candela can't \
    light it. Add that effect to a profile in Lenovo Vantage or Legion Space and choose the \
    profile with Fn+Space.";
const DARK: &str = "The keyboard's own brightness is off. Turn it up with the keyboard's \
    brightness keys.";

/// The lights beside the keys, by the high byte of their codes. Others aren't
/// described.
const BANKS: [(u8, &str); 3] = [(0x01, "Light bar"), (0x03, "Vents"), (0x05, "Logo")];

/// The lights the keyboard lists.
#[derive(Clone, Debug, PartialEq)]
struct Lights {
    /// The key codes by row and slot, rows without keys left out.
    rows: Vec<Vec<u16>>,
    /// The extra lights of each of [`BANKS`], in code order.
    extra: [Vec<u16>; BANKS.len()],
}

impl Lights {
    /// From the pages' codes: the rows of keys, then the extra lights.
    fn of(pages: &[Vec<u16>], extra: &[u16]) -> Self {
        let mut seen = std::collections::BTreeSet::new();
        // A code in several slots is one light.
        let mut key = |c: u16| if c < 0x100 && seen.insert(c) { c } else { 0 };
        let rows = pages
            .iter()
            .map(|page| {
                page.iter()
                    .map(|&c| if c == 0 { 0 } else { key(c) })
                    .collect()
            })
            .filter(|row: &Vec<u16>| row.iter().any(|&c| c != 0))
            .collect();
        let all = || pages.iter().flatten().chain(extra);
        let extra = BANKS.map(|(bank, _)| {
            let mut codes: Vec<u16> = all()
                .copied()
                .filter(|c| c.to_be_bytes()[0] == bank)
                .collect();
            codes.sort_unstable();
            codes.dedup();
            codes
        });
        Self { rows, extra }
    }

    fn keys(&self) -> Vec<u16> {
        self.rows
            .iter()
            .flatten()
            .copied()
            .filter(|&c| c != 0)
            .collect()
    }

    /// Every light's code, in LED order.
    fn codes(&self) -> Vec<u16> {
        let mut codes = self.keys();
        codes.extend(self.extra.iter().flatten());
        codes
    }

    fn zones(&self, keys: Keys) -> Vec<ZoneInfo> {
        let mut zones = Vec::new();
        let codes = self.keys();
        if !codes.is_empty() {
            let used = |row: &Vec<u16>| row.iter().rposition(|&c| c != 0).map_or(0, |i| i + 1);
            let width = self.rows.iter().map(used).max().unwrap_or(1);
            let mut next = 0u16;
            let map = self
                .rows
                .iter()
                .flat_map(|row| (0..width).map(|i| row.get(i).copied().unwrap_or(0)))
                .map(|code| {
                    (code != 0).then(|| {
                        next += 1;
                        next - 1
                    })
                })
                .collect();
            let layout = ZoneLayout::Matrix {
                width: width as u16,
                height: self.rows.len() as u16,
                map,
            };
            let mut zone = ZoneInfo::new("Keys", codes.len(), layout);
            zone.led_names = codes.iter().map(|&c| keys::name(c as u8, keys)).collect();
            zones.push(zone);
        }
        for ((_, name), codes) in BANKS.iter().zip(&self.extra) {
            let layout = match codes.len() {
                0 => continue,
                1 => ZoneLayout::Single,
                _ => ZoneLayout::Linear,
            };
            zones.push(ZoneInfo::new(*name, codes.len(), layout));
        }
        zones
    }
}

/// Whether a profile description (the reply to reading a profile) holds a
/// screen-sync effect; `None` if it doesn't read as section 4.3 describes it.
fn has_screen_sync(reply: &[u8]) -> Option<bool> {
    let mut at = 7;
    loop {
        if *reply.get(at)? == 0 {
            return Some(false);
        }
        let pairs = usize::from(*reply.get(at + 1)?) * 2;
        let properties = reply.get(at + 2..at + 2 + pairs)?;
        if properties
            .chunks_exact(2)
            .any(|p| p == [EFFECT_TYPE, SCREEN_SYNC])
        {
            return Some(true);
        }
        at += 2 + pairs;
        at += 1 + 3 * usize::from(*reply.get(at)?);
        at += 1 + 2 * usize::from(*reply.get(at)?);
    }
}

pub(super) struct SpectrumKeyboard<I> {
    port: Port<I>,
    gen10: bool,
    look: Duration,
    info: DeviceInfo,
    lights: Lights,
    codes: Vec<u16>,
    zones: Vec<ZoneInfo>,
    detected: Keys,
    picked: Option<Keys>,
    /// The profile whose screen sync Candela turned on; `None`: the active one has
    /// none, so nothing is sent.
    streaming: Option<u8>,
    looked: Option<Instant>,
    dark: bool,
    lost: Option<String>,
}

impl<I: HidIo> Port<I> {
    /// One read: the reply names the operation, and repeats `echo` where the
    /// description says so.
    fn read(&mut self, operation: u8, data: &[u8], echo: usize) -> DeviceResult<Vec<u8>> {
        self.ask(&messages::ask(operation, data), |r| {
            r[1] == operation && r[4..4 + echo] == data[..echo]
        })
    }

    fn page(&mut self, page: u8, row: u8) -> DeviceResult<Vec<u16>> {
        let reply = self.read(messages::PAGE, &[page, row], 2)?;
        Ok(reply[6..6 + 3 * SLOTS]
            .chunks_exact(3)
            .map(|slot| u16::from_le_bytes([slot[1], slot[2]]))
            .collect())
    }
}

impl<I: HidIo> SpectrumKeyboard<I> {
    pub(super) fn connect(
        io: I,
        gen10: bool,
        info: DeviceInfo,
        timing: Timing,
    ) -> Result<Self, String> {
        let speaks = |codes| Speaks::Spectrum { gen10, codes };
        let mut port = Port {
            io,
            gate: Gate::new(speaks(Vec::new())),
            retry: timing.retry,
        };
        let told = |what: &str, e| format!("the keyboard doesn't tell {what}: {e}");
        let rgb = port
            .read(messages::IS_RGB, &[], 0)
            .map_err(|e| told("whether it has colours", e))?;
        if rgb[4] != 0 {
            return Err("the keyboard says that it has no colour lighting".to_string());
        }
        let size = port
            .read(messages::LAYOUT, &[messages::PAGE_KEYS], 1)
            .map_err(|e| told("its layout", e))?;
        let (rows, columns) = (size[5], usize::from(size[6]));
        if !(1..=ROWS_MAX).contains(&rows) || !(1..=SLOTS).contains(&columns) {
            return Err(format!(
                "the keyboard's layout of {rows} rows and {columns} columns isn't known; \
                 Candela leaves it alone"
            ));
        }
        let mut pages = Vec::new();
        for row in 0..rows {
            let page = port
                .page(messages::PAGE_KEYS, row)
                .map_err(|e| told("its keys", e))?;
            pages.push(page);
        }
        let extra = port
            .page(messages::PAGE_EXTRA, 0)
            .map_err(|e| told("its other lights", e))?;
        let lights = Lights::of(&pages, &extra);
        let codes = lights.codes();
        if codes.is_empty() {
            return Err("the keyboard lists no lights".to_string());
        }
        port.gate.set(speaks(codes.clone()));
        let detected = keys::from_codes(&codes);
        Ok(Self {
            port,
            gen10,
            look: timing.look,
            info,
            zones: lights.zones(detected),
            lights,
            codes,
            detected,
            picked: None,
            streaming: None,
            looked: None,
            dark: false,
            lost: None,
        })
    }

    fn active_profile(&mut self) -> DeviceResult<u8> {
        let profile = self.port.read(messages::PROFILE, &[], 0)?[4];
        if PROFILES.contains(&profile) {
            Ok(profile)
        } else {
            Err(DeviceError::Io(format!("it names profile {profile}")))
        }
    }

    /// Looks at the active profile and turns its screen sync on if it has one and
    /// Candela hasn't done so yet. While it has none, a look reads the profile
    /// again each time, as the user may be adding the effect.
    fn follow_profile(&mut self) -> DeviceResult<()> {
        self.looked = Some(Instant::now());
        self.dark = self.port.read(messages::BRIGHTNESS, &[], 0)?[4] == 0;
        let profile = self.active_profile()?;
        if self.streaming == Some(profile) {
            return Ok(());
        }
        self.streaming = None;
        let effects = self.port.read(messages::EFFECTS, &[profile], 1)?;
        if has_screen_sync(&effects) == Some(true) {
            self.port.send(&messages::sync(self.gen10, true, profile))?;
            self.streaming = Some(profile);
        }
        Ok(())
    }

    fn look_now_and_then(&mut self) -> DeviceResult<()> {
        if self.looked.is_some_and(|t| t.elapsed() < self.look) {
            return Ok(());
        }
        self.follow_profile()
    }

    /// Three failed tries at a read: the device is left alone until the next scan.
    fn gone(&mut self, e: DeviceError) -> DeviceError {
        match e {
            DeviceError::Protocol(_) if !self.port.gate.is_open() => e,
            e => {
                self.streaming = None;
                self.lost = Some(format!("the keyboard's lighting stopped answering ({e})"));
                DeviceError::Disconnected
            }
        }
    }
}

impl<I: HidIo> Device for SpectrumKeyboard<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    /// The service writes a still frame again at each look at the profile.
    fn capabilities(&self) -> Capabilities {
        let caps = Capabilities::live(MAX_FPS)
            .with_keepalive(LOOK)
            .with_note(NOTE);
        if self.gen10 {
            caps.with_note(NOTE_GEN10)
        } else {
            caps
        }
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.streaming = None;
        self.port.gate.open();
        let rgb = self.port.read(messages::IS_RGB, &[], 0);
        rgb.and_then(|_| self.follow_profile())
            .map_err(|e| self.gone(e))
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        frame_of(colors.len(), self.codes.len())?;
        self.look_now_and_then().map_err(|e| self.gone(e))?;
        if self.streaming.is_none() {
            return Ok(());
        }
        let lights: Vec<(u16, Rgb)> = self
            .codes
            .iter()
            .copied()
            .zip(colors.iter().copied())
            .collect();
        for part in lights.chunks(LIGHTS_MAX) {
            self.port.send(&messages::frame(self.gen10, part))?;
        }
        Ok(())
    }

    fn keepalive(&mut self) -> DeviceResult<()> {
        self.look_now_and_then().map_err(|e| self.gone(e))
    }

    /// The keepalive writes a still frame again.
    fn resend(&self) -> Resend {
        Resend::NEVER
    }

    fn lost_because(&self) -> Option<String> {
        self.lost.clone()
    }

    fn warning(&self) -> Option<String> {
        if !self.port.gate.is_open() {
            None
        } else if self.streaming.is_none() {
            Some(NO_SYNC.to_string())
        } else {
            self.dark.then(|| DARK.to_string())
        }
    }

    fn options(&self) -> Vec<DeviceOption> {
        vec![keys::option(self.picked)]
    }

    /// Only the keys' names change: the lights are those the keyboard listed
    /// (section 14, question 19).
    fn set_option(&mut self, key: &str, value: &serde_json::Value) -> DeviceResult<()> {
        self.picked = keys::picked(key, value)?;
        self.zones = self.lights.zones(self.picked.unwrap_or(self.detected));
        Ok(())
    }

    fn stop(&mut self) -> DeviceResult<()> {
        let handed_back = match self.streaming.take() {
            // Fn+Space may have changed the profile since.
            Some(started) => {
                let profile = self.active_profile().unwrap_or(started);
                self.port.send(&messages::sync(self.gen10, false, profile))
            }
            None => Ok(()),
        };
        self.port.gate.close();
        handed_back
    }
}
