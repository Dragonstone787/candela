//! Finding, reading and matching the files, with folders of the test's own.

use super::*;
use candela_gpu::Pci;
use candela_gpu::fake::FakeGpu;

/// The RTX 3090 of the description's G3 at bus 0x0a.
pub(crate) fn g3_card(id: &str) -> FakeGpu {
    let mut g = FakeGpu::nvidia(id, "NVIDIA GeForce RTX 3090");
    g.pci = Some(Pci {
        bus: 0x0a,
        device: 0,
        function: 0,
        vendor: 0x10DE,
        device_id: 0x2204,
        subsystem_vendor: 0x3842,
        subsystem_device: 0x3987,
    });
    g
}

/// G3's file name at bus `bus` (decimal, as Afterburner writes it).
pub(crate) fn g3_name(bus: u32) -> String {
    format!("VEN_10DE&DEV_2204&SUBSYS_39873842&REV_A1&BUS_{bus}&DEV_0&FN_0.cfg")
}

/// A card file: start-up off, one plain slot (no curve, as G8 has it).
pub(crate) const PLAIN: &str = "[Startup]\nFormat=2\nPowerLimit=\nCoreClkBoost=\n[Profile1]\nFormat=2\nPowerLimit=90\nThermalLimit=75\nCoreClkBoost=-100000\nMemClkBoost=500000\nFanMode=1\nFanSpeed=30\n[Profile2]\nFormat=2\n[Defaults]\nFormat=2\n";

/// A folder of the test's own, removed at the end.
pub(crate) struct Dir(pub PathBuf);

impl Dir {
    pub(crate) fn new(name: &str) -> Self {
        let d = std::env::temp_dir().join(format!("candela-import-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }

    pub(crate) fn file(&self, rel: &str, text: &str) -> PathBuf {
        let p = self.0.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, text).unwrap();
        p
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn places(dir: &Dir) -> Places {
    Places {
        picked: Some(dir.0.clone()),
        ..Places::default()
    }
}

#[test]
fn a_cards_file_is_found_matched_and_translated() {
    let dir = Dir::new("match");
    dir.file(&g3_name(10), PLAIN);
    dir.file("MSIAfterburner.cfg", "[Settings]\nStartUp=1\n");
    dir.file("Profile1.cfg", "[Settings]\r\nProfile1=1\r\n");
    dir.file("VEN_10DE&DEV_2B85&SUBSYS_89E31043&REV_A1&BUS_1&DEV_0&FN_0.cfg", PLAIN);
    dir.file("VEN_10DE&DEV_0000&SUBSYS_00000000&REV_A1&BUS_1&DEV_0&FN_0.cfg", PLAIN);
    let gpu = g3_card("nvml:GPU-1").reading();
    let v = overview(&places(&dir), std::slice::from_ref(&gpu), Duration::ZERO);
    let profiles = v["cards"][0]["profiles"].as_array().unwrap();
    assert_eq!(profiles.len(), 1, "the empty start-up set and slot aren't offered: {v:#}");
    let p = &profiles[0];
    assert_eq!(
        (p["set"].as_str(), p["label"].as_str(), p["fit"].as_str()),
        (Some("Profile1"), Some("Slot 1"), Some("place"))
    );
    assert_eq!(p["importable"], true);
    let values = &p["translation"]["values"];
    assert_eq!(values["core_offset_mhz"], -100.0);
    assert_eq!(values["core_clock_max_mhz"], Value::Null, "explicitly no limit");
    assert!(values.as_object().unwrap().contains_key("core_clock_max_mhz"));
    assert_eq!(values["mem_offset_mhz"], 1000.0);
    assert_eq!(values["power_limit_w"], 518.0);
    assert_eq!(values["temp_target_c"], 75.0);
    assert!(
        p["translation"]["skipped"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["what"].as_str().unwrap().starts_with("fan settings"))
    );
    // The other card's file and the placeholder are listed as not matched;
    // the global settings and the marker files aren't profiles at all.
    let unmatched = v["unmatched"].as_array().unwrap();
    assert_eq!(unmatched.len(), 2, "{unmatched:#?}");
    assert!(unmatched.iter().any(|u| u["why"].as_str().unwrap().contains("placeholder")));
    assert!(v["reapply"].as_str().unwrap().contains("start"));
}

#[test]
fn a_card_that_moved_slots_gets_the_files_of_its_model() {
    let dir = Dir::new("moved");
    dir.file(&g3_name(3), PLAIN);
    // The card is at 0x0a: BUS_16 (decimal) isn't it either.
    dir.file(&g3_name(16), PLAIN);
    let gpu = g3_card("nvml:GPU-1").reading();
    let v = overview(&places(&dir), std::slice::from_ref(&gpu), Duration::ZERO);
    let card = &v["cards"][0];
    let profiles = card["profiles"].as_array().unwrap();
    assert_eq!(profiles.len(), 2);
    assert!(profiles.iter().all(|p| p["fit"] == "moved"));
    assert!(card["notes"][0].as_str().unwrap().contains("newest first"));
    // With a file at its own place, only that one.
    dir.file(&g3_name(10), PLAIN);
    let v = overview(&places(&dir), std::slice::from_ref(&gpu), Duration::ZERO);
    let profiles = v["cards"][0]["profiles"].as_array().unwrap();
    assert_eq!(profiles.len(), 1);
    assert_eq!(profiles[0]["fit"], "place");
}

/// A GPU Tweak III profile with an eight-point curve flattened at 2100 MHz
/// from 900 mV, its voltages and clocks exchanged as files made for GPU
/// Tweak III's import hold them (description 4.5, G14), three levels deep.
pub(crate) fn tweak_xml(model: &str) -> String {
    let volts = [800, 850, 875, 900, 925, 950, 975, 1000];
    let clocks = [1700, 1850, 1950, 2100, 2100, 2100, 2100, 2100];
    let mut points = String::new();
    for (n, (mv, mhz)) in volts.iter().zip(clocks).enumerate() {
        let (gv, gc) = if n < 3 { (mhz, *mv) } else { (2100, 900) };
        points.push_str(&format!(" VolOffset{n}=\"{mv}\" GPUVolOffset{n}=\"{gv}\" GPUClkOffset{n}=\"{gc}\""));
    }
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><Version><CardProfile><Screen /><Profiles><Profile Model_Name=\"{model}\" _3D_GPUClock=\"1800\" _3D_MemoryClock=\"9751\" PowerTarget=\"90\" GPUTempTarget=\"80\" _3D_GPUVoltage=\"50\" OC_OV_Offset_Mode=\"1\" OC_OV_OffsetNodeCounts=\"8\"{points} /></Profiles></CardProfile></Version>"
    )
}

#[test]
fn gpu_tweak_profiles_show_their_curve_and_why_it_cant_be_added_yet() {
    let dir = Dir::new("tweak");
    dir.file("10DE220438423987/User Mode.xml", &tweak_xml("ROG-STRIX-RTX3090-O24G"));
    dir.file("10DE220438423987/Oc Mode.xml", "<Root><CardProfile _3D_GPUClock=\"1830\" /></Root>");
    dir.file("10DE220438423987/Silent Mode.xml", "<Root><CardProfile Other=\"1\" /></Root>");
    let gpu = g3_card("nvml:GPU-1").reading();
    let v = overview(&places(&dir), std::slice::from_ref(&gpu), Duration::ZERO);
    let profiles = v["cards"][0]["profiles"].as_array().unwrap();
    assert_eq!(profiles.len(), 3, "{v:#}");
    for p in profiles {
        assert_eq!(p["program"], "gpu_tweak");
        assert_eq!(p["fit"], "folder");
        assert_eq!(p["exported"], false);
        assert_eq!(p["importable"], false, "{p:#}");
    }
    let user = profiles.iter().find(|p| p["label"] == "User Mode").unwrap();
    assert_eq!(user["set"], "0");
    assert_eq!(user["builtin_mode"], false);
    let read = &user["read"];
    assert_eq!((read["gpu_clock_mhz"].as_f64(), read["power_target_pct"].as_f64()), (Some(1800.0), Some(90.0)));
    assert_eq!(read["exchanged"], true);
    assert_eq!(read["curve"][3], json!([900.0, 2100.0]));
    assert_eq!(read["never"], json!(["voltage"]));
    // The slider values are never among the values; the curve needs the
    // card's stock curve, which Candela doesn't read yet.
    assert_eq!(user["translation"]["values"], json!({}));
    assert!(user["why_not"].as_str().unwrap().contains("stock V/F curve"), "{user:#}");
    assert!(user["translation"]["notes"].as_array().unwrap().iter().any(|n| n.as_str().unwrap().contains("exchanged")));
    assert!(user["translation"]["skipped"].as_array().unwrap().iter().any(|s| s["what"] == "voltage settings"));
    let oc = profiles.iter().find(|p| p["label"] == "Oc Mode").unwrap();
    assert_eq!(oc["builtin_mode"], true);
    assert!(oc["why_not"].as_str().unwrap().contains("has none"), "{oc:#}");
    let silent = profiles.iter().find(|p| p["label"] == "Silent Mode").unwrap();
    assert!(silent["problem"].as_str().unwrap().contains("no GPU Tweak III profile"), "{silent:#}");
}

/// An exported file names no card: every card is offered it, and its model
/// text says which one it was made for (5.2). A card folder that names no
/// card here, with two cards, is no card's.
#[test]
fn an_exported_gpu_tweak_file_is_offered_to_every_card() {
    let dir = Dir::new("tweak-export");
    dir.file("User Mode.xml", &tweak_xml("ROG-STRIX-RTX3090-O24G"));
    dir.file("ABCD/User Mode.xml", &tweak_xml("ROG-STRIX-RTX3090-O24G"));
    let a = g3_card("nvml:GPU-1").reading();
    let mut b = FakeGpu::nvidia("nvml:GPU-2", "NVIDIA GeForce RTX 4090").reading();
    b.pci = None;
    let gpus = [a, b];
    let v = overview(&places(&dir), &gpus, Duration::ZERO);
    for (n, says) in [(0, "names this card"), (1, "names another card here (NVIDIA GeForce RTX 3090)")] {
        let profiles = v["cards"][n]["profiles"].as_array().unwrap();
        assert_eq!(profiles.len(), 1, "{v:#}");
        let p = &profiles[0];
        assert_eq!((p["fit"].as_str(), p["exported"].as_bool()), (Some("chosen"), Some(true)));
        assert_eq!(p["model_match"], n == 0);
        let notes = p["notes"].to_string();
        assert!(notes.contains("doesn't say which card") && notes.contains(says), "{notes}");
    }
    assert_eq!(v["unmatched"].as_array().unwrap().len(), 1, "{v:#}");
    // The file named directly is an export too.
    let file = Places {
        picked: Some(dir.0.join("User Mode.xml")),
        ..Places::default()
    };
    let found = find(&file);
    assert!(found.len() == 1 && found[0].exported);
}

#[test]
fn files_are_read_whole_and_large_ones_refused() {
    let dir = Dir::new("read");
    let p = dir.file("x.cfg", "[Profile1]\nFormat=2\n");
    assert_eq!(read_shared(&p, Duration::ZERO).unwrap(), b"[Profile1]\nFormat=2\n");
    let big = dir.0.join("big.cfg");
    std::fs::write(&big, vec![b'a'; (candela_gpu::import::MAX_BYTES + 1) as usize]).unwrap();
    assert!(read_shared(&big, Duration::ZERO).unwrap_err().contains("1 MB"));
    assert!(read_shared(&dir.0.join("gone.cfg"), Duration::ZERO).is_err());
}

#[test]
fn nothing_is_searched_off_windows_without_a_folder() {
    let p = Places::here(None);
    if cfg!(windows) {
        assert!(!p.afterburner.is_empty());
    } else {
        assert!(p.searched().is_empty());
        assert_eq!(overview(&p, &[], Duration::ZERO)["available"], false);
    }
    assert_eq!(Places::here(Some("  ")).picked, None);
}
