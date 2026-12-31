// @ts-check
// Every category (a tab) and setting of the Settings page, for its tabs and its
// search, and for the website's search: a list of plain data, so the search can
// find a setting without loading the tab that shows it. The tab's module gives
// each row the id and the name it has here (`<cd-setting-row id="setting-<id>">`), and
// the browser tests open every link below and look for its row.
//
// An entry links to its row: `#/settings/<category>/<id>` opens the tab, scrolls
// to the row and marks it for a moment, or opens the side sheet the row stands for
// or is in (SHEET_OF; pages/settings.js). Settings that live on another page (the
// Audio page's: what was Settings › Sound, and Candela's audio effects; profile
// files; the graphics cards on Monitor; the experimental drivers on Modules) are
// found here too, under that page (PLACES), and
// link there: the page (`#/audio`), a device's settings
// (`#/audio/devices/input`, the default microphone's), a side panel
// (`#/audio/profiles`) or a row of one (`#/audio/lighting/sound-sources`). The search of the shell may import this
// module; it imports only lib/i18n.js.
//
// The titles and descriptions are the English messages of the scope
// `shell.settings` (the shell's area, as the shell's search shows them), keyed
// by category id (`general`, `general.text`), category and row id
// (`general.bind`) or place (`place.audio`); an entry reads its title in the
// language on show each time.

import { messages } from '../../lib/i18n.js';

/** The English titles and descriptions, by key, filled in as the lists below are made. @type {Record<string, string>} */
const english = {};
const t = messages('shell.settings', english);

/**
 * `entry` with its `title` (and `description`) read in the language on show,
 * the English ones kept under `key`.
 * @template {{ title: string, description?: string }} E
 * @param {string} key @param {E} entry
 * @returns {E}
 */
function translated(key, entry) {
  english[key] = entry.title;
  // A category with no description of its own ('') has nothing to translate.
  const described = Boolean(entry.description);
  if (described) english[`${key}.text`] = /** @type {string} */ (entry.description);
  return Object.defineProperties(entry, {
    title: { get: () => t(key), enumerable: true },
    ...(described ? { description: { get: () => t(`${key}.text`), enumerable: true } } : {}),
  });
}

/**
 * A category of the Settings page: one of its tabs.
 * @typedef {{ id: string, title: string, icon: string, description: string, keywords: string[], link: string }} SettingsCategory
 */

/**
 * One setting: `id` (unique on its page), its `category` (or the page of
 * PLACES it is on), the `title` its row shows, `keywords` a search finds it by,
 * and the `link` that opens it. `platform`: the only one that has it.
 * @typedef {{ id: string, category: string, title: string, keywords: string[], link: string, platform?: string }} SettingsEntry
 */

/** @param {string} id @param {string} title @param {string} icon @param {string} description @param {string} [keywords] @returns {SettingsCategory} */
const cat = (id, title, icon, description, keywords = '') => translated(id, { id, title, icon, description, keywords: words(keywords), link: `#/settings/${id}` });

/** @param {string} text */
function words(text) {
  return text.split(/\s+/).filter(Boolean);
}

/** The categories, in the order the page lists them. */
export const CATEGORIES = /** @type {const} */ ([
  cat('general', 'General', 'settings', '', 'language windows startup login boot tray notifications backup export import restore quit system'),
  cat('appearance', 'Appearance', 'palette', '', 'theme colours colors dark light mode system time accent density compact css look'),
  cat('pc', 'This PC', 'system', '', 'drivers hardware usb hid demo sensors sources components programs conflicts fps idle sleep capture ambilight'),
  cat('connections', 'Connections', 'link', '', 'phone pairing address network lan stream deck elgato mqtt home assistant openrgb'),
  cat('updates', 'Updates', 'download', '', 'version upgrade release channel beta new older downgrade back skip later github'),
  cat('expert', 'Expert', 'chip', '', 'developer debug log diagnostics console terminal threads config file adapters'),
  cat('about', 'About', 'info', '', 'licence license credits legal notices open source trademarks thanks projects'),
]);

/**
 * Pages besides Settings whose settings the searches find, as the categories
 * are listed: the Audio page has what was Settings › Sound (its old addresses
 * lead there, lib/route.js), the audio effects that were its Microphone effects
 * card, and the effects of the outputs (each device's page under Devices);
 * the Profiles page has the automatic profiles and the profile files, the Keyboard
 * page the hotkeys that were here and the keyboard layouts, the Monitor page the
 * graphics cards' names and order, the Modules page the experimental drivers, the
 * Games page each game's settings and Game lighting (once on Settings › Games).
 * @type {readonly SettingsCategory[]}
 */
export const PLACES = Object.freeze([
  translated('place.audio', { id: 'audio', title: 'Audio', icon: 'audio', description: 'Your programs and the stream mix, your speakers, headphones and microphones with Candela’s effects on each, and what the lights and screens hear.',
    keywords: words('sound music microphone playback volume gain levels now playing wave link elgato effects equaliser equalizer eq compressor limiter noise re-arm mixer'), link: '#/audio' }),
  translated('place.profiles', { id: 'profiles', title: 'Profiles', icon: 'profiles', description: 'Your profiles, and the rules that switch them.',
    keywords: words('profile rules automatic'), link: '#/profiles' }),
  translated('place.keyboard', { id: 'keyboard', title: 'Keybinds', icon: 'k-keyboard', description: 'Hotkeys that work in every program, on keyboards, mice, sticks, gamepads and Stream Decks; what the keys of your keyboard do; and keyboard layouts of your own.',
    keywords: words('keys hotkeys keybinds shortcuts layouts keyboard keypad mouse button buttons side joystick stick throttle pedals hotas gamepad controller stream deck macro remap'), link: '#/keyboard' }),
  translated('place.monitor', { id: 'monitor', title: 'Monitor', icon: 'sensors', description: 'Every reading of this PC, with its graphs and alerts.',
    keywords: words('sensors readings temperatures'), link: '#/monitor' }),
  translated('place.modules', { id: 'modules', title: 'Modules', icon: 'modules', description: 'What Candela supports, and what is on this PC.',
    keywords: words('brands devices drivers'), link: '#/modules' }),
  // Not "games": that was Settings' own Games category (OLD_CATEGORIES).
  translated('place.games-page', { id: 'games-page', title: 'Games', icon: 'games', description: 'The games Candela follows, their settings and lighting from games and apps.',
    keywords: words('game war thunder lighting chroma razer corsair icue logitech steelseries asus alienware lightfx'), link: '#/games' }),
]);

/**
 * Old addresses of categories (`#/settings/<old>`) and the category, with the
 * row it opens at if any, that has what they showed now.
 */
export const OLD_CATEGORIES = /** @type {Record<string, { category: string, row?: string }>} */ ({
  service: { category: 'connections', row: 'bind' },
  system: { category: 'general', row: 'autostart' },
  devices: { category: 'pc', row: 'hid' },
  // Its own rows: fades, profile files, idle, screen capture.
  lighting: { category: 'pc', row: 'profile-fade' },
  sensors: { category: 'pc', row: 'sensor-sources' },
  // The hotkeys that were there have a page of their own (REDIRECTS in lib/route.js).
  quick: { category: 'connections', row: 'stream-deck' },
  'home-assistant': { category: 'connections', row: 'mqtt' },
  developer: { category: 'expert' },
  screen: { category: 'pc', row: 'capture' },
  ambience: { category: 'pc', row: 'capture' },
  games: { category: 'expert', row: 'adapters' },
  diagnostics: { category: 'expert', row: 'diagnostics' },
  startup: { category: 'general', row: 'autostart' },
  dependencies: { category: 'pc', row: 'dependencies' },
  programs: { category: 'pc', row: 'programs' },
});

/**
 * The side sheets, each opened by the row of its id: a row that is inside one
 * opens it (`threads` is in Diagnostics).
 */
const SHEET_OF = /** @type {Record<string, string>} */ ({
  'setup-backups': 'setup-backups', 'setup-review': 'setup-review', 'tray-values': 'tray-values',
  dependencies: 'dependencies', programs: 'programs', 'pairing-link': 'pairing-link',
  versions: 'versions',
  licence: 'licence', 'licence-texts': 'licence-texts',
  'mqtt-sensors': 'mqtt-sensors', 'mqtt-shared': 'mqtt-sensors',
  'problem-report': 'problem-report', 'recent-log': 'recent-log', diagnostics: 'diagnostics', threads: 'diagnostics',
  'theme-parts': 'theme-parts', contrast: 'contrast', 'theme-import': 'theme-import',
});
/** Rows whose place is another row now (the GitHub token's: where updates come from). */
export const OLD_ROWS = /** @type {Record<string, string>} */ ({
  'stream-deck-setup': 'stream-deck', 'log-level': 'debug-log', 'tray-now': 'tray-values', 'dependencies-far': 'dependencies', 'programs-far': 'programs',
  token: 'repo',
});

/**
 * The tab of rows that aren't listed here, as the service or the settings name
 * them, by the start of their id.
 */
export const MADE_ROWS = /** @type {Record<string, string>} */ ({
  'dep-': 'pc', 'program-': 'pc', 'sensors-': 'pc', 'hotkey-': 'connections', 'openrgb-': 'connections', 'games-': 'expert', 'other-': 'expert',
});

/** The sheet a row is in; rows made from the service's lists by the start of their id. @param {string} row */
export const sheetOf = (row) => SHEET_OF[row] ?? (row.startsWith('dep-') ? 'dependencies' : row.startsWith('program-') ? 'programs' : '');

/** @param {string} category @param {string} id @param {string} title @param {string} [keywords] @returns {SettingsEntry} */
const row = (category, id, title, keywords = '') => translated(`${category}.${id}`, { id, category, title, keywords: words(keywords), link: `#/settings/${category}/${id}` });

/**
 * A setting on a page of PLACES, at its address there: the page's part named
 * like it unless `link` says another.
 * @param {string} page @param {string} id @param {string} title @param {string} [keywords] @param {string} [link]
 * @returns {SettingsEntry}
 */
const pageRow = (page, id, title, keywords = '', link = `#/${page}/${id}`) => translated(`${page}.${id}`, { id, category: page, title, keywords: words(keywords), link });

/** A row of the Audio page's Lighting and screens. @param {string} id @param {string} title @param {string} [keywords] */
const lightingRow = (id, title, keywords = '') => pageRow('audio', id, title, keywords, `#/audio/lighting/${id}`);

/** Every setting row of the page, by category. */
export const SETTINGS = /** @type {readonly SettingsEntry[]} */ ([
  row('general', 'language', 'Language', 'language translation deutsch français español português english'),
  row('connections', 'bind', 'Website address', 'bind ip port network lan listen url'),
  row('connections', 'tailscale', 'Tailscale', 'vpn tailnet remote away from home phone pairing network address'),
  row('pc', 'fps', 'Frame rate', 'fps frames per second speed smooth'),
  row('connections', 'pairing', 'Pairing code', 'other computers phone tablet lan pair code'),
  row('connections', 'pairing-link', 'Pair a phone', 'other computers phone tablet qr link url'),
  row('connections', 'local-token', 'Programs on this PC', 'token scripts sign in local api key candela token'),
  row('general', 'notifications', 'Windows notifications', 'alerts notify fan failure overheating stalled wireview toast desktop linux notify-send'),
  row('general', 'setup-export', 'Export the setup', 'backup export save file move another pc setup everything settings'),
  row('general', 'setup-secrets', 'Export with passwords', 'backup export secrets passwords tokens pairing private'),
  row('general', 'setup-import', 'Import a setup', 'backup import restore file move another pc setup'),
  row('general', 'setup-backups', 'Backups', 'backup back up now restore download delete before update import automatic'),

  row('appearance', 'scheme', 'Colour scheme', 'light dark mode system time clock schedule automatic day night evening morning color'),
  row('appearance', 'scheme-times', 'Light hours', 'time clock schedule light from dark from day night evening morning'),
  row('appearance', 'theme', 'Themes', 'colours colors gallery dracula t3 grove ocean ember iris pair pairs duplicate delete export create add'),
  row('appearance', 'theme-parts', 'Colours', 'parts of the theme customise customize colours roles edit'),
  row('appearance', 'contrast', 'Contrast', 'can everyone read it accessibility readable wcag'),
  row('appearance', 'theme-import', 'Add a theme', 'import vs code vscode file json'),
  row('appearance', 'density', 'Density', 'compact comfortable size spacing'),
  row('appearance', 'accent', 'Accent colour', 'accent color highlight'),
  row('appearance', 'theme-lighting', 'Colours for lighting', 'lighting from the theme led colours colors scene'),
  row('appearance', 'custom-css', 'Custom CSS', 'css style stylesheet'),
  row('appearance', 'reset', 'Reset appearance', 'default reset'),

  row('general', 'autostart', 'Start with Windows', 'startup login sign-in boot autostart task scheduler systemd'),
  Object.assign(row('general', 'tray-icon', 'Tray icon', 'notification area taskbar icon'), { platform: 'windows' }),
  row('general', 'open-window', 'Window at sign-in', 'open window startup tray only'),
  row('general', 'startup-delay', 'Start-up delay', 'wait seconds delay sign-in'),
  row('general', 'admin', 'Administrator rights', 'admin elevate uac rights'),
  row('expert', 'gpu-start-switch', 'Start without GPU values', 'graphics card gpu overclock undervolt tuning safe mode no-gpu-apply apply at start crash'),
  Object.assign(row('general', 'tray-temps', 'Tooltip on the tray icon', 'tray tooltip icon temperature values'), { platform: 'windows' }),
  Object.assign(row('general', 'tray-values', 'Tooltip values', 'tray tooltip values sensors temperature'), { platform: 'windows' }),
  Object.assign(row('general', 'tray-icon-value', 'Value as the tray icon', 'tray icon value temperature hwinfo'), { platform: 'windows' }),
  row('pc', 'dependencies', 'Components', 'drivers programs pawnio webview2 install dependencies nvidia udev i2c librehardwaremonitor'),
  row('pc', 'programs', 'Other lighting programs', 'icue l-connect armoury crate signalrgb openrgb conflicts stop'),

  row('pc', 'demo', 'Demo devices', 'virtual test try fake'),
  row('pc', 'hid', 'Native USB drivers', 'hid usb drivers'),
  row('pc', 'hold-in-games', 'Hold lighting in games', 'smbus stutter game ram gpu hold'),
  row('connections', 'openrgb', 'OpenRGB servers', 'openrgb sdk server port'),
  row('expert', 'show-rate', 'Rates on device pages', 'refresh rate fps frames per second updates lighting chip'),

  row('pc', 'profile-fade', 'Profile crossfade', 'fade transition switch profiles'),
  Object.assign(row('pc', 'idle', 'Screen off', 'idle screen off sleep dim'), { platform: 'windows' }),
  Object.assign(row('pc', 'idle-locked', 'PC locked', 'idle locked lock dim'), { platform: 'windows' }),
  Object.assign(row('pc', 'idle-screens', 'LCD screens too', 'idle lcd screens cooler panel dim off'), { platform: 'windows' }),
  row('pc', 'capture', 'Screen capture', 'capture screen ambience enable'),
  row('pc', 'capture-fps', 'Capture rate limit', 'fps capture rate'),
  row('pc', 'screens', 'Screens', 'monitors displays hdr'),

  // The page: its programs and stream mix, its devices, and Candela's effects in
  // a device's settings (a microphone's searched for opens the default
  // microphone's); Game profiles in its side panel.
  pageRow('audio', 'audio-programs', 'Programs and stream', 'audio mixer mixes stream mix monitor channels faders mute programs apps game music discord obs browser wave link virtual microphone voice chatmix quieter ducking talk call', '#/audio'),
  pageRow('audio', 'audio-devices', 'Devices', 'speakers headphones playback output microphone mic line-in input recording levels sound devices', '#/audio'),
  pageRow('audio', 'output-effects', 'Output effects', 'effects speakers headphones outputs equaliser equalizer eq bass treble compressor limiter gain night preset plugin apo', '#/audio/devices/output'),
  pageRow('audio', 'input-effects', 'Microphone effects', 'effects microphone mic inputs line-in equaliser equalizer eq noise removal suppression gate compressor limiter gain voice preset plugin apo', '#/audio/devices/input'),
  pageRow('audio', 'audio-profiles', 'Game profiles', 'game profiles switch headphones microphone chatmix output program in front', '#/audio/profiles'),
  lightingRow('sound', 'Light to what the PC plays', 'audio listen sound reactions'),
  lightingRow('sound-auto-gain', 'Same at any volume', 'auto gain volume loud quiet'),
  lightingRow('sound-layer-inputs', 'Microphones for layers', 'microphone line-in layers inputs'),
  lightingRow('sound-now-playing', 'Song playing', 'now playing media title artist spotify'),
  lightingRow('sound-listening', 'What Candela hears', 'listening status capture'),
  lightingRow('sound-sources', 'Listen to playback', 'sources playback output speakers headphones'),
  lightingRow('sound-inputs', 'Listen to microphones and line-in', 'sources microphone line-in input levels'),
  lightingRow('sound-app', 'Listen to one app', 'sources app program music game'),

  Object.assign(row('pc', 'hwmon', 'Linux hwmon', 'linux sensors motherboard nvme'), { platform: 'linux' }),
  row('pc', 'nvml', 'NVIDIA graphics', 'nvidia gpu nvml'),
  Object.assign(row('pc', 'gpu-counters', 'AMD and Intel graphics', 'amd intel gpu adl counters windows'), { platform: 'windows' }),
  row('pc', 'system-load', 'CPU and memory load', 'cpu ram memory load usage'),
  row('pc', 'drives', 'Drives', 'drive ssd nvme hard disk volume temperature health free space full read write speed'),
  row('pc', 'network-speed', 'Network', 'network speed download upload adapter ethernet wifi traffic'),
  Object.assign(row('pc', 'pawnio-cpu', 'CPU temperature', 'pawnio cpu temperature ryzen intel'), { platform: 'windows' }),
  Object.assign(row('pc', 'hwinfo', 'HWiNFO', 'hwinfo shared memory'), { platform: 'windows' }),
  row('pc', 'lhm', 'LibreHardwareMonitor', 'librehardwaremonitor lhm url web server'),
  row('pc', 'wireview', 'WireView Pro II', 'wireview thermal grizzly power meter'),
  row('pc', 'wireview-port', 'WireView serial port', 'com port serial tty'),
  Object.assign(row('pc', 'superio', 'Motherboard sensors', 'superio super io chip nuvoton ite fans voltages'), { platform: 'windows' }),
  row('pc', 'asus-power', 'ASUS Power Detector+', 'asus rog astral power detector pins'),
  row('pc', 'more-sources', 'More sources', 'modules turn on sensor'),

  row('connections', 'stream-deck', 'Stream Deck', 'elgato stream deck keys buttons dial'),

  row('connections', 'mqtt', 'Share this PC', 'with this pc mqtt home assistant enable discovery'),
  row('connections', 'mqtt-broker', 'Broker', 'mqtt broker host port address'),
  row('connections', 'mqtt-login', 'Login', 'user password mqtt'),
  row('connections', 'mqtt-tls', 'Encryption', 'tls ssl encrypted certificate ca'),
  row('connections', 'mqtt-control', 'Remote control', 'home assistant may change control lighting cooling profile'),
  row('connections', 'mqtt-sensors', 'Shared sensors', 'home assistant gets sensors values entities'),
  row('connections', 'mqtt-interval', 'Sensor updates', 'interval seconds send every'),
  row('connections', 'mqtt-names', 'Name in Home Assistant', 'device name'),
  row('connections', 'mqtt-node', 'Device id', 'node id topics entities'),
  row('connections', 'mqtt-prefix', 'Discovery prefix', 'mqtt discovery prefix homeassistant'),
  row('connections', 'mqtt-shared', 'Shared now', 'entities shared status'),

  pageRow('keyboard', 'hotkeys', 'Hotkeys', 'keyboard shortcuts keybinds keys global macro f13 mute microphone push to talk', '#/keyboard'),
  pageRow('keyboard', 'keys', 'Keys', 'keychron lemokey qmk via remap keymap layer fn knob macro key swap y z caps lock', '#/keyboard/keys'),
  pageRow('keyboard', 'layouts', 'Layouts', 'qwertz qwerty azerty dvorak colemak umlauts dead keys language', '#/keyboard/layouts'),
  pageRow('keyboard', 'game-keys', 'Game keys', 'game keybinds bindings controls free keys war thunder elite dangerous star citizen', '#/keyboard/games'),
  pageRow('profiles', 'auto-profiles', 'Automatic profiles', 'rules process automatic switch', '#/profiles/automatic'),
  pageRow('modules', 'experimental', 'Experimental drivers', 'untested test drivers native new devices', '#/modules/experimental'),
  pageRow('monitor', 'graphics-cards', 'Graphics cards', 'gpu graphics cards multi gpu two cards slot pci address name rename order first main card as one panel separately', '#/monitor/cards'),
  pageRow('profiles', 'profile-files', 'Export a profile', 'profile files export backup share json download', '#/profiles'),
  pageRow('profiles', 'profile-import', 'Import a profile', 'profile files import json upload', '#/profiles'),
  pageRow('games-page', 'game-settings', 'Settings of each game', 'war thunder player name address', '#/games'),
  pageRow('games-page', 'chroma', 'Game lighting', 'razer chroma corsair icue logitech g lightsync steelseries gamesense gg asus aura alienware lightfx alienfx sdk library', '#/games'),

  row('expert', 'problem-report', 'Problem report', 'bug issue github help support diagnostics export report versions devices errors log'),
  row('expert', 'debug-log', 'Debug log', 'debug log verbose'),
  row('expert', 'console', 'Show terminal', 'console terminal window log'),
  row('expert', 'log-file', 'Log file', 'log file path'),
  row('expert', 'recent-log', 'Recent log', 'log lines recent copy'),
  row('expert', 'config-file', 'Configuration file', 'config json path'),
  row('expert', 'adapters-folder', 'Adapters folder', 'adapters folder path'),
  row('expert', 'adapters', 'User adapters', 'adapters scripts integrations folder games'),
  row('expert', 'diagnostics', 'Diagnostics', 'fps render time leds uptime connection'),
  row('expert', 'update-rates', 'Rates on Monitor', 'update rates lighting readings device fps'),
  row('expert', 'threads', 'CPU and memory of Candela', 'threads cpu memory usage performance'),

  row('updates', 'version', 'Version', 'version release notes whats new signed'),
  row('updates', 'update-now', 'New version', 'update ready available install check now later skip'),
  row('updates', 'versions', 'Other versions', 'older previous version go back downgrade undo update rollback'),
  row('updates', 'channel', 'Channel', 'stable beta pre-release prerelease'),
  row('updates', 'update-check', 'Check for updates', 'check automatically'),
  row('updates', 'auto-install', 'Install automatically', 'automatic install updates'),
  row('updates', 'repo', 'Release repository', 'github repository repo'),
  row('general', 'about-version', 'Running', 'version platform uptime running'),
  row('about', 'licence', 'Licence', 'license apache open source terms copyright notice'),
  row('about', 'licence-texts', 'Licence texts', 'license third party open source crates notices gpl lgpl mit'),
  row('about', 'discord', 'Help', 'discord chat community questions support contact'),
  row('general', 'quit', 'Quit Candela', 'quit exit stop shutdown close'),
]);

/** Whether a PC of `platform` (`GET /api/status`; empty: not known) has this setting. @param {SettingsEntry} e @param {string} [platform] */
export const settingOn = (e, platform = '') => !e.platform || !platform || e.platform === platform;

/** The category with this id, or undefined. @param {string} id */
export const categoryOf = (id) => CATEGORIES.find((c) => c.id === id);

/** The category or the page of PLACES with this id, or undefined. @param {string} id */
export const placeOf = (id) => categoryOf(id) ?? PLACES.find((p) => p.id === id);

/** Text made comparable: lower case, without accents. @param {string} s */
const fold = (s) => s.toLowerCase().normalize('NFD').replace(/[̀-ͯ]/g, '');

/**
 * The settings `query` finds, best first: each word of it must start a word of
 * the title, a keyword or the category's name. A title that starts with the
 * query comes first, then a word of the title, then the rest, in page order.
 * @param {string} query @param {string} [platform]  The PC's, as in {@link settingOn}.
 * @returns {SettingsEntry[]}
 */
export function searchSettings(query, platform = '') {
  const terms = fold(query).split(/[\s,]+/).filter(Boolean);
  if (!terms.length) return [];
  const q = terms.join(' ');
  /** @type {{ e: SettingsEntry, score: number, at: number }[]} */
  const hits = [];
  SETTINGS.forEach((e, at) => {
    if (!settingOn(e, platform)) return;
    const title = fold(e.title);
    const cat = placeOf(e.category);
    const all = [...words(title.replace(/[^\p{L}\p{N}+]+/gu, ' ')), ...e.keywords.map(fold), ...words(fold(cat?.title ?? ''))];
    if (!terms.every((t) => all.some((w) => w.startsWith(t)))) return;
    const score = title.startsWith(q) ? 0 : words(title).some((w) => w.startsWith(terms[0])) ? 1 : 2;
    hits.push({ e, score, at });
  });
  hits.sort((a, b) => a.score - b.score || a.at - b.at);
  return hits.map((h) => h.e);
}
