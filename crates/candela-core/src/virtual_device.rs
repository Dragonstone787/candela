//! Devices that exist only in software, for the demo mode, tests and trying
//! effects without hardware.
//!
//! The demo set is the user's own hardware, built from the same product models as
//! the real drivers ([`crate::products`]), so it looks and behaves like the real
//! thing: the same zones, drawings, physical-setup options and LS100 setup, and the
//! same fan channels, whose speed is simulated (it follows the duty with a lag). A
//! made-up lamp joins it that only takes lighting that stands still and has effects of
//! its own.

use crate::attached::{Attached, AttachedChannel, AttachedDevice, AttachedFan, Detection, FanFound};
use crate::color::Rgb;
use crate::device::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceOption, DeviceResult, LightCycle,
    Playback, Setup, ZoneInfo, ZoneLayout,
};
use crate::device::Resend;
use crate::products::asus::astral_rtx5090::Astral5090;
use crate::products::asus::board::{AuraBoard, X870E_EXTREME_SPEC};
use crate::products::asus::harpe2::{HarpeIi, Mouse};
use crate::products::corsair::dominator_titanium::DominatorTitanium;
use crate::products::corsair::memory::{KitStick, MemoryKit, Stick};
use crate::products::corsair::ls100::{Channel, Ls100, Ls100Setup, Mode, Monitor, Strip};
use crate::screen::Edge;
use crate::products::keychron::{Layout, Q6He8k};
use crate::products::catalog::SL_INF_WIRELESS_120;
use crate::products::lianli::galahad_ii::GalahadIi;
use crate::products::lianli::{SlInfFan, UniHubSlInf, sl_inf_wireless};
use crate::fan::{FanChannel, FanKind, FanReading, FanSet};
use crate::keymap::KeepsKeys;
use crate::keymap::demo::DemoKeys;
use crate::own_effects::{OwnEffect, OwnKind, OwnPlay};
use crate::sleep::{self, SleepLighting, SleepShow};
use crate::products::{Drawing, Model, ModelBuilder, ProductModel};
use crate::virtual_mouse::MouseSettings;
use serde_json::Value;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The demo AIO's screen (`candela-daemon`'s virtual LCD).
pub const DEMO_AIO_LCD: &str = "virtual_lcd:aio";
/// The demo motherboard's screen.
pub const DEMO_BOARD_LCD: &str = "virtual_lcd:motherboard";

/// A UNI FAN SL-INF Wireless cluster on the L-Wireless SYNC controller, as the
/// `lianli_wireless` driver shows one (its tests check the two agree): the fans
/// left to right, mirrored when the receiver is on the right, and one fan channel
/// with L-Connect's 11 % minimum.
#[derive(Clone, Copy, Debug)]
struct WirelessCluster {
    fans: u8,
    right: bool,
}

impl ProductModel for WirelessCluster {
    fn model(&self) -> Model {
        let n = usize::from(self.fans.clamp(1, 4));
        let size = [n as f32 * sl_inf_wireless::WIDTH, sl_inf_wireless::HEIGHT];
        let mut b = ModelBuilder::new(SL_INF_WIRELESS_120, size);
        b.variant(format!(
            "{n} fan{} · receiver on the {}",
            if n == 1 { "" } else { "s" },
            if self.right { "right" } else { "left" }
        ));
        for f in 0..n {
            let x = f as f32 * sl_inf_wireless::WIDTH;
            let z = b.zone(sl_inf_wireless::zone(format!("Fan {}", f + 1), x, 0.0, self.right));
            sl_inf_wireless::draw(&mut b, x, 0.0, z);
        }
        b.build()
    }

    fn fan_channels(&self) -> Vec<FanChannel> {
        vec![
            FanChannel::fan("fans", "Fans", self.fans.clamp(1, 4))
                .with_min_duty(11.0)
                .without_hand_back()
                .kept_steady(),
        ]
    }
}

/// Records the last frame it was sent.
pub struct VirtualDevice {
    info: DeviceInfo,
    zones: Vec<ZoneInfo>,
    /// The product model the zones and drawing come from, if any.
    model: Option<Box<dyn ProductModel>>,
    drawing: Option<Drawing>,
    last: Arc<Mutex<Vec<Rgb>>>,
    /// Simulated fan and pump channels: the model's, or those given with
    /// [`VirtualDevice::with_fan_channels`].
    fans: Vec<SimFan>,
    /// Its fans can stop, like those on a motherboard's header, though the product
    /// it is the twin of keeps them turning ([`VirtualDevice::with_fans_that_stop`]).
    stopping: bool,
    /// Like wireless fans, it plays the lighting's cycle as a loop
    /// ([`Device::plays_cycles`]) and takes live frames at their rate.
    loops: Option<SimLoops>,
    /// What it offers for the sleep, as the real product's driver does.
    sleep: SleepLighting,
    /// How it answers "Detect connected devices", made up as the real product's
    /// driver would answer ([`VirtualDevice::with_attached`]).
    attached: Option<(Detection, Attached)>,
    /// It only takes lighting that stands still ([`VirtualDevice::only_still`]).
    still: Option<Duration>,
    /// The effects it says it plays by itself ([`Device::own_effects`]), and the last
    /// one it was told to play, until the next frame.
    own: Vec<OwnEffect>,
    played: Arc<Mutex<Option<OwnPlay>>>,
    /// What its keys do, kept in memory as the real keyboard keeps it.
    keys: Option<DemoKeys>,
    /// A mouse's own settings ([`VirtualDevice::mouse`]). Shared, so a test sees what
    /// is in its memory.
    settings: Option<Arc<Mutex<MouseSettings>>>,
}

/// What a simulated wireless cluster plays.
struct SimLoops {
    /// The cycle offered last, or why there is none.
    cycle: Result<Playback, Option<String>>,
    /// When live frames that changed the lighting "went out", at most one per
    /// live slot, in the last [`RATE_WINDOW`].
    sent: VecDeque<Instant>,
}

/// Live uploads are counted over this long.
const RATE_WINDOW: Duration = Duration::from_secs(3);

/// The wireless fans' rates, as the `lianli_wireless` driver has them: frames a
/// second taken from the engine (and so in a loop), and live uploads a second.
const WIRELESS_FEED_FPS: f32 = 20.0;
const WIRELESS_LIVE_FPS: f32 = 5.0;

/// A simulated fan or pump channel: its speed follows the duty with a lag, like a
/// real fan spinning up or down.
struct SimFan {
    channel: FanChannel,
    /// The duty Candela set; `None` while the simulated motherboard runs it.
    set: Option<f32>,
    rpm: f32,
    at: Option<Instant>,
    /// A fan that can stop does.
    stands: bool,
}

impl SimFan {
    /// What the simulated motherboard runs it at: a BIOS-like 40 % for fans and full
    /// speed for pumps.
    const MOTHERBOARD: [f32; 2] = [40.0, 100.0];
    /// Below this duty, percent, a fan that can stop does.
    const STOPS_BELOW: f32 = 22.0;
    /// One that stands turns again from this duty on.
    const STARTS_AT: f32 = 30.0;
    /// A tachometer reads nothing useful below this, rpm.
    const LOWEST_RPM: f32 = 60.0;

    fn new(channel: FanChannel) -> Self {
        Self {
            channel,
            set: None,
            rpm: 0.0,
            at: None,
            stands: false,
        }
    }

    fn duty(&self) -> f32 {
        let idle = match self.channel.kind {
            FanKind::Fan => Self::MOTHERBOARD[0],
            FanKind::Pump => Self::MOTHERBOARD[1],
        };
        self.channel.clamp(self.set.unwrap_or(idle))
    }

    /// The settled speed at `duty`: fans like an SL-INF 120 (210 rpm at its 10 %
    /// minimum, 2100 at 100 %; one that can stop 21 rpm for each percent), pumps like
    /// the Galahad II's (2200 rpm at its 50 % floor, 3600 at 100 %).
    fn rpm_at(&self, duty: f32) -> f32 {
        let (low, high, _) = self.model();
        if self.channel.can_stop {
            return if self.stands { 0.0 } else { high * duty / 100.0 };
        }
        let min = self.channel.lowest_duty().min(99.0);
        low + (high - low) * ((duty - min) / (100.0 - min)).clamp(0.0, 1.0)
    }

    /// Speed range and lag (time constant, s) of the simulated hardware.
    fn model(&self) -> (f32, f32, f32) {
        match self.channel.kind {
            FanKind::Fan => (210.0, 2100.0, 1.5),
            FanKind::Pump => (2200.0, 3600.0, 3.0),
        }
    }

    fn advance(&mut self, now: Instant) {
        let duty = self.duty();
        self.stands = self.channel.can_stop
            && (duty < Self::STOPS_BELOW || (self.stands && duty < Self::STARTS_AT));
        let target = self.rpm_at(duty);
        self.rpm = match self.at {
            None => target,
            Some(t) => {
                let dt = now.saturating_duration_since(t).as_secs_f32();
                let (_, _, tau) = self.model();
                self.rpm + (target - self.rpm) * (1.0 - (-dt / tau).exp())
            }
        };
        if self.stands && self.rpm < Self::LOWEST_RPM {
            self.rpm = 0.0;
        }
        self.at = Some(now);
    }
}

impl VirtualDevice {
    /// A device with fixed zones and no drawing of its own.
    pub fn new(id: &str, name: &str, kind: DeviceKind, zones: Vec<ZoneInfo>) -> Self {
        Self {
            info: DeviceInfo {
                id: format!("virtual:{id}"),
                name: name.to_string(),
                vendor: "Candela".into(),
                kind,
                driver: "virtual".into(),
                location: "memory".into(),
                serial: None,
                firmware: None,
                product: None,
            },
            zones,
            model: None,
            drawing: None,
            last: Arc::new(Mutex::new(Vec::new())),
            fans: Vec::new(),
            stopping: false,
            loops: None,
            sleep: SleepLighting::off_and_dim(),
            attached: None,
            still: None,
            own: Vec::new(),
            played: Arc::default(),
            keys: None,
            settings: None,
        }
    }

    /// Takes only lighting that stands still, at most one frame every
    /// `min_interval` (see [`crate::OutputMode::Still`]).
    pub fn only_still(mut self, min_interval: Duration) -> Self {
        self.still = Some(min_interval);
        self
    }

    /// Names these effects of its own (see [`Device::own_effects`]).
    pub fn with_own_effects(mut self, own: Vec<OwnEffect>) -> Self {
        self.own = own;
        self
    }

    /// The virtual twin of a product: zones, drawing, options and setup from
    /// `model`.
    pub fn with_model(id: &str, name: &str, kind: DeviceKind, model: Box<dyn ProductModel>) -> Self {
        let mut d = Self::new(id, name, kind, Vec::new());
        d.model = Some(model);
        d.rebuild();
        if let Some(drawing) = &d.drawing {
            d.info.vendor = drawing.product.vendor.clone().unwrap_or_else(|| "Candela".into());
        }
        d
    }

    /// Rebuilds the zones, drawing and fan channels from the model.
    fn rebuild(&mut self) {
        if let Some(model) = &self.model {
            let m = model.model();
            let mut channels = model.fan_channels();
            if self.stopping {
                channels = channels.into_iter().map(|c| c.with_min_duty(0.0).with_stop(true)).collect();
            }
            self.info.product = m.drawing.exact.then(|| m.drawing.product.id.clone());
            self.zones = m.zones;
            self.drawing = Some(m.drawing);
            self.sync_fans(channels);
        }
    }

    fn show_own(&self, play: Option<OwnPlay>) -> DeviceResult<()> {
        let mut played = self.played.lock().map_err(|_| DeviceError::Io("play lock poisoned".into()))?;
        *played = play;
        Ok(())
    }

    /// Its fans can be turned down to 0 %, and stop and start as real ones do: they
    /// stand still below 22 % and, from standstill, turn again from 30 % on.
    pub fn with_fans_that_stop(mut self) -> Self {
        self.stopping = true;
        self.rebuild();
        self
    }

    /// Simulates exactly `channels`, keeping the state of those that stay (a hub
    /// port whose fan count changed keeps its speed).
    fn sync_fans(&mut self, channels: Vec<FanChannel>) {
        let mut old = std::mem::take(&mut self.fans);
        self.fans = channels
            .into_iter()
            .map(|channel| match old.iter().position(|f| f.channel.id == channel.id) {
                Some(i) => {
                    let mut fan = old.swap_remove(i);
                    fan.channel = channel;
                    fan
                }
                None => SimFan::new(channel),
            })
            .collect();
    }

    /// Offers these choices for the sleep (see [`Device::sleep_lighting`]).
    pub fn with_sleep_lighting(mut self, sleep: SleepLighting) -> Self {
        self.sleep = sleep;
        self
    }

    /// Answers "Detect connected devices" as `detection` says, with `report` for
    /// what it reads (see [`Device::detect_attached`]).
    pub fn with_attached(mut self, detection: Detection, report: Attached) -> Self {
        self.attached = Some((detection, report));
        self
    }

    /// Gives a device without a product model simulated fan or pump channels (a
    /// model's own channels replace them when it is rebuilt). Their speed follows
    /// the duty Candela sets with a lag (about 1.5 s for fans, 3 s for pumps), and
    /// without a duty a simulated motherboard runs them (fans at 40 %, pumps at full
    /// speed).
    pub fn with_fan_channels(mut self, channels: Vec<FanChannel>) -> Self {
        self.sync_fans(channels);
        self
    }

    /// Shared handle to the most recent frame (empty while it plays an effect of its
    /// own).
    pub fn last_frame(&self) -> Arc<Mutex<Vec<Rgb>>> {
        Arc::clone(&self.last)
    }

    /// Shared handle to the effect of its own it plays, if any.
    pub fn playing(&self) -> Arc<Mutex<Option<OwnPlay>>> {
        Arc::clone(&self.played)
    }

    /// One UNI FAN SL-INF 120: a hub ring of 8 and the 12-LED frame strip.
    pub fn fan(id: &str, name: &str) -> Self {
        Self::with_model(id, name, DeviceKind::Fan, Box::new(SlInfFan))
    }

    /// A UNI HUB SL-INF with `fans` fans on each port.
    pub fn hub(id: &str, name: &str, fans: [u8; UniHubSlInf::PORTS]) -> Self {
        Self::with_model(id, name, DeviceKind::Fan, Box::new(UniHubSlInf::new(fans)))
    }

    /// A UNI FAN SL-INF Wireless cluster of `fans` fans (1-4), its receiver module
    /// on the left or, with `right`, on the right.
    /// "Detect connected devices" answers as the wireless driver does: the fans the
    /// receiver hears.
    pub fn wireless_cluster(id: &str, name: &str, fans: u8, right: bool) -> Self {
        let mut d = Self::with_model(id, name, DeviceKind::Fan, Box::new(WirelessCluster { fans, right }));
        d.loops = Some(SimLoops { cycle: Err(None), sent: VecDeque::new() });
        let n = usize::from(fans);
        let mut found = Attached::default();
        found
            .channels
            .push(AttachedChannel::of("Fans", vec![AttachedDevice::new("UNI FAN SL-INF Wireless", Some(44)).times(n)]));
        found.fans.push(AttachedFan::new("Fans", FanFound::Fan).counted(n));
        if right {
            found.notes.push("Its receiver module is on the right of the cluster: the fans count from there.".into());
        }
        d.with_attached(Detection::READS, found)
    }

    /// A Galahad II LCD (standard version, 360), its screen being the demo's
    /// virtual AIO screen.
    pub fn aio(id: &str, name: &str) -> Self {
        let model = GalahadIi {
            lcd: Some(DEMO_AIO_LCD.into()),
            ..Default::default()
        };
        Self::with_model(id, name, DeviceKind::Cooler, Box::new(model))
    }

    /// An LS100 kit with `setup`.
    pub fn ls100(id: &str, name: &str, setup: Ls100Setup) -> Self {
        Self::with_model(id, name, DeviceKind::LedStrip, Box::new(Ls100::new(setup)))
    }

    /// A Dominator Titanium stick.
    pub fn ram(id: &str, name: &str) -> Self {
        Self::with_model(id, name, DeviceKind::Memory, Box::new(DominatorTitanium::default()))
    }

    /// `sticks` Dominator Titanium sticks as one device, as the RAM driver makes them.
    pub fn memory(id: &str, name: &str, sticks: usize) -> Self {
        let kit = MemoryKit::new(
            (1..=sticks)
                .map(|i| KitStick {
                    id: format!("s{i}"),
                    name: format!("Stick {i}"),
                    stick: Stick::Titanium(DominatorTitanium::default()),
                    left: false,
                })
                .collect(),
        );
        Self::with_model(id, name, DeviceKind::Memory, Box::new(kit))
    }

    /// A ROG Astral RTX 5090 whose controller reports these LED groups.
    pub fn gpu(id: &str, name: &str, groups: Vec<usize>) -> Self {
        Self::with_model(id, name, DeviceKind::Gpu, Box::new(Astral5090::new(groups)))
    }

    /// A ROG Crosshair X870E Extreme: four ARGB headers, no LEDs set, its LCD being
    /// the demo's virtual motherboard screen. "Detect connected devices" answers as
    /// the ASUS driver does: the board's own LEDs, and ARGB headers it can't tell
    /// anything about, set up step by step.
    pub fn motherboard(id: &str, name: &str) -> Self {
        let mut board = AuraBoard::new(Some(&X870E_EXTREME_SPEC), 0, 0, 4);
        board.lcd = Some(DEMO_BOARD_LCD.into());
        let d = Self::with_model(id, name, DeviceKind::Motherboard, Box::new(board));
        let onboard: usize = d.zones.iter().filter(|z| z.resizable.is_none()).map(|z| z.led_count).sum();
        let mut found = Attached::default();
        if onboard > 0 {
            found.channels.push(AttachedChannel::of("Onboard LEDs", Vec::new()).with_leds(onboard));
        }
        let headers = d.zones.iter().filter(|z| z.resizable.is_some());
        found.channels.extend(headers.map(|z| AttachedChannel::unknown(z.name.clone())));
        d.with_attached(Detection::BOTH, found)
    }

    /// A Keychron Q6 HE 8K (ANSI) with the likely LED order, which keeps what its keys do.
    pub fn keyboard(id: &str, name: &str) -> Self {
        let mut d = Self::with_model(id, name, DeviceKind::Keyboard, Box::new(Q6He8k::guessed(Layout::Ansi)));
        d.keys = Some(DemoKeys::q6_he_8k());
        d
    }

    /// A ROG Harpe II Extreme Edition 20.
    pub fn mouse(id: &str, name: &str) -> Self {
        let model = HarpeIi {
            mouse: Mouse::ExtremeEdition20,
        };
        let mut d = Self::with_model(id, name, DeviceKind::Mouse, Box::new(model));
        d.settings = Some(Arc::default());
        d
    }

    /// The mouse's own settings, if it is one.
    pub fn mouse_settings(&self) -> Option<Arc<Mutex<MouseSettings>>> {
        self.settings.clone()
    }

    /// Calls `f` with the mouse's settings, if it is a mouse and they have `key`.
    fn with_setting<T>(&self, key: &str, f: impl FnOnce(&mut MouseSettings) -> T) -> Option<T> {
        let mut s = self.settings.as_ref()?.lock().unwrap_or_else(|e| e.into_inner());
        s.has(key).then(|| f(&mut s))
    }

    /// The demo: the user's hardware. A UNI HUB SL-INF with seven SL-INF fans on
    /// three ports, a Galahad II LCD with three stock fans, an LS100 around a 34″
    /// ultrawide (a 450 and a 350 mm strip on each long edge: iCUE's ultrawide preset
    /// puts 900 mm on an edge that is 797 mm long), two Dominator Titanium sticks (one
    /// device, as the RAM driver makes them), a ROG
    /// Astral RTX 5090 (its LED count is a placeholder: the real card reports it),
    /// a ROG Crosshair X870E Extreme, a Keychron Q6 HE 8K, a ROG Harpe II Extreme
    /// Edition 20 and a cluster of three SL-INF Wireless fans. The hub's ports with
    /// fans, the AIO's pump and fans and the wireless cluster are simulated fan
    /// channels, like the real drivers'.
    pub fn demo_set() -> Vec<VirtualDevice> {
        let ultrawide = Monitor {
            diagonal_in: 34.0,
            aspect: [43, 18],
        };
        let strip = |length_mm, edge| Strip { length_mm, edge: Some(edge), monitor: 0 };
        let around = Channel {
            mode: Mode::Strips,
            strips: vec![
                strip(250, Edge::Left),
                strip(450, Edge::Top),
                strip(350, Edge::Top),
                strip(250, Edge::Right),
                strip(450, Edge::Bottom),
                strip(350, Edge::Bottom),
            ],
            ..Channel::new(Mode::Strips, ultrawide)
        };
        let ls100 = Ls100Setup {
            channels: vec![around, Channel::new(Mode::None, ultrawide)],
            ..Default::default()
        };
        // The sleep choices are the real drivers' (the hub has nine more effects).
        let own = || SleepLighting::off_and_dim().with_effect("own", "Its own lighting");
        vec![
            Self::hub("hub", "UNI HUB SL-INF", [3, 3, 1, 0]).with_fans_that_stop().with_sleep_lighting(
                SleepLighting::off_and_dim()
                    .with_effect("rainbow", "Rainbow")
                    .with_effect("breathing-rainbow", "Breathing rainbow")
                    .with_effect("colour-cycle", "Colour cycle"),
            ),
            Self::aio("aio", "Galahad II LCD")
                .with_sleep_lighting(SleepLighting::none(sleep::NOTE_SAVES_EVERY_COMMAND)),
            Self::ls100("ls100", "LS100 Smart Lighting Kit", ls100)
                .with_sleep_lighting(SleepLighting::none(sleep::NOTE_FALLS_BACK)),
            Self::memory("ram1", "Dominator Titanium DDR5", 2)
                .with_sleep_lighting(SleepLighting::off_and_dim().with_note(sleep::NOTE_OWN_EFFECTS_NEED_FLASH)),
            Self::gpu("gpu", "ROG Astral GeForce RTX 5090 OC", vec![24]),
            Self::motherboard("motherboard", "ROG Crosshair X870E Extreme").with_sleep_lighting(
                SleepLighting::off_and_dim()
                    .with_effect("rainbow", "Rainbow")
                    .with_effect("colour-cycle", "Colour cycle"),
            ),
            Self::keyboard("keyboard", "Q6 HE 8K").with_sleep_lighting(own()),
            Self::mouse("mouse", "ROG Harpe II Extreme Edition 20").with_sleep_lighting(own()),
            Self::wireless_cluster("wireless", "SL-INF Wireless · 3 fans", 3, false)
                .with_sleep_lighting(SleepLighting::off_and_dim().with_note(sleep::NOTE_RADIO)),
            Self::new("lamp", "Demo lamp", DeviceKind::Other, vec![ZoneInfo::new("Lamp", 8, ZoneLayout::Linear)])
                .only_still(Duration::from_secs(2))
                .with_own_effects(vec![
                    OwnEffect::new("Breathing", OwnKind::Breathing, 2),
                    OwnEffect::new("Colour cycle", OwnKind::Cycle, 0),
                    OwnEffect::new("Rainbow wave", OwnKind::RainbowWave, 0),
                ]),
        ]
    }
}

impl Device for VirtualDevice {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    /// The demo's mouse is a wireless one.
    fn battery(&self) -> Option<crate::device::Battery> {
        (self.info.kind == DeviceKind::Mouse).then_some(crate::device::Battery { percent: 58, charging: false })
    }

    fn capabilities(&self) -> Capabilities {
        if let Some(min_interval) = self.still {
            return Capabilities::still(min_interval);
        }
        if self.loops.is_some() {
            return Capabilities::live(WIRELESS_FEED_FPS);
        }
        Capabilities::live(60.0)
    }

    /// As the real drivers: none for wireless fans and the AIO, seldom for the
    /// memory and graphics cards (on the SMBus).
    fn resend(&self) -> Resend {
        if self.loops.is_some() || self.info.kind == DeviceKind::Cooler {
            Resend::NEVER
        } else if matches!(self.info.kind, DeviceKind::Memory | DeviceKind::Gpu) {
            Resend::SLOW
        } else {
            Resend::DEFAULT
        }
    }

    fn plays_cycles(&self) -> bool {
        self.loops.is_some()
    }

    fn offer_cycle(&mut self, cycle: Result<LightCycle, String>) -> DeviceResult<()> {
        if let Some(l) = &mut self.loops {
            l.cycle = match cycle {
                Ok(c) => {
                    let period_s = c.period.as_secs_f32();
                    let frames = c.frames.len();
                    Ok(Playback::Loop { frames, period_s, fps: frames as f32 / period_s.max(0.001), seamless: !c.exact })
                }
                Err(reason) => Err(Some(reason)),
            };
        }
        Ok(())
    }

    fn playback(&self) -> Option<Playback> {
        let l = self.loops.as_ref()?;
        Some(match &l.cycle {
            Ok(p) => p.clone(),
            Err(reason) => {
                let now = Instant::now();
                let sent = l.sent.iter().filter(|t| now.duration_since(**t) <= RATE_WINDOW).count();
                Playback::Live {
                    fps: sent as f32 / RATE_WINDOW.as_secs_f32(),
                    max_fps: WIRELESS_LIVE_FPS,
                    reason: reason.clone(),
                }
            }
        })
    }

    /// The LED count only says how many colours go out: nothing is written for it.
    fn lend_ports(&self) -> Result<usize, String> {
        Ok(usize::MAX)
    }

    fn set_zone_size(&mut self, zone: usize, led_count: usize) -> DeviceResult<()> {
        if let Some(model) = &mut self.model {
            model.resize(zone, led_count)?;
            self.rebuild();
            return Ok(());
        }
        let z = self
            .zones
            .get_mut(zone)
            .ok_or_else(|| DeviceError::Unsupported(format!("no zone {zone}")))?;
        match z.resizable {
            Some([min, max]) if (min..=max).contains(&led_count) => {
                z.led_count = led_count;
                Ok(())
            }
            Some([min, max]) => Err(DeviceError::Unsupported(format!(
                "LED count must be {min}..={max}"
            ))),
            None => Err(DeviceError::Unsupported("zone is not resizable".into())),
        }
    }

    fn start(&mut self) -> DeviceResult<()> {
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        if colors.len() != self.total_leds() {
            return Err(DeviceError::Protocol(format!(
                "expected {} colours, got {}",
                self.total_leds(),
                colors.len()
            )));
        }
        let mut last = self
            .last
            .lock()
            .map_err(|_| DeviceError::Io("frame lock poisoned".into()))?;
        if let Some(l) = &mut self.loops
            && l.cycle.is_err()
            && last.as_slice() != colors
        {
            // A wireless cluster takes a live upload every 200 ms at most.
            let now = Instant::now();
            if l.sent.back().is_none_or(|t| now.duration_since(*t).as_secs_f32() >= 1.0 / WIRELESS_LIVE_FPS) {
                l.sent.push_back(now);
            }
            while l.sent.front().is_some_and(|t| now.duration_since(*t) > RATE_WINDOW) {
                l.sent.pop_front();
            }
        }
        last.clear();
        last.extend_from_slice(colors);
        drop(last);
        self.show_own(None)
    }

    fn own_effects(&self) -> Vec<OwnEffect> {
        self.own.clone()
    }

    fn play_own(&mut self, play: &OwnPlay) -> DeviceResult<()> {
        if !self.own.iter().any(|e| e.id == play.id) {
            return Err(DeviceError::Unsupported(format!("no effect {} of its own", play.id)));
        }
        if let Ok(mut last) = self.last.lock() {
            last.clear();
        }
        self.show_own(Some(play.clone()))
    }

    fn options(&self) -> Vec<DeviceOption> {
        let mut list = self.model.as_ref().map(|m| m.options()).unwrap_or_default();
        if let Some(s) = &self.settings {
            list.extend(s.lock().unwrap_or_else(|e| e.into_inner()).options());
        }
        list
    }

    fn set_option_for_now(&mut self, key: &str, value: &Value) -> DeviceResult<()> {
        self.with_setting(key, |s| s.set(key, value, false))
            .unwrap_or_else(|| Err(DeviceError::Unsupported(format!("{key} can't be set for now"))))
    }

    fn refresh(&mut self) -> DeviceResult<()> {
        if let Some(s) = &self.settings {
            s.lock().unwrap_or_else(|e| e.into_inner()).read();
        }
        Ok(())
    }

    fn set_option(&mut self, key: &str, value: &Value) -> DeviceResult<()> {
        if let Some(done) = self.with_setting(key, |s| s.set(key, value, true)) {
            return done;
        }
        let model = self
            .model
            .as_mut()
            .ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?;
        model.set_option(key, value)?;
        self.rebuild();
        Ok(())
    }

    fn drawing(&self) -> Option<Drawing> {
        self.drawing.clone()
    }

    fn setup(&self) -> Option<Setup> {
        self.model.as_ref().and_then(|m| m.setup())
    }

    fn set_setup(&mut self, value: &Value) -> DeviceResult<()> {
        let model = self
            .model
            .as_mut()
            .ok_or_else(|| DeviceError::Unsupported("this device has no setup".into()))?;
        model.set_setup(value)?;
        self.rebuild();
        Ok(())
    }

    /// Its simulated fans take a duty at once and keep it after a release, so the
    /// emergency service rescues them with one set.
    fn fan_channels(&self) -> Vec<FanChannel> {
        self.fans.iter().map(|f| f.channel.clone().rescued_by_one_set()).collect()
    }

    fn set_fan(&mut self, channel: &str, set: FanSet) -> DeviceResult<()> {
        let fan = self
            .fans
            .iter_mut()
            .find(|f| f.channel.id == channel)
            .ok_or_else(|| DeviceError::Unsupported(format!("no fan channel {channel}")))?;
        fan.advance(Instant::now());
        match set {
            FanSet::Duty(d) => fan.set = Some(fan.channel.clamp(d)),
            FanSet::Hardware => fan.set = None,
            // Like a hub that keeps the last duty, it runs on at the exit speed (handed
            // back, the simulated motherboard runs it already).
            FanSet::Release => {}
        }
        Ok(())
    }

    fn fan_readings(&mut self) -> Vec<FanReading> {
        let now = Instant::now();
        self.fans
            .iter_mut()
            .map(|f| {
                f.advance(now);
                // Like a real tachometer, the speed is there whatever drives the fan;
                // the duty only when Candela set it.
                let duty = f.set.map(|_| f.duty());
                FanReading::new(f.channel.id.clone(), Some(f.rpm.round() as u32), duty)
            })
            .collect()
    }

    fn sleep_lighting(&self) -> SleepLighting {
        self.sleep.clone()
    }

    fn keeps_keys(&mut self) -> Option<Box<dyn KeepsKeys + '_>> {
        self.keys.as_mut().map(|k| Box::new(k) as Box<dyn KeepsKeys + '_>)
    }

    fn detection(&self) -> Detection {
        self.attached.as_ref().map_or(Detection::NONE, |(d, _)| *d)
    }

    fn detect_attached(&mut self) -> DeviceResult<Attached> {
        match &self.attached {
            Some((d, report)) if d.reads => Ok(report.clone()),
            _ => Err(DeviceError::Unsupported("it can't tell what is plugged into it".into())),
        }
    }

    fn show_sleep(&mut self, show: &SleepShow<'_>) -> DeviceResult<()> {
        match *show {
            // It "plays" its own effect: frames stay as they were.
            SleepShow::Effect(id) if self.sleep.effect(id).is_some() => Ok(()),
            _ => sleep::show_as_frames(self, show),
        }
    }

    fn store_sleep_effect(&mut self, id: &str) -> DeviceResult<()> {
        match self.sleep.effect(id) {
            Some(e) if e.stored => Ok(()),
            _ => Err(DeviceError::Unsupported(format!("no stored effect {id}"))),
        }
    }

    fn stop(&mut self) -> DeviceResult<()> {
        // Like wireless fans, it forgets its loop.
        if let Some(l) = &mut self.loops {
            l.cycle = Err(None);
            l.sent.clear();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::device_space_points;
    use serde_json::json;

    fn find<'a>(set: &'a mut [VirtualDevice], id: &str) -> &'a mut VirtualDevice {
        set.iter_mut().find(|d| d.info().id == id).unwrap()
    }

    #[test]
    fn the_demo_wireless_fans_play_cycles_like_the_real_ones() {
        let mut w = VirtualDevice::wireless_cluster("w", "W", 3, false);
        assert!(w.plays_cycles() && !VirtualDevice::fan("f", "F").plays_cycles());
        assert_eq!(w.capabilities().output.max_fps(), Some(20.0));
        assert_eq!(w.playback(), Some(Playback::Live { fps: 0.0, max_fps: 5.0, reason: None }));
        let cycle = LightCycle { frames: vec![vec![Rgb::new(1, 1, 1); 132]; 40], period: Duration::from_secs(2), start: Instant::now(), exact: true, lap: None, unfaded: Vec::new(), shortest: Vec::new() };
        w.offer_cycle(Ok(cycle.clone())).unwrap();
        assert_eq!(w.playback(), Some(Playback::Loop { frames: 40, period_s: 2.0, fps: 20.0, seamless: false }));
        // Stopped (paused, asleep), it forgets its loop, like the real ones.
        w.stop().unwrap();
        w.start().unwrap();
        assert_eq!(w.playback(), Some(Playback::Live { fps: 0.0, max_fps: 5.0, reason: None }));
        w.offer_cycle(Ok(cycle)).unwrap();
        w.offer_cycle(Err("why".into())).unwrap();
        // Live: changes count, at most five a second.
        for k in 0..4u8 {
            w.write_frame(&vec![Rgb::new(k, 0, 0); 132]).unwrap();
        }
        assert_eq!(w.playback(), Some(Playback::Live { fps: 1.0 / 3.0, max_fps: 5.0, reason: Some("why".into()) }));
        assert_eq!(VirtualDevice::fan("f", "F").playback(), None);
    }

    #[test]
    fn the_demo_answers_detect_connected_devices_as_the_real_drivers_do() {
        let mut set = VirtualDevice::demo_set();
        // The board: ARGB headers it can't tell anything about, set up step by step.
        let board = find(&mut set, "virtual:motherboard");
        assert_eq!(board.detection(), Detection::BOTH);
        let found = board.detect_attached().unwrap();
        let headers: Vec<&str> =
            board.zones().iter().filter(|z| z.resizable.is_some()).map(|z| z.name.as_str()).collect();
        assert_eq!(headers.len(), 4);
        let unknown: Vec<&str> = found.channels.iter().filter(|c| c.unknown).map(|c| c.name.as_str()).collect();
        assert_eq!(unknown, headers);
        // The wireless cluster: the three fans the receiver hears.
        let wireless = find(&mut set, "virtual:wireless");
        assert_eq!(wireless.detection(), Detection::READS);
        let found = wireless.detect_attached().unwrap();
        assert_eq!(found.channels.len(), 1);
        assert_eq!(found.channels[0].leds, Some(wireless.total_leds()));
        assert_eq!(found.fans[0].count, Some(3));
        // The rest can't tell.
        let hub = find(&mut set, "virtual:hub");
        assert_eq!(hub.detection(), Detection::NONE);
        assert!(hub.detect_attached().is_err());
    }

    #[test]
    fn records_frames_and_checks_length() {
        let mut d = VirtualDevice::fan("t", "test");
        let last = d.last_frame();
        assert!(d.write_frame(&[Rgb::WHITE; 3]).is_err());
        d.write_frame(&[Rgb::WHITE; 20]).unwrap();
        assert_eq!(last.lock().unwrap().len(), 20);
        assert_eq!(d.info().product.as_deref(), Some("lianli.sl_inf_120"));
    }

    #[test]
    fn it_shows_a_frame_or_an_effect_of_its_own() {
        let mut lamp = VirtualDevice::demo_set().pop().unwrap();
        let (frame, playing) = (lamp.last_frame(), lamp.playing());
        let play = |id: &str| OwnPlay { id: id.into(), colours: vec![Rgb::WHITE], round: 4.0, reverse: false, brightness: 1.0 };
        lamp.write_frame(&[Rgb::WHITE; 8]).unwrap();
        lamp.play_own(&play("breathing")).unwrap();
        assert!(frame.lock().unwrap().is_empty());
        assert_eq!(*playing.lock().unwrap(), Some(play("breathing")));
        assert!(lamp.play_own(&play("fire")).is_err());
        lamp.write_frame(&[Rgb::WHITE; 8]).unwrap();
        assert_eq!((frame.lock().unwrap().len(), playing.lock().unwrap().is_none()), (8, true));
    }

    #[test]
    fn the_demo_is_the_users_hardware() {
        let mut set = VirtualDevice::demo_set();
        // And a lamp that only takes lighting that stands still.
        let lamp = set.pop().unwrap();
        assert_eq!(lamp.info().id, "virtual:lamp");
        assert!(lamp.capabilities().output.still().is_some());
        assert_eq!(lamp.own_effects().len(), 3);
        let ids: Vec<&str> = set.iter().map(|d| d.info().id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "virtual:hub",
                "virtual:aio",
                "virtual:ls100",
                "virtual:ram1",
                "virtual:gpu",
                "virtual:motherboard",
                "virtual:keyboard",
                "virtual:mouse",
                "virtual:wireless"
            ]
        );
        let leds: Vec<usize> = set.iter().map(|d| d.total_leds()).collect();
        assert_eq!(leds, [140, 36, 126, 22, 24, 0, 108, 1, 132]);
        for d in &set {
            let drawing = d.drawing().expect("every demo device has a drawing");
            assert!(drawing.exact, "{}", d.info().id);
            assert_eq!(d.info().product.as_deref(), Some(drawing.product.id.as_str()));
            assert_eq!(drawing.leds.len(), d.total_leds());
            // The drawing and the engine agree on every LED.
            let [w, h] = drawing.size_mm;
            for (p, l) in device_space_points(0, d.zones()).iter().zip(&drawing.leds) {
                assert!((p.x * w - l.x).abs() < 0.05 && (p.y * h - l.y).abs() < 0.05, "{}", d.info().id);
            }
            assert!(d.zones().iter().all(|z| z.rect.is_some() && matches!(z.layout, ZoneLayout::Points { .. })));
        }
        let aio = &set[1];
        assert_eq!(aio.info().kind, DeviceKind::Cooler);
        assert_eq!(aio.info().vendor, "Lian Li");
        let screen = aio.drawing().unwrap().screen.unwrap();
        assert_eq!(screen.lcd.as_deref(), Some("virtual_lcd:aio"));
        let board = set[5].drawing().unwrap();
        assert_eq!(board.screen.unwrap().lcd.as_deref(), Some("virtual_lcd:motherboard"));
        let ls100 = set[2].setup().unwrap();
        assert_eq!(ls100.kind, "monitor_backlight");
        assert_eq!(ls100.value["channels"][0]["mode"], "strips");
        assert_eq!(ls100.value["channels"][0]["strips"].as_array().map(Vec::len), Some(6));
        assert_eq!(ls100.warnings, Vec::<String>::new(), "the demo starts without a mistake");
    }

    #[test]
    fn resizing_options_and_setup_go_through_the_model() {
        let mut set = VirtualDevice::demo_set();
        let aio = find(&mut set, "virtual:aio");
        assert!(aio.set_zone_size(0, 16).is_err(), "the pump head is fixed");
        aio.set_zone_size(1, 16).unwrap();
        assert_eq!(aio.zones()[1].led_count, 16);
        assert_eq!(aio.drawing().unwrap().size_mm[0], 280.0, "two 140 mm fans now");
        assert!(aio.set_zone_size(1, 51).is_err());
        aio.set_option("variant", &json!("SL-INF (fans on a UNI HUB SL-INF)")).unwrap();
        assert_eq!(aio.zones().len(), 1);
        assert_eq!(aio.options()[0].value, json!("SL-INF (fans on a UNI HUB SL-INF)"));

        let hub = find(&mut set, "virtual:hub");
        hub.set_option("fans_4", &json!(2)).unwrap();
        assert_eq!(hub.total_leds(), 180);
        assert_eq!(hub.zones()[7].name, "Port 4 · Fan 1");
        assert!(hub.set_option("led_limit", &json!(1)).is_err());

        let ls100 = find(&mut set, "virtual:ls100");
        ls100
            .set_setup(&json!({ "channels": [ { "mode": "single", "direction": "clockwise" } ] }))
            .unwrap();
        assert_eq!(ls100.total_leds(), 84);
        assert!(ls100.set_setup(&json!({ "channels": [ { "mode": "dual", "direction": "clockwise" },
            { "mode": "single", "direction": "clockwise" } ] })).is_err());
        assert_eq!(ls100.total_leds(), 84, "a rejected setup changes nothing");

        let board = find(&mut set, "virtual:motherboard");
        board.set_zone_size(2, 40).unwrap();
        assert_eq!(board.total_leds(), 40);
        assert!(board.set_zone_size(2, 121).is_err());

        let ram = find(&mut set, "virtual:ram1");
        let sticks: Vec<&str> = ram.zones().iter().map(|z| z.name.as_str()).collect();
        assert_eq!(sticks, ["Stick 1", "Stick 2"], "one device, a zone per stick");
        // Its slots: the two sticks in A2 and B2, until the setup swaps them.
        assert_eq!(ram.setup().unwrap().kind, "memory_slots");
        ram.set_setup(&json!({ "sticks": { "s1": 4, "s2": 1 } })).unwrap();
        let sticks: Vec<&str> = ram.zones().iter().map(|z| z.name.as_str()).collect();
        assert_eq!(sticks, ["Stick 2", "Stick 1"], "zones follow the slots");
        assert!(ram.set_setup(&json!({ "sticks": { "s1": 1, "s2": 1 } })).is_err());

        let mut plain = VirtualDevice::new(
            "strip",
            "Strip",
            DeviceKind::LedStrip,
            vec![ZoneInfo::new("Strip", 40, ZoneLayout::Linear).resizable(1, 300)],
        );
        plain.set_zone_size(0, 120).unwrap();
        assert_eq!(plain.total_leds(), 120);
        assert!(plain.set_zone_size(0, 0).is_err());
        assert!(plain.drawing().is_none() && plain.options().is_empty());
        assert!(plain.set_option("x", &json!(1)).is_err());
    }

    #[test]
    fn the_demo_devices_offer_their_drivers_sleep_lighting() {
        let mut set = VirtualDevice::demo_set();
        let hub = find(&mut set, "virtual:hub").sleep_lighting();
        assert!(hub.off_and_dim && hub.effect("breathing-rainbow").is_some_and(|e| !e.stored));
        let aio = find(&mut set, "virtual:aio").sleep_lighting();
        assert!(!aio.any() && aio.note.is_some(), "nothing to choose, and why");
        let keyboard = find(&mut set, "virtual:keyboard");
        keyboard.show_sleep(&SleepShow::Effect("own")).unwrap();
        assert!(keyboard.show_sleep(&SleepShow::Effect("rainbow")).is_err());
        assert!(keyboard.store_sleep_effect("own").is_err(), "played from its memory, not stored");
        let gpu = find(&mut set, "virtual:gpu").sleep_lighting();
        assert_eq!(gpu, SleepLighting::off_and_dim());
    }

    fn channel_ids(d: &VirtualDevice) -> Vec<String> {
        d.fan_channels().into_iter().map(|c| c.id).collect()
    }

    /// As the emergency service rescues them (opened, never started): one set takes,
    /// the release after it keeps it, and the channels say so.
    #[test]
    fn one_set_rescues_the_demos_fans() {
        let mut set = VirtualDevice::demo_set();
        let aio = find(&mut set, "virtual:aio");
        assert!(aio.fan_channels().iter().all(|c| c.rescued_by == crate::fan::RescueBy::OneSet));
        let sets = [("pump", FanSet::Duty(100.0)), ("fans", FanSet::Hardware)].map(|(c, s)| (c.to_string(), s));
        let done = aio.rescue_fans(&sets);
        assert!(done.iter().all(|(_, r)| r.is_ok()), "{done:?}");
        let after = aio.fan_readings();
        assert_eq!(after[0].duty, Some(100.0), "the pump stays at full speed after the release");
        assert_eq!(after[1].duty, None, "the fans are the simulated motherboard's");
        // An exit speed stays after the release too.
        aio.set_fan("pump", FanSet::Duty(70.0)).unwrap();
        aio.set_fan("pump", FanSet::Release).unwrap();
        assert_eq!(aio.fan_readings()[0].duty, Some(70.0));
    }

    #[test]
    fn the_demo_hub_and_aio_have_their_fan_channels() {
        let mut set = VirtualDevice::demo_set();
        let with_fans: Vec<&str> = set
            .iter()
            .filter(|d| !d.fan_channels().is_empty())
            .map(|d| d.info().id.as_str())
            .collect();
        assert_eq!(with_fans, ["virtual:hub", "virtual:aio", "virtual:wireless"]);
        let hub = find(&mut set, "virtual:hub");
        let ch = hub.fan_channels();
        let ports: Vec<(&str, &str, u8)> = ch.iter().map(|c| (c.id.as_str(), c.name.as_str(), c.fans)).collect();
        assert_eq!(ports, [("port1", "Port 1", 3), ("port2", "Port 2", 3), ("port3", "Port 3", 1)]);
        assert!(ch.iter().all(|c| (c.min_duty, c.can_stop, c.has_rpm) == (0.0, true, true)));
        // A port's fans are set in its options; its channel follows, keeping its speed.
        hub.set_fan("port1", FanSet::Duty(80.0)).unwrap();
        hub.set_option("fans_4", &json!(2)).unwrap();
        hub.set_option("fans_1", &json!(4)).unwrap();
        assert_eq!(channel_ids(hub), ["port1", "port2", "port3", "port4"]);
        assert_eq!(hub.fan_channels()[0].fans, 4);
        assert_eq!(hub.fan_readings()[0].duty, Some(80.0));
        hub.set_option("fans_3", &json!(0)).unwrap();
        assert_eq!(channel_ids(hub), ["port1", "port2", "port4"]);

        let aio = find(&mut set, "virtual:aio");
        let ch = aio.fan_channels();
        assert_eq!((ch[0].id.as_str(), ch[0].kind, ch[0].floor), ("pump", FanKind::Pump, Some(50.0)));
        assert_eq!((ch[1].id.as_str(), ch[1].fans), ("fans", 3));
        // The SL-INF version's fans run off the hub: only the pump is left.
        aio.set_option("variant", &json!("SL-INF (fans on a UNI HUB SL-INF)")).unwrap();
        assert_eq!(channel_ids(aio), ["pump"]);
        assert!(aio.set_fan("fans", FanSet::Duty(50.0)).is_err());
        // Other devices have none.
        assert!(VirtualDevice::fan("x", "x").fan_channels().is_empty());

        // The wireless cluster: one channel, L-Connect's 11 % minimum.
        let wireless = find(&mut set, "virtual:wireless");
        let ch = wireless.fan_channels();
        assert_eq!((ch[0].id.as_str(), ch[0].fans, ch[0].min_duty, ch[0].can_stop), ("fans", 3, 11.0, false));
        wireless.set_fan("fans", FanSet::Duty(0.0)).unwrap();
        assert_eq!(wireless.fan_readings()[0].duty, Some(11.0));
        assert_eq!(wireless.zones().iter().map(|z| z.led_count).collect::<Vec<_>>(), [44, 44, 44]);
        assert_eq!(
            wireless.drawing().unwrap().product.variant.as_deref(),
            Some("3 fans · receiver on the left")
        );
        let mirrored = VirtualDevice::wireless_cluster("w", "W", 2, true);
        assert_eq!(mirrored.total_leds(), 88);
        assert_eq!(mirrored.info().product.as_deref(), Some("lianli.sl_inf_wireless_120"));
    }

    /// The demo hub's fans stop and start as real ones do, not at one same duty.
    #[test]
    fn the_demo_hubs_fans_stop_below_22_percent_and_start_at_30() {
        let mut set = VirtualDevice::demo_set();
        let hub = find(&mut set, "virtual:hub");
        hub.set_fan("port1", FanSet::Duty(40.0)).unwrap();
        let mut t = hub.fans[0].at.unwrap();
        let mut at = |duty: f32| {
            let fan = &mut hub.fans[0];
            fan.set = Some(duty);
            // (It takes note of the new duty, then has 10 s to get there.)
            for _ in 0..10 {
                t += std::time::Duration::from_secs(1);
                fan.advance(t);
            }
            fan.rpm.round() as u32
        };
        assert!((2090..=2100).contains(&at(100.0)));
        assert!((460..470).contains(&at(22.0)), "still turns");
        assert_eq!(at(21.0), 0);
        assert_eq!(at(29.0), 0, "turning down it still turned here, from standstill it doesn't");
        assert!((620..635).contains(&at(30.0)));
        assert_eq!(at(0.0), 0);
        // A port whose number of fans changes keeps its kind of fans.
        hub.set_option("fans_1", &json!(4)).unwrap();
        assert!(hub.fan_channels()[0].can_stop);
    }

    #[test]
    fn simulated_speed_follows_the_duty_with_a_lag() {
        let mut d = VirtualDevice::hub("t", "test", [1, 0, 0, 0]);
        let r = d.fan_readings();
        // Before Candela sets it, the "motherboard" runs it at 40 %: no duty reported.
        assert_eq!(r[0].duty, None);
        let idle = r[0].rpm.unwrap();
        assert!((800..1000).contains(&idle), "{idle}");
        d.set_fan("port1", FanSet::Duty(100.0)).unwrap();
        let fan = &mut d.fans[0];
        let t0 = fan.at.unwrap();
        fan.advance(t0 + std::time::Duration::from_millis(500));
        let half_second = fan.rpm;
        assert!(half_second > idle as f32 && half_second < 1500.0, "lags: {half_second}");
        fan.advance(t0 + std::time::Duration::from_secs(10));
        assert!((fan.rpm - 2100.0).abs() < 5.0, "settles: {}", fan.rpm);
        assert_eq!(d.fan_readings()[0].duty, Some(100.0));
        // Below the minimum it runs at the minimum; a pump never below its floor.
        d.set_fan("port1", FanSet::Duty(0.0)).unwrap();
        assert_eq!(d.fan_readings()[0].duty, Some(10.0));
        let mut aio = VirtualDevice::aio("a", "A");
        aio.set_fan("pump", FanSet::Duty(20.0)).unwrap();
        assert_eq!(aio.fan_readings()[0].duty, Some(50.0));
        aio.set_fan("pump", FanSet::Hardware).unwrap();
        assert_eq!(aio.fan_readings()[0].duty, None);
        assert!(aio.set_fan("nope", FanSet::Duty(50.0)).is_err());
        // Without a model, channels can be given.
        let plain = VirtualDevice::new("p", "P", DeviceKind::Fan, Vec::new())
            .with_fan_channels(vec![FanChannel::fan("fan", "Fan", 1)]);
        assert_eq!(channel_ids(&plain), ["fan"]);
    }
}
