// @ts-check
// One clock for everything the kit draws live: graphs, sparklines, gauges and
// device drawings ask it for a frame instead of keeping timers of their own, so
//
// - a dashboard of dozens of cards draws in one animation frame, after the
//   page's own work, and nothing reads the layout while drawing (sizes come
//   from one ResizeObserver, visibility from one IntersectionObserver). The
//   live LEDs of the pages' own drawings (core.js, requestDraw) are in it too: a
//   drawing asked for by another one's is drawn in the same frame, as a second
//   frame costs the browser and the graphics card as much as the first;
// - nothing draws while the window is hidden, and a drawing out of view waits
//   until it scrolls into view;
// - graphs that follow the time move together, once a second, and only while
//   something shows the time;
// - canvases take their colours from the theme's roles and draw again when the
//   theme changes: the clock listens for it, nothing polls.

import { signal } from '../base/lit.js';

/** Something the clock draws: `draw(now)` runs in an animation frame. @typedef {{ draw(now: number): void }} Drawable */

/** @type {Set<Drawable>} */
const due = new Set();
let raf = 0;
/** What the frame being drawn has drawn, while it is. @type {Set<Drawable> | null} */
let drawn = null;

/**
 * Draws `d` in the next animation frame, once however often it is asked. Asked
 * while a frame is being drawn, it is drawn in that one, unless it already was.
 * While the window is hidden it waits until the window shows again.
 * @param {Drawable} d
 */
export function frame(d) {
  due.add(d);
  if (!raf && !drawn && !document.hidden) raf = requestAnimationFrame(flush);
}

/** Forgets a drawing that was asked for (its element left the page). @param {Drawable} d */
export function cancelFrame(d) {
  due.delete(d);
  along.delete(d);
}

/** Drawings that wait for a frame to go along with, and from when on. @type {Map<Drawable, number>} */
const along = new Map();
/** How long after its time a drawing still waits for another one's frame, in ms. */
const ALONG = 28;

/**
 * Draws `d` in `ms`, for what moves by itself (an effect's picture): with the
 * first frame that is drawn from then on, or in one of its own when none came
 * soon after. Beside live LEDs it so takes no frames of its own.
 * @param {Drawable} d @param {number} ms
 */
export function frameIn(d, ms) {
  const at = performance.now() + ms;
  along.set(d, at);
  setTimeout(() => {
    if (along.get(d) !== at) return;
    along.delete(d);
    frame(d);
  }, ms + ALONG);
}

function flush() {
  raf = 0;
  if (!due.size) return;
  const now = Date.now();
  const at = performance.now();
  for (const [d, from] of along) {
    if (from > at) continue;
    along.delete(d);
    due.add(d);
  }
  drawn = new Set();
  // What a drawing asks for meanwhile is added at the set's end, and comes in turn.
  for (const d of due) {
    if (drawn.has(d)) continue;
    due.delete(d);
    drawn.add(d);
    try {
      d.draw(now);
    } catch (e) {
      // One broken drawing doesn't stop the others; the error still shows.
      queueMicrotask(() => { throw e; });
    }
  }
  drawn = null;
  if (due.size && !raf && !document.hidden) raf = requestAnimationFrame(flush);
}

/* ─── The time, once a second ─── */

let tickTimer = 0;
let watched = false;

/**
 * The time (ms since 1970), new every second while something reads it and the
 * window shows. Graphs that follow the time and "last seen 2 min ago" read it;
 * without readers the timer stops.
 */
export const now = signal(Date.now(), {
  watched() { watched = true; schedule(); },
  unwatched() { watched = false; clearTimeout(tickTimer); tickTimer = 0; },
});

function schedule() {
  clearTimeout(tickTimer);
  tickTimer = 0;
  if (!watched || document.hidden) return;
  // On the whole second, so every reader moves at the same moment.
  tickTimer = window.setTimeout(() => {
    tickTimer = 0;
    now.value = Date.now();
    schedule();
  }, 1000 - (Date.now() % 1000) + 2);
}

document.addEventListener('visibilitychange', () => {
  if (document.hidden) {
    clearTimeout(tickTimer);
    tickTimer = 0;
    return;
  }
  if (due.size && !raf) raf = requestAnimationFrame(flush);
  if (watched) {
    now.value = Date.now();
    schedule();
  }
});

/* ─── Sizes and visibility, observed once for the whole page ─── */

/** @type {WeakMap<Element, (e: ResizeObserverEntry) => void>} */
const sized = new WeakMap();
/** @type {ResizeObserver | null} */
let sizes = null;

/**
 * Calls `fn` with the element's size whenever it changes (between layout and
 * paint, so drawing then never forces a layout), until `life` aborts. With
 * `devicePixels` the device pixels count too: a window moved to a screen with
 * another scale reports it.
 * @param {Element} el @param {(e: ResizeObserverEntry) => void} fn @param {AbortSignal} life
 * @param {{ devicePixels?: boolean }} [opts]
 */
export function watchSize(el, fn, life, { devicePixels = false } = {}) {
  if (life.aborted) return;
  sizes ||= new ResizeObserver((entries) => {
    for (const e of entries) sized.get(e.target)?.(e);
  });
  sized.set(el, fn);
  try {
    sizes.observe(el, devicePixels ? { box: 'device-pixel-content-box' } : undefined);
  } catch {
    sizes.observe(el);
  }
  life.addEventListener('abort', () => { sizes?.unobserve(el); sized.delete(el); }, { once: true });
}

/** @type {WeakMap<Element, (visible: boolean) => void>} */
const viewed = new WeakMap();
/** @type {IntersectionObserver | null} */
let views = null;

/**
 * Calls `fn(true)` when the element comes near the window's view (or the
 * scrolled pane's), `fn(false)` when it leaves, until `life` aborts. An element
 * that isn't laid out (a closed card) is out of view.
 * @param {Element} el @param {(visible: boolean) => void} fn @param {AbortSignal} life
 */
export function watchView(el, fn, life) {
  if (life.aborted) return;
  views ||= new IntersectionObserver((entries) => {
    for (const e of entries) viewed.get(e.target)?.(e.isIntersecting);
  }, { rootMargin: '160px' });
  viewed.set(el, fn);
  views.observe(el);
  life.addEventListener('abort', () => { views?.unobserve(el); viewed.delete(el); }, { once: true });
}

/**
 * Sizes a canvas's drawing surface for its size on the screen (CSS pixels) and
 * the screen's scale; returns its context, scaled so drawing is in CSS pixels.
 * Setting the size clears the canvas, so it is set only when it changed.
 * @param {HTMLCanvasElement} canvas @param {number} w @param {number} h @param {number} dpr
 */
export function fitCanvas(canvas, w, h, dpr) {
  const pw = Math.max(1, Math.round(w * dpr)), ph = Math.max(1, Math.round(h * dpr));
  if (canvas.width !== pw) canvas.width = pw;
  if (canvas.height !== ph) canvas.height = ph;
  const ctx = /** @type {CanvasRenderingContext2D} */ (canvas.getContext('2d'));
  ctx.setTransform(pw / Math.max(1, w), 0, 0, ph / Math.max(1, h), 0, 0);
  return ctx;
}

/**
 * The CSS size and scale a ResizeObserver entry reports for a canvas.
 * @param {ResizeObserverEntry} e
 */
export function entrySize(e) {
  const box = e.contentBoxSize?.[0];
  const w = box ? box.inlineSize : e.contentRect.width;
  const h = box ? box.blockSize : e.contentRect.height;
  const px = e.devicePixelContentBoxSize?.[0];
  const dpr = px && w ? px.inlineSize / w : (window.devicePixelRatio || 1);
  return { w, h, dpr: Math.min(3, Math.max(1, dpr)) };
}

/* ─── Colours from the theme ─── */

/**
 * Changes whenever the theme's colours may have changed: the theme or the
 * accent switched, the system went dark, forced colours came on, a style sheet
 * arrived, or the theme engine said so (colorsChanged()). A canvas reads its
 * colours again when it does.
 */
export const colors = signal(0);

/** Tells the kit the theme's colours changed in a way it can't see (a sheet set from script). */
export function colorsChanged() {
  colors.value++;
}

let listening = false;
function listen() {
  if (listening) return;
  listening = true;
  // The theme and the accent are attributes of <html>; roles set from script
  // change its style attribute.
  new MutationObserver(colorsChanged).observe(document.documentElement, {
    attributes: true, attributeFilter: ['data-theme', 'data-accent', 'data-density', 'class', 'style'],
  });
  // A theme's sheet added to the page counts once it has loaded.
  new MutationObserver((records) => {
    for (const r of records) {
      for (const n of r.addedNodes) {
        if (n instanceof HTMLLinkElement && n.rel === 'stylesheet') n.addEventListener('load', colorsChanged, { once: true });
      }
      if (r.removedNodes.length) colorsChanged();
    }
  }).observe(document.head, { childList: true });
  for (const q of ['(prefers-color-scheme: dark)', '(forced-colors: active)', '(prefers-contrast: more)']) {
    matchMedia(q).addEventListener('change', colorsChanged);
  }
}

/** @type {CanvasRenderingContext2D | null} */
let scratch = null;

/**
 * A colour as a canvas takes it: the value of a custom property the element
 * sees (`--series-1`), checked on a scratch canvas. A value the canvas can't
 * read gives `fallback`.
 * @param {CSSStyleDeclaration} cs  The element's computed style.
 * @param {string} name @param {string} [fallback]
 */
function colorOf(cs, name, fallback = '#808080') {
  const raw = cs.getPropertyValue(name).trim();
  if (!raw) return fallback;
  scratch ||= /** @type {CanvasRenderingContext2D} */ (document.createElement('canvas').getContext('2d'));
  scratch.fillStyle = '#010203';
  scratch.fillStyle = raw;
  const a = scratch.fillStyle;
  scratch.fillStyle = '#fefdfc';
  scratch.fillStyle = raw;
  return a === scratch.fillStyle ? a : fallback;
}

/**
 * The colours the element sees for these custom properties, by name; read
 * again only after the theme changed. `cache` is the element's own record.
 * @template {string} K
 * @param {Element} el @param {Record<K, string>} names  Key → custom property.
 * @param {{ version: number, values: Record<K, string> } | null} cache
 * @returns {{ version: number, values: Record<K, string> }}
 */
export function themeColors(el, names, cache) {
  listen();
  const version = colors.peek();
  if (cache && cache.version === version) return cache;
  const cs = getComputedStyle(el);
  const values = /** @type {Record<K, string>} */ ({});
  for (const k of /** @type {K[]} */ (Object.keys(names))) values[k] = colorOf(cs, names[k]);
  return { version, values };
}

/**
 * Draws `d` again whenever the theme's colours change, until `life` aborts.
 * @param {Drawable} d @param {AbortSignal} life
 */
export function onColors(d, life) {
  listen();
  if (life.aborted) return;
  const stop = colors.subscribe(() => frame(d));
  life.addEventListener('abort', stop, { once: true });
}

/** @type {MediaQueryList | null} */
let lessMotion = null;
/** Whether the user asked for less motion. Every drawing asks at every frame. */
export const reducedMotion = () => (lessMotion ??= matchMedia('(prefers-reduced-motion: reduce)')).matches;
