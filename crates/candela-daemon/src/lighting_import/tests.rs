//! Tests of the lighting import from the description's golden examples
//! (section 13), built as synthetic files from their values.

use super::model::{Dev, Look, Piece, Place, Prof, Target, resolve};
use super::*;
use candela_core::DeviceInfo;
use candela_core::color::Rgb;
use candela_core::device::{DeviceKind, ZoneInfo, ZoneLayout};
use candela_core::effects::EffectSpec;
use candela_core::param::Param;
use serde_json::json;
use std::io::Write as _;

/// A folder of its own under the system's temporary folder, removed after.
pub(crate) struct Dir(pub PathBuf);

impl Dir {
    pub(crate) fn new(name: &str) -> Self {
        let d = std::env::temp_dir().join(format!("candela-lighting-import-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }

    /// Writes `rel` (its parts joined as the service joins them: with `\` on Windows).
    pub(crate) fn file(&self, rel: &str, bytes: &[u8]) -> PathBuf {
        let p = rel.split('/').fold(self.0.clone(), |dir, part| dir.join(part));
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, bytes).unwrap();
        p
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// L1: the whole file of the description, 190 bytes.
pub(crate) const L1: [u8; 190] = [
    0x4f, 0x50, 0x45, 0x4e, 0x52, 0x47, 0x42, 0x5f, 0x50, 0x52, 0x4f, 0x46, 0x49, 0x4c, 0x45, 0x00, //
    0x05, 0x00, 0x00, 0x00, 0xaa, 0x00, 0x00, 0x00, 0x06, 0x00, 0x00, 0x00, 0x06, 0x00, 0x4d, 0x6f, //
    0x75, 0x73, 0x65, 0x00, 0x05, 0x00, 0x41, 0x63, 0x6d, 0x65, 0x00, 0x02, 0x00, 0x64, 0x00, 0x02, //
    0x00, 0x31, 0x00, 0x01, 0x00, 0x00, 0x07, 0x00, 0x48, 0x49, 0x44, 0x3a, 0x20, 0x78, 0x00, 0x01, //
    0x00, 0x00, 0x00, 0x00, 0x00, 0x07, 0x00, 0x53, 0x74, 0x61, 0x74, 0x69, 0x63, 0x00, 0x01, 0x00, //
    0x00, 0x00, 0x50, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, //
    0x00, 0x00, 0x64, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, //
    0x00, 0x00, 0x64, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x01, 0x00, //
    0xff, 0x00, 0x00, 0x00, 0x01, 0x00, 0x05, 0x00, 0x4c, 0x6f, 0x67, 0x6f, 0x00, 0x00, 0x00, 0x00, //
    0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, //
    0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x05, 0x00, 0x4c, 0x6f, 0x67, 0x6f, 0x00, 0x00, 0x00, //
    0x00, 0x00, 0x01, 0x00, 0xff, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];

/// L2's controller (4.2): a mouse with a Direct and a Breathing mode.
fn l2_controller() -> Value {
    json!({
        "name": "Mouse", "vendor": "Acme", "description": "d", "version": "1", "serial": "", "location": "HID: x", "type": 6,
        "active_mode": 1, "colors": [16711680],
        "modes": [
            {"name": "Direct", "flags": 32, "color_mode": 1},
            {"name": "Breathing", "flags": 81, "speed_min": 0, "speed_max": 4, "speed": 2, "brightness_min": 0, "brightness_max": 100, "brightness": 50, "color_mode": 2, "colors": [65280]}
        ],
        "zones": [{"name": "Logo", "type": 0, "leds_count": 1}],
        "leds": [{"name": "Logo"}],
    })
}

pub(crate) fn l2() -> Value {
    json!({"profile_version": 6, "profile_name": "Evening", "controllers": [l2_controller()]})
}

/// L3 (4.3): a spectrum cycle on L2's mouse and a rainbow wave.
fn l3() -> Value {
    let zone = |i: u32| json!({"zone_idx": i, "self_brightness": 100, "name": "Mouse", "vendor": "Acme", "description": "d", "version": "1", "serial": "", "location": "HID: x", "is_segment": false, "segment_idx": -1});
    json!({"version": 2, "Effects": [
        {"EffectClassName": "SpectrumCycling", "Speed": 36, "Brightness": 100, "CustomSettings": {}, "AutoStart": true, "ControllerZones": [zone(0)]},
        {"EffectClassName": "RainbowWave", "Speed": 40, "Slider2Val": 10, "Brightness": 100, "AutoStart": true, "ControllerZones": [zone(1)]},
        {"EffectClassName": "Lightning", "Speed": 40, "AutoStart": true, "ControllerZones": [zone(0)]},
    ]})
}

fn info(id: &str, name: &str, vendor: &str, kind: DeviceKind) -> DeviceInfo {
    DeviceInfo { id: id.into(), name: name.into(), vendor: vendor.into(), kind, driver: "test".into(), location: String::new(), serial: None, firmware: None, product: None }
}

fn target(id: &str, name: &str, vendor: &str, kind: DeviceKind, zones: Vec<ZoneInfo>) -> Target {
    Target { info: info(id, name, vendor, kind), zones }
}

fn named_zone(name: &str, names: &[String]) -> ZoneInfo {
    let mut z = ZoneInfo::new(name, names.len(), ZoneLayout::Linear);
    z.led_names = names.to_vec();
    z
}

fn solid(l: &candela_core::scene::LayerSpec) -> Rgb {
    match &l.effect {
        EffectSpec::Solid { color } => *color,
        other => panic!("not solid: {other:?}"),
    }
}

fn konst(p: &Param) -> f32 {
    match p {
        Param::Const(v) => *v,
        other => panic!("{other:?}"),
    }
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.002
}

#[test]
fn l1_the_binary_profile_reads_as_solid_red() {
    let (version, devices) = openrgb::read_orp(&L1).unwrap();
    assert_eq!((version, devices.len()), (5, 1));
    let d = &devices[0];
    assert_eq!((d.name.as_str(), d.vendor.as_str(), d.location.as_str()), ("Mouse", "Acme", "HID: x"));
    let p = openrgb::profile("profile".into(), "L1".into(), &devices, None, None);
    assert_eq!(p.devices[0].pieces, vec![Piece::new("Mode Static", Look::Solid(Rgb::new(255, 0, 0)), Place::Device)]);
    assert_eq!(p.devices[0].hint.kind, Some(DeviceKind::Mouse));
}

#[test]
fn l1_other_versions_cut_files_and_another_magic_are_refused() {
    let mut v4 = L1;
    v4[16] = 4;
    let why = openrgb::read_orp(&v4).unwrap_err();
    assert!(why.contains("doesn’t explain") || why.contains("past the end"), "{why}");
    let mut v6 = L1;
    v6[16] = 6;
    assert!(openrgb::read_orp(&v6).is_err());
    for cut in 0..L1.len() {
        assert!(openrgb::read_orp(&L1[..cut]).is_err(), "cut at {cut}");
    }
    let mut magic = L1;
    magic[0] = b'X';
    assert!(openrgb::read_orp(&magic).unwrap_err().contains("not an OpenRGB profile"));
    // A string without its closing zero.
    let mut open = L1;
    open[35] = b'!';
    assert!(openrgb::read_orp(&open).unwrap_err().contains("closing zero"));
}

#[test]
fn l2_breathing_green_at_half_brightness_with_an_approximate_period() {
    let p = openrgb::read_json(&l2()).unwrap();
    assert_eq!((p.version, p.name.as_str()), (6, "Evening"));
    let prof = openrgb::profile("profile".into(), p.name, &p.devices, p.base, None);
    let piece = &prof.devices[0].pieces[0];
    match &piece.look {
        Look::Breathing { colors, period, .. } => {
            assert_eq!(colors, &vec![Rgb::new(0, 128, 0)], "green scaled to 50 %");
            assert!(near(*period, 4.75), "{period}");
        }
        other => panic!("{other:?}"),
    }
    assert!(piece.approx.is_some(), "marked approximate");
    // A base colour goes under the device's layers.
    let mut v = l2();
    v["base_color"] = json!(255);
    let p = openrgb::read_json(&v).unwrap();
    let prof = openrgb::profile("profile".into(), p.name, &p.devices, p.base, None);
    assert_eq!(prof.devices[0].pieces[0].look, Look::Solid(Rgb::new(255, 0, 0)));
    assert!(openrgb::read_json(&json!({"profile_name": "x"})).is_err(), "no controllers");
}

#[test]
fn l2_per_led_colours_need_the_same_leds_and_remote_devices_are_left_out() {
    let mut c = l2_controller();
    c["active_mode"] = json!(0);
    c["colors"] = json!([255, 65280, 255]);
    c["zones"] = json!([{"name": "Strip", "type": 1, "leds_count": 3}]);
    c["leds"] = json!([{"name": "LED 1"}, {"name": "LED 2"}, {"name": "LED 3"}]);
    let d = openrgb::read_json(&json!({"controllers": [c.clone()]})).unwrap().devices;
    let dev = openrgb::translate_device(&d[0], "d".into(), None);
    let same = target("t", "Mouse", "Acme", DeviceKind::Mouse, vec![ZoneInfo::new("Strip", 3, ZoneLayout::Linear)]);
    let r = resolve(&dev.pieces, &same);
    assert_eq!(r.layers.len(), 2, "red and green");
    assert_eq!(r.layers[0].leds, Some(vec![[0, 0], [2, 2]]));
    assert_eq!(solid(&r.layers[0]), Rgb::new(255, 0, 0));
    let other = target("t", "Mouse", "Acme", DeviceKind::Mouse, vec![ZoneInfo::new("Strip", 4, ZoneLayout::Linear)]);
    let r = resolve(&dev.pieces, &other);
    assert_eq!(r.layers.len(), 1, "the most common colour only");
    assert_eq!(r.layers[0].leds, None);
    assert!(r.left_out[0].why.contains("LED counts differ"));
    c["flags"] = json!(2);
    let d = openrgb::read_json(&json!({"controllers": [c]})).unwrap().devices;
    let dev = openrgb::translate_device(&d[0], "d".into(), None);
    assert!(dev.pieces.is_empty() && dev.left_out[0].why.contains("another OpenRGB server"));
}

#[test]
fn l3_effects_plugin_spectrum_and_rainbow_wave() {
    let devs = openrgb::effect_devices(&l3(), &[]).unwrap();
    assert_eq!(devs.len(), 1, "both effects on the same mouse");
    let d = &devs[0];
    assert_eq!(d.pieces.len(), 2);
    assert!(matches!(d.pieces[0].look, Look::Cycle { speed, .. } if near(speed, 0.1)));
    assert!(d.left_out.iter().any(|s| s.what == "Lightning"), "{:?}", d.left_out);
    let t = target("t", "Mouse", "Acme", DeviceKind::Mouse, vec![ZoneInfo::new("Logo", 1, ZoneLayout::Single), ZoneInfo::new("Strip", 24, ZoneLayout::Linear)]);
    let r = resolve(&d.pieces, &t);
    let EffectSpec::RainbowWave { speed, scale, .. } = &r.layers[1].effect else { panic!("{:?}", r.layers[1]) };
    assert!(near(konst(speed), 1.111), "{speed:?}");
    assert!(near(*scale, 0.667), "{scale}");
    assert_eq!(r.layers[1].zones, Some(vec![1]));
    let mut v1 = l3();
    v1["version"] = json!(1);
    assert!(openrgb::effect_devices(&v1, &[]).unwrap_err().contains("version"));
    // Inside a 1.0 profile, on the profile's own device.
    let mut p = l2();
    p["plugins"] = json!({"OpenRGB Effects Plugin": l3()});
    let j = openrgb::read_json(&p).unwrap();
    let prof = openrgb::profile("profile".into(), j.name, &j.devices, None, j.effects.as_ref());
    assert_eq!(prof.devices.len(), 1);
    assert_eq!(prof.devices[0].pieces.len(), 3, "the mode, then the plugin's two effects over it");
}

/// A G HUB document from cards and profile assignments.
fn ghub_doc(cards: Value, assignments: Value, extra: Value) -> Value {
    let mut d = json!({
        "applications": {"applications": [{"applicationId": "desk", "name": "APPLICATION_NAME_DESKTOP"}]},
        "profiles": {"profiles": [{"id": "p1", "name": "PROFILE_NAME_DEFAULT", "applicationId": "desk", "activeForApplication": true, "assignments": assignments}]},
        "cards": {"cards": cards},
        "devices/known": {"knownList": [
            {"modelId": "brio", "serialNumber": "B1", "type": "CAMERA"},
            {"modelId": "g600", "serialNumber": "S600", "type": "MOUSE"},
            {"modelId": "g815", "serialNumber": "S815", "type": "KEYBOARD"}
        ]},
    });
    for (k, v) in extra.as_object().unwrap() {
        d[k] = v.clone();
    }
    d
}

fn g1() -> Value {
    let cycle = |zone: &str, ms: u32| json!({"id": "CYCLE", "zoneType": zone, "cycleParams": {"intensity": 1, "periodInMs": ms}});
    ghub_doc(
        json!([
            {"id": "c815", "name": "DEFAULT_CARD_NAME_FIRMWARE_LIGHTING_SETTINGS", "attribute": "FIRMWARE_LIGHTING_SETTINGS",
             "firmwareLightingSettings": {"effects": [cycle("ZONE_BRANDING", 5000), cycle("ZONE_PRIMARY", 5000)]}},
            {"id": "c600", "attribute": "FIRMWARE_LIGHTING_SETTINGS",
             "firmwareLightingSettings": {"effects": [{"id": "FIXED", "zoneType": "ZONE_PRIMARY", "fixedParams": {"color": {"hex": "#ffffff"}}}]}},
            {"id": "builtin", "readOnly": true, "attribute": "FIRMWARE_LIGHTING_SETTINGS",
             "firmwareLightingSettings": {"effects": [cycle("ZONE_BRANDING", 2100), {"id": "COLORWAVE", "zoneType": "ZONE_PRIMARY", "colorwaveParams": {"direction": "HORIZONTAL", "periodInMs": 2100}}]}}
        ]),
        json!([{"slotId": "g815_lighting_setting_firmware", "cardId": "c815"}, {"slotId": "g600_lighting_setting_firmware", "cardId": "c600"}]),
        json!({"last_run_version": "2026.6.981214"}),
    )
}

fn keyboard_names() -> Vec<String> {
    let mut usages: Vec<u16> = (4..=101).collect();
    usages.extend(224..=231);
    let mut names: Vec<String> = usages.into_iter().filter_map(candela_drivers::logitech_hidpp::key_name_of_usage).collect();
    names.extend(["Next track", "Previous track", "Play/Pause", "Mute", "G1", "G2", "G3", "G4", "G5", "Logo"].map(String::from));
    names
}

fn g815() -> Target {
    target("logitech:046d:c33f", "G815 LIGHTSYNC RGB Mechanical Gaming Keyboard", "Logitech", DeviceKind::Keyboard, vec![named_zone("Keys", &keyboard_names()), ZoneInfo::new("Logo", 1, ZoneLayout::Single)])
}

fn dev<'a>(p: &'a Prof, key: &str) -> &'a Dev {
    p.devices.iter().find(|d| d.key == key).unwrap_or_else(|| panic!("no {key}: {p:#?}"))
}

#[test]
fn g1_firmware_cards_by_slot_and_the_built_in_card_not_offered() {
    let doc = ghub::document(serde_json::to_string(&g1()).unwrap().as_bytes(), b"").unwrap();
    assert_eq!(ghub::version(&doc).as_deref(), Some("2026.6.981214"));
    let profiles = ghub::profiles(&doc);
    assert_eq!(profiles.len(), 1);
    let p = &profiles[0];
    assert_eq!(p.name, "Desktop · Default");
    assert_eq!(p.labels, ["In use"]);
    assert_eq!(p.devices.len(), 2, "the read-only card isn't assigned");
    let kb = dev(p, "g815");
    assert_eq!(kb.pieces.len(), 2);
    assert!(kb.pieces.iter().all(|x| matches!(x.look, Look::Cycle { speed, .. } if near(speed, 0.2))));
    assert_eq!((kb.pieces[0].place.clone(), kb.pieces[1].place.clone()), (Place::Logo, Place::Main));
    assert_eq!(kb.hint.serial.as_deref(), Some("S815"));
    let mouse = dev(p, "g600");
    assert_eq!(mouse.pieces[0].look, Look::Solid(Rgb::WHITE));
    // On a G815 with a logo zone: main zone and logo.
    let r = resolve(&kb.pieces, &g815());
    assert_eq!((r.layers[0].zones.clone(), r.layers[1].zones.clone()), (Some(vec![1]), Some(vec![0])));
    let m = matching::suggest(&kb.hint, &[g815()]);
    assert_eq!(m.device.as_deref(), Some("logitech:046d:c33f"));
}

#[test]
fn g2_colours_as_fractions_and_periods() {
    let fixed = json!({"id": "FIXED", "zoneType": "ZONE_PRIMARY", "fixedParams": {"color": {"rgba": {"alpha": 1, "blue": 1, "green": 0.862745106}}}});
    let cycle = |zone: &str, ms: u32| json!({"id": "CYCLE", "zoneType": zone, "cycleParams": {"periodInMs": ms}});
    let doc = ghub_doc(
        json!([{"id": "c", "attribute": "FIRMWARE_LIGHTING_SETTINGS", "firmwareLightingSettings": {"effects": [fixed, cycle("ZONE_PRIMARY", 8100), cycle("ZONE_BRANDING", 8000)]}}]),
        json!([{"slotId": "g815_lighting_setting_firmware", "cardId": "c"}]),
        json!({}),
    );
    let p = &ghub::profiles(&doc)[0];
    let d = dev(p, "g815");
    assert_eq!(d.pieces[0].look, Look::Solid(Rgb::new(0, 220, 255)));
    assert!(matches!(d.pieces[1].look, Look::Cycle { speed, saturation } if near(speed, 0.123) && saturation == 1.0));
    assert!(matches!(d.pieces[2].look, Look::Cycle { speed, .. } if near(speed, 0.125)));
    // A channel outside 0..=1 leaves that effect out.
    let bad = json!({"id": "FIXED", "zoneType": "ZONE_PRIMARY", "fixedParams": {"color": {"rgba": {"red": 2}}}});
    let doc = ghub_doc(json!([{"id": "c", "attribute": "FIRMWARE_LIGHTING_SETTINGS", "firmwareLightingSettings": {"effects": [bad]}}]), json!([{"slotId": "g815_lighting_setting_firmware", "cardId": "c"}]), json!({}));
    let p = &ghub::profiles(&doc)[0];
    assert!(dev(p, "g815").left_out[0].why.contains("outside 0 to 1"));
}

#[test]
fn a_g_hub_scanner_comes_as_a_sweep_there_and_back_with_a_tail() {
    let kitt = json!({"id": "KITT", "zoneType": "ZONE_PRIMARY", "kittParams": {"color": {"hex": "#ff0000"}, "periodInMs": 2000, "intensity": 100}});
    let doc = ghub_doc(
        json!([{"id": "c", "attribute": "FIRMWARE_LIGHTING_SETTINGS", "firmwareLightingSettings": {"effects": [kitt]}}]),
        json!([{"slotId": "g815_lighting_setting_firmware", "cardId": "c"}]),
        json!({}),
    );
    let p = &ghub::profiles(&doc)[0];
    let piece = &dev(p, "g815").pieces[0];
    assert!(matches!(piece.look, Look::Sweep { bounce: true, tail, .. } if tail > 0.0), "{:?}", piece.look);
    let r = resolve(std::slice::from_ref(piece), &g815());
    let e = serde_json::to_value(&r.layers[0].effect).unwrap();
    assert_eq!((e["type"].as_str(), e["bounce"].as_bool()), (Some("sweep"), Some(true)));
    assert!(e["tail"].as_f64().unwrap() > 0.0);
}

#[test]
fn g3_per_key_picture_on_the_g815() {
    let mut codes = serde_json::Map::new();
    let white = json!({"hex": "#ffffff"});
    let black = json!({"hex": "#000000"});
    for c in (4..=49).chain(51..=57).chain(73..=82).chain(84..=99).chain([225, 229]) {
        codes.insert(c.to_string(), white.clone());
    }
    for c in (58..=72).chain([83, 101]) {
        codes.insert(c.to_string(), black.clone());
    }
    for (c, hex) in [(224, "#ff0000"), (228, "#ff0000"), (226, "#0000ff"), (230, "#0000ff"), (227, "#8d40ff"), (231, "#8d40ff")] {
        codes.insert(c.to_string(), json!({ "hex": hex }));
    }
    let green = json!({"hex": "#13e507"});
    let group = |m: Value| json!({"perKeyMap": {"colorCodeMap": m}});
    let fx = json!({"fixedInfo": {"lightingSlots": {"infoMap": {
        "PERKEY_KEYBOARD": group(Value::Object(codes)),
        "PERKEY_CONSUMER": group(json!({"181": green, "182": green, "205": green, "226": {"hex": "#ff0000"}})),
        "PERKEY_GKEY": group(json!({"1": black, "2": black, "3": black, "4": black, "5": black})),
        "PERKEY_INDICATOR": group(json!({"1": white})),
        "PERKEY_BRANDING": group(json!({"1": white})),
    }}}});
    let mut doc = ghub_doc(
        json!([{"id": "soft", "attribute": "SOFTWARE_LIGHTING_SETTINGS", "softwareLightingSettings": {"devices": {"g815": "KEYBOARD_RGB_PER_KEY"}, "effects": [{"id": "u1", "layerType": "FIXED"}]}}]),
        json!([]),
        json!({"lighting_prefabs": {"list": [{"id": "u1", "name": "My keys", "type": "FIXED", "deviceSupport": "KEYBOARD_RGB_PER_KEY"}]}}),
    );
    doc["profiles"]["profiles"][0]["lightingCard"] = json!("soft");
    doc["lighting_effects/u1"] = fx;
    let p = &ghub::profiles(&doc)[0];
    let d = dev(p, "g815");
    assert!(d.notes.iter().any(|n| n.contains("1 lights without a key name")), "the indicator: {:?}", d.notes);
    let t = g815();
    let r = resolve(&d.pieces, &t);
    let color_of = |key: &str| {
        let i = t.zones[0].led_names.iter().position(|n| n == key).unwrap_or_else(|| panic!("no {key}")) as u32;
        let l = r.layers.iter().find(|l| l.leds.as_ref().is_some_and(|rs| rs.iter().any(|x| x[0] <= i && i <= x[1]))).unwrap_or_else(|| panic!("{key} unlit"));
        solid(l)
    };
    for (key, want) in [
        ("A", Rgb::WHITE),
        ("5", Rgb::WHITE),
        ("F1", Rgb::BLACK),
        ("F12", Rgb::BLACK),
        ("Print Screen", Rgb::BLACK),
        ("NumLock", Rgb::BLACK),
        ("Menu", Rgb::BLACK),
        ("Left Ctrl", Rgb::new(255, 0, 0)),
        ("Right Ctrl", Rgb::new(255, 0, 0)),
        ("Left Alt", Rgb::new(0, 0, 255)),
        ("Left Win", Rgb::new(0x8d, 0x40, 0xff)),
        ("Left Shift", Rgb::WHITE),
        ("Next track", Rgb::new(0x13, 0xe5, 0x07)),
        ("Mute", Rgb::new(255, 0, 0)),
        ("G3", Rgb::BLACK),
        ("Logo", Rgb::WHITE),
    ] {
        assert_eq!(color_of(key), want, "{key}");
    }
    assert!(r.layers.len() <= model::MAX_PICTURE_COLORS);
}

#[test]
fn g4_the_sync_card_on_every_lighting_device_without_its_own() {
    let doc = {
        let mut d = ghub_doc(
            json!([{"id": "sync", "attribute": "SYNC_LIGHTING_SETTINGS", "syncLightingSettings": {"effects": [{"id": "FIXED", "zoneType": "ZONE_BRANDING", "fixedParams": {"color": {"hex": "#00d0ff"}}}]}}]),
            json!([]),
            json!({}),
        );
        d["profiles"]["profiles"][0]["syncLightingCard"] = json!("sync");
        d
    };
    let p = &ghub::profiles(&doc)[0];
    let keys: Vec<&str> = p.devices.iter().map(|d| d.key.as_str()).collect();
    assert_eq!(keys, ["g600", "g815"], "not the camera");
    for d in &p.devices {
        assert_eq!(d.pieces, vec![Piece::new("FIXED on ZONE_BRANDING", Look::Solid(Rgb::new(0, 208, 255)), Place::Logo)]);
    }
}

#[test]
fn g_hub_database_read_from_private_copies_with_its_log() {
    let db = include_bytes!("testdata/ghub-settings.db");
    let wal = include_bytes!("testdata/ghub-settings.db-wal");
    let old = ghub::document(db, b"").unwrap();
    assert_eq!(old["cards"]["cards"][0]["name"], "in the database");
    let new = ghub::document(db, wal).unwrap();
    assert_eq!(new["cards"]["cards"][0]["name"], "in the log", "the newest row is in the log only");
    let p = &ghub::profiles(&new)[0];
    assert_eq!(dev(p, "g815").pieces[0].look, Look::Solid(Rgb::new(0, 255, 0)));
    // A log whose frames don't check out is ignored, not trusted.
    let mut broken = wal.to_vec();
    let last = broken.len() - 10;
    broken[last] ^= 0xff;
    assert_eq!(ghub::document(db, &broken).unwrap()["cards"]["cards"][0]["name"], "in the database");
    // A database cut short is refused.
    assert!(ghub::document(&db[..1500], b"").is_err());
}

#[test]
fn g_hub_files_are_found_and_read_without_writing() {
    let dir = Dir::new("ghub");
    let db = dir.file("LGHUB/settings.db", include_bytes!("testdata/ghub-settings.db"));
    let wal = dir.file("LGHUB/settings.db-wal", include_bytes!("testdata/ghub-settings.db-wal"));
    let before = (std::fs::read(&db).unwrap(), std::fs::read(&wal).unwrap(), std::fs::metadata(&db).unwrap().modified().unwrap());
    let places = Places { picked: Some(dir.0.join("LGHUB")), ..Places::default() };
    let files = find(&places);
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].kind, Kind::GHubDb);
    let r = read(&files[0], Duration::ZERO).unwrap();
    assert_eq!(r.profiles[0].devices[0].pieces[0].look, Look::Solid(Rgb::new(0, 255, 0)));
    assert_eq!((std::fs::read(&db).unwrap(), std::fs::read(&wal).unwrap(), std::fs::metadata(&db).unwrap().modified().unwrap()), before);
    let names: Vec<String> = entries(&dir.0.join("LGHUB")).iter().map(|p| file_name(p)).collect();
    assert_eq!(names, ["settings.db", "settings.db-wal"], "no -shm, no copy left behind");
}

/// I1 (4.5): an iCUE 3.37 export with a K70's layers.
pub(crate) fn i1() -> String {
    let mut ids = 0u32;
    let mut layers = String::new();
    let mut kinds_seen: Vec<&str> = Vec::new();
    let mut typed = |kind: &'static str, body: &str| -> String {
        let kid = match kinds_seen.iter().position(|k| *k == kind) {
            Some(i) => format!("<polymorphic_id>{}</polymorphic_id>", i + 1),
            None => {
                kinds_seen.push(kind);
                format!("<polymorphic_id>{}</polymorphic_id><polymorphic_name>{kind}</polymorphic_name>", 2147483648u64 + kinds_seen.len() as u64)
            }
        };
        ids += 1;
        format!("{kid}<ptr_wrapper><id>{}</id><data>{body}</data></ptr_wrapper>", 2147483648u64 + u64::from(ids))
    };
    let keys = "<keys size=\"dynamic\"><value0>Escape</value0><value1>F1</value1><value2>GraveAccentAndTilde</value2><value3>1</value3></keys>";
    let transitions = |c: &str| format!("<base><base><duration>10000</duration><brightness>10</brightness></base><transitions size=\"dynamic\"><value0><time>0</time><color>{c}</color></value0><value1><time>1</time><color>{c}</color></value1></transitions></base>");
    let effects: Vec<(&str, &str, String)> = vec![
        ("Type Lighting 1", "TypeLighting", "<speed>2</speed>".into()),
        ("Spiral", "SpiralRainbowLighting", "<speed>1</speed><clockwise>false</clockwise>".into()),
        ("Solid", "SolidLighting", transitions("#ff1800ff")),
        ("Shift", "ColorShiftLighting", "<colors><first>4294901760</first><second>4278255360</second></colors><random>false</random><speed>3</speed>".into()),
        ("Static", "StaticLighting", format!("{}<opacity>255</opacity>", transitions("#ffffffff"))),
        ("Wave", "RainbowWaveLighting", "<speed>2</speed><direction>2</direction>".into()),
        ("Blink", "BlinkLighting", "<color1>#ffff0000</color1><color2>#ff0000ff</color2><type>0</type>".into()),
    ];
    for (i, (name, kind, body)) in effects.into_iter().enumerate() {
        let fx = typed(kind, &body);
        let layer = typed("AdvancedLightingLayer", &format!("<base><name>{name}</name><enabled>true</enabled><option>ConcreteLeds</option>{keys}</base><lighting>{fx}</lighting>"));
        layers.push_str(&format!("<value{i}>{layer}</value{i}>"));
    }
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<cereal><value0><profile><name>K70 export</name><id>{{8e9e1c0e}}</id><linkedProgramPath></linkedProgramPath>\
         <properties size=\"dynamic\"><value0><key>Keyboard</key><value><templates size=\"dynamic\"><value0>\
         <key><deviceId></deviceId><modelId><usbVid>0</usbVid><usbPid>0</usbPid></modelId><hidCaps>StandardRgb</hidCaps></key>\
         <value><data><channelProperties size=\"dynamic\"><value0><layers size=\"dynamic\">{layers}</layers></value0></channelProperties></data></value>\
         </value0></templates></value></value0></properties></profile>\
         <RGBShareMeta><CueVersion>3.37.140</CueVersion><ProfileVersion>3</ProfileVersion><KeyboardModel>K70 RGB MK.2</KeyboardModel></RGBShareMeta></value0></cereal>"
    )
}

#[test]
fn i1_icue_export_layers() {
    let root = xml::parse(i1().as_bytes()).unwrap();
    let p = icue::read(&root, "profile".into(), "file").unwrap();
    assert_eq!(p.name, "K70 export");
    assert_eq!(p.labels, ["iCUE 3.37.140"]);
    assert_eq!(p.devices.len(), 1);
    let d = &p.devices[0];
    assert!(d.hint.template && d.hint.kind == Some(DeviceKind::Keyboard));
    assert_eq!(d.hint.model.as_deref(), Some("K70 RGB MK.2"));
    let looks: Vec<&Look> = d.pieces.iter().map(|p| &p.look).collect();
    assert!(matches!(looks[0], Look::Wave { shape: candela_core::effects::WaveShape::Spiral, speed, .. } if *speed < 0.0), "{looks:?}");
    assert_eq!(looks[1], &Look::Solid(Rgb::new(0x18, 0, 255)));
    assert_eq!(looks[2], &Look::Breathing { colors: vec![Rgb::new(255, 0, 0), Rgb::new(0, 255, 0)], period: 1.5, min: 1.0 });
    assert_eq!(looks[3], &Look::Solid(Rgb::WHITE));
    assert!(matches!(looks[4], Look::Wave { angle, .. } if *angle == 0.0));
    assert!(d.pieces[0].approx.is_some() && d.pieces[2].approx.is_some() && d.pieces[4].approx.is_some());
    let out: Vec<&str> = d.left_out.iter().map(|s| s.what.as_str()).collect();
    assert_eq!(out, ["Type Lighting 1 (Type)", "Blink (Blink)"]);
    assert!(d.notes.iter().any(|n| n.contains("choose the device")));
    // The layers on a keyboard with those keys: by Corsair's names.
    let kb = target("corsair:1b1c:1b13", "K70 RGB MK.2", "Corsair", DeviceKind::Keyboard, vec![named_zone("Keys", &["Esc", "F1", "`", "1", "2"].map(String::from))]);
    let r = resolve(&d.pieces, &kb);
    assert_eq!(r.layers[1].leds, Some(vec![[0, 3]]), "Escape, F1, the grave accent and 1");
    let m = matching::suggest(&d.hint, &[kb]);
    assert_eq!((m.device.as_deref(), m.sure), (Some("corsair:1b1c:1b13"), false));
}

const A1_PROFILE: &str = r#"<?xml version="1.0"?><root><header>ASUS_AURA</header><version>1.2</version>
<connecteddevice key="Mainboard_Master"/><connecteddevice key="Vga"/>
<device key="Group"><scene key="S0"><mode key="100"/></scene><scene key="Non-S0"><mode key="5"><led key="0"><color>255</color></led></mode></scene></device>
</root>"#;

fn aura_script(effect: &str, freq: &str) -> String {
    let fx = |key: &str| format!(r#"<effect key="{key}"><waveList><wave><type>SineWave</type><min>0</min><max>1</max><freq>{freq}</freq><bindToSlot><slot key="ALPHA"/></bindToSlot></wave></waveList><initColor><hue>0</hue><saturation>1</saturation><lightness>0.5</lightness><alpha>1</alpha></initColor></effect>"#);
    format!(
        r#"<root><header>AURA_3.0</header><effectProvider><queue><effect key="{effect}0"/></queue></effectProvider>
<viewport><group key="{effect}0"><model>ROG STRIX X570-E GAMING</model><type>Mainboard_Master</type></group>
<group key="{effect}1"><model>RTX 3080</model><type>VGA card</type></group>
<group key="{effect}2"><model>Unkown</model><type>DIMM</type></group>
<group key="{effect}3"><type>AddressableStrip</type><argbid>1</argbid></group></viewport>
<effectList>{}{}{}{}</effectList></root>"#,
        fx(&format!("{effect}0")),
        fx(&format!("{effect}1")),
        fx(&format!("{effect}2")),
        fx(&format!("{effect}3"))
    )
}

#[test]
fn a1_aura_static_script_on_each_device() {
    let profile = xml::parse_str(A1_PROFILE).unwrap();
    let script = xml::parse_str(&aura_script("StaticSingleEff", "0")).unwrap();
    let p = aura::read(Some(&profile), Some(&script), None).unwrap();
    assert_eq!(p.devices.len(), 4);
    for d in &p.devices {
        assert_eq!(d.pieces[0].look, Look::Solid(Rgb::new(255, 0, 0)), "{}", d.hint.name);
    }
    assert_eq!(p.devices[1].hint.kind, Some(DeviceKind::Gpu));
    assert_eq!(p.devices[2].hint.kind, Some(DeviceKind::Memory));
    assert_eq!(p.devices[3].pieces[0].place, Place::Zones(vec![1]), "ARGB header 2");
    assert!(p.left_out.iter().any(|s| s.what.contains("sleeps")), "the sleep scene is ignored");
    let board = target("asus:0b05:19af", "ROG STRIX X570-E GAMING", "ASUS", DeviceKind::Motherboard, vec![ZoneInfo::new("Board", 5, ZoneLayout::Linear)]);
    let m = matching::suggest(&p.devices[0].hint, &[board]);
    assert_eq!((m.device.as_deref(), m.sure), (Some("asus:0b05:19af"), false));
}

#[test]
fn aura_memory_is_offered_the_sticks_whatever_their_maker_all_of_them_for_the_one_entry() {
    let profile = xml::parse_str(A1_PROFILE).unwrap();
    let script = xml::parse_str(&aura_script("StaticSingleEff", "0")).unwrap();
    let p = aura::read(Some(&profile), Some(&script), None).unwrap();
    let memory = &p.devices[2].hint;
    assert_eq!(memory.vendor, None, "the sticks carry their own maker");
    assert_eq!(p.devices[1].hint.vendor.as_deref(), Some("ASUS"));
    let stick = |addr: &str| target(&format!("dram_lighting:i801:{addr}"), &format!("Kingston FURY (0x{addr})"), "Kingston", DeviceKind::Memory, vec![ZoneInfo::new("Stick", 8, ZoneLayout::Linear)]);
    let board = target("asus:0b05:19af", "ROG STRIX X570-E GAMING", "ASUS", DeviceKind::Motherboard, vec![ZoneInfo::new("Board", 5, ZoneLayout::Linear)]);
    // One stick: offered, to check.
    let m = matching::suggest(memory, &[board.clone(), stick("58")]);
    assert_eq!((m.device.as_deref(), m.sure, m.also.len()), (Some("dram_lighting:i801:58"), false, 0));
    // Two: both, for the one entry.
    let m = matching::suggest(memory, &[board, stick("58"), stick("59")]);
    assert_eq!((m.device.as_deref(), m.sure), (Some("dram_lighting:i801:58"), false));
    assert_eq!(m.also, vec!["dram_lighting:i801:59".to_string()]);
    assert_eq!(m.why.as_deref(), Some("all 2 memory sticks: check"));
    // The import takes one device for an entry, or several.
    let item: Item = serde_json::from_value(json!({"path": "x", "profile": "p", "devices": {"a": "one", "b": ["s1", "s2"]}})).unwrap();
    assert_eq!(item.devices["a"].ids(), ["one".to_string()]);
    assert_eq!(item.devices["b"].ids(), ["s1".to_string(), "s2".to_string()]);
}

#[test]
fn a2_aura_breathing_with_a_decimal_comma() {
    let profile = xml::parse_str(A1_PROFILE).unwrap();
    for freq in ["0.8", "0,8"] {
        let script = xml::parse_str(&aura_script("BreathSingleEff", freq)).unwrap();
        let p = aura::read(Some(&profile), Some(&script), None).unwrap();
        assert_eq!(p.devices[0].pieces[0].look, Look::Breathing { colors: vec![Rgb::new(255, 0, 0)], period: 1.25, min: 0.0 }, "{freq}");
    }
    assert!(aura::read(Some(&xml::parse_str("<root><header>X</header></root>").unwrap()), None, None).is_err());
}

/// R1 (4.7): one static layer on a BlackWidow Chroma's cells, as a ZIP.
pub(crate) fn r1() -> Vec<u8> {
    let device = "<Device><Name>RAZER BLACKWIDOW CHROMA</Name><Product_ID>515</Product_ID><Vendor_ID>5426</Vendor_ID><Layout>1</Layout><Handle>7</Handle><Type>2</Type></Device>";
    let cells: String = [(3, 0), (3, 2), (3, 3), (3, 4), (3, 5), (3, 6)].iter().map(|(r, c)| format!("<DeviceCell><Row>{r}</Row><Col>{c}</Col><LedId>0</LedId></DeviceCell>")).collect();
    let xml = format!(
        "<?xml version=\"1.0\"?><LightingEffects><Version>3</Version><Mode>advanced</Mode><Name>England</Name><Guid>g</Guid><Devices>{device}</Devices>\
         <EffectLayers><EffectLayer><Effect>static</Effect><Visible>true</Visible><Alpha>100</Alpha><Name>Red</Name><Regions><EffectRegion>\
         <Cells><Item><Key>{device}</Key><Value>{cells}</Value></Item></Cells><Color><RzColor><Red>255</Red></RzColor></Color></EffectRegion></Regions></EffectLayer>\
         <EffectLayer><Effect>ripple</Effect><Visible>true</Visible><Regions><EffectRegion><Cells><Item><Key>{device}</Key><Value>{cells}</Value></Item></Cells></EffectRegion></Regions></EffectLayer>\
         </EffectLayers></LightingEffects>"
    );
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    z.start_file("8e6c.xml", zip::write::SimpleFileOptions::default()).unwrap();
    z.write_all(xml.as_bytes()).unwrap();
    z.finish().unwrap().into_inner()
}

#[test]
fn r1_razer_static_layer_on_the_listed_keys() {
    let profiles = razer::read(&r1()).unwrap();
    let p = &profiles[0];
    assert_eq!(p.name, "England");
    let d = &p.devices[0];
    assert_eq!(d.hint.usb, Some((0x1532, 0x0203)));
    assert_eq!(d.left_out.len(), 1, "the ripple");
    let names = ["Esc", "A", "S", "D", "F", "G", "H", "Caps Lock"].map(String::from);
    let kb = target("razer_kbd:1532:0203:x", "BlackWidow Chroma", "Razer", DeviceKind::Keyboard, vec![named_zone("Keys", &names)]);
    let r = resolve(&d.pieces, &kb);
    assert_eq!(r.layers.len(), 1);
    assert_eq!(solid(&r.layers[0]), Rgb::new(255, 0, 0));
    assert_eq!(r.layers[0].leds, Some(vec![[1, 5]]), "A to G; Caps Lock and H untouched");
    let m = matching::suggest(&d.hint, &[kb]);
    assert_eq!((m.device.as_deref(), m.sure), (Some("razer_kbd:1532:0203:x"), true));
}

#[test]
fn razer_archives_are_checked_before_reading() {
    // Synapse 4's JSON and other things.
    assert!(razer::sniff(b"{\"a\":1}").unwrap_err().contains("Synapse 4"));
    assert!(razer::sniff(b"hello").is_err());
    // Too many entries.
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for i in 0..65 {
        z.start_file(format!("{i}.xml"), zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(b"<LightingEffects/>").unwrap();
    }
    assert!(razer::read(&z.finish().unwrap().into_inner()).unwrap_err().contains("65 entries"));
    // A name outside the archive is skipped, never followed.
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    z.start_file("../evil.xml", zip::write::SimpleFileOptions::default()).unwrap();
    z.write_all(b"<LightingEffects><Name>x</Name></LightingEffects>").unwrap();
    assert!(razer::read(&z.finish().unwrap().into_inner()).unwrap_err().contains("no Chroma Studio project"));
    // An XML with entities.
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    z.start_file("a.xml", zip::write::SimpleFileOptions::default()).unwrap();
    z.write_all(b"<!DOCTYPE x [<!ENTITY e \"e\">]><LightingEffects>&e;</LightingEffects>").unwrap();
    assert!(razer::read(&z.finish().unwrap().into_inner()).unwrap_err().contains("document type"));
}

#[test]
fn files_are_found_by_program_with_old_copies_only_without_json() {
    let dir = Dir::new("find");
    dir.file("OpenRGB/Old.orp", &L1);
    dir.file("OpenRGB/Evening.orp.bak", &L1);
    dir.file("OpenRGB/Night.orp.bak", &L1);
    dir.file("OpenRGB/sizes.ors", &L1);
    dir.file("OpenRGB/profiles/Evening.json", l2().to_string().as_bytes());
    dir.file("OpenRGB/plugins/settings/effect-profiles/Party", l3().to_string().as_bytes());
    dir.file("OpenRGB/plugins/settings/effect-profiles/Evening.bak", l3().to_string().as_bytes());
    let places = Places { openrgb: vec![dir.0.join("OpenRGB")], ..Places::default() };
    let mut names: Vec<String> = find(&places).iter().map(|f| file_name(&f.path)).collect();
    names.sort();
    assert_eq!(names, ["Evening.json", "Night.orp.bak", "Old.orp", "Party"]);
    // Picked files by what they are.
    let dir2 = Dir::new("picked");
    let export = dir2.file("k70.cueprofile", i1().as_bytes());
    let chroma = dir2.file("england.ChromaEffects", &r1());
    for (p, kind) in [(export, Kind::IcueExport), (chroma, Kind::Razer)] {
        let f = find(&Places { picked: Some(p), ..Places::default() });
        assert_eq!(f[0].kind, kind);
        assert!(read(&f[0], Duration::ZERO).is_ok());
    }
    let all = find(&Places { picked: Some(dir2.0.clone()), ..Places::default() });
    assert_eq!(all.len(), 2, "a picked folder's exports");
}

#[test]
fn icue_profile_folders_name_their_profiles_and_the_one_icue_starts_with() {
    let dir = Dir::new("icue");
    let id = "{4b1e0c5a-1111-2222-3333-444455556666}";
    // The profile folder's files hold the profile right under the root.
    let profile = i1().replacen("<cereal><value0><profile>", "<cereal><profile>", 1).replacen("</profile>", "</profile><value0>", 1);
    let file = dir.file(&format!("CUE5/profiles/{id}.cueprofiledata"), profile.as_bytes());
    dir.file("CUE5/profiles/tree.cueprofileorder", format!("<cereal><list><value0><name>Gaming</name><id>{id}</id></value0></list></cereal>").as_bytes());
    dir.file("CUE5/config.cuecfg", format!("<cereal><value name=\"defaultProfile\">{id}</value></cereal>").as_bytes());
    let f = find(&Places { icue: vec![dir.0.join("CUE5")], ..Places::default() });
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].path, file);
    let r = read(&f[0], Duration::ZERO).unwrap();
    assert_eq!(r.profiles[0].name, "Gaming");
    assert!(r.profiles[0].labels.iter().any(|l| l == "iCUE starts with this one"));
    assert_eq!(r.version.as_deref(), Some("CUE5"));
}

#[test]
fn names_are_made_unique() {
    let taken = vec!["Evening".to_string(), "evening (2)".to_string()];
    assert_eq!(free_name("Evening", &taken), "Evening (3)");
    assert_eq!(free_name("  ", &taken), "Imported lighting");
    assert_eq!(free_name(&"x".repeat(80), &[]).chars().count(), MAX_NAME);
}
