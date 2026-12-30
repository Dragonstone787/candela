// Sound sources: what audio-reactive lighting listens to (`audio.sources` in
// `/api/audio`, an audio layer's `source`), and the devices and apps
// `GET /api/audio/devices` lists. Pure helpers, shared by the Audio page and the
// layer editor.

import { messages } from './i18n.js';
import { isObj } from './util.js';

/** The words of the sources, in the shell's area: two pages show them. */
const t = messages('shell.sources', {
  default_output: 'Default output',
  default_input: 'Default input',
  follows: 'Follows Windows',
  followsNow: 'Follows Windows; now {name}',
  defaultNow: 'Default now',
  playing: 'Playing',
  'gone.output': 'Not connected; the default output stands in',
  'gone.input': 'Not connected; the default input stands in',
  goneApp: 'Not running; waiting for it',
  same: 'Same as the Audio page',
  notConnected: '{name} (not connected)',
  notRunning: '{name} (not running)',
});

/**
 * One place sound can come from, as the service stores it.
 * @typedef {{kind: 'default_output'} | {kind: 'default_input'} | {kind: 'output' | 'input', id: string, name?: string} | {kind: 'app', exe: string, name?: string}} SourceRef
 */

/**
 * A row of the picker: a source, whether it is chosen, and how to show it.
 * @typedef {object} SourceRow
 * @property {SourceRef} ref
 * @property {string} key     What identifies it (as the service's `key()`).
 * @property {string} name
 * @property {string} [detail]  "Now: Speakers (…)", "Default", "Playing".
 * @property {boolean} checked
 * @property {boolean} gone    Chosen, but not connected or not running now.
 * @property {string|null} level  The key of its level in `levels`.
 */

const KINDS = ['default_output', 'default_input', 'output', 'input', 'app'];

/**
 * A source as the service takes it, or null when it isn't one.
 * @param {unknown} v
 * @returns {SourceRef|null}
 */
export function asSource(v) {
  if (!isObj(v) || !KINDS.includes(/** @type {string} */ (v.kind))) return null;
  const name = typeof v.name === 'string' ? v.name : '';
  if (v.kind === 'default_output' || v.kind === 'default_input') return { kind: v.kind };
  if (v.kind === 'app') return typeof v.exe === 'string' && v.exe ? { kind: 'app', exe: v.exe, name } : null;
  return typeof v.id === 'string' && v.id ? { kind: /** @type {'output'|'input'} */ (v.kind), id: v.id, name } : null;
}

/**
 * What identifies a source (names don't count): `default_output`,
 * `output:<id>`, `app:spotify.exe`.
 * @param {SourceRef} ref
 */
export function sourceKey(ref) {
  if (ref.kind === 'default_output' || ref.kind === 'default_input') return ref.kind;
  if (ref.kind === 'app') return `app:${ref.exe.toLowerCase()}`;
  return `${ref.kind}:${ref.id}`;
}

/**
 * A short name: the device's or app's, else its id.
 * @param {SourceRef} ref
 */
export function sourceLabel(ref) {
  if (ref.kind === 'default_output' || ref.kind === 'default_input') return t(ref.kind);
  const name = typeof ref.name === 'string' ? ref.name.trim() : '';
  return name || (ref.kind === 'app' ? ref.exe : ref.id);
}

/**
 * The chosen sources from `/api/audio`'s settings; the default output when there
 * are none (older services).
 * @param {unknown} settings
 * @returns {SourceRef[]}
 */
export function chosenSources(settings) {
  const list = isObj(settings) && Array.isArray(settings.sources) ? settings.sources.map(asSource).filter((s) => s !== null) : [];
  return list.length ? list : [{ kind: 'default_output' }];
}

/**
 * The lists of `GET /api/audio/devices`, checked.
 * @param {unknown} devices
 */
export function deviceLists(devices) {
  const d = isObj(devices) ? devices : {};
  /** @param {unknown} list */
  const devs = (list) => (Array.isArray(list) ? list : [])
    .filter((x) => isObj(x) && typeof x.id === 'string' && x.id)
    .map((x) => ({ id: /** @type {string} */ (x.id), name: typeof x.name === 'string' && x.name ? x.name : /** @type {string} */ (x.id), default: x.default === true }));
  const apps = (Array.isArray(d.apps) ? d.apps : [])
    .filter((x) => isObj(x) && typeof x.exe === 'string' && x.exe)
    .map((x) => ({ exe: /** @type {string} */ (x.exe).toLowerCase(), name: typeof x.name === 'string' && x.name ? x.name : /** @type {string} */ (x.exe), playing: x.playing === true }));
  return { outputs: devs(d.outputs), inputs: devs(d.inputs), apps, appCapture: d.app_capture !== false };
}

/**
 * The picker's rows: the default device of each kind first, then each device,
 * then chosen ones that aren't there now; the apps likewise.
 * @param {unknown} devices  `GET /api/audio/devices`
 * @param {SourceRef[]} chosen
 * @returns {{outputs: SourceRow[], inputs: SourceRow[], apps: SourceRow[]}}
 */
export function sourceRows(devices, chosen) {
  const lists = deviceLists(devices);
  const keys = new Set(chosen.map(sourceKey));
  /**
   * @param {'output'|'input'} kind
   * @param {{id: string, name: string, default: boolean}[]} list
   */
  const group = (kind, list) => {
    const def = list.find((x) => x.default);
    /** @type {SourceRow[]} */
    const rows = [{
      ref: { kind: `default_${kind}` },
      key: `default_${kind}`,
      name: t(`default_${kind}`),
      detail: def ? t('followsNow', { name: def.name }) : t('follows'),
      checked: keys.has(`default_${kind}`),
      gone: false,
      level: def ? `${kind}:${def.id}` : null,
    }];
    for (const x of list) {
      const ref = /** @type {SourceRef} */ ({ kind, id: x.id, name: x.name });
      const key = sourceKey(ref);
      rows.push({ ref, key, name: x.name, detail: x.default ? t('defaultNow') : '', checked: keys.has(key), gone: false, level: key });
    }
    const listed = new Set(list.map((x) => `${kind}:${x.id}`));
    for (const ref of chosen) {
      if (ref.kind !== kind || listed.has(sourceKey(ref))) continue;
      rows.push({ ref, key: sourceKey(ref), name: sourceLabel(ref), detail: t(`gone.${kind}`), checked: true, gone: true, level: null });
    }
    return rows;
  };
  /** @type {SourceRow[]} */
  const apps = lists.apps.map((a) => {
    const ref = /** @type {SourceRef} */ ({ kind: 'app', exe: a.exe, name: a.name });
    const key = sourceKey(ref);
    return { ref, key, name: a.name, detail: a.playing ? t('playing') : '', checked: keys.has(key), gone: false, level: key };
  });
  for (const ref of chosen) {
    if (ref.kind !== 'app' || apps.some((a) => a.key === sourceKey(ref))) continue;
    apps.push({ ref, key: sourceKey(ref), name: sourceLabel(ref), detail: t('goneApp'), checked: true, gone: true, level: null });
  }
  return { outputs: group('output', lists.outputs), inputs: group('input', lists.inputs), apps };
}

/**
 * `chosen` with `ref` added or taken out. An app replaces the app chosen before
 * (one at most). Null when that would leave nothing chosen.
 * @param {SourceRef[]} chosen
 * @param {SourceRef} ref
 * @param {boolean} on
 * @returns {SourceRef[]|null}
 */
export function toggleSource(chosen, ref, on) {
  const key = sourceKey(ref);
  let next = chosen.filter((s) => sourceKey(s) !== key);
  if (on) {
    if (ref.kind === 'app') next = next.filter((s) => s.kind !== 'app');
    next.push(ref);
  }
  return next.length ? next : null;
}

/**
 * "Default output + Microphone (USB)".
 * @param {SourceRef[]} chosen
 */
export function sourcesSummary(chosen) {
  return chosen.map(sourceLabel).join(' + ');
}

/**
 * A level 0..1 from `levels` by key, 0 when there is none.
 * @param {unknown} levels
 * @param {string|null} key
 */
export function levelOf(levels, key) {
  if (!key || !isObj(levels)) return 0;
  const v = levels[key];
  return typeof v === 'number' && Number.isFinite(v) ? Math.min(1, Math.max(0, v)) : 0;
}

/**
 * The choices for an audio layer's "Sound from": the global choice first, then
 * every source there is, and the layer's own when it isn't there now.
 * @param {unknown} devices  `GET /api/audio/devices`, or null when unknown
 * @param {SourceRef|null} current
 * @returns {{value: string, label: string, ref: SourceRef|null}[]}
 */
export function layerSourceOptions(devices, current) {
  const rows = sourceRows(devices, current ? [current] : []);
  /** @type {{value: string, label: string, ref: SourceRef|null}[]} */
  const out = [{ value: '', label: t('same'), ref: null }];
  /** @param {SourceRow} r @param {'notConnected' | 'notRunning'} gone */
  const add = (r, gone) => out.push({ value: r.key, label: r.gone ? t(gone, { name: r.name }) : r.name, ref: r.ref });
  for (const r of rows.outputs) add(r, 'notConnected');
  for (const r of rows.inputs) add(r, 'notConnected');
  for (const r of rows.apps) add(r, 'notRunning');
  return out;
}
