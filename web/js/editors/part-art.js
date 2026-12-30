// @ts-check
// A fan, strip or block as a small drawing: its body, and its LEDs where they
// really sit, the first one in the accent colour.

import { html, nothing, svg } from '../base/lit.js';

/** @typedef {import('../lib/led-parts.js').Look} Look */

/** A strip's row is at least this high, however long the strip is. */
const ROW_PX = 9;
/** LEDs closer than this are drawn with some left out: the row still reads as a row. */
const LEAST_PITCH = 2.6;
const BLADES = 9;

const f1 = (/** @type {number} */ v) => v.toFixed(1);

/** The curved blades of a fan with its middle at (cx, cy). @param {number} cx @param {number} cy @param {number} r  Half its side, in px. */
function blades(cx, cy, r) {
  return Array.from({ length: BLADES }, (_, k) => {
    const t = (2 * Math.PI * k) / BLADES;
    const at = (/** @type {number} */ d, /** @type {number} */ da) => `${f1(cx + d * r * Math.sin(t + da))} ${f1(cy - d * r * Math.cos(t + da))}`;
    return `M${at(0.38, 0)}C${at(0.62, 0.05)} ${at(0.83, 0.35)} ${at(0.89, 0.55)}`;
  }).join('');
}

/** @param {Look} look @param {number} w @param {number} h */
function body(look, w, h) {
  if (look.kind === 'fan') {
    // Several fans in one frame side by side.
    const n = Math.max(1, Math.round(look.box[0] / look.box[1]));
    const s = w / n;
    return svg`<rect class="pa-body" x="0.5" y="0.5" width=${w - 1} height=${h - 1} rx=${h * 0.07}></rect>${Array.from({ length: n }, (_, i) => {
      const cx = s * (i + 0.5), cy = h / 2, r = Math.min(s, h) / 2;
      return svg`<circle class="pa-hole" cx=${cx} cy=${cy} r=${r * 0.93}></circle>${r >= 18 ? svg`<path class="pa-line" d=${blades(cx, cy, r)}></path>` : nothing}<circle class="pa-hub" cx=${cx} cy=${cy} r=${r * 0.36}></circle>`;
    })}`;
  }
  if (look.kind === 'block' && w / h < 1.2 && h / w < 1.2) {
    return svg`<circle class="pa-body" cx=${w / 2} cy=${h / 2} r=${Math.min(w, h) / 2 - 0.5}></circle><circle class="pa-line" cx=${w / 2} cy=${h / 2} r=${Math.min(w, h) * 0.24}></circle>`;
  }
  return svg`<rect class="pa-body" x="0.5" y="0.5" width=${w - 1} height=${h - 1} rx=${Math.min(3, h / 4)}></rect>`;
}

/** The size a part is drawn at within `max` px, before it is turned. @param {Look} look @param {number[]} max */
function fit(look, [mw, mh]) {
  const [bw, bh] = look.box;
  let w = mw, h = (mw * bh) / bw;
  if (h > mh) { h = mh; w = (mh * bw) / bh; }
  const rows = bw / bh >= 5 || look.kind === 'strip' ? new Set(look.at.filter((_, i) => i % 2)).size : 0;
  if (bw / bh >= 5 || (rows > 1 && rows * 14 === bh)) h = Math.min(mh, Math.max(h, ROW_PX * Math.max(1, rows)));
  return [w, h];
}

/**
 * The drawing, at most `max` px wide and high, turned (degrees clockwise) after
 * being mirrored left to right, as an entry's `turn` and `mirror` say.
 * @param {Look} look
 * @param {{ max: [number, number], turn?: number, mirror?: boolean, first?: boolean }} o  `first`: the first LED stands out.
 */
export function partArt(look, { max, turn = 0, mirror = false, first = true }) {
  const across = turn % 180 !== 0;
  const [w, h] = fit(look, across ? [max[1], max[0]] : max);
  const [W, H] = across ? [h, w] : [w, h];
  const sx = w / look.box[0], sy = h / look.box[1];
  const n = look.at.length / 2;
  const pitch = n > 1 ? Math.min(...Array.from({ length: Math.min(n - 1, 12) }, (_, i) => Math.hypot((look.at[2 * i + 2] - look.at[2 * i]) * sx, (look.at[2 * i + 3] - look.at[2 * i + 1]) * sy))) : 99;
  const step = look.kind === 'strip' && pitch < LEAST_PITCH ? Math.ceil(LEAST_PITCH / pitch) : 1;
  const r = Math.max(0.8, Math.min(Math.max(2 * sx, Math.min(w, h) < 48 ? 1.1 : 1.5), 0.38 * pitch * step));
  const dot = (/** @type {number} */ x, /** @type {number} */ y, one = false) => svg`<circle class=${one ? 'pa-led one' : 'pa-led'} cx=${f1(x * sx)} cy=${f1(y * sy)} r=${f1(one ? Math.max(r * 1.4, 1.8) : r)}></circle>`;
  /** @type {unknown[]} */
  const leds = [];
  for (let i = step; i < n; i += step) leds.push(dot(look.at[2 * i], look.at[2 * i + 1]));
  return html`<svg class="pa" width=${f1(W)} height=${f1(H)} viewBox=${`0 0 ${f1(W)} ${f1(H)}`} aria-hidden="true"><g
    transform=${`translate(${f1(W / 2)} ${f1(H / 2)}) rotate(${turn})${mirror ? ' scale(-1 1)' : ''} translate(${f1(-w / 2)} ${f1(-h / 2)})`}>${body(look, w, h)}${
      (look.copies ?? []).map(([, x, y]) => dot(x, y))}${leds}${n ? dot(look.at[0], look.at[1], first) : nothing}</g></svg>`;
}
