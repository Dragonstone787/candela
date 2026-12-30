// Device data several pages share: lookups, LCD and fan lists, option groups,
// lighting modes, device groups, and the scene saver.

import { enc, isObj, num } from './lib/util.js';
import { vidPidOf } from './lib/devices.js';
import { api, apiMaybe, applyFanLive, emit, h, icon, load, loadDevices, on, store } from './core.js';
import { messages } from './lib/i18n.js';

// The words of the shared device data (lib/i18n.js): kinds, lighting modes, states.
const t = messages('shell.data', {
  'kind.motherboard': 'Motherboard',
  'kind.gpu': 'Graphics card',
  'kind.memory': 'Memory',
  'kind.fan': 'Fan',
  'kind.cooler': 'AIO cooler',
  'kind.led_strip': 'LED strip',
  'kind.keyboard': 'Keyboard',
  'kind.mouse': 'Mouse',
  'kind.mousepad': 'Mouse pad',
  'kind.headset': 'Headset',
  'kind.display': 'Display',
  'kind.controller': 'Controller',
  'kind.power_supply': 'Power supply',
  'kind.virtual': 'Virtual',
  'kind.other': 'Other',
  'mode.linked': 'Linked',
  'mode.own': 'This device only',
  'mode.builtin': 'Built-in',
  'mode.off': 'Lights off',
  'modeHelp.linked': 'Shows its part of the linked lighting.',
  'modeHelp.own': 'Runs its own layers; linked lighting skips it.',
  'modeHelp.builtin': 'The device runs its own effect, even when Candela is closed.',
  'modeHelp.off': 'LEDs off.',
  off: 'Off',
  'state.starting': 'Starting',
  'state.running': 'Running',
  'state.paused': 'Paused',
  'state.error': 'Not responding',
  'state.stopped': 'Stopped',
  'group.memory': 'Memory',
});

/**
 * An object of words by key, each looked up as it is read: this module loads
 * before any translation.
 * @template {string} K @template V
 * @param {readonly K[]} keys @param {(k: K) => V} word
 * @returns {Record<K, V>}
 */
function wordsBy(keys, word) {
  const o = /** @type {Record<K, V>} */ ({});
  for (const k of keys) Object.defineProperty(o, k, { get: () => word(k), enumerable: true });
  return o;
}

/** @type {(key: string) => string} */
const word = /** @type {any} */ (t);

export const KIND_LABEL = wordsBy(/** @type {const} */ ([
  'motherboard', 'gpu', 'memory', 'fan', 'cooler', 'led_strip', 'keyboard', 'mouse', 'mousepad', 'headset',
  'display', 'controller', 'power_supply', 'virtual', 'other',
]), (k) => word(`kind.${k}`));

/* ═════════════════════════════ Shared data ═════════════════════════════ */

export const findDevice = (id) => (store.devices || []).find((d) => d.id === id) || null;
/** Devices known to have a structured setup (they answered GET …/setup). */
export const setupDevices = new Set();
export const deviceLedCount = (d) => (Array.isArray(d?.zones) ? d.zones : []).reduce((m, z) => m + num(z.led_count), 0);

export async function loadLcds(force = false) {
  if (!force && Array.isArray(store.lcds)) return store.lcds;
  const list = await apiMaybe('/api/lcds').catch(() => null);
  store.lcds = Array.isArray(list) ? list : (store.lcds || []);
  emit('lcds', store.lcds);
  return store.lcds;
}
export const loadScene = (force) => load('scene', '/api/scene', force);

export async function loadFans(force = false) {
  if (store.features.fans === false) return null;
  if (!force && store.fans) return store.fans;
  try {
    const f = await api.get('/api/fans');
    store.fans = isObj(f) ? f : { channels: [], sensors: [], presets: [] };
    if (store.features.fans !== true) { store.features.fans = true; emit('features'); }
    // Seed live readings so rows show values before the first status message.
    applyFanLive((store.fans.channels || []).map((c) => ({ device: c.device, channel: c.channel, rpm: c.rpm, duty: c.duty, state: c.state })), { history: false });
    emit('fans', store.fans);
    return store.fans;
  } catch (e) {
    if (e.missing) {
      store.features.fans = false;
      emit('features');
      return null;
    }
    throw e;
  }
}
export const fanChannelsOf = (devId) => (store.fans?.channels || []).filter((c) => c.device === devId);

/** The LCD screen built into a lighting device (an AIO pump head), if any. */
export function lcdFor(dev, drawing = null) {
  const lcds = Array.isArray(store.lcds) ? store.lcds : [];
  if (!dev) return null;
  const want = drawing?.screen?.lcd;
  if (want) return lcds.find((l) => l.id === want) || null;
  // The service's own pairing (the screen's `device`), known before the drawing
  // is: a screen that shares no id with its device (a COMMANDER CORE's LCD cap)
  // is never listed on its own meanwhile.
  const paired = lcds.find((l) => l.device?.id === dev.id);
  if (paired) return paired;
  // Same hardware, other driver: "virtual:aio" and "virtual_lcd:aio", or
  // "lianli_aio:0416:7391:<port>" and "lianli_hid_lcd:0416:7391:<port>". Never a
  // dashboard window ("window:1"), which is on a monitor, not in a device.
  const tail = (id) => String(id).split(':').slice(1).join(':');
  const t = tail(dev.id);
  return t ? lcds.find((l) => l.source !== 'window' && tail(l.id) === t) || null : null;
}

/* ─── Option groups: built-in lighting, physical setup, driver options ─── */

export const isCandelaChoice = (x) => /candela/i.test(String(x));
export const isOffChoice = (x) => /^off$/i.test(String(x).trim());
/** An option's group; older services send none, so the AIO's lighting switch is recognised by its choices. */
export function optionGroup(o) {
  if (typeof o?.group === 'string') return o.group;
  if (o?.key === 'mode' && o.type === 'choice' && (o.options || []).some(isCandelaChoice)) return 'lighting';
  return null;
}
export const optionsIn = (d, group) => (Array.isArray(d?.options) ? d.options : []).filter((o) => optionGroup(o) === group);
/** The choice that switches between Candela's colours and the device's own lighting. */
export function modeOption(d) {
  return optionsIn(d, 'lighting').find((o) => o.type === 'choice' && (o.options || []).some(isCandelaChoice)) || null;
}
export function builtinState(d) {
  const mo = modeOption(d);
  if (!mo) return null;
  const v = String(mo.value ?? mo.default ?? '');
  if (isCandelaChoice(v)) return { mo, kind: 'candela', value: v };
  if (isOffChoice(v)) return { mo, kind: 'off', value: v };
  return { mo, kind: 'builtin', value: v };
}

export const MODE_LABEL = wordsBy(/** @type {const} */ (['linked', 'own', 'builtin', 'off']), (k) => word(`mode.${k}`));
const MODE_ICON = { linked: 'link', own: 'layers', builtin: 'chip', off: 'off' };
export const MODE_HELP = wordsBy(/** @type {const} */ (['linked', 'own', 'builtin', 'off']), (k) => word(`modeHelp.${k}`));

/** What drives a device's LEDs: linked, own layers, its built-in effect, or off. */
export function deviceMode(d, scene = store.scene) {
  if (!d) return null;
  const b = builtinState(d);
  if (b?.kind === 'builtin') return 'builtin';
  if (b?.kind === 'off') return 'off';
  if (d.in_engine === false) return deviceLedCount(d) || b ? 'builtin' : null;
  if (!deviceLedCount(d)) return null;
  const own = isObj(scene?.devices) ? scene.devices[d.id] : undefined;
  if (own === undefined && groupLightsOff(d, scene)) return 'off';
  if (own === undefined) return d.linked === false ? 'own' : 'linked';
  if (!isObj(own)) return 'linked';
  if (own.off) return 'off';
  if (own.over_linked) return 'linked';
  // Layers below count too: without the linked lighting they are drawn like the others.
  return (Array.isArray(own.layers) && own.layers.length) || (Array.isArray(own.below) && own.below.length) ? 'own' : 'off';
}

export function modeChip(mode, { off = false } = {}) {
  if (off) return h('span', { class: 'mode-chip off' }, icon('off'), t('off'));
  if (!mode) return null;
  return h('span', { class: ['mode-chip', mode] }, icon(MODE_ICON[mode]), MODE_LABEL[mode]);
}

/** The tone of each state's badge. */
const STATE_TONE = { starting: '', running: 'ok', paused: 'warn', error: 'bad', stopped: '' };
export const STATE_BADGE = wordsBy(/** @type {const} */ (['starting', 'running', 'paused', 'error', 'stopped']),
  (k) => /** @type {[string, string]} */ ([word(`state.${k}`), STATE_TONE[k]]));


export function isExperimental(d) {
  const list = Array.isArray(store.supported) ? store.supported : [];
  const forDriver = list.filter((s) => s.driver === d.info?.driver);
  if (!forDriver.length) return false;
  const vp = vidPidOf(d.id);
  if (vp) {
    const match = forDriver.find((s) => s.vid?.toLowerCase() === vp[0] && (s.pid == null || s.pid.toLowerCase() === vp[1]));
    if (match) return !!match.experimental;
  }
  return forDriver.every((s) => s.experimental);
}

export function patchDevice(id, body) {
  return api.patch(`/api/devices/${enc(id)}`, body);
}

/** PUT a structured setup: the value itself, or wrapped as {value} if the service wants that. */
export async function putSetup(id, value) {
  const url = `/api/devices/${enc(id)}/setup`;
  try { return await api.put(url, value); } catch (e) {
    if ((e.status === 400 || e.status === 422) && /`?value`?/.test(e.message) && /missing|unknown/i.test(e.message)) return api.put(url, { value });
    throw e;
  }
}

/**
 * Saves a scene a moment after the last edit (about 150 ms), one request at a time.
 * url: where to PUT; getBody(): what to send. `elsewhere()` may return another way
 * to save (the editor's profile stopped running: its scene goes into that profile
 * instead of the running one); it gets the body and the method.
 *
 * `base` ({ tag }) holds the tag of the state the edits go on from, where the service
 * gives one: a save names it, so it is refused (412) instead of covering a change made
 * somewhere else; `overwrite()` saves all the same.
 *
 * A save that fails stays unsaved work (`failed()`) until a later one works or the
 * edit is dropped (`cancel()`): it is sent again when the connection to the
 * service comes back (`reconnected`, until `signal` aborts) and by `retry()`.
 */
export function createSceneSaver({ url, getBody, onState, method = () => 'PUT', elsewhere = () => null, base = null, signal }) {
  let timer = 0;
  let inflight = null;
  let again = false;
  let lastError = null;
  async function flush() {
    clearTimeout(timer);
    timer = 0;
    if (inflight) { again = true; return inflight; }
    onState('saving');
    const body = getBody();
    const m = method();
    const other = elsewhere();
    const o = base ? { match: base.tag, onTag: (/** @type {string | null} */ tag) => { base.tag = tag; } } : undefined;
    inflight = (other ? other(body, m) : m === 'DELETE' ? api.del(url, o) : api.put(url, body, o))
      .then(() => { lastError = null; onState('saved'); }, (e) => { lastError = e; onState('error', e); })
      .finally(() => {
        inflight = null;
        if (again) { again = false; flush(); }
      });
    return inflight;
  }
  if (signal) on('reconnected', () => { if (lastError && !timer && !inflight) flush(); }, signal);
  return {
    schedule() { onState('pending'); clearTimeout(timer); timer = setTimeout(flush, 150); },
    flush() { return timer ? flush() : inflight; },
    /** Saves what is pending and waits for every save under way; gives the last error, if any. */
    async settle() {
      while (timer || inflight) await (timer ? flush() : inflight);
      return lastError;
    },
    /** Drops what isn't saved yet: a pending save, and a failed one. */
    cancel() { clearTimeout(timer); timer = 0; lastError = null; },
    busy: () => timer !== 0 || inflight !== null,
    /** Whether the last save failed and nothing has saved since. */
    failed: () => lastError !== null && timer === 0 && inflight === null,
    /** Sends the edit again (after a failed save). */
    retry() { return flush(); },
    /** Sends the edit whatever changed somewhere else meanwhile. */
    overwrite() { if (base) base.tag = null; return flush(); },
    beacon() {
      // A save that must go elsewhere needs more than one request: not while leaving.
      if (!timer || elsewhere()) return;
      clearTimeout(timer);
      timer = 0;
      const o = { keepalive: true, match: base?.tag };
      (method() === 'DELETE' ? api.del(url, o) : api.put(url, getBody(), o)).catch(() => { /* leaving anyway */ });
    },
  };
}

/**
 * Runs `look` when the service says that effects were set (from here or somewhere
 * else) and when the connection is back; again with the next status (each second)
 * while it answers false: something is being edited here.
 * @param {() => Promise<boolean | void> | boolean | void} look @param {AbortSignal} signal
 */
export function whenScenesChange(look, signal) {
  /** @type {number | undefined} */
  let seen = store.status?.scene_gen;
  let due = false;
  let looking = false;
  async function check() {
    if (!due || looking) return;
    looking = true;
    due = false;
    try { if (await look() === false) due = true; } catch { due = true; } finally { looking = false; }
  }
  const status = (/** @type {any} */ s) => {
    if (typeof s?.scene_gen !== 'number') return;
    if (s.scene_gen !== seen) due = true;
    seen = s.scene_gen;
    check();
  };
  on('status-live', status, signal);
  on('status', status, signal);
  on('reconnected', () => { due = true; check(); }, signal);
}

/**
 * Reads the linked effects, changes them and saves them (once more from the start when
 * something else set them in between). `change` gives what to save, or null for nothing;
 * the answer is the scene as it was before, and whether it saved.
 * @param {(scene: any) => any} change
 */
export async function changeScene(change) {
  for (let again = true; ; again = false) {
    /** @type {string | null} */
    let match = null;
    const scene = await api.get('/api/scene', { onTag: (t) => { match = t; } });
    const body = change(scene);
    if (!body) return { scene, saved: false };
    try {
      await api.put('/api/scene', body, { match });
      store.scene = null;
      return { scene, saved: true };
    } catch (e) { if (!again || e.status !== 412) throw e; }
  }
}

/**
 * A device's or group's Lighting tab follows its own effects: `load()` when they
 * were set somewhere else and nothing is being edited here.
 * @param {{ url: string, editor: () => any, tag: () => string | null, busy: () => boolean, load: () => unknown }} tab
 *   `editor()`: the layers' editor while there is one; `tag()`: else the tag the tab last had.
 * @param {AbortSignal} signal
 */
export function followOwnEffects({ url, editor, tag, busy, load: again }, signal) {
  const later = () => busy() || (editor() && (!editor().tag || editor().editing()));
  whenScenesChange(async () => {
    if (later()) return false;
    /** @type {string | null} */
    let now = null;
    await api.get(url, { onTag: (t) => { now = t; } });
    if (signal.aborted) return true;
    if (later()) return false;
    if (now && now !== (editor() ? editor().tag : tag())) {
      again();
      loadDevices(true).catch(() => {});
    }
    return true;
  }, signal);
}

/** Device groups that share effects: id → the kind of their members, and their name. */
export const GROUP_KIND = { memory: 'memory' };
/** The group a device is a member of (`memory` for a memory stick), or null. */
export const groupOf = (d) => Object.keys(GROUP_KIND).find((g) => GROUP_KIND[g] === d?.info?.kind) ?? null;
/** Whether the lights of a device's group are off in `scene`: the mark, or no layer and no linked lighting. */
export function groupLightsOff(d, scene = store.scene) {
  const gid = groupOf(d);
  const g = gid && isObj(scene?.groups) ? scene.groups[gid] : null;
  return isObj(g) && (!!g.off || (!g.over_linked && !g.layers?.length && !g.below?.length));
}

export const GROUP_NAME = wordsBy(/** @type {const} */ (['memory']), (k) => word(`group.${k}`));
