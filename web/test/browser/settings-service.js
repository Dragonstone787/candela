// The pretend service of the Settings tests (settings.test.js) and the Audio
// page's (audio.test.js, its Effects windows' audio-effects.test.js and its
// Mixes tab's audio-mixes.test.js): the
// status, the settings kept and changed as the real service does (`PATCH
// /api/settings` merges its sections, JSON merge patch), and what each category,
// the Audio page and the Modules page ask for, answered as a Windows PC with
// nothing wrong would (the Audio page's programs, ChatMix, game profiles, a
// headset Candela runs and the microphones' test recording included). The Appearance category's themes come from
// appearance-service.js.
import { raw, reply } from './harness.js';

/**
 * A take as the service writes one: a WAV file of 16-bit samples, one channel
 * at 48 kHz, here two seconds of a 440 Hz tone at `level` (0…1).
 * @param {number} level
 */
export function toneWav(level) {
  const rate = 48000;
  const n = rate * 2;
  const buf = Buffer.alloc(44 + n * 2);
  buf.write('RIFF', 0); buf.writeUInt32LE(36 + n * 2, 4); buf.write('WAVE', 8);
  buf.write('fmt ', 12); buf.writeUInt32LE(16, 16); buf.writeUInt16LE(1, 20); buf.writeUInt16LE(1, 22);
  buf.writeUInt32LE(rate, 24); buf.writeUInt32LE(rate * 2, 28); buf.writeUInt16LE(2, 32); buf.writeUInt16LE(16, 34);
  buf.write('data', 36); buf.writeUInt32LE(n * 2, 40);
  for (let i = 0; i < n; i++) buf.writeInt16LE(Math.round(Math.sin((2 * Math.PI * 440 * i) / rate) * level * 32767), 44 + i * 2);
  return buf;
}
import { service as appearanceService } from './appearance-service.js';

/** GET /api/settings, as docs/develop/api/settings.md shows it. */
export const SETTINGS = {
  bind: '127.0.0.1:7733', tailscale: false, fps: 60, brightness: 1, profile_fade_ms: 400, demo: true, hid: true,
  experimental_drivers: false, openrgb: [{ host: '127.0.0.1', port: 6742, enabled: true }],
  sensors: {
    hwmon: true, nvml: true, gpu_counters: true, system: true, drives: true, network: true, pawnio_cpu: true, superio: true,
    hwinfo: true, lhm_url: null, wireview: true, wireview_port: null, asus_power: true,
  },
  games: {
    war_thunder: { enabled: true, url: 'http://127.0.0.1:8111', player_name: null, find_name_in_logs: false, game_logs: null },
    adapters: true, auto_profiles: [], chroma: { enabled: false, blocked: [] },
    logitech: { enabled: false }, corsair: { enabled: false }, steelseries: { enabled: false }, asus: { enabled: false }, lightfx: { enabled: false }, lighting: { order: ['razer', 'corsair', 'logitech', 'steelseries', 'asus', 'lightfx'] },
  },
  screen: { enabled: true, max_fps: 30 },
  startup: { open_window: false, delay_s: 0 },
  optional_modules: [],
  smbus: { pawnio_module_dir: null, sleep_mode: 'short_busy', trusted_ene_versions: [] },
  hold_in_games: false,
  developer: { debug_log: false, console: false },
  developer_status: { level_from_env: false, console_available: true, in_terminal: false, console_open: false, log_file: 'C:\\Users\\me\\AppData\\Local\\Candela\\candela.log' },
  updates: { check: true, auto_install: false, channel: 'stable' },
  effective: { bind: '127.0.0.1:7733', fps: 60, demo: true, hid: true, experimental_drivers: false, openrgb: [{ host: '127.0.0.1', port: 6742 }] },
  config_path: 'C:\\Users\\me\\AppData\\Roaming\\Candela\\config.json',
};

/** The sections `PATCH /api/settings` merges into; the rest it replaces. */
const MERGED = new Set(['sensors', 'games', 'screen', 'smbus', 'startup', 'updates', 'developer']);

/** RFC 7386: `patch` merged into `target`. @param {any} target @param {any} patch */
function merge(target, patch) {
  if (!patch || typeof patch !== 'object' || Array.isArray(patch)) return patch;
  const out = target && typeof target === 'object' && !Array.isArray(target) ? { ...target } : {};
  for (const [k, v] of Object.entries(patch)) {
    if (v === null) delete out[k];
    else out[k] = merge(out[k], v);
  }
  return out;
}

/**
 * The four bands every equaliser starts from, as the service writes them: a low
 * shelf, two peaks and a high shelf, at these gains (dB).
 * @param {[number, number][]} [at]  Each band's frequency and gain, flat at 120 Hz, 400 Hz, 3 kHz and 10 kHz without.
 */
const fourBands = (at = [[120, 0], [400, 0], [3000, 0], [10000, 0]]) => [
  { type: 'low_shelf', on: true, hz: at[0][0], gain_db: at[0][1], q: 0.71 },
  { type: 'peak', on: true, hz: at[1][0], gain_db: at[1][1], q: 1 },
  { type: 'peak', on: true, hz: at[2][0], gain_db: at[2][1], q: 1 },
  { type: 'high_shelf', on: true, hz: at[3][0], gain_db: at[3][1], q: 0.71 },
];

/** The microphone effects' Clean voice, as the service writes it. */
const CLEAN_VOICE = {
  input_gain: { on: true, db: 0, auto: true, target_db: -20 },
  low_cut: { on: true, hz: 80 },
  declick: { on: true, strength: 50 },
  noise: { mode: 'strong', reduction_db: 24, pause_db: 24, expand_db: 25 },
  gate: { on: false, mode: 'voice', threshold_db: -50, attack_ms: 2, hold_ms: 300, release_ms: 250, range_db: 10 },
  eq: { on: true, bands: fourBands() },
  compressor: { on: true, threshold_db: -20, ratio: 2.5, attack_ms: 10, release_ms: 150, knee_db: 6, makeup_db: 3 },
  limiter: { on: true, ceiling_db: -1 },
};

/** A microphone's presets' values, as the service sets them. */
const MICFX_PRESETS = /** @type {Record<string, any>} */ ({
  off: merge(CLEAN_VOICE, {
    input_gain: { on: false }, low_cut: { on: false }, declick: { on: false }, noise: { mode: 'off' }, gate: { on: false }, eq: { on: false },
    compressor: { on: false }, limiter: { on: false },
  }),
  clean_voice: CLEAN_VOICE,
  broadcast: merge(CLEAN_VOICE, {
    gate: { on: true, threshold_db: -55, attack_ms: 2, hold_ms: 300, release_ms: 200, range_db: 12 },
    eq: { bands: fourBands([[100, 2], [300, -2], [3500, 2], [10000, 1.5]]) },
    compressor: { threshold_db: -24, ratio: 3, attack_ms: 5, release_ms: 120, knee_db: 8, makeup_db: 5 },
  }),
});

/** An output's Flat: every stage off, its values ready. */
const FLAT = {
  pre_gain: { on: false, db: 0 },
  eq: { on: false, bands: fourBands() },
  compressor: { on: false, threshold_db: -20, ratio: 2.5, attack_ms: 10, release_ms: 150, knee_db: 6, makeup_db: 3 },
  limiter: { on: false, ceiling_db: -1 },
  gain: { on: false, db: 0 },
};

/** An output's presets' values, as the service sets them. */
const OUTPUT_PRESETS = /** @type {Record<string, any>} */ ({
  flat: FLAT,
  bass_boost: merge(FLAT, { eq: { on: true, bands: fourBands([[100, 6], [400, -1.5], [3000, 0], [10000, 0]]) }, limiter: { on: true } }),
  clear_voices: merge(FLAT, {
    eq: { on: true, bands: fourBands([[150, -4], [400, -2], [3000, 4], [10000, 1]]).map((b, i) => (i === 2 ? { ...b, q: 0.9 } : b)) },
    compressor: { on: true, threshold_db: -28, ratio: 3, attack_ms: 5, release_ms: 120, knee_db: 6, makeup_db: 4 },
    limiter: { on: true },
  }),
  night: merge(FLAT, { compressor: { on: true, threshold_db: -38, ratio: 4, attack_ms: 3, release_ms: 250, knee_db: 10, makeup_db: 10 }, limiter: { on: true } }),
});

/** Candela's audio plugin on a device it isn't on (`plugin` of a microphone or an output of `GET /api/micfx`). */
const MICFX_PLUGIN = {
  state: 'not_added', added: false, why: null, result: null, message: null, slot: null, processing: false, passthrough: false,
  bypassed: false, problem: null, format: null, rate: null, channels: null, latency_ms: null, blocks: 0, fallbacks: 0, noise: null,
  last_block_ms: null, outdated: false, offload: false, switched_off: false, input_peak_db: null, input_gain_db: null, clipping: false,
};

/** Every value's limits (`limits` of `GET /api/micfx`). */
const MICFX_LIMITS = {
  'input_gain.db': { min: -24, max: 36, step: 0.5, unit: 'dB' },
  'input_gain.target_db': { min: -36, max: -10, step: 1, unit: 'dB' },
  'declick.strength': { min: 0, max: 100, step: 1, unit: '%' },
  'noise.reduction_db': { min: 0, max: 60, step: 1, unit: 'dB' },
  'noise.pause_db': { min: 0, max: 60, step: 1, unit: 'dB' },
  'noise.expand_db': { min: 0, max: 40, step: 1, unit: 'dB' },
  'gate.threshold_db': { min: -80, max: 0, step: 1, unit: 'dB' },
  'gate.attack_ms': { min: 0.1, max: 50, step: 0.1, unit: 'ms' },
  'gate.hold_ms': { min: 0, max: 1000, step: 5, unit: 'ms' },
  'gate.release_ms': { min: 5, max: 2000, step: 5, unit: 'ms' },
  'gate.range_db': { min: 0, max: 80, step: 1, unit: 'dB' },
  'eq.hz': { min: 20, max: 20000, step: 1, unit: 'Hz' },
  'eq.gain_db': { min: -18, max: 18, step: 0.5, unit: 'dB' },
  'eq.q': { min: 0.1, max: 10, step: 0.01, unit: '' },
  'compressor.threshold_db': { min: -60, max: 0, step: 1, unit: 'dB' },
  'compressor.ratio': { min: 1, max: 20, step: 0.1, unit: ':1' },
  'compressor.attack_ms': { min: 0.1, max: 200, step: 0.1, unit: 'ms' },
  'compressor.release_ms': { min: 5, max: 2000, step: 5, unit: 'ms' },
  'compressor.knee_db': { min: 0, max: 24, step: 0.5, unit: 'dB' },
  'compressor.makeup_db': { min: 0, max: 24, step: 0.5, unit: 'dB' },
  'limiter.ceiling_db': { min: -24, max: 0, step: 0.1, unit: 'dB' },
};

/** An output's limits (`output_limits` of `GET /api/micfx`): the plugin's clamps for the gain and the bands. */
const MICFX_OUTPUT_LIMITS = {
  ...MICFX_LIMITS,
  'eq.gain_db': { min: -12, max: 12, step: 0.5, unit: 'dB' },
  'gain.db': { min: -30, max: 12, step: 0.5, unit: 'dB' },
  'pre_gain.db': { min: -30, max: 12, step: 0.5, unit: 'dB' },
};

/** The noise removal's strengths (`noise_strengths` of `GET /api/micfx`). */
const NOISE_STRENGTHS = [
  { id: 'off', name: 'Off', mode: 'off', reduction_db: null, pause_db: null },
  { id: 'low', name: 'Low', mode: 'strong', reduction_db: 12, pause_db: 12 },
  { id: 'medium', name: 'Medium', mode: 'strong', reduction_db: 24, pause_db: 24 },
  { id: 'high', name: 'High', mode: 'strong', reduction_db: 40, pause_db: 40 },
];

/** Which strength a microphone's noise settings are, as the service says it. @param {any} noise */
const strengthOf = (noise) => (noise?.mode === 'off' ? 'off'
  : NOISE_STRENGTHS.find((x) => x.mode === noise?.mode && x.reduction_db === noise?.reduction_db && x.pause_db === noise?.pause_db)?.id ?? 'custom');

/** The Candela device the headset's sound devices belong to (`linked`). */
const LINKED_HEADSET = { id: 'steelseries:2202:demo', name: 'Arctis Nova 7', kind: 'headset', battery: { percent: 80, charging: false }, by: 'usb_id' };

/** The audio modules of `GET /api/modules`, as the service lists them (modules.rs); installed while `optional_modules` has them. */
const AUDIO_MODULES = /** @type {Record<string, Record<string, any>>} */ ({
  wavelink: {
    id: 'wavelink', name: 'Wave Link', vendor: 'Elgato', kind: 'mic_effect', category: 'Audio',
    about: 'Re-arms the effects Elgato Wave Link 3 sometimes leaves dead after sign-in or waking. Its card is on the Audio page, under Inputs.',
  },
  micfx: {
    id: 'micfx', name: 'Audio effects', vendor: 'Candela', kind: 'mic_effect', category: 'Audio',
    about: 'Candela’s own effects for each microphone and each output, set up on each device’s page on the Audio page, under Devices. Experimental. Not supported on Linux yet.',
  },
});

/** What the sensors' lists offer (`GET /api/quick/sensors`). */
const CHOICES = [
  { name: 'cpu.temp', label: 'CPU', group: 'Common', unit: '°C', text: '54 °C' },
  { name: 'gpu.temp', label: 'GPU', group: 'Common', unit: '°C', text: '61 °C' },
  { name: 'coolant', label: 'Coolant', group: 'Common', unit: '°C', text: '31 °C' },
  { name: 'cpu.load', label: 'CPU load', group: 'Common', unit: '%', text: '12 %' },
];

/** The backups the service keeps (`GET /api/setup/backups`), newest first. */
const BACKUPS = [
  { name: 'Candela-setup-2026-12-20-140301-before-update.candela-setup', bytes: 2_400_000, made: '2026-12-20 14:03:01', made_s: 1_797_771_781, why: 'before_update', update_to: '0.1.20', candela: '0.1.19', secrets: true },
  { name: 'Candela-setup-2026-12-18-091500-by-hand.candela-setup', bytes: 2_310_000, made: '2026-12-18 09:15:00', made_s: 1_797_585_300, why: 'by_hand', candela: '0.1.19', secrets: true },
  { name: 'Candela-setup-2026-12-11-203012-before-import.candela-setup', bytes: 880_000, made: '2026-12-11 20:30:12', made_s: 1_797_021_012, why: 'before_import', candela: '0.1.18', secrets: true },
];

/** The name of the backup "Back up now" makes. */
export const BACKUP_NOW = 'Candela-setup-2026-12-20-150000-by-hand.candela-setup';

/** What a setup file holds, part by part, as `POST /api/setup/import/read` answers (setup.rs). */
export const SETUP_READ = {
  kind: 'candela-setup', format: 1, candela: '0.1.19', made: '2026-12-19 22:10:04', made_s: 1_797_714_604, pc: 'OLD-PC', why: 'export',
  update_to: null, secrets: false, secrets_left_out: ['the pairing code other computers use', 'the GitHub token for updates'], migrated_from: null, bytes: 1_920_000,
  parts: [
    { id: 'profiles', holds: [{ kind: 'profile', count: 3, names: ['Default', 'Movie', 'Night'] }, { kind: 'auto_rule', count: 1, names: ['Night'] }],
      here: [{ kind: 'profile', count: 2, names: ['Default', 'Movie'] }], same: false, bytes: 40_000,
      absent: [{ kind: 'device', id: 'corsair-commander-pro:1b1c:0c10', name: 'Commander Pro' }], refused: null, later: false },
    { id: 'lighting', holds: [{ kind: 'look', count: 2 }], here: [{ kind: 'look', count: 2 }], same: true, bytes: 3_000, absent: [], refused: null, later: false },
    { id: 'devices', holds: [{ kind: 'device', count: 4 }], here: [{ kind: 'device', count: 3 }], same: false, bytes: 9_000, absent: [], refused: null, later: false },
    { id: 'fans', holds: [{ kind: 'curve', count: 2, names: ['Quiet', 'Quiet'] }], here: [], same: false, bytes: 2_000, absent: [],
      refused: 'two fan curves have the id "c1"', later: false },
    { id: 'sensors', holds: [{ kind: 'alert', count: 1, names: ['Pump stalled'] }], here: [{ kind: 'alert', count: 1, names: ['Pump stalled'] }], same: true, bytes: 1_000, absent: [], refused: null, later: false },
    { id: 'screens', holds: [{ kind: 'picture', count: 3 }], here: [], same: false, bytes: 1_800_000, absent: [],
      left_out: [{ what: 'the picture Holiday', why: 'it is larger than 16 MB', part: 'screens', file: 'pictures/p4.png' }], refused: null, later: false },
    { id: 'audio', holds: [], here: [], same: true, bytes: 500, absent: [], refused: null, later: false },
    { id: 'games', holds: [], here: [], same: true, bytes: 300, absent: [], refused: null, later: false },
    { id: 'gpu', holds: [], here: [], same: true, bytes: 200, absent: [], refused: null, later: false },
    { id: 'appearance', holds: [{ kind: 'theme', count: 1, names: ['Ember'] }], here: [], same: false, bytes: 6_000, absent: [], refused: null, later: false },
    { id: 'osd', holds: [], here: [], same: true, bytes: 400, absent: [], refused: null, later: false },
    { id: 'connections', holds: [{ kind: 'network_light', count: 1, names: ['Shapes'] }], here: [], same: false, bytes: 700, absent: [],
      pair_again: ['Shapes'], refused: null, later: false },
    { id: 'settings', holds: [], here: [], same: false, bytes: 900, absent: [], refused: null, later: true },
  ],
};

/**
 * The graphics cards as `GET /api/sensors` lists them (its other parts and
 * readings left out): two RTX 3090, one in PCIEX16_1, the other at 02:00.0
 * renamed "Bottom card".
 */
const GPUS = [
  { key: 'gpu:pci-1-0-0', name: 'NVIDIA GeForce RTX 3090', kind: 'graphics_card', pci: '01:00.0', slot: 'PCIEX16_1', place: 'PCIEX16_1', groups: [], figures: [], sources: ['NVML'], readings: 0 },
  { key: 'gpu:pci-2-0-0', name: 'Bottom card', auto_name: 'NVIDIA GeForce RTX 3090', kind: 'graphics_card', pci: '02:00.0', place: '02:00.0', groups: [], figures: [], sources: ['NVML'], readings: 0 },
];

/**
 * `GET /api/pairing` for the settings and the PC's `state.pairing`, as docs/develop/api/settings.md
 * shows it.
 * @param {{ settings: Record<string, any>, pairing: Record<string, any> }} state
 */
function pairingAnswer({ settings, pairing: { code, bind, tailscale: { installed, connected, error } } }) {
  const on = !!settings.tailscale;
  const lan = !bind.startsWith('127.');
  const covered = bind.startsWith('0.0.0.0');
  const open = on && connected && !error;
  return {
    code, reachable: lan || open, lan, bind, link: `/?pair=${code}`,
    tailscale: {
      installed, on, connected,
      state: !on ? 'off' : !connected ? 'not_connected' : covered ? 'covered' : error ? 'failed' : 'listening',
      address: open ? TAILSCALE : null, bind: open ? `${TAILSCALE}:7733` : null, error: on && connected ? error : null,
    },
  };
}

/** The pretended PC's address in its Tailscale network. */
export const TAILSCALE = '100.101.102.103';

/**
 * @param {{ here?: boolean, settings?: Record<string, unknown>, platform?: string, gpus?: number }} [o]
 *   here: false is another computer, which the service refuses this PC's routes.
 *   gpus: how many graphics cards the sensors have (two by default).
 */
export function service({ here = true, settings = {}, platform = 'windows', gpus = 2 } = {}) {
  const { api: look, state: lookState } = appearanceService({ here });
  const state = {
    settings: /** @type {Record<string, any>} */ ({ ...structuredClone(SETTINGS), ...structuredClone(settings) }),
    mqtt: /** @type {Record<string, any>} */ ({
      enabled: false, host: '', port: 1883, username: '', password_set: false, tls: false, ca_file: '',
      discovery_prefix: 'homeassistant', node_id: 'gaming-pc', name: '', default_name: 'GAMING-PC',
      control: { lighting: true, cooling: false }, sensors: ['cpu.temp', 'gpu.temp'], default_sensors: ['cpu.temp', 'gpu.temp'],
      interval_s: 10, status: { state: 'off' },
    }),
    audio: /** @type {Record<string, any>} */ ({
      settings: { enabled: true, auto_gain: true, layer_inputs: false, now_playing: true, sources: [{ kind: 'output', id: null }] },
      capture: { state: 'idle' }, media: { state: 'none' },
    }),
    tray: /** @type {Record<string, any>} */ ({ tooltip: true, sensors: [], defaults: ['cpu.temp', 'gpu.temp', 'coolant'], icon: null, lines: ['CPU 54 °C', 'GPU 61 °C'] }),
    hotkeys: /** @type {Record<string, any>} */ ({
      supported: true, note: true, display: { key: 'Ctrl+Shift+O', sign: null, on: true, state: 'works' },
      hotkeys: [{ id: 'k1', key: 'Ctrl+Alt+P', sign: null, do: { action: 'profile_next' }, name: 'Next profile', what: null, on: true, state: 'works', types: [], last: null }],
    }),
    idle: /** @type {Record<string, any>} */ ({ supported: true, screen_off: { action: 'off' }, locked: { action: 'keep' }, screens: true, state: 'active' }),
    // Where other devices reach the PC (`GET /api/pairing`): `bind`, open to the
    // local network, and Tailscale, not installed unless a test says so.
    pairing: /** @type {Record<string, any>} */ ({
      code: '482913', bind: '192.168.1.20:7733',
      tailscale: { installed: false, connected: false, error: null },
    }),
    // The whole setup (`/api/setup/*`): three backups; what each export asked for
    // and each import or restore applied, for the tests to look at.
    setup: /** @type {Record<string, any>} */ ({ backups: structuredClone(BACKUPS), exports: [], applied: [] }),
    /** The profile files imported (`POST /api/profiles/import`). @type {any[]} */
    imports: [],
    // Elgato Wave Link where it can't run, as the service answers there; a test
    // sets it running (`supported`, `installed`, its channels and inputs).
    wavelink: /** @type {Record<string, any>} */ ({
      supported: false, installed: false, state: 'off', message: null, version: null, seen: false, auto_rearm: true, excluded: [],
      channels: [], inputs: [], mixes: [], busy: null, window: null, retry_in_s: null, last: null,
    }),
    // Candela's audio effects, installed while `optional_modules` has `micfx` (as
    // the service has it): every sound device listed, a Wave:3 with Clean voice
    // and the speakers with Flat, their effects off and Candela's audio plugin
    // not on them yet (Windows). A test makes it the demo's (`host.demo`).
    micfx: /** @type {Record<string, any>} */ ({
      host: { available: true, why: null, busy: false, outputs: true, outputs_why: null, demo: false, status: null },
      microphones: [
        {
          id: 'wave3', name: 'Microphone (Wave:3)', connected: true, default: true, enabled: false, settings: structuredClone(CLEAN_VOICE), preset: 'clean_voice',
          plugin: { ...MICFX_PLUGIN },
        },
        {
          id: 'mic', name: 'Microphone', connected: true, default: false, enabled: false, settings: structuredClone(CLEAN_VOICE), preset: 'clean_voice',
          plugin: { ...MICFX_PLUGIN },
        },
      ],
      outputs: [
        {
          id: 'spk', name: 'Speakers', connected: true, default: true, enabled: false, settings: structuredClone(FLAT), preset: 'flat',
          plugin: { ...MICFX_PLUGIN },
        },
        {
          id: 'headset', name: 'Headset Earphone', connected: true, default: false, enabled: false, settings: structuredClone(FLAT), preset: 'flat',
          plugin: { ...MICFX_PLUGIN },
        },
      ],
      devices_error: null,
      presets: [{ id: 'off', name: 'Off' }, { id: 'clean_voice', name: 'Clean voice' }, { id: 'broadcast', name: 'Broadcast' }],
      output_presets: [{ id: 'flat', name: 'Flat' }, { id: 'bass_boost', name: 'Bass boost' }, { id: 'clear_voices', name: 'Clear voices' }, { id: 'night', name: 'Night' }],
      limits: MICFX_LIMITS,
      output_limits: MICFX_OUTPUT_LIMITS,
      low_cut_hz: [80, 120],
      max_bands: 10,
      noise_strengths: NOISE_STRENGTHS,
    }),
    // The sound devices (`GET /api/audio/devices`): the speakers and a headset
    // (an Arctis Nova 7 Candela runs, `linked`), the Wave:3 and the PC's own
    // microphone, with their levels.
    /** The questions `GET /api/audio/devices` was asked: which microphones it measures. @type {string[]} */
    devicesAsked: [],
    devices: /** @type {Record<string, any>} */ ({
      supported: true, app_capture: true,
      outputs: [{ id: 'spk', name: 'Speakers', default: true, linked: null }, { id: 'headset', name: 'Headset Earphone', default: false, linked: LINKED_HEADSET }],
      inputs: [{ id: 'wave3', name: 'Microphone (Wave:3)', default: true, linked: null }, { id: 'mic', name: 'Microphone', default: false, linked: null }],
      apps: [{ exe: 'spotify.exe', name: 'Spotify', playing: true }],
      levels: { 'output:spk': 0.5, 'output:headset': 0, 'app:spotify.exe': 0.4 },
    }),
    // What the next jobs of the audio plugin answer, in turn: the job's result,
    // its words and the plugin on the device after it. Without one: done.
    micfxJobs: /** @type {{ result: string, message?: string, plugin: Record<string, any> }[]} */ ([]),
    // How long a job of the plugin takes (ms), as the demo's take a moment.
    jobMs: 0,
    // Audio mixes (`/api/mixes`), with the Audio effects module: the stream mix
    // goes out of the Wave:3, no channels yet, and the demo's programs with sound
    // open (Discord records the Wave:3, so it can't join). The stream mix is
    // added once Candela's audio plugin runs on the Wave:3 (`micfx`).
    mixes: /** @type {Record<string, any>} */ ({
      backend: 'windows', app_capture: true, app_capture_why: null, build: 26100,
      microphone: 'wave3',
      channels: /** @type {Record<string, any>[]} */ ([]),
      programs: [
        { exe: 'aces.exe', name: 'War Thunder', playing: true, records_microphone: false },
        { exe: 'spotify.exe', name: 'Spotify', playing: true, records_microphone: false },
        { exe: 'firefox.exe', name: 'Firefox', playing: false, records_microphone: false },
        { exe: 'discord.exe', name: 'Discord', playing: true, records_microphone: true },
      ],
      // Each program's Windows level now, its monitor level once it is a channel.
      sessions: /** @type {Record<string, number>} */ ({ 'aces.exe': 0.8, 'spotify.exe': 0.5, 'firefox.exe': 1 }),
      levels: /** @type {{ channels: Record<string, number>, mix: number }} */ ({ channels: {}, mix: 0 }),
      // Where the stream mix goes out of, and the virtual cables found (none:
      // VB-CABLE isn't installed until a test puts it in).
      output: 'microphone',
      cable: /** @type {Record<string, any> | null} */ (null),
      cables: /** @type {Record<string, any>[]} */ ([]),
    }),
    // Programs (`/api/audio/apps`): those with sound open, each with its own
    // level, then OBS, which isn't running but has an output kept. `apps: false`
    // is a service without them (404).
    apps: /** @type {Record<string, any> | false} */ ({
      supported: true, backend: 'windows', error: null,
      programs: [
        { exe: 'aces.exe', name: 'War Thunder', running: true, playing: true, volume: 0.8, muted: false, plays_on: ['spk'], output: null, output_name: null, tag: 'game' },
        { exe: 'spotify.exe', name: 'Spotify', running: true, playing: true, volume: 0.5, muted: false, plays_on: ['spk'], output: null, output_name: null, tag: 'music' },
        { exe: 'discord.exe', name: 'Discord', running: true, playing: true, volume: 1, muted: false, plays_on: ['spk'], output: null, output_name: null, tag: 'chat' },
        { exe: 'firefox.exe', name: 'Firefox', running: true, playing: false, volume: 1, muted: false, plays_on: [], output: null, output_name: null, tag: null },
        { exe: 'obs64.exe', name: 'obs64.exe', running: false, playing: false, volume: null, muted: null, plays_on: [], output: 'headset', output_name: 'Headset Earphone', tag: null },
      ],
    }),
    // ChatMix (`/api/audio/chatmix`): off, the slider at 0, the headset's dial
    // found (it reads -20) and used once it moves (`dialMoved`).
    chatmix: /** @type {Record<string, any>} */ ({ enabled: false, setting: 0, dial: true, found: { device: LINKED_HEADSET.id, name: 'Arctis Nova 7', value: -20 }, dialMoved: false, problems: [],
      quiet_music: { supported: true, enabled: false, level: 30, active: false, talking: false } }),
    // Game profiles (`/api/audio/game-profiles`): off, War Thunder's row, no
    // Everything else; War Thunder in front.
    profiles: /** @type {Record<string, any>} */ ({
      enabled: false,
      rows: [{ program: 'aces.exe', name: 'War Thunder', headphones: 'bass_boost', microphone: 'broadcast', chatmix: -40, output: 'headset' }],
      everything_else: null, in_front: 'aces.exe', how: 'foreground',
    }),
    // The test recording (`/api/micfx/test-recording`): none yet. A recording
    // is answered as begun, and is ready (or played) at the next ask.
    recording: /** @type {Record<string, any>} */ ({
      available: true, why: null, state: 'idle', microphone: null, phase: null, playing: null, seconds: 5, compare: false,
      elapsed_ms: null, takes: [], error: null, expires_in_ms: null,
    }),
    // Who records from each microphone (`/api/micfx/listeners`), by its id:
    // nobody yet.
    listeners: /** @type {Record<string, any>} */ ({}),
    // Set up by measuring (`/api/micfx/measure`): nothing measured. A
    // measurement is answered as begun (quiet), is at its voice at the next ask
    // and done at the one after, with `measureResult`.
    measure: /** @type {Record<string, any>} */ ({
      available: true, why: null, state: 'idle', microphone: null, bypass: false, elapsed_ms: null, phase_ms: null,
      quiet_ms: 4000, voice_ms: 6000, result: null, problem: null, error: null,
    }),
    measureResult: /** @type {Record<string, any>} */ ({
      levels: { room_db: -56.2, voice_db: -33.1, voice_peak_db: -27, max_peak_db: -24, voice_seconds: 3.6, clipped: 0 },
      advice: { distance_db: 23.1, too_far: false, gain_change_db: 15, gain_to_db: 15, gain_short_db: 0, noise_strength: 'medium', target_db: -20, gate_on: true, gate_threshold_db: -34 },
      gain: { place: 'windows', name: null, now_db: 0, min_db: -10, max_db: 30 },
      apply: { settings: { input_gain: { on: true, auto: true, target_db: -20 }, gate: { on: false } }, noise_strength: 'medium', microphone_gain_db: 15 },
    }),
    // Each microphone's own gain, as `microphone_gain_db` set it.
    micGain: /** @type {Record<string, number>} */ ({}),
  };
  /** `GET /api/micfx`: no devices without the module. */
  const micfx = () => {
    const installed = Array.isArray(state.settings.optional_modules) && state.settings.optional_modules.includes('micfx');
    const mics = state.micfx.microphones.map((/** @type {any} */ m) => ({ ...m, profile_preset: m.profile_preset ?? null, noise_strength: strengthOf(m.settings.noise) }));
    const outs = state.micfx.outputs.map((/** @type {any} */ o) => ({ ...o, profile_preset: o.profile_preset ?? null }));
    return { ...state.micfx, installed, microphones: installed ? mics : [], outputs: installed ? outs : [] };
  };
  /** The device a change or a job is for: `microphone` or `output`, and its kind. @param {Record<string, any>} body */
  const deviceIn = (body) => {
    const output = typeof body.output === 'string';
    const list = output ? state.micfx.outputs : state.micfx.microphones;
    return { output, d: list.find((/** @type {any} */ x) => x.id === (output ? body.output : body.microphone)) };
  };
  /** This PC's routes refuse another computer, as the service does. @param {() => unknown} fn */
  const local = (fn) => () => (here ? fn() : reply(403, { error: 'only from the PC Candela runs on' }));
  /** An audio module as `GET /api/modules` lists it. @param {string} id */
  const audioModule = (id) => ({
    ...AUDIO_MODULES[id], built_in: true, installed: state.settings.optional_modules.includes(id),
    devices: [], connected: [], found: 0, adds: [], components: 0, rules: [],
  });
  const micfxOn = () => state.settings.optional_modules.includes('micfx');
  /** A microphone's name as the sound devices list it, or ''. @param {string} id */
  const inputName = (id) => state.devices.inputs.find((/** @type {any} */ d) => d.id === id)?.name ?? '';
  /** A channel's id from its name, as candela-audio's `channel_id` makes it. @param {string} name */
  const channelId = (name) => {
    const base = name.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-+|-+$/g, '').slice(0, 24).replace(/-+$/, '') || 'channel';
    const taken = state.mixes.channels.map((/** @type {any} */ c) => c.id);
    if (!taken.includes(base)) return base;
    let n = 2;
    while (taken.includes(`${base}-${n}`)) n += 1;
    return `${base}-${n}`;
  };
  /** ChatMix's shares at a value. @param {number} v */
  const shares = (v) => ({ game: v > 0 ? 1 - v / 100 : 1, chat: v < 0 ? 1 + v / 100 : 1 });
  /** A program's key as game profiles name it. @param {string} p */
  const key = (p) => p.toLowerCase().replace(/\.exe$/, '');
  /** The row of the game profiles that applies now, as `active` names it. */
  const activeProfile = () => {
    const g = state.profiles;
    if (!g.enabled) return null;
    const row = g.rows.find((/** @type {any} */ r) => g.in_front && key(r.program) === key(g.in_front));
    if (row) return key(row.program);
    return g.everything_else ? '*' : null;
  };
  /** The row that applies now. */
  const profileRow = () => {
    const a = activeProfile();
    return a === null ? null : a === '*' ? state.profiles.everything_else : state.profiles.rows.find((/** @type {any} */ r) => key(r.program) === a);
  };
  /** ChatMix's value now and where it comes from. */
  const chatmixNow = () => {
    const c = state.chatmix;
    const row = profileRow();
    if (row && typeof row.chatmix === 'number') return { value: row.chatmix, source: 'game_profile' };
    if (c.dial && c.found && c.dialMoved) return { value: c.found.value, source: 'dial' };
    return { value: c.setting, source: 'setting' };
  };
  /** A program's channel of the stream mix, if it is one. @param {string} exe */
  const inMix = (exe) => state.mixes.channels.some((/** @type {any} */ c) => c.source.kind === 'app' && c.source.exe === exe);
  /** A program as `GET /api/audio/apps` lists it. @param {any} p */
  const appView = (p) => {
    const { value } = chatmixNow();
    const share = p.tag === 'game' ? shares(value).game : p.tag === 'chat' ? shares(value).chat : 1;
    const cm = inMix(p.exe) ? 'in_mix' : !state.chatmix.enabled || !p.tag ? 'off' : share < 1 ? 'turned_down' : 'own_level';
    const out = state.devices.outputs.find((/** @type {any} */ d) => d.id === p.output);
    return {
      ...p, heard: p.volume === null ? null : p.volume * (cm === 'turned_down' ? share : 1),
      output_name: p.output ? out?.name ?? p.output_name : null, output_connected: p.output ? !!out : null,
      chatmix: { state: cm, share },
    };
  };
  const appsOff = () => reply(404, {});
  /** `GET /api/audio/apps`. */
  const apps = () => (state.apps === false ? appsOff() : !here ? reply(403, { error: 'only from the PC Candela runs on' }) : {
    supported: state.apps.supported, backend: state.apps.backend, error: state.apps.error,
    outputs: state.devices.outputs, inputs: state.devices.inputs,
    programs: state.apps.programs.map(appView),
  });
  /** `GET /api/audio/chatmix`. */
  const chatmix = () => {
    const c = state.chatmix;
    const { value, source } = chatmixNow();
    const sh = shares(value);
    const programs = state.apps ? state.apps.programs.filter((/** @type {any} */ p) => p.tag).map((/** @type {any} */ p) => {
      const v = appView(p);
      return { exe: p.exe, tag: p.tag, state: v.chatmix.state, share: v.chatmix.share };
    }) : [];
    return {
      enabled: c.enabled, value, setting: c.setting, source, game: sh.game, chat: sh.chat,
      dial: { use: c.dial, found: c.found }, programs, turned_down: programs.filter((p) => p.state === 'turned_down').map((p) => p.exe), problems: c.problems, quiet_music: c.quiet_music,
    };
  };
  /** `GET /api/audio/game-profiles`. */
  const profiles = () => ({
    enabled: state.profiles.enabled, rows: state.profiles.rows, everything_else: state.profiles.everything_else,
    active: activeProfile(), in_front: state.profiles.in_front, how: state.profiles.how, effects: micfxOn(),
    presets: {
      headphones: state.micfx.output_presets,
      microphone: state.micfx.presets,
    },
    problems: state.chatmix.problems,
  });
  /** This PC's routes of the programs: 404 from a service without them, 403 from another computer. @param {(o: { body: Record<string, any> }) => unknown} fn */
  const appsChange = (fn) => (/** @type {{ body: Record<string, any> }} */ o) => (state.apps === false ? appsOff() : !here ? reply(403, { error: 'only from the PC Candela runs on' }) : fn(o));
  /** `PATCH /api/audio/apps/<exe>` for each program listed, and one more (`vlc.exe`). */
  const appRoutes = () => {
    /** @type {Record<string, unknown>} */
    const routes = {};
    const names = [...(state.apps ? state.apps.programs.map((/** @type {any} */ p) => p.exe) : []), 'vlc.exe'];
    for (const exe of names) {
      routes[`PATCH /api/audio/apps/${exe}`] = appsChange(({ body }) => {
        const list = state.apps.programs;
        let p = list.find((/** @type {any} */ x) => x.exe === exe);
        for (const k of Object.keys(body)) if (!['output', 'tag', 'volume', 'muted'].includes(k)) return reply(400, { error: `unknown program setting "${k}"` });
        if ('output' in body && body.output !== null && !state.devices.outputs.some((/** @type {any} */ d) => d.id === body.output)) return reply(400, { error: 'no such output' });
        if ('tag' in body && ![null, 'game', 'chat', 'music'].includes(body.tag)) return reply(400, { error: 'apps.tag must be "game", "chat", "music" or null' });
        if (('volume' in body || 'muted' in body) && !p?.running) return reply(409, { error: `${exe} has no sound open` });
        if (!p) { p = { exe, name: exe, running: false, playing: false, volume: null, muted: null, plays_on: [], output: null, output_name: null, tag: null }; list.push(p); }
        if ('output' in body) { p.output = body.output; p.output_name = state.devices.outputs.find((/** @type {any} */ d) => d.id === body.output)?.name ?? null; if (p.running) p.plays_on = [body.output ?? 'spk']; }
        if ('tag' in body) p.tag = body.tag;
        if ('volume' in body) p.volume = body.volume;
        if ('muted' in body) p.muted = body.muted;
        return { ok: true, program: appView(p) };
      });
    }
    return routes;
  };
  /** Ends what the test recording does: a recording or a playback is over at the next ask. */
  const recordingNow = () => {
    const r = state.recording;
    if (r.state === 'recording') {
      const take = (/** @type {string} */ id, /** @type {string} */ name, /** @type {number} */ peak) => ({ id, name, seconds: 5, rate: 48000, peak_db: peak,
        url: `/api/micfx/test-recording/${id}.wav?recording=${r.number}` });
      Object.assign(r, { state: 'ready', phase: null, elapsed_ms: null, expires_in_ms: 600000, made_at: Date.now(),
        takes: r.compare ? [take('effects', 'With effects', -11.8), take('effects_off', 'Effects off', -9.2)] : [take('effects', 'With effects', -11.8)] });
      return { ...r, state: 'recording', phase: r.compare ? 'effects_off' : 'effects', elapsed_ms: 2400, takes: [] };
    }
    // The takes expire ten minutes after they were made, as the service's.
    const left = typeof r.made_at === 'number' ? { expires_in_ms: Math.max(0, 600000 - (Date.now() - r.made_at)) } : {};
    if (r.state === 'playing') {
      const was = { ...r, ...left };
      Object.assign(r, { state: 'ready', playing: null });
      return was;
    }
    return { ...r, ...left };
  };
  const recordingChange = (/** @type {(o: { body: Record<string, any> }) => unknown} */ fn) => (/** @type {{ body: Record<string, any> }} */ o) => (!here ? reply(403, { error: 'only from the PC Candela runs on' })
    : !micfxOn() ? reply(404, { error: 'the Audio effects module is off (Modules page)' }) : fn(o));

  /** `GET /api/mixes` and every change's answer, as candela-daemon's mixes.rs makes it. */
  const mixes = () => {
    const m = state.mixes;
    const mic = inputName(m.microphone) || 'the microphone';
    const plugin = state.micfx.microphones.find((/** @type {any} */ d) => d.id === m.microphone)?.plugin;
    const running = micfxOn() && plugin?.state === 'running';
    const cable = m.output === 'cable' ? m.cable : null;
    const [st, text] = cable ? (m.cables.some((/** @type {any} */ c) => c.id === cable.id)
      ? ['cable', `Stream mix plays into ${cable.name}: programs record it from ${cable.recording.name}.`]
      : ['no_cable', `${cable.name} isn't there: install it from VB-Audio's page (Modules › Virtual cable), or let the stream mix go out of the microphone.`])
      : !m.microphone ? ['no_microphone', 'Choose the microphone the stream mix goes out of.']
      : !running ? ['no_plugin', `Candela's audio plugin isn't on ${mic}: add it on ${mic}'s page (Audio › Devices), then the stream mix is added to it.`]
        : !m.channels.length ? ['no_channels', `Add a channel: its sound goes into the stream mix of ${mic}.`]
          : ['added', `Stream mix is added to ${mic}.`];
    const recorders = m.programs.filter((/** @type {any} */ p) => p.records_microphone).map((/** @type {any} */ p) => p.exe);
    const device = (/** @type {any} */ d) => ({ id: d.id, name: d.name, default: d.default });
    return {
      installed: micfxOn(), backend: m.backend, app_capture: m.app_capture, app_capture_why: m.app_capture_why, build: m.build,
      microphone: m.microphone ? { id: m.microphone, name: inputName(m.microphone), connected: !!inputName(m.microphone) } : null,
      channels: m.channels.map((/** @type {any} */ c) => {
        const held = c.source.kind === 'app' && recorders.includes(c.source.exe);
        return {
          ...c, kind: c.source.kind, monitor: c.source.kind === 'app' ? c.monitor : null,
          state: held ? 'held_back' : 'running',
          why: held ? `${c.name} records ${mic}, so it stays out of the stream mix: everyone it sends your voice to would hear themselves back` : null,
        };
      }),
      stream_mix: { state: st, text },
      output: m.output,
      cable: m.cable ? { ...m.cable, connected: m.cables.some((/** @type {any} */ c) => c.id === m.cable.id) } : null,
      cables: m.cables, cables_offered: true,
      plugin: running && !cable ? plugin : null, problem: null,
      inputs: state.devices.inputs.map(device), outputs: state.devices.outputs.map(device), devices_error: null,
      max_channels: 16, max_name: 64,
    };
  };
  /** The routes but GET refuse another computer, and everything without the module. @param {(o: { body: Record<string, any> }) => unknown} fn */
  const mixesChange = (fn) => (/** @type {{ body: Record<string, any> }} */ o) => (!here ? reply(403, { error: 'only from the PC Candela runs on' })
    : !micfxOn() ? reply(404, { error: 'audio mixes come with the Audio effects module, which is off (Modules page)' }) : fn(o));
  /** `PATCH` and `DELETE /api/mixes/channels/<id>` for each channel the programs and devices can make. */
  const channelRoutes = () => {
    /** @type {Record<string, unknown>} */
    const routes = {};
    const names = [...state.mixes.programs.map((/** @type {any} */ p) => p.name), ...state.devices.outputs.map((/** @type {any} */ d) => d.name), ...state.devices.inputs.map((/** @type {any} */ d) => d.name)];
    for (const id of names.map((n) => n.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-+|-+$/g, ''))) {
      const find = () => state.mixes.channels.find((/** @type {any} */ c) => c.id === id);
      routes[`PATCH /api/mixes/channels/${id}`] = mixesChange(({ body }) => {
        const c = find();
        if (!c) return reply(404, { error: `no audio mixes channel "${id}"` });
        if (body.monitor && c.source.kind !== 'app') return reply(400, { error: `${c.name} has no monitor level: only a program's channel has one (its Windows level)` });
        for (const k of /** @type {const} */ (['stream', 'monitor'])) if (body[k]) c[k] = { ...c[k], ...body[k] };
        if (typeof body.name === 'string') c.name = body.name;
        return mixes();
      });
      routes[`DELETE /api/mixes/channels/${id}`] = mixesChange(() => {
        if (!find()) return reply(404, { error: `no audio mixes channel "${id}"` });
        state.mixes.channels = state.mixes.channels.filter((/** @type {any} */ c) => c.id !== id);
        return mixes();
      });
    }
    return routes;
  };
  /** @type {Record<string, unknown>} */
  /** An import or a restore applied `parts`, after a backup (`why`), as setup.rs answers. @param {string} why @param {string[]} parts */
  const setupApplied = (why, parts) => {
    state.setup.applied.push({ why, parts });
    const backup = { ...BACKUPS[1], name: `Candela-setup-2026-12-20-150500-${why.replace('_', '-')}.candela-setup`, why, made: '2026-12-20 15:05:00', made_s: 1_797_775_500 };
    state.setup.backups.unshift(backup);
    const refused = parts.includes('fans') ? { fans: 'two fan curves have the id "c1"' } : {};
    return { ok: true, result: { backup, applied: parts.filter((p) => p !== 'fans'), refused, skipped: [], later: parts.includes('settings') ? ['settings'] : [], notes: [] } };
  };
  /** Each backup's routes: download, read, restore and delete. */
  const backupRoutes = () => {
    /** @type {Record<string, any>} */
    const routes = {};
    for (const name of [...BACKUPS.map((b) => b.name), BACKUP_NOW]) {
      const there = () => state.setup.backups.some((/** @type {any} */ b) => b.name === name);
      routes[`GET /api/setup/backups/${name}`] = local(() => (there() ? raw('application/zip', new TextEncoder().encode('PK')) : reply(404, { error: `no backup ${name}` })));
      routes[`GET /api/setup/backups/${name}/read`] = local(() => (there() ? { ...structuredClone(SETUP_READ), pc: 'GAMING-PC', secrets: true, secrets_left_out: [], why: 'by_hand' } : reply(404, { error: `no backup ${name}` })));
      routes[`POST /api/setup/backups/${name}/restore`] = (/** @type {{ body: Record<string, any> }} */ { body }) => (here ? setupApplied('before_restore', body.parts) : reply(403, { error: 'only from the PC Candela runs on' }));
      routes[`DELETE /api/setup/backups/${name}`] = local(() => {
        if (!there()) return reply(404, { error: `no backup ${name}` });
        state.setup.backups = state.setup.backups.filter((/** @type {any} */ b) => b.name !== name);
        return { ok: true };
      });
    }
    return routes;
  };
  // The graphics cards' settings (`PUT /api/sensors/cards`), as the service keeps them.
  const cards = { list: structuredClone(GPUS.slice(0, gpus)), as_one: false, puts: /** @type {any[]} */ ([]) };
  const api = {
    ...look,
    '/api/status': { this_pc: here, version: '0.1.19', platform, demo: true, uptime_s: 3600 },
    '/api/sensors': () => ({ readings: [], sources: [], parts: cards.list, update_rates: false, graphics_cards: { as_one: cards.as_one, order: cards.list.map((c) => c.key) } }),
    'PUT /api/sensors/cards': (/** @type {{ body: any }} */ { body }) => {
      if (!here) return reply(403, { error: 'only from the PC Candela runs on' });
      cards.puts.push(body);
      const c = cards.list.find((x) => x.key === body.card);
      if (c && 'name' in body) {
        const auto = c.auto_name ?? c.name;
        if (body.name) Object.assign(c, { name: body.name, auto_name: auto }); else { c.name = auto; delete c.auto_name; }
      }
      if (Array.isArray(body.order)) cards.list.sort((a, b) => body.order.indexOf(a.key) - body.order.indexOf(b.key));
      if (typeof body.as_one === 'boolean') cards.as_one = body.as_one;
      return { ok: true };
    },
    'GET /api/settings': () => state.settings,
    'PATCH /api/settings': (/** @type {{ body: Record<string, any> }} */ { body }) => {
      if (!here) return reply(403, { error: 'only from the PC Candela runs on' });
      if ('fps' in body && !(body.fps >= 1 && body.fps <= 240)) return reply(400, { error: 'fps is out of range' });
      for (const [k, v] of Object.entries(body)) {
        if (MERGED.has(k)) state.settings[k] = merge(state.settings[k], v);
        else state.settings[k] = v;
      }
      return { ok: true, notes: [], restart_required: 'bind' in body };
    },
    '/api/pairing': local(() => pairingAnswer(state)),
    'POST /api/pairing/rotate': local(() => { state.pairing.code = '120394'; return pairingAnswer(state); }),
    '/api/local': local(() => ({ open: false, file: 'C:\\Users\\me\\AppData\\Local\\Candela\\local-token.txt' })),
    'POST /api/local/rotate': local(() => ({ ok: true })),
    '/api/alerts': { rules: [{ id: 'pump', name: 'Pump stalled', enabled: true, when: 'stalled', notify: true }] },
    '/api/system': local(() => ({
      platform, admin: false, winget: true, tray_icon: true,
      autostart: { supported: true, service: 'user', app: true, can_elevate: true, task_name: 'Candela' },
      dependencies: [
        { id: 'pawnio', name: 'PawnIO', kind: 'Driver', state: 'missing', optional: false, needed_for: ['RAM lighting', 'the CPU temperature'],
          install: { method: 'direct', methods: ['direct', 'winget'], version: '2.0.0', source: 'pawnio.eu', prompt: true }, links: [{ label: 'pawnio.eu', url: 'https://pawnio.eu/' }] },
        { id: 'webview2', name: 'WebView2 Runtime', kind: 'Program', state: 'ok', optional: false, version: '131.0' },
        { id: 'hwinfo', name: 'HWiNFO', kind: 'Program', state: 'not_needed', optional: true, needed_for: ['more sensors'] },
      ],
      programs: [
        { app: 'iCUE', devices: 'Corsair devices', running: false, installed: { version: '5.20' }, installed_known: true, processes: [] },
        { app: 'SignalRGB', devices: 'most RGB devices', running: false, installed: null, installed_known: true, processes: [] },
      ],
    })),
    'PUT /api/system/autostart': local(() => ({ supported: true, service: 'admin', app: true, can_elevate: true, task_name: 'Candela' })),
    'GET /api/tray': () => state.tray,
    'PUT /api/tray': (/** @type {{ body: Record<string, any> }} */ { body }) => {
      if (!here) return reply(403, { error: 'only from the PC Candela runs on' });
      Object.assign(state.tray, body);
      return state.tray;
    },
    '/api/quick/sensors': { sensors: CHOICES },
    // The Modules page: the audio modules only, nothing found, no device rules.
    'GET /api/modules': () => ({ modules: Object.keys(AUDIO_MODULES).map(audioModule), found: [], search: true, decided: true, experimental_drivers: false }),
    'PUT /api/modules/micfx': (/** @type {{ body: Record<string, any> }} */ { body }) => {
      if (!here) return reply(403, { error: 'only from the PC Candela runs on' });
      const others = state.settings.optional_modules.filter((/** @type {string} */ m) => m !== 'micfx');
      state.settings.optional_modules = body.installed ? [...others, 'micfx'] : others;
      return { module: audioModule('micfx'), notes: [] };
    },
    '/api/makers': { makers: [], listed: [] },
    '/api/firmware': { devices: {}, job: null, interrupted: [] },
    '/api/device-rules': { rules: [] },
    '/api/supported': { devices: [] },
    '/api/devices': [],
    '/api/layout': { devices: [] },
    '/api/profiles': { active: 'Default', selected: 'Default', profiles: ['Default', 'Movie'] },
    'GET /api/idle': () => state.idle,
    'PATCH /api/idle': (/** @type {{ body: Record<string, any> }} */ { body }) => {
      Object.assign(state.idle, body);
      return state.idle;
    },
    'GET /api/audio': () => state.audio,
    'PATCH /api/audio': (/** @type {{ body: Record<string, any> }} */ { body }) => {
      if (!here) return reply(403, { error: 'only from the PC Candela runs on' });
      Object.assign(state.audio.settings, body);
      return state.audio;
    },
    'GET /api/audio/devices': (/** @type {{ query: URLSearchParams }} */ { query }) => {
      state.devicesAsked.push(query.toString());
      return state.devices;
    },
    'GET /api/audio/apps': apps,
    // The Mixer's strips take a game's icon from the catalogue; none found on this pretend PC.
    'GET /api/games/catalog': () => ({ games: [{ id: 'war_thunder', name: 'War Thunder', process: 'aces.exe', installed: true, icon: null }] }),
    ...appRoutes(),
    'GET /api/audio/chatmix': () => (state.apps === false ? appsOff() : !here ? reply(403, { error: 'only from the PC Candela runs on' }) : chatmix()),
    'PATCH /api/audio/chatmix': appsChange(({ body }) => {
      const c = state.chatmix;
      for (const [k, v] of Object.entries(body)) {
        if (k === 'enabled' && typeof v === 'boolean') c.enabled = v;
        else if (k === 'dial' && typeof v === 'boolean') { c.dial = v; if (!v) c.dialMoved = false; }
        else if (k === 'value' && Number.isInteger(v) && v >= -100 && v <= 100) { c.setting = v; c.dialMoved = false; }
        else if (k === 'quiet_music') c.quiet_music = { ...c.quiet_music, ...v };
        else return reply(400, { error: `chatmix.${k} is wrong` });
      }
      return chatmix();
    }),
    'GET /api/audio/game-profiles': () => (state.apps === false ? appsOff() : !here ? reply(403, { error: 'only from the PC Candela runs on' }) : profiles()),
    'PATCH /api/audio/game-profiles': appsChange(({ body }) => {
      const g = state.profiles;
      const next = structuredClone(g);
      for (const [k, v] of Object.entries(body)) {
        if (k === 'enabled' && typeof v === 'boolean') next.enabled = v;
        else if (k === 'rows' && Array.isArray(v)) next.rows = v.map((/** @type {any} */ r) => ({ ...r, program: String(r.program).trim().toLowerCase() }));
        else if (k === 'everything_else') next.everything_else = v === null ? null : { ...v, program: '' };
        else return reply(400, { error: `unknown game profiles setting "${k}"` });
      }
      for (const r of next.rows) {
        if (!/^[^\\/:*?"<>|]+$/.test(r.program)) return reply(400, { error: `"${r.program}" isn't a program's file name` });
        if (next.rows.filter((/** @type {any} */ o) => key(o.program) === key(r.program)).length > 1) return reply(400, { error: `"${r.program}" has two rows` });
      }
      state.profiles = next;
      return profiles();
    }),
    'GET /api/wavelink': () => state.wavelink,
    'PATCH /api/wavelink': (/** @type {{ body: Record<string, any> }} */ { body }) => {
      if (!here) return reply(403, { error: 'only from the PC Candela runs on' });
      const w = state.wavelink;
      if (typeof body.auto_rearm === 'boolean') w.auto_rearm = body.auto_rearm;
      if (Array.isArray(body.excluded)) {
        w.excluded = body.excluded;
        const out = (/** @type {any} */ o) => body.excluded.some((/** @type {any} */ x) => (x.channel ? x.channel === o.channel : !o.channel && x.device === o.device && x.input === o.input));
        for (const c of w.channels) c.rearm = !out({ channel: c.id });
        for (const i of w.inputs) i.rearm = !out({ device: i.device, input: i.id });
      }
      return w;
    },
    'PUT /api/wavelink/effect': (/** @type {{ body: Record<string, any> }} */ { body }) => {
      if (!here) return reply(403, { error: 'only from the PC Candela runs on' });
      const w = state.wavelink;
      const all = [...w.channels.flatMap((/** @type {any} */ c) => c.effects), ...w.inputs.flatMap((/** @type {any} */ i) => i.effects)];
      const e = all.find((x) => x.effect === body.effect && (body.channel ? x.channel === body.channel : x.device === body.device && x.input === body.input));
      if (!e) return reply(404, { error: 'Wave Link lists no such effect' });
      e.on = body.on;
      e.wanted = body.on;
      return w;
    },
    'POST /api/wavelink/rearm': () => {
      if (!here) return reply(403, { error: 'only from the PC Candela runs on' });
      const w = state.wavelink;
      const n = [...w.channels, ...w.inputs].filter((g) => g.rearm !== false).flatMap((g) => g.effects).filter((e) => e.wanted && e.supported).length;
      w.last = { at_ms: Date.now(), cause: 'request', outcome: 'done', rearmed: n, stayed_off: [], missing: [], message: `Re-armed ${n} effects.` };
      return w;
    },
    'GET /api/micfx': micfx,
    'PATCH /api/micfx': (/** @type {{ body: Record<string, any> }} */ { body }) => {
      if (!here) return reply(403, { error: 'only from the PC Candela runs on' });
      if (!micfx().installed) return reply(404, { error: 'the Audio effects module is off (Modules page)' });
      const { output, d: m } = deviceIn(body);
      if (!m) return reply(400, { error: output ? 'no such output here' : 'no such microphone here' });
      const presets = output ? OUTPUT_PRESETS : MICFX_PRESETS;
      if ('muted' in body) {
        if (output || typeof body.muted !== 'boolean') return reply(400, { error: 'micfx.muted is a connected microphone’s, true or false' });
        m.muted = body.muted;
      }
      if (typeof body.enabled === 'boolean') m.enabled = body.enabled;
      if (typeof body.preset === 'string') m.settings = structuredClone(presets[body.preset]);
      if (typeof body.noise_strength === 'string') {
        const st = NOISE_STRENGTHS.find((x) => x.id === body.noise_strength);
        if (!st || output) return reply(400, { error: 'micfx.noise_strength must be "off", "low", "medium" or "high", for a microphone' });
        m.settings = merge(m.settings, { noise: st.reduction_db === null ? { mode: st.mode } : { mode: st.mode, reduction_db: st.reduction_db, pause_db: st.pause_db } });
      }
      if ('microphone_gain_db' in body) {
        if (output || typeof body.microphone_gain_db !== 'number') return reply(400, { error: 'micfx.microphone_gain_db must be a number of decibels' });
        state.micGain[m.id] = body.microphone_gain_db;
      }
      if (body.settings) m.settings = merge(m.settings, body.settings);
      // A change ends a game profile's preset on the device.
      m.profile_preset = null;
      m.preset = Object.keys(presets).find((p) => JSON.stringify(presets[p]) === JSON.stringify(m.settings)) ?? null;
      return micfx();
    },
    'POST /api/micfx/plugin': async (/** @type {{ body: Record<string, any> }} */ { body }) => {
      if (!here) return reply(403, { error: 'only from the PC Candela runs on' });
      if (!micfx().installed) return reply(404, { error: 'the Audio effects module is off (Modules page)' });
      if (state.micfx.host.available !== true) return reply(400, { error: state.micfx.host.why });
      const { output, d: m } = deviceIn(body);
      if (!m) return reply(400, { error: output ? 'no such output here' : 'micfx.microphone must be a microphone\'s id as Windows lists it (a recording device)' });
      if (state.jobMs) await new Promise((ok) => { setTimeout(ok, state.jobMs); });
      const running = { state: 'running', added: true, slot: 'endpoint', processing: true };
      const next = state.micfxJobs.shift() ?? { result: 'done', plugin: body.action === 'remove' ? {} : running };
      m.plugin = { ...MICFX_PLUGIN, ...next.plugin };
      return { ...micfx(), job: { [output ? 'output' : 'microphone']: m.id, action: body.action, result: next.result, message: next.message ?? 'Done' } };
    },
    'GET /api/micfx/listeners': (/** @type {{ query: URLSearchParams }} */ { query }) => {
      if (!here) return reply(403, { error: 'only from the PC Candela runs on' });
      if (!micfxOn()) return reply(404, { error: 'the Audio effects module is off (Modules page)' });
      const id = query.get('microphone');
      if (!id) return reply(400, { error: 'micfx.microphone is missing: the id of a microphone, as the sound devices list it' });
      return { microphone: id, listed: true, why: null, programs: [], elsewhere: [], wavelink: { running: false, records: null }, ...state.listeners[id] };
    },
    'GET /api/micfx/measure': () => {
      if (!here) return reply(403, { error: 'only from the PC Candela runs on' });
      const ms = state.measure;
      if (!micfxOn()) return { ...ms, available: false, why: 'the Audio effects module is off' };
      const was = { ...ms };
      if (ms.state === 'quiet') Object.assign(ms, { state: 'voice', elapsed_ms: 3000, phase_ms: 6000 });
      else if (ms.state === 'voice') Object.assign(ms, { state: 'done', elapsed_ms: null, phase_ms: null, bypass: false, result: structuredClone(state.measureResult) });
      return was;
    },
    'POST /api/micfx/measure': recordingChange(({ body }) => {
      const ms = state.measure;
      const m = state.micfx.microphones.find((/** @type {any} */ x) => x.id === body.microphone);
      if (!m) return reply(400, { error: 'micfx.microphone must be a microphone\'s id as Windows lists it (a recording device)' });
      if (ms.state === 'quiet' || ms.state === 'voice') return reply(409, { error: 'This microphone is being measured already' });
      Object.assign(ms, { state: 'quiet', microphone: m.id, bypass: m.enabled && m.plugin?.added === true, elapsed_ms: 1000, phase_ms: 4000, result: null, problem: null, error: null });
      return { ...ms };
    }),
    'DELETE /api/micfx/measure': recordingChange(() => {
      Object.assign(state.measure, { state: 'idle', microphone: null, bypass: false, elapsed_ms: null, phase_ms: null, result: null, problem: null, error: null });
      return { ...state.measure };
    }),
    'GET /api/micfx/test-recording': () => (!here ? reply(403, { error: 'only from the PC Candela runs on' })
      : !micfxOn() ? { ...state.recording, available: false, why: 'the Audio effects module is off' } : recordingNow()),
    'POST /api/micfx/test-recording': recordingChange(({ body }) => {
      const r = state.recording;
      const m = state.micfx.microphones.find((/** @type {any} */ x) => x.id === body.microphone);
      if (!m) return reply(400, { error: 'micfx.microphone must be a microphone\'s id as Windows lists it (a recording device)' });
      if (m.plugin?.state !== 'running' && !state.micfx.host.demo) return reply(400, { error: `Candela's audio plugin isn't on ${m.name}` });
      if (body.compare && !m.enabled) return reply(400, { error: 'comparing needs the microphone\'s effects on' });
      if (r.state === 'recording' || r.state === 'playing') return reply(409, { error: 'a test recording or playback runs' });
      Object.assign(r, { state: 'recording', microphone: m.id, phase: 'effects', compare: body.compare === true, elapsed_ms: 0, takes: [], error: null, number: (r.number ?? 0) + 1 });
      return { ...r };
    }),
    'POST /api/micfx/test-recording/play': recordingChange(({ body }) => {
      const r = state.recording;
      if (!r.takes.some((/** @type {any} */ t) => t.id === body.take)) return reply(404, { error: 'no such take' });
      Object.assign(r, { state: 'playing', playing: body.take });
      return { ...r };
    }),
    'DELETE /api/micfx/test-recording': recordingChange(() => {
      Object.assign(state.recording, { state: 'idle', microphone: null, phase: null, playing: null, compare: false, elapsed_ms: null, takes: [], error: null, expires_in_ms: null, made_at: null });
      return { ok: true };
    }),
    // The takes' sound: two seconds of a tone, louder with the effects off,
    // as the service writes a take (16-bit, one channel), while there is one.
    'GET /api/micfx/test-recording/effects.wav': () => (state.recording.takes.some((/** @type {any} */ t) => t.id === 'effects') ? raw('audio/wav', toneWav(0.25)) : reply(404, { error: 'there is no effects take' })),
    'GET /api/micfx/test-recording/effects_off.wav': () => (state.recording.takes.some((/** @type {any} */ t) => t.id === 'effects_off') ? raw('audio/wav', toneWav(0.5)) : reply(404, { error: 'there is no effects_off take' })),
    'GET /api/mixes': mixes,
    'GET /api/mixes/levels': () => (micfxOn() ? state.mixes.levels : { channels: {}, mix: 0 }),
    'GET /api/mixes/programs': () => ({ programs: micfxOn() ? state.mixes.programs : [] }),
    'PATCH /api/mixes': mixesChange(({ body }) => {
      if (body.output !== undefined) {
        const m = state.mixes;
        if (body.output === 'cable') {
          const c = m.cables.find((/** @type {any} */ x) => x.id === (body.cable ?? m.cable?.id)) ?? m.cables[0];
          if (!c) return reply(400, { error: 'no virtual cable is installed: VB-CABLE comes from VB-Audio\'s page (https://vb-audio.com/Cable/), not from Candela' });
          m.cable = c;
        }
        m.output = body.output;
        if (body.microphone === undefined) return mixes();
      }
      const id = body.microphone;
      if (typeof id !== 'string') return reply(400, { error: 'mixes.microphone is missing: the id of the microphone the stream mix goes out of' });
      if (id && !inputName(id)) return reply(400, { error: `no microphone "${id}" is connected` });
      const c = state.mixes.channels.find((/** @type {any} */ x) => x.source.kind === 'input' && x.source.id === id);
      if (c) return reply(400, { error: `${inputName(id)} is the microphone the stream mix goes out of; it can't be a channel too` });
      state.mixes.microphone = id;
      return mixes();
    }),
    'POST /api/mixes/channels': mixesChange(({ body }) => {
      const m = state.mixes;
      const source = body.source ?? {};
      const mic = inputName(m.microphone) || 'the microphone';
      const key = source.kind === 'app' ? String(source.exe ?? '').toLowerCase() : String(source.id ?? '');
      const there = m.channels.find((/** @type {any} */ c) => c.source.kind === source.kind && (c.source.kind === 'app' ? c.source.exe : c.source.id) === key);
      if (there) return reply(409, { error: `${there.name} is a channel already` });
      /** @type {string} */
      let name;
      if (source.kind === 'app') {
        const p = m.programs.find((/** @type {any} */ x) => x.exe === key);
        name = p?.name ?? key;
        if (p?.records_microphone) return reply(400, { error: `${name} records ${mic}, so it stays out of the stream mix: everyone it sends your voice to would hear themselves back` });
      } else {
        const d = state.devices[source.kind === 'output' ? 'outputs' : 'inputs'].find((/** @type {any} */ x) => x.id === key);
        if (!d) return reply(400, { error: `no ${source.kind} "${key}" is connected` });
        if (source.kind === 'input' && key === m.microphone) return reply(400, { error: `${mic} is the microphone the stream mix goes out of; it can't be a channel too` });
        name = d.name;
      }
      const monitor = source.kind === 'app' ? { level: m.sessions[key] ?? 1, muted: false } : { level: 1, muted: false };
      const src = source.kind === 'app' ? { kind: 'app', exe: key } : { kind: source.kind, id: key };
      m.channels.push({ id: channelId(name), name, source: src, stream: { level: 1, muted: false }, monitor });
      return mixes();
    }),
    ...channelRoutes(),
    'GET /api/hotkeys': () => state.hotkeys,
    'GET /api/mqtt': local(() => state.mqtt),
    'PUT /api/mqtt': (/** @type {{ body: Record<string, any> }} */ { body }) => {
      const { password, ...rest } = body;
      Object.assign(state.mqtt, rest);
      if (typeof password === 'string') state.mqtt.password_set = password !== '';
      state.mqtt.status = { state: state.mqtt.enabled && state.mqtt.host ? 'connecting' : 'off' };
      return state.mqtt;
    },
    '/api/screens': { backend: 'Desktop Duplication', screens: [{ id: 1, name: 'DELL U2723QE', width: 3840, height: 2160, primary: true, hdr: false, state: 'idle' }] },
    '/api/update': { state: 'idle', current: '0.1.19', signed: true, repo: 'candela-rgb/candela', channel: 'stable' },
    '/api/update/versions': { current: '0.1.19', versions: [
      { version: '0.1.19', prerelease: false, older: false, published_at: '2026-12-01T10:00:00Z', problems: [], settings_from: null },
      { version: '0.1.18', prerelease: false, older: true, published_at: '2026-11-10T10:00:00Z', problems: [], settings_from: null },
    ] },
    '/api/licences/candela': { text: 'Candela\nCopyright 2026\n\nApache License' },
    '/api/licences/others': { text: [`Third-party software in Candela\n${'='.repeat(31)}\n\nWhat this is.`, 'adler2 2.0.1 (MIT)\n\nMIT License', 'zlib 1.3 (zlib)\n\nThe zlib licence'].join(`\n${'-'.repeat(79)}\n`) },
    '/api/log': local(() => ({ lines: ['INFO candela: started', 'INFO candela::devices: 3 devices'] })),
    '/api/report': local(() => ({
      name: 'candela-report-0.1.19-2026-12-24.txt',
      head: 'Candela problem report, 2026-12-24 10:11 UTC\n',
      sections: [
        { id: 'versions', title: 'Versions', text: '== Versions ==\nCandela 0.1.19\n' },
        { id: 'settings', title: 'Settings', text: '== Settings ==\nbind: [address 1]:7733\npairing_code: [set]\n' },
        { id: 'log', title: 'Log', text: '== Log ==\nWarnings and errors, 0 different, the newest last:\nnone\n' },
        { id: 'newer', title: 'From a newer service', text: '== From a newer service ==\nx\n' },
      ],
    })),
    '/api/diagnostics/threads': { cpu_pct: 1.2, rss_bytes: 50331648, threads: [{ name: 'render', cpu_pct: 0.8, threads: 1 }] },
    '/api/adapters': { dir: 'C:\\Users\\me\\AppData\\Roaming\\Candela\\adapters' },
    '/api/stats': { fps: 60, render_ms: 0.4, leds: 120 },
    'GET /api/setup/backups': local(() => ({ backups: state.setup.backups, keep: 10, max_bytes: 268_435_456, folder: 'C:\\ProgramData\\Candela\\backups' })),
    'GET /api/setup/export': (/** @type {{ query: URLSearchParams }} */ { query }) => {
      if (!here) return reply(403, { error: 'only from the PC Candela runs on' });
      state.setup.exports.push(query.get('secrets') === 'true');
      const leftOut = encodeURIComponent(JSON.stringify([{ what: 'the picture Big', why: 'it is larger than 16 MB' }]));
      return raw('application/zip', new TextEncoder().encode('PK'), {
        'Content-Disposition': 'attachment; filename="Candela-setup-2026-12-20.candela-setup"', 'X-Candela-Left-Out': leftOut,
      });
    },
    'POST /api/setup/import/read': local(() => structuredClone(SETUP_READ)),
    'POST /api/setup/import': (/** @type {{ query: URLSearchParams }} */ { query }) => (here ? setupApplied('before_import', String(query.get('parts') ?? '').split(',')) : reply(403, { error: 'only from the PC Candela runs on' })),
    'POST /api/setup/backups': local(() => {
      const b = { ...BACKUPS[1], name: BACKUP_NOW, made: '2026-12-20 15:00:00', made_s: 1_797_775_200 };
      state.setup.backups.unshift(b);
      return { ok: true, backup: b };
    }),
    ...backupRoutes(),
    'POST /api/profiles/import': (/** @type {{ body: Record<string, any> }} */ { body }) => {
      state.imports.push(body);
      const name = String(body.name ?? '');
      if (name === 'Movie' && !body.replace) return reply(409, { error: `a profile named "${name}" exists: send "replace": true to replace it` });
      return {
        ok: true, name, replaced: !!body.replace, format: 2,
        took: { lighting: true, fan_channels: 2, fan_curves: 1, gpu: 0, auto_rules: 1 },
        absent: [{ kind: 'fan_channel', id: 'corsair-commander-pro:1b1c:0c10/fan1', name: 'Commander Pro' }, { kind: 'gpu_preset', id: 'nvidia:0', name: 'OC' }],
        skipped: [],
      };
    },
  };
  return { state: Object.assign(state, { cards }), api, look: lookState };
}

/** The non-GET calls, as "METHOD /path {body}". @param {{ method: string, path: string, body: unknown }[]} calls */
export const changes = (calls) => calls.filter((c) => c.method !== 'GET').map((c) => `${c.method} ${c.path} ${JSON.stringify(c.body ?? null)}`);
