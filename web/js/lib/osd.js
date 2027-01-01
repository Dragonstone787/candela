// @ts-check
// The on-screen display (no DOM): the entries of a metrics layer and their styles
// and rules, where a layer sits on the screen (as the overlay places it), and the
// status in words. The contract is `GET /api/osd`.

import { isObj } from './util.js';
import { messages } from './i18n.js';
import { hotkeyText } from './hotkey.js';
import { missingText } from './reading-names.js';

/** The words it gives the page, in one place for translations. */
const t = messages('osd.lib', {
  // A layer's kind.
  'kind.metrics': 'Metrics',
  'kind.now_playing': 'Now playing',
  'kind.volume': 'Volume',
  'kind.notifications': 'Notifications',
  'kind.newer': 'From a newer Candela',
  // The name of the layer a new Candela starts with.
  performance: 'Performance',
  // The nine points of the screen.
  'anchor.top_left': 'Top left',
  'anchor.top': 'Top',
  'anchor.top_right': 'Top right',
  'anchor.left': 'Left',
  'anchor.center': 'Centre',
  'anchor.right': 'Right',
  'anchor.bottom_left': 'Bottom left',
  'anchor.bottom': 'Bottom',
  'anchor.bottom_right': 'Bottom right',
  // A rule's comparison.
  'op.>': 'above',
  'op.>=': 'at least',
  'op.<': 'below',
  'op.<=': 'at most',
  'op.=': 'equal to',
  'op.!=': 'not',
  // "Above 1000 km/h: value #ff4040, bold"
  rule: '{op} {n}{unit}: {what}',
  ruleValue: 'value {colour}',
  ruleLabel: 'label {colour}',
  ruleUnit: 'unit {colour}',
  ruleBold: 'bold',
  ruleNotBold: 'not bold',
  ruleNoChange: 'no change',
  // A layer's line: "7 items · Top left".
  items: { one: '{n} item', other: '{n} items' },
  whilePlays: 'While something plays',
  perSong: '{n} s per song',
  allTheTime: 'All the time',
  perChange: '{n} s per change',
  alerts: 'Candela’s alerts',
  windows: 'Windows’ notifications',
  alertsAndWindows: 'Candela’s alerts and Windows’ notifications',
  nothing: 'Nothing',
  summary: '{what} · {where}',
  // The display's state.
  preview: 'Preview: {n} s',
  off: 'Off',
  hiddenKey: 'Hidden: press {key} to show it',
  hidden: 'Hidden by its key',
  waitFullscreen: 'Waiting for a fullscreen window',
  waitListed: 'Waiting for a program it is named for',
  notOver: 'Not over the window in front',
  onScreen: 'On screen',
  starting: 'Starting',
  notOnScreen: 'Not on screen',
  // The frame rate.
  rtss: 'RivaTuner Statistics Server', // i18n-ignore
  etw: 'Windows’ graphics events',
  fps: '{fps} fps',
  fpsLows: '{fps} fps (1% low {low1}, 0.1% low {low01})',
  fpsIn: '{rate} in {process}',
  fpsFrom: '{rate}, from {source}',
  nothingInFront: 'Nothing presenting in front',
  notMeasuring: 'Not measuring: nothing needs the frame rate now',
  needsRights: 'Needs RTSS or administrator rights',
  etwFailed: 'Windows’ graphics events failed',
  refused: 'A game’s anti-cheat may refuse it',
  notInRtss: 'RTSS doesn’t measure the program in front',
  whenNeeded: 'Starts when needed',
  // How a group's layers follow one another.
  'dir.down': 'Down',
  'dir.up': 'Up',
  'dir.right': 'Right',
  'dir.left': 'Left',
  'dirTitle.down': 'Under each other',
  'dirTitle.up': 'Above each other',
  'dirTitle.right': 'Side by side',
  'dirTitle.left': 'Side by side, from the right',
  // Over which programs.
  likeGroup: 'Like its group: {when}',
  everyProgram: 'Every program',
  inGames: 'Fullscreen and games',
  noProgram: 'No program yet',
  onlyIn: 'Only in {name}',
  onlyInMore: { one: 'Only in {name} and {n} more', other: 'Only in {name} and {n} more' },
  notIn: 'Not in {name}',
  notInMore: { one: 'Not in {name} and {n} more', other: 'Not in {name} and {n} more' },
  layers: { one: '{n} layer', other: '{n} layers' },
  groups: { one: '{n} group', other: '{n} groups' },
  groupSummary: '{layers} · {dir} · {where}',
  groupSummaryGroups: '{layers} · {groups} · {dir} · {where}',
  subSummary: '{layers} · {dir}',
  // The backgrounds to start from.
  'preset.plate': 'Dark plate',
  'preset.glass': 'Glass',
  'preset.solid': 'Solid',
  'preset.bare': 'Bare text',
});

/** A layer's kind in words. @param {string} kind */
export const kindName = (kind) => (kind in LAYER_KINDS ? t(/** @type {any} */ (`kind.${kind}`)) : t('kind.newer'));

/** The names the service gives its own layers (candela-daemon/src/osd/config.rs), by kind. */
const FIRST_NAMES = /** @type {Record<string, string>} */ ({ metrics: 'Performance', now_playing: 'Now playing', volume: 'Volume', notifications: 'Notifications' });
/** A layer's name: the one the user gave it, or one of the service's own in the language on show. @param {any} l */
export const layerName = (l) => (!l.name ? kindName(l.kind) : FIRST_NAMES[l.kind] !== l.name ? l.name : l.kind === 'metrics' ? t('performance') : kindName(l.kind));
/** A point of the screen in words (an unknown one is the top left). @param {string} anchor */
export const anchorName = (anchor) => t(/** @type {any} */ (`anchor.${ANCHORS.some(([k]) => k === anchor) ? anchor : 'top_left'}`));
/** A rule's comparison in words. @param {string} op */
export const opName = (op) => t(/** @type {any} */ (`op.${RULE_OPS.some(([o]) => o === op) ? op : '>'}`));
/** A group's direction in words, and its longer title. @param {string} dir */
export const directionName = (dir) => t(/** @type {any} */ (`dir.${DIRECTIONS.some(([k]) => k === dir) ? dir : 'down'}`));
/** @param {string} dir */
export const directionTitle = (dir) => t(/** @type {any} */ (`dirTitle.${DIRECTIONS.some(([k]) => k === dir) ? dir : 'down'}`));
/** A background preset's name. @param {string} key */
export const presetName = (key) => t(/** @type {any} */ (`preset.${key}`));

/* ─── What a metrics layer shows ─── */

/**
 * An entry of a layer's `metrics`, for the list: a built-in metric (by id, or
 * `{metric, label?, style?, rules?}`), a signal (`{signal, ...}`), or something a
 * newer version wrote, which is kept as it is.
 * @typedef {{ label?: string, unit?: string, decimals?: number, style?: Record<string, any>, rules?: any[] }} EntryOwn
 * @typedef {({ kind: 'builtin', id: string, def: any } & EntryOwn) | ({ kind: 'signal', signal: string } & EntryOwn) | { kind: 'other', raw: unknown }} MetricEntry
 */

/**
 * @param {unknown} m  One entry of a layer's `metrics`.
 * @param {any[]} catalog  `metrics` of `GET /api/osd`.
 * @returns {MetricEntry}
 */
export function metricEntry(m, catalog) {
  const own = (o) => ({
    ...(typeof o.label === 'string' ? { label: o.label } : {}),
    ...(typeof o.unit === 'string' ? { unit: o.unit } : {}),
    ...(typeof o.decimals === 'number' ? { decimals: o.decimals } : {}),
    ...(isObj(o.style) ? { style: o.style } : {}),
    ...(Array.isArray(o.rules) ? { rules: o.rules } : {}),
  });
  if (typeof m === 'string') {
    const def = catalog.find((d) => d?.id === m);
    return def ? { kind: 'builtin', id: m, def } : { kind: 'other', raw: m };
  }
  if (isObj(m) && typeof m.metric === 'string' && m.signal === undefined) {
    const def = catalog.find((d) => d?.id === m.metric);
    return def ? { kind: 'builtin', id: m.metric, def, ...own(m) } : { kind: 'other', raw: m };
  }
  if (isObj(m) && typeof m.signal === 'string' && m.metric === undefined) {
    return { kind: 'signal', signal: m.signal, ...own(m) };
  }
  return { kind: 'other', raw: m };
}

/** Whether an item's style changes nothing (every text linked to the text style). @param {unknown} style */
export const isLinked = (style) => !isObj(style) || Object.values(style).every((v) => v === undefined || v === null);

/**
 * An entry written back the way the service stores it: a built-in metric with
 * nothing of its own as its plain id; unset fields left out.
 * @param {MetricEntry} e
 * @returns {unknown}
 */
export function packEntry(e) {
  if (e.kind === 'other') return e.raw;
  /** @type {Record<string, any>} */
  const out = e.kind === 'builtin' ? { metric: e.id } : { signal: e.signal };
  if (e.label) out.label = e.label;
  if (e.kind === 'signal') {
    if (e.unit) out.unit = e.unit;
    if (typeof e.decimals === 'number') out.decimals = e.decimals;
  }
  if (!isLinked(e.style)) {
    out.style = Object.fromEntries(Object.entries(e.style || {}).filter(([, v]) => v !== undefined && v !== null));
  }
  if (e.rules?.length) out.rules = e.rules;
  if (e.kind === 'builtin' && Object.keys(out).length === 1) return e.id;
  return out;
}

/**
 * Ready-made lists for a metrics layer: what it shows, and whether in one line.
 * The words are `preset` texts of the page's items (pages/osd/items.js).
 */
export const ITEM_PRESETS = Object.freeze([
  { id: 'fps', line: false, metrics: ['fps'] },
  { id: 'compact', line: false, metrics: ['fps', 'gpu_temp', 'cpu_temp'] },
  { id: 'line', line: true, metrics: ['fps', 'gpu_temp', 'gpu_load', 'cpu_temp', 'cpu_load', 'ram_used'] },
  { id: 'standard', line: false, metrics: ['fps', 'frame_time', 'gpu_temp', 'gpu_load', 'cpu_temp', 'cpu_load', 'ram_used'] },
  { id: 'full', line: false, metrics: ['fps', 'frame_time', 'fps_low_1', 'fps_low_01', 'frame_graph', 'gpu_temp', 'gpu_load', 'gpu_clock', 'gpu_power', 'gpu_vram',
    'cpu_temp', 'cpu_load', 'cpu_clock', 'cpu_power', 'ram_used'] },
]);

/** The built-in metric an entry of `metrics` shows, or ''. @param {any} m */
const builtinOf = (m) => (typeof m === 'string' ? m : isObj(m) && typeof m.metric === 'string' && m.signal === undefined ? m.metric : '');

/**
 * A metrics layer showing a ready-made list: the metrics this service knows, an
 * item it already had with its own label, style and rules. Its place, size and
 * background stay.
 * @param {any} layer @param {(typeof ITEM_PRESETS)[number]} preset @param {any[]} catalog  `metrics` of `GET /api/osd`.
 */
export function withPreset(layer, preset, catalog) {
  const had = Array.isArray(layer.metrics) ? layer.metrics : [];
  const metrics = preset.metrics.filter((id) => catalog.some((d) => d?.id === id)).map((id) => had.find((m) => builtinOf(m) === id) ?? id);
  return { ...layer, line: preset.line, metrics };
}

/** Which ready-made list a layer shows, or ''. @param {any} layer @param {any[]} catalog */
export function presetShown(layer, catalog) {
  const ids = (Array.isArray(layer?.metrics) ? layer.metrics : []).map(builtinOf);
  const same = (/** @type {(typeof ITEM_PRESETS)[number]} */ p) => {
    const want = p.metrics.filter((id) => catalog.some((d) => d?.id === id));
    return !!layer?.line === p.line && want.length === ids.length && want.every((id, i) => id === ids[i]);
  };
  return ids.length ? ITEM_PRESETS.find(same)?.id ?? '' : '';
}

/**
 * Moves one entry of a list; a new list.
 * @template T
 * @param {T[]} list
 * @param {number} from
 * @param {number} to
 * @returns {T[]}
 */
export function moveItem(list, from, to) {
  const out = [...list];
  if (from < 0 || from >= out.length) return out;
  const [item] = out.splice(from, 1);
  out.splice(Math.max(0, Math.min(out.length, to)), 0, item);
  return out;
}

/** The comparisons of a rule, as the service writes them, and in words. */
export const RULE_OPS = [['>', 'above'], ['>=', 'at least'], ['<', 'below'], ['<=', 'at most'], ['=', 'equal to'], ['!=', 'not']];

/**
 * A rule in words: "Above 1000 km/h: value #ff4040, bold".
 * @param {{ op?: string, value?: number, style?: Record<string, any> }} rule
 * @param {string} [unit]
 */
export function ruleText(rule, unit = '') {
  const op = opName(String(rule?.op));
  const n = typeof rule?.value === 'number' ? String(rule.value) : '?';
  const s = isObj(rule?.style) ? rule.style : {};
  const what = [
    s.value_color && t('ruleValue', { colour: s.value_color }), s.label_color && t('ruleLabel', { colour: s.label_color }),
    s.unit_color && t('ruleUnit', { colour: s.unit_color }), s.bold === true && t('ruleBold'), s.bold === false && t('ruleNotBold'),
  ].filter(Boolean);
  return t('rule', { op: `${op[0].toUpperCase()}${op.slice(1)}`, n, unit: unit ? ` ${unit}` : '', what: what.length ? what.join(', ') : t('ruleNoChange') });
}

/**
 * The style an item's texts end up with: the text style, then the item's own,
 * then the first rule that holds for `value` (as the service works it out).
 * @param {Record<string, any>} base  `settings.style`.
 * @param {Record<string, any> | undefined} own
 * @param {any[] | undefined} rules
 * @param {number | undefined} value
 */
export function resolvedStyle(base, own, rules, value) {
  const out = { ...base };
  const apply = (s) => { for (const [k, v] of Object.entries(isObj(s) ? s : {})) if (v !== undefined && v !== null) out[k] = v; };
  apply(own);
  if (typeof value === 'number' && Number.isFinite(value)) {
    const hit = (rules || []).find((r) => {
      const t = Number(r?.value);
      switch (r?.op) {
        case '>': return value > t;
        case '>=': return value >= t;
        case '<': return value < t;
        case '<=': return value <= t;
        case '=': return Math.abs(value - t) < 1e-6 * Math.max(1, Math.abs(t));
        case '!=': return Math.abs(value - t) >= 1e-6 * Math.max(1, Math.abs(t));
        default: return false;
      }
    });
    if (hit) apply(hit.style);
  }
  return out;
}

/* ─── Layers and where they sit ─── */

/** The nine points a layer is placed by, as a 3 × 3 grid. */
export const ANCHORS = [
  ['top_left', 'Top left'], ['top', 'Top'], ['top_right', 'Top right'],
  ['left', 'Left'], ['center', 'Centre'], ['right', 'Right'],
  ['bottom_left', 'Bottom left'], ['bottom', 'Bottom'], ['bottom_right', 'Bottom right'],
];
/** @param {string} a  0 start, 1 middle, 2 end, along x and y. */
function sides(a) {
  const i = Math.max(0, ANCHORS.findIndex(([k]) => k === a));
  return [i % 3, Math.floor(i / 3)];
}

/**
 * The monitor a layer's `monitor` means: by its lasting id, or by its number
 * (`\\.\DISPLAY2`) as older settings have it; undefined when it isn't connected.
 * @param {string | undefined} id
 * @param {any[]} monitors  `monitors` of `GET /api/osd`.
 */
export function monitorOf(id, monitors) {
  return id ? monitors.find((m) => m.id === id) || monitors.find((m) => m.device === id) : undefined;
}

/**
 * A monitor that isn't connected, in a word: the model in its id
 * (`\\?\DISPLAY#DELA0F8#…` is DELA0F8), else its number.
 * @param {string} id
 */
export function monitorWord(id) {
  return /^\\\\\?\\[^#]+#([^#]+)#/.exec(id)?.[1] || id.replace(/^\\\\\.\\/, '');
}

/**
 * Where a layer's top-left corner goes on a screen (as the overlay places it):
 * `offset` from the anchor, inwards from a corner or edge; along an axis where the
 * anchor is in the middle, positive is right or down. Kept on the screen.
 * @param {string} anchor
 * @param {number[]} offset  [x, y] in pixels at 100 %.
 * @param {{ width: number, height: number }} size  The layer at 100 %.
 * @param {{ width: number, height: number }} screen
 * @returns {{ x: number, y: number }}
 */
export function layerPosition(anchor, offset, size, screen) {
  const [sx, sy] = sides(anchor);
  const [dx, dy] = Array.isArray(offset) ? offset.map((v) => Number(v) || 0) : [0, 0];
  const along = (side, len, room, d) => (side === 0 ? d : side === 2 ? room - len - d : Math.trunc((room - len) / 2) + d);
  const keep = (v, len, room) => (room - len >= 0 ? Math.min(Math.max(v, 0), room - len) : 0);
  return {
    x: keep(along(sx, size.width, screen.width, dx), size.width, screen.width),
    y: keep(along(sy, size.height, screen.height, dy), size.height, screen.height),
  };
}

/**
 * The anchor and offset that put a layer whose top-left corner is at (x, y) there:
 * the anchor of the third of the screen its middle is in (so it keeps its place
 * from the nearer edges when the resolution changes).
 * @param {number} x
 * @param {number} y
 * @param {{ width: number, height: number }} size
 * @param {{ width: number, height: number }} screen
 * @returns {{ anchor: string, offset: number[] }}
 */
export function anchorFor(x, y, size, screen) {
  const third = (mid, room) => (mid < room / 3 ? 0 : mid > (2 * room) / 3 ? 2 : 1);
  const sx = third(x + size.width / 2, screen.width);
  const sy = third(y + size.height / 2, screen.height);
  const off = (side, v, len, room) => Math.round(side === 0 ? v : side === 2 ? room - len - v : v - Math.trunc((room - len) / 2));
  return {
    anchor: ANCHORS[sy * 3 + sx][0],
    offset: [off(sx, x, size.width, screen.width), off(sy, y, size.height, screen.height)],
  };
}

/** The gap from an edge a layer gets when it had none there. */
export const EDGE_GAP = 16;

/**
 * The distance after the point changed from `from` to `to`: 0 along an axis that
 * is in the middle now; along one at an edge the distance it had if it was at an
 * edge before too, else {@link EDGE_GAP}.
 * @param {string} from
 * @param {string} to
 * @param {number[]} [offset]
 * @returns {number[]}
 */
export function offsetFor(from, to, offset) {
  const [was, now] = [sides(from), sides(to)];
  const o = Array.isArray(offset) ? offset : [];
  const one = (/** @type {number} */ i) => (now[i] === 1 ? 0 : was[i] === 1 ? EDGE_GAP : Number(o[i]) || 0);
  return [one(0), one(1)];
}

/* ─── The preview: the whole screen, or a close-up at real size ─── */

/**
 * @typedef {{ x: number, y: number, width: number, height: number }} Rect
 * @typedef {{ width: number, height: number, scale?: number }} Screen  In its own pixels; `scale` is Windows' display scaling.
 */

/** Windows' display scaling of a screen (1.5 = 150 %), 1 where unknown. @param {Screen} screen */
export const screenScale = (screen) => (Number.isFinite(screen?.scale) && screen.scale > 0 ? screen.scale : 1);

/**
 * Where a layer is on its screen, in the screen's pixels, as the overlay puts it:
 * its size and its offset grow with the screen's display scaling.
 * @param {{ anchor?: string, offset?: number[] }} layer
 * @param {{ width: number, height: number }} size  The layer at 100 % (`X-Candela-Size`).
 * @param {Screen} screen
 * @returns {Rect}
 */
export function layerRect(layer, size, screen) {
  const s = screenScale(screen);
  const width = Math.round(size.width * s);
  const height = Math.round(size.height * s);
  const offset = Array.isArray(layer?.offset) ? layer.offset.map((v) => Math.round((Number(v) || 0) * s)) : [0, 0];
  return { ...layerPosition(layer?.anchor, offset, { width, height }, screen), width, height };
}

/**
 * The anchor and offset (at 100 %) that put a layer whose top-left corner is at
 * (x, y) of its screen there: `anchorFor` on a screen with display scaling.
 * @param {number} x
 * @param {number} y
 * @param {{ width: number, height: number }} size  The layer at 100 %.
 * @param {Screen} screen
 * @returns {{ anchor: string, offset: number[] }}
 */
export function placeAt(x, y, size, screen) {
  const s = screenScale(screen);
  const { anchor, offset } = anchorFor(x, y, { width: Math.round(size.width * s), height: Math.round(size.height * s) }, screen);
  return { anchor, offset: offset.map((v) => Math.round(v / s)) };
}

/* ─── The preview's zoom ─── */

/** The most the preview zooms in, as a share of real size (one pixel of the screen on one pixel of this one). */
export const ZOOM_MAX = 4;
/** The zoom buttons' stops between fitting the whole screen and the most, as shares of real size. */
export const ZOOM_STOPS = [0.1, 0.125, 0.25, 1 / 3, 0.5, 2 / 3, 1, 1.5, 2, 3, 4];

/**
 * @typedef {{ k: number, x: number, y: number }} Zoom  `k` CSS pixels per screen
 *   pixel; (`x`, `y`) the screen's point at the stage's top-left corner.
 */

/**
 * The zoom that shows the whole screen in the stage (CSS pixels per screen pixel).
 * @param {{ width: number, height: number }} stage  CSS pixels.
 * @param {Screen} screen
 */
export const fitZoom = (stage, screen) => (screen.width > 0 && screen.height > 0
  ? Math.max(0, Math.min(stage.width / screen.width, stage.height / screen.height)) : 0);

/** The zoom at real size: a pixel of the screen on a pixel of this one. @param {number} [dpr]  `devicePixelRatio`. */
export const realZoom = (dpr = 1) => 1 / (dpr > 0 ? dpr : 1);

/**
 * A zoom kept between fitting the whole screen and `ZOOM_MAX` of real size (at
 * least fit, on a screen too small for that).
 * @param {number} k @param {number} fit @param {number} real
 */
export function clampZoom(k, fit, real) {
  const max = Math.max(fit, real * ZOOM_MAX);
  return Number.isFinite(k) ? Math.min(Math.max(k, fit), max) : fit;
}

/**
 * The zoom buttons' next stop in (`dir` > 0) or out: fit, the stops of real size
 * between, and the most.
 * @param {number} k @param {number} dir @param {number} fit @param {number} real
 */
export function stepZoom(k, dir, fit, real) {
  const max = Math.max(fit, real * ZOOM_MAX);
  const stops = [fit, ...ZOOM_STOPS.map((s) => s * real).filter((v) => v > fit * 1.001 && v < max / 1.001), max];
  if (dir > 0) return stops.find((v) => v > k * 1.001) ?? max;
  return stops.reverse().find((v) => v < k / 1.001) ?? fit;
}

/**
 * The zoom after a turn of the wheel by `delta` pixels (down: out), or a pinch on
 * a touchpad (which comes as the wheel with Ctrl, in smaller steps).
 * @param {number} k @param {number} delta @param {boolean} [pinch]
 */
export const wheelZoom = (k, delta, pinch = false) => k * Math.exp(-delta * (pinch ? 0.01 : 0.0015));

/** The most "Layer" zooms in, as a share of real size: readable, not blown up. */
export const LAYER_ZOOM_MAX = 2;

/**
 * The zoom that makes a layer readable ("Layer"): the layer at most `share` of
 * the stage either way, at most `LAYER_ZOOM_MAX` of real size, never below
 * fitting the whole screen.
 * @param {{ width: number, height: number }} rect  The layer on the screen.
 * @param {{ width: number, height: number }} stage  CSS pixels.
 * @param {number} fit @param {number} real
 * @param {number} [share]
 */
export function layerZoom(rect, stage, fit, real, share = 0.6) {
  const k = Math.min((stage.width * share) / Math.max(1, rect.width), (stage.height * share) / Math.max(1, rect.height), real * LAYER_ZOOM_MAX);
  return clampZoom(Math.max(k, fit), fit, real);
}

/**
 * When the preview zooms to the selected layer or group by itself ("Layer"
 * mode; "Fit" leaves the view to the user). One place decides, so the zoom
 * lands once and only on what is selected, whatever else changes meanwhile
 * (pictures arriving late, another client's save, the stage's size):
 *
 * - `chose(key)`: the user selected `key` ('' none): it is zoomed to once its
 *   size is known.
 * - `seen(key)`: the selection's key as the page now has it, after any change:
 *   a key that changed under it (its layer went into a group, it was removed
 *   and another took its place) is zoomed to; the same key isn't again.
 * - `moved(key)`: the user zoomed or moved the view: nothing waits, and nothing
 *   comes back to `key` until it is chosen again.
 * - `resized(key)`: the stage changed size, or the layer so much that it no longer
 *   fits the view: a view the zoom placed is placed again.
 * - `take(key, ready)`: whether to zoom to `key` now (its size known, the stage
 *   laid out, no drag under way); a yes is the zoom done.
 */
export class LayerFocus {
  /** @param {boolean} [on] */
  constructor(on = true) {
    this.on = on;
    /** The key waiting for its zoom, or ''. */
    this.want = '';
    /** The key the selection had when the view was last decided. */
    this.done = '';
    /** Whether the view is still where the zoom put it. */
    this.placed = false;
  }

  /** @param {boolean} on @param {string} key */
  setMode(on, key) {
    this.on = on;
    this.want = on ? key : '';
    this.done = on ? '' : key;
    this.placed = false;
  }

  /** @param {string} key */
  chose(key) {
    this.done = '';
    this.placed = false;
    this.want = this.on ? key : '';
  }

  /** @param {string} key */
  seen(key) {
    if (!key) { this.want = ''; return; }
    if (this.on && key !== this.done && key !== this.want) this.want = key;
  }

  /** @param {string} key */
  moved(key) {
    this.want = '';
    this.done = key;
    this.placed = false;
  }

  /** @param {string} key */
  resized(key) {
    if (this.on && key && key === this.done && this.placed) this.want = key;
  }

  /** @param {string} key @param {boolean} ready */
  take(key, ready) {
    if (!this.on || !key || this.want !== key || !ready) return false;
    this.want = '';
    this.done = key;
    this.placed = true;
    return true;
  }
}

/**
 * A view kept on the screen: along an axis where the screen is smaller than the
 * stage it is centred, elsewhere it looks at most `margin` CSS pixels past an
 * edge, so that edge shows.
 * @param {Zoom} view
 * @param {{ width: number, height: number }} stage  CSS pixels.
 * @param {Screen} screen
 * @param {number} [margin]  CSS pixels.
 * @returns {Zoom}
 */
export function placeView(view, stage, screen, margin = 0) {
  const k = view.k > 0 ? view.k : 1;
  const along = (p, room, len) => {
    const seen = room / k;
    if (len * k <= room + 0.5) return -(seen - len) / 2;
    const m = margin / k;
    return Math.min(Math.max(p, -m), len - seen + m);
  };
  return { k, x: along(view.x, stage.width, screen.width), y: along(view.y, stage.height, screen.height) };
}

/**
 * The view at zoom `k` that keeps the point of the screen under `at` (CSS pixels
 * from the stage's top-left corner) where it is: zooming around the pointer.
 * @param {Zoom} view
 * @param {number} k
 * @param {{ x: number, y: number }} at
 * @param {{ width: number, height: number }} stage
 * @param {Screen} screen
 * @param {number} [margin]
 * @returns {Zoom}
 */
export function zoomAround(view, k, at, stage, screen, margin = 0) {
  const sx = view.x + at.x / view.k;
  const sy = view.y + at.y / view.k;
  return placeView({ k, x: sx - at.x / k, y: sy - at.y / k }, stage, screen, margin);
}

/**
 * The view at zoom `k` centred on a point of the screen.
 * @param {number} k @param {{ x: number, y: number }} p  Screen pixels.
 * @param {{ width: number, height: number }} stage @param {Screen} screen @param {number} [margin]
 * @returns {Zoom}
 */
export const viewCentredOn = (k, p, stage, screen, margin = 0) => placeView({ k, x: p.x - stage.width / k / 2, y: p.y - stage.height / k / 2 }, stage, screen, margin);

/** Whether a view is zoomed in past fitting the whole screen. @param {number} k @param {number} fit */
export const zoomedIn = (k, fit) => k > fit * 1.005;

/** A zoom in words, as a share of real size: "42 %". @param {number} k @param {number} real */
export const zoomText = (k, real) => `${Math.round((k / (real > 0 ? real : 1)) * 100)} %`;

/**
 * What the preview remembers of a view, per screen: `fit`, or the zoom as a share
 * of real size and the middle of the view as shares of the screen.
 * @param {Zoom} view @param {boolean} fit @param {{ width: number, height: number }} stage @param {Screen} screen @param {number} real
 * @returns {{ fit: true } | { zoom: number, cx: number, cy: number }}
 */
export function savedView(view, fit, stage, screen, real) {
  if (fit) return { fit: true };
  const r = (v) => Math.round(v * 10000) / 10000;
  return {
    zoom: r(view.k / real),
    cx: r((view.x + stage.width / view.k / 2) / screen.width),
    cy: r((view.y + stage.height / view.k / 2) / screen.height),
  };
}

/**
 * A remembered view back (`savedView`), kept on the screen; `null` for fit or
 * anything that isn't one.
 * @param {unknown} saved @param {number} fit @param {{ width: number, height: number }} stage @param {Screen} screen @param {number} real @param {number} [margin]
 * @returns {Zoom | null}
 */
export function restoredView(saved, fit, stage, screen, real, margin = 0) {
  const s = /** @type {any} */ (saved);
  if (!s || typeof s !== 'object' || s.fit || !(s.zoom > 0) || !Number.isFinite(s.cx) || !Number.isFinite(s.cy)) return null;
  const k = clampZoom(s.zoom * real, fit, real);
  if (!zoomedIn(k, fit)) return null;
  return viewCentredOn(k, { x: s.cx * screen.width, y: s.cy * screen.height }, stage, screen, margin);
}

/**
 * A view of the screen (screen pixels) moved to stay on it, at most `margin`
 * pixels past an edge, so that edge shows. Along an axis where the view is wider
 * than the screen and its margins, the screen is centred. Whole pixels.
 * @param {Rect} view
 * @param {Screen} screen
 * @param {number} [margin]
 * @returns {Rect}
 */
export function clampView(view, screen, margin = 0) {
  // `|| 0` turns -0 into 0.
  const along = (p, len, room) => Math.round(len >= room + 2 * margin ? (room - len) / 2 : Math.min(Math.max(p, -margin), room + margin - len)) || 0;
  return { x: along(view.x, view.width, screen.width), y: along(view.y, view.height, screen.height), width: view.width, height: view.height };
}

/**
 * The close-up's view of a layer: centred on it, kept on the screen.
 * @param {Rect} rect  The layer, in screen pixels.
 * @param {{ width: number, height: number }} size  The view, in screen pixels.
 * @param {Screen} screen
 * @param {number} [margin]  As for `clampView`.
 * @returns {Rect}
 */
export function viewAround(rect, size, screen, margin = 0) {
  const x = rect.x + rect.width / 2 - size.width / 2;
  const y = rect.y + rect.height / 2 - size.height / 2;
  return clampView({ x, y, width: size.width, height: size.height }, screen, margin);
}

/**
 * The view moved as little as it takes to show `rect` whole, `inset` pixels in
 * from its edges (its start where it can't hold all of it), kept on the screen.
 * @param {Rect} view
 * @param {Rect} rect
 * @param {Screen} screen
 * @param {number} [inset]
 * @param {number} [margin]  As for `clampView`.
 * @returns {Rect}
 */
export function viewShowing(view, rect, screen, inset = 0, margin = 0) {
  const along = (p, len, start, size) => {
    let v = p;
    if (start + size + inset > v + len) v = start + size + inset - len;
    if (start - inset < v) v = start - inset;
    return v;
  };
  return clampView({ ...view, x: along(view.x, view.width, rect.x, rect.width), y: along(view.y, view.height, rect.y, rect.height) }, screen, margin);
}

/**
 * Whether a rectangle lies whole inside a view.
 * @param {Rect} rect
 * @param {Rect} view
 */
export const inView = (rect, view) => rect.x >= view.x && rect.y >= view.y
  && rect.x + rect.width <= view.x + view.width && rect.y + rect.height <= view.y + view.height;

/**
 * A point of the screen in the view's CSS pixels, from its top-left corner.
 * @param {{ x: number, y: number }} p  In screen pixels.
 * @param {{ x: number, y: number }} view  Its top-left corner on the screen.
 * @param {number} k  CSS pixels per screen pixel.
 */
export const toView = (p, view, k) => ({ x: (p.x - view.x) * k, y: (p.y - view.y) * k });

/**
 * A point of the view (CSS pixels from its top-left corner) on the screen.
 * @param {{ x: number, y: number }} p
 * @param {{ x: number, y: number }} view
 * @param {number} k  CSS pixels per screen pixel.
 */
export const toScreen = (p, view, k) => ({ x: p.x / k + view.x, y: p.y / k + view.y });

/**
 * The map's scale: CSS pixels per screen pixel that fit the whole screen in `box`.
 * @param {Screen} screen
 * @param {{ width: number, height: number }} box  CSS pixels.
 */
export const mapScale = (screen, box) => (screen.width > 0 && screen.height > 0 ? Math.max(0, Math.min(box.width / screen.width, box.height / screen.height)) : 0);

/**
 * The part of the screen a view shows (the view cut to the screen), for the map's frame.
 * @param {Rect} view
 * @param {Screen} screen
 * @returns {Rect}
 */
export function seenPart(view, screen) {
  const x = Math.max(0, view.x);
  const y = Math.max(0, view.y);
  return {
    x, y,
    width: Math.max(0, Math.min(screen.width, view.x + view.width) - x),
    height: Math.max(0, Math.min(screen.height, view.y + view.height) - y),
  };
}

/** The corners the map can sit in, the first preferred when all else is equal. */
const MAP_CORNERS = /** @type {const} */ (['bottom_left', 'bottom_right', 'top_left', 'top_right']);

/**
 * The corner of the close-up the map goes in: the one that hides least of the
 * selected layer, then of the other layers, then the one farthest from the
 * selected layer.
 * @param {{ width: number, height: number }} view  The close-up, CSS pixels.
 * @param {{ width: number, height: number }} map  The map with its distance from the edges.
 * @param {Rect | null} selected  In the close-up's CSS pixels.
 * @param {Rect[]} [others]
 * @returns {typeof MAP_CORNERS[number]}
 */
export function mapCorner(view, map, selected, others = []) {
  const overlap = (a, b) => Math.max(0, Math.min(a.x + a.width, b.x + b.width) - Math.max(a.x, b.x))
    * Math.max(0, Math.min(a.y + a.height, b.y + b.height) - Math.max(a.y, b.y));
  const mid = (r) => [r.x + r.width / 2, r.y + r.height / 2];
  // Scores compare in order: the first that differs decides.
  const less = (a, b) => {
    for (let i = 0; i < a.length; i++) if (a[i] !== b[i]) return a[i] < b[i];
    return false;
  };
  /** @type {typeof MAP_CORNERS[number]} */
  let best = MAP_CORNERS[0];
  let bestScore = null;
  for (const c of MAP_CORNERS) {
    const box = { x: c.endsWith('left') ? 0 : view.width - map.width, y: c.startsWith('top') ? 0 : view.height - map.height, width: map.width, height: map.height };
    const far = selected ? Math.hypot(mid(box)[0] - mid(selected)[0], mid(box)[1] - mid(selected)[1]) : 0;
    const score = [selected ? overlap(box, selected) : 0, others.reduce((n, r) => n + overlap(box, r), 0), -far];
    if (!bestScore || less(score, bestScore)) { best = c; bestScore = score; }
  }
  return best;
}

/**
 * How fast the close-up follows a layer dragged towards its edge, along one axis:
 * 0 while the pointer is `zone` pixels or more inside, 1 at the edge, up to 1.5
 * past it; negative towards the start.
 * @param {number} p  The pointer, CSS pixels from the view's start.
 * @param {number} len  The view's length.
 * @param {number} zone
 */
export function edgePull(p, len, zone) {
  if (!(zone > 0)) return 0;
  if (p < zone) return -Math.min(1.5, (zone - p) / zone);
  if (p > len - zone) return Math.min(1.5, (p - (len - zone)) / zone);
  return 0;
}

/** What a layer is, in words. */
export const LAYER_KINDS = { metrics: 'Metrics', now_playing: 'Now playing', volume: 'Volume', notifications: 'Notifications' };

/**
 * A layer's line in the list: "7 items · Top left", "Shows for 6 s per song · Bottom".
 * @param {any} layer
 */
export function layerSummary(layer) {
  const where = anchorName(layer?.anchor);
  let what;
  if (layer?.kind === 'metrics') {
    what = t('items', { n: Array.isArray(layer.metrics) ? layer.metrics.length : 0 });
  } else if (layer?.kind === 'now_playing') {
    what = layer.show === 'always' ? t('whilePlays') : t('perSong', { n: layer.seconds ?? 6 });
  } else if (layer?.kind === 'volume') {
    what = layer.show === 'always' ? t('allTheTime') : t('perChange', { n: layer.seconds ?? 2 });
  } else if (layer?.kind === 'notifications') {
    const windows = (layer.windows ?? 'none') !== 'none';
    what = layer.alerts === false ? t(windows ? 'windows' : 'nothing') : t(windows ? 'alertsAndWindows' : 'alerts');
  } else {
    what = t('kind.newer');
  }
  return t('summary', { what, where });
}

/**
 * The preview's key of what differs between two settings: a layer or group only
 * `now` has, else the first one that isn't the same; '' when neither.
 * @param {any} was @param {any} now  `settings` of `GET /api/osd`.
 */
export function changedKey(was, now) {
  const list = (/** @type {any} */ s, /** @type {'layers' | 'groups'} */ k) => (Array.isArray(s?.[k]) ? s[k] : []);
  let changed = '';
  for (const k of /** @type {const} */ (['layers', 'groups'])) {
    for (const x of list(now, k)) {
      const key = k === 'groups' ? groupKey(x.id) : x.id;
      const old = list(was, k).find((/** @type {any} */ y) => y.id === x.id);
      if (!old) return key;
      if (!changed && JSON.stringify(x) !== JSON.stringify(old)) changed = key;
    }
  }
  return changed;
}

/**
 * An id for a new layer that none of `layers` has: `base`, `base-2`, ...
 * @param {{ id?: string }[]} layers
 * @param {string} base
 */
export function newLayerId(layers, base) {
  const used = new Set(layers.map((l) => l?.id));
  if (!used.has(base)) return base;
  for (let i = 2; ; i++) if (!used.has(`${base}-${i}`)) return `${base}-${i}`;
}

/**
 * Whether a program is one of `list` (any case, `.exe` optional), as the service
 * compares them.
 * @param {string[]} list
 * @param {string} name
 */
export function hasProgram(list, name) {
  const bare = (s) => String(s || '').trim().toLowerCase().replace(/\.exe$/, '');
  const n = bare(name);
  return !!n && list.some((p) => bare(p) === n);
}

/* ─── Status in words ─── */

/**
 * The display's state: "On screen", "Hidden: press Ctrl+Shift+O to show it", …
 * @param {any} status  `status` of `GET /api/osd`.
 * @param {any} settings
 * @returns {{ text: string, kind: '' | 'ok' | 'warn' | 'bad' }}
 */
export function osdStatusText(status, settings) {
  const st = isObj(status) ? status : {};
  if (st.error) return { text: String(st.error), kind: 'bad' };
  if (typeof st.preview_s === 'number' && st.preview_s > 0) return { text: t('preview', { n: Math.ceil(st.preview_s) }), kind: 'ok' };
  if (!settings?.enabled) return { text: t('off'), kind: '' };
  if (st.hidden_by_hotkey) {
    const key = st.hotkey || settings.hotkey;
    return { text: key ? t('hiddenKey', { key: hotkeyText(key, st.hotkey_sign) }) : t('hidden'), kind: '' };
  }
  if (st.waiting) {
    return { text: settings.show_on === 'fullscreen' ? t('waitFullscreen') : settings.show_on === 'listed' ? t('waitListed') : t('notOver'), kind: '' };
  }
  if (st.shown) return { text: t('onScreen'), kind: 'ok' };
  if (st.running) return { text: t('starting'), kind: '' };
  return { text: t('notOnScreen'), kind: '' };
}

/** Where the frame rate comes from, in words. @param {unknown} source */
const sourceName = (source) => (source === 'rtss' || source === 'etw' ? t(source) : '');

/** A finite number, or `null`. @param {unknown} v */
const num = (v) => (typeof v === 'number' && Number.isFinite(v) ? v : null);

/**
 * The frame rate in words: "144 fps in cs2.exe, from RivaTuner Statistics
 * Server", "60 fps (1% low 48, 0.1% low 31) in game.exe, from Windows’ graphics
 * events", "Nothing presenting in front", that RTSS doesn't measure the program
 * in front (while it stands in for Candela's own count), or why it can't be
 * measured.
 * @param {any} fr  `frame_rate` of `GET /api/osd`.
 * @returns {{ text: string, kind: '' | 'ok' | 'warn' }}
 */
export function frameRateText(fr) {
  const f = isObj(fr) ? fr : {};
  if (typeof f.fps === 'number' && Number.isFinite(f.fps)) {
    const lo = isObj(f.lows) ? [num(f.lows.low_1), num(f.lows.low_01)] : [null, null];
    let text = lo[0] !== null && lo[1] !== null
      ? t('fpsLows', { fps: Math.round(f.fps), low1: Math.round(lo[0]), low01: Math.round(lo[1]) })
      : t('fps', { fps: Math.round(f.fps) });
    if (f.process) text = t('fpsIn', { rate: text, process: f.process });
    if (sourceName(f.source)) text = t('fpsFrom', { rate: text, source: sourceName(f.source) });
    return { text, kind: 'ok' };
  }
  if (f.problem) return { text: missingText(String(f.problem)), kind: 'warn' };
  if (f.not_in_rtss) return { text: t('notInRtss'), kind: '' };
  if (f.measuring) return { text: t('nothingInFront'), kind: '' };
  return { text: t('notMeasuring'), kind: '' };
}

/** The built-in metrics and the signals that need each frame's time. */
const FRAME_TIME_ITEMS = new Set(['fps_low_1', 'fps_low_01', 'frame_graph', 'game.fps_low_1', 'game.fps_low_01']);

/**
 * Whether a layer shows the 1 % or 0.1 % low or the frame-time graph, which
 * need each frame's time: Windows' graphics events have it, RTSS doesn't.
 * @param {unknown} layers  `settings.layers` of `GET /api/osd`.
 */
export function usesFrameTimes(layers) {
  const id = (m) => (typeof m === 'string' ? m : isObj(m) ? m.metric ?? m.signal : undefined);
  return (Array.isArray(layers) ? layers : []).some((l) => isObj(l) && Array.isArray(l.metrics) && l.metrics.some((m) => FRAME_TIME_ITEMS.has(id(m))));
}

/**
 * Where the frame rate comes from now: `etw` (Candela counts itself whenever it
 * can), `rtss` (standing in without the rights), or what's missing.
 * @param {any} fr
 * @returns {{ text: string, kind: '' | 'ok' | 'warn' }}
 */
export function fpsSourceText(fr) {
  const f = isObj(fr) ? fr : {};
  if (f.etw === 'running') return { text: t('etw'), kind: 'ok' };
  if (f.etw === 'refused') return { text: t('refused'), kind: 'warn' };
  if (f.rtss) return { text: t('rtss'), kind: 'ok' };
  if (f.etw === 'denied') return { text: t('needsRights'), kind: 'warn' };
  if (f.etw === 'failed') return { text: t('etwFailed'), kind: 'warn' };
  return { text: t('whenNeeded'), kind: '' };
}

/* ─── Groups and the programs things show over ─── */

/** How a group's layers follow one another, in words, with an icon. */
export const DIRECTIONS = [
  ['down', 'Down', 'Under each other'], ['up', 'Up', 'Above each other'],
  ['right', 'Right', 'Side by side'], ['left', 'Left', 'Side by side, from the right'],
];
/** Where a group's layers line up across it: left/top, middle, right/bottom. */
export const ALIGNS = /** @type {const} */ (['start', 'middle', 'end']);

/** The window key of a group (layer ids have no `:`). @param {string} id */
export const groupKey = (id) => `group:${id}`;
/** The group id of a window key, or `null` for a layer's. @param {string} key */
export const groupIdOf = (key) => (typeof key === 'string' && key.startsWith('group:') ? key.slice(6) : null);

/** The groups of `settings`. @param {any} settings @returns {any[]} */
const groupsOf = (settings) => (Array.isArray(settings?.groups) ? settings.groups.filter(isObj) : []);
/** The layers of `settings`. @param {any} settings @returns {any[]} */
const layersOf = (settings) => (Array.isArray(settings?.layers) ? settings.layers.filter(isObj) : []);

/**
 * The group a layer is in, or `null` on its own (or naming a group there isn't).
 * @param {any} settings
 * @param {any} layer
 */
export function groupOf(settings, layer) {
  const id = isObj(layer) ? layer.group : '';
  if (!id) return null;
  return groupsOf(settings).find((g) => g.id === id) || null;
}

/**
 * The main group a group is in, or `null` for a main group. As the service
 * reads it: a parent there isn't, itself, or one in a group of its own makes it
 * a main group.
 * @param {any} settings
 * @param {any} group
 */
export function parentOf(settings, group) {
  const id = isObj(group) ? group.parent : '';
  if (!id) return null;
  const p = groupsOf(settings).find((g) => g.id === id);
  return p && p.id !== group.id && !p.parent ? p : null;
}

/**
 * The rule a group shows by: its own, or (a sub-group's `group`) its main
 * group's. @param {any} settings @param {any} group
 * @returns {{ when: string, programs: string[] }}
 */
export function groupRule(settings, group) {
  const p = parentOf(settings, group);
  const own = { when: group?.when || 'always', programs: Array.isArray(group?.programs) ? group.programs : [] };
  if (own.when === 'group' && p) return { when: p.when || 'always', programs: Array.isArray(p.programs) ? p.programs : [] };
  return own.when === 'group' ? { ...own, when: 'always' } : own;
}

/** The group that places a layer: its group's main group, or its group. @param {any} settings @param {any} layer */
export function mainGroupOf(settings, layer) {
  const g = groupOf(settings, layer);
  return g ? parentOf(settings, g) || g : null;
}

/** The sub-groups of main group `group`. @param {any} settings @param {any} group */
export function subgroupsOf(settings, group) {
  return groupsOf(settings).filter((g) => parentOf(settings, g)?.id === group?.id);
}

/** Every layer a group holds: its own and its sub-groups'. @param {any} settings @param {any} group */
export function layersIn(settings, group) {
  const ids = new Set([group?.id, ...subgroupsOf(settings, group).map((g) => g.id)]);
  return layersOf(settings).filter((l) => l.group && ids.has(l.group));
}

/**
 * A group's items in the overlay's order: its layers, and (a main group's)
 * sub-groups where their first layer lies; sub-groups without layers last.
 * @param {any} settings
 * @param {any} group
 * @returns {({ kind: 'layer', item: any } | { kind: 'group', item: any, members: any[] })[]}
 */
export function groupItems(settings, group) {
  const subs = subgroupsOf(settings, group);
  /** @type {({ kind: 'layer', item: any } | { kind: 'group', item: any, members: any[] })[]} */
  const out = [];
  const done = new Set();
  const layers = layersOf(settings);
  for (const l of layers) {
    if (l.group === group?.id) { out.push({ kind: 'layer', item: l }); continue; }
    const s = subs.find((x) => x.id === l.group);
    if (!s || done.has(s.id)) continue;
    done.add(s.id);
    out.push({ kind: 'group', item: s, members: layers.filter((m) => m.group === s.id) });
  }
  for (const s of subs) if (!done.has(s.id)) out.push({ kind: 'group', item: s, members: [] });
  return out;
}

/**
 * The layers with group `gid`'s items in `order` (each a layer's id or a
 * sub-group's key), together where its first layer was.
 * @param {any} settings
 * @param {string} gid
 * @param {string[]} order
 */
export function reorderGroup(settings, gid, order) {
  const layers = layersOf(settings);
  const g = groupsOf(settings).find((x) => x.id === gid);
  if (!g) return layers;
  const mine = new Set(layersIn(settings, g).map((l) => l.id));
  const first = layers.findIndex((l) => mine.has(l.id));
  const block = order.flatMap((k) => {
    const sub = groupIdOf(k);
    return sub === null ? layers.filter((l) => l.id === k && l.group === gid) : layers.filter((l) => l.group === sub);
  });
  const rest = layers.filter((l) => !mine.has(l.id));
  if (first < 0) return layers;
  const at = layers.slice(0, first).filter((l) => !mine.has(l.id)).length;
  return [...rest.slice(0, at), ...block, ...rest.slice(at)];
}

/**
 * Whether a rule lets something show over `program` (`null`: no program in
 * front, or none known).
 * @param {string} when  `group`, `always`, `games`, `only` or `except`.
 * @param {string[]} programs
 * @param {string | null} program  For `games`, a program stands for a game in
 *   fullscreen, as the service's previews take it.
 */
export function ruleHolds(when, programs, program) {
  const named = !!program && hasProgram(Array.isArray(programs) ? programs : [], program);
  if (when === 'only') return named;
  if (when === 'except') return !named;
  if (when === 'games') return !!program;
  return true;
}

/**
 * Whether a layer shows over `program` by what it (or its group) names, as the
 * service decides. `undefined`: every layer (no program chosen).
 * @param {any} settings
 * @param {any} layer
 * @param {string | null | undefined} program
 */
export function layerShowsFor(settings, layer, program) {
  if (program === undefined) return true;
  const g = groupOf(settings, layer);
  const when = layer?.when || 'group';
  if (when === 'group' && g) {
    const r = groupRule(settings, g);
    return ruleHolds(r.when, r.programs, program);
  }
  return ruleHolds(when, layer?.programs, program);
}

/**
 * What the screen shows, in the overlay's order: each free layer and each main
 * group (where its first layer, or its first sub-group's, lies), with every
 * layer it holds (its sub-groups' too; those of a sub-group that is off left
 * out). `program` as in `layerShowsFor`; layers that are off are kept (the
 * page shows them faded).
 * @param {any} settings
 * @param {string | null | undefined} program
 * @returns {{ key: string, kind: 'layer' | 'group', item: any, members: any[] }[]}
 */
export function placeables(settings, program) {
  const layers = layersOf(settings);
  /** @type {{ key: string, kind: 'layer' | 'group', item: any, members: any[] }[]} */
  const out = [];
  const done = new Set();
  for (const l of layers) {
    const g = mainGroupOf(settings, l);
    if (g) {
      if (done.has(g.id)) continue;
      done.add(g.id);
      const members = layersIn(settings, g).filter((m) => (m.group === g.id || groupOf(settings, m)?.enabled !== false) && layerShowsFor(settings, m, program));
      out.push({ key: groupKey(g.id), kind: 'group', item: g, members });
    } else if (layerShowsFor(settings, l, program)) {
      out.push({ key: l.id, kind: 'layer', item: l, members: [l] });
    }
  }
  // Main groups without layers yet, so they can be seen and placed.
  for (const g of groupsOf(settings)) {
    if (!done.has(g.id) && !parentOf(settings, g)) out.push({ key: groupKey(g.id), kind: 'group', item: g, members: [] });
  }
  return out;
}

/**
 * Every program the groups and layers name, and those on the lists, once each
 * (for "Preview as").
 * @param {any} settings
 */
export function namedPrograms(settings) {
  const out = [];
  const add = (p) => { if (typeof p === 'string' && p.trim() && !hasProgram(out, p)) out.push(p.trim()); };
  for (const g of Array.isArray(settings?.groups) ? settings.groups : []) (g?.programs || []).forEach(add);
  for (const l of Array.isArray(settings?.layers) ? settings.layers : []) (l?.programs || []).forEach(add);
  (settings?.allow || []).forEach(add);
  return out;
}

/**
 * A program's name for people: the game's name when it is known, else the file
 * name.
 * @param {string} process
 * @param {{ process: string, name?: string }[]} [games]  `games` of `GET /api/programs`.
 */
export function programName(process, games = []) {
  const g = (Array.isArray(games) ? games : []).find((x) => x && hasProgram([x.process], process));
  return g?.name && g.name !== g.process ? g.name : String(process);
}

/**
 * Over which programs something shows, in words: "Every program", "Only in
 * Assetto Corsa", "Only in cs2.exe and 2 more", "Not in Discord", "Fullscreen
 * and games".
 * @param {string} when
 * @param {string[]} programs
 * @param {{ process: string, name?: string }[]} [games]
 * @param {any} [group]  The layer's group, for `group`.
 */
export function whenText(when, programs, games = [], group = null) {
  const list = Array.isArray(programs) ? programs : [];
  if (when === 'group' || !when) {
    if (group) return t('likeGroup', { when: whenText(group.when, group.programs, games).replace(/^./, (c) => c.toLowerCase()) });
    return t('everyProgram');
  }
  if (when === 'games') return t('inGames');
  if (when === 'always' || !list.length) return when === 'only' ? t('noProgram') : t('everyProgram');
  const name = programName(list[0], games);
  if (list.length > 1) return t(when === 'only' ? 'onlyInMore' : 'notInMore', { name, n: list.length - 1 });
  return t(when === 'only' ? 'onlyIn' : 'notIn', { name });
}

/**
 * A group's line in the list: "3 layers · Under each other · Top right"; with
 * sub-groups "5 layers · 2 groups · …"; a sub-group's "2 layers · Under each
 * other" (in the arrangement it has).
 * @param {any} group
 * @param {any[]} layers  All the layers.
 * @param {any[]} [groups]  All the groups.
 */
export function groupSummary(group, layers, groups = []) {
  const settings = { layers, groups: Array.isArray(groups) && groups.length ? groups : [group] };
  const parent = parentOf(settings, group);
  if (parent) {
    const dir = group?.arrange_from === 'own' ? group?.direction : parent.direction;
    return t('subSummary', { layers: t('layers', { n: layersIn(settings, group).length }), dir: directionTitle(dir) });
  }
  const n = layersIn(settings, group).length;
  const subs = subgroupsOf(settings, group).length;
  const words = { layers: t('layers', { n }), groups: t('groups', { n: subs }), dir: directionTitle(group?.direction), where: anchorName(group?.anchor) };
  return t(subs ? 'groupSummaryGroups' : 'groupSummary', words);
}

/**
 * How a group draws, its main group's taken where it follows it (as the
 * service does): direction, gap, alignment, the background its items take, and
 * whether it is one plate around all.
 * @param {any} settings
 * @param {any} group
 */
export function groupLook(settings, group) {
  const own = {
    direction: group?.direction || 'down', gap: group?.gap ?? 6, align: group?.align || 'start', fill: group?.fill === true,
    background: { ...BACKGROUNDS.none, ...(isObj(group?.background) ? group.background : {}) }, shared: group?.plates !== 'each',
  };
  const p = parentOf(settings, group);
  if (!p) return own;
  if ((group.arrange_from || 'group') === 'group') Object.assign(own, { direction: p.direction || 'down', gap: p.gap ?? 6, align: p.align || 'start', fill: p.fill === true });
  if ((group.background_from || 'group') === 'group') Object.assign(own, { background: { ...BACKGROUNDS.none, ...(isObj(p.background) ? p.background : {}) }, shared: true });
  return own;
}

/**
 * Where each layer is in a group's picture (`X-Candela-Parts`: `id x y w h`,
 * `;` between them), at 100 %.
 * @param {string | null} header
 * @returns {{ id: string, x: number, y: number, width: number, height: number }[]}
 */
export function parseParts(header) {
  return String(header || '').split(';').map((p) => p.trim().split(/\s+/)).filter((p) => p.length === 5 && p[0])
    .map(([id, x, y, w, hh]) => ({ id, x: Number(x), y: Number(y), width: Number(w), height: Number(hh) }))
    .filter((p) => [p.x, p.y, p.width, p.height].every(Number.isFinite));
}

/** Where something new goes, the first free one: at the bottom above the taskbar, and bottom right last, where Windows shows its notifications. */
const NEW_PLACES = Object.freeze([['top_right', 16], ['top_left', 16], ['bottom_left', 64], ['bottom_right', 64]]);

/**
 * Where a new layer or main group goes: the top right corner, or the first after
 * it where nothing that is on sits, so it doesn't lie over anything (as the
 * service places the notifications layer).
 * @param {any} settings
 * @returns {{ anchor: string, offset: [number, number] }}
 */
export function freeCorner(settings) {
  const placed = [...groupsOf(settings).filter((g) => !parentOf(settings, g)), ...layersOf(settings).filter((l) => !groupOf(settings, l))];
  const taken = new Set(placed.filter((x) => x.enabled !== false).map((x) => x.anchor || 'top_left'));
  const [anchor, down] = NEW_PLACES.find(([corner]) => !taken.has(corner)) || NEW_PLACES[0];
  return { anchor: String(anchor), offset: [16, Number(down)] };
}

/**
 * A new group's settings, placed top right (see `freeCorner`): a dark plate
 * for each item that takes the group's background, each as wide as the widest. In a main group (`parent`),
 * a sub-group with the main group's arrangement, background and programs.
 * @param {string} id @param {string} name @param {string} [parent]
 */
export function newGroup(id, name, parent = '') {
  return {
    id, name, enabled: true, parent, anchor: 'top_right', offset: [16, 16], monitor: 'foreground', scale: 1, opacity: 1,
    arrange_from: 'group', direction: 'down', gap: 6, align: 'end', fill: true,
    background_from: 'group', background: { ...BACKGROUNDS.plate }, plates: 'each',
    when: parent ? 'group' : 'always', programs: [],
  };
}

/** Backgrounds to start from. */
export const BACKGROUNDS = Object.freeze({
  plate: { plate: true, color: '#111214', opacity: 0.784, radius: 6, padding: 8, border_color: '#ffffff', border_width: 0, edge: 'none' },
  bare: { plate: false, color: '#111214', opacity: 0.784, radius: 6, padding: 2, border_color: '#ffffff', border_width: 0, edge: 'outline' },
  glass: { plate: true, color: '#0b0d12', opacity: 0.7, radius: 10, padding: 10, border_color: '#ffffff', border_width: 1, edge: 'shadow' },
  solid: { plate: true, color: '#000000', opacity: 1, radius: 0, padding: 6, border_color: '#ffffff', border_width: 0, edge: 'none' },
  none: { plate: false, color: '#111214', opacity: 0.784, radius: 6, padding: 8, border_color: '#ffffff', border_width: 0, edge: 'none' },
});
/** The presets' names, in the order the page offers them. */
export const BACKGROUND_PRESETS = [['plate', 'Dark plate'], ['glass', 'Glass'], ['solid', 'Solid'], ['bare', 'Bare text']];

/**
 * Which preset a background is, or `''`.
 * @param {any} b
 */
export function presetOf(b) {
  if (!isObj(b)) return 'plate';
  const same = (p) => Object.entries(p).every(([k, v]) => (typeof v === 'number' ? Math.abs((Number(b[k]) || 0) - v) < 0.01 : b[k] === v));
  return BACKGROUND_PRESETS.map(([k]) => k).find((k) => same(BACKGROUNDS[k])) || '';
}

/**
 * The background of a layer as any version sent it: `background`, else the
 * `plate` switch of earlier versions.
 * @param {any} layer
 */
export function backgroundOf(layer) {
  if (isObj(layer?.background)) return { ...BACKGROUNDS.plate, ...layer.background };
  return { ...(layer?.plate === false ? BACKGROUNDS.bare : BACKGROUNDS.plate) };
}
