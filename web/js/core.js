// @ts-check
// Core of the website: DOM helpers (h() and friends), the API, the store and its
// events, toasts, the popup registry, the live connection and its draw loop, and
// the router. Depends only on lib/, language.js and the kit's toasts; the sidebar and the
// pages follow its events.

import { loadArea, loadPageWords, makersWordsFor } from './language.js';
import { clamp, enc, isObj, watchdog } from './lib/util.js';
import { api, apiMaybe } from './lib/api.js';
import { liveProtocols } from './lib/page-key.js';
import { screenHandBacksChanged } from './lib/devices.js';
import { isRoute, parseHash } from './lib/route.js';
import { findAgain, placeOf } from './lib/focus.js';
import { parseCanvasFrame } from './lib/frames.js';
import { frame } from './kit/clock.js';
import { toast as kitToast } from './kit/toast.js';
import { language, messages } from './lib/i18n.js';

// Core's words (lib/i18n.js): an error in a toast, and a page that couldn't be loaded.
// Called only as they show: this module loads before any translation.
const t = messages('shell.core', {
  failed: '{what}: {error}',
  notLoaded: 'Not loaded',
  unloadedTitle: 'This page couldn’t be loaded',
  unloadedText: 'The Candela service may have stopped or been updated meanwhile. Loading the website again usually helps.',
  loadAgain: 'Load again',
  brokenTitle: 'This page ran into an error',
  report: 'Problem report',
});

// The API client needs no DOM (lib/api.js); the pages take it from here.
export { api, ApiError, apiMaybe, LONG_TIMEOUT } from './lib/api.js';

export const SVGNS = 'http://www.w3.org/2000/svg';
/**
 * The first element matching `sel` (an HTMLElement: the page holds no other kind
 * this is used for).
 * @param {string} sel
 * @param {ParentNode} [root]
 * @returns {HTMLElement | null}
 */
export const $ = (sel, root = document) => root.querySelector(sel);

/**
 * Children for h() and fill(): nodes, text and lists of them; null, undefined,
 * false and true are skipped.
 * @typedef {Node | string | number | boolean | null | undefined | any[]} Kid
 */

const PROP_KEYS = new Set(['checked', 'indeterminate', 'selected', 'textContent', 'htmlFor', 'open', 'scrollTop']);

/**
 * Creates an element. Props: class (a string, or a list with falsy entries left
 * out), style (string or object, `--custom` properties too), dataset, on<event>
 * listeners, properties such as `checked`, and attributes (true: present).
 * @template {keyof HTMLElementTagNameMap} K
 * @param {K} tag
 * @param {Record<string, any> | null} [props]
 * @param {...Kid} kids
 * @returns {HTMLElementTagNameMap[K]}
 */
export function h(tag, props, ...kids) {
  const el = document.createElement(tag);
  if (props) setProps(el, props);
  if (kids.length) append(el, kids);
  return el;
}

/**
 * Sets h()'s props on an element.
 * @template {Element} E
 * @param {E} el
 * @param {Record<string, any>} props
 * @returns {E}
 */
export function setProps(el, props) {
  const any = /** @type {any} */ (el);
  let value;
  for (const k of Object.keys(props)) {
    const v = props[k];
    if (v === undefined || v === null || v === false) continue;
    if (k === 'value') value = v;
    else if (k === 'class') any.className = Array.isArray(v) ? v.filter(Boolean).join(' ') : v;
    else if (k === 'style') {
      if (typeof v === 'string') any.style.cssText = v;
      else for (const s of Object.keys(v)) {
        if (v[s] == null) continue;
        if (s.startsWith('--')) any.style.setProperty(s, v[s]);
        else any.style[s] = v[s];
      }
    } else if (k === 'dataset') Object.assign(any.dataset, v);
    else if (k.startsWith('on') && typeof v === 'function') el.addEventListener(k.slice(2), v);
    else if (PROP_KEYS.has(k)) any[k] = v;
    else el.setAttribute(k, v === true ? '' : String(v));
  }
  // Set value last, after min/max/step, or range inputs clamp it to 0..100.
  if (value !== undefined) any.value = value;
  return el;
}

/**
 * @template {Element} E
 * @param {E} el
 * @param {Kid[]} kids
 * @returns {E}
 */
export function append(el, kids) {
  for (const k of kids.flat(Infinity)) {
    if (k === null || k === undefined || k === false || k === true) continue;
    el.append(k instanceof Node ? k : String(k));
  }
  return el;
}

/**
 * Replaces an element's children; skips null, false and undefined like h() does.
 * @template {Element} E
 * @param {E} el
 * @param {...Kid} kids
 * @returns {E}
 */
export function fill(el, ...kids) {
  el.replaceChildren();
  return append(el, kids);
}

/**
 * An icon from the sprite in index.html (`#i-<name>`).
 * @param {string} name
 * @param {string} [cls]
 * @returns {SVGSVGElement}
 */
export function icon(name, cls = '') {
  // createElementNS gives a plain Element type; an svg element it is.
  const s = /** @type {SVGSVGElement} */ (document.createElementNS(SVGNS, 'svg'));
  s.setAttribute('class', cls ? `i ${cls}` : 'i');
  s.setAttribute('aria-hidden', 'true');
  const u = document.createElementNS(SVGNS, 'use');
  u.setAttribute('href', `#i-${name}`);
  s.append(u);
  return s;
}

/**
 * Creates an SVG element with attributes (`dataset` too); null values are left out.
 * @param {string} tag
 * @param {Record<string, any>} [attrs]
 * @param {...(Node | null | undefined)} kids
 * @returns {SVGElement & Record<string, any>}
 */
export function svg(tag, attrs = {}, ...kids) {
  const el = /** @type {SVGElement & Record<string, any>} */ (document.createElementNS(SVGNS, tag));
  for (const [k, v] of Object.entries(attrs)) {
    if (v == null) continue;
    if (k === 'dataset') Object.assign(el.dataset, v);
    else el.setAttribute(k, String(v));
  }
  for (const k of kids.flat()) if (k != null) el.append(k);
  return el;
}

/** Text only screen readers read. @param {Kid} text */
export const vh = (text) => h('span', { class: 'vh' }, text);

/**
 * @typedef {object} BtnOptions
 * @property {'md'} [size]  Icon buttons: 32 px instead of 28.
 * @property {string} [class]
 * @property {string} [title]
 * @property {boolean} [disabled]
 * @property {boolean} [primary]
 * @property {boolean} [danger]
 * @property {boolean} [ghost]
 * @property {boolean} [sm]
 * @property {string} [icon]
 * @property {'button' | 'submit'} [type]
 */

/**
 * A button that is only an icon; `label` names it for screen readers (and the tooltip).
 * @param {string} name
 * @param {string} label
 * @param {((e: MouseEvent) => void) | null} onclick
 * @param {BtnOptions} [opts]
 */
export function iconBtn(name, label, onclick, opts = {}) {
  return h('button', {
    type: 'button',
    class: ['icon-btn', opts.size === 'md' ? '' : 'sm', opts.class],
    'aria-label': label,
    title: opts.title ?? label,
    disabled: opts.disabled,
    onclick,
  }, icon(name));
}

/**
 * A text button, with an icon before the text if `opts.icon`.
 * @param {Kid} label
 * @param {((e: MouseEvent) => void) | null} onclick
 * @param {BtnOptions} [opts]
 */
export function btn(label, onclick, opts = {}) {
  return h('button', {
    type: opts.type || 'button',
    class: ['btn', opts.primary && 'primary', opts.danger && 'danger', opts.ghost && 'ghost', opts.sm && 'sm', opts.class],
    disabled: opts.disabled,
    title: opts.title,
    onclick,
  }, opts.icon && icon(opts.icon), h('span', {}, label));
}

/**
 * Shows a busy state on a button while `fn` runs. A disabled button drops the
 * keyboard focus, so a button that had it gets it back afterwards.
 * @template T
 * @param {HTMLButtonElement} button
 * @param {() => Promise<T> | T} fn
 * @param {string} [busyLabel]  Shown instead of the button's text meanwhile.
 * @returns {Promise<T>}
 */
export async function busy(button, fn, busyLabel) {
  const span = button.querySelector('span');
  const before = span?.textContent;
  const hadFocus = document.activeElement === button;
  button.disabled = true;
  button.classList.add('busy');
  if (busyLabel && span) span.textContent = busyLabel;
  try { return await fn(); } finally {
    button.disabled = false;
    button.classList.remove('busy');
    if (busyLabel && span) span.textContent = before;
    if (hadFocus && button.isConnected && (document.activeElement === document.body || !document.activeElement)) button.focus({ preventScroll: true });
  }
}

/**
 * Controls that can hold the focus, in document order.
 * @param {ParentNode} root
 * @returns {HTMLElement[]}
 */
const focusables = (root) => [...root.querySelectorAll('input, textarea, select, button, a[href], summary, [tabindex], [contenteditable="true"]')].map((el) => /** @type {HTMLElement} */ (el));
/**
 * Controls Tab stops at inside `root`.
 * @param {ParentNode} root
 */
export const tabbables = (root) => focusables(root).filter((el) => !(/** @type {any} */ (el).disabled) && el.tabIndex >= 0 && !el.closest('[hidden], [inert]') && el.getClientRects().length > 0);

/**
 * Keeps Tab and Shift+Tab inside `panel` (a dialog-like layer over the page) until
 * `signal` aborts: past the last control comes the first, and the other way round.
 * A panel without controls keeps the focus on itself. `when()` tells whether the
 * panel lies over the page right now (a sidebar does only in narrow windows).
 * @param {HTMLElement} panel
 * @param {AbortSignal} signal
 * @param {() => boolean} [when]
 */
export function trapFocus(panel, signal, when = () => true) {
  panel.addEventListener('keydown', (e) => {
    if (e.key !== 'Tab' || e.defaultPrevented || !when()) return;
    const list = tabbables(panel);
    const a = document.activeElement;
    if (!list.length) { e.preventDefault(); panel.focus(); return; }
    const first = list[0], last = list[list.length - 1];
    if (e.shiftKey && (a === first || a === panel || !panel.contains(a))) { e.preventDefault(); last.focus(); }
    else if (!e.shiftKey && (a === last || !panel.contains(a))) { e.preventDefault(); first.focus(); }
  }, { signal });
}

/**
 * Fields the user types into.
 * @param {Element | null} el
 * @returns {el is HTMLInputElement | HTMLTextAreaElement}
 */
const isTextField = (el) => el instanceof HTMLTextAreaElement
  || (el instanceof HTMLInputElement && ['text', 'search', 'url', 'tel', 'email', 'password'].includes(el.type));

/**
 * Leaves the field the user is typing in, so its `change` comes now and what was
 * typed goes to the point, layer or device it was typed for. A press that selects
 * something else calls this first: its preventDefault() keeps the focus in the
 * field, which would report later, to whatever is selected then.
 */
export function leaveField() {
  const a = document.activeElement;
  if (a instanceof HTMLInputElement || a instanceof HTMLTextAreaElement) a.blur();
}

/**
 * Rebuilds part of the page without losing the user's place: the control that has
 * the focus inside `root`, its text selection and its scroll position come back
 * after `rebuild()`. The control is found again by its `data-key` or `data-role`
 * (and those of the rows and cards around it), else by its kind and label; see
 * lib/focus.js. With `keepText`, a text field the user is typing in also keeps its
 * text when the rebuilt one shows older text (an answer to an earlier save); it
 * then gets an `input` event, so its new handlers take the text over.
 * @param {Element} root
 * @param {() => void} rebuild
 * @param {{ keepText?: boolean }} [opts]
 */
export function keepFocus(root, rebuild, { keepText = false } = {}) {
  const a = /** @type {any} */ (document.activeElement);
  if (!a || a === document.body || !root.contains(a)) { rebuild(); return; }
  const place = placeOf(a, focusables(root), root);
  let sel = null;
  try {
    if (typeof a.selectionStart === 'number') sel = [a.selectionStart, a.selectionEnd, a.selectionDirection];
  } catch { /* inputs without a selection (number, colour) */ }
  const scroll = [a.scrollTop, a.scrollLeft];
  const text = keepText && isTextField(a) ? a.value : null;
  rebuild();
  // The control itself may have survived the rebuild.
  const el = /** @type {any} */ (a.isConnected && root.contains(a) ? a : findAgain(focusables(root), place, root));
  if (!el) return;
  if (el !== document.activeElement) el.focus({ preventScroll: true });
  if (text !== null && el !== a && isTextField(el) && el.value !== text) {
    el.value = text;
    el.dispatchEvent(new Event('input', { bubbles: true }));
  }
  if (sel && typeof el.setSelectionRange === 'function') {
    try { el.setSelectionRange(Math.min(sel[0], el.value.length), Math.min(sel[1], el.value.length), sel[2] || 'none'); } catch { /* not a text field */ }
  }
  el.scrollTop = scroll[0];
  el.scrollLeft = scroll[1];
}

export const storage = {
  get(key, fallback = null) {
    try {
      const v = localStorage.getItem(`candela.${key}`);
      return v === null ? fallback : JSON.parse(v);
    } catch { return fallback; }
  },
  set(key, value) {
    try { localStorage.setItem(`candela.${key}`, JSON.stringify(value)); } catch { /* private mode */ }
  },
  remove(key) {
    try { localStorage.removeItem(`candela.${key}`); } catch { /* private mode */ }
  },
};

/* ═════════════════════════════ Store and events ═════════════════════════════ */

export const bus = new EventTarget();
/**
 * Tells every subscriber of `type`.
 * @param {string} type
 * @param {unknown} [detail]
 */
export const emit = (type, detail) => bus.dispatchEvent(new CustomEvent(type, { detail }));
/**
 * Subscribes until `signal` aborts (pages pass their own signal).
 * @param {string} type
 * @param {(detail: any) => void} fn
 * @param {AbortSignal} [signal]
 */
export function on(type, fn, signal) {
  bus.addEventListener(type, (e) => fn(/** @type {CustomEvent} */ (e).detail), signal ? { signal } : undefined);
}

export const store = {
  status: null,       // GET /api/status
  statusAt: 0,        // Date.now() when status arrived
  devices: null,      // GET /api/devices
  layout: null,       // GET /api/layout
  effects: null,      // GET /api/effects
  supported: null,    // GET /api/supported
  groups: undefined,  // GET /api/groups (null: an older service without groups)
  profile: { active: null, selected: null, auto: null, autoIndex: null, quick: null },
  profileNames: [],
  profileSummary: null, // `summary` of GET /api/profiles: what each profile sets, by name
  events: [],         // recent events, newest first
  eventsSeeded: false,
  lcds: null,         // GET /api/lcds (null: not loaded or not supported)
  scene: null,        // GET /api/scene (the running scene, for device modes)
  fans: null,         // GET /api/fans (null: not loaded; false: not supported)
  fanLive: new Map(), // "device/channel" -> {rpm, duty, state, hist: Float32Array, n, i}
  stats: { fps: null, fps_limit: null, render_ms: null, leds: null, devices: null },
  features: { drawing: null, setup: null, highlight: null, fans: null }, // true / false once known
};

const inflight = new Map();
const loadSeq = new Map();
/** Fetches into `store[key]`, through `read` if given; concurrent calls share one request. */
export function load(key, path, force = false, read = (data) => data) {
  if (!force && store[key] != null) return Promise.resolve(store[key]);
  if (!force && inflight.has(key)) return inflight.get(key);
  const seq = (loadSeq.get(key) || 0) + 1;
  loadSeq.set(key, seq);
  const p = api.get(path).then(read).then((data) => {
    if (loadSeq.get(key) === seq) {
      store[key] = data;
      emit(key, data);
    }
    return store[key];
  }).finally(() => {
    if (inflight.get(key) === p) inflight.delete(key);
  });
  inflight.set(key, p);
  return p;
}
/** The pages that show devices' readings without loading the devices, whose words may be a manufacturer's own (makersWordsFor). */
const READINGS_ON = ['monitor', 'osd', 'screens', 'games'];
/** Device objects keep their identity across reloads, so open cards see fresh data. */
export const loadDevices = (force) => {
  const before = Array.isArray(store.devices) ? new Map(store.devices.map((d) => [d.id, d])) : null;
  return load('devices', '/api/devices', force, (list) => makersWordsFor(list).then(() => list)).then((list) => {
    if (!Array.isArray(list)) return [];
    if (before && force) {
      store.devices = list.map((d) => (before.has(d.id) ? Object.assign(before.get(d.id), d) : d));
    }
    return store.devices;
  });
};
/** What a device card shows, apart from live status. */
export const deviceShape = (list) => JSON.stringify((list || []).map((d) => [d.id, d.name, d.enabled, d.paused, d.in_engine, d.source, d.zones, d.capabilities, d.options, d.calibration, d.reactions, d.info, d.parts]));
export const loadLayout = (force) => load('layout', '/api/layout', force);
/** The effects' catalogue, its names and settings in the language on show (`en`: a name's English). */
export const loadEffects = (force) => load('effects', '/api/effects', force, (data) => (language() === 'en' ? data
  : Promise.all([import('./lib/effect-catalogue.js'), loadArea('effects')]).then(([m]) => m.catalogueWords(data))));
export const loadSupported = (force) => load('supported', '/api/supported', force);

/** Service time (seconds since it started) to wall-clock time. */
export function serviceTime(atS) {
  const s = store.status;
  if (!s || typeof s.uptime_s !== 'number') return null;
  const startedAt = store.statusAt - s.uptime_s * 1000;
  return new Date(startedAt + atS * 1000);
}
export function serviceNow() {
  const s = store.status;
  if (!s) return 0;
  return s.uptime_s + (Date.now() - store.statusAt) / 1000;
}

/* ─── Toasts ─── */

/**
 * A short message in the corner (kit/toast.js: every page shows the same toasts).
 * Kinds: info, ok, warn and error; warnings and errors are alerts, which screen
 * readers announce at once (the others are announced by the toast area's polite
 * live region, `#toasts` in index.html). Returns a function that closes it.
 * @param {Kid} message
 * @param {{ kind?: 'info' | 'ok' | 'warn' | 'error', timeout?: number, action?: { label: string, run: () => void }, undo?: () => void }} [opts]
 */
export function toast(message, opts) {
  return kitToast(message, opts);
}
export function reportError(err, what) {
  const msg = err?.message || String(err);
  toast(what ? t('failed', { what, error: msg }) : msg, { kind: 'error' });
}

export const popups = new Set();

export function closePopups() { for (const close of [...popups]) close(); }

/**
 * Puts a pop-up on the page. With `anchor` in an open dialog, sheet or popover it goes into
 * that, on the browser's top layer: the browser shows a dialog above the whole page
 * and lets nothing outside it be used, and the dialog's own edges don't cut it off.
 * @param {HTMLElement} pop
 * @param {Element} anchor
 */
export function mountPop(pop, anchor) {
  const dialog = anchor.closest('dialog:modal, :popover-open');
  if (!dialog) { document.body.append(pop); return; }
  pop.popover = 'manual';
  dialog.append(pop);
  pop.showPopover();
}

export function placePop(pop, anchor, align = 'start') {
  const r = anchor.getBoundingClientRect();
  const pw = pop.offsetWidth, ph = pop.offsetHeight;
  let left = align === 'end' ? r.right - pw : r.left;
  left = clamp(left, 8, Math.max(8, innerWidth - pw - 8));
  let top = r.bottom + 4;
  if (top + ph > innerHeight - 8 && r.top - 4 - ph > 8) top = r.top - 4 - ph;
  pop.style.left = `${Math.round(left)}px`;
  pop.style.top = `${Math.round(top)}px`;
}

/* ═════════════════════════════ Live connection ═════════════════════════════ */

export const live = { ws: null, state: 'connecting', retry: 0, timer: 0, hideTimer: 0, pausedByHide: false, opened: false, frame: null, gen: -1, canvas: null, canvasView: null };

function setWs(state) {
  live.state = state;
  emit('ws', state);
}

export function connectLive() {
  clearTimeout(live.timer);
  live.timer = 0;
  if (live.ws || document.hidden) return;
  if (live.state !== 'offline') setWs('connecting');
  let ws;
  try {
    ws = new WebSocket(`${location.protocol === 'https:' ? 'wss:' : 'ws:'}//${location.host}/api/live`, liveProtocols());
  } catch {
    scheduleReconnect();
    return;
  }
  ws.binaryType = 'arraybuffer';
  live.ws = ws;
  watchLive(ws);
  ws.addEventListener('open', () => {
    if (live.ws !== ws) return;
    liveWatch?.heard();
    // Open before (also when it only paused while the page was hidden), or lost.
    const wasDown = live.opened || live.retry > 0 || live.state === 'offline';
    live.opened = true;
    live.retry = 0;
    setWs('live');
    if (live.canvasView) sendCanvasWatch();
    // The LEDs come without a word; the page may still be opening one that shows none.
    ledsOn = true;
    ledsSoon();
    if (wasDown) {
      // The service may have restarted, and nobody heard what changed meanwhile:
      // the page's parts load again what they show.
      loadLayout(true).catch(() => {});
      emit('reconnected');
    }
  });
  ws.addEventListener('message', (e) => {
    // A socket given up on may still deliver what was on its way.
    if (live.ws !== ws) return;
    liveWatch?.heard();
    if (typeof e.data === 'string') onLiveText(e.data);
    else onLiveFrame(e.data);
  });
  ws.addEventListener('close', () => {
    if (live.ws !== ws) return;
    live.ws = null;
    liveWatch?.stop();
    if (live.pausedByHide) { setWs('paused'); return; }
    scheduleReconnect();
  });
}

/* ─── A connection that went quiet ───
   While a page listens, the service sends something at least every 2 s: the
   status every second, and a heartbeat when nothing else went out. A socket that
   hears nothing for 5 s (or doesn't open within 5 s) has stalled: the service
   stopped, or the connection died without closing (sleep, Wi-Fi). It is dropped
   and the page connects again, showing "Service offline" meanwhile. */

const LIVE_QUIET_MS = 5000;
/** @type {ReturnType<typeof watchdog> | null} */
let liveWatch = null;

/** @param {WebSocket} ws */
function watchLive(ws) {
  liveWatch?.stop();
  liveWatch = watchdog(LIVE_QUIET_MS, () => dropLive(ws));
}

/**
 * Gives up on socket `ws` and connects again (with the usual pauses).
 * @param {WebSocket} ws
 */
function dropLive(ws) {
  if (live.ws !== ws) return;
  live.ws = null;
  liveWatch?.stop();
  try { ws.close(); } catch { /* closing anyway */ }
  scheduleReconnect();
}

/**
 * A request to the service got no answer at all (see `unanswered` in lib/api.js):
 * the connection shows as offline, whatever the live socket said. An open
 * socket is dropped and connects again; one still opening keeps trying.
 */
export function liveUnanswered() {
  if (live.state === 'live' && live.ws) dropLive(live.ws);
  else if (live.state === 'connecting') setWs('offline');
}

function scheduleReconnect() {
  const delay = Math.min(10000, 700 * 2 ** live.retry++);
  setWs('offline');
  clearTimeout(live.timer);
  live.timer = setTimeout(connectLive, delay);
}

document.addEventListener('visibilitychange', () => {
  if (document.hidden) {
    // Let the service stop rendering previews while nobody looks.
    live.hideTimer = setTimeout(() => {
      if (live.ws) { live.pausedByHide = true; live.ws.close(); }
    }, 15000);
  } else {
    clearTimeout(live.hideTimer);
    if (live.pausedByHide) {
      live.pausedByHide = false;
      connectLive();
    } else if (!live.ws && !live.timer) connectLive();
  }
});

/** The device list asked for again after a hand-back or take-back, while it loads. @type {Promise<unknown> | null} */
let handBackLoad = null;

/** The screen list asked for again (as data.js's loadLcds does), when it was loaded. */
async function reloadScreens() {
  if (!Array.isArray(store.lcds)) return;
  const list = await apiMaybe('/api/lcds').catch(() => null);
  if (!Array.isArray(list)) return;
  store.lcds = list;
  emit('lcds', store.lcds);
}

function onLiveText(text) {
  let msg;
  try { msg = JSON.parse(text); } catch { return; }
  if (msg.type === 'status') {
    if (typeof msg.fps === 'number') store.stats.fps = msg.fps;
    if (typeof msg.fps_limit === 'number') store.stats.fps_limit = msg.fps_limit;
    if (typeof msg.render_ms === 'number') store.stats.render_ms = msg.render_ms;
    if (typeof msg.layout_gen === 'number') layoutIs(msg.layout_gen);
    emit('stats', store.stats);
    let handBacks = false;
    if (Array.isArray(msg.devices) && store.devices) {
      let changed = false;
      for (const s of msg.devices) {
        const d = store.devices.find((x) => x.id === s.id);
        if (d && s.status) { d.status = s.status; changed = true; }
        if (d && typeof s.paused === 'boolean') d.paused = s.paused;
        if (d && typeof s.held === 'boolean') d.held = s.held;
        if (isObj(d?.still) && s.plays !== undefined) d.still.plays = s.plays;
        // Handed back or taken back (here, on the capture page or elsewhere): the
        // device list says since when and with what.
        if (d && typeof s.handed_back === 'boolean' && s.handed_back !== isObj(d.handed_back)) handBacks = true;
      }
      if (changed) emit('devstatus');
    }
    // A screen handed back or taken back, with its device or on its own: the
    // screen list says so (its own page shows Take back or Hand back).
    const screenBacks = screenHandBacksChanged(msg.screens_handed_back, store.lcds);
    if ((handBacks || screenBacks) && !handBackLoad) {
      handBackLoad = Promise.all([
        handBacks ? loadDevices(true).catch(() => null) : null,
        screenBacks ? reloadScreens() : null,
      ])
        .then(() => emit('handback'))
        .finally(() => { handBackLoad = null; });
    }
    if (isObj(msg.profile)) emit('live-profile', msg.profile);
    if (Array.isArray(msg.fans)) applyFanLive(msg.fans);
    emit('status-live', msg);
  } else if (msg.type === 'event' && isObj(msg.entry)) {
    store.events.unshift(msg.entry);
    if (store.events.length > 200) store.events.length = 200;
    emit('event', msg.entry);
  } else if (msg.type === 'config') {
    // Saving the configuration failed, or works again (notices.js shows it).
    emit('live-config', msg);
  } else if (msg.type === 'themes') {
    // The themes changed (js/theme/appearance.js fetches them again).
    emit('live-themes', msg);
  } else if (msg.type === 'appearance') {
    emit('live-appearance', msg);
  } else if (msg.type === 'monitors') {
    // The monitors' brightness changed (js/shell/monitors.js).
    emit('monitors', msg.monitors);
  } else if (msg.type === 'dashboards') {
    // Home's dashboards changed (js/pages/home/boards.js reads them again).
    emit('live-dashboards', msg);
  }
}

export const FAN_HIST = 60;
/** Live fan readings (once a second): the latest values plus a minute of rpm history. */
export function applyFanLive(list, { history = true } = {}) {
  for (const f of list) {
    if (!isObj(f) || !f.device || !f.channel) continue;
    const key = `${f.device}/${f.channel}`;
    let e = store.fanLive.get(key);
    if (!e) { e = { hist: new Float32Array(FAN_HIST).fill(NaN), n: 0, i: 0 }; store.fanLive.set(key, e); }
    e.rpm = typeof f.rpm === 'number' ? f.rpm : null;
    e.duty = typeof f.duty === 'number' ? f.duty : null;
    e.state = f.state || e.state;
    if (history) {
      e.hist[e.i] = e.rpm ?? NaN;
      e.i = (e.i + 1) % FAN_HIST;
      e.n = Math.min(FAN_HIST, e.n + 1);
    }
  }
  emit('fans-live');
}

let layoutWanted = -1;
let layoutAskedAt = 0;
/**
 * Asks the service for the picture of the effect over the canvas (`view`: left,
 * top, right, bottom of the part shown, 0..1), or stops with null. It comes about
 * 15 times a second, only while asked for, into `live.canvas`.
 */
export function watchCanvas(view) {
  const same = view && live.canvasView && view.every((v, i) => v === live.canvasView[i]);
  if (same) return;
  live.canvasView = view ? [...view] : null;
  if (!view) live.canvas = null;
  sendCanvasWatch();
}

function sendCanvasWatch() {
  if (live.ws?.readyState !== WebSocket.OPEN) return;
  const v = live.canvasView;
  try { live.ws.send(JSON.stringify(v ? { type: 'canvas', on: true, view: v } : { type: 'canvas', on: false })); } catch { /* closing */ }
}

/** The layout's number now: a new one means LEDs moved, and the layout is fetched once (at most once a second). @param {number} gen */
function layoutIs(gen) {
  live.gen = gen;
  const t = performance.now();
  if (store.layout?.gen !== gen && (layoutWanted !== gen || t - layoutAskedAt > 3000) && t - layoutAskedAt > 1000) {
    layoutWanted = gen;
    layoutAskedAt = t;
    loadLayout(true).catch(() => { layoutWanted = -1; });
  }
}

function onLiveFrame(buf) {
  if (!(buf instanceof ArrayBuffer) || buf.byteLength < 5) return;
  const bytes = new Uint8Array(buf);
  if (bytes[0] === 2) {
    if (live.canvasView) { live.canvas = parseCanvasFrame(bytes); requestDraw(); }
    return;
  }
  if (bytes[0] !== 1) return;
  live.frame = bytes;
  layoutIs(new DataView(buf).getUint32(1, true));
  requestDraw();
}

/* ─── Everything that draws LEDs, on the kit's clock (kit/clock.js) ───
   Views draw only when they are on screen and something changed. A page without
   such a view asks for no frame, and the service, which sends the LEDs 30 times a
   second, sends it none. */

/** The views that draw LEDs. @type {Set<(frame: Uint8Array | null) => void>} */
const drawers = new Set();
const leds = { draw() { for (const fn of drawers) fn(live.frame); } };

/** How long a page is without LEDs before the service is told: going to another page takes less. */
const NO_LEDS_MS = 2000;
/** What the service was told last on this connection: whether it sends the LEDs. */
let ledsOn = true;
let ledsTimer = 0;

function ledsSoon() {
  clearTimeout(ledsTimer);
  ledsTimer = drawers.size ? 0 : setTimeout(sendLeds, NO_LEDS_MS);
}

function sendLeds() {
  const on = drawers.size > 0;
  if (on === ledsOn || live.ws?.readyState !== WebSocket.OPEN) return;
  try { live.ws.send(JSON.stringify({ type: 'leds', on })); } catch { return; /* closing */ }
  ledsOn = on;
}

/**
 * Draws LEDs: `fn` is called with the newest colours (null before the first)
 * whenever there may be something new, in the page's animation frame.
 * @param {(frame: Uint8Array | null) => void} fn
 * @returns {() => void}  To stop.
 */
export function drawLeds(fn) {
  drawers.add(fn);
  ledsSoon();
  sendLeds();
  return () => { if (drawers.delete(fn)) ledsSoon(); };
}
export function requestDraw() {
  if (drawers.size) frame(leds);
}

export { reducedMotion } from './kit/clock.js';

/* ─── Colours the canvases need, read from the theme's tokens ─── */

let cssCache = null;
export function cssColors() {
  if (cssCache) return cssCache;
  const cs = getComputedStyle(document.documentElement);
  const v = (n) => cs.getPropertyValue(n).trim();
  cssCache = {
    plate: v('--ill-plate'), body: v('--ill-body'), detail: v('--ill-detail'), stroke: v('--ill-stroke'),
    screen: v('--ill-screen'), diffuser: v('--ill-diffuser'), recess: v('--ill-recess'), trim: v('--ill-trim'), ledOff: v('--led-off'), rim: v('--led-rim'),
    accent: v('--accent'), line: v('--line'), lineStrong: v('--line-strong'), text: v('--text'),
    text2: v('--text-2'), text3: v('--text-3'), surface1: v('--surface-1'), surface3: v('--surface-3'), bg: v('--bg'),
  };
  return cssCache;
}
export function themeChanged() {
  cssCache = null;
  emit('theme-colors');
  requestDraw();
}

/* ═════════════════════════════ Router ═════════════════════════════ */

/**
 * The pages by name, as their modules set them: `PAGES.x = { title, key, mount }`.
 * A page registered with registerPage() is known before its module loads (its
 * addresses work, other pages can link to it) and loads the first time it opens,
 * or ahead of that (preloadPage). Its name is its address's first part
 * (`#/cooling`), or what lib/route.js's MOUNTS says (`#/modules/extensions/capture` is `capture`);
 * old addresses lead to new ones there (REDIRECTS).
 *
 * As a page opens, `view` ({ name, title, rest }) and then `route` (its name)
 * are emitted, before it mounts.
 */
export const PAGES = {};
let currentPage = null;

/** The browser tab's title; written only when it is another one (pages set it whenever they draw). @param {string} text */
export function setTitle(text) {
  if (document.title !== text) document.title = text;
}

/** The address the page shows, to go back to when the user stays on it. */
let shownHash = '';
/** Page modules loading or loaded, by page name. @type {Map<string, Promise<void>>} */
const pageLoads = new Map();
/** Counts the routes asked for, so a page that loads late never replaces a later one. */
let routes = 0;

const pageOf = (hash) => parseHash(hash, (name) => Object.hasOwn(PAGES, name));

/**
 * Makes page `name` known before its module loads; `load` imports the module,
 * which sets `PAGES[name]` (and may set other pages it brings along). A page
 * already set stays as it is.
 * @param {string} name
 * @param {() => Promise<unknown>} load
 */
export function registerPage(name, load) {
  if (!Object.hasOwn(PAGES, name)) PAGES[name] = { load };
}

/**
 * Loads page `name`'s module, once; resolves at once for a page that is loaded.
 * Fails when the module can't be loaded or doesn't set the page.
 * @param {string} name
 * @returns {Promise<void>}
 */
function loadPage(name) {
  const page = PAGES[name];
  if (!page || page.mount) return Promise.resolve();
  let load = pageLoads.get(name);
  if (!load) {
    // Its words first (language.js), so the module may call t() as it loads.
    load = Promise.all([loadPageWords(name), READINGS_ON.includes(name) && language() !== 'en' ? loadDevices().catch(() => {}) : null]).then(page.load).then(() => {
      if (!PAGES[name]?.mount) throw new Error(`The ${name} page's module doesn't set PAGES.${name}.`);
      try { sessionStorage.removeItem(RELOADED); } catch { /* nothing kept */ }
    });
    pageLoads.set(name, load);
    // The next try loads it anew (a reload is what helps when a file is missing).
    load.catch(() => pageLoads.delete(name));
  }
  return load;
}

/**
 * Loads the page an address shows ahead of opening it, such as when a link to it
 * is pointed at or reached with the keyboard; a page that fails to load says so
 * when it opens.
 * @param {string | null} hash
 */
export function preloadPage(hash) {
  if (hash !== null && isRoute(hash)) loadPage(pageOf(hash).name).catch(() => {});
}

/**
 * Loads the page an address shows (registerPage): resolves once it can open,
 * fails when it can't be loaded.
 * @param {string} hash
 * @returns {Promise<void>}
 */
export function loadPageOf(hash) {
  return loadPage(pageOf(hash).name);
}

/**
 * The view an address shows: pages built anew for another key, and pages showing
 * another menu for the same key (`device:<id>`), so their editors stay. A page
 * that isn't loaded yet (loadPageOf) is known only by its name.
 * @param {string} hash
 */
export function viewKey(hash) {
  const { name, rest } = pageOf(hash);
  const page = PAGES[name];
  return page.mount && page.key ? page.key(rest) : name;
}
/** The address of the view on show. */
export const routedHash = () => shownHash;

/**
 * Shows the view the address names. A page whose module isn't loaded yet loads
 * first, and the view on show stays until it has; if it can't be loaded, that is
 * what shows instead.
 * @param {boolean} [userNavigated]  Whether the user went there (scrolls up and moves the focus).
 */
export function route(userNavigated = true) {
  // In-page anchors such as the skip link are not routes.
  if (currentPage && !isRoute(location.hash)) return;
  const { name, rest, canonical } = pageOf(location.hash);
  if (canonical) history.replaceState(history.state, '', canonical);
  const turn = ++routes;
  const page = PAGES[name];
  if (!page.mount) {
    loadPage(name).then(
      () => { if (turn === routes) route(userNavigated); },
      (e) => {
        if (turn !== routes) return;
        reloadOnce(name, e).then((reloading) => { if (!reloading && turn === routes) showPage(name, unloadedPage(name, e), rest, userNavigated); });
      },
    );
    return;
  }
  showPage(name, page, rest, userNavigated);
}

/** Set while the website loads again for a page's module that didn't come (reloadOnce); a page that loads clears it. */
const RELOADED = 'candela.page-reload';

/**
 * A page's module that didn't come (a network that came up just then): the browser keeps
 * that failure for the page's life, so importing it again fails as well, and only loading
 * the website again brings it. That happens once, after a moment, if the service answers;
 * if it doesn't (stopped), or the page still can't be loaded after, the page says so
 * (unloadedPage). A module that came but failed in itself (any error but the browser's
 * TypeError for a file that didn't come) says so at once: the same file would fail again.
 * Whether it loads again.
 * @param {string} name @param {unknown} error
 * @returns {Promise<boolean>}
 */
async function reloadOnce(name, error) {
  if (!(error instanceof TypeError)) return false;
  try {
    if (sessionStorage.getItem(RELOADED)) return false;
    sessionStorage.setItem(RELOADED, name);
  } catch { return false; }
  await new Promise((ok) => { setTimeout(ok, 1000); });
  try {
    await fetch(location.pathname, { method: 'HEAD', cache: 'no-store' });
  } catch {
    try { sessionStorage.removeItem(RELOADED); } catch { /* nothing kept */ }
    return false;
  }
  console.warn(`Candela: the ${name} page couldn't be loaded; loading the website again.`, error);
  location.reload();
  return true;
}

/**
 * What shows in place of a page whose module couldn't be loaded (the service
 * stopped, or was updated meanwhile): a reload loads the website as it is now.
 * @param {string} name @param {unknown} error
 */
function unloadedPage(name, error) {
  console.error(`Candela: the ${name} page couldn't be loaded.`, error);
  return {
    title: t('notLoaded'),
    cls: 'unloaded',
    key: () => `unloaded:${name}`,
    mount(/** @type {HTMLElement} */ root) {
      root.append(h('div', { class: 'empty' },
        h('p', { class: 'empty-title' }, t('unloadedTitle')),
        h('p', { class: 'empty-text' }, t('unloadedText')),
        btn(t('loadAgain'), () => location.reload(), { primary: true, icon: 'refresh' })));
    },
  };
}

/** How many page errors the log is told about in an hour, at most. */
const ERRORS_AN_HOUR = 10;
/** When the log was told about the page errors of the last hour. @type {number[]} */
const errorsTold = [];

/**
 * The first line of an error's message, without what may be the user's own text
 * (anything in double quotes or backticks), at most 300 characters.
 * @param {unknown} error
 */
export function errorLine(error) {
  const text = error instanceof Error ? `${error.name}: ${error.message}` : String(error ?? '');
  const line = text.split('\n')[0].replace(/"[^"]*"|`[^`]*`/g, '…');
  return line.length > 300 ? `${line.slice(0, 300)}…` : line;
}

/**
 * Tells the service's log about an error that broke a page (the window has no
 * console): its message's first line ({@link errorLine}), and the website's file
 * and line it came from, at most ten an hour. Errors of files from elsewhere (a
 * browser extension) aren't told. Through the API, so only what may write may tell.
 * @param {unknown} error @param {string} [file] @param {number} [line]
 */
export function tellLog(error, file, line) {
  let where = { file: '', line: 0 };
  const stack = error instanceof Error ? String(error.stack ?? '') : '';
  const at = /(https?:\/\/[^\s)]+):(\d+):\d+/.exec(stack);
  if (file) where = { file, line: line ?? 0 };
  else if (at) where = { file: at[1], line: Number(at[2]) };
  try {
    const url = new URL(where.file, location.href);
    if (where.file && url.origin !== location.origin) return;
    where.file = url.pathname;
  } catch { where.file = ''; }
  const now = Date.now();
  while (errorsTold.length && now - errorsTold[0] >= 3600_000) errorsTold.shift();
  if (errorsTold.length >= ERRORS_AN_HOUR) return;
  errorsTold.push(now);
  api.post('/api/log/page-error', { message: errorLine(error), file: where.file, line: where.line }).catch(() => {});
}

/** Listens once for errors nothing caught, and tells the log ({@link tellLog}). */
export function tellLogOfErrors() {
  // Only errors a script threw: the browser's own notes come without one (a
  // ResizeObserver that couldn't deliver everything in one frame).
  window.addEventListener('error', (e) => { if (e.error) tellLog(e.error, e.filename, e.lineno); });
  window.addEventListener('unhandledrejection', (e) => tellLog(e.reason));
}

/**
 * What shows in place of a page that threw while it was built: the error's first
 * line, and the ways on (load again, the problem report).
 * @param {HTMLElement} root @param {string} name @param {unknown} error
 */
function brokenPage(root, name, error) {
  console.error(`Candela: the ${name} page ran into an error.`, error);
  tellLog(error);
  root.replaceChildren(h('div', { class: 'empty' },
    h('p', { class: 'empty-title' }, t('brokenTitle')),
    h('p', { class: 'empty-text' }, errorLine(error)),
    btn(t('loadAgain'), () => location.reload(), { primary: true, icon: 'refresh' }),
    h('a', { class: 'btn ghost', href: '#/settings/expert/problem-report' }, h('span', {}, t('report')))));
}

/**
 * Shows `page` as the view of the address on show.
 * @param {string} name @param {any} page @param {string[]} rest @param {boolean} userNavigated
 */
function showPage(name, page, rest, userNavigated) {
  shownHash = location.hash;
  const key = page.key ? page.key(rest) : name;
  // The shell follows first (the navigation, and the header's title before the
  // page says its own), then whatever else follows the page on show.
  emit('view', { name, title: page.title, rest });
  emit('route', name);
  if (currentPage?.key === key) {
    // The same view with other details (a menu): let the page follow.
    currentPage.update?.(rest);
    return;
  }
  if (currentPage) {
    // What the view left opened goes with it. (Before the first view only the shell can
    // have opened something: a search begun while the service was still starting.)
    closePopups();
    for (const d of document.querySelectorAll('dialog')) if (d.open) d.close();
    currentPage.ctrl.abort();
    try { currentPage.cleanup?.(); } catch { /* ignore */ }
  }
  const main = $('#main');
  fill(main);
  const ctrl = new AbortController();
  currentPage = { name, key, ctrl, cleanup: null, update: null };
  setTitle(`${page.title} – Candela`);
  const root = h('div', { class: `page page-${page.cls || name}` });
  main.append(root);
  /** @type {unknown} */
  let res;
  try {
    res = page.mount(root, ctrl.signal, rest);
  } catch (e) {
    brokenPage(root, name, e);
  }
  if (typeof res === 'function') currentPage.cleanup = res;
  else if (isObj(res)) { currentPage.cleanup = res.cleanup || null; currentPage.update = res.update || null; }
  // Back, Forward and a reload: where it was scrolled to and what had the focus; a new address starts at the top.
  const kept = history.state?.view;
  if (isObj(kept) && typeof kept.scroll === 'number') restoreView(/** @type {any} */ (kept));
  else if (userNavigated) {
    window.scrollTo(0, 0);
    viewStart.focus();
  }
}

/* ─── Where a view was: kept in its history entry, for Back and Forward ─── */

// The browser's own restoring scrolls before the page has its content: the router does it.
try { history.scrollRestoration = 'manual'; } catch { /* an old browser */ }

/** How often the place is written while scrolling, and how long Back waits for the content to reach it, in ms. */
const KEEP_MS = 250;
const RESTORE_MS = 2000;
let keepTimer = 0;
/** Stops a restore that waits for the content: the user scrolled or typed first. */
let stopRestore = () => {};

/**
 * Writes where the view is scrolled to and what has the focus into its history
 * entry, at most every KEEP_MS (at the change of address the old entry can no
 * longer be written). A page's own state in it stays.
 */
function keepView() {
  if (keepTimer || !currentPage) return;
  keepTimer = window.setTimeout(() => {
    keepTimer = 0;
    if (!currentPage || location.hash !== shownHash) return;
    const main = $('#main');
    const a = document.activeElement;
    const focus = main && a instanceof HTMLElement && a !== main && main.contains(a) ? placeOf(a, focusables(main), main) : null;
    const state = isObj(history.state) ? history.state : {};
    try { history.replaceState({ ...state, view: { scroll: Math.round(window.scrollY), focus } }, '', location.href); } catch { /* too many calls: the next one */ }
  }, KEEP_MS);
}
window.addEventListener('scroll', keepView, { passive: true });
document.addEventListener('focusin', keepView);

/**
 * Back or Forward to a view: its scroll position and its focus come back once the
 * page has its content (it may load), within RESTORE_MS; a scroll or key of the
 * user's on the way ends the wait.
 * @param {{ scroll: number, focus?: { key: string, nth: number } | null }} kept
 */
function restoreView(kept) {
  stopRestore();
  const until = performance.now() + RESTORE_MS;
  let raf = 0;
  const done = () => { cancelAnimationFrame(raf); for (const ev of STOPS) window.removeEventListener(ev, done, true); stopRestore = () => {}; };
  const STOPS = ['wheel', 'touchstart', 'keydown', 'pointerdown'];
  for (const ev of STOPS) window.addEventListener(ev, done, { capture: true, passive: true });
  stopRestore = done;
  const step = () => {
    const room = document.documentElement.scrollHeight - window.innerHeight;
    if (room + 1 < kept.scroll && performance.now() < until) { raf = requestAnimationFrame(step); return; }
    done();
    window.scrollTo(0, Math.min(kept.scroll, Math.max(0, room)));
    const main = $('#main');
    const el = main && kept.focus ? findAgain(focusables(main), kept.focus, main) : null;
    if (el instanceof HTMLElement) el.focus({ preventScroll: true });
    else viewStart.focus();
  };
  step();
}

/**
 * Where the focus goes when the user opens a view: the page itself, or where
 * the shell says (its page header's title, so the header's actions and tabs
 * come next with Tab; shell/app.js).
 */
export const viewStart = {
  focus() { $('#main')?.focus({ preventScroll: true }); },
};

/* ─── Unsaved work: asked about before it would be lost ─── */

const unsavedChecks = new Set();
/**
 * Registers an editor's unsaved work until `signal` aborts (without one, for as
 * long as the website is open). `check(to)` says what would be lost, as a short
 * phrase ("the curve of Front intake"), or nothing. `to` is the key of the view the
 * user goes to (see {@link viewKey}), or null when the tab closes; work that
 * survives a navigation says nothing for it.
 * @param {(to: string | null) => string | null | undefined | false} check
 * @param {AbortSignal} [signal]
 */
export function guardUnsaved(check, signal) {
  if (signal?.aborted) return;
  unsavedChecks.add(check);
  signal?.addEventListener('abort', () => unsavedChecks.delete(check), { once: true });
}
/**
 * What would be lost by going to view `to` (null: closing the tab), as phrases.
 * @param {string | null} to
 * @returns {string[]}
 */
export function unsavedWork(to) {
  const out = new Set();
  for (const check of unsavedChecks) {
    try {
      const what = check(to);
      if (what) out.add(String(what));
    } catch { /* a broken check never keeps anyone on the page */ }
  }
  return [...out];
}

export const deviceHref = (id, menu) => `#/devices/${enc(id)}${menu ? `/${menu}` : ''}`;
