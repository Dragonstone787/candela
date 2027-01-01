//! Parts on a controller's plain LED ports, for any driver: [`WithParts`] wraps a
//! device whose ports just send N colours down a wire (its zones that take an LED
//! count, or whose size the device reports) and gives it the shared channel setup
//! ([`crate::products::channels`]).
//!
//! The wrapped driver is left as it is: its protocol, its frames and its limits.
//! Choosing parts sets each port's LED total through the driver's own
//! [`Device::set_zone_size`] (where it refuses, so does the setup; a port whose
//! size the device decides is never resized), and only the zones the service sees,
//! their names and the drawing are made of the parts. The parts of a port are its
//! LEDs in the same order, so every frame is the one the driver got before for
//! the same LED total.

use crate::device::{
    Battery, Capabilities, CountPort, Device, DeviceError, DeviceInfo, DeviceOption, DeviceResult, Playback, Resend, Setup,
    Weight, ZoneInfo, count_white,
};
use crate::fan::{FanChannel, FanReading, FanSet};
use crate::own_effects::{OwnEffect, OwnPlay};
use crate::page::{Page, Shape, Touch};
use crate::products::channels::{ChannelLimit, ChannelsSetup, Limits, SETUP_KIND, base_model, frame_ma, keep_within};
use crate::products::component::{self, ComponentSet};
use crate::products::{Drawing, Model};
use crate::sensor::SensorReading;
use crate::sleep::{SleepLighting, SleepShow};
use crate::{LightCycle, Rgb};
use serde_json::Value;
use std::borrow::Cow;
use std::sync::Arc;

/// Which of a device's zones are ports, beyond those that take an LED count.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ports {
    /// Most LEDs on all ports together, where the controller has such a limit.
    pub total_leds: Option<usize>,
    /// Zones (by index) that are plain ports whose size the device decides: parts
    /// go on them up to that size; their size is never written.
    pub fixed: Vec<usize>,
    /// Only zones of this product (the catalogue id a zone names, such as
    /// `generic.argb_chain`) are ports: a cooler's stock fans take an LED count
    /// too, but aren't a plain port.
    pub only_product: Option<String>,
    /// The current the maker rates each port that takes an LED count for, in mA,
    /// where the maker names one.
    pub rated_ma: Option<u32>,
}

impl Ports {
    /// Every zone that takes an LED count is a port; no other limit.
    pub fn resizable() -> Self {
        Self::default()
    }

    pub fn with_total(mut self, total: Option<usize>) -> Self {
        self.total_leds = total;
        self
    }

    pub fn with_fixed(mut self, zones: Vec<usize>) -> Self {
        self.fixed = zones;
        self
    }

    pub fn only_product(mut self, id: &str) -> Self {
        self.only_product = Some(id.to_string());
        self
    }

    /// Every port that takes an LED count rated for `ma` mA by its maker.
    pub fn rated(mut self, ma: u32) -> Self {
        self.rated_ma = Some(ma);
        self
    }

    /// The channels of a device with these zones, and the zone of each.
    pub fn limits(&self, zones: &[ZoneInfo]) -> (Limits, Vec<usize>) {
        let mut channels = Vec::new();
        let mut at = Vec::new();
        for (i, z) in zones.iter().enumerate() {
            let limit = if self.fixed.contains(&i) {
                ChannelLimit {
                    name: z.name.clone(),
                    min_leds: 0,
                    max_leds: z.led_count,
                    fixed: true,
                    rated_ma: None,
                }
            } else if let Some([min, max]) = z.resizable
                && self.only_product.as_ref().is_none_or(|p| z.product.as_ref() == Some(p))
            {
                ChannelLimit {
                    name: z.name.clone(),
                    min_leds: min,
                    max_leds: max,
                    fixed: false,
                    rated_ma: self.rated_ma,
                }
            } else {
                continue;
            };
            channels.push(limit);
            at.push(i);
        }
        (Limits { channels, total_leds: self.total_leds }, at)
    }
}

/// A device with the shared channel setup on its plain ports.
pub struct WithParts {
    inner: Box<dyn Device>,
    ports: Ports,
    limits: Limits,
    /// The zone of each channel, in the inner device's zones.
    at: Vec<usize>,
    setup: ChannelsSetup,
    /// The zones and drawing made of the parts; `None` while every port is as the
    /// driver has it (one zone, its LED count set as before).
    composed: Option<Model>,
    /// The LEDs of a port are being counted ([`Device::count_leds`]).
    counting: Option<Counting>,
}

/// What the service sees while a port has another LED count for a moment, and what
/// the device shows.
struct Counting {
    port: usize,
    zones: Vec<ZoneInfo>,
    drawing: Option<Drawing>,
    total: usize,
    /// The LEDs the port had, and has now.
    had: usize,
    has: usize,
    frame: Vec<Rgb>,
}

impl WithParts {
    /// `inner` with the shared setup on its ports; `inner` unchanged when it has
    /// no ports, or a setup of its own.
    pub fn wrap(inner: Box<dyn Device>, ports: Ports) -> Box<dyn Device> {
        if inner.setup().is_some() {
            return inner;
        }
        if ports.limits(inner.zones()).1.is_empty() {
            return inner;
        }
        Box::new(Self::new(inner, ports))
    }

    /// `inner` with the shared setup on its ports (none: an empty setup).
    pub fn new(inner: Box<dyn Device>, ports: Ports) -> Self {
        let (limits, at) = ports.limits(inner.zones());
        let mut w = Self {
            inner,
            ports,
            limits,
            at,
            setup: ChannelsSetup::default(),
            composed: None,
            counting: None,
        };
        w.setup = ChannelsSetup::plain(&w.inner_sizes());
        w
    }

    /// The LEDs (from, to) of every port the user keeps within its rating, with the
    /// rating in mA: empty (and nothing allocated) while none is.
    fn kept(&self) -> Vec<(usize, usize, u32)> {
        let mut out = Vec::new();
        let zones = self.inner.zones();
        for (ci, &z) in self.at.iter().enumerate() {
            let (Some(rated), Some(true)) = (self.limits.channels[ci].rated_ma, self.setup.channels.get(ci).map(|c| c.keep_within)) else {
                continue;
            };
            let from: usize = zones[..z].iter().map(|z| z.led_count).sum();
            out.push((from, from + zones[z].led_count, rated));
        }
        out
    }

    /// The LEDs each port has in the inner device now.
    fn inner_sizes(&self) -> Vec<usize> {
        let zones = self.inner.zones();
        self.at.iter().map(|&z| zones.get(z).map_or(0, |z| z.led_count)).collect()
    }

    /// Builds the zones and drawing of `setup` on the inner device as it is.
    fn compose(&self, setup: &ChannelsSetup, set: &ComponentSet) -> Option<Model> {
        setup.any_composed(&self.limits).then(|| {
            let info = self.inner.info();
            let base = base_model(info.kind, self.inner.zones(), self.inner.drawing());
            setup.compose(&base, &self.at, &self.limits, set)
        })
    }

    /// Applies `setup` (checked against the limits): resizes the ports whose total
    /// changed through the driver, putting back what it had if one refuses. Ports
    /// that shrink go first, so a controller with a limit on all ports together
    /// takes a setup that fits once every port has its new size.
    fn apply(&mut self, setup: ChannelsSetup, set: &ComponentSet) -> DeviceResult<()> {
        let totals = setup.totals(&self.limits, set);
        let before = self.inner_sizes();
        let mut changed = Vec::new();
        let mut failed = None;
        let mut order: Vec<usize> = (0..totals.len().min(before.len()))
            .filter(|&ci| !self.limits.channels[ci].fixed && totals[ci] != before[ci])
            .collect();
        order.sort_by_key(|&ci| totals[ci] > before[ci]);
        for ci in order {
            let want = totals[ci];
            match self.inner.set_zone_size(self.at[ci], want) {
                Ok(()) => changed.push(ci),
                Err(e) => {
                    failed = Some(DeviceError::Unsupported(format!("{}: {}", self.limits.channels[ci].name, reason(e))));
                    break;
                }
            }
        }
        if let Some(e) = failed {
            for ci in changed.into_iter().rev() {
                let _ = self.inner.set_zone_size(self.at[ci], before[ci]);
            }
            return Err(e);
        }
        self.composed = self.compose(&setup, set);
        self.setup = setup;
        Ok(())
    }

    /// The most LEDs port `ci` can have while its LEDs are counted, or why they
    /// can't be.
    fn countable(&self, ci: usize) -> Result<usize, String> {
        let limit = &self.limits.channels[ci];
        if limit.fixed {
            return if limit.max_leds > 0 { Ok(limit.max_leds) } else { Err("the controller says it has no LEDs".into()) };
        }
        let lent = self.inner.lend_ports()?;
        // As they are without the counting.
        let mut sizes = self.inner_sizes();
        if let Some(c) = &self.counting {
            sizes[c.port] = c.had;
        }
        let had = sizes[ci];
        let others = sizes.iter().sum::<usize>() - had;
        let together = lent.min(self.limits.total_leds.unwrap_or(usize::MAX));
        // A port that has more LEDs than its share keeps them.
        let max = limit.max_leds.min(together.saturating_sub(others)).max(had);
        if max == 0 { Err("the other ports use all the LEDs this controller takes".into()) } else { Ok(max) }
    }

    /// Ends the counting: the port gets its LED count back. `dark` turns its LEDs off
    /// first, as an LED beyond that count would stay lit.
    fn end_count(&mut self, dark: bool) -> DeviceResult<()> {
        let Some(mut c) = self.counting.take() else { return Ok(()) };
        let mut r = Ok(());
        if dark {
            c.frame.fill(Rgb::BLACK);
            r = self.inner.write_frame(&c.frame);
        }
        if c.has != c.had {
            r = self.inner.set_zone_size(self.at[c.port], c.had).and(r);
        }
        self.inner.forget_shown();
        r
    }

    /// After something that may change the inner device's zones (an option, a
    /// refresh): its ports are read again, and the setup is applied again if it
    /// still fits, else the ports are taken as they are.
    fn resync(&mut self) {
        let (limits, at) = self.ports.limits(self.inner.zones());
        let set = component::registry();
        if limits == self.limits && at == self.at {
            if self.setup.leds(&set).len() == self.at.len() {
                self.composed = self.compose(&self.setup, &set);
            }
            return;
        }
        self.limits = limits;
        self.at = at;
        let again = ChannelsSetup::parse(&self.setup.to_value(), &self.limits, &set);
        if !again.is_ok_and(|s| self.apply(s, &set).is_ok()) {
            self.setup = ChannelsSetup::plain(&self.inner_sizes());
            self.composed = None;
        }
    }
}

/// `colors` with the LEDs of each of `kept` (from, to, rating in mA) dimmed where
/// they would ask their port for more than its rating; borrowed when none would.
fn within<'a>(kept: &[(usize, usize, u32)], colors: &'a [Rgb]) -> Cow<'a, [Rgb]> {
    let mut out = Cow::Borrowed(colors);
    for &(from, to, rated) in kept {
        let to = to.min(colors.len());
        if from < to && frame_ma(&colors[from..to]) > rated as f32 {
            keep_within(&mut out.to_mut()[from..to], rated);
        }
    }
    out
}

/// A driver's refusal without the kind of error in front.
fn reason(e: DeviceError) -> String {
    match e {
        DeviceError::Unsupported(m) => m,
        other => other.to_string(),
    }
}

impl Device for WithParts {
    fn info(&self) -> &DeviceInfo {
        self.inner.info()
    }

    fn zones(&self) -> &[ZoneInfo] {
        if let Some(c) = &self.counting {
            return &c.zones;
        }
        match &self.composed {
            Some(m) => &m.zones,
            None => self.inner.zones(),
        }
    }

    fn capabilities(&self) -> Capabilities {
        self.inner.capabilities()
    }

    fn set_zone_size(&mut self, zone: usize, led_count: usize) -> DeviceResult<()> {
        let _ = self.end_count(true);
        if self.composed.is_some() {
            return Err(DeviceError::Unsupported(
                "the ports follow their setup: change the parts on them in LED layout".into(),
            ));
        }
        self.inner.set_zone_size(zone, led_count)?;
        self.setup = ChannelsSetup::plain(&self.inner_sizes());
        Ok(())
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.inner.start()
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        if let Some(c) = &self.counting {
            return self.inner.write_frame(&c.frame);
        }
        let kept = self.kept();
        match within(&kept, colors) {
            Cow::Borrowed(c) => self.inner.write_frame(c),
            Cow::Owned(c) => self.inner.write_frame(&c),
        }
    }

    fn write_frame_fresh(&mut self, colors: &[Rgb], fresher: &mut dyn FnMut() -> Option<Vec<Rgb>>) -> DeviceResult<()> {
        if let Some(c) = &self.counting {
            return self.inner.write_frame(&c.frame);
        }
        let kept = self.kept();
        if kept.is_empty() {
            return self.inner.write_frame_fresh(colors, fresher);
        }
        let first = within(&kept, colors).into_owned();
        let mut fresh = || fresher().map(|f| within(&kept, &f).into_owned());
        self.inner.write_frame_fresh(&first, &mut fresh)
    }

    fn own_effects(&self) -> Vec<OwnEffect> {
        self.inner.own_effects()
    }

    fn play_own(&mut self, play: &OwnPlay) -> DeviceResult<()> {
        self.inner.play_own(play)
    }

    fn keepalive(&mut self) -> DeviceResult<()> {
        self.inner.keepalive()
    }

    fn resend(&self) -> Resend {
        self.inner.resend()
    }

    fn forget_shown(&mut self) {
        self.inner.forget_shown();
    }

    fn lost_because(&self) -> Option<String> {
        self.inner.lost_because()
    }

    fn options(&self) -> Vec<DeviceOption> {
        self.inner.options()
    }

    fn set_option(&mut self, key: &str, value: &Value) -> DeviceResult<()> {
        let _ = self.end_count(true);
        let r = self.inner.set_option(key, value);
        self.resync();
        r
    }

    fn set_option_for_now(&mut self, key: &str, value: &Value) -> DeviceResult<()> {
        self.inner.set_option_for_now(key, value)
    }

    fn refresh_for_now(&mut self) -> DeviceResult<()> {
        self.inner.refresh_for_now()
    }

    fn times_back(&self) -> u32 {
        self.inner.times_back()
    }

    fn itself(&self) -> String {
        self.inner.itself()
    }

    fn drawing(&self) -> Option<Drawing> {
        if let Some(c) = &self.counting {
            return c.drawing.clone();
        }
        match &self.composed {
            Some(m) => Some(m.drawing.clone()),
            None => self.inner.drawing(),
        }
    }

    fn setup(&self) -> Option<Setup> {
        if self.at.is_empty() {
            // No port now (a cooler set to its stock fans): no setup.
            return None;
        }
        let set = component::registry();
        Some(Setup {
            kind: SETUP_KIND.to_string(),
            value: self.setup.to_value(),
            limits: self.setup.editor_limits(&self.limits, &set),
            warnings: self.setup.warnings(&self.limits, &set),
        })
    }

    fn set_setup(&mut self, value: &Value) -> DeviceResult<()> {
        if self.at.is_empty() {
            return Err(DeviceError::Unsupported("this device has no plain LED port now".into()));
        }
        let set = component::registry();
        let setup = ChannelsSetup::parse(value, &self.limits, &set).map_err(DeviceError::Unsupported)?;
        let _ = self.end_count(true);
        self.apply(setup, &set)
    }

    fn count_ports(&self) -> Vec<CountPort> {
        (0..self.at.len())
            .map(|ci| match self.countable(ci) {
                Ok(max) => CountPort { max, cant: None },
                Err(why) => CountPort { max: 0, cant: Some(why) },
            })
            .collect()
    }

    fn count_leds(&mut self, port: Option<(usize, usize)>) -> DeviceResult<()> {
        let Some((port, leds)) = port else {
            return self.end_count(true);
        };
        if port >= self.at.len() {
            return Err(DeviceError::Unsupported(format!("no port {port}")));
        }
        let max = self.countable(port).map_err(DeviceError::Unsupported)?;
        if leds > max {
            return Err(DeviceError::Unsupported(format!("{leds} LEDs: {} takes {max}", self.limits.channels[port].name)));
        }
        if self.counting.as_ref().is_some_and(|c| c.port != port) {
            self.end_count(true)?;
        }
        if self.counting.is_none() {
            let had = self.inner_sizes()[port];
            let c = Counting {
                port,
                zones: self.zones().to_vec(),
                drawing: self.drawing(),
                total: self.total_leds(),
                had,
                has: max,
                frame: Vec::new(),
            };
            if max != had {
                self.inner.set_zone_size(self.at[port], max)?;
            }
            self.inner.forget_shown();
            self.counting = Some(c);
        }
        let total = self.inner.total_leds();
        let before: usize = self.inner.zones()[..self.at[port]].iter().map(|z| z.led_count).sum();
        let mut frame = vec![Rgb::BLACK; total];
        frame[before..before + leds].fill(count_white(leds));
        let r = self.inner.write_frame(&frame);
        if let Some(c) = &mut self.counting {
            c.frame = frame;
        }
        if r.is_err() {
            let _ = self.end_count(false);
        }
        r
    }

    fn refresh(&mut self) -> DeviceResult<()> {
        let _ = self.end_count(true);
        let r = self.inner.refresh();
        self.resync();
        r
    }

    fn detection(&self) -> crate::attached::Detection {
        self.inner.detection()
    }

    fn detect_attached(&mut self) -> DeviceResult<crate::attached::Attached> {
        let _ = self.end_count(true);
        self.inner.detect_attached()
    }

    fn keeps_keys(&mut self) -> Option<Box<dyn crate::keymap::KeepsKeys + '_>> {
        self.inner.keeps_keys()
    }

    fn hears_keys(&self) -> Option<std::sync::Arc<dyn crate::heard::HearsKeys>> {
        self.inner.hears_keys()
    }

    fn battery(&self) -> Option<Battery> {
        self.inner.battery()
    }

    fn facts(&self) -> crate::device::Facts {
        self.inner.facts()
    }

    fn packaged(&self) -> Option<crate::device::Packaged> {
        self.inner.packaged()
    }

    fn page(&self) -> Option<Arc<Page>> {
        self.inner.page()
    }

    fn press(&mut self, button: &str) -> DeviceResult<()> {
        self.inner.press(button)
    }

    fn draw(&mut self, area: &str) -> DeviceResult<Vec<Shape>> {
        self.inner.draw(area)
    }

    fn touch(&mut self, touch: &Touch) -> DeviceResult<()> {
        self.inner.touch(touch)
    }

    fn plays_cycles(&self) -> bool {
        self.inner.plays_cycles()
    }

    fn offer_cycle(&mut self, cycle: Result<LightCycle, String>) -> DeviceResult<()> {
        if self.counting.is_some() {
            return Ok(());
        }
        self.inner.offer_cycle(cycle)
    }

    fn frames_as_they_come(&self) -> bool {
        self.inner.frames_as_they_come()
    }

    fn playback(&self) -> Option<Playback> {
        self.inner.playback()
    }

    fn warning(&self) -> Option<String> {
        self.inner.warning()
    }

    fn warning_weight(&self) -> Weight {
        self.inner.warning_weight()
    }

    fn fans_left_to(&self) -> Option<String> {
        self.inner.fans_left_to()
    }

    fn upload_loop(&mut self, frames: &[Vec<Rgb>], frame_interval_ms: u32) -> DeviceResult<()> {
        self.end_count(true)?;
        self.inner.upload_loop(frames, frame_interval_ms)
    }

    fn fan_channels(&self) -> Vec<FanChannel> {
        self.inner.fan_channels()
    }

    fn set_fan(&mut self, channel: &str, set: FanSet) -> DeviceResult<()> {
        self.inner.set_fan(channel, set)
    }

    fn fan_readings(&mut self) -> Vec<FanReading> {
        self.inner.fan_readings()
    }

    /// The wrapped driver's rescue, its own where it has one.
    fn rescue_fans(&mut self, sets: &[(String, FanSet)]) -> Vec<(String, DeviceResult<()>)> {
        self.inner.rescue_fans(sets)
    }

    fn sensor_readings(&mut self) -> Vec<SensorReading> {
        self.inner.sensor_readings()
    }

    fn tell_temperatures(&mut self, cpu: Option<f32>, gpu: Option<f32>) {
        self.inner.tell_temperatures(cpu, gpu);
    }

    fn sleep_lighting(&self) -> SleepLighting {
        self.inner.sleep_lighting()
    }

    fn show_sleep(&mut self, show: &SleepShow<'_>) -> DeviceResult<()> {
        let _ = self.end_count(true);
        self.inner.show_sleep(show)
    }

    fn store_sleep_effect(&mut self, id: &str) -> DeviceResult<()> {
        let _ = self.end_count(true);
        self.inner.store_sleep_effect(id)
    }

    fn stop(&mut self) -> DeviceResult<()> {
        let _ = self.end_count(true);
        self.inner.stop()
    }

    fn total_leds(&self) -> usize {
        self.counting.as_ref().map_or_else(|| self.inner.total_leds(), |c| c.total)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::own_effects::OwnKind;
    use crate::virtual_device::VirtualDevice;
    use crate::{DeviceKind, ZoneLayout};
    use serde_json::json;
    use std::sync::{Arc, Mutex};

    /// A board with an onboard zone and two headers of up to 100 LEDs, 150
    /// together, which logs what it is told.
    struct Board {
        info: DeviceInfo,
        zones: Vec<ZoneInfo>,
        log: Arc<Mutex<Vec<String>>>,
        lends: Result<usize, String>,
        /// The last frame it was sent.
        last: Arc<Mutex<Vec<Rgb>>>,
    }

    impl Board {
        fn new(log: Arc<Mutex<Vec<String>>>) -> Self {
            Self {
                info: DeviceInfo {
                    id: "t:board".into(),
                    name: "Test board".into(),
                    vendor: "Test".into(),
                    kind: DeviceKind::Motherboard,
                    driver: "test".into(),
                    location: String::new(),
                    serial: None,
                    firmware: None,
                    product: None,
                },
                zones: vec![
                    ZoneInfo::new("Onboard", 4, ZoneLayout::Linear),
                    ZoneInfo::new("Header 1", 0, ZoneLayout::Linear).resizable(0, 100),
                    ZoneInfo::new("Header 2", 0, ZoneLayout::Linear).resizable(0, 100),
                ],
                log,
                lends: Ok(150),
                last: Arc::default(),
            }
        }
    }

    impl Device for Board {
        fn info(&self) -> &DeviceInfo {
            &self.info
        }
        fn zones(&self) -> &[ZoneInfo] {
            &self.zones
        }
        fn capabilities(&self) -> Capabilities {
            Capabilities::live(30.0)
        }
        fn set_zone_size(&mut self, zone: usize, led_count: usize) -> DeviceResult<()> {
            let others: usize = self.zones[1..].iter().enumerate().filter(|(i, _)| i + 1 != zone).map(|(_, z)| z.led_count).sum();
            if others + led_count > 150 {
                return Err(DeviceError::Unsupported("the headers take at most 150 LEDs together".into()));
            }
            self.log.lock().unwrap().push(format!("resize {zone} {led_count}"));
            self.zones[zone].led_count = led_count;
            Ok(())
        }
        fn lend_ports(&self) -> Result<usize, String> {
            self.lends.clone()
        }
        fn facts(&self) -> crate::device::Facts {
            crate::device::Facts { link: Some(crate::device::Link::Cable), coolant: false }
        }
        fn start(&mut self) -> DeviceResult<()> {
            Ok(())
        }
        fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
            assert_eq!(colors.len(), self.total_leds());
            *self.last.lock().unwrap() = colors.to_vec();
            let lit = colors.iter().filter(|c| **c != Rgb::BLACK).count();
            let first = colors.iter().position(|c| *c != Rgb::BLACK);
            self.log.lock().unwrap().push(match first {
                Some(at) => format!("frame {}: {lit} from {at}", colors.len()),
                None => format!("frame {}", colors.len()),
            });
            Ok(())
        }
        fn stop(&mut self) -> DeviceResult<()> {
            Ok(())
        }
        fn rescue_fans(&mut self, sets: &[(String, FanSet)]) -> Vec<(String, DeviceResult<()>)> {
            sets.iter()
                .map(|(channel, set)| {
                    self.log.lock().unwrap().push(format!("rescue {channel} {set:?}"));
                    (channel.clone(), Ok(()))
                })
                .collect()
        }
    }

    fn wrapped() -> (WithParts, Arc<Mutex<Vec<String>>>) {
        let log = Arc::new(Mutex::new(Vec::new()));
        (WithParts::new(Box::new(Board::new(Arc::clone(&log))), Ports::resizable()), log)
    }

    #[test]
    fn what_the_driver_states_of_its_device_is_passed_on() {
        let (d, _) = wrapped();
        assert_eq!(d.facts().link, Some(crate::device::Link::Cable));
    }

    #[test]
    fn parts_set_the_headers_through_the_drivers_resize_and_only_name_the_zones() {
        let (mut d, log) = wrapped();
        let setup = d.setup().unwrap();
        assert_eq!(setup.kind, SETUP_KIND);
        assert_eq!(setup.limits["channels"], json!(["Header 1", "Header 2"]));
        d.set_setup(&json!({ "channels": [{ "devices": [{ "component": "generic.argb.fan120_8", "count": 3 }, { "leds": 6 }] }] })).unwrap();
        assert_eq!(*log.lock().unwrap(), ["resize 1 30"]);
        let names: Vec<(&str, usize)> = d.zones().iter().map(|z| (z.name.as_str(), z.led_count)).collect();
        assert_eq!(
            names,
            [
                ("Onboard", 4),
                ("Header 1 · 1 · ARGB fan 120 mm, 8 LEDs", 8),
                ("Header 1 · 2 · ARGB fan 120 mm, 8 LEDs", 8),
                ("Header 1 · 3 · ARGB fan 120 mm, 8 LEDs", 8),
                ("Header 1 · 4 · LED strip (6 LEDs)", 6),
                ("Header 2", 0),
            ]
        );
        assert!(d.zones().iter().all(|z| z.resizable.is_none()));
        assert_eq!(d.total_leds(), 34);
        assert!(d.drawing().is_some());
        d.write_frame(&[Rgb::BLACK; 34]).unwrap();
        assert_eq!(log.lock().unwrap().last().unwrap(), "frame 34");
        assert!(d.set_zone_size(5, 10).unwrap_err().to_string().contains("follow their setup"));
        // Back to LED counts: the driver's own zones.
        d.set_setup(&json!({ "channels": [{ "devices": [{ "leds": 12 }] }, { "devices": [{ "leds": 3 }] }] })).unwrap();
        assert_eq!(d.zones().len(), 3);
        assert_eq!(d.zones()[1].resizable, Some([0, 100]));
        assert_eq!(d.zones().iter().map(|z| z.led_count).collect::<Vec<_>>(), [4, 12, 3]);
        assert!(d.drawing().is_none(), "no drawing of its own, as before");
    }

    #[test]
    fn a_refused_resize_puts_back_what_was_changed() {
        let (mut d, log) = wrapped();
        d.set_zone_size(2, 60).unwrap();
        assert_eq!(d.setup().unwrap().value, json!({ "channels": [{ "devices": [] }, { "devices": [{ "leds": 60 }] }] }), "the setup mirrors LED counts");
        let e = d
            .set_setup(&json!({ "channels": [{ "devices": [{ "leds": 80 }] }, { "devices": [{ "leds": 90 }] }] }))
            .unwrap_err()
            .to_string();
        assert!(e.contains("Header 2: the headers take at most 150"), "{e}");
        assert_eq!(*log.lock().unwrap(), ["resize 2 60", "resize 1 80", "resize 1 0"]);
        assert_eq!(d.zones().iter().map(|z| z.led_count).collect::<Vec<_>>(), [4, 0, 60]);
        let e = d.set_setup(&json!({ "channels": [{ "devices": [{ "leds": 101 }] }] })).unwrap_err().to_string();
        assert!(e.contains("1 over the 100"), "{e}");
    }

    #[test]
    fn parts_moved_between_ports_shrink_one_before_the_other_grows() {
        let (mut d, log) = wrapped();
        d.set_setup(&json!({ "channels": [{ "devices": [{ "leds": 50 }] }, { "devices": [{ "leds": 100 }] }] })).unwrap();
        log.lock().unwrap().clear();
        // 150 together before and after: header 2 gives up 50 first.
        d.set_setup(&json!({ "channels": [{ "devices": [{ "leds": 100 }] }, { "devices": [{ "leds": 50 }] }] })).unwrap();
        assert_eq!(*log.lock().unwrap(), ["resize 2 50", "resize 1 100"]);
        assert_eq!(d.zones().iter().map(|z| z.led_count).collect::<Vec<_>>(), [4, 100, 50]);
    }

    #[test]
    fn its_own_effects_are_the_wrapped_devices() {
        let own = vec![OwnEffect::new("Breathing", OwnKind::Breathing, 1)];
        let header = ZoneInfo::new("Header", 4, ZoneLayout::Linear).resizable(0, 100);
        let board = VirtualDevice::new("board", "Board", DeviceKind::Motherboard, vec![header]).with_own_effects(own.clone());
        let playing = board.playing();
        let mut d = WithParts::wrap(Box::new(board), Ports::resizable());
        assert!(d.setup().is_some(), "wrapped");
        assert_eq!(d.own_effects(), own);
        let play = OwnPlay { id: "breathing".into(), colours: vec![Rgb::WHITE], round: 4.0, reverse: false, brightness: 1.0 };
        d.play_own(&play).unwrap();
        assert_eq!(*playing.lock().unwrap(), Some(play));
    }

    #[test]
    fn a_device_without_ports_or_with_its_own_setup_is_left_alone() {
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut b = Board::new(log);
        b.zones.truncate(1);
        let d = WithParts::wrap(Box::new(b), Ports::resizable());
        assert!(d.setup().is_none());
    }

    #[test]
    fn a_fixed_port_is_never_resized() {
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut b = Board::new(Arc::clone(&log));
        b.zones[1].resizable = None;
        b.zones[1].led_count = 20;
        let mut d = WithParts::new(Box::new(b), Ports::resizable().with_fixed(vec![1]));
        let lim = &d.setup().unwrap().limits["limits"][0];
        assert_eq!((lim["max_leds"].clone(), lim["fixed"].clone()), (json!(20), json!(true)));
        d.set_setup(&json!({ "channels": [{ "devices": [{ "component": "generic.argb.fan120_12" }] }] })).unwrap();
        assert!(log.lock().unwrap().is_empty(), "nothing resized");
        assert_eq!(d.zones().iter().map(|z| z.led_count).collect::<Vec<_>>(), [4, 12, 8, 0]);
        assert!(d.set_setup(&json!({ "channels": [{ "devices": [{ "component": "generic.argb.fan120_24" }] }] })).is_err());
    }

    #[test]
    fn counting_a_ports_leds_changes_nothing_the_service_sees() {
        let (mut d, log) = wrapped();
        d.set_setup(&json!({ "channels": [{ "devices": [{ "component": "generic.argb.fan120_8", "turn": 90 }] }, { "devices": [{ "leds": 70 }] }] })).unwrap();
        let (zones, drawing, setup, total) = (d.zones().to_vec(), d.drawing(), d.setup(), d.total_leds());
        let same = |d: &WithParts| {
            assert_eq!((d.zones(), d.drawing(), d.setup(), d.total_leds()), (&zones[..], drawing.clone(), setup.clone(), total));
        };
        // 150 together: 80 beside the other header's 70.
        let ports = d.count_ports();
        assert_eq!(ports, [CountPort { max: 80, cant: None }, CountPort { max: 100, cant: None }]);
        log.lock().unwrap().clear();
        d.count_leds(Some((0, 5))).unwrap();
        same(&d);
        assert_eq!(d.count_ports(), ports);
        d.count_leds(Some((0, 80))).unwrap();
        // What the service sends meanwhile isn't shown.
        d.write_frame(&vec![Rgb::WHITE; total]).unwrap();
        assert!(d.count_leds(Some((0, 81))).unwrap_err().to_string().contains("takes 80"));
        assert!(d.count_leds(Some((2, 1))).is_err());
        assert_eq!(*log.lock().unwrap(), ["resize 1 80", "frame 154: 5 from 4", "frame 154: 80 from 4", "frame 154: 80 from 4"]);
        // Another port: the first is dark and as long as it was.
        log.lock().unwrap().clear();
        d.count_leds(Some((1, 3))).unwrap();
        same(&d);
        assert_eq!(*log.lock().unwrap(), ["frame 154", "resize 1 8", "resize 2 100", "frame 112: 3 from 12"]);
        log.lock().unwrap().clear();
        d.count_leds(None).unwrap();
        d.count_leds(None).unwrap();
        same(&d);
        assert_eq!(*log.lock().unwrap(), ["frame 112", "resize 2 70"]);
        d.write_frame(&vec![Rgb::WHITE; total]).unwrap();
        // Any other change ends it first.
        let ends: [&dyn Fn(&mut WithParts); 3] = [
            &|d| d.set_setup(&json!({ "channels": [{ "devices": [{ "leds": 9 }] }] })).unwrap(),
            &|d| d.refresh().unwrap_or(()),
            &|d| d.stop().unwrap(),
        ];
        for end in ends {
            d.count_leds(Some((0, 1))).unwrap();
            end(&mut d);
            assert!(d.counting.is_none());
        }
        assert_eq!(d.zones().iter().map(|z| z.led_count).collect::<Vec<_>>(), [4, 9, 0]);
    }

    #[test]
    fn a_port_that_cant_be_lent_says_why_and_a_fixed_one_needs_no_resize() {
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut b = Board::new(Arc::clone(&log));
        b.lends = Err("it keeps them".into());
        b.zones[1].resizable = None;
        b.zones[1].led_count = 20;
        let mut d = WithParts::new(Box::new(b), Ports::resizable().with_fixed(vec![1]));
        assert_eq!(d.count_ports(), [CountPort { max: 20, cant: None }, CountPort { max: 0, cant: Some("it keeps them".into()) }]);
        assert!(d.count_leds(Some((1, 1))).unwrap_err().to_string().contains("it keeps them"));
        assert!(log.lock().unwrap().is_empty(), "nothing reached it");
        d.count_leds(Some((0, 20))).unwrap();
        d.count_leds(None).unwrap();
        assert_eq!(*log.lock().unwrap(), ["frame 24: 20 from 4", "frame 24"]);
    }

    /// The emergency service's rescue reaches a driver that has its own (the default
    /// would set each channel through `set_fan`, which this board refuses).
    #[test]
    fn the_rescue_is_the_wrapped_drivers_own() {
        let (mut d, log) = wrapped();
        let done = d.rescue_fans(&[("fan1".into(), FanSet::Duty(100.0))]);
        assert!(matches!(done[..], [(ref c, Ok(()))] if c == "fan1"), "{done:?}");
        assert_eq!(*log.lock().unwrap(), ["rescue fan1 Duty(100.0)"]);
    }

    #[test]
    fn the_counting_light_stays_under_two_amps() {
        assert_eq!(count_white(1), count_white(100));
        for n in [1usize, 60, 120, 300, 1000] {
            let share = f32::from(count_white(n).r) / 255.0;
            assert!(share * n as f32 * 0.05 < 2.05, "{n}");
        }
    }

    #[test]
    fn a_port_kept_within_its_rating_is_dimmed_only_when_a_frame_asks_for_more() {
        let board = Board::new(Arc::default());
        let last = Arc::clone(&board.last);
        let mut d = WithParts::new(Box::new(board), Ports::resizable().rated(3000));
        assert_eq!(d.setup().unwrap().limits["limits"][0]["rated_ma"], json!(3000));
        // 4 onboard LEDs, then 100 on header 1 and 20 on header 2.
        let on = |keep: bool| json!({ "channels": [{ "devices": [{ "leds": 100 }], "keep_within": keep }, { "devices": [{ "leds": 20 }], "keep_within": keep }] });
        let white = vec![Rgb::WHITE; 124];
        let header = |f: &[Rgb], from: usize, n: usize| frame_ma(&f[from..from + n]);

        // Off (the default): 100 LEDs in white ask for 5 A, and get it.
        d.set_setup(&on(false)).unwrap();
        d.write_frame(&white).unwrap();
        assert_eq!(*last.lock().unwrap(), white);

        // On: header 1 is dimmed to its 3 A, header 2 (1 A) and the board's own LEDs stay as they are.
        d.set_setup(&on(true)).unwrap();
        assert_eq!(d.setup().unwrap().value["channels"][0]["keep_within"], json!(true));
        d.write_frame(&white).unwrap();
        let sent = last.lock().unwrap().clone();
        assert!((2900.0..=3000.0).contains(&header(&sent, 4, 100)), "{}", header(&sent, 4, 100));
        assert_eq!(&sent[..4], &white[..4]);
        assert_eq!(&sent[104..], &white[104..]);
        // A frame that asks for less is sent as it is.
        let red = vec![Rgb::new(255, 0, 0); 124];
        d.write_frame(&red).unwrap();
        assert_eq!(*last.lock().unwrap(), red);
    }

    #[test]
    fn keeping_within_needs_a_rating() {
        let (mut d, _) = wrapped();
        d.set_setup(&json!({ "channels": [{ "devices": [{ "leds": 100 }], "keep_within": true }] })).unwrap();
        assert_eq!(d.setup().unwrap().value["channels"][0].get("keep_within"), None);
    }
}
