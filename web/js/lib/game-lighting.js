// @ts-check
// What the Games page's "Game lighting" menu and dialog say about
// `GET /api/chroma` (docs/develop/api/game-lighting.md, "Games that light the devices"): the sources
// (the makers' lighting SDKs Candela stands in for) in their order, the state of
// each, and moving one in the order. Pure: test/game-lighting.test.js.

import { isObj } from './util.js';

/**
 * The sources: their id in the API, the section of `games` in the settings that
 * switches them on, and their name. `library`: games load a library of Candela's;
 * the others are answered in the place of the maker's `program`, while that is closed.
 * In the order the service starts with.
 * @type {readonly { id: string, setting: string, name: string, library: boolean, program?: string }[]}
 */
export const SOURCES = Object.freeze([
  { id: 'razer', setting: 'chroma', name: 'Razer Chroma', library: true },
  { id: 'corsair', setting: 'corsair', name: 'Corsair iCUE', library: false, program: 'iCUE' },
  { id: 'logitech', setting: 'logitech', name: 'Logitech G', library: true },
  { id: 'steelseries', setting: 'steelseries', name: 'SteelSeries GameSense', library: false, program: 'SteelSeries GG' },
  { id: 'asus', setting: 'asus', name: 'ASUS Aura', library: false, program: 'ASUS GameSDK' },
  { id: 'lightfx', setting: 'lightfx', name: 'Alienware LightFX', library: true },
]);

/** The source with this id, or undefined. @param {unknown} id */
export const sourceOf = (id) => SOURCES.find((s) => s.id === id);

/**
 * The sources the service has, in its order (`order`), those it leaves out at the
 * end. A service from before the others has Razer Chroma alone.
 * @param {any} r  `GET /api/chroma`
 */
export function sourcesInOrder(r) {
  if (!isObj(r?.sources)) return SOURCES.slice(0, 1);
  const order = Array.isArray(r.order) ? r.order : [];
  const known = SOURCES.filter((s) => isObj(r.sources[s.id]));
  const first = [...new Set(order)].map((id) => known.find((s) => s.id === id)).filter((s) => !!s);
  return [...first, ...known.filter((s) => !first.includes(s))];
}

/** Whether a source is switched on. @param {any} r @param {string} id */
export const isOn = (r, id) => !!(isObj(r?.sources?.[id]) ? r.sources[id].enabled : id === 'razer' && r?.enabled);

/** The library files of a source, as they are in Windows' folders. @param {any} r @param {string} id @returns {any[]} */
export function filesOf(r, id) {
  const files = id === 'razer' ? r?.files : r?.sources?.[id]?.files;
  return Array.isArray(files) ? files.filter(isObj) : [];
}

/** The apps that sent lighting, less the test pattern. @param {any} r @returns {any[]} */
export const appsOf = (r) => (Array.isArray(r?.apps) ? r.apps.filter((/** @type {any} */ a) => isObj(a) && a.kind !== 'test') : []);

/** The source an app speaks. A service from before the others names none. @param {any} app */
export const appSource = (app) => (app?.kind === 'test' ? undefined : sourceOf(app?.source ?? 'razer'));

/** Whether a file is a copy of Candela's. @param {any} f */
export const isOurs = (f) => f.state === 'installed' || f.state === 'outdated';

/**
 * Whether games of some width can load Candela's library: it is there and, for
 * Logitech's, which games find through the registry, registered.
 * @param {any} r @param {string} id
 */
function libraryReady(r, id) {
  const files = filesOf(r, id).filter(isOurs);
  if (id !== 'logitech') return files.length > 0;
  const registry = Array.isArray(r?.sources?.logitech?.registry) ? r.sources.logitech.registry : [];
  return files.some((f) => registry.some((/** @type {any} */ e) => e?.bits === f.bits && e.state === 'ours'));
}

/**
 * What a source is in now:
 * - `off`; `showing` (the game `app` lights the devices); `on`;
 * - `maker`: the maker's `program` runs, so Candela can't answer in its place;
 * - `problem`: what it listens on didn't start;
 * - `windows`: it works on Windows only, and this PC runs something else;
 * - `foreign`: the maker's own library is where Candela's would go;
 * - `library`: games need its library first; `partial`: only games that don't (Razer's REST API).
 * @param {any} r  `GET /api/chroma` @param {string} id
 * @returns {{ state: 'off' | 'showing' | 'on' | 'maker' | 'problem' | 'windows' | 'foreign' | 'library' | 'partial', app?: string, program?: string }}
 */
export function sourceState(r, id) {
  if (!isOn(r, id)) return { state: 'off' };
  const app = appsOf(r).find((a) => a.active && appSource(a)?.id === id);
  if (app) return { state: 'showing', app: String(app.name) };
  const source = sourceOf(id);
  if (source && !source.library) {
    const c = r.sources[id];
    // Just switched on, it says neither yet.
    if (c.listening || !c.error) return { state: 'on' };
    if (c.reason === 'icue' || c.reason === 'maker') return { state: 'maker', program: source.program };
    return { state: c.reason === 'windows' ? 'windows' : 'problem' };
  }
  const rest = id === 'razer' && !!r.rest?.listening;
  if (r.library?.error) return { state: rest ? 'partial' : 'problem' };
  if (libraryReady(r, id)) return { state: 'on' };
  const files = filesOf(r, id);
  if (!files.some((f) => f.path)) return { state: rest ? 'on' : 'windows' };
  if (rest) return { state: 'partial' };
  return { state: files.some((f) => f.state === 'foreign') ? 'foreign' : 'library' };
}

/**
 * `order` with the one at `from` moved to `to`; the same list when that changes nothing.
 * @param {string[]} order @param {number} from @param {number} to
 */
export function moved(order, from, to) {
  if (from === to || from < 0 || to < 0 || from >= order.length || to >= order.length) return order;
  const out = [...order];
  out.splice(to, 0, ...out.splice(from, 1));
  return out;
}
