// Two fingers on a touch screen: pinch to zoom around their middle, and move the view
// with it. For what draws its own view (the lighting canvas, the on-screen display's preview).

/** @typedef {{ x: number, y: number }} Point */

/**
 * Calls back for a pinch on `el`. Every change is counted from where the pinch began,
 * so what zooms stops at its limits and comes back without a jump: `begin` keeps the
 * view as it is, `move` sets the one that puts the point under `from` under `to`,
 * `scale` times as large. A finger more or less begins again, from the view then.
 * Points are in `el`'s own px. `begin` also gives up the drag its first finger began;
 * nothing on `el` hears of the others' presses.
 * @param {HTMLElement} el
 * @param {{ signal: AbortSignal, begin: () => void, move: (scale: number, from: Point, to: Point) => void, end?: () => void }} on
 */
export function pinchable(el, { signal, begin, move, end }) {
  /** Where each finger on it is, by pointer. @type {Map<number, Point>} */
  const fingers = new Map();
  /** Where two of them began. @type {{ dist: number, mid: Point } | null} */
  let from = null;

  const at = (/** @type {PointerEvent} */ e) => {
    const r = el.getBoundingClientRect();
    return { x: e.clientX - r.left - el.clientLeft, y: e.clientY - r.top - el.clientTop };
  };
  const now = () => {
    const [a, b] = [...fingers.values()];
    return { dist: Math.max(1, Math.hypot(a.x - b.x, a.y - b.y)), mid: { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 } };
  };
  const start = () => { from = now(); begin(); };

  el.addEventListener('pointerdown', (e) => {
    if (e.pointerType !== 'touch') return;
    fingers.set(e.pointerId, at(e));
    if (fingers.size < 2) return;
    e.stopImmediatePropagation();
    start();
  }, { capture: true, signal });
  window.addEventListener('pointermove', (e) => {
    if (!fingers.has(e.pointerId)) return;
    fingers.set(e.pointerId, at(e));
    if (!from) return;
    const to = now();
    move(to.dist / from.dist, from.mid, to.mid);
  }, { signal });
  const up = (/** @type {PointerEvent} */ e) => {
    if (!fingers.delete(e.pointerId) || !from) return;
    if (fingers.size > 1) { start(); return; }
    from = null;
    end?.();
  };
  window.addEventListener('pointerup', up, { signal });
  window.addEventListener('pointercancel', up, { signal });
  // Where one finger scrolls the page, two would as well, and take the pinch along.
  el.addEventListener('touchmove', (e) => { if (e.touches.length > 1 && e.cancelable) e.preventDefault(); }, { passive: false, signal });
}
