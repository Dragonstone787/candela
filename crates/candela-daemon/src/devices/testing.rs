//! Devices and helpers for tests in this crate.

use super::*;
use candela_core::heard::{HeardKey, Hearing};
use candela_core::{DeviceError, DeviceResult, Resend, ZoneLayout};
use candela_drivers::hid_util::Dead;
use serde_json::json;
use std::sync::mpsc;

/// A hub whose number of fans is a driver option.
pub struct Hub {
    info: DeviceInfo,
    zones: Vec<ZoneInfo>,
    /// A setting the hub keeps itself, as last read (`None` until read).
    dpi: Option<f64>,
    /// The hub's own memory of it.
    stored_dpi: Arc<Mutex<f64>>,
    /// It reports its setting and battery by itself, without a refresh.
    pub reads_itself: Arc<AtomicBool>,
}

impl Hub {
    pub fn new() -> Self {
        let mut hub = Self {
            info: VirtualDevice::fan("test_hub", "Hub").info().clone(),
            zones: Vec::new(),
            dpi: None,
            stored_dpi: Arc::new(Mutex::new(5.0)),
            reads_itself: Arc::default(),
        };
        hub.set_fans(1);
        hub
    }

    fn set_fans(&mut self, n: usize) {
        self.zones = (0..n)
            .map(|i| ZoneInfo::new(format!("Fan {i}"), 8, ZoneLayout::Ring))
            .collect();
    }

    fn known_dpi(&self) -> Option<f64> {
        let read = self.reads_itself.load(Ordering::SeqCst);
        self.dpi.or_else(|| read.then(|| *self.stored_dpi.lock().unwrap()))
    }

    fn fans_option(&self) -> DeviceOption {
        let n = self.zones.len() as f64;
        DeviceOption::number("fans", "Fans", "", (1.0, 4.0, 1.0), "", n, 1.0)
    }
}

impl Device for Hub {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }
    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities::live(60.0)
    }
    fn options(&self) -> Vec<DeviceOption> {
        let dpi = DeviceOption::number("dpi", "DPI", "", (1.0, 10.0, 1.0), "", 0.0, 5.0)
            .on_device(self.known_dpi().map(|s| json!(s)));
        vec![self.fans_option(), dpi]
    }
    /// With four fans nothing holds without Candela.
    fn sleep_lighting(&self) -> candela_core::SleepLighting {
        match self.zones.len() {
            4 => candela_core::SleepLighting::none("four fans"),
            _ => candela_core::SleepLighting::off_and_dim(),
        }
    }
    fn refresh(&mut self) -> DeviceResult<()> {
        self.dpi = Some(*self.stored_dpi.lock().unwrap());
        Ok(())
    }
    /// Known once read, like the DPI.
    fn battery(&self) -> Option<Battery> {
        self.known_dpi().map(|_| Battery {
            percent: 64,
            charging: true,
        })
    }
    fn set_option(&mut self, key: &str, value: &Value) -> DeviceResult<()> {
        if key == "dpi" {
            let v = value
                .as_f64()
                .ok_or_else(|| DeviceError::Unsupported("dpi".into()))?;
            *self.stored_dpi.lock().unwrap() = v;
            self.dpi = Some(v);
            return Ok(());
        }
        if key != "fans" {
            return Err(DeviceError::Unsupported(format!("no option {key}")));
        }
        let v = self.fans_option().check(value)?;
        self.set_fans(v.as_f64().unwrap_or(1.0) as usize);
        Ok(())
    }
    fn start(&mut self) -> DeviceResult<()> {
        Ok(())
    }
    fn write_frame(&mut self, _colors: &[Rgb]) -> DeviceResult<()> {
        Ok(())
    }
    fn stop(&mut self) -> DeviceResult<()> {
        Ok(())
    }
}

/// A headset by "Maker" with a setting it forgets at power-off (`sidetone`) and
/// one it keeps itself (`auto_off`), both in [`OPTION_GROUP_AUDIO`]. While `away`
/// (switched off, out of range) it takes neither.
pub struct Headset {
    info: DeviceInfo,
    pub away: Arc<AtomicBool>,
    /// What it was sent, in order.
    pub sent: Arc<Mutex<Vec<(String, Value)>>>,
    /// A sidetone set on the headset itself, read with the next refresh.
    pub turned: Arc<Mutex<Option<f64>>>,
    sidetone: f64,
    /// Its light's level, a lighting setting it forgets at power-off, if it has one.
    light: Option<f64>,
}

impl Headset {
    pub fn new() -> Self {
        let mut info = VirtualDevice::fan("test_headset", "Headset").info().clone();
        info.vendor = "Maker".into();
        Self {
            info,
            away: Arc::default(),
            sent: Arc::default(),
            turned: Arc::default(),
            sidetone: 0.0,
            light: None,
        }
    }

    /// One with a light (`light`, in [`candela_core::OPTION_GROUP_LIGHTING`]), as
    /// `driver` opened it, by `vendor`, under `id`.
    pub fn with_light(id: &str, driver: &str, vendor: &str) -> Self {
        let mut headset = Self::new();
        headset.info.id = id.into();
        headset.info.driver = driver.into();
        headset.info.vendor = vendor.into();
        headset.light = Some(20.0);
        headset
    }
}

impl Device for Headset {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }
    fn zones(&self) -> &[ZoneInfo] {
        &[]
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities::live(10.0)
    }
    fn options(&self) -> Vec<DeviceOption> {
        let sidetone = DeviceOption::number("sidetone", "Sidetone", "", (0.0, 100.0, 1.0), "%", self.sidetone, 0.0)
            .in_group(OPTION_GROUP_AUDIO);
        let auto_off = DeviceOption::number("auto_off", "Auto-off", "", (0.0, 60.0, 1.0), "min", 0.0, 10.0)
            .in_group(OPTION_GROUP_AUDIO)
            .on_device(Some(json!(10.0)));
        let light = self.light.map(|level| {
            DeviceOption::number("light", "Light", "", (0.0, 100.0, 1.0), "%", level, 20.0)
                .in_group(candela_core::OPTION_GROUP_LIGHTING)
        });
        [sidetone, auto_off].into_iter().chain(light).collect()
    }
    fn refresh(&mut self) -> DeviceResult<()> {
        if let Some(v) = self.turned.lock().unwrap().take() {
            self.sidetone = v;
        }
        Ok(())
    }
    fn set_option(&mut self, key: &str, value: &Value) -> DeviceResult<()> {
        if self.away.load(Ordering::SeqCst) {
            return Err(DeviceError::Io("the headset is off or out of range: Candela sends this when it is back".into()));
        }
        self.sent.lock().unwrap().push((key.to_string(), value.clone()));
        if key == "sidetone" {
            self.sidetone = value.as_f64().unwrap_or(0.0);
        }
        if key == "light" && self.light.is_some() {
            self.light = value.as_f64();
        }
        Ok(())
    }
    fn start(&mut self) -> DeviceResult<()> {
        Ok(())
    }
    fn write_frame(&mut self, _colors: &[Rgb]) -> DeviceResult<()> {
        Ok(())
    }
    fn stop(&mut self) -> DeviceResult<()> {
        Ok(())
    }
}

/// The keys that a keyboard tells of itself ([`HearsKeys`]), pressed by a test.
#[derive(Debug)]
pub struct OwnKeys {
    keys: Vec<HeardKey>,
    presses: Mutex<mpsc::Receiver<(HeardKey, bool)>>,
    /// How many have it open.
    pub open: AtomicU32,
    /// It can't be read.
    pub broken: AtomicBool,
}

impl OwnKeys {
    /// Those named ("G1 DialRight"), and what presses them.
    pub fn new(keys: &str) -> (Arc<Self>, mpsc::Sender<(HeardKey, bool)>) {
        let (press, presses) = mpsc::channel();
        let keys = keys.split(' ').map(|k| HeardKey::read(k).unwrap()).collect();
        let own = Self { keys, presses: Mutex::new(presses), open: AtomicU32::new(0), broken: AtomicBool::new(false) };
        (Arc::new(own), press)
    }
}

impl HearsKeys for OwnKeys {
    fn keys(&self) -> &[HeardKey] {
        &self.keys
    }
    fn open(&self) -> DeviceResult<Box<dyn Hearing + '_>> {
        if self.broken.load(Ordering::SeqCst) {
            return Err(DeviceError::Timeout);
        }
        self.open.fetch_add(1, Ordering::SeqCst);
        Ok(Box::new(OpenOwnKeys(self)))
    }
}

struct OpenOwnKeys<'a>(&'a OwnKeys);

impl Hearing for OpenOwnKeys<'_> {
    fn listen(&mut self, stop: &AtomicBool, heard: &mut dyn FnMut(HeardKey, bool)) -> DeviceResult<()> {
        while !stop.load(Ordering::SeqCst) {
            if let Ok((key, down)) = self.0.presses.lock().unwrap().recv_timeout(Duration::from_millis(5)) {
                heard(key, down);
            }
        }
        Ok(())
    }
}

impl Drop for OpenOwnKeys<'_> {
    fn drop(&mut self) {
        self.0.open.fetch_sub(1, Ordering::SeqCst);
    }
}

/// The demo's keyboard, or another device, with keys of its own.
pub struct WithOwnKeys(pub VirtualDevice, pub Arc<OwnKeys>);

impl Device for WithOwnKeys {
    fn info(&self) -> &DeviceInfo {
        self.0.info()
    }
    fn zones(&self) -> &[ZoneInfo] {
        self.0.zones()
    }
    fn capabilities(&self) -> Capabilities {
        self.0.capabilities()
    }
    fn hears_keys(&self) -> Option<Arc<dyn HearsKeys>> {
        Some(Arc::clone(&self.1) as Arc<dyn HearsKeys>)
    }
    fn start(&mut self) -> DeviceResult<()> {
        self.0.start()
    }
    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        self.0.write_frame(colors)
    }
    fn stop(&mut self) -> DeviceResult<()> {
        self.0.stop()
    }
}

/// A mouse that is one device whichever way it is connected (`itself`), as a mouse on its
/// cable and through its receiver is; `away`: it doesn't start, as one unplugged.
pub struct OneMouse {
    pub device: VirtualDevice,
    pub itself: &'static str,
    pub away: bool,
}

impl Device for OneMouse {
    fn info(&self) -> &DeviceInfo {
        self.device.info()
    }
    fn zones(&self) -> &[ZoneInfo] {
        self.device.zones()
    }
    fn capabilities(&self) -> Capabilities {
        self.device.capabilities()
    }
    fn options(&self) -> Vec<DeviceOption> {
        self.device.options()
    }
    fn itself(&self) -> String {
        self.itself.to_string()
    }
    fn start(&mut self) -> DeviceResult<()> {
        if self.away { Err(DeviceError::Disconnected) } else { self.device.start() }
    }
    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        self.device.write_frame(colors)
    }
    fn stop(&mut self) -> DeviceResult<()> {
        self.device.stop()
    }
}

/// What a [`Flaky`] device was told, and how it misbehaves; shared with the test.
#[derive(Default)]
pub struct FlakyLog {
    pub starts: u32,
    pub stops: u32,
    pub frames: u32,
    /// Fan commands, in order.
    pub fans: Vec<(String, FanSet)>,
    /// Starts, stops and fan commands, in the order they came: `"start"`,
    /// `"stop"`, `"fan pump Duty(100.0)"`.
    pub order: Vec<String>,
    /// Writes (frames and keepalives) fail with this while set.
    pub fail: Option<fn() -> DeviceError>,
    /// Frames (not fan commands) fail with this while set.
    pub fail_frames: Option<fn() -> DeviceError>,
    /// Fan commands (not frames) fail with this while set.
    pub fail_fans: Option<fn() -> DeviceError>,
    /// The next so many fan commands fail.
    pub fail_next_fans: u32,
    /// The next so many releases fail (a driver may send everything only then).
    pub fail_releases: u32,
    /// Its next reading of the fans' speeds finds its handle dead for good, and its driver
    /// says nothing of it.
    pub dies: Option<Dead<'static>>,
    /// Its next reading of the fans' speeds takes this long.
    pub hangs: Option<Duration>,
    /// What its keepalive says once the handle was closed.
    pub shut_says: Option<fn() -> DeviceError>,
    /// `start` fails with this while set.
    pub fail_start: Option<fn() -> DeviceError>,
    /// `start` takes this long.
    pub slow_start: Option<Duration>,
    /// Its handle closes at a write that times out, as HID handles do on Windows:
    /// the second write times out, and everything after it finds it closed.
    pub times_out: bool,
    /// Its driver takes that write for a lost answer and says nothing of it.
    pub quiet: bool,
    /// It has no fan channel.
    pub no_fans: bool,
    /// It is looked after this often between two writes, and has nothing to do then.
    pub keepalive: Option<Duration>,
    /// `write_frame` panics while set.
    pub panic: bool,
    /// `stop` takes this long.
    pub slow_stop: Option<Duration>,
    /// The next so many stops fail (each is counted and logged first): a hand-back that
    /// didn't go through.
    pub fail_stops: u32,
    /// Its pump goes back only with the whole device, as on Corsair's hubs
    /// (`FanChannel::always_handed_back`, rescued with one set).
    pub whole: bool,
    /// Its pump stays at its last speed when Candela lets go: nothing else drives
    /// it (no `can_hand_back`). Read when the device starts.
    pub held_pump: bool,
    /// What its driver says of a lost connection ([`Device::lost_because`]).
    pub lost: Option<String>,
    /// The program its driver steps aside for ([`Device::fans_left_to`]).
    pub left_to: Option<String>,
}

/// A device with one fan channel whose failures a test controls.
pub struct Flaky {
    info: DeviceInfo,
    zones: Vec<ZoneInfo>,
    pub log: Arc<Mutex<FlakyLog>>,
}

impl Flaky {
    pub fn new(id: &str) -> (Self, Arc<Mutex<FlakyLog>>) {
        let mut info = VirtualDevice::fan(id, "Flaky").info().clone();
        info.id = id.to_string();
        let log = Arc::new(Mutex::new(FlakyLog::default()));
        let dev = Self {
            info,
            zones: vec![ZoneInfo::new("Fan", 4, ZoneLayout::Ring)],
            log: Arc::clone(&log),
        };
        (dev, log)
    }

    /// Puts it at another place (its HID path).
    pub fn locate(&mut self, path: &str) {
        self.info.location = path.into();
    }

    /// The same device as another kind, from another driver (a memory stick).
    pub fn with_kind(mut self, kind: candela_core::DeviceKind, driver: &str) -> Self {
        self.info.kind = kind;
        self.info.driver = driver.into();
        self
    }

    fn log(&self) -> std::sync::MutexGuard<'_, FlakyLog> {
        self.log.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl Device for Flaky {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }
    fn fans_left_to(&self) -> Option<String> {
        self.log().left_to.clone()
    }
    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }
    fn capabilities(&self) -> Capabilities {
        let every = self.log().keepalive;
        let caps = Capabilities::live(200.0);
        if let Some(every) = every { caps.with_keepalive(every) } else { caps }
    }
    fn start(&mut self) -> DeviceResult<()> {
        if let Some(d) = { self.log().slow_start } {
            std::thread::sleep(d);
        }
        let mut log = self.log();
        if let Some(e) = log.fail_start {
            return Err(e());
        }
        log.starts += 1;
        log.order.push("start".into());
        Ok(())
    }
    fn lost_because(&self) -> Option<String> {
        self.log().lost.clone()
    }
    fn write_frame(&mut self, _colors: &[Rgb]) -> DeviceResult<()> {
        let mut log = self.log();
        if log.panic {
            drop(log);
            panic!("Flaky: a driver bug");
        }
        if let Some(e) = log.fail.or(log.fail_frames) {
            return Err(e());
        }
        if log.times_out && log.frames == 1 {
            log.fail = Some(|| DeviceError::Disconnected);
            handle_dead(Dead::TimedOut("flaky"));
            log.frames += 1;
            return if log.quiet { Ok(()) } else { Err(DeviceError::Timeout) };
        }
        log.frames += 1;
        Ok(())
    }
    fn stop(&mut self) -> DeviceResult<()> {
        let slow = {
            let mut log = self.log();
            log.stops += 1;
            log.order.push("stop".into());
            log.slow_stop
        };
        if let Some(d) = slow {
            std::thread::sleep(d);
        }
        let mut log = self.log();
        if log.fail_stops > 0 {
            log.fail_stops -= 1;
            return Err(DeviceError::Io("the hand-back got no answer".into()));
        }
        Ok(())
    }
    fn fan_channels(&self) -> Vec<FanChannel> {
        let mut pump = FanChannel::pump("pump", "Pump", 50.0);
        let log = self.log();
        pump.can_hand_back = !log.held_pump;
        if log.whole {
            pump = pump.always_handed_back().rescued_by_one_set();
        }
        if log.no_fans { Vec::new() } else { vec![pump] }
    }
    fn set_fan(&mut self, channel: &str, set: FanSet) -> DeviceResult<()> {
        if channel != "pump" {
            return Err(DeviceError::Unsupported(format!(
                "no fan channel {channel}"
            )));
        }
        let mut log = self.log();
        if let Some(e) = log.fail.or(log.fail_fans) {
            return Err(e());
        }
        if log.fail_next_fans > 0 {
            log.fail_next_fans -= 1;
            return Err(DeviceError::Io("pipe".into()));
        }
        if set == FanSet::Release && log.fail_releases > 0 {
            log.fail_releases -= 1;
            return Err(DeviceError::Io("pipe".into()));
        }
        log.fans.push((channel.to_string(), set));
        log.order.push(format!("fan {channel} {set:?}"));
        Ok(())
    }
    fn fan_readings(&mut self) -> Vec<FanReading> {
        if let Some(d) = { self.log().hangs.take() } {
            std::thread::sleep(d);
        }
        let mut log = self.log();
        if let Some(dead) = log.dies.take() {
            log.fail = Some(|| DeviceError::Disconnected);
            handle_dead(dead);
            // (So says every call after it.)
            handle_dead(Dead::Gone);
        }
        Vec::new()
    }
    fn keepalive(&mut self) -> DeviceResult<()> {
        match self.log().shut_says {
            Some(e) => Err(e()),
            None => Ok(()),
        }
    }
}

/// Failed fan requests in a row before a device is started afresh.
pub const FAN_ERRORS: u32 = worker::MAX_FAN_ERRORS;

/// A light of one LED that only takes lighting that stands still
/// ([`candela_core::OutputMode::Still`]), as it keeps all it is told, and has the
/// effects of its own a test gives it, unless its option `effects` is off.
pub struct Keeper {
    info: DeviceInfo,
    zones: Vec<ZoneInfo>,
    gap: Duration,
    own: Vec<OwnEffect>,
    effects: bool,
    told: SharedTold,
}

/// What a [`Keeper`] was told, shared with the test.
#[derive(Default)]
pub struct Told {
    /// The frames and effects of its own, also those that failed, and when they came.
    pub shows: Vec<(Show, Instant)>,
    pub starts: u32,
    /// The next so many of them fail.
    pub fail: u32,
    /// Started, it says that it keeps nothing it is told, so it takes moving lighting.
    pub keeps_nothing: bool,
    /// The keepalive it asks for, and how many came.
    pub keepalive: Option<Duration>,
    pub kept_alive: u32,
    /// Its next keepalive finds it gone.
    pub gone: bool,
}

pub type SharedTold = Arc<Mutex<Told>>;

impl Told {
    /// What came so far, without the times.
    pub fn so_far(&self) -> Vec<Show> {
        self.shows.iter().map(|(show, _)| show.clone()).collect()
    }
}

impl Keeper {
    pub fn new(id: &str, gap: Duration, own: Vec<OwnEffect>) -> (Self, SharedTold) {
        let told = SharedTold::default();
        let keeper = Self {
            info: VirtualDevice::new(id, "Keeper", candela_core::DeviceKind::Other, Vec::new()).info().clone(),
            zones: vec![ZoneInfo::new("Light", 1, ZoneLayout::Single)],
            gap,
            own,
            effects: true,
            told: Arc::clone(&told),
        };
        (keeper, told)
    }

    fn take(&mut self, show: Show) -> DeviceResult<()> {
        let mut told = self.told.lock().unwrap();
        told.shows.push((show, Instant::now()));
        if told.fail > 0 {
            told.fail -= 1;
            return Err(DeviceError::Io("it didn't take it".into()));
        }
        Ok(())
    }
}

impl Device for Keeper {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }
    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }
    fn capabilities(&self) -> Capabilities {
        let told = self.told.lock().unwrap();
        let caps = if told.keeps_nothing && told.starts > 0 { Capabilities::live(100.0) } else { Capabilities::still(self.gap) };
        match told.keepalive {
            Some(every) => caps.with_keepalive(every),
            None => caps,
        }
    }
    fn start(&mut self) -> DeviceResult<()> {
        self.told.lock().unwrap().starts += 1;
        Ok(())
    }
    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        self.take(Show::Frame(colors.to_vec()))
    }
    fn own_effects(&self) -> Vec<OwnEffect> {
        if self.effects { self.own.clone() } else { Vec::new() }
    }
    fn options(&self) -> Vec<DeviceOption> {
        vec![DeviceOption::boolean("effects", "Effects", "", self.effects, true)]
    }
    fn set_option(&mut self, _key: &str, value: &Value) -> DeviceResult<()> {
        self.effects = value == true;
        Ok(())
    }
    fn play_own(&mut self, play: &OwnPlay) -> DeviceResult<()> {
        self.take(Show::Own(play.clone()))
    }
    fn keepalive(&mut self) -> DeviceResult<()> {
        let mut told = self.told.lock().unwrap();
        told.kept_alive += 1;
        if std::mem::take(&mut told.gone) { Err(DeviceError::Disconnected) } else { Ok(()) }
    }
    /// Not kept to: such a device never gets a frame again.
    fn resend(&self) -> Resend {
        Resend { first: Some(Duration::from_millis(10)), every: Some(Duration::from_millis(10)) }
    }
    fn stop(&mut self) -> DeviceResult<()> {
        Ok(())
    }
}

/// Short pauses, so tests of restarts and the fan dead-man run quickly.
pub const FAST: Timing = Timing {
    count: Duration::from_millis(400),
    restart_min: Duration::from_millis(20),
    restart_max: Duration::from_millis(80),
    healthy_after: Duration::from_secs(60),
    fan_deadman: Duration::from_millis(150),
    deadman_refresh: Duration::from_millis(30),
    error_pause: Duration::from_millis(1),
    stop_wait: Duration::from_millis(300),
    not_answering: Duration::from_millis(40),
    shown: Duration::from_millis(30),
};

impl DeviceManager {
    /// Makes the OpenRGB servers that haven't answered look asked `ago`.
    pub(crate) fn openrgb_asked_ago(&self, ago: Duration) {
        for at in crate::state::lock(&self.openrgb_unanswered).values_mut() {
            *at = at.checked_sub(ago).unwrap_or(*at);
        }
    }

    /// Posts a frame all `color` to the device `id`.
    pub(crate) fn post_color(&self, id: &str, color: Rgb) {
        let snap = self.snapshot();
        let (index, d) = snap.iter().enumerate().find(|(_, d)| d.info.id == id).unwrap();
        self.post_frame(index, vec![color; d.zones.iter().map(|z| z.led_count).sum()]);
    }

    /// Posts white frames until every device in `ids` shows them, so a hold can
    /// begin at once.
    pub(crate) fn light_up(&self, ids: &BTreeSet<String>) {
        let deadline = Instant::now() + Duration::from_secs(30);
        let ready = |d: &Managed| !ids.contains(&d.info.id) || (d.level.is_some() && d.mailbox.shown_for(self.timing.shown));
        loop {
            ids.iter().for_each(|id| self.post_color(id, Rgb::WHITE));
            std::thread::sleep(Duration::from_millis(10));
            if self.lock().iter().all(ready) {
                return;
            }
            assert!(Instant::now() < deadline, "timed out waiting for {ids:?} to show a frame");
        }
    }

    /// Ends every wait for a brighter frame at the next look.
    pub(crate) fn end_waits(&self) {
        for w in self.lock().iter_mut().filter_map(|d| d.waits.as_mut()) {
            w.until = Instant::now();
        }
    }

    /// Adds a device the way a rescan does.
    pub(crate) fn adopt(&self, device: Box<dyn Device>, settings: &DeviceSettings) {
        self.adopt_as(device, settings, Origin::Virtual);
    }

    /// Adds a device whose worker keeps `timing`'s pauses.
    pub(crate) fn adopt_timed(&self, device: Box<dyn Device>, timing: Timing) {
        self.adopt_at(device, &DeviceSettings::default(), Origin::Virtual, timing);
    }

    /// Adds a device as if a scan had found it at the HID path `path`.
    pub(crate) fn adopt_hid(&self, device: Box<dyn Device>, path: &str, ids: (u16, u16)) {
        let origin = Origin::Hid { path: path.into(), ids, experimental: true, rule: None };
        self.adopt_as(device, &DeviceSettings::default(), origin);
    }

    /// [`DeviceManager::adopt_hid`] for a worker that keeps `timing`'s pauses.
    pub(crate) fn adopt_hid_timed(&self, device: Box<dyn Device>, path: &str, ids: (u16, u16), timing: Timing) {
        let origin = Origin::Hid { path: path.into(), ids, experimental: true, rule: None };
        self.adopt_at(device, &DeviceSettings::default(), origin, timing);
    }

    /// Adds a device as if a scan had found it at `origin`.
    pub(super) fn adopt_as(&self, device: Box<dyn Device>, settings: &DeviceSettings, origin: Origin) {
        self.adopt_at(device, settings, origin, self.timing);
    }

    fn adopt_at(&self, device: Box<dyn Device>, settings: &DeviceSettings, origin: Origin, timing: Timing) {
        let paused = self.paused_ids().contains(&device.info().id);
        let mut notes = Vec::new();
        let d = start_device(
            device,
            DeviceSource::Virtual,
            origin,
            settings,
            paused,
            WorkerStatus::default(),
            timing,
            &self.wake,
            &self.for_now,
            &self.still,
            &mut notes,
        );
        assert!(notes.is_empty(), "{notes:?}");
        self.lock().push(d);
    }
}

/// A [`Flaky`] device's log, shared with the test.
pub type SharedLog = Arc<Mutex<FlakyLog>>;

/// A stand-in OpenRGB server for scans: each time a scan asks, the controllers it
/// lists then become fresh [`Flaky`] devices, whose logs it keeps by id.
#[derive(Clone, Default)]
pub struct FakeOpenRgb {
    /// Its controllers: id, name, location and serial.
    pub listed: Arc<Mutex<Vec<[&'static str; 4]>>>,
    /// The devices it made, by id, oldest first.
    made: Arc<Mutex<HashMap<String, Vec<SharedLog>>>>,
    /// The servers scans asked, as `host:port`, in order.
    pub asked: Arc<Mutex<Vec<String>>>,
    /// Not running yet: asking it fails.
    pub down: Arc<std::sync::atomic::AtomicBool>,
}

impl FakeOpenRgb {
    pub fn new(listed: &[[&'static str; 4]]) -> Self {
        let server = Self::default();
        server.listed.lock().unwrap().extend_from_slice(listed);
        server
    }

    /// A manager whose scans ask this server, whatever its address.
    pub fn manager(&self) -> DeviceManager {
        let server = self.clone();
        DeviceManager {
            openrgb_connect: Arc::new(move |opts| {
                if server.down.load(std::sync::atomic::Ordering::SeqCst) {
                    server.asked.lock().unwrap().push(format!("{}:{} (down)", opts.host, opts.port));
                    anyhow::bail!("connection refused");
                }
                Ok(server.connect(opts))
            }),
            ..DeviceManager::with_timing(FAST)
        }
    }

    fn connect(&self, opts: &candela_openrgb::OpenRgbOptions) -> Vec<Box<dyn Device>> {
        self.asked.lock().unwrap().push(format!("{}:{}", opts.host, opts.port));
        let listed = self.listed.lock().unwrap().clone();
        listed
            .iter()
            .map(|[id, name, location, serial]| {
                let (mut dev, log) = Flaky::new(id);
                dev.info.name = name.to_string();
                dev.info.location = location.to_string();
                dev.info.serial = Some(serial.to_string());
                dev.info.driver = "openrgb".into();
                self.made.lock().unwrap().entry(id.to_string()).or_default().push(log);
                Box::new(dev) as Box<dyn Device>
            })
            .collect()
    }

    /// The logs of the devices it made with this id, oldest first.
    pub fn made(&self, id: &str) -> Vec<SharedLog> {
        self.made.lock().unwrap().get(id).cloned().unwrap_or_default()
    }
}

/// A stand-in for the graphics card and RAM detection (SMBus): each time a scan
/// looks, the devices it lists whose ids the scan doesn't skip become fresh
/// [`Flaky`] devices, whose logs it keeps by id.
#[derive(Clone, Default)]
pub struct FakeSmbus {
    /// Its devices: id and driver (`asus_ene_gpu`, `corsair_dram`).
    pub listed: Arc<Mutex<Vec<(&'static str, &'static str)>>>,
    /// Notes every look returns (a card it doesn't know, say).
    pub notes: Arc<Mutex<Vec<String>>>,
    /// The ids of the devices to leave alone each look was given, in order.
    pub skipped: Arc<Mutex<Vec<Vec<String>>>>,
    /// The ids of the only devices to look for each look was given (empty: all).
    pub only: Arc<Mutex<Vec<Vec<String>>>>,
    /// Whether each look was asked to renew what the process shares
    /// (`DetectOptions::fresh`), in order.
    pub fresh: Arc<Mutex<Vec<bool>>>,
    /// The devices it made, by id, oldest first.
    made: Arc<Mutex<HashMap<String, Vec<SharedLog>>>>,
    /// Corsair sticks the firmware lists that don't answer, given with every look
    /// at the memory bus.
    pub missing: Arc<Mutex<Option<candela_smbus::corsair_dram::Missing>>>,
}

impl FakeSmbus {
    pub fn new(listed: &[(&'static str, &'static str)]) -> Self {
        let bus = Self::default();
        bus.listed.lock().unwrap().extend_from_slice(listed);
        bus
    }

    /// A manager whose scans look here, and list no USB devices.
    pub fn manager(&self) -> DeviceManager {
        self.manager_timed(FAST)
    }

    /// Like [`FakeSmbus::manager`], with workers timed so.
    pub fn manager_timed(&self, timing: Timing) -> DeviceManager {
        let bus = self.clone();
        DeviceManager {
            smbus_detect: Arc::new(move |opts| bus.detect(opts)),
            usb: false,
            ..DeviceManager::with_timing(timing)
        }
    }

    fn detect(&self, opts: &candela_smbus::DetectOptions) -> candela_smbus::Detected {
        self.skipped.lock().unwrap().push(opts.skip.clone());
        self.only.lock().unwrap().push(opts.only.clone());
        self.fresh.lock().unwrap().push(opts.fresh);
        let mut found = candela_smbus::Detected {
            notes: self.notes.lock().unwrap().clone(),
            ..Default::default()
        };
        if !opts.experimental {
            return found;
        }
        // The memory SMBus is left alone as a whole while a device of either memory
        // driver on it is to be.
        let ram = |id: &str| {
            (id.starts_with("corsair_dram:") || id.starts_with("dram_lighting:"))
                && id.split(':').nth(1) == Some(candela_smbus::RAM_BUS)
        };
        let ram_skipped =
            opts.skip.iter().any(|s| ram(s)) || (!opts.only.is_empty() && !opts.only.iter().any(|s| ram(s)));
        if !ram_skipped {
            found.corsair_missing = self.missing.lock().unwrap().clone();
            found.corsair_looked = true;
        }
        for (id, driver) in self.listed.lock().unwrap().iter() {
            if opts.skip.iter().any(|s| s == id)
                || (!opts.only.is_empty() && !ram(id) && !opts.only.iter().any(|s| s == id))
                || (ram(id) && ram_skipped)
                || (opts.only_ram && !ram(id))
                || opts.disabled_drivers.iter().any(|d| d == driver)
            {
                continue;
            }
            let (mut dev, log) = Flaky::new(id);
            dev.info.driver = driver.to_string();
            self.made.lock().unwrap().entry(id.to_string()).or_default().push(log);
            found.devices.push(Box::new(dev));
        }
        found
    }

    /// The logs of the devices it made with this id, oldest first.
    pub fn made(&self, id: &str) -> Vec<SharedLog> {
        self.made.lock().unwrap().get(id).cloned().unwrap_or_default()
    }
}

/// A HID device of [`FakeUsb`].
#[derive(Clone, Copy)]
pub struct FakeHid {
    pub path: &'static str,
    /// The id its driver gives it.
    pub id: &'static str,
    pub driver: &'static str,
    /// Why it can't be opened, while that is so.
    pub why: Option<&'static str>,
    /// A scan's own list misses it, while that is so.
    pub missed: bool,
    /// It isn't ready to say what it is, while that is so: the presence check knows only
    /// that something is there.
    pub waking: bool,
    /// It is a headset by "Maker" ([`Headset`]) instead of a [`Flaky`] device.
    pub headset: bool,
}

/// A stand-in for the HID devices plugged in: the presence check sees them, and a scan
/// opens those it wants as fresh [`Flaky`] devices, whose logs it keeps by id.
#[derive(Clone, Default)]
pub struct FakeUsb {
    pub listed: Arc<Mutex<Vec<FakeHid>>>,
    /// The paths scans tried to open, in order.
    pub tried: Arc<Mutex<Vec<&'static str>>>,
    /// How often the presence check read what is plugged in.
    pub readings: Arc<AtomicU32>,
    made: Arc<Mutex<HashMap<String, Vec<SharedLog>>>>,
}

impl FakeUsb {
    /// Devices by path, id and driver, which all open.
    pub fn new(listed: &[(&'static str, &'static str, &'static str)]) -> Self {
        let device = |&(path, id, driver)| FakeHid { path, id, driver, why: None, missed: false, waking: false, headset: false };
        Self { listed: Arc::new(Mutex::new(listed.iter().map(device).collect())), ..Self::default() }
    }

    /// Changes the device at `path`.
    pub fn change(&self, path: &str, how: impl Fn(&mut FakeHid)) {
        self.listed.lock().unwrap().iter_mut().filter(|d| d.path == path).for_each(how);
    }

    /// A manager with these devices and no other of this PC's.
    pub fn manager(&self, timing: Timing) -> DeviceManager {
        DeviceManager {
            usb: false,
            usb_stand_in: Some(self.clone()),
            smbus_detect: Arc::new(|_| candela_smbus::Detected::default()),
            ..DeviceManager::with_timing(timing)
        }
    }

    /// The logs of the devices it made with this id, oldest first.
    pub fn made(&self, id: &str) -> Vec<SharedLog> {
        self.made.lock().unwrap().get(id).cloned().unwrap_or_default()
    }

    pub(super) fn ifaces(&self) -> Vec<scan::Iface> {
        let iface = |d: &FakeHid| scan::Iface {
            path: d.path.into(),
            vid: 1,
            pid: d.driver.len() as u16,
            key: d.path.into(),
            usb: Some(d.path.into()),
            serial: None,
            candidate: true,
        };
        self.listed.lock().unwrap().iter().filter(|d| !d.missed).map(iface).collect()
    }

    /// The paths of all of them, as Windows lists them.
    pub(super) fn plugged_in(&self) -> BTreeSet<String> {
        self.listed.lock().unwrap().iter().map(|d| d.path.to_string()).collect()
    }

    pub(super) fn presence(&self) -> Presence {
        self.readings.fetch_add(1, Ordering::SeqCst);
        let mut listed = self.listed.lock().unwrap().clone();
        listed.retain(|d| !d.waking);
        Presence {
            paths: listed.iter().map(|d| d.path.to_string()).collect(),
            supported: listed.iter().map(|d| d.path.to_string()).collect(),
            ids: listed.iter().map(|d| (1, d.driver.len() as u16)).collect(),
            ..Presence::default()
        }
    }

    /// What a search opens: all at a user's, else the new ones and those of the ids
    /// (USB vendor, product: here the driver's name's length) `again` names, as the real
    /// search does.
    pub(super) fn detect(&self, kind: &ScanKind, owned: &HashSet<String>, again: &HashSet<(u16, u16)>) -> Vec<candela_drivers::Detected> {
        let wanted = |d: &FakeHid| match kind {
            ScanKind::User => true,
            ScanKind::Auto { new } => new.contains(d.path) || again.contains(&(1, d.driver.len() as u16)),
        };
        let listed = self.listed.lock().unwrap().clone();
        let open = listed.into_iter().filter(|d| !d.missed && !owned.contains(d.path) && wanted(d));
        open.map(|d| {
            self.tried.lock().unwrap().push(d.path);
            let result = match d.why {
                Some(why) => Err(why.to_string()),
                None if d.headset => {
                    let mut headset = Headset::new();
                    headset.info.id = d.id.into();
                    headset.info.driver = d.driver.into();
                    headset.info.kind = candela_core::DeviceKind::Headset;
                    headset.info.location = d.path.into();
                    Ok(Box::new(headset) as Box<dyn Device>)
                }
                None => {
                    let (mut dev, log) = Flaky::new(d.id);
                    dev.locate(d.path);
                    self.made.lock().unwrap().entry(d.id.to_string()).or_default().push(log);
                    Ok(Box::new(dev) as Box<dyn Device>)
                }
            };
            let entry = candela_drivers::descriptor(d.driver).and_then(|x| x.devices.first()).expect("a driver with devices");
            candela_drivers::Detected {
                supported: Box::leak(Box::new(candela_drivers::SupportedDevice { experimental: false, ..*entry })),
                path: d.path.into(),
                ids: [d.id.into(), format!("{}-by-port", d.id)],
                result,
                rule: None,
                notes: Vec::new(),
            }
        })
        .collect()
    }
}

/// A stand-in for an HP OMEN laptop's keyboard and its driver's end mark, for the
/// service's tests: its look finds a keyboard (a [`Flaky`] of that driver) unless the
/// mark is set, and the user's asking ([`DeviceManager::omen_look_again`]) clears the
/// mark, as the driver's `look_again` does. A test sets the mark (a call failed); only
/// the service clears it.
#[derive(Clone, Default)]
pub struct FakeOmen {
    ended: Arc<Mutex<Option<String>>>,
    /// While set, each look's call fails with it (the look then ends the use).
    pub fails: Arc<Mutex<Option<String>>>,
    /// The keyboards it made, oldest first.
    pub made: Arc<Mutex<Vec<SharedLog>>>,
}

impl FakeOmen {
    pub const ID: &'static str = "hp_omen_laptop:keyboard";

    /// Puts its look and its mark in `m`.
    pub fn put_in(&self, m: &mut DeviceManager) {
        let me = self.clone();
        m.omen_detect = Arc::new(move || me.look());
        let me = self.clone();
        m.omen_again = Arc::new(move || *me.ended.lock().unwrap() = None);
    }

    /// Its driver ends the keyboard's use for `why` (a call failed).
    pub fn end(&self, why: &str) {
        self.ended.lock().unwrap().get_or_insert_with(|| why.to_string());
    }

    /// Why its driver uses the keyboard no more, if it doesn't.
    pub fn ended(&self) -> Option<String> {
        self.ended.lock().unwrap().clone()
    }

    /// A keyboard of its driver.
    pub fn keyboard(&self) -> Box<dyn Device> {
        let (dev, log) = Flaky::new(Self::ID);
        log.lock().unwrap().no_fans = true;
        self.made.lock().unwrap().push(log);
        Box::new(dev.with_kind(candela_core::DeviceKind::Keyboard, candela_drivers::hp_omen_laptop::DRIVER))
    }

    /// As the driver's look: a call that fails ends the use, and while it is ended the
    /// look answers so at once.
    fn look(&self) -> candela_drivers::hp_omen_laptop::Detected {
        if let Some(why) = self.fails.lock().unwrap().clone() {
            self.end(&why);
        }
        match self.ended() {
            Some(why) => candela_drivers::hp_omen_laptop::Detected {
                notes: vec![format!("HP OMEN laptop keyboard: not opened: Candela stopped using it ({why}).")],
                ended: Some(why),
                ..Default::default()
            },
            None => candela_drivers::hp_omen_laptop::Detected { device: Some(self.keyboard()), ..Default::default() },
        }
    }
}
