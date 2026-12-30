// @ts-check
// Where an overlay goes next to what it belongs to (no DOM): a menu under its
// button, a tooltip over a swatch. It keeps to the window: it flips to the other
// side when the side it prefers has no room and the other has more, and shifts
// along that side to stay in the window, with `pad` pixels to spare at the edges.
// What doesn't fit gets a maximum size, so its content scrolls instead.

/**
 * `side-align`: the side of the anchor the box goes on, and how it lines up with
 * the anchor along that side ("start", "end"; no align: centred).
 * @typedef {'bottom' | 'bottom-start' | 'bottom-end' | 'top' | 'top-start' | 'top-end'
 *   | 'right' | 'right-start' | 'right-end' | 'left' | 'left-start' | 'left-end'} Placement
 */

/** @typedef {{ left: number, top: number, width: number, height: number }} Box */

/** @typedef {'top' | 'bottom' | 'left' | 'right'} Side */

/** @type {Record<Side, Side>} */
const OPPOSITE = { top: 'bottom', bottom: 'top', left: 'right', right: 'left' };

/**
 * The box's place in the window, in pixels from its top left corner.
 * @param {Box} anchor  The anchor's box (getBoundingClientRect()).
 * @param {{ width: number, height: number }} box  The size the box would take.
 * @param {{ width: number, height: number }} view  The window.
 * @param {{ placement?: Placement, gap?: number, pad?: number }} [opts]
 *   `gap`: the space between the anchor and the box; `pad`: the space kept free
 *   at the window's edges.
 * @returns {{ left: number, top: number, placement: Placement, maxWidth: number, maxHeight: number }}
 *   `placement` is where it went (the other side after a flip); `maxWidth` and
 *   `maxHeight` are the most it may take there.
 */
export function placeBox(anchor, box, view, { placement = 'bottom-start', gap = 4, pad = 8 } = {}) {
  const [want, align = ''] = /** @type {[Side, string?]} */ (/** @type {unknown} */ (placement.split('-')));
  const vertical = want === 'top' || want === 'bottom';
  const right = anchor.left + anchor.width;
  const bottom = anchor.top + anchor.height;
  /** Room on each side of the anchor. */
  const room = {
    top: anchor.top - gap - pad,
    bottom: view.height - bottom - gap - pad,
    left: anchor.left - gap - pad,
    right: view.width - right - gap - pad,
  };
  const need = vertical ? box.height : box.width;
  let side = want;
  if (room[side] < need && room[OPPOSITE[side]] > room[side]) side = OPPOSITE[side];

  // Along the side: as wide (or high) as the window allows.
  const crossView = vertical ? view.width : view.height;
  const crossSize = Math.min(vertical ? box.width : box.height, Math.max(0, crossView - 2 * pad));
  const start = vertical ? anchor.left : anchor.top;
  const end = vertical ? right : bottom;
  let cross = align === 'start' ? start : align === 'end' ? end - crossSize : (start + end) / 2 - crossSize / 2;
  cross = Math.min(Math.max(cross, pad), Math.max(pad, crossView - pad - crossSize));

  // Away from the anchor: as far as the room on that side allows.
  const mainRoom = Math.max(0, room[side]);
  const mainSize = Math.min(need, mainRoom);
  const main = side === 'bottom' ? bottom + gap
    : side === 'top' ? anchor.top - gap - mainSize
      : side === 'right' ? right + gap
        : anchor.left - gap - mainSize;

  const where = /** @type {Placement} */ (align ? `${side}-${align}` : side);
  return vertical
    ? { left: Math.round(cross), top: Math.round(main), placement: where, maxWidth: Math.round(crossView - 2 * pad), maxHeight: Math.round(mainRoom) }
    : { left: Math.round(main), top: Math.round(cross), placement: where, maxWidth: Math.round(mainRoom), maxHeight: Math.round(crossView - 2 * pad) };
}

/**
 * Where a box opened at a point goes (a context menu at the pointer), in pixels
 * from the window's top left corner: right of and below the point, as the
 * system's menus open; to its left where there is no room on the right, and
 * above it where there is none below. When neither side has room, it shifts
 * to stay in the window, `pad` pixels from its edges, and gets a maximum
 * height, so its content scrolls.
 * @param {{ x: number, y: number }} point
 * @param {{ width: number, height: number }} box
 * @param {{ width: number, height: number }} view
 * @param {{ pad?: number }} [opts]
 * @returns {{ left: number, top: number, placement: Placement, maxHeight: number }}
 */
export function placeAtPoint(point, box, view, { pad = 8 } = {}) {
  const fitsRight = point.x + box.width <= view.width - pad;
  const fitsLeft = point.x - box.width >= pad;
  const left = fitsRight || !fitsLeft ? Math.min(Math.max(point.x, pad), Math.max(pad, view.width - pad - box.width)) : point.x - box.width;
  const below = point.y + box.height <= view.height - pad;
  const above = point.y - box.height >= pad;
  const maxHeight = Math.max(0, view.height - 2 * pad);
  const top = below ? point.y : above ? point.y - box.height : Math.max(pad, view.height - pad - Math.min(box.height, maxHeight));
  const side = below || !above ? 'bottom' : 'top';
  const placement = /** @type {Placement} */ (`${side}-${fitsRight || !fitsLeft ? 'start' : 'end'}`);
  return { left: Math.round(left), top: Math.round(top), placement, maxHeight: Math.round(maxHeight) };
}
