// The stage: every device drawn where it sits on the canvas, lit live, with the
// maths of placements and parts. The Lighting page has one, shared by its two
// modes (pages/lighting-stage.js); Devices draws its own.

import { clamp, isObj, mod, num, TAU } from '../lib/util.js';
import { fmtNum } from '../lib/format.js';
import { inSentence, messages } from '../lib/i18n.js';
import { zoneName } from '../lib/reading-names.js';
import { allInParts, isHeaderPart, isOnePart, isRowPart, ledMeta, offCanvas, placedAsRows, shownRects } from '../lib/space.js';
import { Pace, roundView, sameLeds } from '../lib/frames.js';
import {
  bus, cssColors, drawLeds, fill, h, live, reducedMotion, requestDraw,
  watchCanvas,
} from '../core.js';
import { html } from '../base/lit.js';
import { openDialog } from '../kit/dialog.js';
import '../kit/button.js';
import '../kit/help.js';
import '../kit/input.js';
import '../kit/layout.js';
import '../kit/number.js';
import '../kit/switch.js';
import { detailAt } from '../lib/drawing.js';
import { getDrawing, LED_ON_MIN, medianPitch, P } from '../drawings.js';

const tr = messages('lighting.placing', {
  zones: '{from} to {to}',
  zoneN: 'Zone {n}',
  nameHint: 'Name, e.g. {name}',
  split: 'Split {name}',
  theZone: 'the zone',
  leds: { one: '{n} LED', other: '{n} LEDs' },
  partOf: '{part}, part of {name}',
  place: '{what}: x {x} mm, y {y} mm, {w} by {h} mm, rotated {angle} degrees',
  placeMirrored: '{what}: x {x} mm, y {y} mm, {w} by {h} mm, rotated {angle} degrees, mirrored',
  'runs.range': 'Each run needs a first and last LED between 1 and {n}.',
  'runs.overlap': 'Runs {a} and {b} overlap.',
  'runs.tooMany': 'A device can have at most 64 parts; this zone can take {n} runs.',
  'runs.none': 'Add at least one run.',
  run: 'Run {n}',
  'run.first': 'Run {n}: first LED',
  to: 'to',
  'run.last': 'Run {n}: last LED',
  'run.name': 'Run {n}: name',
  rightStrip: 'Right strip',
  leftStrip: 'Left strip',
  'run.remove': 'Remove run {n}',
  aboutRuns: 'About runs',
  'runs.help': 'Each run becomes a part you can place on its own, for example one strip of a chain. LEDs in no run stay with the device.',
  equalRuns: 'Equal runs',
  equalRuns2: '{k} equal runs',
  addRun: 'Add run',
  'runs.rings': 'Each run is a fan: its LEDs go round in a ring',
  cancel: 'Cancel',
  saveRuns: 'Save runs',
  splitDo: 'Split',
  noBackdrop: 'No backdrop',
  pcCase: 'PC case',
  desk: 'Desk',
});

/* ═════════════════════════════ Layout: placements and parts ═════════════════════════════ */

export { isHeaderPart, isRowPart, rowDevices } from '../lib/space.js';

/** The zones a part holds: one, or several whole ones (a row of fans). */
export const partZones = (pt) => {
  const z = num(pt?.zone), n = Math.max(1, num(pt?.zones, 1));
  return Array.from({ length: n }, (_, q) => z + q);
};
/** The box round zones `zs` in a drawing, in mm (one zone: its own rect); null when the drawing lacks one. */
export function zonesBox(dr, zs) {
  const rects = zs.map((zi) => dr?.zones?.[zi]?.rect_mm).filter(Array.isArray);
  if (!rects.length || rects.length !== zs.length) return null;
  const x0 = Math.min(...rects.map((r) => num(r[0]))), y0 = Math.min(...rects.map((r) => num(r[1])));
  const x1 = Math.max(...rects.map((r) => num(r[0]) + num(r[2]))), y1 = Math.max(...rects.map((r) => num(r[1]) + num(r[3])));
  return [x0, y0, x1 - x0, y1 - y0];
}
/** Whether a part holds whole zones (one or several), not a run. */
export const partIsWhole = (pt) => num(pt?.zones, 1) > 1 || (!num(pt?.start) && pt?.count == null);

/** A part's name, or what it covers. */
export function partLabel(dev, part) {
  if (!isObj(part)) return '';
  if (part.name && part.name !== part.group) return part.name;
  // A row of a device that comes in rows: its name ("Port 2").
  if (isRowPart(part)) return zoneName(part.group);
  // On a motherboard's header: what is on it, or the header's name.
  if (isHeaderPart(part)) return part.label || part.header;
  // A cooler that is only its pump head: the cooler's own name.
  if (dev?.name && isOnePart(dev)) return dev.name;
  if (num(part.zones, 1) > 1) {
    const zs = partZones(part);
    return tr('zones', { from: zoneName(dev?.zones?.[zs[0]]?.name) || tr('zoneN', { n: zs[0] + 1 }), to: zoneName(dev?.zones?.[zs.at(-1)]?.name) || inSentence(tr('zoneN', { n: zs.at(-1) + 1 })) });
  }
  const z = dev?.zones?.[part.zone];
  const zn = zoneName(z?.name) || tr('zoneN', { n: num(part.zone) + 1 });
  const n = num(z?.led_count);
  const start = num(part.start);
  const end = part.count == null ? n : Math.min(n || Infinity, start + num(part.count));
  if (start === 0 && part.count == null) return zn;
  if (start === 0 && n && end >= n) return zn;
  return `${zn} ${start + 1}–${end}`;
}

function area(p) { return isObj(p) ? num(p.w) * num(p.h) : 0; }

export function rotatedBBox(p) {
  if (!isObj(p)) return { x: 0, y: 0, w: 0, h: 0 };
  const a = (num(p.rotation) * Math.PI) / 180;
  const c = Math.abs(Math.cos(a)), s = Math.abs(Math.sin(a));
  const w = p.w * c + p.h * s, hh = p.w * s + p.h * c;
  const cx = p.x + p.w / 2, cy = p.y + p.h / 2;
  return { x: cx - w / 2, y: cy - hh / 2, w, h: hh };
}

/** LED positions (as shown now) in a rectangle's own frame, relative to its centre, in units of its size. */
export function ledLocal(stage, leds, p) {
  const out = new Float32Array(leds.length * 2);
  const cx = p.x + p.w / 2, cy = p.y + p.h / 2;
  const a = (-num(p.rotation) * Math.PI) / 180, cos = Math.cos(a), sin = Math.sin(a);
  leds.forEach((j, q) => {
    const dx = stage.pos[2 * j] - cx, dy = stage.pos[2 * j + 1] - cy;
    out[2 * q] = p.w ? (dx * cos - dy * sin) / p.w : 0;
    out[2 * q + 1] = p.h ? (dx * sin + dy * cos) / p.h : 0;
  });
  return out;
}

/** Puts LEDs back from local coordinates into rectangle `p` (flipped left-right when `flip`). */
export function applyLocal(stage, leds, local, p, flip = false) {
  const cx = p.x + p.w / 2, cy = p.y + p.h / 2;
  const a = (num(p.rotation) * Math.PI) / 180, cos = Math.cos(a), sin = Math.sin(a);
  leds.forEach((j, q) => {
    const lx = (flip ? -local[2 * q] : local[2 * q]) * p.w, ly = local[2 * q + 1] * p.h;
    stage.pos[2 * j] = cx + lx * cos - ly * sin;
    stage.pos[2 * j + 1] = cy + lx * sin + ly * cos;
  });
  stage.dirty = true;
  requestDraw();
}

const round1 = (v) => Math.round(v * 10) / 10;
/** Canvas units are 16 mm (the 100 × 100 canvas is 1.6 m square). */
const MM_PER_UNIT = 16;
export const toMm = (u) => num(u) * MM_PER_UNIT;
export const fromMm = (mm) => num(mm) / MM_PER_UNIT;
/** Rounds canvas units to whole millimetres. */
const roundMm = (v) => Math.round(v * MM_PER_UNIT) / MM_PER_UNIT;

/** The smallest placement side the service keeps, in canvas units (4 mm). */
const MIN_SIZE = 0.25;
/**
 * A placement as the service keeps it: on the canvas as drawn (its turned outline,
 * not the unturned rectangle, stays inside, so a fan column turned on its side
 * reaches right up to the edge), at least MIN_SIZE units, 0..360°.
 */
export function clampPlacement(p, W, H) {
  const w = clamp(num(p.w, 10), MIN_SIZE, W), hh = clamp(num(p.h, 10), MIN_SIZE, H);
  const rotation = Math.round(mod(num(p.rotation), 360) * 10) / 10;
  const a = (rotation * Math.PI) / 180, sin = Math.abs(Math.sin(a)), cos = Math.abs(Math.cos(a));
  // Half the turned outline's width and height; an outline larger than the canvas is centred.
  const ex = (w * cos + hh * sin) / 2, ey = (w * sin + hh * cos) / 2;
  const fit = (at, half, e, size) => {
    const c = at + half, to = 2 * e >= size ? size / 2 : clamp(c, e, size - e);
    return to === c ? at : to - half;
  };
  const out = { x: roundMm(fit(num(p.x), w / 2, ex, W)), y: roundMm(fit(num(p.y), hh / 2, ey, H)), w: roundMm(w), h: roundMm(hh), rotation };
  if (p.mirror !== undefined) out.mirror = !!p.mirror;
  return out;
}

/**
 * The new rectangle for a pointer drag: move, rotate, or resize from a corner.
 * Corners keep the proportions unless Shift is held (never for `fixed` shapes:
 * product drawings are real sizes, scaled but never stretched); Alt moves in whole
 * millimetres. snapMove(rect) may nudge a moved rectangle onto guides.
 */
export function dragPlacement(mode, p0, start, now, ev, W, H, snapMove = null, fixed = false) {
  const snap = ev.altKey ? fromMm(1) : fromMm(5);
  const rnd = (v) => Math.round(v / snap) * snap;
  if (mode === 'move') {
    let next = { ...p0, x: p0.x + now[0] - start[0], y: p0.y + now[1] - start[1] };
    if (snapMove && !ev.altKey) next = snapMove(next);
    else next = { ...next, x: rnd(next.x), y: rnd(next.y) };
    return clampPlacement(next, W, H);
  }
  const cx = p0.x + p0.w / 2, cy = p0.y + p0.h / 2;
  if (mode === 'rot') {
    let deg = (Math.atan2(now[1] - cy, now[0] - cx) * 180) / Math.PI + 90;
    deg = mod(deg, 360);
    deg = ev.shiftKey ? mod(Math.round(deg / 15) * 15, 360) : Math.round(deg);
    // Turning near an edge moves it back inside, as far as its new outline needs.
    return clampPlacement({ ...p0, rotation: deg }, W, H);
  }
  const sx = mode.includes('e') ? 1 : -1, sy = mode.includes('s') ? 1 : -1;
  const a = (num(p0.rotation) * Math.PI) / 180, cos = Math.cos(a), sin = Math.sin(a);
  // The opposite corner stays where it is.
  const ax = cx + (-sx * p0.w / 2) * cos - (-sy * p0.h / 2) * sin;
  const ay = cy + (-sx * p0.w / 2) * sin + (-sy * p0.h / 2) * cos;
  const dx = now[0] - ax, dy = now[1] - ay;
  const lu = dx * cos + dy * sin, lv = -dx * sin + dy * cos;
  let w = Math.max(MIN_SIZE, rnd(lu * sx)), hh = Math.max(MIN_SIZE, rnd(lv * sy));
  if (!ev.shiftKey || fixed) {
    const k = Math.max(w / p0.w, hh / p0.h);
    w = Math.max(MIN_SIZE, p0.w * k);
    hh = Math.max(MIN_SIZE, p0.h * k);
  }
  w = Math.min(w, W);
  hh = Math.min(hh, H);
  const hx = (sx * w) / 2, hy = (sy * hh) / 2;
  const ncx = ax + hx * cos - hy * sin, ncy = ay + hx * sin + hy * cos;
  return clampPlacement({ ...p0, x: ncx - w / 2, y: ncy - hh / 2, w, h: hh, rotation: p0.rotation }, W, H);
}

/** Only the rectangle fields of a part (it also has zone, start, count and name). */
export const rectOfPart = (pt) => ({ x: pt.x, y: pt.y, w: pt.w, h: pt.h, rotation: num(pt.rotation), mirror: !!pt.mirror });

/** Where a new part goes: next to the device, without covering earlier parts if it can. */
export function placeBeside(dev, size, W, H, taken = []) {
  const bb = rotatedBBox(dev.placement);
  const gap = 2;
  const hits = (x, y) => taken.some((t) => !(x + size.w <= t.x || x >= t.x + t.w || y + size.h <= t.y || y >= t.y + t.h));
  const fits = (x, y) => x >= 0 && y >= 0 && x + size.w <= W && y + size.h <= H && !hits(x, y);
  for (let step = 0; step < 12; step++) {
    const cands = [
      [bb.x + bb.w + gap, bb.y + step * (size.h + gap)],
      [bb.x - gap - size.w, bb.y + step * (size.h + gap)],
      [bb.x + step * (size.w + gap), bb.y + bb.h + gap],
      [bb.x + step * (size.w + gap), bb.y - gap - size.h],
    ];
    for (const [x, y] of cands) if (fits(x, y)) return { x: round1(x), y: round1(y) };
  }
  return { x: round1(clamp(bb.x + bb.w + gap, 0, W - size.w)), y: round1(clamp(bb.y, 0, H - size.h)) };
}

/** A sensible size for a part showing a zone (or a run of `count` of its LEDs). */
export function partSize(dev, zone, count) {
  const p = dev.placement;
  const bands = Math.max(1, (dev.zones || []).length);
  const type = zone?.layout?.type;
  if (type === 'ring' || type === 'points') {
    const s = clamp(Math.min(p.w, p.h), 4, 40);
    return { w: s, h: s };
  }
  if (type === 'matrix') return { w: clamp(p.w, 4, 100), h: clamp(p.h / bands, 2, 100) };
  const n = Math.max(1, num(zone?.led_count, 1));
  const share = count == null ? 1 : clamp(count / n, 0.08, 1);
  const hh = round1(clamp(Math.min(p.w, p.h) / bands, 1.5, 4));
  return { w: round1(clamp(Math.max(Math.max(p.w, p.h) * share, hh * 4), 3, 100)), h: hh };
}

/** Runs of a zone's LEDs for "Split": edit them as first and last LED, counting from 1. */
export function splitDialog({ dev, zoneIndex, runs, maxRuns = 64 }) {
  const zone = dev.zones?.[zoneIndex] || {};
  const n = Math.max(1, num(zone.led_count, 1));
  let rows = (runs && runs.length ? runs : [{ start: 0, count: Math.ceil(n / 2) }, { start: Math.ceil(n / 2), count: null }])
    .map((r) => ({ first: num(r.start) + 1, last: r.count == null ? n : Math.min(n, num(r.start) + num(r.count)), name: r.name || '' }));
  // Runs that are fans of a chain: each laid out as a ring (see the parts' Ring switch).
  let rings = !!runs?.length && runs.every((r) => r.ring);
  return new Promise((resolve) => {
    let result = null;
    const equal = (k) => {
      k = Math.min(k, maxRuns, n);
      rows = Array.from({ length: k }, (_, i) => ({ first: Math.floor((i * n) / k) + 1, last: Math.floor(((i + 1) * n) / k), name: rows[i]?.name || '' }));
      dlg.requestUpdate();
    };
    function check() {
      const sorted = [...rows].sort((a, b) => a.first - b.first);
      for (let i = 0; i < sorted.length; i++) {
        const r = sorted[i];
        if (!(r.first >= 1 && r.last <= n && r.first <= r.last)) return tr('runs.range', { n });
        if (i && r.first <= sorted[i - 1].last) return tr('runs.overlap', { a: `${sorted[i - 1].first}–${sorted[i - 1].last}`, b: `${r.first}–${r.last}` });
      }
      if (rows.length > maxRuns) return tr('runs.tooMany', { n: maxRuns });
      return rows.length ? '' : tr('runs.none');
    }
    /** The zone's LEDs from first to last, with the runs drawn on them. */
    function bar() {
      const el = h('div', { class: 'split-bar', 'aria-hidden': 'true' });
      let at = 1;
      const seg = (from, to, label, run) => el.append(h('span', { style: { flex: `${to - from + 1} 1 0`, opacity: run ? 1 : 0.35 } }, label));
      for (const r of [...rows].filter((x) => x.first <= x.last).sort((a, b) => a.first - b.first)) {
        if (r.first > at) seg(at, r.first - 1, '', false);
        seg(Math.max(at, r.first), r.last, r.name || `${r.first}–${r.last}`, true);
        at = Math.max(at, r.last + 1);
      }
      if (at <= n) seg(at, n, '', false);
      return el;
    }
    const add = () => {
      if (rows.length >= maxRuns) return;
      const last = rows.reduce((m, r) => Math.max(m, r.last), 0);
      rows.push({ first: Math.min(n, last + 1), last: n, name: '' });
      dlg.requestUpdate();
    };
    const led = (r, key, label, focus = false) => html`<cd-number ?autofocus=${focus} label=${label} hide-label min="1" max=${n} .value=${r[key]}
      @change=${(e) => { r[key] = e.target.value; dlg.requestUpdate(); }}></cd-number>`;
    const row = (r, i) => html`<div class="run" role="group" aria-label=${tr('run', { n: i + 1 })}>
      ${led(r, 'first', tr('run.first', { n: i + 1 }), i === 0)}<span class="to">${tr('to')}</span>${led(r, 'last', tr('run.last', { n: i + 1 }))}
      <cd-input label=${tr('run.name', { n: i + 1 })} hide-label maxlength="64" placeholder=${tr('nameHint', { name: i ? tr('rightStrip') : tr('leftStrip') })} .value=${r.name}
        @input=${(e) => { r.name = e.target.value ?? ''; dlg.requestUpdate(); }}></cd-input>
      <cd-button ghost icon-only icon="trash" label=${tr('run.remove', { n: i + 1 })} ?disabled=${rows.length <= 1} @click=${() => { rows.splice(i, 1); dlg.requestUpdate(); }}></cd-button></div>`;
    const done = () => {
      if (check()) return;
      result = rows.sort((a, b) => a.first - b.first).map((r) => ({ start: r.first - 1, count: r.last === n ? null : r.last - r.first + 1, name: r.name.trim(), ring: rings }));
      dlg.close();
    };
    const dlg = openDialog({
      heading: tr('split', { name: zoneName(zone.name) || tr('theZone') }),
      size: 'm',
      submit: done,
      body: () => html`<cd-stack gap="l">
        <cd-toolbar text=${tr('leds', { n })}><cd-help label=${tr('aboutRuns')}
          text=${tr('runs.help')}></cd-help>
          <span end class="help">${tr('equalRuns')}</span>${[2, 3, 4].map((k) => html`<cd-button small label=${String(k)} full-label=${tr('equalRuns2', { k })} @click=${() => equal(k)}></cd-button>`)}</cd-toolbar>
        ${bar()}
        <div class="runs">${rows.map(row)}</div>
        <div><cd-button small icon="plus" label=${tr('addRun')} ?disabled=${rows.length >= maxRuns} @click=${add}></cd-button></div>
        <cd-switch label=${tr('runs.rings')} .checked=${rings} @change=${(e) => { rings = e.target.checked; }}></cd-switch>
        <p class="field-error split-error" aria-live="polite">${check()}</p>
      </cd-stack>`,
      footer: () => html`<cd-button label=${tr('cancel')} @click=${() => dlg.close()}></cd-button>
        <cd-button primary type="submit" label=${runs?.length ? tr('saveRuns') : tr('splitDo')} ?disabled=${!!check()}></cd-button>`,
      onClose: () => resolve(result),
    });
  });
}

/* ─── Stage: every device drawn where it sits, lit live ─── */

const path2dCache = new Map();
function path2d(d) {
  let p = path2dCache.get(d);
  if (!p) {
    try { p = new Path2D(d); } catch { p = new Path2D(); }
    if (path2dCache.size > 600) path2dCache.clear();
    path2dCache.set(d, p);
  }
  return p;
}

/** Backdrops behind the layout, in canvas units (16 mm each): quiet outlines that help placing devices. */
export const BACKDROPS = {
  none: { get label() { return tr('noBackdrop'); }, shapes: [], lines: [] },
  case: {
    get label() { return tr('pcCase'); },
    // A mid-tower seen through its side window, about 470 × 480 mm.
    ...(() => {
      const mm = (v) => v / 16;
      const x = 3, y = 20, w = mm(470), hh = mm(480);
      return {
        shapes: [P.rect(x, y, w, hh, mm(14))],
        lines: [
          P.rect(x + mm(24), y + mm(24), mm(305), mm(305), mm(4)),
          P.rect(x + mm(12), y + hh - mm(104), w - mm(24), mm(90), mm(6)),
          P.rect(x + w - mm(128), y + mm(24), mm(116), mm(352), mm(6)),
        ],
      };
    })(),
  },
  desk: {
    get label() { return tr('desk'); },
    // A 27-inch 16:9 monitor (about 615 × 365 mm with its bezel) on a stand, and the desk edge.
    ...(() => {
      const cx = 68, top = 22, w = 615 / 16, hh = 365 / 16;
      return {
        shapes: [P.rect(cx - w / 2, top, w, hh, 0.5)],
        lines: [P.rect(cx - w / 2 + 0.6, top + 0.6, w - 1.2, hh - 2, 0.2), P.line(cx, top + hh, cx, top + hh + 6), P.rect(cx - 8, top + hh + 6, 16, 1, 0.5), P.line(36, top + hh + 7.5, 99, top + hh + 7.5)],
      };
    })(),
  },
};

/** The layout canvas: a camera over the 100 × 100 canvas, drawings and LEDs on a canvas, DOM boxes for interaction. */
export class Stage {
  constructor({ editable = false, names = true } = {}) {
    this.editable = editable;
    this.names = names;
    this.el = h('div', { class: ['stage', editable && 'editable'] });
    this.canvas = h('canvas', { class: 'stage-canvas', 'aria-hidden': 'true' });
    this.overlay = h('div', { class: 'stage-overlay' });
    this.guideEls = [h('div', { class: 'guide v', hidden: true }), h('div', { class: 'guide h', hidden: true })];
    this.el.append(this.canvas, this.overlay, ...this.guideEls);
    this.ctx = this.canvas.getContext('2d');
    this.art = document.createElement('canvas');
    this.actx = this.art.getContext('2d');
    this.layout = null;
    this.meta = ledMeta(null);
    this.W = 100; this.H = 100;
    this.count = 0;
    this.pos = new Float32Array(0);
    this.cam = { z: 6, x: 0, y: 0 };
    this.autoFit = true;
    /** What covers the stage's right edge (a panel docked over it), in px: Fit leaves it out. */
    this.inset = { right: 0 };
    /** The frame of a glide under way (fit). */
    this.gliding = 0;
    this.cssW = 0; this.cssH = 0; this.dpr = 1;
    this.entries = [];
    this.byKey = new Map();
    this.keys = '';
    this.hollow = new Set();
    // Devices placed as their rows (a hub): no box of their own, only their rows.
    this.frameless = new Set();
    this.drawings = new Map();
    this.backdrop = 'none';
    this.grid = editable;
    /** A device's lighting mode (see data.js deviceMode): one that isn't linked isn't on the canvas. */
    this.modeOf = () => null;
    // Devices that aren't on the canvas, and boards shown only for what sits on them (see offCanvas).
    this.hidden = new Set();
    this.bases = new Set();
    /** Told when other devices are on the canvas than before. */
    this.onShown = () => {};
    this.artDirty = true;
    this.dirty = true;
    this.visible = true;
    this.lastFrame = null;
    this.lastAt = 0;
    this.pace = new Pace();
    this.ledR = new Float32Array(0);
    this.ledShape = new Uint8Array(0);
    /** What `pathsOfLeds` gave last. @type {{ j: number, dev: any, path: Path2D }[] | null} */
    this.ledPaths = null;
    // Behind the devices: the plain plate, or the effect itself ('effect': the
    // service's picture of the linked lighting over the part of the canvas shown).
    this.background = 'plain';
    this.bg = document.createElement('canvas');
    this.bgOf = null;
    /** The effect's picture as it is behind the devices (`drawEffect`). @type {{ canvas: HTMLCanvasElement, pic: any, at: string } | null} */
    this.effect = null;
    this.later = 0;
    this.lastCanvas = null;
    this.ro = new ResizeObserver((entries) => this.resize(entries[0].contentRect));
    this.ro.observe(this.el);
    this.io = new IntersectionObserver((es) => { this.visible = es.some((e) => e.isIntersecting); this.watch(); if (this.visible) { this.dirty = true; requestDraw(); } });
    this.io.observe(this.el);
    this.stopLeds = drawLeds((f) => this.draw(f));
    this.onColors = () => { this.artDirty = true; this.dirty = true; requestDraw(); };
    bus.addEventListener('theme-colors', this.onColors);
    this.onDrawing = (e) => { if (this.devices().some((d) => d.id === e.detail)) this.loadDrawings(true); };
    bus.addEventListener('drawing', this.onDrawing);
    this.onDevices = () => this.loadDrawings();
    bus.addEventListener('devices', this.onDevices);
  }

  destroy() {
    clearTimeout(this.later);
    if (this.background === 'effect') watchCanvas(null);
    this.background = 'plain';
    this.stopLeds();
    bus.removeEventListener('theme-colors', this.onColors);
    bus.removeEventListener('drawing', this.onDrawing);
    bus.removeEventListener('devices', this.onDevices);
    this.ro.disconnect();
    this.io.disconnect();
  }

  devices() { return Array.isArray(this.layout?.devices) ? this.layout.devices : []; }

  /**
   * Whether the boxes take the pointer and the keyboard (placing devices: each
   * a button, the grid drawn) or only show the devices. The camera stays as it
   * is: what shows doesn't move.
   * @param {boolean} on
   */
  setEditable(on) {
    if (this.editable === on) return;
    this.editable = on;
    this.grid = on;
    this.el.classList.toggle('editable', on);
    this.keys = this.stackKeys();
    this.renderOverlay();
    this.changed();
  }

  /** Whether the layout has devices, none of them on the canvas. */
  empty() { return this.hidden.size > 0 && this.hidden.size === this.devices().length; }
  /** Whether device i's LEDs are drawn: it is on the canvas, and not only for what sits on it. */
  lit(i) { return this.shows(i) && !this.bases.has(i); }
  /** Whether device i is on the canvas. */
  shows(i) { return i >= 0 && !this.hidden.has(i); }
  /** The parts of device i that are on the canvas, as [part, index]. */
  shownParts(i) {
    const parts = this.devices()[i]?.parts;
    return this.shows(i) && !this.bases.has(i) && Array.isArray(parts) ? parts.map((pt, k) => [pt, k]) : [];
  }

  /** Reads the devices' modes again: what follows the linked lighting shows, the rest goes. */
  refreshModes() {
    const was = [...this.hidden, '|', ...this.bases].join();
    ({ hidden: this.hidden, bases: this.bases } = offCanvas(this.layout, this.modeOf));
    if ([...this.hidden, '|', ...this.bases].join() === was) return;
    this.restack();
    if (this.autoFit) this.fit(false);
    this.changed();
    this.onShown();
  }

  /** Whether box (i, k) is an item by itself: a device, a row of one placed as its rows, or what is on a board's header. */
  isItem(i, k) { return k < 0 || !this.framed(i) || isHeaderPart(this.devices()[i]?.parts?.[k]); }

  /** Whether device i has a box of its own (not one placed as its rows, see placedAsRows). */
  framed(i) { return !this.frameless.has(i); }

  /** The rectangles device i is shown as (see shownRects). */
  shapesOf(i) {
    const d = this.devices()[i];
    if (!d) return [];
    return this.shows(i) ? shownRects(this.bases.has(i) ? { placement: d.placement } : d, !this.framed(i)) : [];
  }

  resize(rect) {
    if (!rect.width || !rect.height) return;
    this.cssW = rect.width;
    this.cssH = rect.height;
    this.dpr = Math.min(2, window.devicePixelRatio || 1);
    for (const c of [this.canvas, this.art]) {
      c.width = Math.max(2, Math.round(rect.width * this.dpr));
      c.height = Math.max(2, Math.round(rect.height * this.dpr));
    }
    if (this.autoFit) this.fit(false);
    this.changed();
  }

  /** Shows the plain plate or the effect behind the devices ('plain' or 'effect'). */
  setBackground(mode) {
    this.background = mode === 'effect' ? 'effect' : 'plain';
    if (this.background === 'plain') { watchCanvas(null); this.bgOf = null; this.effect = null; }
    this.watch();
    this.dirty = true;
    requestDraw();
  }

  /** The part of the canvas in view: left, top, right, bottom, 0..1. */
  viewRect() {
    const [u0, v0] = this.toUnits(0, 0), [u1, v1] = this.toUnits(this.cssW, this.cssH);
    return roundView([u0 / this.W, v0 / this.H, u1 / this.W, v1 / this.H]);
  }

  /** Asks for the effect picture of what is in view, while the effect shows and the stage is seen. */
  watch() {
    if (this.background !== 'effect' || !this.cssW) return;
    watchCanvas(this.visible ? this.viewRect() : null);
  }

  /**
   * Draws the service's picture of the effect where it belongs. Scaling it up and
   * blurring it is most of what the stage costs, and the LEDs are drawn twice as often
   * as a new picture comes: the finished one is kept until then (or the view moves).
   */
  drawEffect(ctx, pic) {
    const { width, height } = this.canvas;
    const [x0, y0, x1, y1] = pic.view;
    const at = [width, height, this.dpr, ...this.toScreen(x0 * this.W, y0 * this.H), ...this.toScreen(x1 * this.W, y1 * this.H)].join();
    const fx = this.effect ??= { canvas: document.createElement('canvas'), pic: null, at: '' };
    if (fx.pic !== pic || fx.at !== at) {
      fx.pic = pic;
      fx.at = at;
      if (fx.canvas.width !== width || fx.canvas.height !== height) {
        fx.canvas.width = width;
        fx.canvas.height = height;
      }
      const c = fx.canvas.getContext('2d');
      c.clearRect(0, 0, width, height);
      this.paintEffect(c, pic);
    }
    ctx.drawImage(fx.canvas, 0, 0);
  }

  /** The picture of the effect, scaled up smoothly. */
  paintEffect(ctx, pic) {
    if (this.bgOf !== pic) {
      this.bgOf = pic;
      this.bg.width = pic.cols;
      this.bg.height = pic.rows;
      const bctx = this.bg.getContext('2d');
      const img = bctx.createImageData(pic.cols, pic.rows);
      const n = pic.cols * pic.rows, rgb = pic.rgb, d = img.data;
      for (let i = 0; i < n; i++) {
        d[4 * i] = rgb[3 * i]; d[4 * i + 1] = rgb[3 * i + 1]; d[4 * i + 2] = rgb[3 * i + 2]; d[4 * i + 3] = 255;
      }
      bctx.putImageData(img, 0, 0);
    }
    const [x0, y0, x1, y1] = pic.view;
    const [ax, ay] = this.toScreen(x0 * this.W, y0 * this.H), [bx, by] = this.toScreen(x1 * this.W, y1 * this.H);
    const dpr = this.dpr;
    ctx.imageSmoothingEnabled = true;
    ctx.imageSmoothingQuality = 'high';
    const x = ax * dpr, y = ay * dpr, w = (bx - ax) * dpr, hgt = (by - ay) * dpr;
    ctx.drawImage(this.bg, x, y, w, hgt);
    // Scaled up smoothly, a hard edge still shows the cells as steps: blurred by
    // about half a cell over it, inside the picture's own rectangle (the sharp copy
    // below keeps its borders from fading).
    const cell = Math.max(w / pic.cols, hgt / pic.rows);
    if (cell > 3 && 'filter' in ctx) {
      ctx.save();
      ctx.beginPath();
      ctx.rect(x, y, w, hgt);
      ctx.clip();
      ctx.filter = `blur(${(cell * 0.45).toFixed(1)}px)`;
      ctx.drawImage(this.bg, x, y, w, hgt);
      ctx.restore();
    }
  }

  /** Something on screen moved: boxes, labels, the static layer. */
  changed() {
    this.watch();
    this.el.classList.toggle('at-fit', this.autoFit);
    for (const e of this.entries) this.placeEntry(e);
    this.layoutLabels();
    this.artDirty = true;
    this.dirty = true;
    this.emitCamera?.();
    requestDraw();
  }

  setLayout(layout) {
    this.layout = layout;
    this.meta = ledMeta(layout);
    const c = Array.isArray(layout?.canvas) ? layout.canvas : [100, 100];
    this.W = num(c[0], 100) || 100;
    this.H = num(c[1], 100) || 100;
    const leds = Array.isArray(layout?.leds) ? layout.leds : [];
    this.count = leds.length;
    this.pos = new Float32Array(this.count * 2);
    for (let i = 0; i < this.count; i++) {
      this.pos[2 * i] = num(leds[i][0]) * this.W;
      this.pos[2 * i + 1] = num(leds[i][1]) * this.H;
    }
    this.devOf = new Int16Array(this.count).fill(-1);
    const devs = this.devices();
    devs.forEach((d, i) => { for (let j = num(d.led_start); j < num(d.led_start) + num(d.led_count) && j < this.count; j++) this.devOf[j] = i; });
    // Devices whose every LED is placed in a part keep an empty rectangle as a handle.
    // Those placed as their rows (a hub) have no rectangle at all: only their rows.
    // A motherboard is the board itself, whatever hangs on its headers.
    this.hollow = new Set([...allInParts(layout)].filter((i) => devs[i].kind !== 'motherboard'));
    this.frameless = new Set([...this.hollow].filter((i) => placedAsRows(devs[i], true)));
    ({ hidden: this.hidden, bases: this.bases } = offCanvas(layout, this.modeOf));
    const keys = this.stackKeys();
    if (keys === this.keys) {
      for (const e of this.entries) {
        const text = this.entryName(e);
        if (e.label && e.label.firstChild?.textContent !== text) e.label.firstChild.textContent = text;
      }
    } else {
      const a = document.activeElement;
      const focused = this.overlay.contains(a) ? this.entryKey(a) : null;
      this.keys = keys;
      this.renderOverlay();
      if (focused) this.byKey.get(focused)?.box.focus({ preventScroll: true });
    }
    if (this.autoFit) this.fit(false);
    this.loadDrawings();
    this.changed();
  }

  loadDrawings(force = false) {
    for (const d of this.devices()) {
      getDrawing(d.id, { force: false }).then((dr) => {
        if (!dr || (this.drawings.get(d.id) === dr && !force)) return;
        this.drawings.set(d.id, dr);
        this.artDirty = true;
        this.dirty = true;
        requestDraw();
      });
    }
  }

  /* Camera */

  toScreen(ux, uy) { return [(ux - this.cam.x) * this.cam.z, (uy - this.cam.y) * this.cam.z]; }
  toUnits(px, py) { return [px / this.cam.z + this.cam.x, py / this.cam.z + this.cam.y]; }

  /**
   * Fits every device shown (or the whole canvas when empty) into view; with
   * `glide`, the view moves there in that many milliseconds (at once with reduced
   * motion). Anything that moves the view meanwhile ends the glide.
   */
  fit(redraw = true, glide = 0) {
    const view = this.fitView();
    if (!view) return;
    cancelAnimationFrame(this.gliding ?? 0);
    if (!glide || reducedMotion() || !redraw) {
      this.cam = view;
      if (redraw) this.changed();
      return;
    }
    const from = { ...this.cam };
    const t0 = performance.now();
    const step = (/** @type {number} */ now) => {
      const k = Math.min(1, (now - t0) / glide);
      const e = 1 - (1 - k) ** 3;
      // The camera was moved by hand meanwhile: it stays where it is.
      if (!this.autoFit) return;
      this.cam = { z: from.z + (view.z - from.z) * e, x: from.x + (view.x - from.x) * e, y: from.y + (view.y - from.y) * e };
      this.changed();
      if (k < 1) this.gliding = requestAnimationFrame(step);
    };
    this.gliding = requestAnimationFrame(step);
  }

  /** The view that shows every device, or null before the stage has a size. */
  fitView() {
    if (!this.cssW || !this.cssH) return null;
    let x0 = Infinity, y0 = Infinity, x1 = -Infinity, y1 = -Infinity;
    for (const [i, d] of this.devices().entries()) {
      if (!this.shows(i)) continue;
      for (const p of [this.framed(i) ? d.placement : null, ...this.shownParts(i).map(([pt]) => pt)]) {
        if (!isObj(p)) continue;
        const bb = rotatedBBox(p);
        x0 = Math.min(x0, bb.x); y0 = Math.min(y0, bb.y); x1 = Math.max(x1, bb.x + bb.w); y1 = Math.max(y1, bb.y + bb.h);
      }
    }
    // What hangs below a board (a header put back with it).
    for (let j = 0; j < this.count; j++) {
      if (this.meta.part[j] >= 0 || !this.lit(this.devOf[j]) || this.devices()[this.devOf[j]]?.kind !== 'motherboard') continue;
      x0 = Math.min(x0, this.pos[2 * j]); y0 = Math.min(y0, this.pos[2 * j + 1]); x1 = Math.max(x1, this.pos[2 * j]); y1 = Math.max(y1, this.pos[2 * j + 1]);
    }
    if (this.backdrop === 'case') { x0 = Math.min(x0, 3); y0 = Math.min(y0, 20); x1 = Math.max(x1, 32.4); y1 = Math.max(y1, 50); }
    if (this.backdrop === 'desk') { x0 = Math.min(x0, 36); y0 = Math.min(y0, 22); x1 = Math.max(x1, 99); y1 = Math.max(y1, 52); }
    if (!Number.isFinite(x0)) { x0 = 0; y0 = 0; x1 = this.W; y1 = this.H; }
    const m = Math.max(x1 - x0, y1 - y0) * 0.08 + 2;
    x0 -= m; y0 -= m; x1 += m; y1 += m;
    // Into the part not covered by a panel docked over the stage.
    const w = Math.max(Math.min(this.cssW, 160), this.cssW - num(this.inset.right));
    const z = Math.min(w / (x1 - x0), this.cssH / (y1 - y0));
    return { z, x: (x0 + x1) / 2 - w / z / 2, y: (y0 + y1) / 2 - this.cssH / z / 2 };
  }

  zoomAt(factor, px = this.cssW / 2, py = this.cssH / 2) {
    const [ux, uy] = this.toUnits(px, py);
    const z = clamp(this.cam.z * factor, 1, 160);
    this.cam = { z, x: ux - px / z, y: uy - py / z };
    this.autoFit = false;
    this.changed();
  }

  /**
   * The view a pinch gives: the point that was at `from` in the view `was` is at `to`,
   * `scale` times as large. @param {{ z: number, x: number, y: number }} was
   */
  pinchTo(was, scale, from, to) {
    const z = clamp(was.z * scale, 1, 160);
    this.cam = { z, x: was.x + from.x / was.z - to.x / z, y: was.y + from.y / was.z - to.y / z };
    this.autoFit = false;
    this.changed();
  }

  pan(dx, dy) {
    this.cam.x -= dx / this.cam.z;
    this.cam.y -= dy / this.cam.z;
    this.autoFit = false;
    this.changed();
  }

  /* DOM boxes and labels */

  entryKey(el) {
    const i = Number(el.dataset?.i), k = Number(el.dataset?.k);
    const d = this.devices()[i];
    return d ? (k >= 0 ? `${d.id}#${k}` : d.id) : null;
  }

  entry(i, k = -1) {
    const d = this.devices()[i];
    return d ? this.byKey.get(k >= 0 ? `${d.id}#${k}` : d.id) || null : null;
  }

  entryName(e) {
    const d = this.devices()[e.i];
    return e.k < 0 ? d.name : partLabel(d, d.parts?.[e.k]);
  }

  rectOf(i, k = -1) {
    const d = this.devices()[i];
    if (!d) return null;
    return k < 0 ? d.placement : d.parts?.[k] || null;
  }

  /**
   * The order devices are painted and stacked in (later on top): motherboards at
   * the back, as everything sits on them, and a graphics card locked into a slot
   * in front of what lies on the board. Those not on the canvas are left out.
   */
  paintOrder() {
    const devs = this.devices();
    const rank = (d) => (isObj(d?.mount) && d.mount.board ? 2 : d?.kind === 'motherboard' ? 0 : 1);
    return devs.map((_, i) => i).filter((i) => this.shows(i)).sort((a, b) => rank(devs[a]) - rank(devs[b]) || a - b);
  }

  /** The boxes in paint order, as one string: a card locked into a slot changes it, as it comes to the front. */
  stackKeys() {
    const devs = this.devices();
    return this.paintOrder().map((i) => [this.framed(i) ? devs[i].id : '-', ...this.shownParts(i).map(([, k]) => `${devs[i].id}#${k}`)].join('\n')).join('\n');
  }

  /** Brings the boxes into the paint order again after a device's stacking changed (a card into a slot). */
  restack() {
    const keys = this.stackKeys();
    if (keys === this.keys) return;
    const a = document.activeElement;
    const focused = this.overlay.contains(a) ? this.entryKey(a) : null;
    this.keys = keys;
    this.renderOverlay();
    if (focused) this.byKey.get(focused)?.box.focus({ preventScroll: true });
    this.changed();
  }

  renderOverlay() {
    fill(this.overlay);
    this.entries = [];
    this.byKey = new Map();
    for (const i of this.paintOrder()) {
      // A device placed as its rows: only the rows are boxes.
      if (this.framed(i)) this.addEntry(i, -1);
      for (const [, k] of this.shownParts(i)) this.addEntry(i, k);
    }
  }

  addEntry(i, k) {
    const d = this.devices()[i];
    const e = { i, k, box: null, label: null };
    const name = this.entryName(e);
    e.box = h(this.editable ? 'button' : 'div', {
      class: ['dev-box', k >= 0 && 'part'],
      type: this.editable ? 'button' : null,
      dataset: { i: String(i), k: String(k) },
      title: this.editable ? null : name,
    });
    e.label = this.names ? h('span', { class: ['dev-label', k >= 0 && 'part-label'], dataset: { i: String(i), k: String(k) } }, h('span', {}, name)) : null;
    this.overlay.append(e.box);
    if (e.label) this.overlay.append(e.label);
    this.entries.push(e);
    this.byKey.set(k >= 0 ? `${d.id}#${k}` : d.id, e);
  }

  placeEntry(e) {
    const p = e && this.rectOf(e.i, e.k);
    if (!isObj(p)) return;
    const z = this.cam.z;
    const [cx, cy] = this.toScreen(p.x + p.w / 2, p.y + p.h / 2);
    const s = e.box.style;
    const w = Math.max(6, p.w * z), hh = Math.max(6, p.h * z);
    s.left = `${(cx - w / 2).toFixed(1)}px`;
    s.top = `${(cy - hh / 2).toFixed(1)}px`;
    s.width = `${w.toFixed(1)}px`;
    s.height = `${hh.toFixed(1)}px`;
    s.transform = p.rotation ? `rotate(${p.rotation}deg)` : '';
    const d = this.devices()[e.i];
    if (e.k < 0) e.box.classList.toggle('hollow', this.hollow.has(e.i));
    if (this.editable) {
      const what = e.k < 0 ? d.name : !this.isItem(e.i, e.k) ? tr('partOf', { part: this.entryName(e), name: d.name }) : this.entryName(e) === d.name ? d.name : `${this.entryName(e)}, ${d.name}`;
      e.box.setAttribute('aria-label', tr(p.mirror ? 'placeMirrored' : 'place', { what, x: Math.round(toMm(p.x)), y: Math.round(toMm(p.y)), w: Math.round(toMm(p.w)), h: Math.round(toMm(p.h)), angle: fmtNum(p.rotation || 0, 0) }));
    }
    if (e.label) {
      const bb = rotatedBBox(p);
      const [lx, ly] = this.toScreen(bb.x, bb.y);
      e.lx = lx;
      e.ly = ly;
    }
  }

  /**
   * Labels sit above each drawing, else beside it or below it; a label never
   * covers another label or a drawing (its own device's other parts included),
   * and is left out where there is no room. On a narrow stage only devices are
   * named, and the parts of the one picked.
   */
  layoutLabels() {
    if (!this.names || !this.layout || !this.cssW) return;
    const order = this.entries.filter((e) => e.label).sort((a, b) => area(this.rectOf(b.i, b.k)) - area(this.rectOf(a.i, a.k)));
    const LH = 20;
    const narrow = this.cssW < 560;
    // Drawings are obstacles: every box but the label's own, and a device whose LEDs
    // are all in parts (drawn hollow) for its own parts' labels.
    const obstacles = this.entries.map((e) => {
      const p = this.rectOf(e.i, e.k);
      if (!p) return null;
      const bb = rotatedBBox(p);
      const [x0, y0] = this.toScreen(bb.x, bb.y);
      return { e, r: [x0, y0, x0 + bb.w * this.cam.z, y0 + bb.h * this.cam.z] };
    }).filter(Boolean);
    const placed = [];
    const hit = (r, q) => !(r[2] <= q[0] || r[0] >= q[2] || r[3] <= q[1] || r[1] >= q[3]);
    for (const e of order) {
      const p = this.rectOf(e.i, e.k);
      if (!p) continue;
      if (narrow && !this.isItem(e.i, e.k) && !e.box.classList.contains('sel') && !e.box.classList.contains('kin')) { e.label.hidden = true; continue; }
      const bb = rotatedBBox(p);
      const wpx = Math.max(120, bb.w * this.cam.z + 40);
      e.label.style.maxWidth = `${Math.round(wpx)}px`;
      const text = e.label.textContent;
      const w = Math.min(wpx, text.length * 6.6 + 16);
      const mine = obstacles.find((o) => o.e === e)?.r || [e.lx, e.ly, e.lx + bb.w * this.cam.z, e.ly + bb.h * this.cam.z];
      const ignore = (o) => o.e === e || (e.k >= 0 && o.e.i === e.i && o.e.k < 0 && this.hollow.has(e.i));
      const free = (r) => !placed.some((q) => hit(r, q)) && !obstacles.some((o) => !ignore(o) && hit(r, o.r));
      const midY = (mine[1] + mine[3]) / 2 - LH / 2;
      // Above (and a step higher), to the left, to the right, higher still, below.
      // Above and below keep inside the stage; beside it, only where it fits.
      const x0 = Math.max(0, Math.min(mine[0], this.cssW - w));
      const spots = [
        [x0, mine[1] - LH - 6], [x0, mine[1] - 2 * LH - 8],
        [mine[0] - w - 6, midY], [mine[2] + 6, midY],
        [x0, mine[1] - 3 * LH - 10], [x0, mine[3] + 6],
      ];
      const inside = (x) => x >= 0 && x + w <= this.cssW;
      const at = spots.find(([x, y]) => inside(x) && free([x, y, x + w, y + LH]));
      if (at) placed.push([at[0], at[1], at[0] + w, at[1] + LH]);
      e.label.hidden = !at || at[1] < -LH;
      if (!at) continue;
      e.label.style.left = `${at[0].toFixed(1)}px`;
      e.label.style.top = `${at[1].toFixed(1)}px`;
    }
  }

  showGuides(gx, gy) {
    const [v, hz] = this.guideEls;
    v.hidden = gx == null;
    hz.hidden = gy == null;
    if (gx != null) v.style.left = `${this.toScreen(gx, 0)[0].toFixed(1)}px`;
    if (gy != null) hz.style.top = `${this.toScreen(0, gy)[1].toFixed(1)}px`;
  }

  /** Frame indices of the LEDs of device i placed with part k (-1: the device rectangle). */
  ledsOf(i, k) {
    const d = this.devices()[i];
    if (!d) return [];
    const s = num(d.led_start), n = num(d.led_count);
    const out = [];
    for (let j = s; j < s + n && j < this.count; j++) if (this.meta.part[j] === k) out.push(j);
    return out;
  }

  /* Drawing */

  /** mm of a drawing to screen pixels (device pixels) for a rectangle on the canvas. */
  matrixFor(p, size) {
    const { z, x, y } = this.cam;
    const sx = p.w / size[0], sy = p.h / size[1];
    return new DOMMatrix()
      .scale(this.dpr, this.dpr)
      .scale(z, z)
      .translate(-x, -y)
      .translate(p.x + p.w / 2, p.y + p.h / 2)
      .rotate(num(p.rotation))
      .scale(p.mirror ? -1 : 1, 1)
      .translate(-p.w / 2, -p.h / 2)
      .scale(sx, sy);
  }

  renderArt() {
    this.artDirty = false;
    const ctx = this.actx;
    const C = cssColors();
    const dpr = this.dpr;
    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.clearRect(0, 0, this.art.width, this.art.height);
    const { z } = this.cam;
    // Grid: 10 mm and 100 mm, only where it helps (quieter under a backdrop).
    const bd = BACKDROPS[this.backdrop];
    const quiet = !!bd?.shapes.length;
    if (this.grid) {
      const minor = z * fromMm(10), major = z * fromMm(100);
      const [u0, v0] = this.toUnits(0, 0), [u1, v1] = this.toUnits(this.cssW, this.cssH);
      const line = (stepU, color) => {
        ctx.strokeStyle = color;
        ctx.lineWidth = 1;
        ctx.beginPath();
        for (let u = Math.ceil(Math.max(0, u0) / stepU) * stepU; u <= Math.min(this.W, u1); u += stepU) { const px = Math.round(this.toScreen(u, 0)[0] * dpr) + 0.5; ctx.moveTo(px, Math.max(0, this.toScreen(0, 0)[1] * dpr)); ctx.lineTo(px, Math.min(this.art.height, this.toScreen(0, this.H)[1] * dpr)); }
        for (let v = Math.ceil(Math.max(0, v0) / stepU) * stepU; v <= Math.min(this.H, v1); v += stepU) { const py = Math.round(this.toScreen(0, v)[1] * dpr) + 0.5; ctx.moveTo(Math.max(0, this.toScreen(0, 0)[0] * dpr), py); ctx.lineTo(Math.min(this.art.width, this.toScreen(this.W, 0)[0] * dpr), py); }
        ctx.stroke();
      };
      if (minor >= 9 && !quiet) line(fromMm(10), C.line);
      if (major >= 24) line(fromMm(100), quiet ? C.line : C.lineStrong);
      // The canvas edge.
      const [ax, ay] = this.toScreen(0, 0), [bx, by] = this.toScreen(this.W, this.H);
      ctx.strokeStyle = C.lineStrong;
      ctx.setLineDash([4 * dpr, 4 * dpr]);
      ctx.strokeRect(ax * dpr + 0.5, ay * dpr + 0.5, (bx - ax) * dpr, (by - ay) * dpr);
      ctx.setLineDash([]);
    }
    // Backdrop
    if (quiet) {
      const m = new DOMMatrix().scale(dpr, dpr).scale(z, z).translate(-this.cam.x, -this.cam.y);
      ctx.lineWidth = 1.5 * dpr;
      ctx.strokeStyle = C.lineStrong;
      for (const d of bd.shapes) {
        const p = new Path2D();
        p.addPath(path2d(d), m);
        ctx.globalAlpha = 0.45;
        ctx.fillStyle = C.body;
        ctx.fill(p);
        ctx.globalAlpha = 1;
        ctx.stroke(p);
      }
      ctx.lineWidth = dpr;
      for (const d of bd.lines) { const p = new Path2D(); p.addPath(path2d(d), m); ctx.stroke(p); }
    }
    // Device drawings
    const devs = this.devices();
    const ledR = new Float32Array(this.count);
    const shapes = new Uint8Array(this.count);
    // Parts are painted after every device, on top: a pump head on a board's socket.
    const partPainters = [];
    this.paintOrder().forEach((i) => {
      const d = devs[i];
      const dr = this.drawings.get(d.id);
      const pl = d.placement;
      if (!isObj(pl)) return;
      const base = this.bases.has(i);
      const parts = !base && Array.isArray(d.parts) ? d.parts : [];
      const wholeZones = new Set(parts.filter(partIsWhole).flatMap(partZones));
      const lod = detailAt(pl.w * z, pl.h * z, [60, 200]);
      // A device placed as its rows (a hub) is drawn only as its rows, below.
      const framed = this.framed(i);
      // A board that doesn't follow, under something that does: quiet, without its headers' things.
      ctx.globalAlpha = base ? 0.45 : 1;
      if (framed && dr && !dr.client) {
        const m = this.matrixFor(pl, dr.size_mm);
        this.paintPaths(ctx, dr.paths.filter((p) => num(p.lod, 1) <= lod && !(p.zone != null && (base || wholeZones.has(p.zone)))), m, C);
      } else if (framed) {
        // Generic drawings and older services: a quiet outline in the device's rectangle.
        const m = new DOMMatrix().scale(dpr, dpr).scale(z, z).translate(-this.cam.x, -this.cam.y).translate(pl.x + pl.w / 2, pl.y + pl.h / 2).rotate(num(pl.rotation));
        const p = new Path2D();
        p.addPath(path2d(P.rect(-pl.w / 2, -pl.h / 2, pl.w, pl.h, Math.min(pl.w, pl.h) * 0.12)), m);
        ctx.fillStyle = C.body;
        ctx.fill(p);
        ctx.strokeStyle = C.stroke;
        ctx.lineWidth = 1.25 * dpr;
        ctx.stroke(p);
      }
      ctx.globalAlpha = 1;
      // Parts: their zone's own drawing when it has one, else an outline.
      partPainters.push(() => parts.forEach((pt, k) => {
        const zs = partZones(pt);
        const zr = zonesBox(dr, zs);
        const zp = dr && !dr.client ? dr.paths.filter((p) => p.zone != null && zs.includes(p.zone) && num(p.lod, 1) <= lod) : [];
        if (zp.length && zr && partIsWhole(pt)) {
          const [rx, ry, rw, rh] = zr;
          const m = this.matrixFor(pt, [rw, rh]).translate(-rx, -ry);
          this.paintPaths(ctx, zp, m, C);
        } else {
          const m = new DOMMatrix().scale(dpr, dpr).scale(z, z).translate(-this.cam.x, -this.cam.y).translate(pt.x + pt.w / 2, pt.y + pt.h / 2).rotate(num(pt.rotation));
          const p = new Path2D();
          p.addPath(path2d(P.rect(-pt.w / 2, -pt.h / 2, pt.w, pt.h, Math.min(pt.w, pt.h) * 0.3)), m);
          ctx.fillStyle = C.diffuser;
          ctx.fill(p);
          ctx.strokeStyle = C.detail;
          ctx.lineWidth = dpr;
          ctx.stroke(p);
          // A ring (a fan of a chain): its rim, hub and blades, round the LEDs the service lays out.
          if (pt.ring && num(pt.zones, 1) <= 1) {
            const s = Math.min(pt.w, pt.h);
            const fan = new Path2D();
            fan.addPath(path2d(`${P.circle(0, 0, s * 0.45)}${P.circle(0, 0, s * 0.12)}${P.blades(0, 0, s * 0.14, s * 0.38, 7)}`), m.scale(pt.w / s, pt.h / s));
            ctx.stroke(fan);
          }
        }
      }));
      // LED sizes: from the drawing, or from the spacing of the LEDs on screen.
      const start = num(d.led_start), cnt = num(d.led_count);
      const exact = dr && !dr.client;
      const k = (z * (pl.w / (dr?.size_mm?.[0] || 1) + pl.h / (dr?.size_mm?.[1] || 1))) / 2;
      // A row (or other whole zones) placed on its own is drawn at its own scale.
      const partK = parts.map((pt) => {
        const zr = exact && partIsWhole(pt) ? zonesBox(dr, partZones(pt)) : null;
        return zr && zr[2] > 0 && zr[3] > 0 ? (z * (pt.w / zr[2] + pt.h / zr[3])) / 2 : null;
      });
      let pitchR = 3;
      if (!exact && cnt > 1) {
        const xy = new Float32Array(Math.min(cnt, this.count - start) * 2);
        for (let q = 0; q < xy.length / 2; q++) { xy[2 * q] = this.pos[2 * (start + q)] * z; xy[2 * q + 1] = this.pos[2 * (start + q) + 1] * z; }
        pitchR = medianPitch(xy, 8) * 0.32;
      }
      for (let j = start; j < start + cnt && j < this.count; j++) {
        const l = dr?.leds?.[j - start];
        const mmSize = l ? Math.min(l.w || 4, l.h || 4) : 4;
        ledR[j] = clamp(exact ? (mmSize / 2) * (partK[this.meta.part[j]] ?? k) : pitchR, 1.4, 6.5);
        shapes[j] = exact && l?.shape === 'key' ? 2 : exact && l?.shape === 'rect' ? 1 : 0;
      }
    });
    for (const paint of partPainters) paint();
    this.ledR = ledR;
    this.ledShape = shapes;
    this.ledPaths = null;
  }

  paintPaths(ctx, paths, m, C) {
    const dpr = this.dpr;
    for (const p of paths) {
      const path = new Path2D();
      path.addPath(path2d(p.d), m);
      const role = p.role || 'detail';
      if (role === 'body') { ctx.fillStyle = C.body; ctx.fill(path, 'evenodd'); ctx.strokeStyle = C.stroke; ctx.lineWidth = 1.25 * dpr; ctx.stroke(path); }
      else if (role === 'recess' || role === 'trim') { ctx.fillStyle = C[role]; ctx.fill(path, 'evenodd'); ctx.strokeStyle = C.detail; ctx.lineWidth = dpr; ctx.stroke(path); }
      else if (role === 'screen') { ctx.fillStyle = C.screen; ctx.fill(path, 'evenodd'); ctx.strokeStyle = C.stroke; ctx.lineWidth = dpr; ctx.stroke(path); }
      else if (role === 'diffuser') { ctx.fillStyle = C.diffuser; ctx.fill(path, 'evenodd'); ctx.strokeStyle = C.detail; ctx.lineWidth = dpr; ctx.stroke(path); }
      else if (role === 'outline') { ctx.strokeStyle = C.stroke; ctx.lineWidth = 1.25 * dpr; ctx.stroke(path); }
      else { ctx.strokeStyle = C.detail; ctx.lineWidth = dpr; ctx.stroke(path); }
    }
  }

  draw(frame) {
    if (!this.visible || !this.cssW) return;
    // A static effect sends the same colours in every frame: nothing new to draw.
    const pic = this.background === 'effect' ? live.canvas : null;
    if (!this.dirty && !this.artDirty && pic === this.lastCanvas && sameLeds(frame, this.lastFrame)) return;
    const t = performance.now();
    const every = reducedMotion() ? 2000 : 30;
    const wait = this.dirty || this.artDirty ? 0 : this.pace.wait(t, every);
    if (wait) {
      // Too soon: draw it a little later, as a still effect sends nothing more.
      if (!this.later) this.later = setTimeout(() => { this.later = 0; requestDraw(); }, wait);
      return;
    }
    if (this.artDirty) this.renderArt();
    this.pace.drew(t, every);
    this.dirty = false;
    this.lastFrame = frame;
    this.lastAt = t;
    this.lastCanvas = pic;
    const ctx = this.ctx;
    const C = cssColors();
    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.clearRect(0, 0, this.canvas.width, this.canvas.height);
    if (pic) this.drawEffect(ctx, pic);
    ctx.drawImage(this.art, 0, 0);
    const dpr = this.dpr;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    const avail = frame ? Math.floor((frame.length - 5) / 3) : 0;
    ctx.lineWidth = 1;
    this.ledPaths ??= this.pathsOfLeds();
    for (const { j, dev, path } of this.ledPaths) {
      let col = null;
      if (j < avail && (!dev || dev.enabled !== false)) {
        const o = 5 + 3 * j;
        const R = frame[o], G = frame[o + 1], B = frame[o + 2];
        if ((R > G ? (R > B ? R : B) : (G > B ? G : B)) >= LED_ON_MIN) col = `rgb(${R},${G},${B})`;
      }
      if (col) { ctx.fillStyle = col; ctx.fill(path); ctx.strokeStyle = C.rim; } else ctx.strokeStyle = C.ledOff;
      ctx.stroke(path);
    }
  }

  /** The LEDs in view with their shapes on the stage, kept until something moves (artDirty). */
  pathsOfLeds() {
    const { z, x: cx, y: cy } = this.cam;
    const devs = this.devices(), pos = this.pos;
    const out = [];
    for (let j = 0; j < this.count; j++) {
      const x = (pos[2 * j] - cx) * z, y = (pos[2 * j + 1] - cy) * z;
      if (x < -10 || y < -10 || x > this.cssW + 10 || y > this.cssH + 10) continue;
      const di = this.devOf[j];
      if (di >= 0 && !this.lit(di)) continue;
      const r = this.ledR[j] || 2;
      const path = new Path2D();
      if (this.ledShape[j] === 2) path.roundRect(x - r, y - r, 2 * r, 2 * r, 1.5);
      else if (this.ledShape[j] === 1) path.roundRect(x - r * 1.3, y - r * 0.8, r * 2.6, r * 1.6, 1);
      else path.arc(x, y, r, 0, TAU);
      out.push({ j, dev: di >= 0 ? devs[di] : null, path });
    }
    return out;
  }
}

/** A scale bar for the layout: "100 mm" with a bar of the right length. */
export function scaleBar(stage) {
  const bar = h('span', { class: 'scale-bar' });
  const text = h('span', { class: 'scale-text tnum' });
  const el = h('div', { class: 'scale', 'aria-hidden': 'true' }, bar, text);
  const update = () => {
    const pxPerMm = stage.cam.z / MM_PER_UNIT;
    const steps = [10, 20, 50, 100, 200, 500, 1000];
    const mm = steps.find((s) => s * pxPerMm >= 48) || 1000;
    bar.style.width = `${Math.round(mm * pxPerMm)}px`;
    text.textContent = mm >= 1000 ? `${mm / 1000} m` : `${mm} mm`;
  };
  stage.emitCamera = update;
  update();
  return el;
}
