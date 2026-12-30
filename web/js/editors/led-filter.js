// "All LEDs" or the ones picked on a map of the device (layer editor).

import { clamp, num } from '../lib/util.js';
import { rangesToSet, runsToSeq, seqToRuns, setToRanges } from '../lib/space.js';
import { append, btn, fill, h, loadLayout, storage, store, SVGNS } from '../core.js';
import { segmented } from '../ui.js';
import { cachedDrawing, getDrawing, wholeMm } from '../drawings.js';
import { messages } from '../lib/i18n.js';
import { zoneName } from '../lib/reading-names.js';

const tr = messages('lighting.led-filter', {
  inOrder: { one: '{k} of {n} LED in the order', other: '{k} of {n} LEDs in the order' },
  picked: { one: '{k} of {n} LED', other: '{k} of {n} LEDs' },
  keys: '{n} keys: {list}',
  allLeds: 'All LEDs',
  onlySome: 'Only some',
  fKeys: 'F keys',
  numbers: 'Numbers',
  qRow: 'Q row',
  aRow: 'A row',
  zRow: 'Z row',
  spaceRow: 'Space row',
  rowN: 'Row {n}',
  loadingWhereTheLedsSit: 'Loading where the LEDs sit…',
  thisDeviceHasNoLeds: 'This device has no LEDs now.',
  mapOrder: 'LEDs of the device: click them in the order the bar fills them, drag across several to add them in that direction, click one again to take it out',
  mapPick: 'LEDs of the device: click one to add or remove it, drag to add a box of them, Shift-drag to remove',
  noneOrder: 'No LED in the order yet: the bar fills left to right until you pick some.',
  nonePicked: 'No LED chosen, so this layer shows nowhere.',
  aClickPicks: 'A click picks',
  key: 'Key',
  row: 'Row',
  column: 'Column',
  undo: 'Undo',
  takeOutWhatTheLast: 'Take out what the last click added',
  reverse: 'Reverse',
  theSameLedsFillingFrom: 'The same LEDs, filling from the other end',
  ledOrder: 'LED order',
  everyLedFromTheFirst: 'Every LED, from the first on the wire to the last',
  clear: 'Clear',
  all: 'All',
  none: 'None',
  invertPick: 'Invert',
  rows: 'Rows:',
  helpOrder: 'Click the LEDs in the order the bar fills them: a key or LED, its whole row from left to right, or a column from top to bottom (Key, Row, Column). Drag across several to add them in the direction you drag. Clicking a picked one takes it out again.',
  helpPick: 'A click adds or removes a key or LED, its whole row, or a column from top to bottom (Key, Row, Column). Drag a box to add several, Shift-drag to take them out.',
});

/**
 * "All LEDs" of a device or the ones picked on a map of them (click a dot, drag a
 * box; Shift-drag takes LEDs out), with rows for keyboards. value: null or
 * `[[first, last], …]` device LED indices. With `ordered` (a gauge's fill order)
 * the LEDs are picked in turn and numbered, and the value is `[from, to]` runs in
 * that order (backwards when from > to).
 */
export function ledFilter({ value, device, onChange, ordered = false }) {
  // Returns { control, body }: the All/Only some switch for a form row (none when
  // ordered), and the map (with its tools) to show across the whole form below it.
  const zones = Array.isArray(device?.zones) ? device.zones : [];
  const n = zones.reduce((sum, z) => sum + num(z.led_count), 0);
  const names = zones.flatMap((z) => Array.from({ length: num(z.led_count) }, (_, i) => (Array.isArray(z.led_names) && z.led_names[i]) || `${zoneName(z.name) || 'LED'} ${i + 1}`));
  // Ordered: the LEDs picked, in the order they were picked, and how many each pick added (Undo).
  let seq = ordered ? runsToSeq(value, n) : null;
  const history = [];
  let cur = ordered ? new Set(seq) : Array.isArray(value) ? rangesToSet(value, n) : null;
  // What a click picks: one key or LED, its whole row, or a column through it.
  let pickMode = ['key', 'row', 'col'].includes(storage.get('leds.pick', 'key')) ? storage.get('leds.pick', 'key') : 'key';
  const body = h('div', { class: 'stack' });
  const emit = () => onChange(ordered ? seqToRuns(seq) : cur ? setToRanges(cur) : null);
  /** Adds the LEDs `picked` (in that order) to a fill order, or takes them out when all are in it. */
  const pickInOrder = (picked, remove) => {
    if (!picked.length) return;
    if (remove || picked.every((i) => cur.has(i))) {
      const out = new Set(picked);
      seq = seq.filter((i) => !out.has(i));
      history.length = 0;
    } else {
      const add = picked.filter((i) => !cur.has(i));
      seq.push(...add);
      history.push(add.length);
    }
    cur = new Set(seq);
  };
  const seg = segmented({
    label: 'LEDs',
    options: [{ value: 'all', label: tr('allLeds') }, { value: 'some', label: tr('onlySome') }],
    value: cur ? 'some' : 'all',
    onChange: (v) => { cur = v === 'all' ? null : (cur || new Set()); emit(); render(); },
  });
  /**
   * Where each LED is drawn, in the units of `box` ([w, h]): the device's product
   * drawing when it has one LED per LED (real key and LED shapes, in mm), otherwise
   * the device-space positions from the layout. `null` until one of them is loaded.
   */
  function geometry() {
    const dr = cachedDrawing(device?.id);
    if (dr && Array.isArray(dr.leds) && dr.leds.length === n && Array.isArray(dr.size_mm)) {
      return {
        box: wholeMm(dr).map(Number),
        art: (Array.isArray(dr.paths) ? dr.paths : []).filter((pa) => pa && typeof pa.d === 'string' && (pa.role === 'body' || pa.role === 'detail') && num(pa.lod, 1) <= 2),
        leds: dr.leds.map((l) => ({ x: num(l.x), y: num(l.y), w: Math.max(1, num(l.w, 4)), h: Math.max(1, num(l.h, 4)), key: l.shape === 'key' })),
      };
    }
    const lay = store.layout;
    const d = Array.isArray(lay?.devices) ? lay.devices.find((x) => x.id === device?.id) : null;
    if (!d || !Array.isArray(lay.leds)) return null;
    const pts = lay.leds.slice(num(d.led_start), num(d.led_start) + num(d.led_count));
    if (pts.length !== n) return null;
    // Device space is a unit square stretched over the device: keep its proportions.
    const mm = dr && Array.isArray(dr.size_mm) ? wholeMm(dr) : null;
    const aspect = mm && mm[1] > 0 ? clamp(mm[0] / mm[1], 0.2, 5) : 2;
    const box = [100 * aspect, 100];
    return { box, art: [], leds: pts.map((l) => ({ x: num(l[4]) * box[0], y: num(l[5]) * box[1], w: 0, h: 0, key: false })) };
  }
  /** Rows of keys by height (keyboards), top to bottom; keys between rows (a tall numpad key) are left out. */
  function rows(leds) {
    const tall = leds.filter((l) => l.key).map((l) => l.h).sort((a, b) => a - b);
    const step = tall.length ? tall[Math.floor(tall.length / 2)] * 0.45 : 4;
    const order = leds.map((l, i) => [l.y, i]).sort((a, b) => a[0] - b[0]);
    const out = [];
    let lastY = -Infinity;
    for (const [y, i] of order) {
      if (y - lastY > step) out.push([]);
      out[out.length - 1].push(i);
      lastY = y;
    }
    return out.filter((r) => r.length >= 3).map((r) => r.sort((a, b) => leds[a].x - leds[b].x));
  }
  /** A row's name from the keys in it ("Numbers", "Q row"), or its number. */
  function rowName(row, q) {
    const has = (name) => row.some((i) => names[i] === name);
    if (has('F1') || has('Esc')) return tr('fKeys');
    if (has('1') && has('2')) return tr('numbers');
    if (has('Q') && has('W')) return tr('qRow');
    if (has('A') && has('S')) return tr('aRow');
    if ((has('Z') || has('Y')) && has('X')) return tr('zRow');
    if (has('Space')) return tr('spaceRow');
    return tr('rowN', { n: q + 1 });
  }
  function render() {
    fill(body);
    if (!cur) return;
    const g = geometry();
    if (!g || !n) {
      body.append(h('p', { class: 'help' }, n ? tr('loadingWhereTheLedsSit') : tr('thisDeviceHasNoLeds')));
      if (n && !g) Promise.all([getDrawing(device.id), loadLayout()]).then(() => render()).catch(() => {});
      return;
    }
    const [W, H] = g.box;
    const pad = Math.max(W, H) * 0.02;
    // Dots (no shape of their own) are sized from the closest LEDs, so dense strips stay readable.
    let gap = Infinity;
    for (let i = 0; i < g.leds.length && i < 400; i++) for (let j = i + 1; j < g.leds.length && j < 400; j++) {
      gap = Math.min(gap, Math.hypot(g.leds[i].x - g.leds[j].x, g.leds[i].y - g.leds[j].y) || Infinity);
    }
    const dotR = clamp((Number.isFinite(gap) ? gap : Math.max(W, H) / 20) * 0.38, Math.max(W, H) / 300, Math.max(W, H) / 40);
    const svg = document.createElementNS(SVGNS, 'svg');
    svg.setAttribute('viewBox', `${-pad} ${-pad} ${W + 2 * pad} ${H + 2 * pad}`);
    svg.setAttribute('class', 'led-map');
    svg.setAttribute('role', 'group');
    svg.setAttribute('aria-label', ordered
      ? tr('mapOrder')
      : tr('mapPick'));
    const el = (tag, attrs) => {
      const e = document.createElementNS(SVGNS, tag);
      for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, typeof v === 'number' ? v.toFixed(2) : v);
      return e;
    };
    for (const pa of g.art) svg.append(el('path', { d: pa.d, class: pa.role === 'body' ? 'art-body' : 'art-detail' }));
    const shapes = g.leds.map((l, i) => {
      const sh = l.key
        ? el('rect', { x: l.x - l.w / 2, y: l.y - l.h / 2, width: l.w, height: l.h, rx: Math.min(l.w, l.h) * 0.14, class: 'led key' })
        : el('circle', { cx: l.x, cy: l.y, r: Math.max(l.w ? Math.max(l.w, l.h) / 2 : 0, dotR), class: 'led' });
      const t = document.createElementNS(SVGNS, 'title');
      t.textContent = `${names[i]} (LED ${i + 1})`;
      sh.append(t);
      svg.append(sh);
      return sh;
    });
    // Ordered: each picked LED shows its place in the order.
    const labels = ordered
      ? g.leds.map((l) => {
        const t = el('text', { x: l.x, y: l.y, class: 'led-num', 'font-size': l.key ? Math.min(l.w, l.h) * 0.42 : dotR * 1.25 });
        svg.append(t);
        return t;
      })
      : [];
    const box = el('rect', { class: 'led-box', x: 0, y: 0, width: 0, height: 0 });
    box.style.display = 'none';
    svg.append(box);
    const count = h('span', { class: 'help' });
    const none = h('p', { class: 'help warn-text' }, ordered ? tr('noneOrder') : tr('nonePicked'));
    const paint = () => {
      shapes.forEach((c, i) => c.classList.toggle('on', cur.has(i)));
      if (ordered) {
        const place = new Map(seq.map((i, k) => [i, k + 1]));
        labels.forEach((t, i) => { t.textContent = place.has(i) ? String(place.get(i)) : ''; });
      }
      count.textContent = ordered ? tr('inOrder', { k: seq.length, n }) : tr('picked', { k: cur.size, n });
      none.hidden = cur.size > 0;
    };
    // Pointer to drawing units, whatever the letterboxing.
    const toSvg = (ev) => {
      const m = svg.getScreenCTM();
      if (!m) return [0, 0];
      const pt = new DOMPoint(ev.clientX, ev.clientY).matrixTransform(m.inverse());
      return [pt.x, pt.y];
    };
    const inside = (l, [x, y], grow = 0) => (l.key
      ? Math.abs(x - l.x) <= l.w / 2 + grow && Math.abs(y - l.y) <= l.h / 2 + grow
      : Math.hypot(x - l.x, y - l.y) <= Math.max(l.w ? Math.max(l.w, l.h) / 2 : 0, dotR) + grow);
    const halfW = (l) => (l.key ? l.w / 2 : Math.max(l.w ? Math.max(l.w, l.h) / 2 : 0, dotR));
    const halfH = (l) => (l.key ? l.h / 2 : Math.max(l.w ? Math.max(l.w, l.h) / 2 : 0, dotR));
    const keyHs = g.leds.filter((l) => l.key).map((l) => l.h).sort((a, b) => a - b);
    const keyWs = g.leds.filter((l) => l.key).map((l) => l.w).sort((a, b) => a - b);
    const unitH = keyHs.length ? keyHs[Math.floor(keyHs.length / 2)] : dotR * 2;
    const unitW = keyWs.length ? keyWs[Math.floor(keyWs.length / 2)] : dotR * 2;
    /** The LEDs at about the same height, top to bottom (a key's row; a tall key is its own). */
    const heights = (() => {
      const order = g.leds.map((l, i) => [l.y, i]).sort((a, b) => a[0] - b[0]);
      const out = [];
      let lastY = -Infinity;
      for (const [y, i] of order) {
        if (y - lastY > unitH * 0.45) out.push([]);
        out[out.length - 1].push(i);
        lastY = y;
      }
      return out;
    })();
    /** A horizontal line through LED i: every LED it crosses (tall keys too). */
    const rowThrough = (i) => g.leds.map((l, j) => [l, j]).filter(([l]) => Math.abs(l.y - g.leds[i].y) <= halfH(l) + 0.01).map(([, j]) => j);
    /** A vertical line at x: in each row the LED nearest to it, if it is close (staggered rows get one key each). */
    const columnAt = (x) => {
      const out = [];
      for (const row of heights) {
        let best = -1, bestD = Infinity;
        for (const j of row) {
          const d = Math.max(0, Math.abs(g.leds[j].x - x) - halfW(g.leds[j]));
          if (d < bestD) { bestD = d; best = j; }
        }
        if (best >= 0 && bestD <= Math.max(unitW / 2, dotR * 1.5)) out.push(best);
      }
      return out;
    };
    let hoverKey = '';
    svg.addEventListener('pointermove', (e) => {
      if (e.buttons) return;
      const p = toSvg(e);
      let i = g.leds.findIndex((l) => inside(l, p));
      if (i < 0) {
        const scale = (svg.getScreenCTM()?.a) || 1;
        let bestD = Infinity;
        g.leds.forEach((l, j) => { const d = Math.hypot(l.x - p[0], l.y - p[1]); if (d < bestD) { bestD = d; i = j; } });
        if (!(i >= 0 && inside(g.leds[i], p, 8 / scale))) i = -1;
      }
      const group = i < 0 ? [] : pickMode === 'row' ? rowThrough(i) : pickMode === 'col' ? columnAt(p[0]) : [i];
      const key = group.join(',');
      if (key === hoverKey) return;
      hoverKey = key;
      const set = new Set(group);
      shapes.forEach((sh, j) => sh.classList.toggle('hot', set.has(j)));
    });
    svg.addEventListener('pointerleave', () => { hoverKey = ''; shapes.forEach((sh) => sh.classList.remove('hot')); });
    svg.addEventListener('pointerdown', (e) => {
      if (e.button !== 0) return;
      e.preventDefault();
      const start = toSvg(e);
      let now = start;
      const remove = e.shiftKey;
      svg.setPointerCapture(e.pointerId);
      const move = (ev) => {
        now = toSvg(ev);
        box.style.display = '';
        box.setAttribute('x', Math.min(start[0], now[0]));
        box.setAttribute('y', Math.min(start[1], now[1]));
        box.setAttribute('width', Math.abs(now[0] - start[0]));
        box.setAttribute('height', Math.abs(now[1] - start[1]));
      };
      const up = () => {
        svg.removeEventListener('pointermove', move);
        svg.removeEventListener('pointerup', up);
        svg.removeEventListener('pointercancel', up);
        box.style.display = 'none';
        const scale = (svg.getScreenCTM()?.a) || 1;
        const dragged = Math.hypot(now[0] - start[0], now[1] - start[1]) * scale > 6;
        if (dragged && ordered) {
          // Across several: in the direction of the drag.
          const [x0, x1] = [Math.min(start[0], now[0]), Math.max(start[0], now[0])];
          const [y0, y1] = [Math.min(start[1], now[1]), Math.max(start[1], now[1])];
          const [dx, dy] = [now[0] - start[0], now[1] - start[1]];
          const along = Math.abs(dx) >= Math.abs(dy) ? (l) => l.x * Math.sign(dx || 1) : (l) => l.y * Math.sign(dy || 1);
          const picked = g.leds.map((l, i) => [l, i]).filter(([l]) => l.x >= x0 && l.x <= x1 && l.y >= y0 && l.y <= y1)
            .sort((a, b) => along(a[0]) - along(b[0])).map(([, i]) => i);
          pickInOrder(picked, remove);
        } else if (dragged) {
          // A box: every LED whose centre it covers.
          const [x0, x1] = [Math.min(start[0], now[0]), Math.max(start[0], now[0])];
          const [y0, y1] = [Math.min(start[1], now[1]), Math.max(start[1], now[1])];
          g.leds.forEach((l, i) => { if (l.x >= x0 && l.x <= x1 && l.y >= y0 && l.y <= y1) { if (remove) cur.delete(i); else cur.add(i); } });
        } else {
          // A click: the key under the pointer, or the nearest LED within reach.
          let best = g.leds.findIndex((l) => inside(l, start));
          if (best < 0) {
            let bestD = Infinity;
            g.leds.forEach((l, i) => { const d = Math.hypot(l.x - start[0], l.y - start[1]); if (d < bestD) { bestD = d; best = i; } });
            if (!(best >= 0 && inside(g.leds[best], start, 8 / scale))) best = -1;
          }
          if (best >= 0) {
            const group = pickMode === 'row' ? rowThrough(best).sort((a, b) => g.leds[a].x - g.leds[b].x) : pickMode === 'col' ? columnAt(start[0]) : [best];
            if (ordered) pickInOrder(group, remove);
            else {
              const all = group.every((i) => cur.has(i));
              for (const i of group) { if (all) cur.delete(i); else cur.add(i); }
            }
          }
        }
        paint();
        emit();
      };
      svg.addEventListener('pointermove', move);
      svg.addEventListener('pointerup', up);
      svg.addEventListener('pointercancel', up);
    });
    const modeSeg = segmented({
      label: tr('aClickPicks'), value: pickMode, cls: 'sm',
      options: [{ value: 'key', label: g.leds.some((l) => l.key) ? tr('key') : 'LED' }, { value: 'row', label: tr('row'), icon: 'row-h' }, { value: 'col', label: tr('column'), icon: 'row-v' }],
      onChange: (v) => { pickMode = v; storage.set('leds.pick', v); hoverKey = ''; shapes.forEach((sh) => sh.classList.remove('hot')); },
    });
    const setSeq = (next) => { seq = next; history.length = 0; cur = new Set(seq); paint(); emit(); };
    const tools = ordered ? [
      modeSeg,
      btn(tr('undo'), () => { const k = history.pop(); if (k) { seq.splice(seq.length - k, k); cur = new Set(seq); paint(); emit(); } }, { sm: true, ghost: true, title: tr('takeOutWhatTheLast') }),
      btn(tr('reverse'), () => setSeq([...seq].reverse()), { sm: true, ghost: true, title: tr('theSameLedsFillingFrom') }),
      btn(tr('ledOrder'), () => setSeq(g.leds.map((_, i) => i)), { sm: true, ghost: true, title: tr('everyLedFromTheFirst') }),
      btn(tr('clear'), () => setSeq([]), { sm: true, ghost: true }),
    ] : [
      modeSeg,
      btn(tr('all'), () => { cur = new Set(g.leds.map((_, i) => i)); paint(); emit(); }, { sm: true, ghost: true }),
      btn(tr('none'), () => { cur = new Set(); paint(); emit(); }, { sm: true, ghost: true }),
      btn(tr('invertPick'), () => { cur = new Set(g.leds.map((_, i) => i).filter((i) => !cur.has(i))); paint(); emit(); }, { sm: true, ghost: true }),
    ];
    const rowBtns = [];
    if (device?.info?.kind === 'keyboard' || zones.some((z) => z.layout?.type === 'matrix')) {
      const list = rows(g.leds);
      if (list.length > 1 && list.length <= 12) {
        list.forEach((idx, q) => {
          const label = rowName(idx, q);
          const b = btn(label, () => {
            if (ordered) pickInOrder(idx, false);
            else {
              const all = idx.every((i) => cur.has(i));
              for (const i of idx) { if (all) cur.delete(i); else cur.add(i); }
            }
            paint();
            emit();
          }, { sm: true, title: tr('keys', { n: idx.length, list: `${idx.slice(0, 5).map((i) => names[i]).join(', ')}${idx.length > 5 ? ', …' : ''}` }) });
          rowBtns.push(b);
        });
      }
    }
    append(body, [h('div', { class: 'led-map-wrap' }, svg),
      h('div', { class: 'inline wrap led-tools' }, ...tools, count),
      rowBtns.length ? h('div', { class: 'inline wrap led-rows' }, h('span', { class: 'help' }, tr('rows')), rowBtns) : null,
      h('p', { class: 'help' }, ordered
        ? tr('helpOrder')
        : tr('helpPick')),
      none]);
    paint();
  }
  render();
  return { control: ordered ? null : seg, body };
}
