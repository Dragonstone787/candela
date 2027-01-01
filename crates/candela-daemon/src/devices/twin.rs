//! Two devices of one driver that report the same serial number get the same id from
//! it. The one found first keeps it, so its settings stay with it; each other one is
//! told apart by its USB port, which stays the same over restarts as long as it stays
//! plugged in there. Both say so in a note.

use candela_core::attached::{Attached, Detection};
use candela_core::device::{
    Battery, Capabilities, CountPort, Device, DeviceInfo, DeviceOption, DeviceResult, LightCycle,
    Packaged, Playback, Resend, Setup, StillWear, Weight, ZoneInfo,
};
use candela_core::heard::HearsKeys;
use candela_core::keymap::KeepsKeys;
use candela_core::page::{Page, Shape, Touch};
use candela_core::products::Drawing;
use candela_core::{FanChannel, FanReading, FanSet, OwnEffect, OwnPlay, Rgb, SensorReading, SleepLighting, SleepShow};
use std::sync::Arc;

/// The note both twins carry.
pub(crate) fn note(name: &str) -> String {
    format!("Same serial number as the other {name}, told apart by the USB port.")
}

/// The id of a twin: the serial's id with the USB port of `path`, its HID interface.
pub(crate) fn id(id: &str, path: &str) -> String {
    candela_drivers::hid_util::sanitize_id(&format!("{id}:{}", candela_drivers::hid_util::port_of_path(path)))
}

/// A device with another id, or another note, and otherwise just as it is.
pub(super) struct Twin {
    inner: Box<dyn Device>,
    info: DeviceInfo,
    note: String,
}

impl Twin {
    pub(super) fn new(inner: Box<dyn Device>, id: String) -> Self {
        let mut info = inner.info().clone();
        info.id = id;
        let note = note(&info.name);
        Self { inner, info, note }
    }
}

impl Device for Twin {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }
    fn zones(&self) -> &[ZoneInfo] {
        self.inner.zones()
    }
    fn capabilities(&self) -> Capabilities {
        self.inner.capabilities().with_note(self.note.clone())
    }
    fn set_zone_size(&mut self, zone: usize, led_count: usize) -> DeviceResult<()> {
        self.inner.set_zone_size(zone, led_count)
    }
    fn start(&mut self) -> DeviceResult<()> {
        self.inner.start()
    }
    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        self.inner.write_frame(colors)
    }
    fn write_frame_fresh(
        &mut self,
        colors: &[Rgb],
        fresher: &mut dyn FnMut() -> Option<Vec<Rgb>>,
    ) -> DeviceResult<()> {
        self.inner.write_frame_fresh(colors, fresher)
    }
    fn still_wear(&self) -> StillWear {
        self.inner.still_wear()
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
        self.inner.forget_shown()
    }
    fn lost_because(&self) -> Option<String> {
        self.inner.lost_because()
    }
    fn options(&self) -> Vec<DeviceOption> {
        self.inner.options()
    }
    fn set_option(&mut self, key: &str, value: &serde_json::Value) -> DeviceResult<()> {
        self.inner.set_option(key, value)
    }
    fn set_option_for_now(&mut self, key: &str, value: &serde_json::Value) -> DeviceResult<()> {
        self.inner.set_option_for_now(key, value)
    }
    fn refresh_for_now(&mut self) -> DeviceResult<()> {
        self.inner.refresh_for_now()
    }
    fn times_back(&self) -> u32 {
        self.inner.times_back()
    }
    fn itself(&self) -> String {
        // The trait's default is the id: then the twin's own, not the other's.
        let itself = self.inner.itself();
        if itself == self.inner.info().id { self.info.id.clone() } else { itself }
    }
    fn drawing(&self) -> Option<Drawing> {
        self.inner.drawing()
    }
    fn packaged(&self) -> Option<Packaged> {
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
    fn setup(&self) -> Option<Setup> {
        self.inner.setup()
    }
    fn set_setup(&mut self, value: &serde_json::Value) -> DeviceResult<()> {
        self.inner.set_setup(value)
    }
    fn lend_ports(&self) -> Result<usize, String> {
        self.inner.lend_ports()
    }
    fn count_ports(&self) -> Vec<CountPort> {
        self.inner.count_ports()
    }
    fn count_leds(&mut self, port: Option<(usize, usize)>) -> DeviceResult<()> {
        self.inner.count_leds(port)
    }
    fn refresh(&mut self) -> DeviceResult<()> {
        self.inner.refresh()
    }
    fn detection(&self) -> Detection {
        self.inner.detection()
    }
    fn detect_attached(&mut self) -> DeviceResult<Attached> {
        self.inner.detect_attached()
    }
    fn keeps_keys(&mut self) -> Option<Box<dyn KeepsKeys + '_>> {
        self.inner.keeps_keys()
    }
    fn hears_keys(&self) -> Option<Arc<dyn HearsKeys>> {
        self.inner.hears_keys()
    }
    fn battery(&self) -> Option<Battery> {
        self.inner.battery()
    }
    fn facts(&self) -> candela_core::device::Facts {
        self.inner.facts()
    }
    fn plays_cycles(&self) -> bool {
        self.inner.plays_cycles()
    }
    fn offer_cycle(&mut self, cycle: Result<LightCycle, String>) -> DeviceResult<()> {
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
    fn rescue_fans(&mut self, sets: &[(String, FanSet)]) -> Vec<(String, DeviceResult<()>)> {
        self.inner.rescue_fans(sets)
    }
    fn sensor_readings(&mut self) -> Vec<SensorReading> {
        // Drivers name their sensors after their id: the twin's are its own.
        let (inner, own) = (format!("{}/", self.inner.info().id), format!("{}/", self.info.id));
        let mut readings = self.inner.sensor_readings();
        if inner != own {
            for r in &mut readings {
                if let Some(rest) = r.id.strip_prefix(&inner) {
                    r.id = format!("{own}{rest}");
                }
            }
        }
        readings
    }
    fn tell_temperatures(&mut self, cpu: Option<f32>, gpu: Option<f32>) {
        self.inner.tell_temperatures(cpu, gpu)
    }
    fn sleep_lighting(&self) -> SleepLighting {
        self.inner.sleep_lighting()
    }
    fn show_sleep(&mut self, show: &SleepShow<'_>) -> DeviceResult<()> {
        self.inner.show_sleep(show)
    }
    fn store_sleep_effect(&mut self, id: &str) -> DeviceResult<()> {
        self.inner.store_sleep_effect(id)
    }
    fn stop(&mut self) -> DeviceResult<()> {
        self.inner.stop()
    }
    fn stop_stores(&self) -> bool {
        self.inner.stop_stores()
    }
    fn stop_keeping(&mut self) -> DeviceResult<()> {
        self.inner.stop_keeping()
    }
    fn total_leds(&self) -> usize {
        self.inner.total_leds()
    }
}

/// The id each of `found` (its id, its place, and its HID path when one of Candela's own
/// HID drivers opened it) is driven under when that needs a [`Twin`]: `Some` with its
/// port id ([`id`]) for each other one of two with one id, `Some` with its own id for the
/// first of them (for the note), `None` for the rest. One that is known to be the plain
/// one (`plain`: its id and its port id; the emergency service's record of where that
/// was) keeps the id. A twin whose port id is `known` (in the settings, or given out
/// earlier) keeps it, also when it is found first or alone. Of the others the first
/// keeps the plain id, unless one running at another place has it already (`taken`: id
/// and place). So the two never swap ids when the system lists them in another order.
pub(crate) fn assign(
    found: &[(String, String, Option<String>)],
    taken: impl Fn(&str, &str) -> bool,
    known: impl Fn(&str) -> bool,
    plain: impl Fn(&str, &str) -> bool,
) -> Vec<Option<String>> {
    use std::collections::{HashMap, HashSet};
    let ports: Vec<Option<String>> = found.iter().map(|(old, _, path)| path.as_ref().map(|path| id(old, path))).collect();
    let mut out: Vec<Option<String>> = vec![None; found.len()];
    let mut first: HashMap<&str, &str> = HashMap::new();
    let mut twinned: HashSet<&str> = HashSet::new();
    let mut decided = vec![false; found.len()];
    for (i, ((old, at, _), port)) in found.iter().zip(&ports).enumerate() {
        let Some(port) = port else { continue };
        if plain(old, port) {
            first.entry(old).or_insert(at);
            decided[i] = true;
        } else if known(port) {
            out[i] = Some(port.clone());
            twinned.insert(old);
            decided[i] = true;
        }
    }
    for (i, ((old, at, _), port)) in found.iter().zip(&ports).enumerate() {
        let Some(port) = port else { continue };
        if decided[i] {
            continue;
        }
        let twin = match first.get(old.as_str()) {
            Some(place) => place != at,
            None => taken(old, at),
        };
        if twin {
            out[i] = Some(port.clone());
            twinned.insert(old);
        } else {
            first.entry(old).or_insert(at);
        }
    }
    for (slot, ((old, _, _), port)) in out.iter_mut().zip(found.iter().zip(&ports)) {
        if port.is_some() && slot.is_none() && twinned.contains(old.as_str()) {
            *slot = Some(old.clone());
        }
    }
    out
}

/// `device` under `id`, with the twins' note.
pub(crate) fn wrap(device: Box<dyn Device>, id: String) -> Box<dyn Device> {
    Box::new(Twin::new(device, id))
}

/// Gives each HID device of `found` whose id another one at another place has, in
/// this scan or running already (`taken`: id and place), its USB port in its id;
/// both say so in a note. One whose port id is `known` keeps it; of the others the
/// first keeps the id ([`assign`]). Returns the port ids given out.
pub(super) fn tell_apart(
    found: Vec<super::Found>,
    taken: impl Fn(&str, &str) -> bool,
    known: impl Fn(&str) -> bool,
) -> (Vec<super::Found>, Vec<String>) {
    let seen: Vec<(String, String, Option<String>)> = found
        .iter()
        .map(|f| {
            let info = f.device.info();
            let path = match &f.origin {
                super::Origin::Hid { path, .. } => Some(path.clone()),
                _ => None,
            };
            (info.id.clone(), info.location.clone(), path)
        })
        .collect();
    let ids = assign(&seen, taken, known, |_, _| false);
    let mut given = Vec::new();
    let found = found
        .into_iter()
        .zip(ids)
        .map(|(mut f, new)| {
            if let Some(new) = new {
                if new != f.device.info().id {
                    let id = &new;
                    tracing::info!(
                        "{}: the same serial number as another one: told apart by its USB port as {id}",
                        f.device.info().said()
                    );
                    given.push(new.clone());
                }
                f.device = wrap(f.device, new);
            }
            f
        })
        .collect();
    (found, given)
}

#[cfg(test)]
mod tests {
    /// The methods of a block of source that starts at `start`: its `fn` lines one
    /// level in, up to the block's end.
    fn methods(source: &str, start: &str) -> Vec<String> {
        let at = source.find(start).unwrap_or_else(|| panic!("{start:?} not found"));
        let block = &source[at..];
        let block = &block[..block.find("\n}").expect("the block's end")];
        let mut names: Vec<String> = block
            .lines()
            .filter_map(|l| l.strip_prefix("    fn "))
            .map(|l| l.split(|c: char| !(c.is_alphanumeric() || c == '_')).next().unwrap_or("").to_string())
            .collect();
        names.sort();
        names
    }

    use super::*;
    use candela_core::SensorKind;

    /// A device that names its sensor after its id, as drivers do.
    struct Hub(DeviceInfo);

    impl Device for Hub {
        fn info(&self) -> &DeviceInfo {
            &self.0
        }
        fn zones(&self) -> &[ZoneInfo] {
            &[]
        }
        fn capabilities(&self) -> Capabilities {
            Capabilities::live(30.0)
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
        fn sensor_readings(&mut self) -> Vec<SensorReading> {
            let id = format!("{}/temp1", self.0.id);
            vec![SensorReading::new(id, "Hub", SensorKind::Temperature, "Temp 1", 30.0)]
        }
    }

    /// Two twins don't share a name for what is set for now, nor their sensors' ids.
    #[test]
    fn a_twin_has_its_own_name_and_sensors() {
        let info = DeviceInfo {
            id: "hub:serial".into(),
            name: "Hub".into(),
            vendor: "Test".into(),
            kind: candela_core::DeviceKind::Controller,
            driver: "test".into(),
            location: "/dev/no-such-hid".into(),
            serial: None,
            firmware: None,
            product: None,
        };
        let mut twin = Twin::new(Box::new(Hub(info.clone())), "hub:serial:port".into());
        assert_eq!(twin.itself(), "hub:serial:port");
        assert_eq!(twin.sensor_readings()[0].id, "hub:serial:port/temp1");
        let mut first = Twin::new(Box::new(Hub(info)), "hub:serial".into());
        assert_eq!((first.itself(), first.sensor_readings()[0].id.clone()), ("hub:serial".into(), "hub:serial/temp1".into()));
    }

    /// A twin forwards every method of [`candela_core::Device`]: one it forgot would do
    /// the trait's default for the twin instead of what its driver does.
    #[test]
    fn a_twin_forwards_every_method_of_the_device_trait() {
        let core = include_str!("../../../candela-core/src/device.rs");
        let here = include_str!("twin.rs");
        let wanted = methods(core, "pub trait Device: Send {");
        assert!(wanted.len() > 40, "the trait read: {wanted:?}");
        let forwarded = methods(here, "impl Device for Twin {");
        let missing: Vec<&String> = wanted.iter().filter(|m| !forwarded.contains(m)).collect();
        assert!(missing.is_empty(), "Twin doesn't forward {missing:?}");
    }
}
