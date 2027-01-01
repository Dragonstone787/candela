//! State shared by the render loop, the background threads and the web API.

use crate::config::{BoardShape, Config, Overrides, StillShows};
use crate::devices::{DeviceManager, DeviceSnapshot, ScanKind};
use crate::lcd::{LcdEnv, LcdManager, ScreensOff, linked_lcd, pairing};
use crate::profiles::ProfileState;
use candela_core::layout::{CANVAS_H, CANVAS_W, Part, default_placement_sized, keep_on_canvas, refit, zones_placement};
use candela_core::products::{HeaderItem, generic};
use candela_core::{
    DeviceKind, Engine, EngineDevice, Event, EventDesc, GameStatus, OwnEffect, Placement,
    SensorReading, SignalBus, SignalDesc, SourceDiagnostics,
};
use candela_games::AdapterInfo;
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;
use tokio::sync::broadcast;

/// Locks a mutex, recovering from poisoning (a panicked thread must not take the
/// whole service down with it).
pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// A message for live (WebSocket) clients.
#[derive(Clone)]
pub enum Live {
    /// Binary preview frame: `[1u8][layout generation: u32 LE][r, g, b per LED]`.
    Frame(Arc<Vec<u8>>),
    /// A JSON text message.
    Text(Arc<String>),
    /// One for the pages on this PC only (`here`), or for those elsewhere only.
    TextFor { here: bool, text: Arc<String> },
    /// Binary picture of the linked lighting over the canvas, only for clients
    /// that asked for it (see [`CanvasWatch`] and `render.rs`): `away`, drawn for
    /// other computers (the layers that copy the screen black), or for this PC.
    Canvas { away: bool, bytes: Arc<Vec<u8>> },
    /// A [`Live::Frame`] for the pages on this PC only (`here`), or for those
    /// elsewhere only, which get the LEDs a layer copying the screen lights black.
    FrameFor { here: bool, bytes: Arc<Vec<u8>> },
}

/// Who watches the picture of the linked lighting over the canvas (the effect
/// behind the Lighting page's preview), and which part of the canvas each one
/// shows (see `render/views.rs`).
#[derive(Default)]
pub struct CanvasWatch {
    /// Live clients that have it on.
    pub clients: AtomicUsize,
    /// Left, top, right, bottom of the part each shows, 0..=1 of the canvas, by
    /// connection.
    pub views: Mutex<BTreeMap<u64, [f32; 4]>>,
    /// The connections of other computers among them: their pictures are their
    /// own (see `render/views.rs`).
    pub away: Mutex<std::collections::BTreeSet<u64>>,
    /// Counts the requests to watch: each one gets a picture at once, even of a
    /// still effect that was sent before.
    pub asks: AtomicU64,
}

/// An event as recorded for the UI.
#[derive(Clone, Debug, Serialize)]
pub struct EventLogEntry {
    /// Seconds since the service started.
    pub at_s: f64,
    pub event: Event,
    /// How many reactions it started.
    pub reactions: usize,
    /// What each started reaction was ("flash #ffd700, 0.6 s on all devices").
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<String>,
}

/// A sensor with its session minimum and maximum.
#[derive(Clone, Debug, Serialize)]
pub struct SensorEntry {
    #[serde(flatten)]
    pub reading: SensorReading,
    pub min: f64,
    pub max: f64,
    /// Average of the readings since the sensor appeared (or the last reset).
    pub avg: f64,
    /// Readings in the average.
    #[serde(skip)]
    pub samples: u64,
}

impl SensorEntry {
    pub fn new(reading: SensorReading) -> Self {
        Self {
            min: reading.value,
            max: reading.value,
            avg: reading.value,
            samples: 1,
            reading,
        }
    }

    /// Takes a new reading into the minimum, maximum and average.
    pub fn update(&mut self, reading: SensorReading) {
        let v = reading.value;
        if v.is_finite() {
            self.min = self.min.min(v);
            self.max = self.max.max(v);
            self.samples += 1;
            self.avg += (v - self.avg) / self.samples as f64;
        }
        self.reading = reading;
    }

    /// Starts the minimum, maximum and average again from the current value.
    pub fn reset(&mut self) {
        *self = Self::new(self.reading.clone());
    }
}

/// Health of one sensor source.
#[derive(Clone, Debug, Serialize)]
pub struct SourceStatus {
    pub name: String,
    pub ok: bool,
    pub error: Option<String>,
    pub readings: usize,
}

/// Current sensor values. The `u32` counts polls since a reading was last seen,
/// so unplugged hardware disappears after a while.
#[derive(Default)]
pub struct SensorTable {
    pub entries: BTreeMap<String, (SensorEntry, u32)>,
    pub sources: Vec<SourceStatus>,
}

/// One running game integration as shown in the UI.
#[derive(Clone, Debug, Serialize)]
pub struct GameEntry {
    pub id: String,
    pub name: String,
    /// `builtin`, `http_poll`, `http_push`, `udp_json` or `script`.
    pub kind: String,
    pub status: GameStatus,
    pub signals: Vec<SignalDesc>,
    pub events: Vec<EventDesc>,
    pub values: BTreeMap<String, f32>,
    /// Refreshed after every poll.
    pub diagnostics: SourceDiagnostics,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct RenderStats {
    pub fps: f32,
    pub render_ms: f32,
    /// Nothing moves, so the render loop rests (frames go out about once a second
    /// and when something changes): `fps` is then about 1.
    pub idle: bool,
    /// The rate the loop draws at now, the rate set at most (see `render::frame_rate`);
    /// 0 before its first second.
    pub limit: f32,
}

pub struct AppState {
    pub config: Mutex<Config>,
    pub config_path: PathBuf,
    /// The one writer of the configuration file (see [`AppState::save_config`]).
    pub config_store: crate::config::ConfigStore,
    pub overrides: Overrides,
    pub engine: Mutex<Engine>,
    /// Wakes the render loop while it rests (the engine wakes it on every change).
    pub render_wake: Arc<crate::render::Wake>,
    /// For each engine device, its index in the device manager.
    pub engine_map: Mutex<Vec<usize>>,
    /// For each engine device, the key its frames are addressed by
    /// ([`DeviceManager::frame_keys`]): it stays with the device while a scan
    /// drops others from the list.
    pub engine_keys: Mutex<Vec<u64>>,
    /// What each engine device that only takes lighting that stands still shows, and the
    /// effects of its own it may play for that, by the same key. Changed with the
    /// engine's devices, so with its revision.
    pub still_shows: Mutex<HashMap<u64, (StillShows, Vec<OwnEffect>)>>,
    /// Held while the engine's device list is rebuilt: one rebuild at a time, so
    /// an older picture of the devices never lands over a newer one.
    rebuild_lock: Mutex<()>,
    pub devices: DeviceManager,
    /// The manufacturers' own packages (see makers.rs).
    pub makers: crate::makers::Makers,
    /// LCD screens (motherboard panel, AIO pump heads) and their workers.
    pub lcds: LcdManager,
    /// Shared with the LCD workers, which read values and publish readings.
    pub signals: Arc<Mutex<SignalBus>>,
    /// When a graphics card's fan reading was last read from `signals` (or a page's
    /// list of sensors): they are read from the card more often then (`monitor.rs`).
    pub gpu_fan_reads: candela_core::signals::ReadMark,
    pub pending_events: Mutex<Vec<Event>>,
    pub recent_events: Mutex<VecDeque<EventLogEntry>>,
    /// The game log file (`game-events.log`), once started by `main`.
    pub game_log: crate::gamelog::GameLog,
    pub sensors: Mutex<SensorTable>,
    /// Running game integrations, by id.
    pub games: Mutex<BTreeMap<String, GameEntry>>,
    /// Every built-in integration and adapter file from the last (re)load,
    /// including disabled and broken ones.
    pub adapters: Mutex<Vec<AdapterInfo>>,
    /// The game integration threads. Held while reloading, which serialises reloads.
    pub game_threads: Mutex<crate::games::Threads>,
    /// Which profile runs and why (see [`crate::profiles`]). Lock it before
    /// `config` or `engine` when you need it together with them.
    pub profile: Mutex<ProfileState>,
    pub live: broadcast::Sender<Live>,
    pub live_clients: AtomicUsize,
    /// Those of [`AppState::live_leds`] on other computers.
    pub live_leds_away: AtomicUsize,
    /// Counted up by "New code" (`[0]`: other computers' live connections end) and by
    /// a new local token (`[1]`: this PC's); each connection ends when its count moves.
    pub live_ends: [AtomicU64; 2],
    /// Live clients that take the LEDs' colours: all of them, but pages that show none
    /// (see `live_request` in `web.rs`). Nothing is made for nobody.
    pub live_leds: AtomicUsize,
    /// Live clients watching the effect over the canvas.
    pub canvas_watch: CanvasWatch,
    /// Bumped whenever LED positions change, so clients know to refetch the layout.
    pub layout_gen: AtomicU32,
    pub sensor_gen: AtomicU64,
    /// Generation of the auto-profile thread.
    pub auto_gen: AtomicU64,
    fps_bits: AtomicU32,
    pub stats: Mutex<RenderStats>,
    pub started: Instant,
    /// Set once the service stops; its threads wait for their next round on it.
    pub shutdown: crate::shutdown::Shutdown,
    /// Wakes long-lived connections (WebSockets) when shutting down.
    pub shutdown_notify: tokio::sync::Notify,
    /// Serialises rescans.
    pub rescan_lock: Mutex<()>,
    /// PawnIO's setup runs: Candela keeps off PawnIO (`profiles::hold_for_pawnio_setup`).
    pub pawnio_setup: AtomicBool,
    /// Hardware on this PC the modules support, as the last device search found it
    /// (nothing opened; empty while native drivers are off).
    pub found_hw: Mutex<Vec<crate::modules::FoundHw>>,
    /// Services shared by the game integrations (adapters folder, process list,
    /// push inboxes).
    pub game_ctx: candela_games::GameContext,
    /// The file Candela's Minecraft mod finds this service by (written while the
    /// `minecraft` push adapter is loaded).
    pub minecraft_file: crate::minecraft_file::MinecraftFile,
    /// Screen capture for screen-ambience layers; only captures while the active
    /// scene has an enabled layer that needs it.
    pub screen: Mutex<candela_screen::CaptureController>,
    /// Sound and the media session; only run while something uses them.
    pub audio: crate::audio::AudioService,
    /// The pretended audio plugin of demo mode, where the sound devices are made
    /// up (`micfx_host::demo`); `None` everywhere else.
    pub micfx_demo: Option<crate::micfx_host::demo::DemoHost>,
    /// The Audio effects' test recording (`micfx_test.rs`), at most one.
    pub micfx_test: crate::micfx_test::TestRecording,
    /// "Set up by measuring" on a microphone's page (`micfx_measure.rs`), at
    /// most one.
    pub micfx_measure: crate::micfx_measure::Measurement,
    /// Audio mixes' engine (`mixes.rs`): the demo's where the sound devices are
    /// made up, this system's otherwise; idle until a channel is set up.
    pub mixes: candela_audio::mixes::MixEngine,
    /// Programs' outputs, volumes, ChatMix and game profiles (`audio_apps.rs`):
    /// the demo's programs where the sound devices are made up.
    pub audio_apps: crate::audio_apps::AudioApps,
    /// What profiles set on the monitors (`displays.rs`): the demo's in demo mode.
    pub displays: crate::displays::DisplayProfiles,
    /// Their own brightness (`monitor_light.rs`), which profiles set through the same.
    pub monitor_light: Arc<crate::monitor_light::MonitorLight>,
    /// What the automatic rules wait for besides programs and times (`triggers.rs`).
    pub triggers: Mutex<crate::triggers::Triggers>,
    /// Elgato Wave Link's client (`wavelink.rs`): idle unless the Wave Link module
    /// is installed and Wave Link can run here (started at the service's start or
    /// when the module is installed, stopped when it is removed).
    pub wavelink: candela_audio::wavelink::WaveLink,
    /// Tests: where the Wave Link client looks and how fast (a port file in the
    /// test's folder), in place of this PC's, also where Wave Link can't run.
    #[cfg(test)]
    pub wavelink_place: Mutex<Option<(candela_audio::wavelink::Discovery, candela_audio::wavelink::Timing)>>,
    /// Fan control: the channels' controllers and their latest state.
    pub fans: crate::fans::FanManager,
    /// Calculated sensors' moving averages and latest results (`calculated.rs`).
    pub calculated: Mutex<crate::calculated::Engine>,
    /// Alert rules' state, their log and what shuts the PC down (`alerts.rs`).
    pub alerts: crate::alerts::AlertService,
    /// Checking for and installing new versions.
    pub updates: crate::update::Updater,
    /// The service on this PC's Tailscale address (`web/tailscale.rs`).
    pub tailscale: crate::web::tailscale::Tailscale,
    /// Asks the web server to stop (an update restarting the service).
    pub stop: tokio::sync::Notify,
    /// Set when the service should start a new version once it has shut down.
    pub restart: Mutex<Option<crate::update::Restart>>,
    /// Games and apps that light the devices through a maker's SDK.
    pub chroma: crate::chroma::ChromaService,
    /// Settings → This PC: install jobs and starting with Windows.
    pub system: crate::system::SystemService,
    /// The screen's and the session's state, as the session events report it.
    pub session: crate::session_events::Session,
    /// GPU tuning; opens the GPU drivers only while the GPU page asks.
    pub gpu: Arc<candela_gpu::Service>,
    /// GPU tuning's own state: changes waiting to be kept, and why "Apply at
    /// start" skipped the values.
    pub gpu_tuning: crate::gpu::Tuning,
    /// The on-screen display's window and frame-rate thread, while running.
    pub osd: crate::osd::OsdService,
    /// Whether the SMBus lighting holds still for a game now (`game_hold.rs`).
    pub game_hold: Mutex<crate::game_hold::HoldStatus>,
    /// A game runs now, as `game_hold.rs` last found (without its delays): the
    /// render loop hands it to screen ambience, which follows a black picture at
    /// once in a game.
    pub in_game: AtomicBool,
    /// The coding agents that run now (the Coding agents module, `agents.rs`).
    pub agents: crate::agents::Agents,
    /// Device capture (the Device capture module, `capture.rs`).
    pub capture: crate::capture::CaptureService,
    /// The GPU stability test (the GPU stability test module, `gpu_test.rs`).
    pub gpu_test: crate::gpu_test::GpuTestService,
    /// The benchmark of the same module (`gpu_bench.rs`).
    pub gpu_bench: crate::gpu_bench::GpuBenchService,
    /// The automatic tuning of the same module (`gpu_tune.rs`).
    pub gpu_tune: crate::gpu_tune::TuneService,
    /// Devices and screens handed back until the user takes them back
    /// (`handback.rs`); never saved.
    pub hand_back: crate::handback::HandBack,
    /// Devices handed to another lighting program while it runs (`handoff.rs`).
    pub handoff: crate::handoff::Handoff,
    /// The programs that start with a game, and what became of each (`companions.rs`).
    pub companions: crate::companions::Companions,
    /// Pictures for LCD dashboards, kept in `pictures/` beside the settings.
    pub pictures: Arc<crate::lcd::pictures::Pictures>,
    /// Flash slots of screens whose writing didn't end well, kept beside the settings.
    pub slots_written: Arc<crate::lcd::slots_written::SlotsWritten>,
    /// Sounds for alerts and the on-screen display's messages, the user's kept in
    /// `sounds/` beside the settings.
    pub sounds: Arc<crate::sounds::Sounds>,
    /// Global hotkeys: their thread while a key is set (Windows).
    pub hotkeys: crate::hotkeys::HotkeyService,
    /// The microphone as the hotkeys mute it and hold it open (`quick/microphone.rs`).
    pub microphone: crate::quick::MicrophoneService,
    /// The user's own keyboard layouts (the Keyboard layouts module, `keyboard.rs`).
    pub keyboard: crate::keyboard::KeyboardService,
    /// Home Assistant over MQTT: the link's thread while it is on.
    pub mqtt: crate::mqtt::MqttService,
    /// Sensor history: the files and what waits to be written, once `main` opens it.
    pub history: crate::history::HistoryService,
    /// A record of each game played, on the history's thread and in its folder.
    pub sessions: crate::sessions::SessionService,
    /// Colour themes: the built-in and bundled ones, and the user's in `themes/`
    /// beside the settings.
    pub themes: Arc<crate::themes::store::Store>,
    /// The local token programs on this PC sign in with (`local_token.rs`): open
    /// until `main` sets it (unless `--open-local-api`), so in-process tests are too.
    pub local_token: crate::local_token::LocalToken,
    /// USB power saving of the Corsair hubs that hang with it (`usb_power.rs`).
    pub usb_power: crate::usb_power::UsbPower,
    /// Resetting the USB connection of one that hung (`usb_reset.rs`).
    pub usb_reset: crate::usb_reset::UsbReset,
}

/// A search's note while a screen's firmware is written (it waits for that).
const WAITS_FOR_FIRMWARE: &str = "A screen's firmware is being written: devices are looked for when that's done";

/// How many events the UI's event log keeps.
pub const EVENT_LOG_LEN: usize = 200;
/// Most events waiting for the render thread, which takes them every frame; only
/// a flood (a script sending events in a loop) reaches it.
pub const MAX_PENDING_EVENTS: usize = 1024;

impl AppState {
    pub fn new(config: Config, config_path: PathBuf, overrides: Overrides) -> Arc<Self> {
        let fps = overrides.fps(&config);
        let (live, _) = broadcast::channel(64);
        // What the GPU backends keep for this boot of the PC (the AMD cards'
        // stock clocks), next to the configuration. Tests never reach a real card.
        #[cfg(not(test))]
        if let Some(dir) = config_path.parent() {
            candela_gpu::set_state_dir(dir);
            // The own lighting of devices Candela drives, until a stop put it back.
            candela_drivers::own_lighting::set_state_dir(dir, candela_games::files::write_private);
        }
        let adapters_dir = config_path
            .parent()
            .map(|d| d.join("adapters"))
            .unwrap_or_else(|| PathBuf::from("adapters"));
        let game_ctx = candela_games::GameContext {
            adapters_dir,
            processes: candela_games::ProcessWatcher::spawn(std::time::Duration::from_secs(2)),
            push: candela_games::PushRegistry::new(),
            steam_roots: crate::game_icons::steam_roots,
        };
        let profile = ProfileState::new(config.active_profile.clone());
        let screen = screen_controller(&config, &overrides);
        let audio = crate::audio::AudioService::new(&config.audio, overrides.demo(&config));
        let alerts = crate::alerts::AlertService::new(overrides.demo(&config));
        let chroma = crate::chroma::ChromaService::new(&config.games.game_lighting());
        let config_store = crate::config::ConfigStore::new(config_path.clone(), live.clone());
        // The journal of the Windows levels the mixes change lives next to the
        // settings (the uninstaller's `--restore-mixes` reads it there).
        let mixes = candela_audio::mixes::MixEngine::new(
            crate::mixes::backend(audio.demo_devices()),
            Some(config_path.with_file_name(candela_audio::mixes::journal::FILE_NAME)),
        );
        // ChatMix's journal of the levels it turned down, next to the settings.
        let audio_apps = crate::audio_apps::AudioApps::new(
            audio.demo_devices(),
            Some(config_path.with_file_name(crate::audio_apps::chatmix::JOURNAL_FILE)),
        );
        let displays = crate::displays::DisplayProfiles::new(
            overrides.demo(&config),
            Some(config_path.with_file_name(crate::displays::JOURNAL_FILE)),
        );
        // The journal of the microphones hold to talk mutes, next to the settings.
        let microphone = crate::quick::MicrophoneService::new(Some(
            config_path.with_file_name(crate::quick::MicrophoneService::JOURNAL_FILE),
        ));
        let render_wake = Arc::new(crate::render::Wake::default());
        let mut engine = Engine::new();
        let wake = Arc::clone(&render_wake);
        let themes = Arc::new(crate::themes::store::Store::new(crate::themes::store::Store::dir_for(&config_path)));
        let followed = Arc::clone(&themes);
        engine.on_change(move || {
            wake.wake();
            followed.accent.wake.wake();
        });
        // A device that takes frames again (reopened, restarted, resumed) gets one at once.
        let devices = DeviceManager::waking(Arc::clone(&render_wake))
            .noting(config_path.with_file_name(crate::devices::for_now::JOURNAL_FILE))
            .counting_still(config_path.with_file_name(crate::devices::still_record::STILL_FILE));
        // A headset's settings are left to its maker's program while it runs, and so
        // are the power supplies that two programs can't read at once.
        let processes = Arc::clone(&game_ctx.processes);
        devices.set_managed_by(Arc::new(move |vendor: &str| {
            crate::vendors::managed_by(&processes.running(), vendor)
        }));
        // Until the list of programs is first read, NZXT CAM may run: such a device
        // waits.
        let processes = Arc::clone(&game_ctx.processes);
        candela_drivers::on_makers_program(Box::new(move |vendor: &str| {
            crate::vendors::makers_app(processes.ready(), &processes.running(), vendor)
        }));
        engine.set_output_curves(config.devices.iter().map(|(id, d)| (id.clone(), d.output)));
        let mut signals = SignalBus::new();
        signals.set_thresholds(config.thresholds.clone());
        let gpu_fan_reads = signals.watch_reads(candela_sensors::is_gpu_fan);
        let capture = crate::capture::CaptureService::new(overrides.no_hid);
        let keyboard = crate::keyboard::KeyboardService::new(overrides.demo(&config));
        let makers = crate::makers::Makers::load(&config_path);
        let pictures = Arc::new(crate::lcd::pictures::Pictures::new(crate::lcd::pictures::Pictures::dir_for(&config_path)));
        let slots_written = Arc::new(crate::lcd::slots_written::SlotsWritten::new(crate::lcd::slots_written::SlotsWritten::path_for(&config_path)));
        let sounds = Arc::new(crate::sounds::Sounds::new(&config_path, overrides.demo(&config)));
        Arc::new(Self {
            config: Mutex::new(config),
            config_path,
            config_store,
            overrides,
            engine: Mutex::new(engine),
            render_wake,
            engine_map: Mutex::new(Vec::new()),
            engine_keys: Mutex::new(Vec::new()),
            still_shows: Mutex::default(),
            rebuild_lock: Mutex::new(()),
            devices,
            makers,
            lcds: LcdManager::default(),
            signals: Arc::new(Mutex::new(signals)),
            gpu_fan_reads,
            pending_events: Mutex::new(Vec::new()),
            recent_events: Mutex::new(VecDeque::new()),
            game_log: Default::default(),
            sensors: Mutex::new(SensorTable::default()),
            games: Mutex::new(BTreeMap::new()),
            adapters: Mutex::new(Vec::new()),
            game_threads: Mutex::default(),
            profile: Mutex::new(profile),
            live,
            live_clients: AtomicUsize::new(0),
            live_leds_away: AtomicUsize::new(0),
            live_ends: [AtomicU64::new(0), AtomicU64::new(0)],
            live_leds: AtomicUsize::new(0),
            canvas_watch: CanvasWatch::default(),
            layout_gen: AtomicU32::new(1),
            sensor_gen: AtomicU64::new(0),
            auto_gen: AtomicU64::new(0),
            fps_bits: AtomicU32::new(fps.to_bits()),
            stats: Mutex::new(RenderStats::default()),
            started: Instant::now(),
            shutdown: Default::default(),
            shutdown_notify: tokio::sync::Notify::new(),
            rescan_lock: Mutex::new(()),
            pawnio_setup: AtomicBool::new(false),
            found_hw: Mutex::new(Vec::new()),
            game_ctx,
            minecraft_file: Default::default(),
            screen: Mutex::new(screen),
            micfx_demo: audio.demo_devices().then(crate::micfx_host::demo::DemoHost::new),
            micfx_test: Default::default(),
            micfx_measure: Default::default(),
            mixes,
            audio_apps,
            monitor_light: Arc::clone(displays.light()),
            displays,
            triggers: Mutex::default(),
            audio,
            wavelink: candela_audio::wavelink::WaveLink::idle(),
            #[cfg(test)]
            wavelink_place: Mutex::new(None),
            fans: crate::fans::FanManager::default(),
            calculated: Mutex::default(),
            alerts,
            updates: crate::update::Updater::new(None),
            tailscale: Default::default(),
            stop: tokio::sync::Notify::new(),
            restart: Mutex::new(None),
            chroma,
            system: crate::system::SystemService::default(),
            session: Default::default(),
            gpu: crate::gpu::service(),
            gpu_tuning: crate::gpu::Tuning::default(),
            osd: crate::osd::OsdService::default(),
            game_hold: Mutex::default(),
            in_game: AtomicBool::new(false),
            capture,
            agents: crate::agents::Agents::default(),
            gpu_test: crate::gpu_test::GpuTestService::new(),
            gpu_bench: Default::default(),
            gpu_tune: crate::gpu_tune::TuneService::new(),
            hand_back: Default::default(),
            handoff: Default::default(),
            companions: Default::default(),
            pictures,
            slots_written,
            sounds,
            hotkeys: Default::default(),
            microphone,
            keyboard,
            mqtt: Default::default(),
            history: Default::default(),
            sessions: Default::default(),
            themes,
            local_token: crate::local_token::LocalToken::open(),
            usb_power: Default::default(),
            usb_reset: Default::default(),
        })
    }

    /// Seconds since start.
    pub fn now_s(&self) -> f64 {
        self.started.elapsed().as_secs_f64()
    }

    pub fn fps(&self) -> f32 {
        f32::from_bits(self.fps_bits.load(Ordering::Relaxed))
    }

    pub fn set_fps(&self, fps: f32) {
        self.fps_bits
            .store(fps.clamp(1.0, 240.0).to_bits(), Ordering::Relaxed);
    }

    /// How long a profile switch crossfades (`profile_fade_ms`).
    pub fn profile_fade(&self) -> std::time::Duration {
        std::time::Duration::from_millis(u64::from(lock(&self.config).profile_fade_ms))
    }

    /// Saves the configuration: queued for the writer, which writes it a moment
    /// later on a thread of its own (see `config/store.rs`), so this never waits for
    /// the disk. It is queued under the configuration's lock, so saves keep the order
    /// of the changes. The global hotkeys follow it: a hotkey for a profile that went
    /// lets its key go.
    pub fn save_config(&self) {
        self.config_store.save(lock(&self.config).clone());
        crate::hotkeys::settings_changed(self);
        // Tests read the file right after a change.
        if cfg!(test) {
            self.config_store.flush();
        }
    }

    /// Writes a save that is still waiting now (shutting down). False when it failed.
    pub fn flush_config(&self) -> bool {
        self.config_store.flush()
    }

    /// Queues an event for the render thread (waking it if it rests), cut to the
    /// limits (see [`Event::limited`]). While [`MAX_PENDING_EVENTS`] wait, more are
    /// dropped.
    pub fn push_event(&self, ev: Event) {
        let mut pending = lock(&self.pending_events);
        if pending.len() < MAX_PENDING_EVENTS {
            pending.push(ev.limited());
            drop(pending);
            self.render_wake.wake();
            return;
        }
        drop(pending);
        static DROPPED: AtomicU64 = AtomicU64::new(0);
        let n = DROPPED.fetch_add(1, Ordering::Relaxed) + 1;
        if n.is_power_of_two() {
            tracing::warn!("too many events at once: {n} dropped so far");
        }
    }

    /// Sends a JSON message to live clients, if there are any.
    pub fn broadcast_json(&self, value: &serde_json::Value) {
        if self.live_clients.load(Ordering::Relaxed) > 0 {
            let _ = self.live.send(Live::Text(Arc::new(value.to_string())));
        }
    }

    /// As [`Self::broadcast_json`], where other computers get `elsewhere` in place of
    /// the field `key`.
    pub fn broadcast_apart(&self, mut value: serde_json::Value, key: &str, elsewhere: serde_json::Value) {
        if value[key] == elsewhere {
            return self.broadcast_json(&value);
        }
        if self.live_clients.load(Ordering::Relaxed) > 0 {
            let _ = self.live.send(Live::TextFor { here: true, text: Arc::new(value.to_string()) });
            value[key] = elsewhere;
            let _ = self.live.send(Live::TextFor { here: false, text: Arc::new(value.to_string()) });
        }
    }

    /// Placement of each device: the saved one, or a default based on its kind and
    /// sized like the product (its drawing at 16 mm per canvas unit).
    pub fn placements(cfg: &Config, snaps: &[DeviceSnapshot]) -> Vec<Placement> {
        let mut per_kind: HashMap<DeviceKind, usize> = HashMap::new();
        snaps
            .iter()
            .map(|s| {
                let nth = per_kind.entry(s.info.kind).or_default();
                let p = cfg.device(&s.info.id).placement.unwrap_or_else(|| {
                    let size = s
                        .drawing
                        .as_ref()
                        .map_or_else(|| generic::size_mm(s.info.kind, &s.zones), |d| d.size_mm);
                    default_placement_sized(s.info.kind, *nth, size)
                });
                *nth += 1;
                p
            })
            .collect()
    }

    /// A device's saved parts as the layout uses them: parts of a row take the
    /// row's zones as the device has them now (see [`Part::resolved`] and
    /// [`Part::on_header`]).
    pub fn device_parts(saved: &[Part], snap: &DeviceSnapshot) -> Vec<Part> {
        let (groups, headers) = snap.drawing.as_ref().map_or((&[][..], &[][..]), |d| (&d.groups[..], &d.headers[..]));
        saved.iter().map(|p| p.resolved(groups).on_header(headers)).collect()
    }

    /// The parts of [`AppState::device_parts`] that are on the layout: all of them,
    /// but those of a motherboard's headers that have no LEDs now (kept in the
    /// settings for when they are back).
    pub fn layout_parts(saved: &[Part], snap: &DeviceSnapshot) -> Vec<Part> {
        let mut parts = Self::device_parts(saved, snap);
        parts.retain(|p| !hidden_header(p, snap));
        parts
    }

    /// One part per row of a device that comes in rows (a hub with fans on several
    /// ports), each placed exactly where the row sits in `placement`, so nothing
    /// moves. Empty for other devices.
    pub fn row_parts(snap: &DeviceSnapshot, placement: &Placement) -> Vec<Part> {
        let groups = snap.drawing.as_ref().map_or(&[][..], |d| &d.groups[..]);
        if groups.len() < 2 {
            return Vec::new();
        }
        groups
            .iter()
            .map(|g| {
                let zones = usize::from(g.zone)..usize::from(g.zone) + usize::from(g.zones);
                let at = zones_placement(&snap.zones, zones.clone(), placement);
                Part {
                    group: Some(g.name.clone()),
                    ..Part::of_zones(zones, g.name.clone(), at)
                }
            })
            .collect()
    }

    /// Keeps every device that comes in rows (a hub with fans on several ports)
    /// placed as its rows, each on its own (see [`place_rows`]), and what is on a
    /// motherboard's headers as items of their own (see [`place_headers`]): at start,
    /// after each scan and whenever they change. Saves what changed.
    /// `converted`: see [`AppState::fit_drawings`].
    fn place_rows(&self, snaps: &[DeviceSnapshot], converted: &[String]) {
        let mut changed = false;
        {
            let mut cfg = lock(&self.config);
            let placements = Self::placements(&cfg, snaps);
            for (s, placement) in snaps.iter().zip(placements) {
                if is_board(s) {
                    continue;
                }
                let rows = s.drawing.as_ref().is_some_and(|d| d.groups.len() > 1);
                let had = cfg
                    .devices
                    .get(&s.info.id)
                    .is_some_and(|e| e.parts.iter().any(|p| p.group.is_some()));
                if !rows && !had {
                    continue;
                }
                let entry = cfg.devices.entry(s.info.id.clone()).or_default();
                if place_rows(entry, s, placement) {
                    let n = entry.parts.iter().filter(|p| p.group.is_some()).count();
                    tracing::info!("{}: placing its {n} rows on their own", s.said());
                    changed = true;
                }
            }
            for s in snaps.iter().filter(|s| is_board(s)) {
                changed |= place_headers(&mut cfg, snaps, &s.info.id, converted.contains(&s.info.id));
            }
        }
        if changed {
            self.save_config();
        }
    }

    /// Keeps saved placements in step with the product drawings, which are real
    /// sizes: they may be scaled but never stretched.
    ///
    /// - A drawing that changed size since its placement was saved (fans added to a
    ///   hub port, an AIO without its fan row) gets its rectangle refitted, keeping
    ///   its scale on each axis.
    /// - Any placement whose proportions are off by more than 2 % anyway (saved
    ///   before sizes were kept, or stretched since) is fitted back to them; so are
    ///   parts of whole zones, to their zones' proportions.
    /// - A device whose only zone is the whole drawing (a RAM stick's light bar)
    ///   and that was placed as a part of its own is the device itself: the device
    ///   goes where that part is, and the part is dropped.
    ///
    /// A motherboard keeps every point where it was, not only a corner: things sit in
    /// its slots (see [`refit_board`]). Generic drawings (no product) are left as the
    /// user drew them. Saves what changed, and returns the motherboards whose headers
    /// were in their box until now (up to 0.2.0-beta.1).
    fn fit_drawings(&self, snaps: &[DeviceSnapshot]) -> Vec<String> {
        let mut changed = false;
        let mut converted = Vec::new();
        {
            let mut cfg = lock(&self.config);
            // Boards drawn lying on their side when the layout was saved, upright now.
            let mut turned = Vec::new();
            for s in snaps {
                let (Some(dr), Some(mm)) = (s.drawing.as_ref(), placed_size(s)) else {
                    continue;
                };
                let Some(entry) = cfg.devices.get_mut(&s.info.id) else {
                    continue;
                };
                let board = is_board(s);
                let was_mm = entry.drawing_mm.or_else(|| entry.placement.as_ref().and_then(|p| saved_for(p, s)));
                let same = entry
                    .drawing_mm
                    .is_some_and(|old| (old[0] - mm[0]).abs() < 0.5 && (old[1] - mm[1]).abs() < 0.5);
                let old = entry.placement;
                if board && old.is_some() && !same && was_mm.is_some() && dr.old_mm.is_some() {
                    converted.push(s.info.id.clone());
                }
                if let Some(p) = old.as_ref() {
                    let resized = match was_mm {
                        _ if same => None,
                        Some(was) if board => refit_board(p, was, mm),
                        _ if board => None,
                        was => refit(p, mm, was),
                    };
                    let fitted = true_shape(s).and_then(|_| refit(resized.as_ref().unwrap_or(p), mm, None)).or(resized);
                    if let Some(next) = fitted {
                        tracing::info!(
                            "{}: fitting its place on the canvas to its {:.0} × {:.0} mm drawing",
                            s.said(),
                            mm[0],
                            mm[1]
                        );
                        if let (DeviceKind::Motherboard, Some(was), Some(link)) = (s.info.kind, entry.drawing_mm, entry.link.clone())
                            && let Some(shift) = candela_core::products::asus::board::legacy_shift(was, mm)
                        {
                            turned.push(Turned { id: s.info.id.clone(), link, before: (*p, was), after: (next, mm), shift });
                        }
                        entry.placement = Some(next);
                        changed = true;
                    }
                }
                let resolved = Self::device_parts(&entry.parts, s);
                for (saved, now) in entry.parts.iter_mut().zip(&resolved) {
                    // A part still inside the device's old rectangle (rows split off and
                    // never moved) moves and grows with the device, so rows that were
                    // stretched with it don't end up on top of each other.
                    // What is on a board's headers isn't part of the board.
                    if let (Some(o), Some(n)) = (old, entry.placement)
                        && !board
                        && o != n
                        && saved.link.is_none()
                    {
                        saved.placement = follow(&saved.placement, &o, &n);
                        changed = true;
                    }
                    if let Some(p) = true_shape(s).and_then(|_| zones_size(dr, now, &s.zones)).and_then(|z| refit(&saved.placement, z, None)) {
                        saved.placement = p;
                        changed = true;
                    }
                }
                if !board && let Some(p) = whole_device_part(dr, &entry.parts, &resolved, &s.zones) {
                    tracing::info!("{}: its one part is the whole device; placing the device there instead", s.said());
                    entry.placement = Some(p);
                    entry.parts.clear();
                    changed = true;
                }
                if !same {
                    entry.drawing_mm = Some(mm);
                    changed = true;
                }
            }
            for t in &turned {
                changed |= carry_onto_turned_board(&mut cfg, snaps, t);
            }
        }
        if changed {
            self.save_config();
        }
        converted
    }

    /// Puts each AIO's pump head on a motherboard's CPU socket by itself, linked
    /// with the board (see [`seat_pumps`]), and saves that.
    fn seat_pumps(&self, snaps: &[DeviceSnapshot]) {
        let changed = seat_pumps(&mut lock(&self.config), snaps, None).unwrap_or(false);
        if changed {
            self.save_config();
        }
    }

    /// Keeps each graphics card in its PCIe slot where its board is now (see
    /// [`follow_boards`]), and saves that.
    fn follow_boards(&self, snaps: &[DeviceSnapshot]) {
        if follow_boards(&mut lock(&self.config), snaps) {
            self.save_config();
        }
    }

    /// Hands the device manager the shapes of the boards Candela doesn't know by
    /// name (`DeviceSettings::board`), which their drawings are made in.
    pub fn apply_board_shapes(&self) {
        let shapes = lock(&self.config)
            .devices
            .iter()
            .filter_map(|(id, d)| Some((id.clone(), d.board?)))
            .collect();
        self.devices.set_board_shapes(shapes);
    }

    /// Rebuilds the engine's device list from the device manager and settings.
    /// Devices the engine doesn't light (effects-only, loop upload) are left out,
    /// and so are those turned off or handed back.
    pub fn rebuild_engine(&self) {
        let _one = lock(&self.rebuild_lock);
        self.apply_board_shapes();
        let snaps = self.devices.snapshot();
        let frame_keys = self.devices.frame_keys();
        // Rows are placed after the drawings are fitted: a new row is laid out in
        // the device's rectangle as it is now.
        let converted = self.fit_drawings(&snaps);
        self.place_rows(&snaps, &converted);
        self.seat_pumps(&snaps);
        self.follow_boards(&snaps);
        let cfg = lock(&self.config).clone();
        let placements = Self::placements(&cfg, &snaps);
        let mut devices = Vec::new();
        let mut map = Vec::new();
        let mut keys = Vec::new();
        let mut stills = HashMap::new();
        for (s, placement) in snaps.iter().zip(placements) {
            let settings = cfg.device(&s.info.id);
            if !settings.enabled || s.handed_back || !s.caps.output.lit() {
                continue;
            }
            // Dropped by a scan since the list was read: that scan rebuilds this.
            let Some(&key) = frame_keys.get(&s.info.id) else {
                continue;
            };
            devices.push(EngineDevice {
                id: s.info.id.clone(),
                kind: s.info.kind,
                zones: s.zones.clone(),
                placement,
                parts: Self::layout_parts(&settings.parts, s),
                output: s.caps.output,
                calibration: settings.calibration.clone(),
                reactions: settings.reactions,
            });
            map.push(s.index);
            keys.push(key);
            if s.caps.output.still().is_some() {
                let shows = StillShows::of(settings.still_shows, !s.own_effects.is_empty());
                stills.insert(key, (shows, s.own_effects.clone()));
            }
        }
        let mut engine = lock(&self.engine);
        engine.set_devices(devices);
        *lock(&self.engine_map) = map;
        *lock(&self.engine_keys) = keys;
        *lock(&self.still_shows) = stills;
        self.layout_gen.fetch_add(1, Ordering::Relaxed);
    }

    /// Looks for devices (running ones that haven't changed are kept, see
    /// [`DeviceManager::scan`]) and rebuilds the engine, then looks for LCD screens
    /// that aren't open yet (running LCD workers are kept). Blocking; call it from a
    /// blocking context.
    pub fn rescan(&self) -> Vec<String> {
        self.rescan_as(&ScanKind::User)
    }

    /// The presence check's rescan: opens what appeared (`new`, see
    /// [`ScanKind::Auto`]) and the devices due to be opened again, and new LCD
    /// screens. The engine is only rebuilt when the devices changed.
    pub fn rescan_auto(&self, new: std::collections::BTreeSet<String>) -> Vec<String> {
        self.rescan_as(&ScanKind::Auto { new })
    }

    /// Twins' port ids given out that the settings don't have yet are saved, so each
    /// twin keeps its id at the next start.
    fn keep_twins(&self) {
        let twins = self.devices.twin_ids();
        let new = {
            let mut cfg = lock(&self.config);
            let before = cfg.twins.len();
            cfg.twins.extend(twins);
            cfg.twins.len() != before
        };
        if new {
            self.save_config();
        }
    }

    fn rescan_as(&self, kind: &ScanKind) -> Vec<String> {
        let _guard = lock(&self.rescan_lock);
        if self.shutdown.load(Ordering::SeqCst) {
            return Vec::new();
        }
        if self.lcds.firmware.search_waits() {
            return vec![WAITS_FOR_FIRMWARE.into()];
        }
        // Device rules are read again each time, so one just added or installed
        // applies now.
        let (mut rules, mut notes) = crate::device_rules::reload(self);
        // The hardware the modules support (nothing is opened), and on the first
        // search which modules are installed (see modules.rs).
        let hid = {
            let cfg = lock(&self.config);
            self.overrides.hid(&cfg)
        };
        // The manufacturers' own packages: what they drive is none of a module's.
        let makers = {
            let experimental = self.overrides.experimental(&lock(&self.config));
            self.makers.in_use(experimental)
        };
        rules.extend(crate::device_rules::takeable(crate::makers::rules(&makers)));
        let mut found = if hid { crate::modules::scan(&rules) } else { Vec::new() };
        found.retain(|f| f.ids().is_none_or(|ids| !crate::makers::found::takes(&makers, ids)));
        // USB headsets while their module is off: what the sound system says without
        // their controls, for the "Found…" note (devices/sound.rs).
        if hid && !crate::modules::installed(&lock(&self.config), crate::devices::sound::DRIVER) {
            match self.devices.sound().look(false, Vec::new()) {
                Ok(look) => found.extend(crate::devices::sound::found_hw(&look.functions, &rules, &makers)),
                Err(e) => tracing::debug!("USB headsets: {e}"),
            }
        }
        if hid {
            let plugged = candela_drivers::hid_util::plugged::plugged().unwrap_or_default();
            self.makers.set_plugged(plugged.iter().map(|p| (p.vid, p.pid)).collect());
        }
        self.devices.set_makers(makers.clone());
        let decided = {
            let mut cfg = lock(&self.config);
            if cfg.modules.is_none() {
                let chosen = crate::modules::initial(&found, &cfg);
                tracing::info!("modules installed: {}", chosen.join(", "));
                cfg.modules = Some(chosen);
                true
            } else {
                false
            }
        };
        if decided {
            self.save_config();
        }
        let cfg = lock(&self.config).clone();
        let missing = crate::modules::missing(&found, &cfg);
        if !missing.is_empty() {
            let names: Vec<String> = missing.iter().map(|f| format!("{} {}", f.vendor, f.name)).collect();
            notes.push(format!(
                "Found {}, whose module is off: turn it on in Modules to use it",
                names.join(", ")
            ));
        }
        *lock(&self.found_hw) = found;
        self.lcds.make_room(&makers);
        let scanned = self.devices.scan(&cfg, &self.overrides, &rules, kind);
        notes.extend(scanned.notes);
        self.keep_twins();
        // What is handed back follows the devices this scan listed and the paths it
        // saw, before the screens are looked for.
        crate::handback::after_scan(self);
        if scanned.changed || *kind == ScanKind::User {
            self.rebuild_engine();
        }
        // Candela stops meanwhile: no screen is opened any more.
        if self.shutdown.load(Ordering::SeqCst) {
            return notes;
        }
        let off = self.screens_off(&cfg);
        self.lcds.set_makers(&makers);
        let user = *kind == ScanKind::User;
        let none = std::collections::BTreeSet::new();
        let new = if let ScanKind::Auto { new } = kind { new } else { &none };
        notes.extend(self.lcds.rescan_new(&cfg, &self.overrides, &self.lcd_env(), &off, user, new));
        self.screen_devices();
        self.save_moved_screens();
        crate::handback::after_scan(self);
        notes
    }

    /// Whether something is being written to a device now that must not be cut off: a
    /// screen's memory or firmware, or a package's new firmware. An update of Candela, a
    /// stop of the service and the session's end wait for it.
    pub fn flash_busy(&self) -> bool {
        self.lcds.flash_busy() || self.makers.firmware_busy()
    }

    /// How long a stop of the service waits at most for what [`Self::flash_busy`] says
    /// is being written: a screen's [`crate::lcd::FLASH_WAIT`], a package's own limit for
    /// its firmware. Zero when nothing is written.
    pub fn flash_wait(&self) -> std::time::Duration {
        let screen = if self.lcds.flash_busy() { crate::lcd::FLASH_WAIT } else { std::time::Duration::ZERO };
        screen.max(self.makers.firmware_wait().unwrap_or_default())
    }

    /// Closes a package's device for new firmware; it stays listed. No search for devices
    /// opens it while [`crate::makers::Makers::updating`] says so. Whether it was let go of.
    pub fn close_for_update(&self, id: &str) -> bool {
        let _guard = lock(&self.rescan_lock);
        let experimental = self.overrides.experimental(&lock(&self.config));
        self.devices.set_makers(self.makers.in_use(experimental));
        self.devices.close(id)
    }

    /// Only the LCD part of [`AppState::rescan`] (a user's: a screen or its device
    /// was turned on): never waits for a screen to start.
    pub fn rescan_lcds(&self) -> Vec<String> {
        let _guard = lock(&self.rescan_lock);
        if self.lcds.firmware.search_waits() {
            return vec![WAITS_FOR_FIRMWARE.into()];
        }
        let cfg = lock(&self.config).clone();
        let off = self.screens_off(&cfg);
        self.lcds.set_makers(&self.makers.in_use(self.overrides.experimental(&cfg)));
        let notes = self
            .lcds
            .rescan_with(&cfg, &self.overrides, &self.lcd_env(), &off, true);
        self.screen_devices();
        self.save_moved_screens();
        crate::handback::after_scan(self);
        notes
    }

    /// Saves the settings of a panel that goes by another id now under that id.
    fn save_moved_screens(&self) {
        let moves = self.lcds.take_moved();
        if !moves.is_empty() && crate::lcd::move_settings(&mut lock(&self.config).lcds, &moves) {
            self.save_config();
        }
    }

    /// The screens built into devices that are turned off (see [`ScreensOff`]).
    pub fn screens_off(&self, cfg: &Config) -> ScreensOff {
        let snaps = self.devices.snapshot();
        let spots = snaps
            .iter()
            .filter(|d| !cfg.device(&d.info.id).enabled)
            .filter_map(|d| Some((d.info.id.clone(), d.drawing.as_ref()?.screen.clone()?)))
            .collect();
        ScreensOff::new(spots, screen_owners(cfg, &snaps), || self.listed_screens())
    }

    /// The screens of devices whose drawing has one to pair (an ELITE LCD cap beside
    /// its COMMANDER CORE), by device id: see `lcd/pairing.rs`. `snaps` are the
    /// devices; the screens are the ones listed now.
    pub fn screen_pairs(&self, cfg: &Config, snaps: &[DeviceSnapshot]) -> HashMap<String, pairing::Pairing> {
        let owners = screen_owners(cfg, snaps);
        if owners.owners.is_empty() {
            return HashMap::new();
        }
        owners.pair(&self.listed_screens())
    }

    fn listed_screens(&self) -> Vec<pairing::Screen> {
        self.lcds.snapshot().iter().map(|l| pairing::Screen::of(&l.info)).collect()
    }

    /// The device each screen is built into, as the devices' drawings say: screen
    /// id → (device id, device name, whether the device is on). When two devices
    /// name the same screen, one that is off wins, as it turns the screen off.
    pub fn screen_devices(&self) -> HashMap<String, (String, String, bool)> {
        let cfg = lock(&self.config).clone();
        let lcds: Vec<String> = self.lcds.snapshot().into_iter().map(|l| l.id).collect();
        let snaps = self.devices.snapshot();
        let pairs = self.screen_pairs(&cfg, &snaps);
        let mut out: HashMap<String, (String, String, bool)> = HashMap::new();
        for d in snaps {
            let Some(mut screen) = d.drawing.as_ref().and_then(|dr| dr.screen.clone()) else {
                continue;
            };
            pairing::resolve(&mut screen, &d.info.id, &pairs);
            let Some(lcd) = linked_lcd(&screen, &lcds) else {
                continue;
            };
            let settings = cfg.device(&d.info.id);
            let name = settings.name.clone().unwrap_or_else(|| d.info.name.clone());
            let entry = (d.info.id.clone(), name, settings.enabled);
            match out.get(&lcd) {
                Some(cur) if !(cur.2 && !entry.2) => {}
                _ => {
                    out.insert(lcd, entry);
                }
            }
        }
        // A manufacturer's device: its screens' ids begin with its own.
        for d in self.devices.snapshot().iter().filter(|d| candela_maker::maker_of(&d.info.driver).is_some()) {
            let of = |lcd: &&String| lcd.strip_prefix(&d.info.id).is_some_and(|rest| rest.starts_with(':'));
            let settings = cfg.device(&d.info.id);
            for lcd in lcds.iter().filter(of) {
                let name = settings.name.clone().unwrap_or_else(|| d.info.name.clone());
                out.entry(lcd.clone()).or_insert_with(|| (d.info.id.clone(), name, settings.enabled));
            }
        }
        // Screens in the colours of their own device's lighting look it up here.
        self.lcds.lighting.set_owners(out.iter().map(|(lcd, d)| (lcd.clone(), d.0.clone())));
        out
    }

    /// After device `id` was turned on: its screen, if it was still handing itself
    /// back from being turned off, is opened again (the rescan left it alone).
    pub fn bring_back_screen(&self, id: &str) {
        let Some((lcd, _)) = self.screen_devices().into_iter().find(|(_, d)| d.0 == id && d.2) else {
            return;
        };
        if self.lcds.alive(&lcd) && !self.lcds.resume(&lcd) {
            self.lcds.wait_stopped(&lcd, std::time::Duration::from_secs(5));
            self.rescan_lcds();
        }
    }

    pub fn lcd_env(&self) -> LcdEnv {
        LcdEnv {
            signals: Arc::clone(&self.signals),
            texts: self.audio.texts(),
            pictures: Arc::clone(&self.pictures),
            slots_written: Arc::clone(&self.slots_written),
            running: {
                let processes = Arc::clone(&self.game_ctx.processes);
                Arc::new(move |name: &str| processes.is_running(name))
            },
            lighting: Arc::clone(&self.lcds.lighting),
        }
    }
}

/// The devices whose drawing has a screen to pair (see `lcd/pairing.rs`), and the
/// user's picks.
fn screen_owners(cfg: &Config, snaps: &[DeviceSnapshot]) -> pairing::Owners {
    let owners = snaps
        .iter()
        .filter_map(|d| {
            let spot = d.drawing.as_ref()?.screen.as_ref()?;
            (!spot.pairs_with.is_empty()).then(|| pairing::Owner {
                id: d.info.id.clone(),
                serial: d.info.serial.clone(),
                location: d.info.location.clone(),
                prefixes: spot.pairs_with.clone(),
            })
        })
        .collect();
    pairing::Owners {
        owners,
        picks: cfg.screen_picks.clone(),
    }
}

/// The capture controller: the OS capture API, or in demo mode on platforms without
/// one, a moving test pattern so the screen-ambience effect can be tried anywhere.
/// `part`, if its centre lies in rectangle `old` (neither rotated), mapped into `new`:
/// position and size scaled like the rectangle. Otherwise as it is.
fn follow(part: &Placement, old: &Placement, new: &Placement) -> Placement {
    let flat = |p: &Placement| p.rotation.rem_euclid(360.0) == 0.0;
    let (cx, cy) = (part.x + part.w / 2.0, part.y + part.h / 2.0);
    let inside = cx >= old.x && cx <= old.x + old.w && cy >= old.y && cy <= old.y + old.h;
    if !inside || !flat(part) || !flat(old) || !flat(new) || old.w <= 0.0 || old.h <= 0.0 || old == new {
        return *part;
    }
    let (kx, ky) = (new.w / old.w, new.h / old.h);
    Placement {
        x: new.x + (part.x - old.x) * kx,
        y: new.y + (part.y - old.y) * ky,
        w: part.w * kx,
        h: part.h * ky,
        ..*part
    }
}

/// Keeps a device that comes in rows (its drawing's groups, such as a hub's ports)
/// placed as its rows: one part per row, found by the row's name, without links,
/// so each row is placed, moved and turned on its own and the device has no place
/// of its own on the layout. Every zone with LEDs is in a row, so the device's own
/// placement only matters for rows still to be placed.
///
/// - A row without a part gets one, exactly where the row sits in `placement` (the
///   device's, see [`AppState::row_parts`]); the first time, that placement is
///   saved with it. A part of exactly a row's zones placed before (without the
///   row's name) is taken as that row.
/// - Parts of rows the device doesn't have any more (a port set to no fans) go.
/// - A device down to one row is one piece again: it goes where that row was,
///   and its row parts go.
///
/// Other parts (a run of a zone, a pump head on a socket) are left as they are.
/// Returns whether anything changed.
pub fn place_rows(entry: &mut crate::config::DeviceSettings, s: &DeviceSnapshot, placement: Placement) -> bool {
    let groups = s.drawing.as_ref().map_or(&[][..], |d| &d.groups[..]);
    let before = entry.parts.clone();
    if groups.len() < 2 {
        // Without LEDs (nothing found on it yet) the rows are kept for when they're back.
        let lit = s.zones.iter().find(|z| z.led_count > 0);
        let rows: Vec<&Part> = entry.parts.iter().filter(|p| p.group.is_some()).collect();
        let (Some(lit), false) = (lit, rows.is_empty()) else {
            return false;
        };
        // The row left: the one its zones are named after ("Port 2" of "Port 2 · Fan 1"),
        // else the first.
        let named = |p: &&&Part| {
            p.group
                .as_deref()
                .and_then(|g| lit.name.strip_prefix(g))
                .is_some_and(|rest| !rest.starts_with(char::is_alphanumeric))
        };
        let row = rows.iter().find(named).or(rows.first()).map(|p| p.placement);
        if let Some(at) = row {
            entry.placement = Some(at);
            entry.drawing_mm = placed_size(s);
        }
        entry.parts.retain(|p| p.group.is_none());
        return true;
    }
    let has = |parts: &[Part], name: &str| parts.iter().any(|p| p.group.as_deref() == Some(name));
    let range = |g: &candela_core::products::ZoneGroup| usize::from(g.zone)..usize::from(g.zone) + usize::from(g.zones);
    let whole = |p: &Part, g: &candela_core::products::ZoneGroup| p.group.is_none() && p.zone_range() == range(g) && p.start == 0 && p.count.is_none();
    // Rows placed whole before they had names are those rows. One linked with
    // another device (a pump head on a CPU socket) stays as it is, and is the
    // row's place.
    let mut held = std::collections::HashSet::new();
    for g in groups {
        if has(&entry.parts, &g.name) {
            continue;
        }
        if let Some(p) = entry.parts.iter_mut().find(|p| whole(p, g)) {
            if p.link.is_none() {
                p.group = Some(g.name.clone());
            } else {
                held.insert(g.name.as_str());
            }
        }
    }
    // Rows the device has, once each, and linked with nothing: no row moves another.
    let mut seen = std::collections::HashSet::new();
    entry.parts.retain(|p| {
        p.group
            .as_ref()
            .is_none_or(|g| groups.iter().any(|x| x.name == *g) && seen.insert(g.clone()))
    });
    for p in entry.parts.iter_mut().filter(|p| p.group.is_some()) {
        p.link = None;
    }
    let fresh: Vec<Part> = AppState::row_parts(s, &placement)
        .into_iter()
        .filter(|p| {
            let name = p.group.as_deref().unwrap_or_default();
            !has(&entry.parts, name) && !held.contains(name)
        })
        .collect();
    if !fresh.is_empty() && entry.placement.is_none() {
        entry.placement = Some(placement);
        entry.drawing_mm = placed_size(s);
    }
    let room = crate::web::MAX_PARTS.saturating_sub(entry.parts.len());
    entry.parts.extend(fresh.into_iter().take(room));
    entry.parts != before
}

/// Whether part `p` (as [`AppState::device_parts`] gives it) is of a motherboard's
/// header without LEDs now: such a part is kept but isn't on the layout. A part by
/// zone numbers the board doesn't have isn't of a header: clients see and send it, as
/// for any device.
fn hidden_header(p: &Part, s: &DeviceSnapshot) -> bool {
    let dark = |z: usize| match s.zones.get(z) {
        Some(zone) => zone.led_count == 0,
        None => p.header.is_some(),
    };
    is_board(s) && p.zone_range().all(dark)
}

/// Whether header item `name` is on `header`: its own name, or a row of parts on it
/// ("ADD_GEN2_3 · QL120 RGB · 1–3").
fn of_header(name: &str, header: &str) -> bool {
    name.strip_prefix(header).is_some_and(|rest| rest.is_empty() || rest.starts_with(" · "))
}

/// Whether the user put header item `item` back with the board
/// (`DeviceSettings::headers_with_board`); after its parts changed, the header it
/// is on counts.
fn with_board(kept: &[String], item: &HeaderItem, items: &[HeaderItem]) -> bool {
    kept.iter()
        .any(|k| *k == item.name || (of_header(k, &item.header) && !items.iter().any(|g| g.name == *k)))
}

/// Whether any of `parts` (resolved) holds LEDs of header item `item`.
fn holds(parts: &[Part], item: &HeaderItem, s: &DeviceSnapshot) -> bool {
    let zones = usize::from(item.zone)..usize::from(item.zone) + usize::from(item.zones);
    parts
        .iter()
        .filter_map(|p| p.covers(&s.zones))
        .any(|c| c.iter().any(|(z, leds)| zones.contains(z) && !leds.is_empty()))
}

/// Replaces the parts of motherboard `s` with `parts`, as the user has them on the
/// layout now. Parts of headers without LEDs weren't there to be sent, so they are
/// kept, as far as there is room beside those sent, until a part sent is on the same
/// header. What was placed on its own and isn't any more was put back with the board,
/// and stays there.
pub fn set_board_parts(entry: &mut crate::config::DeviceSettings, s: &DeviceSnapshot, mut parts: Vec<Part>) {
    let items = s.drawing.as_ref().map_or(&[][..], |d| &d.headers[..]);
    // Header names come from the board, never from a client: every name saved was
    // real once, so a saved one can be kept even while the board doesn't list it.
    for p in &mut parts {
        p.header = p
            .header
            .take()
            .filter(|h| items.iter().any(|g| g.name == *h) || entry.parts.iter().any(|x| x.header.as_ref() == Some(h)));
    }
    let (before, after) = (AppState::device_parts(&entry.parts, s), AppState::device_parts(&parts, s));
    for item in items {
        match (holds(&before, item, s), holds(&after, item, s)) {
            (true, false) if !with_board(&entry.headers_with_board, item, items) => entry.headers_with_board.push(item.name.clone()),
            (_, true) => entry.headers_with_board.retain(|k| !with_board(std::slice::from_ref(k), item, items)),
            _ => {}
        }
    }
    // Whether `sent` is on the header `kept` (without LEDs now) is of.
    let replaces = |sent: &Part, kept: &Part| match (&sent.header, &kept.header) {
        (Some(a), Some(b)) => a == b,
        _ => sent.zone_range().any(|z| kept.zone_range().contains(&z)),
    };
    let room = crate::web::MAX_PARTS.saturating_sub(parts.len());
    let mut away: Vec<Part> = std::mem::take(&mut entry.parts)
        .into_iter()
        .zip(&before)
        .filter(|(_, now)| hidden_header(now, s) && !after.iter().any(|p| replaces(p, now)))
        .map(|(saved, _)| saved)
        .collect();
    // The headers' own items first.
    away.sort_by_key(|p| p.header.is_none());
    away.truncate(room);
    entry.parts = parts;
    entry.parts.extend(away);
}

/// Keeps what is on the headers of motherboard `id` as items of their own on the
/// layout: one part per item of its drawing ([`candela_core::products::Drawing::headers`]:
/// a strip, or a row of fans), found by its name ([`Part::header`]). The board keeps
/// its own place.
///
/// - A header the user placed on its own already (whole, or some of its LEDs) stays
///   as it is, and so does one put back with the board.
/// - A new item goes just below the board, or where there is room nearest to that
///   (see [`free_spot`]); on a layout of 0.2.0-beta.1 (`keep`) it was there already,
///   and stays. One on a header whose item is gone (other fans on it now)
///   takes that one's place and name.
/// - The item of a header without LEDs is kept, not shown, until they are back.
///
/// Returns whether anything changed.
fn place_headers(cfg: &mut Config, snaps: &[DeviceSnapshot], id: &str, keep: bool) -> bool {
    let Some((me, s)) = snaps.iter().enumerate().find(|(_, s)| s.info.id == id) else {
        return false;
    };
    let Some(dr) = s.drawing.as_ref() else {
        return false;
    };
    let items = &dr.headers[..];
    let saved = cfg.device(id);
    if items.is_empty() && saved.parts.is_empty() {
        return false;
    }
    let placement = AppState::placements(cfg, snaps)[me];
    let mut parts = Vec::with_capacity(saved.parts.len());
    // Up to 0.2.0-beta.1 a board with fans on a header was split into rows, as a hub
    // is: those of a header are its items, the rest is the board again unless the
    // user moved or named it; then what is on other headers in it are their items,
    // where they are.
    for mut p in saved.parts.iter().cloned() {
        let Some(row) = p.group.take() else {
            parts.push(p);
            continue;
        };
        let named = p.name != row;
        if !named {
            p.name.clear();
        }
        let ports = s.setup.as_ref().and_then(|x| x.limits.get("channels")).and_then(|v| v.as_array());
        let on_header = items.iter().any(|g| of_header(&row, &g.header))
            || ports.is_some_and(|l| l.iter().filter_map(|v| v.as_str()).any(|h| of_header(&row, h)));
        if on_header {
            p.header = Some(row);
            parts.push(p);
            continue;
        }
        let lit = !hidden_header(&p, s) && p.zone_range().end <= s.zones.len();
        let there = zones_placement(&s.zones, p.zone_range(), &placement);
        let near = |a: f32, b: f32| (a - b).abs() < 0.05;
        let moved = !(near(there.x, p.placement.x) && near(there.y, p.placement.y) && near(there.rotation, p.placement.rotation));
        if !lit || !(named || moved) {
            continue;
        }
        let range = p.zone_range();
        let on_header = |z: usize| items.iter().any(|g| (usize::from(g.zone)..usize::from(g.zone) + usize::from(g.zones)).contains(&z));
        let onboard: Vec<usize> = range.clone().filter(|z| s.zones[*z].led_count > 0 && !on_header(*z)).collect();
        let mut pieces: Vec<Part> = items
            .iter()
            .filter(|g| range.contains(&usize::from(g.zone)))
            .filter_map(|g| {
                let zones = usize::from(g.zone)..usize::from(g.zone) + usize::from(g.zones);
                let at = piece_of(dr, &p.placement, range.clone(), zones.clone())?;
                Some(Part { header: Some(g.name.clone()), ..Part::of_zones(zones, "", at) })
            })
            .collect();
        if let (Some(a), Some(b)) = (onboard.first(), onboard.last())
            && let Some(at) = piece_of(dr, &p.placement, range.clone(), *a..*b + 1)
        {
            pieces.insert(0, Part::of_zones(*a..*b + 1, "", at));
        }
        if let Some(first) = pieces.first_mut() {
            first.name = std::mem::take(&mut p.name);
        }
        parts.append(&mut pieces);
    }
    parts.truncate(crate::web::MAX_PARTS);
    for g in items {
        if parts.iter().any(|p| p.header.as_deref() == Some(g.name.as_str())) {
            continue;
        }
        let range = usize::from(g.zone)..usize::from(g.zone) + usize::from(g.zones);
        // Placed whole by hand: that is the item.
        if let Some(p) = parts
            .iter_mut()
            .find(|p| p.header.is_none() && p.zone_range() == range && p.start == 0 && p.count.is_none())
        {
            p.header = Some(g.name.clone());
        }
    }
    let mut seen = std::collections::HashSet::new();
    parts.retain(|p| p.header.as_ref().is_none_or(|h| seen.insert(h.clone())));
    let mut fresh = false;
    for g in items {
        let now = AppState::device_parts(&parts, s);
        if holds(&now, g, s) || with_board(&saved.headers_with_board, g, items) {
            continue;
        }
        let range = usize::from(g.zone)..usize::from(g.zone) + usize::from(g.zones);
        let there = zones_placement(&s.zones, range.clone(), &placement);
        let gone = parts
            .iter_mut()
            .find(|p| p.header.as_ref().is_some_and(|h| of_header(h, &g.header) && !items.iter().any(|x| x.name == *h)));
        if let Some(p) = gone {
            let old = p.placement;
            let (cx, cy) = (old.x + old.w / 2.0, old.y + old.h / 2.0);
            let (x, y) = keep_on_canvas(cx - there.w / 2.0, cy - there.h / 2.0, there.w, there.h, old.rotation);
            p.placement = Placement { x, y, w: there.w, h: there.h, ..old };
            p.header = Some(g.name.clone());
            continue;
        }
        if parts.len() >= crate::web::MAX_PARTS {
            break;
        }
        let mut taken = taken_rects(cfg, snaps, me);
        taken.push(placement);
        taken.extend(now.iter().filter(|p| !hidden_header(p, s)).map(|p| p.placement));
        tracing::info!("{}: {} is an item of its own on the layout", s.said(), g.name);
        parts.push(Part {
            header: Some(g.name.clone()),
            ..Part::of_zones(range, "", if keep { there } else { free_spot(there, &taken) })
        });
        fresh = true;
    }
    // Their zones as they are now, for a version that doesn't know headers by name.
    for (p, now) in parts.iter_mut().map(|p| { let now = p.on_header(items); (p, now) }) {
        if p.header.is_some() && now.zone != u16::MAX {
            *p = now;
        }
    }
    let pin = fresh && saved.placement.is_none();
    if parts == saved.parts && !pin {
        return false;
    }
    let entry = cfg.devices.entry(id.to_string()).or_default();
    entry.parts = parts;
    if pin {
        entry.placement = Some(placement);
        entry.drawing_mm = placed_size(s);
    }
    true
}

/// Where zones `piece` of a board are when its zones `whole` are the part placed at `p`.
fn piece_of(dr: &candela_core::products::Drawing, p: &Placement, whole: std::ops::Range<usize>, piece: std::ops::Range<usize>) -> Option<Placement> {
    let around = |zones: std::ops::Range<usize>| {
        let rects = dr.zones.get(zones)?.iter().map(|z| z.rect_mm);
        rects.map(|[x, y, w, h]| [x, y, x + w, y + h]).reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])])
    };
    let (u, i) = (around(whole)?, around(piece)?);
    let mm = [u[2] - u[0], u[3] - u[1]];
    if mm[0] <= 0.0 || mm[1] <= 0.0 {
        return None;
    }
    let (w, h) = ((i[2] - i[0]) * p.w / mm[0], (i[3] - i[1]) * p.h / mm[1]);
    let [cx, cy] = drawing_to_canvas(p, mm, [(i[0] + i[2]) / 2.0 - u[0], (i[1] + i[3]) / 2.0 - u[1]]);
    Some(Placement { x: cx - w / 2.0, y: cy - h / 2.0, w, h, ..*p })
}

/// A rectangle's outline on the canvas as it lies, `[left, top, right, bottom]`.
fn outline(p: &Placement) -> [f32; 4] {
    let (sin, cos) = p.rotation.to_radians().sin_cos();
    let (ex, ey) = ((p.w * cos.abs() + p.h * sin.abs()) / 2.0, (p.w * sin.abs() + p.h * cos.abs()) / 2.0);
    let (cx, cy) = (p.x + p.w / 2.0, p.y + p.h / 2.0);
    [cx - ex, cy - ey, cx + ex, cy + ey]
}

/// Whether two rectangles, each as it lies, are on top of each other or nearer than `gap`.
fn overlap(a: &Placement, b: &Placement, gap: f32) -> bool {
    let axes = |p: &Placement| {
        let (sin, cos) = p.rotation.to_radians().sin_cos();
        [[cos, sin], [-sin, cos]]
    };
    let (ax, bx) = (axes(a), axes(b));
    let d = [b.x + b.w / 2.0 - a.x - a.w / 2.0, b.y + b.h / 2.0 - a.y - a.h / 2.0];
    let dot = |u: [f32; 2], v: [f32; 2]| u[0] * v[0] + u[1] * v[1];
    let reach = |p: &Placement, of: &[[f32; 2]; 2], along: [f32; 2]| (p.w * dot(of[0], along).abs() + p.h * dot(of[1], along).abs()) / 2.0;
    // Apart as soon as one of their sides' directions shows a gap (beyond rounding).
    ax.iter().chain(&bx).all(|n| dot(d, *n).abs() + 1e-3 < reach(a, &ax, *n) + reach(b, &bx, *n) + gap)
}

/// The rectangles of everything on the layout but device `me`: each device (unless all
/// its LEDs are in parts: a hub is only its rows) and its parts.
fn taken_rects(cfg: &Config, snaps: &[DeviceSnapshot], me: usize) -> Vec<Placement> {
    let placements = AppState::placements(cfg, snaps);
    let mut out = Vec::new();
    for (i, s) in snaps.iter().enumerate().filter(|(i, s)| *i != me && on_layout(cfg, s)) {
        let parts = AppState::layout_parts(&cfg.device(&s.info.id).parts, s);
        let (_, held) = candela_core::layout::place_device(0, &s.zones, &placements[i], &parts);
        if is_board(s) || held.is_empty() || held.iter().any(Option::is_none) {
            out.push(placements[i]);
        }
        out.extend(parts.iter().map(|p| p.placement));
    }
    out
}

/// `want` where nothing in `taken` is under it, on the canvas: right there, else the
/// nearest place with room (8 mm around it); without any, where it was wanted.
fn free_spot(want: Placement, taken: &[Placement]) -> Placement {
    let (x, y) = keep_on_canvas(want.x, want.y, want.w, want.h, want.rotation);
    let want = Placement { x, y, ..want };
    let [l, t, r, b] = outline(&want);
    let free = |dx: f32, dy: f32, gap: f32| {
        let at = Placement { x: want.x + dx, y: want.y + dy, ..want };
        !taken.iter().any(|q| overlap(&at, q, gap))
    };
    if free(0.0, 0.0, 0.0) {
        return want;
    }
    let steps = |lo: f32, hi: f32| (lo.ceil() as i32..=hi.floor() as i32).map(|v| v as f32);
    let mut best: Option<(f32, f32, f32)> = None;
    for dy in steps(-t, CANVAS_H - b) {
        for dx in steps(-l, CANVAS_W - r) {
            let far = dx.hypot(dy);
            if best.is_none_or(|(d, ..)| far < d) && free(dx, dy, 0.5) {
                best = Some((far, dx, dy));
            }
        }
    }
    best.map_or(want, |(_, dx, dy)| Placement { x: want.x + dx, y: want.y + dy, ..want })
}

/// The drawing size board `s`'s placement `p` was made for, when it was saved
/// without one: up to 0.2.0-beta.1 header chains were in the board's box. `None`
/// when that changed nothing, or a product's proportions say otherwise.
fn saved_for(p: &Placement, s: &DeviceSnapshot) -> Option<[f32; 2]> {
    let old = s.drawing.as_ref().filter(|_| is_board(s))?.old_mm?;
    let fits = p.w > 0.0 && p.h > 0.0 && ((p.w / old[0]) / (p.h / old[1])).ln().abs() < 1.02f32.ln();
    (fits || true_shape(s).is_none()).then_some(old)
}

/// Board placement `p`, made for a drawing `was` big, for the drawing `now` big: the
/// drawing's top left corner and scale stay, so every slot stays exactly where it is
/// on the canvas however the board is turned or mirrored. `None`: nothing to change.
fn refit_board(p: &Placement, was: [f32; 2], now: [f32; 2]) -> Option<Placement> {
    if was[0] <= 0.0 || was[1] <= 0.0 || (was[0] - now[0]).abs() < 0.5 && (was[1] - now[1]).abs() < 0.5 {
        return None;
    }
    let (w, h) = (now[0] * p.w / was[0], now[1] * p.h / was[1]);
    let [cx, cy] = drawing_to_canvas(p, was, [now[0] / 2.0, now[1] / 2.0]);
    let (x, y) = keep_on_canvas(cx - w / 2.0, cy - h / 2.0, w, h, p.rotation);
    Some(Placement { x, y, w, h, ..*p })
}

/// Where the device should be when its only part is all of it: one zone that is
/// the whole drawing, placed whole as the device's only part (a RAM stick's light
/// bar split off). `None` otherwise.
fn whole_device_part(
    dr: &candela_core::products::Drawing,
    saved: &[Part],
    resolved: &[Part],
    zones: &[candela_core::ZoneInfo],
) -> Option<Placement> {
    let ([part], [now], [zone]) = (saved, resolved, dr.zones.as_slice()) else {
        return None;
    };
    // A pump head on a CPU socket, linked with the board, stays a part even when
    // it is all there is of its AIO (fan lighting off).
    if part.link.is_some() {
        return None;
    }
    let [w, h] = dr.size_mm;
    let [x, y, zw, zh] = zone.rect_mm;
    let covers = x.abs() < 0.5 && y.abs() < 0.5 && (zw - w).abs() < 0.5 && (zh - h).abs() < 0.5;
    (covers && zones.len() == 1 && zones_size(dr, now, zones).is_some()).then_some(part.placement)
}

/// Whether a device is on the layout: enabled and lit by the engine (as
/// [`AppState::rebuild_engine`] has it).
fn on_layout(cfg: &Config, s: &DeviceSnapshot) -> bool {
    cfg.device(&s.info.id).enabled && s.caps.output.lit()
}

/// The socket a pump head is put on by hand: on the board with this id, the socket
/// with this name; `None` for the nearest free one.
pub type SocketChoice<'a> = Option<(&'a str, &'a str)>;

/// Puts pump heads on CPU sockets (see [`candela_core::layout::sockets`]): an
/// AIO's pump head (any device's zone that mounts on a CPU) becomes a part of its
/// own, centred on a motherboard's socket at its real size and linked with the
/// board, so moving the board takes it along. The radiator and its fans stay where
/// they are. Placements still made up (the board's, the AIO's) are saved with it.
///
/// - `by_hand` `None`: by itself, for each device on the layout with a pump head
///   that was never placed (`DeviceSettings::pump_placed`), when a board with a
///   free socket is on the layout too: the free socket nearest to the pump. A pump
///   head placed on its own already (by hand) is left alone. Either way the
///   device is marked, so this happens once.
/// - `by_hand` `Some((id, socket))`: device `id`'s pump head goes on `socket` (or
///   the free one nearest to it), whatever was placed before.
///
/// Returns whether the configuration changed; with `by_hand`, why it couldn't.
pub fn seat_pumps(cfg: &mut Config, snaps: &[DeviceSnapshot], by_hand: Option<(&str, SocketChoice)>) -> Result<bool, String> {
    use candela_core::layout::sockets::{self, Board, Cooler, Plan};
    let placements = AppState::placements(cfg, snaps);
    let on: Vec<bool> = snaps.iter().map(|s| on_layout(cfg, s)).collect();
    // Boards with a socket, and devices with a pump head, on the layout.
    let board_at: Vec<usize> = (0..snaps.len())
        .filter(|&i| on[i] && snaps[i].drawing.as_ref().is_some_and(|d| d.slots.iter().any(|x| x.kind == sockets::CPU)))
        .collect();
    let boards: Vec<Board> = board_at
        .iter()
        .map(|&i| Board {
            placement: placements[i],
            drawing: snaps[i].drawing.as_ref().expect("a board with a drawing"),
        })
        .collect();
    let socket_list = sockets::sockets(&boards);
    let cooler_at: Vec<usize> = (0..snaps.len())
        .filter(|&i| on[i] && snaps[i].drawing.as_ref().is_some_and(|d| !sockets::mounted_zones(d).is_empty()))
        .collect();
    let resolved: Vec<Vec<Part>> = cooler_at
        .iter()
        .map(|&i| AppState::device_parts(&cfg.device(&snaps[i].info.id).parts, &snaps[i]))
        .collect();
    let coolers: Vec<Cooler> = cooler_at
        .iter()
        .zip(&resolved)
        .map(|(&i, parts)| Cooler {
            placement: placements[i],
            zones: &snaps[i].zones,
            drawing: snaps[i].drawing.as_ref().expect("a cooler with a drawing"),
            parts,
        })
        .collect();
    let plans: Vec<Plan> = match by_hand {
        None => {
            let skip: Vec<bool> = cooler_at.iter().map(|&i| cfg.device(&snaps[i].info.id).pump_placed).collect();
            sockets::plan(&socket_list, &coolers, &skip)
        }
        Some((id, choice)) => {
            let Some(me) = cooler_at.iter().position(|&i| snaps[i].info.id == id) else {
                return Err("it has no pump head on the layout".into());
            };
            if socket_list.is_empty() {
                return Err("there is no motherboard with a CPU socket on the layout".into());
            }
            // Its own pump heads don't take a socket: a second press keeps it.
            let others: Vec<Cooler> = coolers.iter().enumerate().filter(|(c, _)| *c != me).map(|(_, c)| *c).collect();
            let mut taken = sockets::taken(&socket_list, &others);
            let c = &coolers[me];
            let mut seats = Vec::new();
            for z in c.pumps() {
                let chosen = match choice {
                    Some((board, name)) => socket_list
                        .iter()
                        .position(|s| snaps[board_at[s.board]].info.id == board && s.name == name)
                        .ok_or_else(|| format!("{board} has no socket {name} on the layout"))?,
                    None => {
                        let at = c.zone_at(z);
                        sockets::nearest_free(&socket_list, &taken, [at.x + at.w / 2.0, at.y + at.h / 2.0])
                            .ok_or("every CPU socket on the layout has a pump head on it already")?
                    }
                };
                taken[chosen] = true;
                seats.push((z, chosen, sockets::on_socket(&socket_list[chosen], c.zone_mm(z))));
            }
            let mut plans = vec![Plan::Nothing; coolers.len()];
            plans[me] = Plan::Seat(seats);
            plans
        }
    };
    let mut changed = false;
    for (c, plan) in plans.into_iter().enumerate() {
        let i = cooler_at[c];
        let id = &snaps[i].info.id;
        let seats = match plan {
            Plan::Nothing => continue,
            Plan::Placed => {
                let entry = cfg.devices.entry(id.clone()).or_default();
                changed |= !entry.pump_placed;
                entry.pump_placed = true;
                continue;
            }
            Plan::Seat(seats) => seats,
        };
        for (zone, s, placement) in seats {
            let b = board_at[socket_list[s].board];
            let board = cfg.devices.entry(snaps[b].info.id.clone()).or_default();
            if board.placement.is_none() {
                board.placement = Some(placements[b]);
                board.drawing_mm = placed_size(&snaps[b]);
            }
            let link = board
                .link
                .get_or_insert_with(|| format!("socket-{}-{}", snaps[b].index, std::process::id()))
                .clone();
            tracing::info!(
                "{}: putting its {} on {}'s {} socket",
                snaps[i].said(),
                snaps[i].zones.get(zone).map_or("pump head", |z| z.name.as_str()),
                snaps[b].said(),
                socket_list[s].name
            );
            let entry = cfg.devices.entry(id.clone()).or_default();
            if entry.placement.is_none() {
                entry.placement = Some(placements[i]);
                entry.drawing_mm = placed_size(&snaps[i]);
            }
            let held = resolved[c]
                .iter()
                .position(|p| p.covers(&snaps[i].zones).is_some_and(|cv| cv.iter().any(|(z, _)| *z == zone)));
            let part = sockets::pump_part(zone, placement, &link);
            match held {
                // Placed by hand before: that part moves onto the socket, keeping its name.
                Some(k) if k < entry.parts.len() => {
                    let name = std::mem::take(&mut entry.parts[k].name);
                    entry.parts[k] = candela_core::layout::Part { name, ..part };
                }
                _ if entry.parts.len() >= crate::web::MAX_PARTS => continue,
                _ => entry.parts.push(part),
            }
            entry.pump_placed = true;
            changed = true;
        }
    }
    Ok(changed)
}

/// The boards on the layout with PCIe x16 slots, as `(snapshot index, board)`.
fn pcie_boards<'a>(cfg: &Config, snaps: &'a [DeviceSnapshot], placements: &[Placement]) -> Vec<(usize, candela_core::layout::sockets::Board<'a>)> {
    use candela_core::layout::sockets::{Board, GPU};
    (0..snaps.len())
        .filter(|&i| on_layout(cfg, &snaps[i]))
        .filter_map(|i| {
            let drawing = snaps[i].drawing.as_deref().filter(|d| d.slots.iter().any(|x| x.kind == GPU))?;
            Some((i, Board { placement: placements[i], drawing }))
        })
        .collect()
}

/// The size a graphics card is drawn, mm: its drawing, or a generic card's.
fn card_mm(s: &DeviceSnapshot) -> [f32; 2] {
    s.drawing.as_ref().map_or_else(|| generic::size_mm(s.info.kind, &s.zones), |d| d.size_mm)
}

/// The PCIe slot a graphics card is put in by hand: on the board with this id, the
/// slot with this name; `None` for the free one nearest to the card.
pub type SlotChoice<'a> = Option<(&'a str, &'a str)>;

/// Puts graphics card `id` in a PCIe x16 slot of a motherboard on the layout (see
/// [`candela_core::layout::sockets::in_slot`]): it lies along the slot at the
/// board's scale and is linked with the board, so moving the board takes it
/// along; the slot is kept with the card (`DeviceSettings::mount`), so it follows
/// the board's shape too. The board's placement, if still made up, is saved with it.
pub fn seat_gpu(cfg: &mut Config, snaps: &[DeviceSnapshot], id: &str, choice: SlotChoice) -> Result<(), String> {
    use candela_core::layout::sockets;
    let Some(me) = snaps.iter().position(|s| s.info.id == id) else {
        return Err("it isn't connected".into());
    };
    if snaps[me].info.kind != DeviceKind::Gpu {
        return Err("only a graphics card goes in a PCIe slot".into());
    }
    if !on_layout(cfg, &snaps[me]) {
        return Err("it isn't on the layout".into());
    }
    let placements = AppState::placements(cfg, snaps);
    let boards = pcie_boards(cfg, snaps, &placements);
    let list: Vec<sockets::Board> = boards.iter().map(|(_, b)| *b).collect();
    let slots = sockets::pcie_slots(&list);
    if slots.is_empty() {
        return Err("there is no motherboard with a PCIe slot on the layout".into());
    }
    let board_id = |s: &sockets::Socket| snaps[boards[s.board].0].info.id.as_str();
    // Slots other cards are in.
    let taken: Vec<bool> = slots
        .iter()
        .map(|s| {
            cfg.devices
                .iter()
                .any(|(other, d)| other != id && d.mount.as_ref().is_some_and(|m| m.board == board_id(s) && m.slot == s.name))
        })
        .collect();
    let chosen = match choice {
        Some((board, name)) => slots
            .iter()
            .position(|s| board_id(s) == board && s.name == name)
            .ok_or_else(|| format!("{board} has no PCIe slot {name} on the layout"))?,
        None => {
            let p = placements[me];
            let at = [p.x + p.w / 2.0, p.y + p.h / 2.0];
            (0..slots.len())
                .filter(|&k| !taken[k])
                .min_by(|&a, &b| {
                    let d = |k: usize| (slots[k].centre[0] - at[0]).hypot(slots[k].centre[1] - at[1]);
                    d(a).total_cmp(&d(b))
                })
                .ok_or("every PCIe slot on the layout has a card in it already")?
        }
    };
    let (bi, board) = boards[slots[chosen].board];
    let placement = sockets::in_slot(&board, &slots[chosen].name, card_mm(&snaps[me])).ok_or("the slot is gone")?;
    let bentry = cfg.devices.entry(snaps[bi].info.id.clone()).or_default();
    if bentry.placement.is_none() {
        bentry.placement = Some(placements[bi]);
        bentry.drawing_mm = placed_size(&snaps[bi]);
    }
    let link = bentry
        .link
        .get_or_insert_with(|| format!("slot-{}-{}", snaps[bi].index, std::process::id()))
        .clone();
    tracing::info!("{}: putting it in {}'s {} slot", snaps[me].said(), snaps[bi].said(), slots[chosen].name);
    let entry = cfg.devices.entry(id.to_string()).or_default();
    entry.placement = Some(placement);
    entry.drawing_mm = placed_size(&snaps[me]);
    entry.link = Some(link);
    entry.mount = Some(crate::config::SlotMount {
        board: snaps[bi].info.id.clone(),
        slot: slots[chosen].name.clone(),
    });
    Ok(())
}

/// Takes graphics card `id` out of its PCIe slot: it stays where it is, no longer
/// linked with the board. Returns whether it was in one.
pub fn release_gpu(cfg: &mut Config, id: &str) -> bool {
    let Some(entry) = cfg.devices.get_mut(id) else {
        return false;
    };
    if entry.mount.take().is_none() {
        return false;
    }
    entry.link = None;
    true
}

/// Puts every graphics card in a PCIe slot (`DeviceSettings::mount`) where that
/// slot is now: along it, as its board lies and with its board's shape. A card
/// whose slot is gone (the board has fewer slots now) takes the board's first free
/// one; a card whose board isn't on the layout stays where it is. Returns whether
/// anything changed.
pub fn follow_boards(cfg: &mut Config, snaps: &[DeviceSnapshot]) -> bool {
    use candela_core::layout::sockets;
    let mounted: Vec<(usize, crate::config::SlotMount)> = snaps
        .iter()
        .enumerate()
        .filter_map(|(i, s)| Some((i, cfg.devices.get(&s.info.id)?.mount.clone()?)))
        .filter(|(i, _)| on_layout(cfg, &snaps[*i]))
        .collect();
    if mounted.is_empty() {
        return false;
    }
    let placements = AppState::placements(cfg, snaps);
    let boards = pcie_boards(cfg, snaps, &placements);
    let mut changed = false;
    let mut used: Vec<(String, String)> = mounted.iter().map(|(_, m)| (m.board.clone(), m.slot.clone())).collect();
    for (i, mount) in mounted {
        let Some((_, board)) = boards.iter().find(|(b, _)| snaps[*b].info.id == mount.board) else {
            continue;
        };
        let names: Vec<&str> = board.drawing.slots.iter().filter(|s| s.kind == sockets::GPU).map(|s| s.name.as_str()).collect();
        let slot = if names.contains(&mount.slot.as_str()) {
            mount.slot.clone()
        } else {
            let Some(free) = names.iter().find(|n| !used.iter().any(|(b, s)| *b == mount.board && s == *n)) else {
                continue;
            };
            used.push((mount.board.clone(), free.to_string()));
            free.to_string()
        };
        let Some(p) = sockets::in_slot(board, &slot, card_mm(&snaps[i])) else {
            continue;
        };
        let entry = cfg.devices.entry(snaps[i].info.id.clone()).or_default();
        let close = |a: f32, b: f32| (a - b).abs() < 1e-3;
        let same = entry.placement.is_some_and(|q| {
            close(q.x, p.x) && close(q.y, p.y) && close(q.w, p.w) && close(q.h, p.h) && close(q.rotation, p.rotation) && q.mirror == p.mirror
        });
        if !same || slot != mount.slot {
            entry.placement = Some(p);
            entry.drawing_mm = placed_size(&snaps[i]);
            entry.mount = Some(crate::config::SlotMount { board: mount.board.clone(), slot });
            changed = true;
        }
    }
    changed
}

/// A board whose drawing was lying on its side when the layout was saved and is
/// upright now (see [`candela_core::products::asus::board::legacy_shift`]): its
/// placement before and after (with its drawing's size), and its link.
struct Turned {
    id: String,
    link: String,
    before: (Placement, [f32; 2]),
    after: (Placement, [f32; 2]),
    shift: candela_core::products::asus::board::LegacyShift,
}

/// Point `[x, y]` (mm) of a drawing `mm` big placed at `p`, on the canvas.
fn drawing_to_canvas(p: &Placement, mm: [f32; 2], [x, y]: [f32; 2]) -> [f32; 2] {
    let (sin, cos) = p.rotation.to_radians().sin_cos();
    let lx = x * p.w / mm[0] - p.w / 2.0;
    let lx = if p.mirror { -lx } else { lx };
    let ly = y * p.h / mm[1] - p.h / 2.0;
    [p.x + p.w / 2.0 + lx * cos - ly * sin, p.y + p.h / 2.0 + lx * sin + ly * cos]
}

/// Canvas point `c` in the millimetres of a drawing `mm` big placed at `p`.
fn canvas_to_drawing(p: &Placement, mm: [f32; 2], c: [f32; 2]) -> [f32; 2] {
    let (sin, cos) = p.rotation.to_radians().sin_cos();
    let (dx, dy) = (c[0] - p.x - p.w / 2.0, c[1] - p.y - p.h / 2.0);
    let lx = dx * cos + dy * sin;
    let ly = -dx * sin + dy * cos;
    let lx = if p.mirror { -lx } else { lx };
    [(lx + p.w / 2.0) * mm[0] / p.w, (ly + p.h / 2.0) * mm[1] / p.h]
}

/// What sat on a board drawn lying on its side (memory on its slots, a pump head
/// on its socket, a card in a slot, linked with the board) goes where those are on
/// the upright board, so a layout saved before keeps them in place. Cards in a
/// slot (`mount`) follow the board anyway. Returns whether anything moved.
fn carry_onto_turned_board(cfg: &mut Config, snaps: &[DeviceSnapshot], t: &Turned) -> bool {
    let (old_p, old_mm) = t.before;
    let (new_p, new_mm) = t.after;
    if old_p.w <= 0.0 || old_p.h <= 0.0 {
        return false;
    }
    let carry = |p: &Placement, by: [f32; 2]| -> Option<Placement> {
        let at = canvas_to_drawing(&old_p, old_mm, [p.x + p.w / 2.0, p.y + p.h / 2.0]);
        let on = (0.0..=t.shift.board_mm[0]).contains(&at[0]) && (0.0..=t.shift.board_mm[1]).contains(&at[1]);
        on.then(|| {
            let [cx, cy] = drawing_to_canvas(&new_p, new_mm, [at[0] + by[0], at[1] + by[1]]);
            Placement { x: cx - p.w / 2.0, y: cy - p.h / 2.0, ..*p }
        })
    };
    let kind = |id: &str| snaps.iter().find(|s| s.info.id == id).map(|s| s.info.kind);
    let mut moved = false;
    for (id, e) in cfg.devices.iter_mut().filter(|(id, _)| **id != t.id) {
        let by = match kind(id) {
            Some(DeviceKind::Memory) => Some(t.shift.dimm),
            Some(DeviceKind::Gpu) if e.mount.is_none() => Some(t.shift.pcie),
            _ => None,
        };
        if let (Some(by), Some(p), true) = (by, e.placement, e.link.as_deref() == Some(t.link.as_str()))
            && let Some(next) = carry(&p, by)
        {
            tracing::info!("{id}: on the board's slots as the board is drawn now");
            e.placement = Some(next);
            moved = true;
        }
        for part in e.parts.iter_mut().filter(|part| part.link.as_deref() == Some(t.link.as_str())) {
            if let Some(next) = carry(&part.placement, t.shift.socket) {
                part.placement = next;
                moved = true;
            }
        }
    }
    moved
}

/// A board's new shape (`DeviceSettings::board`, `None` for the default) is saved,
/// and its placement follows its drawing's new size at the scale it has on the
/// canvas (top left corner kept), so a Mini-ITX board isn't stretched to an ATX
/// one's rectangle. Pump heads on its socket go to where the socket is now;
/// graphics cards follow on the next rebuild ([`follow_boards`]).
/// `before` and `after` are the board's drawing sizes in the old and new shape.
pub fn reshape_board(cfg: &mut Config, id: &str, shape: Option<BoardShape>, before: [f32; 2], after: [f32; 2]) {
    let entry = cfg.devices.entry(id.to_string()).or_default();
    entry.board = shape.map(BoardShape::normalised).filter(|s| *s != BoardShape::default());
    if let Some(p) = entry.placement.as_mut()
        && before[0] > 0.0
        && before[1] > 0.0
    {
        let (w, h) = (p.w * after[0] / before[0], p.h * after[1] / before[1]);
        let fitted = Placement {
            w: w.clamp(candela_core::layout::MIN_SIZE, candela_core::layout::CANVAS_W),
            h: h.clamp(candela_core::layout::MIN_SIZE, candela_core::layout::CANVAS_H),
            ..*p
        };
        let (x, y) = keep_on_canvas(fitted.x, fitted.y, fitted.w, fitted.h, fitted.rotation);
        *p = Placement { x, y, ..fitted };
        entry.drawing_mm = Some(after);
    }
}

/// The size (mm) a device's placement is made for: that of its product drawing
/// (see [`true_shape`]), or of a motherboard's, which slots and headers are placed
/// by; `None` for other generic drawings.
pub fn placed_size(s: &DeviceSnapshot) -> Option<[f32; 2]> {
    true_shape(s).or_else(|| s.drawing.as_ref().filter(|_| is_board(s)).map(|d| d.size_mm))
}

fn is_board(s: &DeviceSnapshot) -> bool {
    s.info.kind == DeviceKind::Motherboard
}

/// The size of a device's product drawing (mm), or of a fan hub drawn as its fans
/// in rows; `None` without one (a generic drawing is shaped by the user, not by the
/// product).
fn true_shape(s: &DeviceSnapshot) -> Option<[f32; 2]> {
    // A fan hub drawn as its fans in rows is drawn at its fans' true size too.
    s.drawing
        .as_ref()
        .filter(|d| d.exact || d.product.id == candela_core::products::generic::FAN_ROWS_ID)
        .map(|d| d.size_mm)
}

/// The size (mm) of the zones a part holds whole, from the drawing: one zone's
/// area, or the box around a row's. `None` for a run of LEDs, or zones the device
/// doesn't have.
fn zones_size(dr: &candela_core::products::Drawing, part: &Part, zones: &[candela_core::ZoneInfo]) -> Option<[f32; 2]> {
    let whole = part.is_multi_zone() || part.leds(zones).is_some_and(|r| r.start == 0 && r.end == zones[usize::from(part.zone)].led_count);
    if !whole {
        return None;
    }
    let rects: Vec<[f32; 4]> = part
        .zone_range()
        .map(|z| dr.zones.get(z).map(|dz| dz.rect_mm))
        .collect::<Option<_>>()?;
    let (x0, y0) = rects.iter().fold((f32::INFINITY, f32::INFINITY), |(x, y), r| (x.min(r[0]), y.min(r[1])));
    let (x1, y1) = rects
        .iter()
        .fold((f32::NEG_INFINITY, f32::NEG_INFINITY), |(x, y), r| (x.max(r[0] + r[2]), y.max(r[1] + r[3])));
    (x1 > x0 && y1 > y0).then_some([x1 - x0, y1 - y0])
}

fn screen_controller(config: &Config, overrides: &Overrides) -> candela_screen::CaptureController {
    let settings = config.screen.capture_settings();
    if overrides.demo(config) && !candela_screen::native_supported() {
        candela_screen::CaptureController::with_source(
            settings,
            candela_screen::CaptureSource::TestPattern(candela_screen::TestPattern::demo()),
        )
    } else {
        candela_screen::CaptureController::new(settings)
    }
}
