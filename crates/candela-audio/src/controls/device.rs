//! The devices the controls show on: a USB headset of its own ([`UsbHeadset`]),
//! or a brand driver's headset with them added ([`WithControls`]).

use super::{Function, HeadsetControls, Link, OFFERED, Role, System};
use candela_core::device::{Battery, LightCycle, Packaged, Playback, Setup, StillWear, Weight};
use candela_core::heard::HearsKeys;
use candela_core::keymap::KeepsKeys;
use candela_core::own_effects::{OwnEffect, OwnPlay};
use candela_core::page::{Page, Shape, Touch};
use candela_core::{Attached, CountPort, Detection};
use std::sync::Arc;
use candela_core::fan::{FanChannel, FanReading, FanSet};
use candela_core::products::Drawing;
use candela_core::sensor::SensorReading;
use candela_core::sleep::{SleepLighting, SleepShow};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceOption, DeviceResult, OutputMode, Resend, Rgb,
    ZoneInfo,
};

/// The driver name of [`UsbHeadset`]s: their `info.driver` and the start of their
/// ids.
pub const DRIVER: &str = "usb_audio";

/// What a [`UsbHeadset`] says about itself.
const NOTE: &str = "A USB headset Candela has no driver for: only its standard sound controls, no lighting.";
/// Its vendor: any maker's.
const VENDOR: &str = "USB headset";

/// A USB headset no brand driver has: its standard controls, and nothing else.
/// It has no lighting and does no I/O but the controls' (see
/// [`HeadsetControls`]).
pub struct UsbHeadset {
    info: DeviceInfo,
    controls: HeadsetControls,
}

impl UsbHeadset {
    /// The headset of `function`, reached through `system`, with the controls of
    /// [`OFFERED`]; `None` when it isn't a headset of its own word or has no
    /// control Candela shows.
    pub fn new(function: &Function, system: Box<dyn System>) -> Option<Self> {
        Self::with_roles(function, system, OFFERED)
    }

    /// The same with the controls of `roles`.
    pub fn with_roles(function: &Function, system: Box<dyn System>, roles: &[Role]) -> Option<Self> {
        if !function.is_headset() {
            return None;
        }
        let controls = HeadsetControls::new(system, function, roles)?;
        let info = DeviceInfo {
            id: Self::id_of(function),
            name: function.name.clone(),
            vendor: VENDOR.into(),
            kind: DeviceKind::Headset,
            driver: DRIVER.into(),
            location: function.place.clone(),
            serial: function.serial.clone(),
            firmware: None,
            product: None,
        };
        Some(Self { info, controls })
    }

    /// The id `function`'s headset gets: the driver, its USB ids when known, and
    /// what stays the same for it across restarts ([`Function::key`]).
    pub fn id_of(function: &Function) -> String {
        match function.ids {
            Some((vid, pid)) => format!("{DRIVER}:{vid:04x}:{pid:04x}:{}", function.key),
            None => format!("{DRIVER}:{}", function.key),
        }
    }

    /// The USB device it belongs to.
    pub fn link(&self) -> Link {
        self.controls.link.clone()
    }
}

impl Device for UsbHeadset {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &[]
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities { output: OutputMode::EffectsOnly, keepalive_ms: None, notes: vec![NOTE.into()] }
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.controls.start();
        Ok(())
    }

    fn write_frame(&mut self, _colors: &[Rgb]) -> DeviceResult<()> {
        Ok(())
    }

    fn resend(&self) -> Resend {
        Resend::NEVER
    }

    fn options(&self) -> Vec<DeviceOption> {
        self.controls.options()
    }

    fn set_option(&mut self, key: &str, value: &serde_json::Value) -> DeviceResult<()> {
        self.controls.set_option(key, value)
    }

    fn refresh(&mut self) -> DeviceResult<()> {
        self.controls.refresh().map_err(DeviceError::Io)
    }

    fn sleep_lighting(&self) -> SleepLighting {
        SleepLighting::none("Candela drives no lighting on this device.")
    }

    fn stop(&mut self) -> DeviceResult<()> {
        self.controls.stop();
        Ok(())
    }
}

/// The roles of [`OFFERED`] that a brand driver's device has no setting of its own
/// for ([`Role::covered_by`]: a sidetone of its own covers both of the sidetone's,
/// a mic mute the mute, ...), to add beside its options.
pub fn roles_beside(inner: &dyn Device) -> Vec<Role> {
    let own = inner.options();
    OFFERED
        .iter()
        .copied()
        .filter(|r| !own.iter().any(|o| Role::covered_by(&o.key).contains(r)))
        .collect()
}

/// A brand driver's headset with its standard controls among its options. Every
/// other call goes to the driver unchanged; the controls start after the driver
/// and stop before it, and a control's failure never fails the driver.
pub struct WithControls {
    inner: Box<dyn Device>,
    controls: HeadsetControls,
}

impl WithControls {
    pub fn new(inner: Box<dyn Device>, controls: HeadsetControls) -> Self {
        Self { inner, controls }
    }

    /// Whether `key` is the controls' (and not one of the driver's own).
    fn ours(&self, key: &str) -> bool {
        self.controls.has(key) && !self.inner.options().iter().any(|o| o.key == key)
    }
}

impl Device for WithControls {
    fn info(&self) -> &DeviceInfo {
        self.inner.info()
    }

    fn zones(&self) -> &[ZoneInfo] {
        self.inner.zones()
    }

    fn capabilities(&self) -> Capabilities {
        self.inner.capabilities()
    }

    fn set_zone_size(&mut self, zone: usize, led_count: usize) -> DeviceResult<()> {
        self.inner.set_zone_size(zone, led_count)
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.inner.start()?;
        self.controls.start();
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        self.inner.write_frame(colors)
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

    fn options(&self) -> Vec<DeviceOption> {
        let mut options = self.inner.options();
        let ours: Vec<DeviceOption> = self
            .controls
            .options()
            .into_iter()
            .filter(|o| !options.iter().any(|d| d.key == o.key))
            .collect();
        options.extend(ours);
        options
    }

    fn set_option(&mut self, key: &str, value: &serde_json::Value) -> DeviceResult<()> {
        if self.ours(key) {
            self.controls.set_option(key, value)
        } else {
            self.inner.set_option(key, value)
        }
    }

    fn drawing(&self) -> Option<Drawing> {
        self.inner.drawing()
    }

    fn setup(&self) -> Option<Setup> {
        self.inner.setup()
    }

    fn set_setup(&mut self, value: &serde_json::Value) -> DeviceResult<()> {
        self.inner.set_setup(value)
    }

    fn refresh(&mut self) -> DeviceResult<()> {
        let driver = self.inner.refresh();
        if let Err(e) = self.controls.refresh() {
            tracing::debug!("{:?}: {e}", self.inner.info().name);
        }
        driver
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

    fn playback(&self) -> Option<Playback> {
        self.inner.playback()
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

    fn sensor_readings(&mut self) -> Vec<SensorReading> {
        self.inner.sensor_readings()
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
        self.controls.stop();
        self.inner.stop()
    }

    fn total_leds(&self) -> usize {
        self.inner.total_leds()
    }

    fn write_frame_fresh(
        &mut self,
        colors: &[Rgb],
        fresher: &mut dyn FnMut() -> Option<Vec<Rgb>>,
    ) -> DeviceResult<()> {
        self.inner.write_frame_fresh(colors, fresher)
    }

    fn frames_as_they_come(&self) -> bool {
        self.inner.frames_as_they_come()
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
        self.inner.itself()
    }

    fn count_leds(&mut self, port: Option<(usize, usize)>) -> DeviceResult<()> {
        self.inner.count_leds(port)
    }

    fn count_ports(&self) -> Vec<CountPort> {
        self.inner.count_ports()
    }

    fn detect_attached(&mut self) -> DeviceResult<Attached> {
        self.inner.detect_attached()
    }

    fn detection(&self) -> Detection {
        self.inner.detection()
    }

    fn draw(&mut self, area: &str) -> DeviceResult<Vec<Shape>> {
        self.inner.draw(area)
    }

    fn page(&self) -> Option<Arc<Page>> {
        self.inner.page()
    }

    fn touch(&mut self, touch: &Touch) -> DeviceResult<()> {
        self.inner.touch(touch)
    }

    fn press(&mut self, button: &str) -> DeviceResult<()> {
        self.inner.press(button)
    }

    fn fans_left_to(&self) -> Option<String> {
        self.inner.fans_left_to()
    }

    fn rescue_fans(&mut self, sets: &[(String, FanSet)]) -> Vec<(String, DeviceResult<()>)> {
        self.inner.rescue_fans(sets)
    }

    fn lend_ports(&self) -> Result<usize, String> {
        self.inner.lend_ports()
    }

    fn hears_keys(&self) -> Option<Arc<dyn HearsKeys>> {
        self.inner.hears_keys()
    }

    fn keeps_keys(&mut self) -> Option<Box<dyn KeepsKeys + '_>> {
        self.inner.keeps_keys()
    }

    fn own_effects(&self) -> Vec<OwnEffect> {
        self.inner.own_effects()
    }

    fn play_own(&mut self, play: &OwnPlay) -> DeviceResult<()> {
        self.inner.play_own(play)
    }

    fn packaged(&self) -> Option<Packaged> {
        self.inner.packaged()
    }

    fn lost_because(&self) -> Option<String> {
        self.inner.lost_because()
    }

    fn warning(&self) -> Option<String> {
        self.inner.warning()
    }

    fn warning_weight(&self) -> Weight {
        self.inner.warning_weight()
    }

    fn still_wear(&self) -> StillWear {
        self.inner.still_wear()
    }

    fn stop_stores(&self) -> bool {
        self.inner.stop_stores()
    }

    fn stop_keeping(&mut self) -> DeviceResult<()> {
        self.controls.stop();
        self.inner.stop_keeping()
    }

    fn tell_temperatures(&mut self, cpu: Option<f32>, gpu: Option<f32>) {
        self.inner.tell_temperatures(cpu, gpu)
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::{Fake, container, sidetone_headset};
    use super::super::{Reading, Role};
    use super::*;
    use candela_core::virtual_device::VirtualDevice;
    use serde_json::json;

    fn keys(d: &dyn Device) -> Vec<String> {
        d.options().into_iter().map(|o| o.key).collect()
    }

    #[test]
    fn a_usb_headset_has_its_controls_and_nothing_else() {
        let fake = Fake::new(vec![sidetone_headset(container('a'))]);
        let f = fake.state().functions[0].clone();
        let mut d = UsbHeadset::with_roles(&f, fake.boxed(), &Role::ALL).expect("it has controls");
        assert_eq!(d.info().id, "usb_audio:1209:0002:aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa");
        assert_eq!(d.info().location, r"USB\VID_1209&PID_0002&MI_00\aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa");
        assert_eq!(d.info().name, "Test Headset");
        assert_eq!(d.info().kind, DeviceKind::Headset);
        assert_eq!(d.info().driver, DRIVER);
        assert!(d.zones().is_empty() && d.total_leds() == 0);
        assert_eq!(d.capabilities().output, OutputMode::EffectsOnly);
        assert_eq!(d.resend(), Resend::NEVER);
        assert_eq!(keys(&d), Role::ALL.map(|r| r.key().to_string()));
        assert_eq!(d.link(), container('a'));
        // Lighting calls do nothing; starting and stopping write nothing unasked.
        d.start().unwrap();
        d.write_frame(&[]).unwrap();
        d.refresh().unwrap();
        d.stop().unwrap();
        assert!(fake.writes().is_empty());
        // Unplugged: reading it again says so.
        fake.state().functions.clear();
        assert!(matches!(d.refresh(), Err(DeviceError::Io(_))));
        assert!(d.options().is_empty(), "a control that isn't there isn't offered");
    }

    #[test]
    fn a_usb_headset_without_ids_is_named_by_its_key_alone() {
        let mut f = sidetone_headset(container('b'));
        f.ids = None;
        assert_eq!(UsbHeadset::id_of(&f), "usb_audio:bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb");
        f.controls.clear();
        assert!(UsbHeadset::new(&f, Fake::default().boxed()).is_none(), "no controls, no device");
    }

    #[test]
    fn only_what_says_it_is_a_headset_gets_a_device_of_its_own() {
        let mut f = sidetone_headset(container('a'));
        f.headset = false;
        assert!(UsbHeadset::new(&f, Fake::default().boxed()).is_none(), "a sound card, a webcam beside headphones");
        f.headset = true;
        f.playback = false;
        assert!(UsbHeadset::new(&f, Fake::default().boxed()).is_none(), "no headphones");
    }

    #[test]
    fn a_brand_driver_gets_only_what_it_has_no_setting_for() {
        let inner = VirtualDevice::demo_set().into_iter().find(|d| !d.options().is_empty()).expect("a demo device with options");
        assert_eq!(roles_beside(&inner), OFFERED, "nothing of its own covers them");
        /// A headset driver with a sidetone and a mic mute of its own.
        struct Own(DeviceInfo);
        impl Device for Own {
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
            fn options(&self) -> Vec<DeviceOption> {
                vec![
                    DeviceOption::boolean("sidetone", "Sidetone", "", false, false),
                    DeviceOption::boolean("mic_mute", "Microphone muted", "", false, false),
                    DeviceOption::boolean("mute_light", "Mute light", "", false, false),
                ]
            }
        }
        let own = Own(brand_info());
        let beside = roles_beside(&own);
        assert!(!beside.contains(&Role::Sidetone) && !beside.contains(&Role::SidetoneLevel) && !beside.contains(&Role::MicMute));
        assert!(beside.contains(&Role::MicAgc));
        assert_eq!(beside.contains(&Role::MicLevel), !cfg!(windows));
    }

    #[test]
    fn a_brand_headset_keeps_its_own_options_and_gains_the_controls() {
        let fake = Fake::new(vec![sidetone_headset(container('a'))]);
        let f = fake.state().functions[0].clone();
        let inner = VirtualDevice::demo_set().into_iter().find(|d| !d.options().is_empty()).expect("a demo device with options");
        let own = keys(&inner);
        let controls = HeadsetControls::new(fake.boxed(), &f, &Role::ALL).unwrap();
        let mut d = WithControls::new(Box::new(inner), controls);
        let all = keys(&d);
        assert_eq!(all[..own.len()], own[..], "the driver's own options come first");
        assert_eq!(all.len(), own.len() + Role::ALL.len());
        // Before the start a control's value waits; the driver's options go to it.
        d.set_option("uac_sidetone_level", &json!(-3.0)).unwrap();
        assert!(fake.writes().is_empty());
        let first = d.options().into_iter().find(|o| o.key == own[0]).unwrap();
        d.set_option(&own[0], &first.default).unwrap();
        assert!(fake.writes().is_empty(), "a driver option never reaches the controls");
        assert!(d.set_option("nope", &json!(1)).is_err());
        // The driver starts first, then the waiting value goes out.
        d.start().unwrap();
        assert_eq!(fake.writes(), vec![("sidetone-vol".to_string(), Reading::Level(-3.0))]);
        d.stop().unwrap();
        d.set_option("uac_mic_mute", &json!(true)).unwrap();
        assert_eq!(fake.writes().len(), 1, "nothing is written while it is stopped");
        d.start().unwrap();
        assert_eq!(fake.writes()[1], ("mic-mute".to_string(), Reading::On(true)));
        // Unplugged sound doesn't fail the driver's refresh.
        fake.state().functions.clear();
        d.refresh().unwrap();
        assert_eq!(keys(&d), own);
    }

    /// Every call of the device trait goes to the brand driver: one it didn't pass on
    /// would quietly turn that call's default on for the driver (its keys, its own
    /// effects, its fan rescue, its name for itself, ...).
    #[test]
    fn a_brand_headset_passes_every_call_of_the_trait_on() {
        let trait_text = include_str!("../../../candela-core/src/device.rs");
        let start = trait_text.find("pub trait Device: Send {").expect("the trait");
        let body = &trait_text[start..];
        let body = &body[..body.find("\n}\n").expect("its end")];
        let ours = include_str!("device.rs");
        let ours = &ours[ours.find("impl Device for WithControls {").expect("the impl")..];
        let ours = &ours[..ours.find("\n}\n").expect("its end")];
        let names = |text: &str, indent: &str| -> Vec<String> {
            text.lines()
                .filter_map(|l| l.strip_prefix(indent)?.strip_prefix("fn "))
                .map(|l| l.split(['(', '<']).next().unwrap_or("").to_string())
                .collect()
        };
        let missing: Vec<String> = names(body, "    ").into_iter().filter(|n| !names(ours, "    ").contains(n)).collect();
        assert!(missing.is_empty(), "WithControls doesn't pass on {missing:?}");
    }

    #[test]
    fn a_brand_headset_kept_as_it_is_stops_its_controls_too() {
        let fake = Fake::new(vec![sidetone_headset(container('a'))]);
        let f = fake.state().functions[0].clone();
        let inner = VirtualDevice::demo_set().into_iter().next().expect("a demo device");
        let itself = inner.itself();
        let controls = HeadsetControls::new(fake.boxed(), &f, &Role::ALL).unwrap();
        let mut d = WithControls::new(Box::new(inner), controls);
        assert_eq!(d.itself(), itself);
        d.start().unwrap();
        d.stop_keeping().unwrap();
        d.set_option("uac_mic_agc", &json!(false)).unwrap();
        assert!(fake.writes().is_empty(), "nothing is written after it let go");
    }

    /// A driver whose start fails.
    struct Broken(DeviceInfo);

    impl Device for Broken {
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
            Err(DeviceError::Timeout)
        }
        fn write_frame(&mut self, _colors: &[Rgb]) -> DeviceResult<()> {
            Ok(())
        }
        fn stop(&mut self) -> DeviceResult<()> {
            Ok(())
        }
    }

    fn brand_info() -> DeviceInfo {
        DeviceInfo {
            id: "brand:1".into(),
            name: "Brand Headset".into(),
            vendor: "Brand".into(),
            kind: DeviceKind::Headset,
            driver: "brand".into(),
            location: String::new(),
            serial: None,
            firmware: None,
            product: None,
        }
    }

    #[test]
    fn a_driver_that_fails_to_start_takes_the_controls_with_it() {
        let fake = Fake::new(vec![sidetone_headset(container('a'))]);
        let f = fake.state().functions[0].clone();
        let controls = HeadsetControls::new(fake.boxed(), &f, &Role::ALL).unwrap();
        let mut d = WithControls::new(Box::new(Broken(brand_info())), controls);
        d.set_option("uac_mic_agc", &json!(false)).unwrap();
        assert!(d.start().is_err());
        assert!(fake.writes().is_empty(), "nothing goes out for a device that didn't start");
    }
}
