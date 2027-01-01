//! The import as a whole: files found where the programs keep them, read
//! without changing them, items per device with their suggestions, headset
//! settings shown against a headset's options, and corrupt files that never
//! panic.

use super::*;
use crate::lighting_import::tests::Dir;
use model::Quality;

/// A GUID made up for the tests (golden G3's).
pub(crate) const GUID: &str = "{3f0b8a1e-0c4d-4b8e-9d21-6a1f2c3d4e5f}";

/// Golden G3's `config.txt`, with Peace's line at the end.
pub(crate) fn g3() -> String {
    [
        "Preamp: -3 dB".to_string(),
        "Device: Speakers Realtek".into(),
        "Include: speakers.txt".into(),
        format!("Device: {GUID}"),
        "Channel: L".into(),
        "Filter: ON PK Fc 200 Hz Gain -2 dB Q 1".into(),
        "Channel: R".into(),
        "Filter: ON PK Fc 200 Hz Gain -2 dB Q 1".into(),
        "Device: all".into(),
        "Channel: L".into(),
        "Filter: ON PK Fc 60 Hz Gain 4 dB Q 1".into(),
    ]
    .join("\r\n")
}

/// Two outputs and a microphone, the second output with G3's GUID.
fn sounds() -> Here {
    let s = |id: &str, name: &str| Sound { id: id.into(), name: name.into(), eapo: None };
    Here {
        outputs: vec![s("{0.0.0.00000000}.{00000000-0000-0000-0000-000000000001}", "Speakers (Realtek(R) Audio)"), s(&format!("{{0.0.0.00000000}}.{GUID}"), "Headphones (USB Audio)")],
        inputs: vec![s("{0.0.1.00000000}.{00000000-0000-0000-0000-000000000002}", "Microphone (USB Audio)")],
        headsets: Vec::new(),
    }
}

fn eapo_dir() -> (Dir, Places) {
    let dir = Dir::new("audio-eapo");
    dir.file("EqualizerAPO/config/config.txt", g3().as_bytes());
    dir.file("EqualizerAPO/config/speakers.txt", b"Filter: ON PK Fc 3000 Hz Gain 2 dB Q 2\n");
    dir.file("EqualizerAPO/config/Bass.peace", peace_g4().as_bytes());
    dir.file("EqualizerAPO/config/peace.ini", b"[General]\nQuality Default Value=1.41\n");
    let places = Places { eapo: vec![dir.0.join("EqualizerAPO").join("config")], ..Places::default() };
    (dir, places)
}

fn peace_g4() -> String {
    "[Speakers]\nSpeakerId0=0\nSpeakerTargets0=all\nSpeakerName0=All\n[General]\nPreAmp=-4\n[Frequencies]\nFrequency1=60\nFrequency2=1000\nFrequency3=8000\nFrequency4=120\n[Gains]\nGain1=4\nGain2=-2\nGain3=3\n[Qualities]\nQuality1=0.7\nQuality2=1.41\nQuality3=12\n[Filters]\nFilter1=16\nFilter3=9\nFilter4=2\n[Disabled]\nDisabled2=1\n".into()
}

/// Every file of `dir` with its bytes and time.
fn snapshot(dir: &Path) -> Vec<(PathBuf, Vec<u8>, std::time::SystemTime)> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for p in entries(&d) {
            if p.is_dir() {
                stack.push(p);
            } else {
                out.push((p.clone(), std::fs::read(&p).unwrap(), std::fs::metadata(&p).unwrap().modified().unwrap()));
            }
        }
    }
    out.sort();
    out
}

#[test]
fn equalizer_apo_items_per_device_with_their_suggestions() {
    let (dir, places) = eapo_dir();
    let before = snapshot(&dir.0);
    let here = sounds();
    let files = find(&places);
    assert_eq!(files.iter().map(|f| (f.program, f.kind)).collect::<Vec<_>>(), [(Program::EqualizerApo, Kind::EapoConfig), (Program::Peace, Kind::Peace)]);
    let r = read(&files[0], &here, Duration::ZERO).unwrap();
    let names: Vec<&str> = r.items.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(names, ["For any output", "For Speakers (Realtek(R) Audio)", "For Headphones (USB Audio)"], "no microphone item: the file names no capture stage");
    let any = &r.items[0];
    assert_eq!(any.chain.as_ref().unwrap().patch()["pre_gain"]["db"], -3.0);
    assert!(any.suggest.as_ref().unwrap().device.is_none(), "the user picks");
    let speakers = r.items[1].suggest.as_ref().unwrap();
    assert_eq!((speakers.device.as_deref(), speakers.sure), (Some(here.outputs[0].id.as_str()), false), "by name: Check");
    let phones = r.items[2].suggest.as_ref().unwrap();
    assert_eq!((phones.device.as_deref(), phones.sure), (Some(here.outputs[1].id.as_str()), true), "by GUID: sure");
    let phones_eq = r.items[2].chain.as_ref().unwrap();
    assert_eq!(phones_eq.bands.iter().map(|b| b.hz).collect::<Vec<_>>(), [200.0]);
    // The Peace file, with peace.ini beside it.
    let p = read(&files[1], &here, Duration::ZERO).unwrap();
    assert_eq!(p.items[0].name, "Bass");
    assert_eq!(p.items[0].chain.as_ref().unwrap().bands.len(), 4);
    assert_eq!(snapshot(&dir.0), before, "nothing written, renamed or added");
}

#[test]
fn sonar_presets_from_the_database_and_a_broken_row() {
    let dir = Dir::new("audio-sonar");
    dir.file("GG/apps/sonar/db/database.db", include_bytes!("testdata/sonar-database.db"));
    let places = Places { sonar: vec![dir.0.join("GG").join("apps").join("sonar").join("db")], ..Places::default() };
    let before = snapshot(&dir.0);
    let files = find(&places);
    assert_eq!(files.len(), 1);
    let r = read(&files[0], &Here::default(), Duration::ZERO).unwrap();
    let by = |n: &str| r.items.iter().find(|i| i.name == n).unwrap_or_else(|| panic!("{n} in {:?}", r.items.iter().map(|i| &i.name).collect::<Vec<_>>()));
    let game = by("Game · My preset");
    assert_eq!(game.labels, ["In use"]);
    assert_eq!(game.chain.as_ref().unwrap().bands.len(), 4);
    let mic = by("Microphone · Clear voice");
    assert_eq!(mic.target, Target::Microphone);
    assert_eq!(mic.chain.as_ref().unwrap().patch()["gate"]["threshold_db"], -50.0);
    // G9: the row whose data isn't JSON is refused, the others kept.
    let broken = by("Media · Broken");
    assert!(broken.problem.as_deref().unwrap().starts_with("its settings aren’t JSON"));
    assert!(!broken.importable());
    assert_eq!(by("Game · Flat").labels, ["Built in"]);
    assert_eq!(r.items.last().unwrap().name, "Game · Flat", "built-in presets last");
    assert_eq!(snapshot(&dir.0), before, "no copy left behind, nothing written");
    // A database cut short is refused with what to do.
    let cut = &include_bytes!("testdata/sonar-database.db")[..5000];
    dir.file("cut/database.db", cut);
    let f = found(Program::Sonar, Kind::SonarDb, dir.0.join("cut").join("database.db"));
    let why = read(&f, &Here::default(), Duration::ZERO).err().unwrap();
    assert!(why.ends_with("Sonar may be writing: try again, or quit Sonar first"), "{why}");
}

/// A PRO X 2 family headset with the driver's options.
fn pro_x_2(serial: &str) -> Headset {
    let presets = ["Flat", "Bass Boost", "Team Chat", "Shooter", "MOBA", "Custom"];
    let mut options = vec![
        DeviceOption::choice("equaliser", "Equaliser preset", "", &presets, "Flat", "Flat"),
        DeviceOption::number("sidetone", "Sidetone", "", (0.0, 100.0, 1.0), "%", 0.0, 0.0).on_device(None),
        DeviceOption::choice("auto_sleep", "Auto sleep", "", &["Never", "1 minute", "5 minutes", "10 minutes", "30 minutes"], "Never", "Never").on_device(None),
    ];
    for hz in [80, 240, 750, 2200, 6600] {
        options.push(DeviceOption::number(format!("equaliser_{hz}hz"), format!("{hz} Hz"), "", (-12.0, 12.0, 1.0), "dB", 0.0, 0.0));
    }
    Headset { id: "logitech_centurion:046d:0af7:x".into(), name: "PRO X 2 LIGHTSPEED".into(), driver: ghub::CENTURION.into(), serial: Some(serial.into()), options }
}

#[test]
fn headset_settings_are_shown_against_the_headsets_options_and_never_imported() {
    let dir = Dir::new("audio-ghub");
    let doc = json!({
        "profiles": {"profiles": []},
        "cards": {"cards": [{"id": "c", "attribute": "CENTURION_EQUALIZER", "readOnly": true, "name": "EQUALIZER_FPS", "centurionEqualizer": {"deviceType": "HEADSET", "type": "CENTURION", "gains": [2, 2, 0, 4, 1], "name": "EQUALIZER_FPS"}}]},
    });
    let path = dir.file("LGHUB/settings.json", doc.to_string().as_bytes());
    let mut here = Here::default();
    let f = found(Program::GHub, Kind::GHubJson, path);
    let view = |here: &Here| file_view(&f, here, Duration::ZERO)["items"][0].clone();
    let alone = view(&here);
    assert_eq!(alone["target"], "headset");
    assert_eq!(alone["importable"], false);
    assert_eq!(alone["match"]["device"], Value::Null);
    assert!(alone["pointer"].as_str().unwrap().contains("never writes to a headset"));
    here.headsets.push(pro_x_2("ABC"));
    let v = view(&here);
    assert_eq!(v["match"]["device"], "logitech_centurion:046d:0af7:x");
    assert_eq!(v["match"]["sure"], false, "the card names no headset: Check");
    let set: Vec<&str> = v["lines"].as_array().unwrap().iter().filter_map(|l| l["candela"].as_str()).collect();
    assert_eq!(set, ["Equaliser preset = Custom", "80 Hz = 2 dB", "240 Hz = 2 dB", "750 Hz = 0 dB", "2200 Hz = 4 dB", "6600 Hz = 1 dB"]);
    // Importing it is refused: nothing goes to a headset.
    let files = vec![f.clone()];
    let item = AddItem { path: f.path.display().to_string(), item: "ghub:c".into(), name: None, device: None };
    assert!(build(&item, &files, &here, Duration::ZERO).unwrap_err().contains("headset’s page"));

    // Solaar (G8 for the PRO X 2's own keys): by its serial, sure; minutes to the nearest choice.
    let path = dir.file("solaar/config.yaml", b"- 1.1.14\n- _NAME: PRO X 2 LIGHTSPEED\n  _unitId: ABC\n  headset-sidetone: 40\n  headset-auto-sleep: 12\n");
    let f = found(Program::Solaar, Kind::Solaar, path);
    let v = file_view(&f, &here, Duration::ZERO)["items"][0].clone();
    assert_eq!(v["match"]["sure"], true);
    let lines = v["lines"].as_array().unwrap();
    assert_eq!(lines[0]["candela"], "Sidetone = 40 %");
    assert_eq!((lines[1]["candela"].as_str(), lines[1]["quality"].as_str()), (Some("Auto sleep = 10 minutes"), Some("approximate")));
    assert!(v["pointer"].as_str().unwrap().contains("keeps some of them itself"));
}

#[test]
fn a_hidpp_headsets_sidetone_from_solaar() {
    let opts = vec![DeviceOption::number("sidetone", "Sidetone", "", (0.0, 100.0, 1.0), "%", 0.0, 0.0)];
    let here = Here { headsets: vec![Headset { id: "logitech_hidpp:x".into(), name: "PRO X Wireless Gaming Headset".into(), driver: solaar::HIDPP.into(), serial: None, options: opts }], ..Here::default() };
    let (_, items, _) = solaar::read(b"- 1.1.14\n- _NAME: PRO X Wireless Gaming Headset\n  _serial: 5E2A01F7\n  sidetone: 60\n").unwrap();
    let v = item_view(&items[0], &here);
    assert_eq!((v["match"]["device"].as_str(), v["match"]["sure"].as_bool()), (Some("logitech_hidpp:x"), Some(false)), "by name: Check");
    assert_eq!((v["lines"][0]["candela"].as_str(), v["lines"][0]["quality"].as_str()), (Some("Sidetone = 60 %"), Some("exact")));
}

#[test]
fn a_picked_folder_finds_autoeq_files_and_presets() {
    let dir = Dir::new("audio-picked");
    dir.file("x/HD 650 ParametricEQ.txt", b"Preamp: -6.2 dB\nFilter 1: ON LSC Fc 105 Hz Gain 6.0 dB Q 0.70\n");
    dir.file("x/notes.txt", b"just words\n");
    dir.file("x/output/Loud.json", br#"{"output": {"equalizer": {"left": {"band0": {"type": "Bell", "frequency": 100.0, "gain": 3.0, "q": 1.0, "mode": "APO (DR)"}}}}}"#);
    let places = Places { picked: Some(dir.0.join("x")), ..Places::default() };
    let files = find(&places);
    assert_eq!(files.iter().map(|f| file_name(&f.path)).collect::<Vec<_>>(), ["Loud.json", "HD 650 ParametricEQ.txt"]);
    let r = read(&files[1], &sounds(), Duration::ZERO).unwrap();
    assert_eq!(r.items.len(), 1);
    assert_eq!(r.items[0].name, "For any output");
    assert!(r.items[0].chain.as_ref().unwrap().lines.iter().all(|l| l.quality == Quality::Exact));
}

/// A small, fixed sequence of numbers for the mutations.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

/// `sample` cut short at every length step and with bytes changed, flipped,
/// doubled and dropped: each version handed to `parse`, which must return.
fn mutate(sample: &[u8], rounds: usize, parse: &dyn Fn(&[u8])) {
    let mut rng = Rng(0x2545_F491_4F6C_DD1D ^ sample.len() as u64);
    let step = (sample.len() / 64).max(1);
    for n in (0..sample.len()).step_by(step) {
        parse(&sample[..n]);
    }
    let marks = b"[]{}:-#=,;\"' \n\t\x00\xff`!&*|>";
    for _ in 0..rounds {
        let mut b = sample.to_vec();
        for _ in 0..1 + rng.below(8) {
            if b.is_empty() {
                break;
            }
            let at = rng.below(b.len());
            match rng.below(4) {
                0 => b[at] = marks[rng.below(marks.len())],
                1 => b[at] ^= 1 << rng.below(8),
                2 => {
                    let end = (at + 1 + rng.below(64)).min(b.len());
                    let piece = b[at..end].to_vec();
                    b.splice(at..at, piece);
                }
                _ => {
                    let end = (at + 1 + rng.below(16)).min(b.len());
                    b.drain(at..end);
                }
            }
        }
        parse(&b);
    }
}

#[test]
fn corrupt_files_never_panic_or_overflow() {
    let here = sounds();
    // Equalizer APO: the whole G3 file and its include, mutated.
    let config = g3();
    mutate(config.as_bytes(), 600, &|b| {
        let include = b"Filter: ON HS 12dB Fc 500 Hz Gain 5.0 dB\nInclude: speakers.txt\n".to_vec();
        let main = b.to_vec();
        let reader = move |p: &Path| if file_name(p) == "config.txt" { Ok(main.clone()) } else { Ok(include.clone()) };
        if let Ok(s) = eapo::load(Path::new("/x/config.txt"), &reader) {
            for d in here.outputs.iter().chain(&here.inputs) {
                let _ = eapo::run(&s, &eapo::Endpoint { name: &d.name, guid: eapo::guid_of(&d.id), output: true }, RATE);
            }
        }
    });
    // Peace.
    mutate(peace_g4().as_bytes(), 600, &|b| {
        if let Ok(ini) = peace::ini(b) {
            let _ = peace::chain(&ini, peace::defaults(Some(&ini)));
        }
    });
    // Solaar.
    let solaar_text = b"- 1.1.14\n- _NAME: PRO X 2\n  _unitId: ABC\n  headset-sidetone: 40\n  equalizer: {0: 1, 1: [2, {a: 'b'}]}\n  _absent: [x, \"y\"]\n  dpi_extended: {LOD: LOW, X: 800}\n";
    mutate(solaar_text, 1000, &|b| {
        if let Ok((_, items, _)) = solaar::read(b) {
            for i in &items {
                let _ = item_view(i, &Here::default());
            }
        }
    });
    // Sonar's database, and a preset's JSON.
    let db = include_bytes!("testdata/sonar-database.db");
    mutate(db, 400, &|b| {
        let _ = sonar::presets(b, b"");
    });
    let game = br#"{"globalEnableState": true, "generalGain": -2, "parametricEQ": {"enabled": true, "filter1": {"enabled": true, "type": "lowShelving", "frequency": 40, "gain": 3.5, "qFactor": 0.7}}}"#;
    mutate(game, 400, &|b| {
        if let Ok(v) = serde_json::from_slice::<Value>(b) {
            let _ = sonar::chain(&v, true);
            let _ = sonar::chain(&v, false);
        }
    });
    // G HUB cards and an EasyEffects preset.
    let cards = br#"{"profiles": {"profiles": [{"assignments": [{"slotId": "g502x_mouse_settings", "cardId": "m"}]}]}, "cards": {"cards": [{"id": "c", "attribute": "CENTURION_EQUALIZER", "centurionEqualizer": {"gains": [2, 2, 0, 4, 1]}}, {"id": "e", "attribute": "EQUALIZER", "equalizer": {"type": "ADVANCED", "advanced": [1, 2, 3]}}, {"id": "m", "attribute": "MOUSE_SETTINGS", "mouseSettings": {"dpiTable": {"levels": [800]}}}]}}"#;
    mutate(cards, 400, &|b| {
        if let Ok(doc) = crate::lighting_import::ghub_document(b, b"") {
            let _ = ghub::items(&doc);
        }
    });
    let ee = br#"{"output": {"equalizer": {"input-gain": -1, "num-bands": 2, "left": {"band0": {"type": "Bell", "frequency": 100, "gain": 3, "q": 1, "mode": "APO (DR)"}, "band1": {"type": "Hi-pass", "frequency": 30, "q": 0.7}}}}}"#;
    mutate(ee, 400, &|b| {
        if let Ok(v) = serde_json::from_slice::<Value>(b) {
            let _ = easyeffects::read(&v, "x");
        }
    });
    // Deep nesting in each format.
    let deep_yaml = format!("- {}{}", "[".repeat(50_000), "]".repeat(50_000));
    assert!(solaar::read(deep_yaml.as_bytes()).is_err());
    let deep_ini = "[General]\n".repeat(10_000);
    assert!(peace::ini(deep_ini.as_bytes()).is_ok());
}

#[test]
fn includes_stop_at_their_limits() {
    // A chain of includes deeper than the limit, each file including the next.
    let reader = |p: &Path| {
        let n: usize = file_name(p).trim_end_matches(".txt").trim_start_matches('f').parse().unwrap_or(0);
        Ok(format!("Preamp: -1 dB\nInclude: f{}.txt\n", n + 1).into_bytes())
    };
    let s = eapo::load(Path::new("/x/f0.txt"), &reader).unwrap();
    assert_eq!(s.files, eapo::MAX_DEPTH);
    let r = eapo::run(&s, &eapo::Endpoint { name: "", guid: None, output: true }, RATE);
    assert_eq!(r.chain.gain_db, Some(-(eapo::MAX_DEPTH as f64)));
    assert!(r.chain.lines.iter().any(|l| l.why.as_deref().is_some_and(|w| w.contains("nest deeper"))));
    // Many includes side by side stop at the file limit.
    let wide = |p: &Path| if file_name(p) == "main.txt" { Ok((0..100).map(|i| format!("Include: w{i}.txt\n")).collect::<String>().into_bytes()) } else { Ok(b"Preamp: 0 dB\n".to_vec()) };
    let s = eapo::load(Path::new("/x/main.txt"), &wide).unwrap();
    assert_eq!(s.files, eapo::MAX_FILES);
}

#[test]
fn free_names_and_minutes() {
    assert_eq!(free_name("Bass", &["bass".into()]), "Bass (2)");
    assert_eq!(free_name("  ", &[]), "Imported");
    assert_eq!(minutes_of("Never"), Some(0.0));
    assert_eq!(minutes_of("30 minutes"), Some(30.0));
    assert_eq!(minutes_of("1 minute"), Some(1.0));
    assert_eq!(minutes_of("1 hour"), Some(60.0));
}
