// Device drawings: every device drawn as itself, with live LEDs, plus identify
// and walk on the real hardware.

import { clamp, enc, num, r2, TAU } from './lib/util.js';
import { createDrawingCache } from './lib/drawing-cache.js';
import { detailAt, genericDrawing as drawGeneric, LED_ON_MIN, medianPitch, nearestLed, normalizeDrawing, screenDrawing, wholeMm, zoneLeds } from './lib/drawing.js';
import { Pace, sameLeds } from './lib/frames.js';
import {
  api, ApiError, btn, bus, cssColors, drawLeds, emit, fill, h, live, on, reducedMotion,
  reportError, requestDraw, store, svg,
} from './core.js';
import { messages } from './lib/i18n.js';
import { LivePicture } from './live-picture.js';
import { deviceLedCount, deviceMode, findDevice, KIND_LABEL, lcdFor, optionsIn } from './data.js';

const t = messages('shell.drawing', {
  paused: 'Paused for a game',
  held: 'Held still: a game runs',
  own: 'Runs its own lighting',
  notIdentified: 'Couldn\'t identify {name}',
});

/* ═════════════════════════════ Device drawings ═════════════════════════════
   Every device is drawn as itself: a front-view line drawing in millimetres from
   GET /api/devices/{id}/drawing, with flat LEDs where they physically are. Older
   services have no drawings; a generic drawing is then made from the zones. */

// The screen paired with it too (a COMMANDER CORE's LCD cap): the drawing shows it.
const devSig = (d) => JSON.stringify([d?.zones, d?.product, d?.info?.product, optionsIn(d, 'layout').map((o) => o.value), d?.board?.shape, d?.screen_pairing?.screen]);

const drawings = createDrawingCache({
  lookup(id) {
    const dev = findDevice(id);
    return { dev, lcd: dev ? null : (store.lcds || []).find((l) => l.id === id) || null };
  },
  signature: (dev, lcd) => (dev ? devSig(dev) : lcd ? `lcd:${lcd.info?.width}x${lcd.info?.height}` : 'none'),
  feature: { get: () => store.features.drawing, set: (v) => { store.features.drawing = v; } },
  fetch: (id, dev) => api.get(`/api/devices/${enc(id)}/drawing`).then((d) => normalizeDrawing(d, deviceLedCount(dev))),
  generic: (dev) => genericDrawing(dev),
  screen: (lcd) => screenDrawing(lcd),
});

/** The drawing of a device (never rejects: falls back to a generic drawing). */
export function getDrawing(id, opts) {
  return drawings.get(id, opts);
}
export const cachedDrawing = (id) => drawings.cached(id);
export function invalidateDrawing(id) {
  drawings.forget(id);
  emit('drawing', id);
}

/* The geometry lives in lib/drawing.js (the kit's <cd-device-art> draws from it
   too); these pages keep importing it from here until they move to the kit. */
export { LED_ON_MIN, medianPitch, P, screenDrawing, wholeMm } from './lib/drawing.js';

/**
 * The service's live LED preview, as the kit's <cd-device-art> takes it (its
 * `feed`): the newest frame, and a way to hear of each new one.
 * @type {import('./kit/device-art.js').LedFeed}
 */
export const liveLeds = {
  get frame() { return live.frame; },
  watch(fn) {
    const stop = drawLeds(() => fn());
    requestDraw();
    return stop;
  },
};

/** A generic drawing of a device from the store, with its screen and its kind's name. */
function genericDrawing(dev) {
  return drawGeneric(dev, { lcd: dev ? lcdFor(dev) : null, kindLabel: KIND_LABEL[dev?.info?.kind || 'other'], driverLeds: deviceLedCount(dev) });
}

/** A small static drawing (thumbnails, lists, the device switcher). */
export function drawingSvg(dr, { lod = 2, leds = false, cls = 'thumb-svg' } = {}) {
  if (!dr) return svg('svg', { class: cls, viewBox: '0 0 10 10', 'aria-hidden': 'true' });
  // A board alone: what hangs on its headers is left out.
  const [W, H] = dr.size_mm;
  const m = Math.max(W, H) * 0.04;
  const g = svg('g', {}, dr.picture ? svg('image', { href: dr.picture, width: W, height: H, preserveAspectRatio: 'none' }) : null);
  for (const p of dr.paths) {
    if (num(p.lod, 1) > lod || (dr.full_mm && num(dr.zones[p.zone]?.rect_mm?.[1]) >= H)) continue;
    g.append(svg('path', { d: p.d, class: `p-${p.role || 'detail'}`, 'vector-effect': 'non-scaling-stroke' }));
  }
  if (leds) {
    const r = Math.max(W, H) / 70;
    for (const l of dr.leds) g.append(svg('circle', { cx: r2(l.x), cy: r2(l.y), r: r2(r), class: 'p-led' }));
  }
  return svg('svg', { class: cls, viewBox: `${r2(-m)} ${r2(-m)} ${r2(W + 2 * m)} ${r2(H + 2 * m)}`, preserveAspectRatio: 'xMidYMid meet', 'aria-hidden': 'true' }, g);
}

/** A thumbnail element that fills in once the drawing is known. */
export function deviceThumb(id, opts = {}) {
  const box = h('span', { class: ['thumb', opts.cls] });
  const put = (dr) => fill(box, drawingSvg(dr, opts));
  const now = cachedDrawing(id);
  if (now) put(now);
  else { put(null); getDrawing(id).then(put); }
  return box;
}

/* ─── Live LEDs on a drawing ─── */

/**
 * A device drawn on a plate: the static drawing as SVG, LEDs as flat shapes on a
 * canvas with the same transform, the LCD's live picture inside its screen.
 * Each frame only reads colours and draws; nothing in the DOM changes.
 */
export class Plate {
  /**
   * variant: 'card' | 'page' | 'layout' (big, with numbers and chain arrows).
   * pad: padding in CSS px around the drawing.
   */
  constructor({ variant = 'card', pad = 16, numbers = false, lcdMs = 1000, label = '' } = {}) {
    this.variant = variant;
    this.pad = pad;
    this.numbers = numbers;
    this.lcdMs = lcdMs;
    this.el = h('div', { class: ['plate', `plate-${variant}`], role: 'img', 'aria-label': label });
    this.svgEl = svg('svg', { class: 'plate-svg', 'aria-hidden': 'true' });
    this.g = svg('g');
    this.svgEl.append(this.g);
    // The drawing with the LCD's picture on it; the overlays lie over both.
    this.art = h('div', { class: 'plate-art' }, this.svgEl);
    this.over = svg('svg', { class: 'plate-svg', 'aria-hidden': 'true' });
    this.canvas = h('canvas', { class: 'plate-leds', 'aria-hidden': 'true' });
    // The LEDs' numbers, over the LEDs: a key's is on the key.
    this.nums = svg('svg', { class: 'plate-svg plate-nums', 'aria-hidden': 'true' });
    this.noteEl = h('div', { class: 'plate-note', hidden: true });
    this.el.append(this.art, this.over, this.canvas, this.nums, this.noteEl);
    this.ctx = this.canvas.getContext('2d');
    this.dr = null;
    this.devId = null;
    this.start = -1;
    this.cssW = 0; this.cssH = 0; this.dpr = 1;
    this.s = 1; this.ox = 0; this.oy = 0;
    this.visible = true;
    this.dirty = true;
    this.off = false;
    this.lastFrame = null;
    this.pace = new Pace();
    this.hlZone = null;
    /** LEDs marked without a zone, [from, to) (a strip of a monitor backlight), or null. */
    this.hlLeds = null;
    this.walkLed = -1;
    /** The LCD's picture, and where its screen is on the drawing (mm). @type {LivePicture | null} */
    this.image = null;
    this.screenMm = [0, 0, 0, 0];
    this.lcdId = null;
    this.lcdTimer = 0;
    this.lcdEtag = null;
    this.lcdBusy = false;
    this.ro = new ResizeObserver((entries) => this.resize(entries[0].contentRect));
    this.ro.observe(this.el);
    this.io = new IntersectionObserver((es) => {
      const v = es.some((e) => e.isIntersecting);
      if (v !== this.visible) { this.visible = v; if (v) { this.dirty = true; requestDraw(); this.pollLcd(); } }
    }, { rootMargin: '120px' });
    this.io.observe(this.el);
    this.stopLeds = drawLeds((f) => this.draw(f));
    this.onColors = () => { this.dirty = true; this.drawOverlay(); requestDraw(); };
    bus.addEventListener('theme-colors', this.onColors);
  }

  destroy() {
    this.stopLeds();
    bus.removeEventListener('theme-colors', this.onColors);
    this.ro.disconnect();
    this.io.disconnect();
    clearTimeout(this.lcdTimer);
    this.lcdTimer = 0;
    this.lcdId = null;
    this.image?.clear();
  }

  /** Where the device's colours sit in the preview frames (-1: not driven by effects). */
  setStart(start) { if (start !== this.start) { this.start = start; this.dirty = true; requestDraw(); } }

  setNote(text) {
    if (this.noteEl.textContent === (text || '')) return;
    this.noteEl.hidden = !text;
    this.noteEl.textContent = text || '';
  }

  setOff(off) {
    if (off === this.off) return;
    this.off = off;
    this.el.classList.toggle('off', off);
    this.dirty = true;
    requestDraw();
  }

  setDrawing(dr) {
    this.dr = dr;
    fill(this.g);
    this.image?.clear();
    this.image?.el.remove();
    this.image = null;
    this.lcdEtag = null;
    if (!dr) { this.dirty = true; requestDraw(); return; }
    const scr = dr.screen && Array.isArray(dr.screen.rect_mm) ? dr.screen : null;
    // Its size in millimetres, for a page that sizes the plate to the drawing (devices.css).
    this.el.style.setProperty('--plate-w', String(Math.max(1, num(wholeMm(dr)[0], 1))));
    this.el.style.setProperty('--plate-h', String(Math.max(1, num(wholeMm(dr)[1], 1))));
    if (dr.picture) this.g.append(svg('image', { href: dr.picture, width: num(dr.size_mm[0]), height: num(dr.size_mm[1]), preserveAspectRatio: 'none' }));
    for (const p of dr.paths) {
      const el = svg('path', { d: p.d, class: [`p-${p.role || 'detail'}`, `lod${num(p.lod, 1)}`].join(' '), 'vector-effect': 'non-scaling-stroke' });
      if (p.zone != null) el.dataset.zone = String(p.zone);
      this.g.append(el);
    }
    if (scr) {
      this.screenMm = scr.rect_mm.map((v) => num(v));
      this.image = new LivePicture({ class: scr.round ? 'plate-lcd round' : 'plate-lcd' });
      this.art.append(this.image.el);
    }
    // LED geometry, flattened for the frame loop.
    const L = dr.leds;
    const n = L.length;
    this.n = n;
    this.lx = new Float32Array(n); this.ly = new Float32Array(n);
    this.lw = new Float32Array(n); this.lh = new Float32Array(n);
    this.shape = new Uint8Array(n);
    this.copies = [];
    for (let i = 0; i < n; i++) {
      const l = L[i];
      this.lx[i] = l.x; this.ly[i] = l.y; this.lw[i] = l.w; this.lh[i] = l.h;
      this.shape[i] = l.shape === 'rect' ? 1 : l.shape === 'key' ? 2 : 0;
      for (const c of l.copies) this.copies.push(i, c[0], c[1]);
    }
    const xy = new Float32Array(n * 2);
    for (let i = 0; i < n; i++) { xy[2 * i] = L[i].x; xy[2 * i + 1] = L[i].y; }
    this.pitchMm = medianPitch(xy, Math.max(...wholeMm(dr)) / 10);
    this.layoutBox();
    this.setLcd(scr?.lcd || null);
  }

  resize(rect) {
    if (!rect.width || !rect.height) return;
    this.cssW = rect.width;
    this.cssH = rect.height;
    this.dpr = Math.min(2, window.devicePixelRatio || 1);
    this.canvas.width = Math.max(2, Math.round(rect.width * this.dpr));
    this.canvas.height = Math.max(2, Math.round(rect.height * this.dpr));
    this.layoutBox();
  }

  /** Fits the drawing into the plate: the same transform for SVG and canvas. */
  layoutBox() {
    const W = this.cssW, H = this.cssH;
    for (const el of [this.svgEl, this.over, this.nums]) el.setAttribute('viewBox', `0 0 ${Math.max(1, W)} ${Math.max(1, H)}`);
    if (!this.dr || !W || !H) return;
    const [dw, dh] = wholeMm(this.dr);
    const pad = this.pad;
    const s = Math.max(0.01, Math.min((W - 2 * pad) / dw, (H - 2 * pad) / dh));
    this.s = s;
    this.ox = (W - dw * s) / 2;
    this.oy = (H - dh * s) / 2;
    this.g.setAttribute('transform', `translate(${r2(this.ox)} ${r2(this.oy)}) scale(${s.toFixed(5)})`);
    if (this.image) {
      const [x, y, w, hh] = this.screenMm;
      Object.assign(this.image.el.style, {
        left: `${r2(this.ox + x * s)}px`, top: `${r2(this.oy + y * s)}px`, width: `${r2(w * s)}px`, height: `${r2(hh * s)}px`,
        borderRadius: this.image.el.classList.contains('round') ? '' : `${r2(Math.min(w, hh) * 0.02 * s)}px`,
      });
    }
    this.svgEl.dataset.lod = String(detailAt(dw * s, dh * s));
    // LED size: from the LED's own size, clamped; small pitches become segments.
    this.pitchPx = this.pitchMm * s;
    this.dense = this.pitchPx < 3;
    this.rMin = this.variant === 'card' ? 2.5 : 2;
    this.drawOverlay();
    this.dirty = true;
    requestDraw();
  }

  /** Static overlays in CSS px: zone highlight, LED numbers, chain arrows, walk marker. */
  drawOverlay() {
    fill(this.over);
    fill(this.nums);
    const dr = this.dr;
    if (!dr || !this.cssW) return;
    const { s, ox, oy } = this;
    const X = (x) => ox + x * s, Y = (y) => oy + y * s;
    const hl = this.markedLeds();
    if (hl) {
      const z = this.hlZone != null ? dr.zones[this.hlZone] : null;
      let r = Array.isArray(z?.rect_mm) ? z.rect_mm.map((v) => num(v)) : null;
      if (!r) {
        let x0 = Infinity, y0 = Infinity, x1 = -Infinity, y1 = -Infinity;
        for (let i = hl[0]; i < hl[1]; i++) { x0 = Math.min(x0, this.lx[i]); y0 = Math.min(y0, this.ly[i]); x1 = Math.max(x1, this.lx[i]); y1 = Math.max(y1, this.ly[i]); }
        if (Number.isFinite(x0)) r = [x0, y0, x1 - x0, y1 - y0];
      }
      if (r) {
        const m = 6;
        this.over.append(svg('rect', { class: 'zone-hl', x: r2(X(r[0]) - m), y: r2(Y(r[1]) - m), width: r2(r[2] * s + 2 * m), height: r2(r[3] * s + 2 * m), rx: 6 }));
      }
    }
    if (this.numbers && this.n) {
      const showEvery = this.pitchPx >= 16 ? 1 : this.pitchPx >= 9 ? 2 : 5;
      // Chain: one polyline per zone in data order, arrowheads along it, a triangle at LED 1.
      for (const z of dr.zones.length ? dr.zones : [{ start: 0, count: this.n }]) {
        const a = num(z.start), b = Math.min(this.n, a + num(z.count));
        if (b - a < 2) continue;
        // Long jumps (a cable between two strips) are dashed.
        let d = '', gaps = '';
        const jump = this.pitchPx * 2.6;
        for (let i = a; i < b; i++) {
          const x = r2(X(this.lx[i])), y = r2(Y(this.ly[i]));
          if (i > a && Math.hypot(X(this.lx[i]) - X(this.lx[i - 1]), Y(this.ly[i]) - Y(this.ly[i - 1])) > jump) {
            gaps += `M${r2(X(this.lx[i - 1]))} ${r2(Y(this.ly[i - 1]))}L${x} ${y}`;
            d += `M${x} ${y}`;
          } else d += `${i === a ? 'M' : 'L'}${x} ${y}`;
        }
        // A zone with none of the marked LEDs steps back.
        const away = hl && (a >= hl[1] || b <= hl[0]) ? ' away' : '';
        this.over.append(svg('path', { class: `chain${away}`, d }));
        if (gaps) this.over.append(svg('path', { class: `chain gap${away}`, d: gaps }));
        const every = Math.max(1, Math.round(28 / Math.max(4, this.pitchPx)));
        for (let i = a; i < b - 1; i += every) this.over.append(this.arrowHead(X(this.lx[i]), Y(this.ly[i]), X(this.lx[i + 1]), Y(this.ly[i + 1]), `chain-head${away}`));
      }
      if (this.n > 1) this.over.append(this.arrowHead(X(this.lx[0]), Y(this.ly[0]), X(this.lx[1]), Y(this.ly[1]), 'chain-start', true));
      const cx = X(wholeMm(dr)[0] / 2), cy = Y(wholeMm(dr)[1] / 2);
      const placed = [];
      for (let i = 0; i < this.n; i++) {
        const zi = dr.leds[i].zone;
        const z = dr.zones[zi];
        const first = z ? i === num(z.start) : i === 0;
        const last = z ? i === num(z.start) + num(z.count) - 1 : i === this.n - 1;
        if (!first && !last && (i - num(z?.start)) % showEvery) continue;
        const x = X(this.lx[i]), y = Y(this.ly[i]);
        const free = (r) => !placed.some((q) => r[0] < q[2] + 1 && r[2] > q[0] - 1 && r[1] < q[3] + 1 && r[3] > q[1] - 1);
        // Outside the zone; inside it where that would hide an LED (the next fan's); none
        // where both do. Pointing at the LED tells its number.
        let lab = this.numberLabel(i, x, y, cx, cy, z);
        if (!free(lab.box)) continue;
        if (!lab.on && this.hidesLed(lab.box, X, Y)) {
          lab = this.numberLabel(i, x, y, cx, cy, z, -1);
          if (!free(lab.box) || this.hidesLed(lab.box, X, Y)) continue;
        }
        placed.push(lab.box);
        if (hl && (i < hl[0] || i >= hl[1])) lab.el.classList.add('away');
        this.nums.append(lab.el);
      }
    }
    if (this.walkLed >= 0 && this.walkLed < this.n) {
      const i = this.walkLed;
      const r = this.ledRadius(i) + 5;
      this.over.append(svg('circle', { class: 'walk-ring', cx: r2(X(this.lx[i])), cy: r2(Y(this.ly[i])), r: r2(r) }));
    }
  }

  arrowHead(x1, y1, x2, y2, cls, atStart = false) {
    const a = Math.atan2(y2 - y1, x2 - x1);
    const L = atStart ? 7 : 4.5;
    const mx = atStart ? x1 : (x1 + x2) / 2, my = atStart ? y1 : (y1 + y2) / 2;
    const tip = [mx + Math.cos(a) * L * (atStart ? 1.6 : 0.7), my + Math.sin(a) * L * (atStart ? 1.6 : 0.7)];
    const l = [mx + Math.cos(a + 2.5) * L, my + Math.sin(a + 2.5) * L];
    const r = [mx + Math.cos(a - 2.5) * L, my + Math.sin(a - 2.5) * L];
    return svg('path', { class: cls, d: `M${r2(tip[0])} ${r2(tip[1])}L${r2(l[0])} ${r2(l[1])}L${r2(r[0])} ${r2(r[1])}Z` });
  }

  /** Whether a box on the picture (left, top, right, bottom) covers an LED. */
  hidesLed([l, t, r, b], X, Y) {
    for (let i = 0; i < this.n; i++) {
      const x = X(this.lx[i]), y = Y(this.ly[i]), m = this.ledRadius(i) - 1;
      if (x > l - m && x < r + m && y > t - m && y < b + m) return true;
    }
    return false;
  }

  /**
   * The number of LED `i`: on it when it is as big as a key (`on`), else away from the
   * zone's (or drawing's) centre, 6 px from the LED's edge, or towards it (`side` -1).
   */
  numberLabel(i, x, y, cx, cy, z, side = 1) {
    const text = String(i + 1);
    if (Math.min(this.lw[i], this.lh[i]) * this.s >= 14) return this.numberAt(x, y, text.length * 6.2 + 2, 13, text, true);
    let zx = cx, zy = cy;
    if (Array.isArray(z?.rect_mm)) { zx = this.ox + (num(z.rect_mm[0]) + num(z.rect_mm[2]) / 2) * this.s; zy = this.oy + (num(z.rect_mm[1]) + num(z.rect_mm[3]) / 2) * this.s; }
    let dx = x - zx, dy = y - zy;
    const len = Math.hypot(dx, dy);
    if (len < 1) { dx = 0; dy = -1; } else { dx /= len; dy /= len; }
    if (Math.abs(dx) < 0.35 && Math.abs(dy) < 0.35) dy = -1;
    dx *= side;
    dy *= side;
    const w = text.length * 6.2 + 7, hh = 14;
    const off = this.ledRadius(i) + 6 + Math.max(w, hh) / 2;
    return this.numberAt(x + dx * off, y + dy * off, w, hh, text, false);
  }

  /** A number in its box, its middle at (lx, ly). */
  numberAt(lx, ly, w, hh, text, on) {
    const el = svg('g', { class: 'num-label' },
      svg('rect', { x: r2(lx - w / 2), y: r2(ly - hh / 2), width: r2(w), height: hh, rx: 4 }),
      svg('text', { x: r2(lx), y: r2(ly + 3.6), 'text-anchor': 'middle' }, text));
    return { el, on, box: [lx - w / 2, ly - hh / 2, lx + w / 2, ly + hh / 2] };
  }

  ledRadius(i) {
    const mm = Math.min(this.lw[i] || this.pitchMm * 0.55, this.lh[i] || this.pitchMm * 0.55) / 2;
    return clamp(mm * this.s, this.rMin, 7);
  }

  /** Marks zone `zi` (null: none): a box around it, the other LEDs dimmed. */
  highlightZone(zi) {
    if (zi === this.hlZone && !this.hlLeds) return;
    this.hlZone = zi;
    this.hlLeds = null;
    this.marked();
  }

  /** Marks LEDs [from, to) of the device (null: none), as a zone is. */
  highlightLeds(range) {
    const r = Array.isArray(range) && range[1] > range[0] ? [range[0], range[1]] : null;
    if (this.hlZone == null && String(r) === String(this.hlLeds)) return;
    this.hlZone = null;
    this.hlLeds = r;
    this.marked();
  }

  marked() {
    this.el.classList.toggle('marking', !!this.markedLeds());
    this.drawOverlay();
    this.dirty = true;
    requestDraw();
  }

  /** The LEDs marked now, [from, to), or null. */
  markedLeds() {
    if (this.hlLeds) return [Math.min(this.hlLeds[0], this.n || 0), Math.min(this.hlLeds[1], this.n || 0)];
    return zoneLeds(this.dr, this.hlZone);
  }

  /** The LED under a point of the page (client px), within a few pixels of it, or -1. */
  ledAt(clientX, clientY) {
    if (!this.dr || !this.n || !this.s) return -1;
    const r = this.el.getBoundingClientRect();
    const x = (clientX - r.left - this.ox) / this.s, y = (clientY - r.top - this.oy) / this.s;
    return nearestLed(this.lx, this.ly, this.n, x, y, Math.max(this.pitchMm * 0.75, 10 / this.s));
  }

  setNumbers(v) { this.numbers = v; this.drawOverlay(); }

  setWalk(i) { this.walkLed = i; this.drawOverlay(); }

  /* LCD picture: polled a few times a second while visible, only when it changed. */
  setLcd(id) {
    if (id === this.lcdId) return;
    this.lcdId = id;
    this.lcdEtag = null;
    clearTimeout(this.lcdTimer);
    this.lcdTimer = 0;
    if (id) this.pollLcd();
  }

  async pollLcd() {
    clearTimeout(this.lcdTimer);
    this.lcdTimer = 0;
    if (!this.lcdId || !this.image) return;
    const again = () => { if (this.lcdId) this.lcdTimer = setTimeout(() => this.pollLcd(), this.lcdMs); };
    if (!this.visible || document.hidden || this.lcdBusy) { again(); return; }
    const l = (store.lcds || []).find((x) => x.id === this.lcdId);
    if (l && (!l.enabled || l.status?.preview === false)) { this.image.clear(); this.lcdEtag = null; again(); return; }
    this.lcdBusy = true;
    const { image } = this;
    try {
      const res = await fetch(`/api/lcds/${enc(this.lcdId)}/preview`, { cache: 'no-store', headers: this.lcdEtag ? { 'If-None-Match': this.lcdEtag } : {} });
      if (res.status === 304) return;
      if (!res.ok || res.status === 204) { this.lcdEtag = null; image.clear(); return; }
      const etag = res.headers.get('ETag');
      const shown = image === this.image && await image.show(await res.blob());
      // One that can't be shown is fetched again, and so is one for the drawing before.
      this.lcdEtag = shown && image === this.image ? etag : null;
    } catch { /* offline: the status line shows it */ } finally {
      this.lcdBusy = false;
      again();
    }
  }

  draw(frame) {
    if (!this.visible || !this.dr || !this.cssW) return;
    // A static effect sends the same colours in every frame: nothing new to draw.
    if (!this.dirty && sameLeds(frame, this.lastFrame, this.start, this.n)) return;
    const t = performance.now();
    const every = reducedMotion() ? 2000 : 30;
    if (!this.dirty && this.pace.wait(t, every)) return;
    this.pace.drew(t, every);
    this.dirty = false;
    this.lastFrame = frame;
    const ctx = this.ctx;
    const dpr = this.dpr;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, this.cssW, this.cssH);
    const n = this.n;
    if (!n) return;
    const C = cssColors();
    const { s, ox, oy } = this;
    const avail = frame && this.start >= 0 ? Math.floor((frame.length - 5) / 3) : 0;
    const dense = this.dense;
    const seg = Math.max(1.5, this.pitchPx);
    ctx.lineWidth = 1;
    const shapeAt = (i, x, y, lit) => {
      const sh = this.shape[i];
      if (dense) {
        ctx.fillRect(x - seg / 2, y - seg / 2, seg, seg);
        return;
      }
      if (sh === 2) {
        const w = Math.max(3, this.lw[i] * s - 2), hh = Math.max(3, this.lh[i] * s - 2);
        ctx.beginPath();
        ctx.roundRect(x - w / 2, y - hh / 2, w, hh, 2);
        if (lit) { ctx.fill(); ctx.stroke(); }
        return;
      }
      if (sh === 1) {
        const w = Math.max(3, (this.lw[i] || this.pitchMm * 0.6) * s), hh = Math.max(2.5, (this.lh[i] || this.pitchMm * 0.4) * s);
        ctx.beginPath();
        ctx.roundRect(x - w / 2, y - hh / 2, w, hh, 1);
      } else {
        ctx.beginPath();
        ctx.arc(x, y, this.ledRadius(i), 0, TAU);
      }
      if (lit) ctx.fill();
      ctx.stroke();
    };
    const colorOf = (i) => {
      const j = this.start + i;
      if (this.off || this.start < 0 || j >= avail) return null;
      const o = 5 + 3 * j;
      const R = frame[o], G = frame[o + 1], B = frame[o + 2];
      if ((R > G ? (R > B ? R : B) : (G > B ? G : B)) < LED_ON_MIN) return null;
      return `rgb(${R},${G},${B})`;
    };
    const cols = new Array(n);
    // While LEDs are marked, the others are drawn faint.
    const hl = this.markedLeds();
    const alphaOf = (i) => (hl && (i < hl[0] || i >= hl[1]) ? 0.2 : 1);
    for (let i = 0; i < n; i++) {
      const col = colorOf(i);
      cols[i] = col;
      ctx.globalAlpha = alphaOf(i);
      const x = ox + this.lx[i] * s, y = oy + this.ly[i] * s;
      if (col) { ctx.fillStyle = col; ctx.strokeStyle = C.rim; } else { ctx.strokeStyle = C.ledOff; if (dense) ctx.fillStyle = C.ledOff; }
      if (!col && this.shape[i] === 2) continue;
      shapeAt(i, x, y, !!col);
    }
    // Copies show the same colour at another spot (a fan's second frame strip).
    for (let k = 0; k < this.copies.length; k += 3) {
      const i = this.copies[k];
      const col = cols[i];
      ctx.globalAlpha = alphaOf(i);
      const x = ox + this.copies[k + 1] * s, y = oy + this.copies[k + 2] * s;
      if (col) { ctx.fillStyle = col; ctx.strokeStyle = C.rim; } else { ctx.strokeStyle = C.ledOff; if (dense) ctx.fillStyle = C.ledOff; }
      if (!col && this.shape[i] === 2) continue;
      shapeAt(i, x, y, !!col);
    }
    ctx.globalAlpha = 1;
  }
}

/**
 * A plate for one device from the store: loads its drawing, follows layout
 * changes (where its colours sit in the frames) and its on/off state.
 */
export function devicePlate(id, opts, signal) {
  const plate = new Plate(opts);
  let alive = true;
  const syncStart = () => {
    const devs = Array.isArray(store.layout?.devices) ? store.layout.devices : [];
    const ld = devs.find((d) => d.id === id);
    plate.setStart(ld ? num(ld.led_start) : -1);
  };
  const syncState = () => {
    const dev = findDevice(id);
    const off = !!dev && (!dev.enabled || dev.paused);
    plate.setOff(off);
    let note = null;
    if (dev && !dev.enabled) note = null;
    else if (dev && dev.paused) note = t('paused');
    else if (dev && dev.held) note = t('held');
    else if (dev && dev.in_engine === false && deviceMode(dev) !== 'builtin') note = t('own');
    plate.setNote(note);
  };
  const load = (force = false) => getDrawing(id, { force }).then((dr) => {
    if (!alive) return;
    if (dr !== plate.dr) plate.setDrawing(dr);
  });
  syncStart();
  syncState();
  load();
  on('layout', syncStart, signal);
  on('devices', () => { syncState(); load(); }, signal);
  on('devstatus', syncState, signal);
  on('lcds', () => { if (plate.dr?.client) load(true); }, signal);
  on('drawing', (did) => { if (did === id) load(true); }, signal);
  signal.addEventListener('abort', () => { alive = false; plate.destroy(); });
  return plate;
}

/* ─── Identify and walk: light parts of a device on the real hardware ─── */

export async function highlight(id, body) {
  if (store.features.highlight === false) throw new ApiError('Identifying devices needs a newer version of the Candela service.', 404, '', true);
  try {
    const r = await api.post(`/api/devices/${enc(id)}/highlight`, body);
    store.features.highlight = true;
    return r;
  } catch (e) {
    if (e.missing) {
      store.features.highlight = false;
      emit('features');
      throw new ApiError('Identifying devices needs a newer version of the Candela service.', 404, '', true);
    }
    throw e;
  }
}

const pause = (ms) => new Promise((r) => setTimeout(r, ms));

/** LED indices within a device as highlight ranges in `color`. */
function ledRanges(indices, color) {
  const out = [];
  for (const j of [...indices].sort((a, b) => a - b)) {
    const last = out[out.length - 1];
    if (last && last.start + last.count === j) last.count++;
    else if (!last || last.start + last.count < j) out.push({ start: j, count: 1, color });
  }
  return out;
}

/**
 * Blinks a device white a few times on the real hardware, to find it in the PC:
 * all of it, or only LEDs `indices` (within the device) with the rest dark.
 */
async function blinkLeds(id, indices = null) {
  const on = indices ? { ranges: ledRanges(indices, '#ffffff'), fill: '#000000' } : { ranges: [], fill: '#ffffff' };
  const off = { ranges: [], fill: '#000000' };
  for (let n = 0; n < 3; n++) {
    await highlight(id, { ...on, ms: 700 });
    await pause(450);
    await highlight(id, { ...off, ms: 700 });
    await pause(250);
  }
  await highlight(id, { ...on, ms: 900 });
}

/** Blinks a device (or LEDs `indices` of it) white a few times. */
export async function identifyDevice(dev, button, indices = null, what = dev.name) {
  if (button) button.disabled = true;
  try {
    await blinkLeds(dev.id, indices);
    if (button) {
      button.classList.add('done');
      setTimeout(() => button.classList.remove('done'), 1200);
    }
  } catch (e) { reportError(e, t('notIdentified', { name: what })); } finally {
    if (button) button.disabled = false;
  }
}

export function identifyBtn(dev, { label = 'Identify', sm = true } = {}) {
  const b = btn(label, () => identifyDevice(dev, b), { sm, icon: 'identify', title: 'Blink this device white a few times, to find it in your PC' });
  if (store.features.highlight === false) { b.disabled = true; b.title = 'Needs a newer version of the Candela service'; }
  return b;
}
