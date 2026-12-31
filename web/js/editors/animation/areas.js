// @ts-check
// Where a track shows: <cd-anim-areas>, chips of ready-made areas (only what the user's
// devices have, the rest behind "More"), the user's own areas, several at once, and
// Draw…, a map of the devices where keys and lights are clicked, boxed and taken out
// again, whole devices or kinds chosen, and the result kept under a name.
//
// `area` (none: everything), `pieces`, `own` ({ id, name, area }); `change` (bubbling)
// with { area }, `outline` with { area } while a chip is pointed at or focused (the
// preview outlines it), and `keep` with { name, area } to save a drawn one.

import { CdElement } from '../../base/element.js';
import { html, nothing } from '../../base/lit.js';
import { inArea } from '../../lib/animation.js';
import { areaOf, chipsOf, FIRST, isEverything, readyFor, sameArea, toggleChip } from '../../lib/areas.js';
import { messages } from '../../lib/i18n.js';
import { openDialog } from '../../kit/dialog.js';
import { arrange, drawArranged, drawColours, lightAt } from './draw.js';
import { areaName, readyName } from './words.js';
import { cellsOf } from '../../lib/anim-cells.js';
import { setToRanges } from '../../lib/space.js';
import '../../kit/button.js';
import '../../kit/input.js';

const t = messages('editors.animation.area', {
  area: 'Area',
  everything: 'Everything',
  more: 'More',
  fewer: 'Fewer',
  draw: 'Draw…',
  drawTitle: 'Draw an area',
  drawHelp: 'Click keys and lights, or drag a box over them; Shift takes them out. With the keyboard: arrow keys move, Space picks.',
  map: 'Your devices: {n} picked',
  whole: 'All of {name}',
  kind: 'Every {kind}',
  clear: 'None',
  name: 'Keep as',
  namePlaceholder: 'Name, to use it again',
  use: 'Use',
  cancel: 'Cancel',
  ownArea: 'Your area {name}',
  picked: { one: '{n} light picked', other: '{n} lights picked' },
});

/** Kinds in words for the map's buttons. */
const KIND = messages('editors.animation.kinds', {
  keyboard: 'keyboard', mouse: 'mouse', mousepad: 'mousepad', headset: 'headset', fan: 'fan', cooler: 'cooler', led_strip: 'strip', memory: 'memory stick',
  gpu: 'graphics card', motherboard: 'motherboard', other: 'device',
});

export class CdAnimAreas extends CdElement {
  static properties = {
    area: { attribute: false },
    pieces: { attribute: false },
    own: { attribute: false },
    _more: { state: true },
  };

  constructor() {
    super();
    /** @type {any[] | undefined} */
    this.area = undefined;
    /** @type {import('../../lib/anim-cells.js').Piece[]} */
    this.pieces = [];
    /** @type {{ id: string, name: string, area: any[] }[]} */
    this.own = [];
    this._more = false;
  }

  /** @param {any} area */
  set_(area) { this.dispatchEvent(new CustomEvent('change', { bubbles: true, detail: { area } })); }

  /** @param {any} area */
  outline(area) { this.dispatchEvent(new CustomEvent('outline', { bubbles: true, detail: { area } })); }

  async draw() {
    const got = await drawArea({ area: this.area, pieces: this.pieces });
    if (!got) return;
    if (got.name) this.dispatchEvent(new CustomEvent('keep', { bubbles: true, detail: { name: got.name, area: got.area } }));
    this.set_(got.area);
  }

  render() {
    const ready = readyFor(this.pieces.map((p) => ({ kind: p.kind, keys: p.keys })));
    const { ids, rest } = chipsOf(this.area);
    const all = isEverything(this.area);
    const first = ready.filter((r) => FIRST.includes(r.id) || ids.includes(r.id));
    const others = ready.filter((r) => !first.includes(r));
    const shown = this._more ? [...first, ...others] : first;
    const ownOn = (/** @type {any[]} */ a) => !all && sameArea(a, this.area);
    const chip = (/** @type {string} */ label, /** @type {boolean} */ on, /** @type {() => void} */ run, /** @type {any} */ area, extra = '') => html`<button type="button"
      class=${`anim-chip${on ? ' is-on' : ''}${extra}`} aria-pressed=${String(on)} @click=${run}
      @pointerenter=${() => this.outline(area)} @pointerleave=${() => this.outline(null)} @focus=${() => this.outline(area)} @blur=${() => this.outline(null)}>${label}</button>`;
    return html`<div class="anim-chips" role="group" aria-label=${t('area')}>
      ${chip(t('everything'), all, () => this.set_(undefined), null)}
      ${shown.map((r) => chip(readyName(r.id), ids.includes(r.id), () => this.set_(toggleChip(this.area, r.id, !ids.includes(r.id))), areaOf([r.id])))}
      ${this.own.map((o) => chip(o.name, ownOn(o.area), () => this.set_(ownOn(o.area) ? undefined : o.area), o.area))}
      ${rest.length && !this.own.some((o) => ownOn(o.area)) ? chip(areaName(rest), true, () => this.set_(areaOf(ids)), rest) : nothing}
      ${others.length ? html`<button type="button" class="anim-chip is-quiet" aria-expanded=${String(this._more)} @click=${() => { this._more = !this._more; }}>${this._more ? t('fewer') : t('more')}</button>` : nothing}
      <button type="button" class="anim-chip is-quiet" data-role="draw-area" @click=${() => this.draw()}>${t('draw')}</button>
    </div>`;
  }
}
customElements.define('cd-anim-areas', CdAnimAreas);

/* ─── Draw…: the devices on a map ─── */

/**
 * The area of picked lights: a kind when all of that kind is picked, a device when all
 * of it is, keys where the lights have names, else the device's lights.
 * @param {import('../../lib/anim-cells.js').Piece[]} pieces @param {Map<string, Set<number>>} picked
 * @returns {any[] | undefined}
 */
export function areaOfPicked(pieces, picked) {
  const full = (/** @type {import('../../lib/anim-cells.js').Piece} */ p) => (picked.get(p.id)?.size ?? 0) === p.lights.length && p.lights.length > 0;
  const kinds = [...new Set(pieces.map((p) => p.kind))].filter((k) => pieces.filter((p) => p.kind === k).every(full));
  /** @type {any[]} */
  const parts = kinds.length ? [{ kinds }] : [];
  const keys = [];
  for (const p of pieces) {
    if (kinds.includes(p.kind)) continue;
    const set = picked.get(p.id);
    if (!set?.size) continue;
    if (full(p) && !p.id.startsWith('plain:')) { parts.push({ devices: [p.id] }); continue; }
    const named = [...set].filter((i) => p.lights[i]?.key);
    const rest = [...set].filter((i) => !p.lights[i]?.key);
    keys.push(...named.map((i) => /** @type {string} */ (p.lights[i].key)));
    if (rest.length) parts.push(p.id.startsWith('plain:') ? { kinds: [p.kind] } : { devices: [p.id], leds: setToRanges(new Set(rest)) });
  }
  if (keys.length) parts.unshift({ keys: [...new Set(keys)] });
  return parts.length ? parts.slice(0, 16) : undefined;
}

/**
 * Opens the map. Resolves to the area drawn (and the name to keep it under), or null.
 * @param {{ area: any, pieces: import('../../lib/anim-cells.js').Piece[] }} o
 * @returns {Promise<{ area: any[] | undefined, name: string } | null>}
 */
export function drawArea({ area, pieces }) {
  /** @type {Map<string, Set<number>>} */
  const picked = new Map(pieces.map((p) => [p.id, new Set(isEverything(area) ? [] : p.cells.flatMap((c, i) => (inArea(c, area) ? [i] : [])))]));
  let name = '';
  let cursor = { box: 0, light: 0 };
  /** @type {any} */
  let dlg = null;
  /** @type {import('./draw.js').Arranged | null} */
  let arranged = null;
  /** @type {HTMLCanvasElement | null} */
  let canvas = null;
  /** @type {{ x0: number, y0: number, x: number, y: number, remove: boolean, paint: boolean | null } | null} */
  let drag = null;
  const count = () => [...picked.values()].reduce((n, s) => n + s.size, 0);

  const paint = () => {
    if (!canvas || !arranged) return;
    const ctx = canvas.getContext('2d');
    if (!ctx) return;
    const dpr = canvas.width / arranged.width;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, arranged.width, arranged.height);
    const c = drawColours();
    const accent = /** @type {[number, number, number]} */ ([255, 255, 255]);
    const { cells } = cellsOf(pieces);
    const frame = cells.map((cell) => (picked.get(String(cell.device))?.has(cell.led ?? -1) ? /** @type {[number, number, number, number]} */ ([...accent, 0.85]) : /** @type {[number, number, number, number]} */ ([0, 0, 0, 0])));
    const focused = document.activeElement === canvas;
    drawArranged(ctx, arranged, frame, { ...c, labels: true, outline: (cell) => focused && pieces[cursor.box]?.id === cell.device && cursor.light === cell.led });
    if (drag && drag.paint === null) {
      ctx.strokeStyle = c.accent;
      ctx.lineWidth = 1.5;
      ctx.setLineDash([4, 3]);
      ctx.strokeRect(Math.min(drag.x0, drag.x), Math.min(drag.y0, drag.y), Math.abs(drag.x - drag.x0), Math.abs(drag.y - drag.y0));
      ctx.setLineDash([]);
    }
  };
  const fit = () => {
    if (!canvas) return;
    const w = Math.round(canvas.parentElement?.getBoundingClientRect().width || 600);
    arranged = arrange(pieces, w, { tall: Math.min(260, w / 3), gap: 18, most: Math.max(220, globalThis.innerHeight * 0.5) });
    const dpr = Math.min(2, globalThis.devicePixelRatio || 1);
    canvas.width = Math.round(arranged.width * dpr);
    canvas.height = Math.round(arranged.height * dpr);
    canvas.style.height = `${arranged.height}px`;
    paint();
  };
  /** @param {PointerEvent} e */
  const at = (e) => { const r = /** @type {HTMLCanvasElement} */ (canvas).getBoundingClientRect(); return [e.clientX - r.left, e.clientY - r.top]; };
  /** @param {number} box @param {number} light @param {boolean} on */
  const set = (box, light, on) => { const s = picked.get(pieces[box].id); if (!s) return; if (on) s.add(light); else s.delete(light); };
  /** @param {PointerEvent} e */
  const down = (e) => {
    if (!arranged) return;
    const [x, y] = at(e);
    const hit = lightAt(arranged, x, y);
    /** @type {HTMLCanvasElement} */ (canvas).setPointerCapture(e.pointerId);
    if (hit) {
      const on = !picked.get(pieces[hit.box].id)?.has(hit.light);
      set(hit.box, hit.light, e.shiftKey ? false : on);
      cursor = hit;
      drag = { x0: x, y0: y, x, y, remove: e.shiftKey, paint: e.shiftKey ? false : on };
    } else drag = { x0: x, y0: y, x, y, remove: e.shiftKey, paint: null };
    paint();
    dlg.requestUpdate();
  };
  /** @param {PointerEvent} e */
  const move = (e) => {
    if (!drag || !arranged) return;
    const [x, y] = at(e);
    drag.x = x; drag.y = y;
    if (drag.paint !== null) { const hit = lightAt(arranged, x, y); if (hit) set(hit.box, hit.light, drag.paint); }
    paint();
  };
  const up = () => {
    if (drag && drag.paint === null && arranged) {
      const [l, r] = [Math.min(drag.x0, drag.x), Math.max(drag.x0, drag.x)], [tp, b] = [Math.min(drag.y0, drag.y), Math.max(drag.y0, drag.y)];
      arranged.boxes.forEach((bx, bi) => bx.piece.lights.forEach((li, i) => {
        const px = bx.x + li.x * bx.k, py = bx.y + li.y * bx.k;
        if (px >= l && px <= r && py >= tp && py <= b) set(bi, i, !drag?.remove);
      }));
    }
    drag = null;
    paint();
    dlg.requestUpdate();
  };
  /** The nearest light from the cursor in a direction. @param {number} dx @param {number} dy */
  const step = (dx, dy) => {
    if (!arranged) return;
    const b = arranged.boxes[cursor.box], here = b.piece.lights[cursor.light];
    const hx = b.x + here.x * b.k, hy = b.y + here.y * b.k;
    let best = null, bd = Infinity;
    arranged.boxes.forEach((bx, bi) => bx.piece.lights.forEach((li, i) => {
      const x = bx.x + li.x * bx.k - hx, y = bx.y + li.y * bx.k - hy;
      const along = x * dx + y * dy, side = Math.abs(x * dy - y * dx);
      if (along <= 0.5) return;
      const d = along + side * 3;
      if (d < bd) { bd = d; best = { box: bi, light: i }; }
    }));
    if (best) cursor = best;
    paint();
  };
  /** @param {KeyboardEvent} e */
  const key = (e) => {
    const ways = /** @type {Record<string, [number, number]>} */ ({ ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] });
    if (ways[e.key]) { step(...ways[e.key]); e.preventDefault(); return; }
    if (e.key === ' ' || e.key === 'Enter') {
      const s = picked.get(pieces[cursor.box]?.id);
      if (s) set(cursor.box, cursor.light, !s.has(cursor.light));
      paint();
      dlg.requestUpdate();
      e.preventDefault();
    }
  };
  /** @param {string} kind */
  const allOfKind = (kind) => {
    const on = !pieces.filter((p) => p.kind === kind).every((p) => picked.get(p.id)?.size === p.lights.length);
    for (const p of pieces) if (p.kind === kind) picked.set(p.id, new Set(on ? p.lights.map((_, i) => i) : []));
    paint();
    dlg.requestUpdate();
  };
  const kinds = [...new Set(pieces.map((p) => p.kind))];

  return new Promise((resolve) => {
    let done = false;
    const body = () => html`<div class="anim-draw">
      <p class="help">${t('drawHelp')}</p>
      <div class="anim-draw-map">
        <canvas class="anim-draw-canvas" tabindex="0" role="application" aria-label=${t('map', { n: count() })}
          @pointerdown=${down} @pointermove=${move} @pointerup=${up} @pointercancel=${up} @keydown=${key} @focus=${paint} @blur=${paint}></canvas>
      </div>
      <div class="anim-chips">
        ${kinds.map((k) => html`<button type="button" class="anim-chip" @click=${() => allOfKind(k)}>${t('kind', { kind: KIND(/** @type {any} */ (k)) })}</button>`)}
        <button type="button" class="anim-chip is-quiet" @click=${() => { for (const s of picked.values()) s.clear(); paint(); dlg.requestUpdate(); }}>${t('clear')}</button>
        <span class="anim-draw-count" role="status">${t('picked', { n: count() })}</span>
      </div>
      <cd-input label=${t('name')} placeholder=${t('namePlaceholder')} .value=${name} @input=${(/** @type {any} */ e) => { name = e.target.value; }}></cd-input>
    </div>`;
    dlg = openDialog({
      heading: t('drawTitle'),
      wide: true,
      body,
      footer: () => html`<cd-button label=${t('cancel')} @click=${() => dlg.close()}></cd-button>
        <cd-button primary data-role="use-area" label=${t('use')} @click=${() => { done = true; resolve({ area: areaOfPicked(pieces, picked), name: name.trim() }); dlg.close(); }}></cd-button>`,
      onClose: () => { if (!done) resolve(null); },
    });
    dlg.updateComplete.then(() => requestAnimationFrame(() => {
      canvas = dlg.querySelector('.anim-draw-canvas');
      fit();
      const ro = new ResizeObserver(() => fit());
      if (canvas?.parentElement) ro.observe(canvas.parentElement);
      dlg.addEventListener('close', () => ro.disconnect(), { once: true });
    }));
  });
}
