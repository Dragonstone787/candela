//! `candela probe` on made-up device lists: nothing here enumerates real hardware.

use super::*;

fn settings() -> Settings {
    Settings {
        path: PathBuf::from("/probe-test/config.json"),
        config: Config::default(),
        experimental_flag: false,
        rules: Vec::new(),
        notes: Vec::new(),
    }
}

fn experimental() -> Settings {
    Settings {
        experimental_flag: true,
        ..settings()
    }
}

/// `s` with the module for other makers' memory sticks installed and a family of
/// it on, so every bus entry is judged alike.
fn with_sticks(mut s: Settings) -> Settings {
    let mut chosen = modules::initial(&[], &s.config);
    chosen.push(candela_smbus::dram_lighting::DRIVER.into());
    s.config.modules = Some(chosen);
    s.config.smbus.dram_lighting.ene_ddr5 = true;
    s
}

fn listing(hid: Vec<HidIface>, usb: Vec<UsbDev>) -> Listing {
    Listing {
        hid: Ok(hid),
        usb: Ok(usb),
        processes: Vec::new(),
        os: Os::Linux,
        buses: BusFacts::default(),
    }
}

fn usb(vid: u16, pid: u16, port: &str) -> UsbDev {
    UsbDev {
        vid,
        pid,
        port: port.into(),
        interfaces: vec![UsbIface {
            number: 0,
            class: 3,
            subclass: 0,
            protocol: 0,
        }],
        ..UsbDev::default()
    }
}

/// The HID interface a driver entry describes, on the USB device at `port`.
fn iface_for(e: &SupportedDevice, pid: u16, port: &str) -> HidIface {
    HidIface {
        vid: e.vid,
        pid,
        interface: e.interface.unwrap_or(0),
        usage_page: e.usage_page.unwrap_or(0xFF00),
        usage: e.usage.unwrap_or(1),
        path: format!("/dev/hidraw-{port}-{}", e.interface.unwrap_or(0)),
        bus: "usb",
        usb_port: Some(port.into()),
        ..HidIface::default()
    }
}

/// A HID driver entry for one product that filters on its usage page.
fn hub() -> &'static SupportedDevice {
    candela_drivers::lianli_uni_hub_slinf::SUPPORTED
        .iter()
        .find(|e| e.pid.is_some() && e.usage_page.is_some())
        .expect("the UNI HUB entry filters on its usage page")
}

/// The ASUS Aura LED controller 0b05:19af, a lighting device a device rule may name
/// (the rules here named the UNI HUB once: a rule may not name a fan hub now).
fn aura() -> &'static SupportedDevice {
    candela_drivers::rules::known_hid(candela_drivers::rules::UsbId { vid: 0x0B05, pid: 0x19AF }).expect("the Aura controller")
}

fn only<'a>(r: &'a Report, vid_pid: &str) -> &'a DeviceEntry {
    let found: Vec<&DeviceEntry> = r
        .devices
        .iter()
        .filter(|d| format!("{}:{}", d.vid, d.pid) == vid_pid)
        .collect();
    assert_eq!(found.len(), 1, "{vid_pid} in {:#?}", r.devices);
    found[0]
}

#[test]
fn a_supported_device_is_judged_by_the_settings() {
    let e = hub();
    let pid = e.pid.unwrap();
    let mut other = iface_for(e, pid, "1-4");
    other.interface = 1;
    other.usage_page = 0x0001;
    let l = listing(
        vec![iface_for(e, pid, "1-4"), other],
        vec![usb(e.vid, pid, "1-4")],
    );
    let r = judge(&l, &settings());
    let d = only(&r, &format!("{:04x}:{:04x}", e.vid, pid));
    assert_eq!(d.location, "usb 1-4");
    assert_eq!(d.hid.len(), 2, "both interfaces belong to the device");
    assert_eq!(d.matches.len(), 1);
    let m = &d.matches[0];
    assert_eq!((m.kind, m.driver.as_str()), ("lighting", e.driver));
    assert_eq!(m.module, Some("Lian Li UNI HUB (SL-INF)"));
    assert_eq!(m.experimental, e.experimental);
    assert_eq!(
        m.interfaces.len(),
        1,
        "only the interface with the right usage page: {:?}",
        m.interfaces
    );
    assert!(m.interfaces[0].contains(&format!("usage page {:04x}", e.usage_page.unwrap())));
    if e.experimental {
        assert_eq!(m.verdict, Verdict::Experimental);
        assert!(m.why.contains("experimental drivers"));
    }
    // The same device with experimental drivers on, its module removed, native drivers off.
    let open = &judge(&l, &experimental()).devices[0].matches[0];
    assert_eq!(
        (open.verdict, open.why.as_str()),
        (Verdict::Open, "Candela opens it")
    );
    let mut s = experimental();
    s.config.modules = Some(vec!["corsair_dram".into()]);
    let m = &judge(&l, &s).devices[0].matches[0];
    assert_eq!(m.verdict, Verdict::NotInstalled);
    assert!(
        m.why.contains("Lian Li UNI HUB (SL-INF) module"),
        "{}",
        m.why
    );
    let mut s = experimental();
    s.config.hid = false;
    assert_eq!(
        judge(&l, &s).devices[0].matches[0].verdict,
        Verdict::NativeOff
    );
}

#[test]
fn usage_pages_decide_as_in_the_device_search() {
    let e = hub();
    let pid = e.pid.unwrap();
    let mut wrong = iface_for(e, pid, "1-4");
    wrong.usage_page ^= 0x0100;
    let r = judge(
        &listing(vec![wrong], vec![usb(e.vid, pid, "1-4")]),
        &experimental(),
    );
    assert!(
        r.devices[0].matches.is_empty(),
        "{:?}",
        r.devices[0].matches
    );
    // An entry for any product of a vendor matches by usage page alone.
    let any = candela_drivers::supported_devices()
        .into_iter()
        .find(|e| e.pid.is_none() && e.usage_page.is_some())
        .expect("an entry for any product");
    let r = judge(
        &listing(
            vec![iface_for(any, 0x0B2F, "3-1")],
            vec![usb(any.vid, 0x0B2F, "3-1")],
        ),
        &settings(),
    );
    assert_eq!(r.devices[0].matches[0].driver, any.driver);
}

#[test]
fn every_driver_entry_matches_the_interface_it_describes() {
    let table: Vec<&'static SupportedDevice> = candela_drivers::supported_devices()
        .into_iter()
        .filter(|e| e.driver != candela_drivers::lianli_wireless::DRIVER)
        .collect();
    for e in &table {
        let mut h = iface_for(e, e.pid.unwrap_or(0x1234), "1-1");
        if let Some(c) = e.collection {
            // Windows names each top-level collection in the path.
            h.path = format!(
                r"\\?\hid#vid_{:04x}&pid_{:04x}&mi_00&col{c:02x}#7&1&0&0000#{{4d1e55b2}}",
                h.vid, h.pid
            );
            assert!(entry_matches(e, &h), "{} {}", e.vendor, e.name);
            h.path = h
                .path
                .replace(&format!("&col{c:02x}"), &format!("&col{:02x}", c + 1));
            assert!(
                !entry_matches(e, &h),
                "{} {}: another collection",
                e.vendor,
                e.name
            );
        } else {
            assert!(entry_matches(e, &h), "{} {}", e.vendor, e.name);
        }
    }
}

#[test]
fn device_rules_come_after_the_built_in_entries() {
    let known = aura();
    let json = serde_json::json!({
        "id": "test.aura_rev9", "name": "Aura rev. 9", "vendor": "ASUS",
        "usb": { "vid": format!("{:04x}", known.vid), "pid": "a1f9" },
        "like": { "vid": format!("{:04x}", known.vid), "pid": format!("{:04x}", known.pid.unwrap()) }
    });
    let rule = DeviceRule::parse(&json.to_string()).unwrap();
    let s = Settings {
        rules: vec![rule],
        ..settings()
    };
    let l = listing(
        vec![iface_for(known, 0xA1F9, "2-1")],
        vec![usb(known.vid, 0xA1F9, "2-1")],
    );
    let r = judge(&l, &s);
    let m = &r.devices[0].matches[0];
    assert_eq!(m.rule.as_deref(), Some("test.aura_rev9"));
    assert_eq!(
        (m.driver.as_str(), m.name.as_str()),
        (known.driver, "Aura rev. 9")
    );
    assert!(m.experimental, "a rule's device is always experimental");
    assert_eq!(m.verdict, Verdict::Experimental);
    assert_eq!(r.settings.device_rules, ["test.aura_rev9"]);
    // Without the rule nothing takes it.
    assert!(judge(&l, &settings()).devices[0].matches.is_empty());
}

#[test]
fn raw_usb_devices_are_matched_by_their_ids() {
    let bulk = candela_lcd::supported_lcds()
        .into_iter()
        .find(|e| e.usb_bulk)
        .expect("a raw-USB screen");
    let (tx, rx) = (
        candela_drivers::lianli_wireless::TX_IDS[0],
        candela_drivers::lianli_wireless::RX_IDS[0],
    );
    let l = listing(
        Vec::new(),
        vec![
            usb(bulk.vid, bulk.pid, "1-1"),
            usb(tx.0, tx.1, "1-2"),
            usb(rx.0, rx.1, "1-3"),
            usb(0x0483, 0x5740, "1-4"),
            usb(0x8087, 0x0033, "1-5"),
        ],
    );
    // The WireView module is installed (the settings name its port).
    let mut x = experimental();
    x.config.sensors.wireview_port = Some("COM5".into());
    let r = judge(&l, &x);
    let screen = &only(&r, &format!("{:04x}:{:04x}", bulk.vid, bulk.pid)).matches[0];
    assert_eq!(
        (screen.kind, screen.driver.as_str()),
        ("screen", bulk.driver)
    );
    let t = &only(&r, &format!("{:04x}:{:04x}", tx.0, tx.1)).matches[0];
    let x = &only(&r, &format!("{:04x}:{:04x}", rx.0, rx.1)).matches[0];
    assert_eq!(
        (t.driver.as_str(), x.driver.as_str()),
        ("lianli_wireless", "lianli_wireless")
    );
    assert!(t.name.ends_with("(transmitter dongle)") && x.name.ends_with("(receiver dongle)"));
    assert!(t.experimental && t.verdict == Verdict::Open);
    let wv = &only(&r, "0483:5740").matches[0];
    assert_eq!((wv.kind, wv.verdict), ("sensor", Verdict::Open));
    // ...once its module is installed.
    let mut s = settings();
    s.config.modules = Some(Vec::new());
    assert_eq!(only(&judge(&l, &s), "0483:5740").matches[0].verdict, Verdict::Off);
    assert!(only(&r, "8087:0033").matches.is_empty());
    // The wireless driver needs experimental drivers; the WireView its sensor source.
    let mut s = settings();
    s.config.sensors.wireview_port = Some("COM5".into());
    s.config.sensors.wireview = false;
    let r = judge(&l, &s);
    assert_eq!(
        only(&r, &format!("{:04x}:{:04x}", tx.0, tx.1)).matches[0].verdict,
        Verdict::Experimental
    );
    assert_eq!(only(&r, "0483:5740").matches[0].verdict, Verdict::Off);
}

#[test]
fn a_screen_that_is_a_disk_is_told_from_other_disks_by_its_exact_ids() {
    let disk = |vid, pid, port: &str| UsbDev {
        interfaces: vec![UsbIface {
            number: 0,
            class: 0x08,
            subclass: 0x06,
            protocol: 0x50,
        }],
        ..usb(vid, pid, port)
    };
    let l = listing(
        Vec::new(),
        vec![
            disk(0x0402, 0x3922, "1-1"),
            // A stick, and the screen's chip in its flash programmer.
            disk(0x0781, 0x5567, "1-2"),
            disk(0x0402, 0x2019, "1-3"),
        ],
    );
    let r = judge(&l, &experimental());
    let screen = &only(&r, "0402:3922").matches;
    assert_eq!(screen.len(), 1);
    assert_eq!(
        (screen[0].kind, screen[0].driver.as_str(), screen[0].verdict),
        ("screen", "thermalright_disk_lcd", Verdict::Open)
    );
    assert!(only(&r, "0781:5567").matches.is_empty());
    assert!(only(&r, "0402:2019").matches.is_empty());
    // Only with experimental drivers on.
    let r = judge(&l, &settings());
    let screen = &only(&r, "0402:3922").matches[0];
    assert_eq!(screen.verdict, Verdict::Experimental);
}

#[test]
fn wave_devices_are_audio_devices_opened_on_linux_and_the_first_generation_on_windows() {
    let wave = &candela_drivers::elgato_wave::SUPPORTED[0];
    let pid = wave.pid.expect("a Wave entry names its product");
    let ids = format!("{:04x}:{pid:04x}", wave.vid);
    // The Wave:3 MK.2, which Candela reaches on Linux only.
    let mk2 = "0fd9:00ca";
    // 0FD9:0071 is a Wave in firmware-update mode: no driver of Candela's takes it.
    let mut l = listing(
        Vec::new(),
        vec![
            usb(wave.vid, pid, "1-1"),
            usb(0x0FD9, 0x0071, "1-2"),
            usb(0x0FD9, 0x00CA, "1-3"),
        ],
    );
    let r = judge(&l, &experimental());
    let m = &only(&r, &ids).matches[0];
    assert_eq!(
        (m.kind, m.driver.as_str(), m.verdict),
        ("audio", "elgato_wave", Verdict::Open)
    );
    assert!(m.experimental);
    assert!(only(&r, "0fd9:0071").matches.is_empty());
    assert_eq!(only(&r, mk2).matches[0].verdict, Verdict::Open);
    // Its driver is experimental.
    assert_eq!(
        only(&judge(&l, &settings()), &ids).matches[0].verdict,
        Verdict::Experimental
    );
    // On Windows the first generation goes through Elgato's driver; the MK.2
    // family and the Pro aren't reached there.
    l.os = Os::Windows;
    let r = judge(&l, &experimental());
    let m = &only(&r, &ids).matches[0];
    assert_eq!(m.verdict, Verdict::Open);
    assert!(m.why.contains("Elgato's driver"), "{}", m.why);
    assert!(only(&r, "0fd9:0071").matches.is_empty());
    let m = &only(&r, mk2).matches[0];
    assert_eq!(m.verdict, Verdict::Unavailable);
    assert!(m.why.contains("Linux only"), "{}", m.why);
    assert_eq!(
        only(&judge(&l, &settings()), &ids).matches[0].verdict,
        Verdict::Experimental
    );
    // Elsewhere none is.
    l.os = Os::Other;
    let r = judge(&l, &experimental());
    for ids in [ids.as_str(), mk2] {
        let m = &only(&r, ids).matches[0];
        assert_eq!(m.verdict, Verdict::Unavailable, "{ids}");
        assert!(m.why.contains("Linux and Windows only"), "{}", m.why);
    }
}

#[test]
fn asetek_coolers_are_opened_on_linux_and_windows_and_the_shared_id_never() {
    let mut l = listing(Vec::new(), vec![usb(0x1B1C, 0x0C12, "1-1"), usb(0x2433, 0xB200, "1-2")]);
    for os in [Os::Linux, Os::Windows] {
        l.os = os;
        let r = judge(&l, &experimental());
        let m = &only(&r, "1b1c:0c12").matches[0];
        assert_eq!((m.driver.as_str(), m.verdict), ("asetek", Verdict::Open), "{os:?}");
        let m = &only(&r, "2433:b200").matches[0];
        assert_eq!(m.verdict, Verdict::Unavailable, "{os:?}");
        assert!(m.why.contains("can't be told apart"), "{}", m.why);
    }
    l.os = Os::Other;
    let r = judge(&l, &experimental());
    let m = &only(&r, "1b1c:0c12").matches[0];
    assert_eq!(m.verdict, Verdict::Unavailable);
    assert_eq!(m.why, "not opened: Candela opens these Corsair coolers on Linux and Windows only");
}

#[test]
fn an_aio_with_a_screen_is_a_screen_and_lighting() {
    let h = HidIface {
        vid: 0x0416,
        pid: 0x7391,
        interface: 1,
        usage_page: 0xFF1B,
        usage: 1,
        path: "/dev/hidraw7".into(),
        bus: "usb",
        usb_port: Some("1-9".into()),
        ..HidIface::default()
    };
    let r = judge(
        &listing(vec![h], vec![usb(0x0416, 0x7391, "1-9")]),
        &experimental(),
    );
    let kinds: Vec<(&str, &str)> = r.devices[0]
        .matches
        .iter()
        .map(|m| (m.kind, m.driver.as_str()))
        .collect();
    assert_eq!(
        kinds,
        [("screen", "lianli_hid_lcd"), ("AIO lighting", "lianli_aio")]
    );
    assert!(
        r.devices[0].matches[1]
            .why
            .contains("once a lighting mode needs it")
    );
}

#[test]
fn hid_interfaces_join_their_usb_device() {
    let e = hub();
    let pid = e.pid.unwrap();
    // Two of the same device: told apart by their sysfs port (Linux).
    let l = listing(
        vec![iface_for(e, pid, "1-5"), iface_for(e, pid, "1-4")],
        vec![usb(e.vid, pid, "1-4"), usb(e.vid, pid, "1-5")],
    );
    let r = judge(&l, &settings());
    assert_eq!(r.devices.len(), 2);
    for d in &r.devices {
        assert_eq!(d.hid.len(), 1);
        assert!(
            d.hid[0]
                .path
                .contains(d.location.trim_start_matches("usb ")),
            "{d:?}"
        );
    }
    // Elsewhere: by serial number when the ids are shared.
    let with_serial = |port: &str, serial: &str| UsbDev {
        serial: Some(serial.into()),
        ..usb(e.vid, pid, port)
    };
    let mut h = iface_for(e, pid, "x");
    h.usb_port = None;
    h.serial = Some("B".into());
    let r = judge(
        &listing(
            vec![h.clone()],
            vec![with_serial("1-4", "A"), with_serial("1-5", "B")],
        ),
        &settings(),
    );
    let joined: Vec<&str> = r
        .devices
        .iter()
        .filter(|d| !d.hid.is_empty())
        .map(|d| d.location.as_str())
        .collect();
    assert_eq!(joined, ["usb 1-5"]);
    // Bluetooth interfaces have no USB device; Windows collections of one device
    // stay together.
    let bt = HidIface {
        vid: 0x046D,
        pid: 0xB023,
        path: "/dev/hidraw9".into(),
        bus: "bluetooth",
        product: Some("MX Master 3".into()),
        ..HidIface::default()
    };
    let col = |n: u8| HidIface {
        vid: 0x0B05,
        pid: 0x1AD0,
        interface: 2,
        path: format!(r"\\?\hid#vid_0b05&pid_1ad0&mi_02&col{n:02}#8&2a1b3c&0&000{n}#{{4d1e55b2}}"),
        bus: "usb",
        ..HidIface::default()
    };
    let r = judge(&listing(vec![bt, col(1), col(2)], Vec::new()), &settings());
    assert_eq!(only(&r, "046d:b023").location, "bluetooth");
    assert_eq!(only(&r, "0b05:1ad0").hid.len(), 2);
    // Without the USB list, two hubs that report one serial number stay two.
    let twin = |port: &str| HidIface {
        serial: Some("6243168001".into()),
        ..iface_for(e, pid, port)
    };
    let r = judge(&listing(vec![twin("1-4"), twin("1-5")], Vec::new()), &settings());
    assert_eq!(r.devices.len(), 2);
}

#[test]
fn failed_lists_become_notes() {
    let l = Listing {
        hid: Err("listing HID devices: no hidraw".into()),
        ..listing(Vec::new(), vec![usb(0x8087, 0x0033, "1-5")])
    };
    let r = judge(&l, &settings());
    assert_eq!(r.notes, ["listing HID devices: no hidraw"]);
    assert_eq!(r.devices.len(), 1);
}

#[test]
fn other_lighting_programs_are_named() {
    let mut l = listing(Vec::new(), Vec::new());
    l.processes = [
        "explorer.exe",
        "iCUE.exe",
        "LightingService.exe",
        "OpenRGB.exe",
    ]
    .map(String::from)
    .to_vec();
    l.os = Os::Windows;
    l.buses = BusFacts {
        nvapi: Some(true),
        ..BusFacts::default()
    };
    let r = judge(&l, &experimental());
    let apps: Vec<&str> = r.conflicts.iter().map(|c| c.app).collect();
    assert_eq!(apps, ["iCUE", "Armoury Crate / Aura", "OpenRGB"]);
    assert_eq!(r.conflicts[0].processes, ["icue"]);
    // The graphics card's controller allows one writer only.
    let gpu = &r.buses[1];
    assert!(gpu.reachable);
    assert_eq!(gpu.verdict, Verdict::Unavailable);
    assert!(
        gpu.why.contains("LightingService.exe") && gpu.why.contains("OpenRGB.exe"),
        "{}",
        gpu.why
    );
    assert!(
        r.buses[0].notes.iter().any(|n| n.contains("iCUE.exe")),
        "{:?}",
        r.buses[0].notes
    );
}

#[test]
fn each_graphics_card_maker_has_its_own_programs() {
    let mut l = listing(Vec::new(), Vec::new());
    l.os = Os::Windows;
    l.buses = BusFacts {
        nvapi: Some(true),
        ..BusFacts::default()
    };
    // (process, stops the ASUS card, stops the Gigabyte card)
    for (process, asus, gigabyte) in [
        ("LightingService.exe", true, false),
        ("GCC.exe", false, true),
        ("RGBFusion.exe", false, true),
        ("OpenRGB.exe", true, true),
        // A compiler.
        ("gcc.exe", false, false),
    ] {
        l.processes = vec![process.into()];
        let r = judge(&l, &experimental());
        for (driver, stopped) in [
            (candela_smbus::ene::DRIVER, asus),
            (candela_smbus::gigabyte_gpu::DRIVER, gigabyte),
        ] {
            let b = r.buses.iter().find(|b| b.module == driver).unwrap();
            assert!(b.reachable);
            assert_eq!(b.verdict == Verdict::Unavailable, stopped, "{process}: {b:?}");
        }
    }
    // Both makers' lists have Radeon cards.
    l.processes.clear();
    l.buses = BusFacts {
        nvapi: Some(false),
        adl: Some(true),
        ..BusFacts::default()
    };
    let r = judge(&l, &experimental());
    assert!(r.buses[1].reachable && r.buses[3].reachable);
}

#[test]
fn windows_buses_need_pawnio_and_nvapi() {
    let mut l = listing(Vec::new(), Vec::new());
    l.os = Os::Windows;
    l.buses = BusFacts {
        pawnio: Some(PawnIoFacts {
            version: Some("2.0.1".into()),
            dir: Some(r"C:\Program Files\PawnIO".into()),
            library: true,
        }),
        pawnio_module: Some(true),
        module_dir: Some(r"C:\Program Files\Candela".into()),
        admin: Some(true),
        nvapi: Some(true),
        // For PowerColor's and Sapphire's cards, all Radeons.
        adl: Some(true),
        ..BusFacts::default()
    };
    let r = judge(&l, &with_sticks(settings()));
    assert!(r.buses.iter().all(|b| b.reachable));
    assert!(
        r.buses.iter().all(|b| b.verdict == Verdict::Experimental),
        "{:?}",
        r.buses
    );
    assert!(r.buses[0].notes[0].contains("PawnIO 2.0.1 installed"));
    let r = judge(&l, &with_sticks(experimental()));
    assert!(r.buses.iter().all(|b| b.verdict == Verdict::Open));
    // No PawnIO, no module file, no administrator rights, no NVIDIA driver.
    l.buses = BusFacts {
        pawnio_module: Some(false),
        module_dir: Some(r"C:\Candela".into()),
        admin: Some(false),
        nvapi: Some(false),
        ..BusFacts::default()
    };
    let r = judge(&l, &with_sticks(experimental()));
    assert!(
        r.buses
            .iter()
            .all(|b| !b.reachable && b.verdict == Verdict::Unavailable)
    );
    let ram = r.buses[0].notes.join("\n");
    assert!(
        ram.contains("PawnIO is not installed")
            && ram.contains(r"SmbusPIIX4.bin is missing from C:\Candela")
    );
    assert!(ram.contains("administrator rights"));
    assert!(r.buses[1].notes[0].contains("NVAPI not found"));
    assert!(r.buses[1].notes[1].contains("ADL not found"));
}

#[test]
fn a_radeon_cards_bus_counts_too() {
    // Windows with AMD's driver and no NVIDIA one: ADL reaches the card.
    let mut l = listing(Vec::new(), Vec::new());
    l.os = Os::Windows;
    l.buses = BusFacts {
        nvapi: Some(false),
        adl: Some(true),
        ..BusFacts::default()
    };
    let r = judge(&l, &experimental());
    let gpu = &r.buses[1];
    assert!(gpu.reachable && gpu.verdict == Verdict::Open, "{gpu:?}");
    assert!(gpu.notes.iter().any(|n| n.contains("ADL found")));
    // Linux with amdgpu's OEM bus (Linux 6.15 and newer) and no NVIDIA adapter.
    let mut l = listing(Vec::new(), Vec::new());
    l.buses = BusFacts {
        i2c_dev: Some(true),
        i2c_adapters: vec![
            I2cAdapter {
                number: 4,
                name: "AMDGPU DM i2c hw bus 0".into(),
            },
            I2cAdapter {
                number: 9,
                name: "AMDGPU DM i2c OEM bus".into(),
            },
        ],
        nvidia_driver: Some(false),
        ..BusFacts::default()
    };
    let r = judge(&l, &experimental());
    let gpu = &r.buses[1];
    assert!(gpu.reachable && gpu.verdict == Verdict::Open, "{gpu:?}");
    assert!(gpu.notes.iter().any(|n| n.contains("i2c-9") && !n.contains("i2c-4")));
    // Without the OEM bus (an older kernel), nothing reaches it.
    l.buses.i2c_adapters.truncate(1);
    let r = judge(&l, &experimental());
    assert!(!r.buses[1].reachable);
    assert!(r.buses[1].notes.iter().any(|n| n.contains("6.15")));
}

#[test]
fn linux_buses_are_the_i2c_adapters() {
    let mut l = listing(Vec::new(), Vec::new());
    l.buses = BusFacts {
        i2c_dev: Some(true),
        i2c_adapters: vec![
            I2cAdapter {
                number: 0,
                name: "SMBus PIIX4 adapter port 0 at 0b00".into(),
            },
            I2cAdapter {
                number: 3,
                name: "NVIDIA i2c adapter 1 at 1:00.0".into(),
            },
            I2cAdapter {
                number: 5,
                name: "AMDGPU DM i2c hw bus 0".into(),
            },
        ],
        nvidia_driver: Some(true),
        ..BusFacts::default()
    };
    let all_but = |l: &Listing, out_of_reach: &[&str]| {
        let r = judge(l, &with_sticks(experimental()));
        assert!(
            r.buses.iter().all(|b| b.reachable != out_of_reach.contains(&b.module) && b.reachable == (b.verdict == Verdict::Open)),
            "{:?}",
            r.buses
        );
        r
    };
    // ASRock's cards have no NVIDIA GPU: a Radeon, or Intel's. PowerColor's and
    // Sapphire's are Radeons.
    let powercolor = candela_smbus::powercolor_gpu::DRIVER;
    let sapphire = candela_smbus::sapphire_gpu::DRIVER;
    all_but(&l, &[candela_smbus::asrock_gpu::DRIVER, powercolor, sapphire]);
    l.buses.i2c_adapters.push(I2cAdapter {
        number: 7,
        name: "Synopsys DesignWare I2C adapter".into(),
    });
    all_but(&l, &[powercolor, sapphire]);
    l.buses.i2c_adapters.push(I2cAdapter {
        number: 9,
        name: "AMDGPU DM i2c OEM bus".into(),
    });
    let r = all_but(&l, &[]);
    assert!(
        r.buses[0]
            .notes
            .iter()
            .any(|n| n.contains("i2c-0") && !n.contains("i2c-5"))
    );
    assert!(r.buses[1].notes.iter().any(|n| n.contains("i2c-3")));
    l.buses.i2c_dev = Some(false);
    let r = judge(&l, &with_sticks(experimental()));
    assert!(r.buses.iter().all(|b| !b.reachable));
    assert!(r.buses[0].notes[0].contains("modprobe i2c-dev"));
}

#[test]
fn other_makers_sticks_wait_for_their_module_and_a_family() {
    let mut l = listing(Vec::new(), Vec::new());
    l.buses = BusFacts {
        i2c_dev: Some(true),
        i2c_adapters: vec![I2cAdapter {
            number: 0,
            name: "SMBus PIIX4 adapter port 0 at 0b00".into(),
        }],
        ..BusFacts::default()
    };
    let sticks = |r: &Report| {
        r.buses
            .iter()
            .find(|b| b.module == candela_smbus::dram_lighting::DRIVER)
            .cloned()
            .expect("the memory sticks' entry")
    };
    // Not installed at first, unlike Corsair's sticks on the same bus.
    let r = judge(&l, &experimental());
    assert_eq!((r.buses[0].verdict, sticks(&r).verdict), (Verdict::Open, Verdict::NotInstalled));
    // Installed with every family off: nothing is looked for.
    let mut s = experimental();
    s.config.modules = Some(vec![candela_smbus::dram_lighting::DRIVER.into()]);
    let b = sticks(&judge(&l, &s));
    assert_eq!(b.verdict, Verdict::Off, "{}", b.why);
    assert!(b.why.contains("smbus.dram_lighting"), "{}", b.why);
    // A family on: looked for, on the RAM's bus.
    s.config.smbus.dram_lighting.ene_ddr4 = true;
    let b = sticks(&judge(&l, &s));
    assert!(b.reachable && b.verdict == Verdict::Open, "{b:?}");
    assert!(b.notes.iter().any(|n| n.contains("i2c-0")), "{:?}", b.notes);
    assert!(b.notes.iter().any(|n| n == "switched on: ENE DDR4 sticks"), "{:?}", b.notes);
    // Not while a program that drives the memory bus runs.
    l.processes = vec!["SignalRgb.exe".into()];
    let b = sticks(&judge(&l, &s));
    assert_eq!(b.verdict, Verdict::Unavailable);
    assert!(b.why.contains("SignalRGB"), "{}", b.why);
}

#[test]
fn the_report_reads_well_and_as_json() {
    let e = hub();
    let pid = e.pid.unwrap();
    let mut l = listing(
        vec![iface_for(e, pid, "1-4")],
        vec![
            UsbDev {
                manufacturer: Some("ENE".into()),
                product: Some("LianLi-UNI FAN-SL-INF-v1.0".into()),
                serial: Some("SN-4A7F-0042".into()),
                ..usb(e.vid, pid, "1-4")
            },
            UsbDev {
                product: Some("Wireless Receiver".into()),
                manufacturer: Some("Microsoft".into()),
                ..usb(0x045E, 0x07A5, "1-6")
            },
        ],
    );
    l.processes = vec!["L-Connect 3.exe".into()];
    let r = judge(&l, &settings());
    let text = human(&r);
    for want in [
        "read-only",
        "Settings: /probe-test/config.json",
        "modules: all, until the first device search decides",
        "Devices Candela has a driver for: 1",
        &format!(
            "{:04x}:{pid:04x}  ENE LianLi-UNI FAN-SL-INF-v1.0  [usb 1-4]",
            e.vid
        ),
        "driver lianli_uni_hub_slinf, module Lian Li UNI HUB (SL-INF)",
        "Other USB and HID devices: 1",
        "045e:07a5  Microsoft Wireless Receiver  [usb 1-6]",
        "Other lighting programs running: 1",
        "L-Connect (fights over Lian Li fans, hubs and AIOs): l-connect 3",
        "Graphics card and RAM lighting:",
    ] {
        assert!(text.contains(want), "{want:?} missing from:\n{text}");
    }
    let json = serde_json::to_value(&r).unwrap();
    assert_eq!(json["os"], "linux");
    assert_eq!(json["settings"]["experimental_drivers"], false);
    let m = &json["devices"][0]["matches"][0];
    assert_eq!(m["driver"], "lianli_uni_hub_slinf");
    assert_eq!(
        m["verdict"],
        if e.experimental {
            "experimental"
        } else {
            "open"
        }
    );
    assert_eq!(
        json["devices"][0]["hid"][0]["usage_page"],
        format!("{:04x}", e.usage_page.unwrap())
    );
    assert_eq!(json["conflicts"][0]["app"], "L-Connect");
    assert!(json["buses"].as_array().is_some_and(|b| b.len() == 15));
    assert_eq!(json["buses"][2]["module"], candela_smbus::dram_lighting::DRIVER);
    // Serial numbers are only used to tell devices apart, never shown.
    assert!(!json.to_string().contains("SN-4A7F-0042") && !text.contains("SN-4A7F-0042"));
}

#[test]
fn usb_ports_come_from_sysfs() {
    let p = Path::new(
        "/sys/devices/pci0000:00/0000:00:14.0/usb1/1-4/1-4.2/1-4.2:1.1/0003:1B1C:0C1E.0005",
    );
    assert_eq!(usb_port_from_sysfs(p).as_deref(), Some("1-4.2"));
    let bt =
        Path::new("/sys/devices/platform/AMDI0010:01/i2c-1/i2c-ELAN0001:00/0018:04F3:3195.0003");
    assert_eq!(usb_port_from_sysfs(bt), None);
}

#[test]
fn help_says_it_opens_and_writes_nothing() {
    for words in [
        "Read-only",
        "No device is",
        "opened for reading or writing",
        "nothing is sent to any device",
        "no file is",
    ] {
        assert!(USAGE.contains(words), "{words}");
    }
    assert_eq!(command(&["--help".into()]), 0);
    assert_eq!(command(&["--bogus".into()]), 2);
    assert_eq!(command(&["--config".into()]), 2);
}

#[test]
fn raw_usb_devices_and_their_parts_come_from_the_descriptors() {
    let raw: Vec<&candela_drivers::Descriptor> = candela_drivers::DRIVERS
        .iter()
        .filter(|d| matches!(d.open, Open::Usb))
        .collect();
    assert!(!raw.is_empty());
    for d in raw {
        for part in d.parts {
            let l = listing(Vec::new(), vec![usb(part.vid, part.pid, "7-1")]);
            let r = judge(&l, &experimental());
            let m = &r.devices[0].matches;
            assert_eq!(
                m.len(),
                1,
                "{} {:04x}:{:04x}: {m:?}",
                d.id,
                part.vid,
                part.pid
            );
            assert_eq!((m[0].driver.as_str(), m[0].kind), (d.id, "lighting"));
            assert!(
                m[0].name.ends_with(&format!("({})", part.what)),
                "{}",
                m[0].name
            );
            assert_eq!(m[0].experimental, d.experimental);
            assert_eq!(m[0].module, Some(d.name));
        }
    }
}

/// The AXi power supplies known by name only are said not to be opened; the others
/// are opened.
#[test]
fn an_axi_known_by_name_only_is_not_opened() {
    for (pid, verdict) in [(0x1c0e, Verdict::Unavailable), (0x1c01, Verdict::Unavailable), (0x1c11, Verdict::Open)] {
        let l = listing(Vec::new(), vec![usb(0x1b1c, pid, "7-1")]);
        let r = judge(&l, &experimental());
        let m = &r.devices[0].matches;
        assert_eq!(m.len(), 1, "{pid:04x}: {m:?}");
        assert_eq!((m[0].driver.as_str(), m[0].verdict), (candela_drivers::corsair_axi::DRIVER, verdict), "{pid:04x}");
        if verdict == Verdict::Unavailable {
            assert_eq!(m[0].why, "not opened: Candela knows this model by name only");
        }
    }
}

#[test]
fn rules_are_judged_as_detection_judges_them() {
    let known = aura();
    // A rule that doesn't check out (no name) is left out by detection, and here.
    let rule = DeviceRule {
        format: candela_drivers::rules::FORMAT.into(),
        id: "test.aura_rev8".into(),
        name: " ".into(),
        vendor: String::new(),
        usb: candela_drivers::rules::UsbId {
            vid: known.vid,
            pid: 0xA1F8,
        },
        like: candela_drivers::rules::UsbId {
            vid: known.vid,
            pid: known.pid.unwrap(),
        },
        description: String::new(),
        author: String::new(),
        version: 1,
    };
    assert!(rule.validate().is_err() && rule.entry().is_some());
    let s = Settings {
        rules: vec![rule],
        ..experimental()
    };
    let l = listing(
        vec![iface_for(known, 0xA1F8, "2-2")],
        vec![usb(known.vid, 0xA1F8, "2-2")],
    );
    assert!(judge(&l, &s).devices[0].matches.is_empty());
    // Nor one like a fan hub, whose driver runs fans, as a file from before such
    // rules were refused would have it.
    let hub = hub();
    let rule = DeviceRule {
        name: "UNI HUB rev. 8".into(),
        like: candela_drivers::rules::UsbId { vid: hub.vid, pid: hub.pid.unwrap() },
        ..s.rules[0].clone()
    };
    assert!(rule.validate().unwrap_err().contains("runs fans"));
    let s = Settings {
        rules: vec![rule],
        ..experimental()
    };
    // Its device, on the hub's interface.
    let l = listing(
        vec![HidIface { vid: known.vid, ..iface_for(hub, 0xA1F8, "2-2") }],
        vec![usb(known.vid, 0xA1F8, "2-2")],
    );
    assert!(judge(&l, &s).devices[0].matches.is_empty());
}
