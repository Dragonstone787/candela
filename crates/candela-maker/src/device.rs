//! A manufacturer's device as Candela's service knows devices ([`Device`]): it passes
//! everything on to the package's module and keeps Candela's own limits.
//!
//! When the module crashes, its fans get the package's safe messages at once, and the
//! device reports an error; the service starts it again after a pause, with a fresh copy
//! of the module. A module that keeps crashing is left alone ([`TRIES`]).

use crate::messages::Allowed;
use crate::drawing::DrawingFile;
use crate::connection::Connection;
use crate::manifest::{Fan, Manifest, Product, Screen, check_id, check_text};
use crate::package::Package;
use crate::sandbox::{Fault, Limit, Module, Running};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceOption, DeviceResult, FanChannel, FanKind, FanReading, FanSet,
    OptionKind, Rgb, SensorKind, SensorReading, ZoneInfo, ZoneLayout,
};
use candela_core::device::{Battery, Packaged};
use candela_core::page::{Item, Page, Shape, Touch, TouchKind};
use candela_core::products::{Drawing, ProductRef};
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// How often a module may crash before its device is left alone, since the device was
/// opened.
pub const TRIES: u32 = 4;
/// The most LEDs and zones a device may have.
const MAX_LEDS: usize = 8192;
const MAX_ZONES: usize = 64;
const MAX_OPTIONS: usize = 100;
const MAX_SENSORS: usize = 64;
/// The most frames a second, whatever a module says.
const MAX_FPS: f32 = 120.0;
/// Readings aren't asked for more often than this.
const POLL: Duration = Duration::from_millis(900);

/// What a module tells about its device (`describe`).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct Description {
    firmware: Option<String>,
    /// Its hardware revision, as the list of firmware names it.
    hardware: Option<String>,
    zones: Vec<Zone>,
    /// The most frames a second it takes.
    fps: Option<f32>,
    /// It only takes lighting that stands still, one change in this many milliseconds.
    still_every_ms: Option<u32>,
    /// It falls back to its own lighting unless it hears something this often.
    keepalive_ms: Option<u32>,
    options: Vec<DeviceOption>,
    notes: Vec<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Zone {
    name: String,
    leds: usize,
    #[serde(default = "linear")]
    layout: ZoneLayout,
    /// The user sets how many LEDs there are, in these limits.
    #[serde(default)]
    between: Option<[usize; 2]>,
    /// Its place in the device's box, from 0 to 1: left, top, width, height.
    #[serde(default)]
    place: Option<[f32; 4]>,
    #[serde(default)]
    led_names: Vec<String>,
}

fn linear() -> ZoneLayout {
    ZoneLayout::Linear
}

/// What a module reports about once a second (`report`).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct Reported {
    battery: Option<BatteryReport>,
    sensors: Vec<Sensor>,
    fans: Vec<Speed>,
    warning: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
struct BatteryReport {
    percent: u8,
    #[serde(default)]
    charging: bool,
}

#[derive(Clone, Debug, Deserialize)]
struct Sensor {
    id: String,
    name: String,
    kind: SensorKind,
    value: f64,
}

#[derive(Clone, Debug, Deserialize)]
struct Speed {
    id: String,
    #[serde(default)]
    rpm: Option<u32>,
    #[serde(default)]
    percent: Option<f32>,
}

impl Zone {
    fn check(self) -> Result<ZoneInfo, String> {
        check_text("a zone's name", &self.name, 60, true)?;
        let at = |e: &str| format!("zone {:?}: {e}", self.name);
        let most = self.between.map_or(self.leds, |[_, max]| max);
        if most == 0 || most > MAX_LEDS || self.between.is_some_and(|[min, max]| min > max || !(min..=max).contains(&self.leds)) {
            return Err(at("its number of LEDs"));
        }
        match &self.layout {
            ZoneLayout::Matrix { width, height, map } => {
                let cells = *width as usize * *height as usize;
                let inside = map.iter().flatten().all(|&i| (i as usize) < self.leds);
                if cells == 0 || cells > 4 * MAX_LEDS || map.len() != cells || !inside || self.between.is_some() {
                    return Err(at("its matrix doesn't fit its LEDs"));
                }
            }
            ZoneLayout::Points { points } => {
                let inside = points.iter().flatten().all(|v| (0.0..=1.0).contains(v));
                if points.len() != self.leds || !inside || self.between.is_some() {
                    return Err(at("its points don't fit its LEDs"));
                }
            }
            ZoneLayout::Single | ZoneLayout::Linear | ZoneLayout::Ring => {}
        }
        if let Some([x, y, w, h]) = self.place
            && !([x, y].iter().all(|v| (0.0..1.0).contains(v)) && w > 0.0 && h > 0.0 && x + w <= 1.001 && y + h <= 1.001)
        {
            return Err(at("its place"));
        }
        if !self.led_names.is_empty() && self.led_names.len() != self.leds {
            return Err(at("one name for each LED, or none"));
        }
        self.led_names.iter().try_for_each(|n| check_text("an LED's name", n, 30, false))?;
        let mut zone = ZoneInfo::new(self.name, self.leds, self.layout);
        (zone.resizable, zone.rect, zone.led_names) = (self.between, self.place, self.led_names);
        Ok(zone)
    }
}

fn check_option(o: &DeviceOption) -> Result<(), String> {
    check_id("option", &o.key)?;
    let at = |e: String| format!("option {}: {e}", o.key);
    check_text("its label", &o.label, 60, true).map_err(at)?;
    check_text("its help", &o.help, 400, false).map_err(at)?;
    let sound = match &o.kind {
        OptionKind::Number { min, max, step, unit } => {
            min.is_finite() && max.is_finite() && min < max && step.is_finite() && *step >= 0.0 && unit.chars().count() <= 8
        }
        OptionKind::Choice { options } => {
            (1..=64).contains(&options.len()) && options.iter().all(|c| check_text("a choice", c, 60, true).is_ok())
        }
        OptionKind::Bool | OptionKind::Color => true,
    };
    let group = o.group.as_deref().is_none_or(|g| ["mouse", "lighting", "output", "layout", "audio"].contains(&g));
    if !sound || !group || o.for_now {
        return Err(at("its limits, its choices or its group".into()));
    }
    // A setting the device keeps may not have been read yet.
    let known = o.on_device && o.value.is_null();
    if !known {
        o.check(&o.value).map_err(|e| at(e.to_string()))?;
    }
    o.check(&o.default).map(|_| ()).map_err(|e| at(e.to_string()))
}

impl Description {
    fn read(json: &[u8]) -> Result<(Self, Vec<ZoneInfo>), String> {
        let mut d: Self = serde_json::from_slice(json).map_err(|e| format!("what the module says about its device: {e}"))?;
        if d.zones.len() > MAX_ZONES || d.options.len() > MAX_OPTIONS || d.notes.len() > 10 {
            return Err("the module describes too many zones, options or notes".into());
        }
        let zones = std::mem::take(&mut d.zones).into_iter().map(Zone::check).collect::<Result<Vec<_>, _>>()?;
        if zones.iter().map(|z| z.led_count).sum::<usize>() > MAX_LEDS {
            return Err(format!("the module describes more than {MAX_LEDS} LEDs"));
        }
        d.options.iter().try_for_each(check_option)?;
        d.notes.iter().try_for_each(|n| check_text("a note", n, 300, true))?;
        let short = |t: Option<String>| t.map(|t| crate::plain(&t, 40)).filter(|t| !t.is_empty());
        (d.firmware, d.hardware) = (short(d.firmware), short(d.hardware));
        Ok((d, zones))
    }

    fn capabilities(&self) -> Capabilities {
        let mut c = match self.still_every_ms {
            Some(ms) => Capabilities::still(Duration::from_millis(ms.max(1000).into())),
            None => Capabilities::live(self.fps.filter(|f| f.is_finite()).unwrap_or(30.0).clamp(1.0, MAX_FPS)),
        };
        c.keepalive_ms = self.keepalive_ms.map(|ms| ms.max(100));
        c.notes.clone_from(&self.notes);
        c
    }
}

/// A fan or pump as the service knows it.
fn channel(f: &Fan) -> FanChannel {
    let mut c = match f.kind {
        FanKind::Pump => FanChannel::pump(&f.id, &f.name, f.lowest),
        FanKind::Fan => FanChannel::fan(&f.id, &f.name, 1).with_min_duty(f.lowest).with_stop(f.can_stop),
    };
    if !f.hands_back {
        c = c.without_hand_back();
    }
    c.with_rpm(f.rpm).rescued_by_one_set()
}

/// Where a device was found.
#[derive(Clone, Debug, Default)]
pub struct Found {
    /// Its id in Candela.
    pub id: String,
    pub location: String,
    pub serial: Option<String>,
    pub vid: u16,
    pub pid: u16,
    /// Set once the module crashed [`TRIES`] times: whoever keeps the package can go back
    /// to the version before.
    pub gave_up: Arc<AtomicBool>,
}

pub struct MakerDevice {
    info: DeviceInfo,
    product: Product,
    maker: String,
    found: Found,
    module: Module,
    /// Its screens' workers call the module, too.
    state: Shared,
    description: Description,
    /// The zones as the module described them, with their numbers of LEDs as set.
    described: Vec<ZoneInfo>,
    /// The same where the package's drawing has them.
    zones: Vec<ZoneInfo>,
    /// Where on the product the LEDs are, if the package says so, and the drawing made of
    /// that.
    places: Option<DrawingFile>,
    drawing: Option<Drawing>,
    page: Option<Arc<Page>>,
    /// The addresses of the package's pictures, by their names in it.
    pictures: BTreeMap<String, String>,
    fans: Vec<FanChannel>,
    /// Which fans were given a speed and not back.
    held: Vec<bool>,
    crashes: u32,
    /// Its worker has started it.
    started: bool,
    reported: Reported,
    polled: Option<Instant>,
    lost: Option<String>,
    frame: Vec<u8>,
    /// What the last call drew.
    drawn: Option<Vec<u8>>,
}

enum State {
    Running(Box<Running>),
    /// The module is over, for this reason; the device is still open.
    Over(Connection, Allowed, Fault),
    /// Closed, or only for a moment.
    Between,
}

type Shared = Arc<Mutex<State>>;

fn lock(state: &Shared) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(|e| e.into_inner())
}

impl State {
    fn call(&mut self, name: &str, bytes: Option<&[u8]>, numbers: [i32; 2], limit: Limit) -> Result<(), Fault> {
        match self {
            State::Running(r) => r.call(name, bytes, numbers, limit),
            State::Over(_, _, why) => Err(why.clone()),
            State::Between => Err(Fault::Lost("the device isn't open".into())),
        }
    }
}

/// One of a device's screens, for the thread that draws on it. It lasts as long as its
/// device is open: afterwards every call says that the device is gone.
#[derive(Clone)]
pub struct MakerScreen {
    pub screen: Screen,
    /// The device it is a part of.
    pub device: DeviceInfo,
    /// Its place in the package.
    at: i32,
    state: Shared,
}

impl std::fmt::Debug for MakerScreen {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "MakerScreen({})", self.id())
    }
}

impl MakerScreen {
    /// Its id in Candela.
    pub fn id(&self) -> String {
        format!("{}:{}", self.device.id, self.screen.id)
    }

    /// Whether its device is still open.
    pub fn is_open(&self) -> bool {
        !matches!(*lock(&self.state), State::Between)
    }

    /// Shows a picture, in the screen's format.
    pub fn show(&self, picture: &[u8]) -> DeviceResult<()> {
        self.told("candela_picture", Some(picture), [0, self.at], Limit::PICTURE)
    }

    /// Pictures come now, with this brightness; or none any more, and it goes back to its
    /// own.
    pub fn set(&self, brightness: Option<u8>) -> DeviceResult<()> {
        let brightness = brightness.map_or(-1, |b| b.min(100).into());
        self.told("candela_screen", None, [self.at, brightness], Limit::USUAL)
    }

    /// (A module that crashes here is noticed and started again by its device's own thread.)
    fn told(&self, name: &str, bytes: Option<&[u8]>, numbers: [i32; 2], limit: Limit) -> DeviceResult<()> {
        lock(&self.state).call(name, bytes, numbers, limit).map_err(Fault::into_error)
    }
}

impl Drop for MakerDevice {
    /// Closes the device, whoever still has one of its screens.
    fn drop(&mut self) {
        // What didn't get through after a crash is tried once more.
        if matches!(*lock(&self.state), State::Over(..)) {
            self.calm();
        }
        *lock(&self.state) = State::Between;
    }
}

impl MakerDevice {
    /// Opens `product` of `package` behind `io`: starts its module and has it describe the
    /// device. `fans`: whether its fans and pumps may be driven.
    pub fn open(package: &Package, product: &Product, found: Found, io: impl Into<Connection>, fans: bool) -> Result<Self, String> {
        let mut device = Self::prepare(&package.manifest, package, product, found, io.into(), fans)?;
        if !product.screens.is_empty() && !device.module.has("candela_picture") {
            return Err("the product has a screen, but its module has no function candela_picture".into());
        }
        device.begin().map_err(|f| match f {
            Fault::Failed(e) | Fault::Lost(e) | Fault::Crashed(e) => e,
            Fault::Silent => "the device didn't answer in time".into(),
        })?;
        Ok(device)
    }

    /// Opens it for nothing but its fans' safe messages: no module runs.
    pub fn for_rescue(package: &Package, product: &Product, found: Found, io: impl Into<Connection>) -> Result<Self, String> {
        Self::prepare(&package.manifest, package, product, found, io.into(), true)
    }

    fn prepare(
        m: &Manifest,
        package: &Package,
        product: &Product,
        found: Found,
        io: Connection,
        fans: bool,
    ) -> Result<Self, String> {
        let name = product.module.as_deref().ok_or("the product has no module")?;
        let module = Module::new(package.file(name).ok_or("the module isn't in the package")?)?;
        let allowed = Allowed::new(&product.messages, &product.fans, fans)?;
        let fans: Vec<FanChannel> = if fans { product.fans.iter().map(channel).collect() } else { Vec::new() };
        let named = package.names().filter(|n| crate::pictures::is_name(n));
        let pictures: BTreeMap<String, String> = named.map(|n| (n.to_string(), package.address(n))).collect();
        let address = |name: &str| pictures.get(name).cloned().unwrap_or_default();
        let photo = product.picture.as_deref().map(address);
        let page = (photo.is_some() || !product.page.is_empty())
            .then(|| Arc::new(crate::page::served(&product.page, photo, address)));
        Ok(Self {
            info: DeviceInfo {
                id: found.id.clone(),
                name: product.name.clone(),
                vendor: m.name.clone(),
                kind: product.kind,
                driver: crate::driver(&m.maker),
                location: found.location.clone(),
                serial: found.serial.clone(),
                firmware: None,
                product: None,
            },
            product: product.clone(),
            maker: m.maker.clone(),
            found,
            module,
            state: Arc::new(Mutex::new(State::Over(io, allowed, Fault::Crashed(String::new())))),
            description: Description::default(),
            described: Vec::new(),
            zones: Vec::new(),
            places: package.drawing(product)?,
            drawing: None,
            page,
            pictures,
            held: vec![false; fans.len()],
            fans,
            crashes: 0,
            started: false,
            reported: Reported::default(),
            polled: None,
            lost: None,
            frame: Vec::new(),
            drawn: None,
        })
    }

    /// Starts a fresh copy of the module on the open device and has it describe it.
    fn begin(&mut self) -> Result<(), Fault> {
        let mut state = lock(&self.state);
        let (io, allowed) = match std::mem::replace(&mut *state, State::Between) {
            State::Running(r) => r.into_parts(),
            State::Over(io, allowed, _) => (io, allowed),
            State::Between => return Err(Fault::Lost("the device isn't open".into())),
        };
        let running = self.module.start(io, allowed, &self.maker).map_err(|e| {
            // (A module that can't even be set up takes the device's handle with it.)
            Fault::Lost(e)
        })?;
        *state = State::Running(Box::new(running));
        drop(state);
        let serial = self.found.serial.as_deref().map(|s| crate::plain(s, 80)).unwrap_or_default();
        let product =
            format!("product={}\nvid={:04x}\npid={:04x}\nserial={serial}", self.product.id, self.found.vid, self.found.pid);
        self.call("candela_open", Some(product.as_bytes()), [0, 0], Limit::OPEN).inspect_err(|e| {
            // A module that didn't get its device ready begins anew the next time.
            if matches!(e, Fault::Failed(_)) {
                self.end(e);
            }
        })?;
        let nothing = self.zones.is_empty() && self.fans.is_empty() && self.description.options.is_empty();
        if nothing && self.product.screens.is_empty() {
            return Err(Fault::Failed("the module didn't describe its device".into()));
        }
        Ok(())
    }

    /// Calls the module, and takes what it told meanwhile.
    fn call(&mut self, name: &str, bytes: Option<&[u8]>, numbers: [i32; 2], limit: Limit) -> Result<(), Fault> {
        let mut state = lock(&self.state);
        let done = state.call(name, bytes, numbers, limit);
        let State::Running(running) = &mut *state else { return done };
        let (described, reported) = (running.described(), running.reported());
        self.drawn = running.drawn();
        drop(state);
        match &done {
            Err(why @ (Fault::Crashed(_) | Fault::Silent)) => self.over(why.clone()),
            Err(Fault::Lost(why)) => self.lost = Some(why.clone()),
            _ => {}
        }
        done?;
        if let Some(json) = described {
            let (description, zones) = Description::read(&json).map_err(Fault::Failed)?;
            self.info.firmware.clone_from(&description.firmware);
            (self.description, self.described) = (description, zones);
            self.dress();
        }
        if let Some(json) = reported {
            self.reported = serde_json::from_slice(&json)
                .map_err(|e| Fault::Failed(format!("what the module reports about its device: {e}")))?;
        }
        Ok(())
    }

    /// Puts the described zones where the package's drawing has them.
    fn dress(&mut self) {
        let Some(places) = &self.places else {
            self.zones.clone_from(&self.described);
            return;
        };
        let product = ProductRef {
            id: format!("maker.{}.{}", self.maker, self.product.id),
            name: self.info.name.clone(),
            vendor: Some(self.info.vendor.clone()),
            variant: None,
        };
        let picture = places.picture.as_ref().and_then(|p| self.pictures.get(p).cloned());
        let screen = self.product.screens.first().map(|s| format!("{}:{}", self.info.id, s.id));
        let model = places.model(&self.described, product, picture, screen);
        (self.zones, self.drawing) = (model.zones, Some(model.drawing));
    }

    /// What about the package's drawing doesn't fit the device, for its maker.
    pub fn trouble(&self) -> Option<String> {
        self.places.as_ref()?.trouble(&self.described)
    }

    /// Ends the module and keeps its device open.
    fn end(&self, why: &Fault) {
        let mut state = lock(&self.state);
        if let State::Running(r) = std::mem::replace(&mut *state, State::Between) {
            let (io, allowed) = r.into_parts();
            *state = State::Over(io, allowed, why.clone());
        }
    }

    /// The module was stopped: its fans are made safe without it.
    fn over(&mut self, why: Fault) {
        self.started = false;
        self.end(&why);
        match why {
            Fault::Crashed(why) => {
                self.crashes += 1;
                if self.crashes >= TRIES {
                    self.found.gave_up.store(true, Ordering::SeqCst);
                }
                tracing::warn!("{:?}: {why:?} ({} of {TRIES})", self.info.name, self.crashes);
            }
            _ => tracing::warn!("{:?}: it didn't answer in time; its module is started again", self.info.name),
        }
        self.calm();
    }

    /// Makes the fans that Candela still holds safe.
    fn calm(&mut self) {
        for i in 0..self.fans.len() {
            if self.held[i] {
                match self.make_safe(i) {
                    Ok(()) => self.held[i] = false,
                    Err(e) => tracing::warn!("{:?}: making {:?} safe: {e}", self.info.name, self.fans[i].name),
                }
            }
        }
    }

    /// Its screens. They end with it.
    pub fn screens(&self) -> Vec<MakerScreen> {
        let screen = |(at, s): (usize, &Screen)| MakerScreen {
            screen: s.clone(),
            device: self.info.clone(),
            at: at as i32,
            state: Arc::clone(&self.state),
        };
        self.product.screens.iter().enumerate().map(screen).collect()
    }

    /// Sends fan `i`'s safe messages.
    fn make_safe(&mut self, i: usize) -> DeviceResult<()> {
        let mut state = lock(&self.state);
        let io = match &mut *state {
            State::Running(r) => r.io(),
            State::Over(io, ..) => io,
            State::Between => return Err(DeviceError::Disconnected),
        };
        for m in &self.product.fans[i].safe {
            io.send_anyway(m.report, &m.bytes().map_err(DeviceError::Protocol)?)?;
        }
        Ok(())
    }

    fn told(&mut self, name: &str, bytes: Option<&[u8]>, numbers: [i32; 2], limit: Limit) -> DeviceResult<()> {
        self.call(name, bytes, numbers, limit).map_err(Fault::into_error)
    }

    /// Has the module read what changes by itself, at most about once a second.
    fn poll(&mut self) {
        if self.polled.is_some_and(|t| t.elapsed() < POLL) || !matches!(*lock(&self.state), State::Running(_)) {
            return;
        }
        self.polled = Some(Instant::now());
        if let Err(e) = self.call("candela_poll", None, [0, 0], Limit::USUAL) {
            tracing::debug!("{:?}: {e:?}", self.info.name);
            self.reported = Reported::default();
        }
    }
}

impl Device for MakerDevice {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        self.description.capabilities()
    }

    fn set_zone_size(&mut self, zone: usize, led_count: usize) -> DeviceResult<()> {
        let Some([min, max]) = self.zones.get(zone).and_then(|z| z.resizable) else {
            return Err(DeviceError::Unsupported("zone is not resizable".into()));
        };
        let count = led_count.clamp(min, max);
        self.told("candela_resize", None, [zone as i32, count as i32], Limit::USUAL)?;
        // Unless the module described itself anew, only the number changed.
        if let Some(z) = self.described.get_mut(zone) {
            z.led_count = count;
            self.dress();
        }
        Ok(())
    }

    fn start(&mut self) -> DeviceResult<()> {
        if matches!(*lock(&self.state), State::Over(..)) {
            if self.crashes >= TRIES {
                return Err(DeviceError::NotAnswering(format!(
                    "{}'s module for this device keeps crashing. Going back to an older version of it may help \
                     (Modules, From manufacturers).",
                    self.info.vendor
                )));
            }
            let (sizes, options) = (self.sizes(), self.chosen());
            self.begin().map_err(Fault::into_error)?;
            // As the service had set it up.
            for (zone, count) in sizes {
                self.set_zone_size(zone, count)?;
            }
            for (key, value) in options {
                self.set_option(&key, &value)?;
            }
        }
        self.told("candela_start", None, [0, 0], Limit::USUAL)?;
        self.started = true;
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        let mut frame = std::mem::take(&mut self.frame);
        frame.clear();
        frame.extend(colors.iter().flat_map(|c| [c.r, c.g, c.b]));
        let done = self.told("candela_frame", Some(&frame), [0, 0], Limit::FRAME);
        self.frame = frame;
        done
    }

    fn keepalive(&mut self) -> DeviceResult<()> {
        self.told("candela_keepalive", None, [0, 0], Limit::USUAL)
    }

    fn lost_because(&self) -> Option<String> {
        self.lost.clone()
    }

    fn options(&self) -> Vec<DeviceOption> {
        self.description.options.clone()
    }

    fn drawing(&self) -> Option<Drawing> {
        self.drawing.clone()
    }

    fn packaged(&self) -> Option<Packaged> {
        Some(Packaged { product: self.product.id.clone(), hardware: self.description.hardware.clone() })
    }

    fn page(&self) -> Option<Arc<Page>> {
        self.page.clone()
    }

    fn press(&mut self, button: &str) -> DeviceResult<()> {
        if !self.on_page(|i| matches!(i, Item::Button { key, .. } if key == button)) {
            return Err(DeviceError::Unsupported(format!("no button {button}")));
        }
        self.told("candela_press", Some(button.as_bytes()), [0, 0], Limit::USUAL)
    }

    fn draw(&mut self, area: &str) -> DeviceResult<Vec<Shape>> {
        if !self.on_page(|i| matches!(i, Item::Area { id, .. } if id == area)) {
            return Err(DeviceError::Unsupported(format!("no drawing area {area}")));
        }
        self.drawn = None;
        self.told("candela_draw", Some(area.as_bytes()), [0, 0], Limit::FRAME)?;
        let Some(json) = self.drawn.take() else { return Ok(Vec::new()) };
        crate::page::shapes(&json, |name| self.pictures.get(name).cloned()).map_err(DeviceError::Protocol)
    }

    fn touch(&mut self, touch: &Touch) -> DeviceResult<()> {
        let Some((width, height)) = self.page.iter().flat_map(|p| &p.sections).flat_map(|s| &s.items).find_map(|i| match i {
            Item::Area { id, width, height, touch: true, .. } if *id == touch.area => Some((f32::from(*width), f32::from(*height))),
            _ => None,
        }) else {
            return Err(DeviceError::Unsupported(format!("nothing to touch in {}", touch.area)));
        };
        let what = match touch.what {
            TouchKind::Down => "down",
            TouchKind::Move => "move",
            TouchKind::Up => "up",
        };
        // (A drag may end outside.)
        let on = |v: f32, most: f32| if v.is_finite() { v.clamp(0.0, most) } else { 0.0 };
        let said = format!("area={}\nwhat={what}\nx={:.1}\ny={:.1}", touch.area, on(touch.x, width), on(touch.y, height));
        self.told("candela_touch", Some(said.as_bytes()), [0, 0], Limit::USUAL)
    }

    fn set_option(&mut self, key: &str, value: &Value) -> DeviceResult<()> {
        let Some(at) = self.description.options.iter().position(|o| o.key == key) else {
            return Err(DeviceError::Unsupported(format!("no option {key}")));
        };
        let value = self.description.options[at].fit(value)?;
        // Plain text: 80, true, Quiet, #ff8800.
        let said = format!("{key}={}", value.as_str().map_or_else(|| value.to_string(), str::to_string));
        self.told("candela_option", Some(said.as_bytes()), [0, 0], Limit::USUAL)?;
        if let Some(o) = self.description.options.iter_mut().find(|o| o.key == key) {
            o.value = value;
        }
        Ok(())
    }

    fn refresh(&mut self) -> DeviceResult<()> {
        self.polled = None;
        self.poll();
        Ok(())
    }

    fn battery(&self) -> Option<Battery> {
        self.reported.battery.as_ref().map(|b| Battery { percent: b.percent.min(100), charging: b.charging })
    }

    fn warning(&self) -> Option<String> {
        self.reported.warning.as_ref().map(|w| crate::plain(w, 300)).filter(|w| !w.is_empty())
    }

    fn fan_channels(&self) -> Vec<FanChannel> {
        self.fans.clone()
    }

    fn set_fan(&mut self, channel: &str, set: FanSet) -> DeviceResult<()> {
        let Some(i) = self.fans.iter().position(|c| c.id == channel) else {
            return Err(DeviceError::Unsupported(format!("no fan channel {channel}")));
        };
        match set {
            FanSet::Duty(duty) => {
                // Candela's limits, not the module's: never below a pump's lowest speed.
                let duty = self.fans[i].clamp(duty);
                let duty = if self.fans[i].kind == FanKind::Pump { duty.ceil() } else { duty.round() };
                self.held[i] = true;
                self.told("candela_fan", None, [i as i32, duty as i32], Limit::USUAL)
            }
            FanSet::Hardware if self.fans[i].can_hand_back => {
                self.told("candela_fan", None, [i as i32, -1], Limit::USUAL)?;
                self.held[i] = false;
                Ok(())
            }
            FanSet::Hardware => Err(DeviceError::Unsupported("nothing takes this fan over".into())),
            FanSet::Release => {
                self.held[i] = false;
                Ok(())
            }
        }
    }

    fn fan_readings(&mut self) -> Vec<FanReading> {
        self.poll();
        self.fans
            .iter()
            .map(|c| {
                let r = self.reported.fans.iter().find(|r| r.id == c.id);
                let percent = r.and_then(|r| r.percent).filter(|p| (0.0..=100.0).contains(p));
                FanReading::new(&c.id, r.and_then(|r| r.rpm).filter(|_| c.has_rpm), percent)
            })
            .collect()
    }

    /// The package's safe messages, without its module.
    fn rescue_fans(&mut self, sets: &[(String, FanSet)]) -> Vec<(String, DeviceResult<()>)> {
        sets.iter()
            .map(|(channel, _)| {
                let done = match self.fans.iter().position(|c| c.id == *channel) {
                    Some(i) => self.make_safe(i),
                    None => Err(DeviceError::Unsupported(format!("no fan channel {channel}"))),
                };
                (channel.clone(), done)
            })
            .collect()
    }

    fn sensor_readings(&mut self) -> Vec<SensorReading> {
        self.poll();
        self.reported
            .sensors
            .iter()
            .take(MAX_SENSORS)
            .filter(|s| s.value.is_finite() && check_id("sensor", &s.id).is_ok())
            .map(|s| {
                let id = format!("{}/{}", self.info.id, s.id);
                SensorReading::new(id, self.info.name.clone(), s.kind, crate::plain(&s.name, 60), s.value)
            })
            .collect()
    }

    fn stop(&mut self) -> DeviceResult<()> {
        // A device whose module is over can't be told anything; its fans are safe already.
        if !std::mem::take(&mut self.started) {
            return Ok(());
        }
        self.told("candela_stop", None, [0, 0], Limit::USUAL)
    }
}

impl MakerDevice {
    fn on_page(&self, is: impl Fn(&Item) -> bool) -> bool {
        self.page.iter().flat_map(|p| &p.sections).flat_map(|s| &s.items).any(is)
    }

    /// The numbers of LEDs that were set.
    fn sizes(&self) -> Vec<(usize, usize)> {
        self.described.iter().enumerate().filter(|(_, z)| z.resizable.is_some()).map(|(i, z)| (i, z.led_count)).collect()
    }

    /// The options as they are set, but for those the device keeps itself.
    fn chosen(&self) -> Vec<(String, Value)> {
        self.description
            .options
            .iter()
            .filter(|o| !o.on_device && o.value != o.default)
            .map(|o| (o.key.clone(), o.value.clone()))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::package::{MANIFEST, tests::seal};
    use crate::practice::{Practice, file_name};
    use crate::sign::SecretKey;
    use serde_json::json;
    use std::collections::VecDeque;
    use std::sync::Mutex;

    type Got = Arc<Mutex<VecDeque<Vec<u8>>>>;

    const EXAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../makers/example");

    /// The example's package, with another module if there is one (which has no page then).
    fn package(module: Option<&str>) -> Package {
        let mut files = crate::folder::files(EXAMPLE.as_ref()).unwrap();
        if let Some(m) = module {
            let mut manifest: Value = serde_json::from_slice(&files[MANIFEST]).unwrap();
            for key in ["page", "update", "screens"] {
                manifest["products"][0].as_object_mut().unwrap().remove(key);
            }
            files.insert(MANIFEST.into(), manifest.to_string().into_bytes());
            files.insert("hub.wasm".into(), wat::parse_str(m).unwrap());
        }
        Package::open(&seal(&SecretKey::new().unwrap(), &files)).unwrap()
    }

    fn found() -> Found {
        let serial = Some("S1\n".into());
        Found { id: "maker_example-1".into(), location: "usb".into(), serial, vid: 0x1209, pid: 1, ..Default::default() }
    }

    fn open(p: &Package) -> (Result<MakerDevice, String>, Got) {
        let io = Practice::new(p.file(&file_name("hub_pro"))).unwrap();
        let got = io.got.clone();
        (MakerDevice::open(p, &p.manifest.products[0], found(), io, true), got)
    }

    /// The messages since this was last asked, each without its report id and what
    /// follows byte `n`.
    fn sent(got: &Got, n: usize) -> Vec<Vec<u8>> {
        got.lock().unwrap().drain(..).map(|m| m[1..=n].to_vec()).collect()
    }

    #[test]
    fn the_example_is_a_device_like_any_other() {
        let p = package(None);
        let (d, got) = open(&p);
        let mut d = d.unwrap();
        let info = d.info();
        assert_eq!((info.driver.as_str(), info.vendor.as_str(), info.name.as_str()), ("maker_example", "Example Lighting", "Hub Pro"));
        assert_eq!(info.firmware.as_deref(), Some("1.3.0"));
        assert_eq!((d.zones().len(), d.total_leds()), (2, 120));
        assert_eq!(sent(&got, 1), [[0x80]]);

        d.start().unwrap();
        assert_eq!(sent(&got, 2), [[0xA2, 1]]);
        d.write_frame(&[Rgb { r: 200, g: 100, b: 0 }; 120]).unwrap();
        let frame = sent(&got, 6);
        assert_eq!(frame.len(), 7);
        assert_eq!(frame[4], [0xA0, 1, 20, 20, 200, 100]);

        d.set_option("brightness", &json!(50)).unwrap();
        d.write_frame(&[Rgb { r: 200, g: 100, b: 0 }; 120]).unwrap();
        assert_eq!(sent(&got, 6)[0], [0xA0, 0, 0, 20, 100, 50]);
        assert_eq!(d.options()[0].value, json!(50));
        assert!(d.set_option("brightness", &json!("bright")).is_err());
        assert!(d.set_option("volume", &json!(1)).is_err());
        assert!(d.options()[1].value.is_null(), "a setting the hub keeps, not read yet");
        d.set_option("off_colour", &json!("#102030")).unwrap();
        assert_eq!(sent(&got, 4), [[0x5A, 0x10, 0x20, 0x30]]);

        d.set_zone_size(0, 500).unwrap();
        assert_eq!(d.zones()[0].led_count, 120, "no more than the module allows");
        d.write_frame(&[Rgb::BLACK; 180]).unwrap();
        assert_eq!(sent(&got, 1).len(), 6 + 3 + 1);
        assert!(d.set_zone_size(7, 5).is_err());

        let water = &d.sensor_readings()[0];
        assert_eq!((water.id.as_str(), water.value), ("maker_example-1/water", 31.0));
        let fans = d.fan_readings();
        assert_eq!((fans[0].rpm, fans[1].rpm, fans[1].duty), (Some(1200), Some(2800), Some(80.0)));
        assert_eq!(sent(&got, 1), [[0x81]], "read once for both");
        d.stop().unwrap();
        assert_eq!(sent(&got, 2), [[0xA2, 0]]);
    }

    #[test]
    fn the_examples_page_is_drawn_and_pressed() {
        use candela_core::page::Paint;
        let p = package(None);
        let (d, got) = open(&p);
        let mut d = d.unwrap();
        let page = d.page().unwrap();
        assert!(page.picture.as_deref().unwrap().starts_with("/api/makers/example/files/pictures/hub_pro.webp?v="));
        assert_eq!(page.sections.len(), 3);
        // Its LEDs are where the drawing has them, also with another number of them.
        let drawn = d.drawing().unwrap();
        assert_eq!((drawn.size_mm, drawn.leds.len()), ([160.0, 90.0], 120));
        assert_eq!(drawn.picture, page.picture);
        d.set_zone_size(1, 2).unwrap();
        let leds = d.drawing().unwrap().leds;
        assert_eq!((leds.len(), leds[60].x, leds[61].x, leds[61].y), (62, 44.0, 116.0, 81.0));
        assert_eq!(d.trouble(), None);
        sent(&got, 1);
        d.press("fill").unwrap();
        assert_eq!(sent(&got, 1), [[0xA5]]);
        assert!(d.press("empty").is_err(), "not on its page");
        let shapes = d.draw("power").unwrap();
        assert!(shapes.iter().any(|s| matches!(s, Shape::Rect { fill: Some(Paint::Panel), .. })));
        assert!(d.draw("other").is_err());
        // Dragging the line changes the setting it stands for.
        let touch = |what, x| Touch { area: "power".into(), what, x, y: 5.0 };
        d.touch(&touch(TouchKind::Down, 160.0)).unwrap();
        assert_eq!(d.options()[0].value, json!(100));
        d.touch(&touch(TouchKind::Up, 160.0)).unwrap();
        assert_eq!(d.options()[0].value, json!(50));
        assert_eq!(d.zones()[1].led_count, 2);
        d.touch(&touch(TouchKind::Up, -9e9)).unwrap();
        assert_eq!(d.options()[0].value, json!(10));
        assert!(d.touch(&Touch { area: "x".into(), ..touch(TouchKind::Up, 1.0) }).is_err());
    }

    #[test]
    fn a_pump_never_runs_slower_than_the_package_says() {
        let p = package(None);
        let (d, got) = open(&p);
        let mut d = d.unwrap();
        sent(&got, 1);
        for (channel, set, message) in [
            ("pump", 5.0, [0xA4, 1, 40]),
            ("pump", 0.0, [0xA4, 1, 40]),
            ("pump", 62.2, [0xA4, 1, 63]),
            ("fan", 5.0, [0xA4, 0, 20]),
            ("fan", 250.0, [0xA4, 0, 100]),
        ] {
            d.set_fan(channel, FanSet::Duty(set)).unwrap();
            assert_eq!(sent(&got, 3), [message], "{channel} at {set}");
        }
        d.set_fan("fan", FanSet::Hardware).unwrap();
        assert_eq!(sent(&got, 3), [[0xA4, 0, 0xFF]]);
        assert!(d.set_fan("pump", FanSet::Hardware).is_err(), "nothing takes it over");
        assert!(d.set_fan("other", FanSet::Duty(50.0)).is_err());
        // Without leave to drive them, there are none.
        let io = Practice::default();
        assert!(MakerDevice::open(&p, &p.manifest.products[0], found(), io, false).is_err(), "it doesn't answer");
        let io = Practice::new(p.file(&file_name("hub_pro"))).unwrap();
        assert!(MakerDevice::open(&p, &p.manifest.products[0], found(), io, false).unwrap().fan_channels().is_empty());
    }

    /// A module that crashes when a frame's first byte is 13, and else sends what it is
    /// told: `A2` and the zone's size at the start, `A4` with a fan's speed.
    const FRAGILE: &str = r#"(module
        (import "candela_1" "describe" (func $describe (param i32 i32) (result i32)))
        (import "candela_1" "send" (func $send (param i32 i32 i32) (result i32)))
        (memory (export "memory") 1)
        (global $size (mut i32) (i32.const 3))
        (data (i32.const 0) "{\"zones\":[{\"name\":\"A\",\"leds\":3,\"between\":[1,9]}]}")
        (func $tell (param i32 i32 i32) (result i32)
          (i32.store8 (i32.const 513) (local.get 0))
          (i32.store8 (i32.const 514) (local.get 1))
          (i32.store8 (i32.const 515) (local.get 2))
          (i32.lt_s (call $send (i32.const 0) (i32.const 512) (i32.const 65)) (i32.const 0)))
        (func (export "candela_buffer") (param i32) (result i32) i32.const 1024)
        (func (export "candela_open") (param i32) (result i32) (call $describe (i32.const 0) (i32.const 49)))
        (func (export "candela_resize") (param i32 i32) (result i32) (global.set $size (local.get 1)) i32.const 0)
        (func (export "candela_start") (result i32) (call $tell (i32.const 0xA2) (global.get $size) (i32.const 0)))
        (func (export "candela_fan") (param i32 i32) (result i32) (call $tell (i32.const 0xA4) (local.get 0) (local.get 1)))
        (func (export "candela_frame") (param i32) (result i32)
          (if (i32.eq (i32.load8_u (i32.const 1024)) (i32.const 13)) (then unreachable)) i32.const 0))"#;

    #[test]
    fn when_a_module_crashes_its_fans_are_made_safe_and_it_starts_again() {
        let bad = [Rgb { r: 13, g: 0, b: 0 }; 3];
        let (d, got) = open(&package(Some(FRAGILE)));
        let mut d = d.unwrap();
        d.set_zone_size(0, 7).unwrap();
        d.start().unwrap();
        d.set_fan("pump", FanSet::Duty(50.0)).unwrap();
        assert_eq!(sent(&got, 3), [[0xA2, 7, 0], [0xA4, 1, 50]]);
        for tried in 1..=TRIES {
            assert!(matches!(d.write_frame(&bad), Err(DeviceError::Protocol(e)) if e.contains("crashed")));
            // Only the pump was given a speed; the fan still has its own.
            let safe: &[[u8; 3]] = if tried == 1 { &[[0xA4, 1, 100]] } else { &[] };
            assert_eq!(sent(&got, 3), safe);
            assert!(d.write_frame(&bad).is_err(), "it isn't called again by itself");
            assert!(d.stop().is_ok());
            assert!(sent(&got, 3).is_empty());
            if tried < TRIES {
                d.start().unwrap();
                assert_eq!(sent(&got, 3), [[0xA2, 7, 0]], "with the size the user set");
                d.write_frame(&[Rgb::BLACK; 7]).unwrap();
            }
        }
        assert!(d.found.gave_up.load(Ordering::SeqCst));
        assert!(matches!(d.start(), Err(DeviceError::NotAnswering(e)) if e.contains("Example Lighting")));
        // Even then its fans can be made safe.
        assert!(d.rescue_fans(&[("fan".into(), FanSet::Hardware)])[0].1.is_ok());
        assert_eq!(sent(&got, 3), [[0xA4, 0, 0xFF]]);
    }

    #[test]
    fn a_safe_message_that_didnt_get_through_is_tried_again() {
        use candela_drivers::hid_util::HidIo;
        /// Takes nothing while it is told to.
        struct Deaf(Practice, Arc<AtomicBool>);
        impl HidIo for Deaf {
            fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
                if self.1.load(Ordering::SeqCst) { Err(DeviceError::Io("busy".into())) } else { self.0.write(data) }
            }
            fn read_timeout(&mut self, buf: &mut [u8], ms: i32) -> DeviceResult<usize> {
                self.0.read_timeout(buf, ms)
            }
            fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
                self.0.send_feature_report(data)
            }
            fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
                self.0.get_feature_report(buf)
            }
        }
        let p = package(Some(FRAGILE));
        let (io, deaf) = (Practice::default(), Arc::new(AtomicBool::new(false)));
        let got = io.got.clone();
        let io: Box<dyn HidIo> = Box::new(Deaf(io, Arc::clone(&deaf)));
        let mut d = MakerDevice::open(&p, &p.manifest.products[0], found(), io, true).unwrap();
        d.start().unwrap();
        d.set_fan("pump", FanSet::Duty(50.0)).unwrap();
        sent(&got, 3);
        deaf.store(true, Ordering::SeqCst);
        assert!(d.write_frame(&[Rgb { r: 13, g: 0, b: 0 }; 3]).is_err());
        assert!(sent(&got, 3).is_empty());
        deaf.store(false, Ordering::SeqCst);
        drop(d);
        assert_eq!(sent(&got, 3), [[0xA4, 1, 100]]);
    }

    #[test]
    fn a_device_that_doesnt_answer_is_no_fault_of_its_module() {
        use candela_drivers::hid_util::HidIo;
        /// Answers nothing while it is told to, and lets everybody wait for it.
        struct Hung(Practice, Arc<AtomicBool>);
        impl HidIo for Hung {
            fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
                self.write_within(data, Duration::from_millis(50))
            }
            fn write_within(&mut self, data: &[u8], limit: Duration) -> DeviceResult<usize> {
                if !self.1.load(Ordering::SeqCst) {
                    return self.0.write(data);
                }
                std::thread::sleep(limit);
                Err(DeviceError::Timeout)
            }
            fn read_timeout(&mut self, buf: &mut [u8], ms: i32) -> DeviceResult<usize> {
                self.0.read_timeout(buf, ms)
            }
            fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
                self.0.send_feature_report(data)
            }
            fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
                self.0.get_feature_report(buf)
            }
        }
        // Goes on sending until it got through.
        let stubborn = FRAGILE.replace(
            "(if (i32.eq (i32.load8_u (i32.const 1024)) (i32.const 13)) (then unreachable)) i32.const 0)",
            "(loop $l (br_if $l (call $tell (i32.const 0xA2) (i32.const 0) (i32.const 0)))) i32.const 0)",
        );
        assert_ne!(stubborn, FRAGILE);
        let p = package(Some(&stubborn));
        let (io, hung) = (Practice::default(), Arc::new(AtomicBool::new(false)));
        let got = io.got.clone();
        let io: Box<dyn HidIo> = Box::new(Hung(io, Arc::clone(&hung)));
        let mut d = MakerDevice::open(&p, &p.manifest.products[0], found(), io, true).unwrap();
        d.start().unwrap();
        d.set_fan("pump", FanSet::Duty(50.0)).unwrap();
        for _ in 0..=TRIES {
            hung.store(true, Ordering::SeqCst);
            assert!(matches!(d.write_frame(&[Rgb::BLACK; 3]), Err(DeviceError::Timeout)));
            assert!(matches!(d.write_frame(&[Rgb::BLACK; 3]), Err(DeviceError::Timeout)), "its module isn't called again");
            hung.store(false, Ordering::SeqCst);
            d.start().unwrap();
            d.write_frame(&[Rgb::BLACK; 3]).unwrap();
        }
        assert_eq!((d.crashes, d.found.gave_up.load(Ordering::SeqCst)), (0, false));
        // The pump, which nothing reached meanwhile, is made safe when the device closes.
        got.lock().unwrap().clear();
        hung.store(true, Ordering::SeqCst);
        assert!(d.write_frame(&[Rgb::BLACK; 3]).is_err());
        hung.store(false, Ordering::SeqCst);
        drop(d);
        assert_eq!(sent(&got, 3), [[0xA4, 1, 100]]);
    }

    #[test]
    fn a_rescue_runs_no_module() {
        let never = r#"(module (memory (export "memory") 1)
            (func (export "candela_buffer") (param i32) (result i32) unreachable)
            (func (export "candela_open") (param i32) (result i32) unreachable))"#;
        let p = package(Some(never));
        assert!(open(&p).0.is_err());
        let io = Practice::default();
        let got = io.got.clone();
        let mut d = MakerDevice::for_rescue(&p, &p.manifest.products[0], found(), io).unwrap();
        let sets = ["fan", "pump", "other"].map(|c| (c.to_string(), FanSet::Duty(100.0)));
        let done: Vec<bool> = d.rescue_fans(&sets).into_iter().map(|(_, r)| r.is_ok()).collect();
        assert_eq!(done, [true, true, false]);
        assert_eq!(sent(&got, 3), [[0xA4, 0, 0xFF], [0xA4, 1, 100]]);
    }

    #[test]
    fn what_a_module_says_about_its_device_is_checked() {
        let read = |v: Value| Description::read(v.to_string().as_bytes()).map(|(d, z)| (d.capabilities(), z));
        let zone = |v: Value| read(json!({ "zones": [v] }));
        let (c, z) = zone(json!({ "name": "Ring", "leds": 24, "layout": { "type": "ring" }, "place": [0.1, 0.1, 0.8, 0.8] })).unwrap();
        assert_eq!((z[0].led_count, z[0].layout.clone()), (24, ZoneLayout::Ring));
        assert_eq!(c, Capabilities::live(30.0));
        assert_eq!(read(json!({ "fps": 9999.0 })).unwrap().0, Capabilities::live(MAX_FPS));
        assert_eq!(read(json!({ "still_every_ms": 1 })).unwrap().0, Capabilities::still(Duration::from_secs(1)));
        zone(json!({ "name": "A", "leds": 2, "layout": { "type": "matrix", "width": 2, "height": 1, "map": [0, 1] } })).unwrap();
        for bad in [
            json!({ "name": "", "leds": 3 }),
            json!({ "name": "A", "leds": 0 }),
            json!({ "name": "A", "leds": 100_000 }),
            json!({ "name": "A", "leds": 3, "between": [4, 9] }),
            json!({ "name": "A", "leds": 3, "between": [1, 100_000] }),
            json!({ "name": "A", "leds": 3, "layout": { "type": "points", "points": [[0.0, 0.0]] } }),
            json!({ "name": "A", "leds": 2, "layout": { "type": "matrix", "width": 2, "height": 1, "map": [0, 5] } }),
            json!({ "name": "A", "leds": 2, "layout": { "type": "matrix", "width": 60000, "height": 60000, "map": [] } }),
            json!({ "name": "A", "leds": 3, "place": [0.5, 0.0, 0.9, 1.0] }),
            json!({ "name": "A", "leds": 3, "led_names": ["one"] }),
            json!({ "name": "A", "leds": 3, "speed": 1 }),
        ] {
            assert!(zone(bad.clone()).is_err(), "{bad}");
        }
        let option = |v: Value| read(json!({ "options": [v] }));
        let good = json!({ "key": "mode", "label": "Mode", "type": "choice", "options": ["Quiet", "Loud"], "value": "Quiet", "default": "Quiet" });
        option(good.clone()).unwrap();
        for (key, v) in [("value", json!("Fast")), ("default", json!(3)), ("options", json!([])), ("key", json!("../x")), ("group", json!("power")), ("for_now", json!(true))] {
            let mut bad = good.clone();
            bad[key] = v;
            assert!(option(bad.clone()).is_err(), "{bad}");
        }
        assert!(read(json!({ "zones": vec![json!({ "name": "A", "leds": 200 }); MAX_ZONES] })).is_err(), "too many LEDs together");
    }

    #[test]
    fn a_screen_shares_its_devices_module_and_ends_with_it() {
        let mut files = crate::folder::files(EXAMPLE.as_ref()).unwrap();
        let mut manifest: Value = serde_json::from_slice(&files[MANIFEST]).unwrap();
        let product = manifest["products"][0].as_object_mut().unwrap();
        for part in ["page", "update", "fans"] {
            product.remove(part);
        }
        product.insert("usb".into(), json!([{ "vid": "1209", "pid": "0001", "by": "bulk" }]));
        product.insert("messages".into(), json!([{ "report": "data", "starts": "FF D8", "length": 100_000 },
                                                 { "report": "data", "starts": "B1", "length": 3 }]));
        product.insert("screens".into(), json!([{ "id": "front", "name": "Front", "width": 64, "height": 64, "format": "jpeg", "fps": 10 }]));
        files.insert(MANIFEST.into(), manifest.to_string().into_bytes());
        // Sends its pictures as they are, and `B1 <screen> <brightness>`; anything else stops it.
        let module = |picture: &str| {
            wat::parse_str(format!(
                r#"(module (import "candela_1" "send" (func $send (param i32 i32 i32) (result i32)))
                (memory (export "memory") 4) (data (i32.const 0) "\b1")
                (func (export "candela_buffer") (param i32) (result i32) i32.const 1024)
                (func (export "candela_open") (param i32) (result i32) i32.const 0)
                {picture}
                (func (export "candela_screen") (param i32 i32) (result i32)
                  (i32.store8 (i32.const 1) (local.get 0)) (i32.store8 (i32.const 2) (local.get 1))
                  (i32.ne (call $send (i32.const 3) (i32.const 0) (i32.const 3)) (i32.const 3))))"#
            ))
            .unwrap()
        };
        let seal_with = |module: Vec<u8>| {
            let mut files = files.clone();
            files.insert("hub.wasm".into(), module);
            Package::open(&seal(&SecretKey::new().unwrap(), &files)).unwrap()
        };
        assert!(open(&seal_with(module(""))).0.err().unwrap().contains("candela_picture"));
        let shows = r#"(func (export "candela_picture") (param i32 i32) (result i32)
            (if (i32.eqz (i32.load8_u (i32.const 1024))) (then (unreachable)))
            (i32.ne (call $send (i32.const 3) (i32.const 1024) (local.get 0)) (local.get 0)))"#;
        let (d, got) = open(&seal_with(module(shows)));
        let mut d = d.unwrap();
        let screen = d.screens().remove(0);
        assert_eq!((screen.id().as_str(), screen.is_open()), ("maker_example-1:front", true));
        screen.set(Some(80)).unwrap();
        let picture = [&[0xFF, 0xD8][..], &[1; 90_000]].concat();
        screen.show(&picture).unwrap();
        screen.set(None).unwrap();
        let sent: Vec<_> = got.lock().unwrap().drain(..).map(|m| (m[0], m[1], m[2], m.len())).collect();
        assert_eq!(sent, [(0xB1, 0, 80, 3), (0xFF, 0xD8, 1, 90_002), (0xB1, 0, 0xFF, 3)]);
        assert!(screen.show(&[7, 7]).unwrap_err().to_string().contains("list"));
        // Its module crashes: the device notices, and starts it again for both.
        assert!(screen.show(&[0]).is_err() && screen.show(&picture).is_err());
        assert!(d.keepalive().is_err());
        d.start().unwrap();
        screen.show(&picture).unwrap();
        drop(d);
        assert!(!screen.is_open());
        assert!(matches!(screen.show(&picture), Err(DeviceError::Disconnected)));
    }
}
