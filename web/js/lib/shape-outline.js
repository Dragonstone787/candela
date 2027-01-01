// @ts-check
// The edge of a shape as lines to draw: where its distance to the edge is nought, found on
// a grid over its box (marching squares) and joined into closed lines. The editor outlines
// keyframes with it and draws the forms' small pictures. No DOM.

/**
 * The edge where `d(u, v)` is 0, as closed lines `[u0, v0, u1, v1, …]`, looked for on a grid
 * `step` apart over the box `a` × `b` on either side of the middle, with room round it.
 * @param {(u: number, v: number) => number} d @param {number} a @param {number} b @param {number} step
 * @returns {number[][]}
 */
export function outlineOf(d, a, b, step) {
  const pad = step * 2;
  const u0 = -a - pad, v0 = -b - pad;
  const nx = Math.ceil((2 * a + 2 * pad) / step) + 1, ny = Math.ceil((2 * b + 2 * pad) / step) + 1;
  const at = new Float64Array(nx * ny);
  for (let j = 0; j < ny; j++) for (let i = 0; i < nx; i++) at[j * nx + i] = d(u0 + i * step, v0 + j * step);
  // A crossing lies on an edge of the grid: 2 × (the corner it starts at) for the edge
  // to the right, one more for the edge down.
  /** @type {Map<number, [number, number]>} */
  const points = new Map();
  const cross = (/** @type {number} */ i, /** @type {number} */ j, /** @type {boolean} */ down) => {
    const id = (j * nx + i) * 2 + (down ? 1 : 0);
    if (!points.has(id)) {
      const p = at[j * nx + i], q = down ? at[(j + 1) * nx + i] : at[j * nx + i + 1];
      const k = p === q ? 0.5 : Math.min(Math.max(p / (p - q), 0), 1);
      points.set(id, down ? [u0 + i * step, v0 + (j + k) * step] : [u0 + (i + k) * step, v0 + j * step]);
    }
    return id;
  };
  /** @type {[number, number][]} */
  const segments = [];
  for (let j = 0; j < ny - 1; j++) {
    for (let i = 0; i < nx - 1; i++) {
      const tl = at[j * nx + i], tr = at[j * nx + i + 1], br = at[(j + 1) * nx + i + 1], bl = at[(j + 1) * nx + i];
      const c = (tl < 0 ? 8 : 0) | (tr < 0 ? 4 : 0) | (br < 0 ? 2 : 0) | (bl < 0 ? 1 : 0);
      if (c === 0 || c === 15) continue;
      const top = () => cross(i, j, false), bottom = () => cross(i, j + 1, false), left = () => cross(i, j, true), right = () => cross(i + 1, j, true);
      const inside = (tl + tr + br + bl) / 4 < 0;
      switch (c) {
        case 1: case 14: segments.push([left(), bottom()]); break;
        case 2: case 13: segments.push([bottom(), right()]); break;
        case 3: case 12: segments.push([left(), right()]); break;
        case 4: case 11: segments.push([top(), right()]); break;
        case 6: case 9: segments.push([top(), bottom()]); break;
        case 7: case 8: segments.push([left(), top()]); break;
        case 5:
          if (inside) segments.push([left(), top()], [bottom(), right()]); else segments.push([left(), bottom()], [top(), right()]);
          break;
        case 10:
          if (inside) segments.push([top(), right()], [left(), bottom()]); else segments.push([left(), top()], [bottom(), right()]);
          break;
        default: break;
      }
    }
  }
  /** @type {Map<number, number[]>} */
  const ends = new Map();
  segments.forEach(([p, q], s) => { for (const e of [p, q]) { const list = ends.get(e); if (list) list.push(s); else ends.set(e, [s]); } });
  const used = new Uint8Array(segments.length);
  const lines = [];
  for (let s = 0; s < segments.length; s++) {
    if (used[s]) continue;
    used[s] = 1;
    const [first, second] = segments[s];
    const line = [...(/** @type {[number, number]} */ (points.get(first))), ...(/** @type {[number, number]} */ (points.get(second)))];
    let here = second;
    for (;;) {
      const next = (ends.get(here) ?? []).find((n) => !used[n]);
      if (next === undefined) break;
      used[next] = 1;
      const [p, q] = segments[next];
      here = p === here ? q : p;
      if (here === first) break;
      line.push(...(/** @type {[number, number]} */ (points.get(here))));
    }
    if (line.length >= 6) lines.push(line);
  }
  return lines;
}

/** A grid step fine enough for a shape `a` × `b` keys on either side: a twentieth of a key for small ones, at most 60 steps across. @param {number} a @param {number} b */
export const stepFor = (a, b) => Math.max(0.05, Math.max(a, b) / 30);

/** Closed lines as an SVG path in a box from 0 to `size`, for a form drawn `a` × `b` keys on either side. @param {number[][]} lines @param {number} a @param {number} b @param {number} size */
export function pathOf(lines, a, b, size) {
  const k = size / (2 * Math.max(a, b)), ox = size / 2, oy = size / 2;
  return lines.map((l) => {
    let out = '';
    for (let i = 0; i < l.length; i += 2) out += `${i ? 'L' : 'M'}${(ox + l[i] * k).toFixed(2)} ${(oy + l[i + 1] * k).toFixed(2)}`;
    return `${out}Z`;
  }).join('');
}
