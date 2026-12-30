//! Profiles' GPU presets on a fake card, one look at a time: no test here touches
//! a real card.

use super::*;
use crate::config::{Config, Overrides};
use crate::gpu::marker;
use crate::profile_settings::ProfileSettings;
use candela_gpu::fake::{FakeBackend, FakeGpu, WriteLog};
use candela_gpu::presets::GpuPreset;
use candela_gpu::{GpuBackend, Opened, Service, Setting};
use std::path::PathBuf;

const GPU: &str = "nvml:GPU-1";

/// The service with one fake RTX 5090 (core offset 0, memory offset 0), a preset
/// "OC" (+100 MHz core, +200 MHz memory) and a profile "Gaming" that applies it.
struct Rig {
    state: Arc<AppState>,
    dir: PathBuf,
    log: WriteLog,
    t0: Instant,
}

impl Rig {
    fn new(name: &str) -> Self {
        Self::with(name, false)
    }

    /// `admin`: the card's changes need administrator rights (tests have none).
    fn with(name: &str, admin: bool) -> Self {
        let dir =
            std::env::temp_dir().join(format!("candela-gpu-profile-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut cfg = Config::default();
        let oc = Values {
            core_offset_mhz: Some(100.0),
            mem_offset_mhz: Some(200.0),
            ..Default::default()
        };
        cfg.gpu.presets.insert(
            GPU.into(),
            vec![GpuPreset {
                id: "oc".into(),
                name: "OC".into(),
                values: oc,
                made: None,
                // (From before Candela noted it.)
                kept: None,
            }],
        );
        cfg.profile_settings.insert(
            "Gaming".into(),
            ProfileSettings {
                gpu: [(GPU.to_string(), "oc".to_string())].into(),
                ..Default::default()
            },
        );
        let overrides = Overrides {
            no_hid: true,
            ..Default::default()
        };
        let mut state = AppState::new(cfg, dir.join("config.json"), overrides);
        let mut gpu = FakeGpu::nvidia(GPU, "NVIDIA GeForce RTX 5090");
        gpu.writes_need_admin = admin;
        let backend = FakeBackend::new(vec![gpu]);
        let log = backend.log();
        let slot = Mutex::new(Some(backend));
        let opener: candela_gpu::Opener = Box::new(move |_demo| Opened {
            backends: slot
                .lock()
                .unwrap()
                .take()
                .map(|b| vec![Box::new(b) as Box<dyn GpuBackend>])
                .unwrap_or_default(),
            notes: Vec::new(),
        });
        Arc::get_mut(&mut state)
            .expect("nothing else holds the state yet")
            .gpu = Service::new(opener);
        lock(&state.profile).active = "Default".into();
        Self {
            state,
            dir,
            log,
            t0: Instant::now(),
        }
    }

    fn run(&self, profile: &str) {
        lock(&self.state.profile).active = profile.into();
    }

    /// One look, `s` seconds after the test began.
    fn step(&self, s: f64) {
        step(&self.state, self.t0 + Duration::from_secs_f64(s));
    }

    fn value(&self, setting: Setting) -> f64 {
        let ctx = context(&self.state);
        let listing = self.state.gpu.list(ctx);
        listing.gpus[0]
            .control(setting)
            .and_then(candela_gpu::Control::range)
            .unwrap()
            .current
    }

    fn offsets(&self) -> (f64, f64) {
        (
            self.value(Setting::CoreOffset),
            self.value(Setting::MemOffset),
        )
    }

    fn state_of(&self) -> Option<String> {
        status(&self.state)[GPU]["state"]
            .as_str()
            .map(str::to_string)
    }

    /// The crash marker notes tuned values on a card.
    fn marked(&self) -> bool {
        self.dir.join(marker::FILE).exists()
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn a_profiles_preset_goes_on_once_it_settles_and_comes_off_when_it_ends() {
    let rig = Rig::new("settle");
    rig.run("Gaming");
    rig.step(0.0);
    rig.step(1.5);
    assert!(rig.log.writes().is_empty(), "not before it settled");
    assert!(
        !rig.state.gpu.is_open(),
        "nor are the drivers opened before"
    );
    rig.step(2.0);
    assert_eq!(rig.offsets(), (100.0, 200.0));
    assert_eq!(rig.state_of().as_deref(), Some("applied"));
    assert_eq!(status(&rig.state)[GPU]["profile"], "Gaming");
    assert!(
        rig.marked(),
        "the crash marker notes the values on the card"
    );
    assert!(
        lock(&rig.state.config).gpu.saved.is_empty(),
        "a profile's values aren't saved for Apply at start"
    );
    // Staying writes nothing more.
    let writes = rig.log.writes().len();
    rig.step(3.0);
    rig.step(10.0);
    assert_eq!(rig.log.writes().len(), writes);
    // A profile that sets nothing on the card: the values from before come back.
    rig.run("Default");
    rig.step(11.0);
    assert_eq!(rig.offsets(), (100.0, 200.0), "not before it settled");
    rig.step(13.0);
    assert_eq!(rig.offsets(), (0.0, 0.0));
    assert_eq!(rig.state_of(), None);
    assert!(!rig.marked(), "nothing tuned is left on the card");
}

#[test]
fn switching_back_and_forth_quickly_writes_nothing() {
    let rig = Rig::new("flapping");
    for i in 0..20 {
        rig.run(if i % 2 == 0 { "Gaming" } else { "Default" });
        rig.step(f64::from(i) * 0.5);
    }
    assert!(rig.log.writes().is_empty(), "{:?}", rig.log.writes());
    // Then it stays: one change, of the two values.
    rig.run("Gaming");
    rig.step(10.0);
    rig.step(12.0);
    rig.step(13.0);
    assert_eq!(rig.log.writes().len(), 2, "{:?}", rig.log.writes());
    // Another profile with the same preset writes nothing either.
    {
        let mut cfg = lock(&rig.state.config);
        let gaming = cfg.profile_settings["Gaming"].clone();
        cfg.profile_settings.insert("Racing".into(), gaming);
    }
    rig.run("Racing");
    rig.step(14.0);
    rig.step(17.0);
    assert_eq!(rig.log.writes().len(), 2);
    assert_eq!(status(&rig.state)[GPU]["profile"], "Racing");
}

#[test]
fn the_users_own_change_stays_when_the_profile_ends() {
    let rig = Rig::new("manual");
    rig.run("Gaming");
    rig.step(0.0);
    rig.step(2.0);
    assert_eq!(rig.offsets(), (100.0, 200.0));
    // On the GPU page, meanwhile: the core offset to +50, kept.
    let changed = Values {
        core_offset_mhz: Some(50.0),
        ..Default::default()
    };
    let done = rig
        .state
        .gpu
        .change(GPU, &changed, context(&rig.state))
        .unwrap();
    crate::gpu::remember(&rig.state, GPU, &done);
    assert_eq!(rig.state_of().as_deref(), Some("changed"));
    // The profile stays: nothing is written over the user's value.
    rig.step(2.5);
    assert_eq!(rig.offsets(), (50.0, 200.0));
    rig.run("Default");
    rig.step(3.0);
    rig.step(5.0);
    assert_eq!(
        rig.offsets(),
        (50.0, 0.0),
        "only the profile's own value goes back"
    );
}

#[test]
fn after_a_crash_profiles_change_no_card_until_the_user_does() {
    let rig = Rig::new("crash");
    rig.state.gpu_tuning.profiles.crashed_at_start();
    rig.run("Gaming");
    rig.step(0.0);
    rig.step(2.0);
    rig.step(3.0);
    assert!(rig.log.writes().is_empty());
    assert_eq!(rig.state_of().as_deref(), Some("skipped"));
    assert!(
        status(&rig.state)[GPU]["error"]
            .as_str()
            .unwrap()
            .contains("didn't shut down cleanly")
    );
    // The user applies values on the GPU page.
    manual_change(&rig.state, GPU, None);
    rig.step(4.0);
    assert_eq!(rig.offsets(), (100.0, 200.0));
}

#[test]
fn a_change_waiting_on_the_gpu_page_holds_the_profile_back() {
    let rig = Rig::new("trial");
    let tried = Values {
        mem_offset_mhz: Some(-100.0),
        ..Default::default()
    };
    let done = rig
        .state
        .gpu
        .change(GPU, &tried, context(&rig.state))
        .unwrap();
    assert!(crate::gpu::try_out(&rig.state, GPU, done, 60, false).is_some());
    rig.run("Gaming");
    rig.step(0.0);
    rig.step(2.0);
    assert_eq!(rig.state_of().as_deref(), Some("waiting"));
    assert_eq!(rig.offsets(), (0.0, -100.0));
    // Kept: the profile's preset goes on.
    lock(&rig.state.gpu_tuning.trials).remove(GPU);
    rig.step(3.0);
    assert_eq!(rig.offsets(), (100.0, 200.0));
    assert_eq!(rig.state_of().as_deref(), Some("applied"));
}

#[test]
fn a_card_that_refuses_is_tried_once_per_switch() {
    let rig = Rig::with("refused", true);
    rig.run("Gaming");
    rig.step(0.0);
    rig.step(2.0);
    assert_eq!(rig.state_of().as_deref(), Some("failed"));
    assert!(
        status(&rig.state)[GPU]["error"]
            .as_str()
            .unwrap()
            .contains(candela_gpu::tuning::needs_admin_text())
    );
    let reads = rig.log.reads();
    rig.step(3.0);
    rig.step(30.0);
    assert_eq!(rig.log.reads(), reads, "not tried again every second");
    assert!(rig.log.writes().is_empty());
    assert!(!rig.marked());
}

#[test]
fn candela_stopping_puts_the_values_from_before_back() {
    let rig = Rig::new("end");
    rig.run("Gaming");
    rig.step(0.0);
    rig.step(2.0);
    assert_eq!(rig.offsets(), (100.0, 200.0));
    end(&rig.state);
    assert_eq!(rig.offsets(), (0.0, 0.0));
    assert!(!rig.state.gpu_tuning.profiles.on_cards());
}

#[test]
fn a_preset_changed_while_on_the_card_is_applied_again() {
    let rig = Rig::new("edited");
    rig.run("Gaming");
    rig.step(0.0);
    rig.step(2.0);
    lock(&rig.state.config).gpu.presets.get_mut(GPU).unwrap()[0]
        .values
        .core_offset_mhz = Some(150.0);
    rig.step(3.0);
    rig.step(5.0);
    assert_eq!(rig.offsets(), (150.0, 200.0));
    // Its values from before are still the ones from before the first preset.
    rig.run("Default");
    rig.step(6.0);
    rig.step(8.0);
    assert_eq!(rig.offsets(), (0.0, 0.0));
}

/// D: what the card had before a profile's preset is on disk while the preset
/// is on it, also after the preset changed; a start in the same boot (after a
/// kill) writes it back, and the journal is gone once the values are back.
#[test]
fn the_values_from_before_a_preset_are_on_disk_while_it_runs() {
    let rig = Rig::new("journal");
    let on_disk = || -> Option<Values> {
        let bytes = std::fs::read(rig.dir.join(journal::FILE)).ok()?;
        let j: journal::Journal = serde_json::from_slice(&bytes).unwrap();
        j.profiles.get(GPU).cloned()
    };
    let before = Values {
        core_offset_mhz: Some(0.0),
        mem_offset_mhz: Some(0.0),
        ..Default::default()
    };
    rig.run("Gaming");
    rig.step(0.0);
    rig.step(2.0);
    assert_eq!(rig.offsets(), (100.0, 200.0));
    assert_eq!(on_disk(), Some(before.clone()));
    lock(&rig.state.config).gpu.presets.get_mut(GPU).unwrap()[0]
        .values
        .core_offset_mhz = Some(150.0);
    rig.step(3.0);
    rig.step(5.0);
    assert_eq!(rig.offsets(), (150.0, 200.0));
    assert_eq!(on_disk(), Some(before), "still the values from before the first");
    // Candela killed: a start in this boot finds the journal and writes back.
    *lock(&rig.state.gpu_tuning.journal) = journal::Journal::default();
    let said = journal::recover(&rig.state).expect("the user is told");
    assert_eq!(rig.offsets(), (0.0, 0.0), "{said}");
    assert_eq!(on_disk(), None);
}

/// A preset made with another driver isn't applied by a profile: the card's
/// note asks, nothing is written; once the user accepts the driver it goes
/// on. A preset from before Candela noted drivers takes the card's as its own.
#[test]
fn a_preset_made_with_another_driver_waits_for_an_answer() {
    let rig = Rig::new("driver");
    rig.run("Gaming");
    rig.step(0.0);
    rig.step(2.0);
    assert_eq!(rig.offsets(), (100.0, 200.0));
    let made = lock(&rig.state.config).gpu.presets[GPU][0].made.clone().expect("stamped when first applied");
    assert_eq!(made.driver.as_deref(), Some("fake 1.0"));
    // Back to Default, then a new driver.
    rig.run("Default");
    rig.step(3.0);
    rig.step(6.0);
    assert_eq!(rig.offsets(), (0.0, 0.0));
    rig.log.set_driver(GPU, "fake 2.0");
    std::thread::sleep(candela_gpu::CACHE_FOR + Duration::from_millis(50));
    let writes = rig.log.writes().len();
    rig.run("Gaming");
    rig.step(7.0);
    rig.step(10.0);
    assert_eq!(rig.log.writes().len(), writes, "nothing written");
    assert_eq!(rig.state_of().as_deref(), Some("skipped"));
    assert!(status(&rig.state)[GPU]["error"].as_str().unwrap().contains("another driver"));
    let notes = lock(&rig.state.gpu_tuning.stock_back.notes).clone();
    let note = &notes[GPU];
    assert_eq!(note.cause, crate::gpu::stock_back::DRIVER_CAUSE);
    assert!(note.heading.contains("Preset OC was made with another driver or card (driver fake 1.0 → fake 2.0)"), "{}", note.heading);
    assert_eq!(note.preset.as_deref(), Some("OC"));
    // Accepted (what `POST /api/gpu/{id}/accept-driver` does): applied.
    crate::gpu::presets::restamp(&rig.state, GPU);
    crate::gpu::stock_back::clear(&rig.state, GPU);
    rig.step(11.0);
    rig.step(14.0);
    assert_eq!(rig.offsets(), (100.0, 200.0));
    assert_eq!(rig.state_of().as_deref(), Some("applied"));
}

/// Nobody is there to undo what a profile applies: values never kept on the card (saved
/// from the sliders, imported, changed since) don't go on it that way.
#[test]
fn a_preset_that_was_never_kept_waits_until_it_was() {
    let rig = Rig::new("kept");
    let mark = |kept: bool| lock(&rig.state.config).gpu.presets.get_mut(GPU).unwrap()[0].kept = Some(kept);
    mark(false);
    rig.run("Gaming");
    rig.step(0.0);
    rig.step(2.0);
    assert!(rig.log.writes().is_empty());
    assert_eq!(rig.state_of().as_deref(), Some("skipped"));
    assert!(status(&rig.state)[GPU]["error"].as_str().unwrap().contains("applied and kept"));
    // Kept on the page: the profile applies it, without being started again.
    mark(true);
    rig.step(3.0);
    rig.step(6.0);
    assert_eq!(rig.offsets(), (100.0, 200.0));
    // Changed while it is on the card: the new values wait, and the ones from before the
    // profile still come back.
    {
        let mut cfg = lock(&rig.state.config);
        let p = &mut cfg.gpu.presets.get_mut(GPU).unwrap()[0];
        (p.values.core_offset_mhz, p.kept) = (Some(900.0), Some(false));
    }
    rig.step(7.0);
    rig.step(10.0);
    assert_eq!((rig.offsets(), rig.state_of().as_deref()), ((100.0, 200.0), Some("skipped")));
    rig.run("Default");
    rig.step(11.0);
    rig.step(14.0);
    assert_eq!(rig.offsets(), (0.0, 0.0));
}

/// A preset is one unit: when the driver refuses one of its values, none of
/// them stays on the card, and the preset's state is "failed".
#[test]
fn a_preset_the_driver_takes_in_part_is_put_back_whole() {
    let rig = Rig::new("unit");
    // The memory offset (written second) is refused: the core offset goes back.
    rig.log.refuse_value(Some((Setting::MemOffset, 200.0)));
    rig.run("Gaming");
    rig.step(0.0);
    rig.step(2.0);
    assert_eq!(rig.offsets(), (0.0, 0.0));
    assert_eq!(rig.state_of().as_deref(), Some("failed"));
    let error = status(&rig.state)[GPU]["error"].as_str().unwrap().to_string();
    assert!(error.contains("memory clock offset") && error.contains("the card keeps the values it had"), "{error}");
    assert_eq!(
        rig.log.writes(),
        [(GPU.to_string(), Setting::CoreOffset, 100.0), (GPU.to_string(), Setting::CoreOffset, 0.0)]
    );
    assert!(!rig.marked(), "no tuned values are on the card");
    assert!(tuned_cards(&rig.state).is_empty());
    assert!(!rig.state.gpu_tuning.profiles.on_cards());
    // Not tried again every second.
    rig.step(3.0);
    assert_eq!(rig.log.writes().len(), 2);

    // A preset with a clock limit and a raised offset whose limit the driver
    // refuses: the offset is never written.
    let rig = Rig::new("unit-limit");
    lock(&rig.state.config).gpu.presets.get_mut(GPU).unwrap()[0].values = Values {
        core_clock_max_mhz: Some(2400.0),
        core_offset_mhz: Some(100.0),
        ..Default::default()
    };
    rig.log.refuse_value(Some((Setting::CoreClockMax, 2400.0)));
    rig.run("Gaming");
    rig.step(0.0);
    rig.step(2.0);
    assert!(rig.log.writes().is_empty(), "{:?}", rig.log.writes());
    assert_eq!(rig.value(Setting::CoreOffset), 0.0);
    assert_eq!(rig.state_of().as_deref(), Some("failed"));
}
