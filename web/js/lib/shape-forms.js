// @ts-check
// The forms a shape track's keyframes take and where the keys of a full-size keyboard
// sit, as the service has them (crates/candela-core/src/animation/shape/forms.rs and
// shape/board.rs). Each form is its distance to the edge in keys, negative inside, and
// fills the box it is given exactly. Everything is worked out in 64 bits in the same
// order as there, with nothing but adding, multiplying, dividing and square roots, so
// that the editor lights the very keys the service lights.

/** @typedef {[number, number, number, number]} Rect left, top, right, bottom in keys */

/** The forms, in the order the editor offers them. */
export const FORMS = /** @type {const} */ (['circle', 'square', 'triangle', 'diamond', 'star', 'heart', 'cross', 'arrow', 'keys', 'drawing']);

/** How much faster than one key per key a distance read from a grid may change. */
export const GRID_STEEP = 2.5;

/** A polygon's points as one flat list: x, y, x, y … @param {number[][]} points */
const flat = (points) => Float64Array.from(points.flat());

const TRIANGLE = [[0, -1], [1, 1], [-1, 1]];
const DIAMOND = [[0, -1], [1, 0], [0, 1], [-1, 0]];
const ARROW = [[-1, -0.36], [0.1, -0.36], [0.1, -1], [1, 0], [0.1, 1], [0.1, 0.36], [-1, 0.36]];
const STAR = [
  [0, -1], [0.309017, -0.341641], [1, -0.236068], [0.5, 0.276393], [0.618034, 1],
  [0, 0.658359], [-0.618034, 1], [-0.5, 0.276393], [-1, -0.236068], [-0.309017, -0.341641],
];
/** @type {Record<string, Float64Array>} */
const POLYGONS = { triangle: flat(TRIANGLE), diamond: flat(DIAMOND), arrow: flat(ARROW), star: flat(STAR) };
const HEART_HALF = [0.6035533905932737, 0.5517766952966369];
const HEART_LOBE = 0.3535533905932738;
export const HEART_AREA = 0.6701407832362886;
const CROSS_ARM = 1 / 3;
const QUARTER = 0.25;

/* ─── The keys of a full-size keyboard ─── */

/** Each key with a standard place: `[code, left, top, width, height]`, American layout. */
const PLACES = /** @type {[string, number, number, number, number][]} */ ([
  ['Escape', 0, 0, 1, 1], ['F1', 2, 0, 1, 1], ['F2', 3, 0, 1, 1], ['F3', 4, 0, 1, 1], ['F4', 5, 0, 1, 1],
  ['F5', 6.5, 0, 1, 1], ['F6', 7.5, 0, 1, 1], ['F7', 8.5, 0, 1, 1], ['F8', 9.5, 0, 1, 1],
  ['F9', 11, 0, 1, 1], ['F10', 12, 0, 1, 1], ['F11', 13, 0, 1, 1], ['F12', 14, 0, 1, 1],
  ['PrintScreen', 15.25, 0, 1, 1], ['ScrollLock', 16.25, 0, 1, 1], ['Pause', 17.25, 0, 1, 1],
  ['Backquote', 0, 1.25, 1, 1], ['Digit1', 1, 1.25, 1, 1], ['Digit2', 2, 1.25, 1, 1], ['Digit3', 3, 1.25, 1, 1],
  ['Digit4', 4, 1.25, 1, 1], ['Digit5', 5, 1.25, 1, 1], ['Digit6', 6, 1.25, 1, 1], ['Digit7', 7, 1.25, 1, 1],
  ['Digit8', 8, 1.25, 1, 1], ['Digit9', 9, 1.25, 1, 1], ['Digit0', 10, 1.25, 1, 1], ['Minus', 11, 1.25, 1, 1],
  ['Equal', 12, 1.25, 1, 1], ['Backspace', 13, 1.25, 2, 1],
  ['Tab', 0, 2.25, 1.5, 1], ['KeyQ', 1.5, 2.25, 1, 1], ['KeyW', 2.5, 2.25, 1, 1], ['KeyE', 3.5, 2.25, 1, 1],
  ['KeyR', 4.5, 2.25, 1, 1], ['KeyT', 5.5, 2.25, 1, 1], ['KeyY', 6.5, 2.25, 1, 1], ['KeyU', 7.5, 2.25, 1, 1],
  ['KeyI', 8.5, 2.25, 1, 1], ['KeyO', 9.5, 2.25, 1, 1], ['KeyP', 10.5, 2.25, 1, 1], ['BracketLeft', 11.5, 2.25, 1, 1],
  ['BracketRight', 12.5, 2.25, 1, 1], ['Backslash', 13.5, 2.25, 1.5, 1],
  ['CapsLock', 0, 3.25, 1.75, 1], ['KeyA', 1.75, 3.25, 1, 1], ['KeyS', 2.75, 3.25, 1, 1], ['KeyD', 3.75, 3.25, 1, 1],
  ['KeyF', 4.75, 3.25, 1, 1], ['KeyG', 5.75, 3.25, 1, 1], ['KeyH', 6.75, 3.25, 1, 1], ['KeyJ', 7.75, 3.25, 1, 1],
  ['KeyK', 8.75, 3.25, 1, 1], ['KeyL', 9.75, 3.25, 1, 1], ['Semicolon', 10.75, 3.25, 1, 1], ['Quote', 11.75, 3.25, 1, 1],
  ['Enter', 12.75, 3.25, 2.25, 1],
  ['ShiftLeft', 0, 4.25, 2.25, 1], ['IntlBackslash', 1.25, 4.25, 1, 1], ['KeyZ', 2.25, 4.25, 1, 1], ['KeyX', 3.25, 4.25, 1, 1],
  ['KeyC', 4.25, 4.25, 1, 1], ['KeyV', 5.25, 4.25, 1, 1], ['KeyB', 6.25, 4.25, 1, 1], ['KeyN', 7.25, 4.25, 1, 1],
  ['KeyM', 8.25, 4.25, 1, 1], ['Comma', 9.25, 4.25, 1, 1], ['Period', 10.25, 4.25, 1, 1], ['Slash', 11.25, 4.25, 1, 1],
  ['ShiftRight', 12.25, 4.25, 2.75, 1],
  ['ControlLeft', 0, 5.25, 1.25, 1], ['MetaLeft', 1.25, 5.25, 1.25, 1], ['AltLeft', 2.5, 5.25, 1.25, 1],
  ['Space', 3.75, 5.25, 6.25, 1], ['AltRight', 10, 5.25, 1.25, 1], ['MetaRight', 11.25, 5.25, 1.25, 1],
  ['ContextMenu', 12.5, 5.25, 1.25, 1], ['ControlRight', 13.75, 5.25, 1.25, 1],
  ['Insert', 15.25, 1.25, 1, 1], ['Home', 16.25, 1.25, 1, 1], ['PageUp', 17.25, 1.25, 1, 1],
  ['Delete', 15.25, 2.25, 1, 1], ['End', 16.25, 2.25, 1, 1], ['PageDown', 17.25, 2.25, 1, 1],
  ['ArrowUp', 16.25, 4.25, 1, 1], ['ArrowLeft', 15.25, 5.25, 1, 1], ['ArrowDown', 16.25, 5.25, 1, 1], ['ArrowRight', 17.25, 5.25, 1, 1],
  ['NumLock', 18.5, 1.25, 1, 1], ['NumpadDivide', 19.5, 1.25, 1, 1], ['NumpadMultiply', 20.5, 1.25, 1, 1], ['NumpadSubtract', 21.5, 1.25, 1, 1],
  ['Numpad7', 18.5, 2.25, 1, 1], ['Numpad8', 19.5, 2.25, 1, 1], ['Numpad9', 20.5, 2.25, 1, 1], ['NumpadAdd', 21.5, 2.25, 1, 2],
  ['Numpad4', 18.5, 3.25, 1, 1], ['Numpad5', 19.5, 3.25, 1, 1], ['Numpad6', 20.5, 3.25, 1, 1],
  ['Numpad1', 18.5, 4.25, 1, 1], ['Numpad2', 19.5, 4.25, 1, 1], ['Numpad3', 20.5, 4.25, 1, 1], ['NumpadEnter', 21.5, 4.25, 1, 2],
  ['Numpad0', 18.5, 5.25, 2, 1], ['NumpadDecimal', 20.5, 5.25, 1, 1],
]);
const BY_CODE = new Map(PLACES.map((p) => [p[0], p]));

/** The rectangles of key `code` on a full-size keyboard, `iso` for the European one; null without a standard place.
 * @param {string} code @param {boolean} iso @returns {Rect[] | null} */
export function keyPlace(code, iso) {
  if (iso) {
    if (code === 'Enter') return [[13.5, 2.25, 15, 3.25], [13.75, 3.25, 15, 4.25]];
    if (code === 'Backslash') return [[12.75, 3.25, 12.75 + 1, 3.25 + 1]];
    if (code === 'ShiftLeft') return [[0, 4.25, 0 + 1.25, 4.25 + 1]];
  }
  const p = BY_CODE.get(code);
  return p ? [[p[1], p[2], p[1] + p[3], p[2] + p[4]]] : null;
}

/** The same around the middle of the key's light. @param {string} code @param {boolean} iso @returns {Rect[] | null} */
export function aroundLight(code, iso) {
  if (iso && code === 'Enter') return [[-0.625, -1, 0.625, 1], [-0.875, -1, -0.625, 0]];
  const rects = keyPlace(code, iso);
  if (!rects) return null;
  const [x0, y0, x1, y1] = rects[0];
  const hw = (x1 - x0) / 2, hh = (y1 - y0) / 2;
  return [[-hw, -hh, hw, hh]];
}

/** The middle of key `code` on a full-size American keyboard. @param {string} code @returns {[number, number] | null} */
export function keyMiddle(code) {
  const r = keyPlace(code, false);
  if (!r) return null;
  const [x0, y0, x1, y1] = r[0];
  return [(x0 + x1) / 2, (y0 + y1) / 2];
}

/** Whether a key is a letter or a digit of the main block. @param {string} code */
export const isLetter = (code) => (code.length === 4 && code.startsWith('Key')) || (code.length === 6 && code.startsWith('Digit'));

/** Every key with a standard place. */
export const keyCodes = () => PLACES.map((p) => p[0]);

/* ─── Distances ─── */

/** The distance to the edge of a box `a` × `b` on either side of its middle.
 * @param {number} x @param {number} y @param {number} a @param {number} b */
export function rect(x, y, a, b) {
  const dx = Math.abs(x) - a;
  const dy = Math.abs(y) - b;
  const ox = Math.max(dx, 0);
  const oy = Math.max(dy, 0);
  return Math.sqrt(ox * ox + oy * oy) + Math.min(Math.max(dx, dy), 0);
}

/** @param {Float64Array} points @param {number} x @param {number} y */
function polygon(points, x, y) {
  let d = Infinity;
  let inside = false;
  const n = points.length / 2;
  let j = n - 1;
  for (let i = 0; i < n; i++) {
    const ax = points[2 * i], ay = points[2 * i + 1];
    const bx = points[2 * j], by = points[2 * j + 1];
    const ex = bx - ax, ey = by - ay;
    const wx = x - ax, wy = y - ay;
    const h = Math.min(Math.max((wx * ex + wy * ey) / (ex * ex + ey * ey), 0), 1);
    const dx = wx - ex * h, dy = wy - ey * h;
    d = Math.min(d, dx * dx + dy * dy);
    if ((ay > y) !== (by > y) && x < ex * (y - ay) / ey + ax) inside = !inside;
    j = i;
  }
  return inside ? -Math.sqrt(d) : Math.sqrt(d);
}

/** @param {number} p @param {number} q */
function heart(p, q) {
  const x = Math.abs(p);
  const y = HEART_HALF[1] - q;
  if (x + y > 1) {
    const dx = x - 0.25, dy = y - 0.75;
    return Math.sqrt(dx * dx + dy * dy) - HEART_LOBE;
  }
  const a = x * x + (y - 1) * (y - 1);
  const m = 0.5 * Math.max(x + y, 0);
  const b = (x - m) * (x - m) + (y - m) * (y - m);
  const d = Math.sqrt(Math.min(a, b));
  return x - y > 0 ? d : -d;
}

/**
 * A form drawn in cells, read into distances at the points of a grid whose lines take in
 * every edge of the cells.
 * @typedef {{ half: [number, number], step: number, nx: number, ny: number, d: Float64Array, fill: number }} Grid
 */

/** @param {number} cw @param {number} ch @param {boolean[]} filled @param {number} cell @param {number} split @returns {Grid} */
function grid(cw, ch, filled, cell, split) {
  const on = (/** @type {number} */ c, /** @type {number} */ r) => c >= 0 && r >= 0 && c < cw && r < ch && filled[r * cw + c];
  /** @type {number[][]} */
  const edges = [];
  for (let r = 0; r < ch; r++) {
    for (let c = 0; c < cw; c++) {
      if (!on(c, r)) continue;
      if (!on(c - 1, r)) edges.push([c, r, c, r + 1]);
      if (!on(c + 1, r)) edges.push([c + 1, r, c + 1, r + 1]);
      if (!on(c, r - 1)) edges.push([c, r, c + 1, r]);
      if (!on(c, r + 1)) edges.push([c, r + 1, c + 1, r + 1]);
    }
  }
  const nx = cw * split + 1, ny = ch * split + 1;
  const d = new Float64Array(nx * ny);
  const around = (/** @type {number} */ g) => (g % split === 0 ? [g / split - 1, g / split] : [Math.floor(g / split), Math.floor(g / split)]);
  for (let gy = 0; gy < ny; gy++) {
    for (let gx = 0; gx < nx; gx++) {
      const px = gx / split, py = gy / split;
      let near = Infinity;
      for (const [x0, y0, x1, y1] of edges) {
        const dx = px - Math.min(Math.max(px, x0), x1);
        const dy = py - Math.min(Math.max(py, y0), y1);
        near = Math.min(near, dx * dx + dy * dy);
      }
      const [c0, c1] = around(gx), [r0, r1] = around(gy);
      const inside = on(c0, r0) && on(c1, r0) && on(c0, r1) && on(c1, r1);
      const away = Math.sqrt(near) * cell;
      d[gy * nx + gx] = inside ? -away : away;
    }
  }
  const fill = filled.filter(Boolean).length / Math.max(cw * ch, 1);
  return { half: [cw * cell / 2, ch * cell / 2], step: cell / split, nx, ny, d, fill };
}

/** The keys `names` as they sit on a full-size keyboard, in quarters of a key; null when none has a place.
 * @param {string[]} names @returns {Grid | null} */
function gridOfKeys(names) {
  const iso = names.includes('IntlBackslash');
  const rects = names.flatMap((n) => keyPlace(n, iso) ?? []);
  if (!rects.length) return null;
  let b = rects[0];
  for (const r of rects) b = [Math.min(b[0], r[0]), Math.min(b[1], r[1]), Math.max(b[2], r[2]), Math.max(b[3], r[3])];
  const cw = Math.round((b[2] - b[0]) / QUARTER);
  const ch = Math.round((b[3] - b[1]) / QUARTER);
  const filled = Array.from({ length: cw * ch }, (_, i) => {
    const x = b[0] + ((i % cw) + 0.5) * QUARTER;
    const y = b[1] + (Math.floor(i / cw) + 0.5) * QUARTER;
    return rects.some((r) => r[0] < x && x < r[2] && r[1] < y && y < r[3]);
  });
  return grid(cw, ch, filled, QUARTER, 1);
}

/** Cells drawn as rows of `.` and `1`; null without a `1`. @param {string[]} rows @returns {Grid | null} */
function gridOfCells(rows) {
  const ch = rows.length;
  const cw = rows.reduce((most, r) => Math.max(most, [...r].length), 0);
  const filled = new Array(cw * ch).fill(false);
  rows.forEach((row, r) => [...row].forEach((c, i) => { filled[r * cw + i] = c === '1'; }));
  return filled.some(Boolean) ? grid(cw, ch, filled, 1, 2) : null;
}

/** @param {Grid} g @param {number} p @param {number} q */
function gridAt(g, p, q) {
  const gx = (p + g.half[0]) / g.step;
  const gy = (q + g.half[1]) / g.step;
  const mx = g.nx - 1, my = g.ny - 1;
  const cx = Math.min(Math.max(gx, 0), mx), cy = Math.min(Math.max(gy, 0), my);
  const ox = (gx - cx) * g.step, oy = (gy - cy) * g.step;
  const i = Math.min(Math.floor(cx), g.nx - 2);
  const j = Math.min(Math.floor(cy), g.ny - 2);
  const fx = cx - i, fy = cy - j;
  const at = (/** @type {number} */ i, /** @type {number} */ j) => g.d[j * g.nx + i];
  const top = at(i, j) + (at(i + 1, j) - at(i, j)) * fx;
  const bottom = at(i, j + 1) + (at(i + 1, j + 1) - at(i, j + 1)) * fx;
  return top + (bottom - top) * fy + Math.sqrt(ox * ox + oy * oy);
}

/**
 * A form ready to be measured: `kind` is a form's name, `grid` for the drawn ones, or
 * `nothing` for keys without a place or a drawing without a cell.
 * @typedef {{ kind: string, grid: Grid | null }} Distance
 */

/** @type {Map<string, Distance>} */
const known = new Map();

/** The form of a keyframe with its keys or cells, worked out once for the same ones.
 * @param {string} form @param {string[] | undefined} keys @param {string[] | undefined} cells @returns {Distance} */
export function distanceOf(form, keys, cells) {
  if (form !== 'keys' && form !== 'drawing') return { kind: FORMS.includes(/** @type {any} */ (form)) ? form : 'nothing', grid: null };
  const id = `${form}|${JSON.stringify(form === 'keys' ? keys ?? [] : cells ?? [])}`;
  const got = known.get(id);
  if (got) return got;
  const g = form === 'keys' ? gridOfKeys((keys ?? []).map(String)) : gridOfCells((cells ?? []).map(String));
  const d = { kind: g ? 'grid' : 'nothing', grid: g };
  if (known.size > 64) known.clear();
  known.set(id, d);
  return d;
}

/** How much faster than one key per key its distance may change. @param {Distance} d */
export const steepOf = (d) => (d.kind === 'grid' ? GRID_STEEP : 1);

/** How much of its box a form fills. @param {Distance} d */
export function fillOf(d) {
  switch (d.kind) {
    case 'circle': return Math.PI / 4;
    case 'square': return 1;
    case 'triangle': case 'diamond': return 0.5;
    case 'cross': return 5 / 9;
    case 'star': return 0.427050987422;
    case 'arrow': return 0.423;
    case 'heart': return HEART_AREA;
    case 'grid': return /** @type {Grid} */ (d.grid).fill;
    default: return 0;
  }
}

/** The distance in keys from `(u, v)` (from the middle, not turned) to the edge of the form over `a` × `b` keys on either side.
 * Each form is measured in its own measure there and brought back to keys by the stronger of the two stretches.
 * @param {Distance} d @param {number} u @param {number} v @param {number} a @param {number} b */
export function distanceAt(d, u, v, a, b) {
  switch (d.kind) {
    case 'square': return rect(u, v, a, b);
    case 'cross': return Math.min(rect(u, v, a, b * CROSS_ARM), rect(u, v, a * CROSS_ARM, b));
    case 'circle': {
      const sx = 1 / a, sy = 1 / b;
      const p = u * sx, q = v * sy;
      return (Math.sqrt(p * p + q * q) - 1) / Math.max(sx, sy);
    }
    case 'triangle': case 'diamond': case 'star': case 'arrow': {
      const sx = 1 / a, sy = 1 / b;
      return polygon(POLYGONS[d.kind], u * sx, v * sy) / Math.max(sx, sy);
    }
    case 'heart': {
      const sx = HEART_HALF[0] / a, sy = HEART_HALF[1] / b;
      return heart(u * sx, v * sy) / Math.max(sx, sy);
    }
    case 'grid': {
      const g = /** @type {Grid} */ (d.grid);
      const sx = g.half[0] / a, sy = g.half[1] / b;
      return gridAt(g, u * sx, v * sy) / Math.max(sx, sy);
    }
    default: {
      const sx = 1 / a, sy = 1 / b;
      const p = u * sx, q = v * sy;
      return (Math.sqrt(p * p + q * q) + 1) / Math.max(sx, sy);
    }
  }
}
