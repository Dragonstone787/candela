// @ts-check
// Addresses of the website's views (no DOM): `#/page/more/parts`
// (docs/develop/website-frame.md, "How pages load").

/**
 * The rows of Settings › Sound's old Microphone effects card: Candela's audio
 * effects are in each device's settings on the Audio page now
 * (pages/audio.js); these open the default microphone's.
 */
const OLD_EFFECTS_ROWS = ['micfx', 'micfx-microphone', 'micfx-plugin', 'micfx-enabled', 'micfx-preset', 'micfx-low-cut', 'micfx-noise', 'micfx-gate', 'micfx-eq', 'micfx-compressor', 'micfx-limiter', 'micfx-gain'];

/** The rows of Settings › Sound's old Wave Link card: its card is in a Wave microphone's settings on the Audio page. */
const OLD_WAVELINK_ROWS = ['wavelink-status', 'wavelink-rearm', 'wavelink-auto', 'wavelink-effects'];

/**
 * Old addresses and their new places, so bookmarks, links in the docs and
 * notifications keep working. A key is an address's first parts; the parts after
 * them follow along (`#/sensors/alerts` is `#/monitor/alerts`). The longest key
 * that matches wins.
 * @type {Readonly<Record<string, string>>}
 */
export const REDIRECTS = Object.freeze({
  fans: 'cooling',
  sensors: 'monitor',
  // The on-screen display is a page of its own (`#/osd`), no longer under
  // Performance or Screens.
  'performance/osd': 'osd',
  'screens/osd': 'osd',
  // The Screens page is gone: a screen is on its device's Screen tab in Devices,
  // and one of its own (a dashboard window) is an entry there. A screen's id
  // after it (`#/screens/<id>`) opens its page in Devices, which takes a screen
  // built into a device to that device's Screen tab (pages/devices.js).
  screens: 'devices',
  'performance/gpu': 'performance',
  'lighting/effects': 'lighting',
  capture: 'modules/extensions/capture',
  // The Modules page is one page since 2026-12-22 (docs/develop/website-frame.md, "The Modules
  // page"). It takes its old tabs' and filters' addresses itself (lib/hardware.js,
  // parseModulesRoute); Features was a tab's planned name, whose Device capture is
  // under Extensions.
  'modules/features': 'modules/extensions',
  lcds: 'devices',
  canvas: 'lighting/layout',
  effects: 'lighting',
  adapters: 'games',
  // Settings › Sound is the Audio page's Lighting and screens panel now, its
  // rows with it (`#/settings/sound/sound-sources`), but for its Microphone
  // effects card's and its Wave Link card's: those open the default
  // microphone's settings, the effects' by their id alone too
  // (`#/settings/micfx-preset`).
  'settings/sound': 'audio/lighting',
  ...Object.fromEntries(OLD_EFFECTS_ROWS.flatMap((id) => [[`settings/sound/${id}`, 'audio/devices/input'], [`settings/${id}`, 'audio/devices/input']])),
  ...Object.fromEntries(OLD_WAVELINK_ROWS.map((id) => [`settings/sound/${id}`, 'audio/devices/input'])),
  // The effects were a tab of the Modules page for a while (by kind too,
  // `#/modules/devices/effects`), a device's window by its id
  // (`#/modules/effects/<id>`): the Audio page, that device's settings open.
  'modules/effects': 'audio/devices',
  'modules/devices/effects': 'audio/devices',
  'modules/features/effects': 'audio/devices',
  // The Audio page's tabs: Outputs and Inputs until 2026-12-18 open a device's
  // settings (`#/audio/inputs/<id>` that device's; without an id, the default
  // of its kind's), Mixes and then Mixer are the overview (2026-12-20). Devices
  // without an id is the overview too (pages/audio.js puts `#/audio` in the
  // address).
  'audio/outputs': 'audio/devices/output',
  'audio/inputs': 'audio/devices/input',
  'audio/mixes': 'audio',
  'audio/mixer': 'audio',
  // The hotkeys were in Settings, under Quick control and then under Connections.
  'settings/quick/hotkeys': 'keyboard',
  'settings/connections/hotkeys': 'keyboard',
  // Settings leads its own other old addresses to their category and row
  // (`#/settings/screen`, `#/settings/diagnostics`: OLD_CATEGORIES in
  // pages/settings/search-index.js), and those of what moved to other pages.
});

/**
 * Pages whose address is under another page's: `#/modules/extensions/capture`
 * opens Device capture's page (`capture`), and its parts follow.
 * @type {Readonly<Record<string, string>>}
 */
export const MOUNTS = Object.freeze({
  'modules/extensions/capture': 'capture',
});

/** The page an address that names none shows. */
export const START_PAGE = 'home';

/**
 * The longest key of `table` that the address's first parts are.
 * @param {string[]} parts @param {Readonly<Record<string, string>>} table
 * @returns {number}  How many parts the key has (0: none matches).
 */
function longestKey(parts, table) {
  for (let n = parts.length; n > 0; n--) {
    if (Object.hasOwn(table, parts.slice(0, n).join('/'))) return n;
  }
  return 0;
}

/**
 * The page an address shows and the decoded parts after it. An old address
 * (`#/fans`) gives its new form in `canonical`; an address that names no known
 * page shows the start page.
 * @param {string} hash  `location.hash`
 * @param {(name: string) => boolean} known  Whether a page of that name exists.
 * @param {{ redirects?: Readonly<Record<string, string>>, mounts?: Readonly<Record<string, string>> }} [tables]
 * @returns {{ name: string, rest: string[], canonical: string | null }}
 */
export function parseHash(hash, known, { redirects = REDIRECTS, mounts = MOUNTS } = {}) {
  const m = hash.match(/^#\/([\w-]+(?:\/[^/?#]*)*)/);
  if (!m) return { name: START_PAGE, rest: [], canonical: null };
  let parts = m[1].split('/').filter(Boolean);
  let canonical = null;
  const moved = longestKey(parts, redirects);
  if (moved) {
    parts = [...redirects[parts.slice(0, moved).join('/')].split('/'), ...parts.slice(moved)];
    canonical = `#/${parts.join('/')}`;
  }
  const mounted = longestKey(parts, mounts);
  const name = mounted ? mounts[parts.slice(0, mounted).join('/')] : parts[0];
  if (!known(name)) return { name: START_PAGE, rest: [], canonical };
  const rest = parts.slice(mounted || 1).map((s) => { try { return decodeURIComponent(s); } catch { return s; } });
  return { name, rest, canonical };
}

/**
 * The address of page `name` with the parts after it (encoded here): the inverse
 * of parseHash, for links. `pageHref('capture')` is `#/modules/extensions/capture`.
 * @param {string} name @param {...string} rest
 */
export function pageHref(name, ...rest) {
  const base = Object.keys(MOUNTS).find((k) => MOUNTS[k] === name) ?? name;
  return `#/${[base, ...rest.map((s) => encodeURIComponent(s))].join('/')}`;
}

/**
 * Whether the address names a view at all (in-page anchors such as the skip link
 * don't).
 * @param {string} hash
 */
export const isRoute = (hash) => hash === '' || hash.startsWith('#/');

/** @typedef {'effects' | 'arrange'} LightingMode */

/**
 * What an address of the Lighting page asks for (`rest`: its parts after
 * `#/lighting/`, decoded): the mode of its one canvas, Effects (`#/lighting`)
 * or Arrange (`#/lighting/layout`), and a device to pick in Arrange
 * (`#/lighting/layout/<device>`) or a reaction to select in Effects
 * (`#/lighting/reaction/<event>`, a game's page links there). Every one of them
 * is the same view: going from one to another switches the mode in place.
 * @param {string[]} [rest]
 * @returns {{ mode: LightingMode, device: string | null, reaction: string | null }}
 */
export function lightingView(rest = []) {
  if (rest[0] === 'layout') return { mode: 'arrange', device: rest[1] || null, reaction: null };
  return { mode: 'effects', device: null, reaction: rest[0] === 'reaction' && rest[1] ? rest[1] : null };
}
