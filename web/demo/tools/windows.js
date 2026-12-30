// @ts-check
// The made-up PC runs Windows, as most visitors' PCs do; the recording is made on Linux.
// These are the answers that differ there, as docs/develop/api/README.md and the service give them:
// `setTo` puts them over the recorded ones and stops when a field is gone.

/** What a component of a PC with everything set up says (system/deps.rs). @param {string} id @param {string} name @param {string} kind @param {string[]} needed_for @param {Record<string, unknown>} more */
const component = (id, name, kind, needed_for, more) => ({
  id, name, kind, needed_for, actions: [], detail: null, fix: null, install: null, job: null, label: null, links: [], optional: false, state: 'ok', version: null, ...more,
});

/** Installed and found on the made-up PC, by the process that starts them. */
const GAMES = ['cs2.exe', 'DCS.exe', 'ForzaHorizon5.exe', 'aces.exe'];

/** The hotkeys set there: the key, what it does, and that in words. */
const HOTKEYS = [
  ['Ctrl+Alt+L', 'lighting_toggle', 'Lighting on/off'], ['Ctrl+Alt+Up', 'brightness_up', 'Brightness up'],
  ['Ctrl+Alt+Down', 'brightness_down', 'Brightness down'], ['Ctrl+Alt+P', 'profile_next', 'Next profile'],
];

/** @type {Record<string, (d: any) => Record<string, unknown>>} */
export const ON_WINDOWS = {
  '/api/status': () => ({ platform: 'windows', admin: true }),
  '/api/system': (d) => ({
    platform: 'windows', admin: true, winget: false, tray_icon: true,
    autostart: { ...d.autostart, supported: true, service: 'admin', app: true, can_elevate: true, task_name: 'Candela' },
    dependencies: [
      component('pawnio', 'PawnIO', 'Driver', ['RAM lighting', 'the CPU temperature', 'the motherboard\'s fan headers'], { detail: 'Installed. Reading the CPU temperature (3 values). It stays loaded until Windows restarts or you uninstall PawnIO.', version: '2.2.0', links: [{ label: 'pawnio.eu', url: 'https://pawnio.eu' }] }),
      component('winusb', 'WinUSB driver', 'Driver', ['Lian Li\'s wireless and FLEX fans', 'the screens of NZXT Kraken and ASUS Ryujin coolers', 'the ASUS ROG motherboard screen', 'USB screens by Lian Li, Thermalright, Turing, DeepCool and Valkyrie'], { detail: 'SL-INF Wireless transmitter: WinUSB.' }),
      component('webview2', 'Microsoft Edge WebView2 Runtime', 'Runtime', ['the Candela app\'s window'], {}),
      component('nvidia', 'NVIDIA graphics driver', 'Driver', ['GPU sensors', 'Graphics-card lighting'], { optional: true, detail: 'Reading the graphics card (11 values).' }),
      d.dependencies.find((/** @type {any} */ x) => x.id === 'lhm'),
    ],
    programs: d.programs.filter((/** @type {any} */ p) => !p.devices.endsWith('(Linux)')).map((/** @type {any} */ p) => ({ ...p, installed_known: true })),
  }),
  '/api/update': (d) => ({ package: d.package.replace('linux', 'windows'), signed: true, signing_note: null }),
  '/api/hotkeys': (d) => ({
    supported: true, hotkeys: HOTKEYS.map(([key, action, name], i) => ({
      id: `k${i + 1}`, key, sign: null, do: { action }, name, what: null, on: true, state: 'works', types: [], last: null,
    })),
    display: { ...d.display, on: true, state: 'works' },
  }),
  '/api/idle': () => ({ supported: true, screen_off: { action: 'off', level: 30 }, locked: { action: 'dim', level: 30 }, screens: true }),
  '/api/osd': (d) => ({
    supported: true, note: null, media_supported: true, volume_supported: true,
    frame_rate: { ...d.frame_rate, problem: null },
    monitors: [{ id: '\\\\?\\DISPLAY#DEMO0001#1', device: '\\\\.\\DISPLAY1', name: 'Ultrawide', x: 0, y: 0, width: 2560, height: 1440, primary: true, scale: 1 }],
  }),
  '/api/capture/status': (d) => ({ backend: { ...d.backend, platform: 'windows' } }),
  '/api/lcd/firmware/downloads': (d) => ({ platform: { ...d.platform, os: 'windows' } }),
  '/api/gpu-test': watched, '/api/gpu-test/crashes': watched,
  '/api/screens': () => ({ screens: [{ hdr: false, height: 1440, id: 'display-1', index: 0, name: 'Display 1', primary: true, width: 2560 }] }),
  // A few games of the made-up PC's Steam library.
  '/api/programs': (d) => ({ games: d.games.map((/** @type {any} */ g) => (GAMES.includes(g.process) ? { ...g, sources: [...g.sources, 'steam'], running: g.process === 'aces.exe' } : g)) }),
  '/api/games/catalog': (d) => ({ games: d.games.map((/** @type {any} */ g) => (GAMES.includes(g.process) ? { ...g, installed: true } : g)) }),
};

/** The logs the stability test's page reads crashes from. @param {any} d */
function watched(d) {
  const sources = d.watcher.sources.filter((/** @type {any} */ s) => s.source === 'nvml_xid').map((/** @type {any} */ s) => ({ ...s, reading: true, problem: null }));
  return { watcher: { ...d.watcher, sources: [{ source: 'windows_system', name: 'Windows System log', reading: true, problem: null }, ...sources] } };
}
