// @ts-check
// What the categories of the Settings page share: the service's settings
// (GET /api/settings) as a signal; a change sent at once (PATCH, with that field
// alone) and a toast with Undo; changes that restart part of the service kept
// until their card's Apply; and the state of each row while it saves.

import { api } from '../../lib/api.js';
import { signal } from '../../base/lit.js';
import { clone, isObj } from '../../lib/util.js';
import { DOTS } from '../../lib/private.js';
import { toast } from '../../kit/toast.js';
import { guardUnsaved, loadDevices, loadLayout } from '../../core.js';
import { nowBlock, refreshStatus } from '../../shell.js';
import { status } from '../../state.js';
import { messages } from '../../lib/i18n.js';

/** The words the categories share, in one place for translations. */
export const t = messages('settings.store', {
  locked: 'Only on the PC Candela runs on',
  lockedNote: 'You’re on another computer: these settings change on the PC Candela runs on.',
  notSaved: 'Not saved',
  notSavedWhy: 'Not saved: {why}',
  older: '{what} need a newer version of the Candela service.',
  on: 'On',
  off: 'Off',
  restartLater: 'Candela uses it once it starts again.',
  applied: 'Applied',
  undone: '{done} (undone)',
  waitingApply: 'settings waiting for Apply',
  bindRestarts: 'After Candela starts again',
  bindDone: 'Website address saved: Candela uses it once it starts again',
  sensorsRestarts: 'Restarts the hardware monitor',
  sensorsDone: 'Sensor sources applied: the hardware monitor started again',
  gamesRestarts: 'Restarts the game integrations',
  gamesDone: 'Game settings applied: the integrations started again',
  openrgbRestarts: 'Connects to the servers again',
  openrgbDone: 'OpenRGB servers applied: Candela looked for their devices again',
  forThisRun: '{state} for this run because of a command-line option.',
  runUsesServers: 'This run uses {list}, with command-line options.',
  noServers: 'no servers',
  runUses: 'This run uses {v}, from a command-line option.',
  loading: 'Loading…',
  notSet: 'Not set',
  couldntLoad: 'Couldn’t load the settings.',
  copy: 'Copy',
  couldntCopy: 'Couldn’t copy',
});

/** The service's settings (GET /api/settings, docs/develop/api/settings.md); null until they load. */
export const settings = signal(/** @type {Record<string, any> | null} */ (null));
/** Why they couldn't be loaded; '' once they are. */
export const settingsError = signal('');

/** Saves on their way: the settings aren't read again meanwhile. */
let saving = 0;
/** @type {Promise<void> | null} */
let loading = null;

/** Counts the changes made here: an answer asked for before the newest one is older than what the page shows. */
let changes = 0;
/** The newest change of each field ("sensors.hwmon"), by its number in `changes`. @type {Map<string, number>} */
const newest = new Map();

/**
 * Reads the settings again (one request at a time). An answer that was asked
 * for before a change made meanwhile is dropped, and they are read once more:
 * it would put the value from before the change back.
 */
export function loadSettings() {
  if (loading) return loading;
  const asked = changes;
  let stale = false;
  loading = api.get('/api/settings').then(
    (s) => {
      stale = asked !== changes;
      if (!saving && !stale && isObj(s)) settings.value = s;
      settingsError.value = '';
    },
    (e) => { settingsError.value = e instanceof Error ? e.message : String(e); },
  ).finally(() => {
    loading = null;
    if (stale && !saving) loadSettings();
  });
  return loading;
}

/** Whether this browser runs on the PC Candela runs on (others may not change settings). */
export const here = () => status.value?.this_pc !== false;

/** Whether optional module `id` is installed; true for a service from before modules. @param {string} id */
export function optional(id) {
  const mods = settings.value?.optional_modules;
  return !Array.isArray(mods) || mods.includes(id);
}

/** @param {unknown} a @param {unknown} b */
export const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);

/** @param {any} obj @param {readonly string[]} path */
const getPath = (obj, path) => path.reduce((o, k) => (o == null ? undefined : o[k]), obj);

/** A copy of `obj` with `value` at `path`. @param {any} obj @param {readonly string[]} path @param {unknown} value @returns {any} */
function withPath(obj, path, value) {
  const [k, ...rest] = path;
  const base = isObj(obj) ? obj : {};
  return { ...base, [k]: rest.length ? withPath(base[k], rest, value) : clone(value) };
}

/** The merge patch that sets one field: `{ sensors: { hwmon: false } }`. @param {readonly string[]} path @param {unknown} value */
const patchOf = (path, value) => withPath({}, path, value);

/* ─── The state of each row ─── */

/**
 * A row's state: saving, saved (for a moment), not saved (`message` says why),
 * or `note`: what the service said about the change, until the next one.
 * @typedef {{ state: '' | 'saving' | 'saved' | 'failed' | 'note', message: string }} RowState
 */

/** The rows' states, by row id. */
export const rows = signal(/** @type {Record<string, RowState>} */ ({}));
/** @type {Map<string, number>} */
const fading = new Map();

/** @param {string} id @param {RowState['state']} state @param {string} [message] */
function setRow(id, state, message = '') {
  clearTimeout(fading.get(id));
  const next = { ...rows.value };
  if (state || message) next[id] = { state, message };
  else delete next[id];
  rows.value = next;
  if (state === 'saved' && !message) {
    fading.set(id, window.setTimeout(() => {
      if (rows.value[id]?.state === 'saved') setRow(id, '');
    }, 2500));
  }
}

/** @param {string} id @returns {RowState} */
export const rowState = (id) => rows.value[id] ?? { state: '', message: '' };

/**
 * Runs a change for a row: "Saving…" on it meanwhile, then "Saved" and a toast
 * saying `done`, with Undo when `undo` is given; or "Not saved" and why, on the
 * row and in a toast.
 * @param {string | string[]} ids  The row, or the rows of an Apply.
 * @param {() => Promise<unknown>} fn
 * @param {{ done?: string | ((result: any) => string), undo?: () => unknown, note?: (result: any) => string }} [opts]
 * @returns {Promise<boolean>} Whether it was saved.
 */
export async function save(ids, fn, { done, undo, note } = {}) {
  const list = Array.isArray(ids) ? ids : [ids];
  for (const id of list) setRow(id, 'saving');
  let result;
  try {
    result = await fn();
  } catch (e) {
    const why = e instanceof Error ? e.message : String(e);
    for (const id of list) setRow(id, 'failed', why);
    toast(t('notSavedWhy', { why }), { kind: 'error' });
    return false;
  }
  const said = note?.(result) || '';
  for (const id of list) setRow(id, said ? 'note' : 'saved', said);
  const text = typeof done === 'function' ? done(result) : done;
  if (text) toast(text, undo ? { kind: 'ok', undo: () => { void undo(); } } : { kind: 'ok' });
  return true;
}

/* ─── Changes to /api/settings ─── */

/** What the service says after a change: notes from a scan, a restart it needs. @param {any} res */
function serviceNote(res) {
  const notes = Array.isArray(res?.notes) ? res.notes.filter((n) => typeof n === 'string') : [];
  if (res?.restart_required) notes.unshift(t('restartLater'));
  return notes.join(' ');
}

/** What else follows a change of the settings at `paths`. @param {readonly (readonly string[])[]} paths */
function follow(paths) {
  refreshStatus();
  const tops = new Set(paths.map((p) => p[0]));
  const b = settings.value?.brightness;
  if (tops.has('brightness') && typeof b === 'number') nowBlock.setBrightness(b);
  if (['demo', 'hid', 'experimental_drivers', 'openrgb'].some((k) => tops.has(k))) {
    loadDevices(true).catch(() => {});
    loadLayout(true).catch(() => {});
  }
}

/** @param {readonly string[]} path @param {unknown} value */
function show(path, value) {
  if (settings.value) settings.value = withPath(settings.value, path, value);
}

/**
 * Changes one setting at once: the page shows the new value, the service gets
 * the field alone (JSON merge patch), and a toast says `said(value)` with Undo,
 * which sends the value before. Not saved, the value before comes back.
 * @param {string} id  The row.
 * @param {readonly string[]} path  `['fps']`, `['sensors', 'hwmon']`.
 * @param {unknown} value
 * @param {{ said?: (value: any) => string, undo?: boolean, after?: () => unknown }} [opts]  `after`: called once
 *   it is saved, after Undo too.
 * @returns {Promise<boolean>}
 */
export async function setSetting(id, path, value, { said, undo = true, after } = {}) {
  const before = clone(getPath(settings.value, path));
  if (same(before, value)) return true;
  show(path, value);
  saving++;
  const mine = ++changes;
  newest.set(path.join('.'), mine);
  const ok = await save(id, async () => {
    const res = await api.patch('/api/settings', patchOf(path, value));
    follow([path]);
    return res;
  }, {
    done: said?.(value),
    undo: undo ? () => setSetting(id, path, before, { said, undo: false, after }) : undefined,
    note: serviceNote,
  });
  saving--;
  // Not saved, the value before comes back, unless the field was changed again since: that change's value stands.
  if (!ok && newest.get(path.join('.')) === mine) show(path, before);
  if (ok) after?.();
  if (!saving) loadSettings();
  return ok;
}

/* ─── Changes that wait for Apply ─── */

/**
 * The groups of settings whose change restarts part of the service, so they
 * wait for Apply: what Apply restarts, and what the toast says once it has.
 */
export const GROUPS = /** @type {Record<string, { restarts: string, done: string }>} */ ({
  bind: {
    restarts: t('bindRestarts'),
    done: t('bindDone'),
  },
  sensors: {
    restarts: t('sensorsRestarts'),
    done: t('sensorsDone'),
  },
  games: {
    restarts: t('gamesRestarts'),
    done: t('gamesDone'),
  },
  openrgb: {
    restarts: t('openrgbRestarts'),
    done: t('openrgbDone'),
  },
});

/** @typedef {{ path: readonly string[], value: unknown, row: string }} Waiting */

/** Changes waiting for Apply: group → field ("sensors.hwmon") → the change. */
export const waiting = signal(/** @type {Record<string, Record<string, Waiting>>} */ ({}));
/** The group being applied, '' when none. */
export const applying = signal('');

// Waiting changes outlive the page (they are there when it opens again), not the tab.
guardUnsaved((to) => (to === null && Object.keys(waiting.value).length ? t('waitingApply') : null));

/**
 * A change that waits for Apply. Back to the saved value, it waits no more.
 * @param {string} group  A key of GROUPS.
 * @param {string} id  The row.
 * @param {readonly string[]} path
 * @param {unknown} value
 */
export function stage(group, id, path, value) {
  const key = path.join('.');
  const fields = { ...(waiting.value[group] ?? {}) };
  if (same(getPath(settings.value, path), value)) delete fields[key];
  else fields[key] = { path, value: clone(value), row: id };
  const next = { ...waiting.value };
  if (Object.keys(fields).length) next[group] = fields;
  else delete next[group];
  waiting.value = next;
}

/** The value a row shows: a change waiting for Apply, else the saved one. @param {readonly string[]} path */
export function value(path) {
  const key = path.join('.');
  for (const fields of Object.values(waiting.value)) if (key in fields) return fields[key].value;
  return getPath(settings.value, path);
}

/** The group a row's change waits in, '' without one. @param {string} id */
export const waitingGroup = (id) => Object.keys(waiting.value).find((g) => Object.values(waiting.value[g]).some((w) => w.row === id)) ?? '';

/** Drops a group's waiting changes: the rows show the saved values again. @param {string} group */
export function cancel(group) {
  const next = { ...waiting.value };
  delete next[group];
  waiting.value = next;
}

/**
 * Sends a group's waiting changes in one change, so what it restarts restarts
 * once; the toast's Undo sends the values before (and restarts it again).
 * @param {string} group
 * @param {Waiting[]} [list]  The changes (the group's waiting ones by default).
 * @param {boolean} [undo]
 */
export async function apply(group, list = Object.values(waiting.value[group] ?? {}), undo = true) {
  if (!list.length || applying.value) return false;
  const before = list.map((w) => ({ ...w, value: clone(getPath(settings.value, w.path)) }));
  let patch = {};
  for (const w of list) patch = withPath(patch, w.path, w.value);
  applying.value = group;
  saving++;
  changes++;
  const info = GROUPS[group];
  const ok = await save([...new Set(list.map((w) => w.row))], async () => {
    const res = await api.patch('/api/settings', patch);
    for (const w of list) show(w.path, w.value);
    cancel(group);
    follow(list.map((w) => w.path));
    return res;
  }, {
    done: undo ? info?.done : t('undone', { done: info?.done ?? t('applied') }),
    undo: undo ? () => apply(group, before, false) : undefined,
    note: serviceNote,
  });
  saving--;
  applying.value = '';
  if (!saving) loadSettings();
  return ok;
}

/* ─── Command-line options ─── */

/**
 * What this run uses instead of the saved value, when a command-line option
 * decides it (`effective` in GET /api/settings); '' when the saved value counts.
 * It goes into help texts, so servers are said without their addresses.
 * @param {string} key  A top-level setting: bind, fps, demo, hid…
 */
export function effectiveText(key) {
  const s = settings.value;
  const eff = s?.effective;
  if (!isObj(eff) || !(key in eff)) return '';
  const e = eff[key];
  // The servers this run uses are the saved ones that are switched on.
  const saved = Array.isArray(s?.[key]) ? s[key].filter((/** @type {any} */ x) => x?.enabled !== false) : s?.[key];
  if (same(e, saved)) return '';
  if (typeof e === 'boolean') return t('forThisRun', { state: e ? t('on') : t('off') });
  if (Array.isArray(e)) return t('runUsesServers', { list: e.length ? e.map((x) => `${DOTS}:${x.port}`).join(', ') : t('noServers') });
  return t('runUses', { v: String(e) });
}
