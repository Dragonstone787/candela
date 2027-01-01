// The fan-curve editor (SVG), shared by channels and shared curves.

import { clamp, num, r2, uid } from '../lib/util.js';
import { fieldNum, fmtNum, fmtPct } from '../lib/format.js';
import { formatNumber, messages } from '../lib/i18n.js';
import { curveFn } from '../lib/curve.js';
import { CURVE_LIMITS } from '../lib/fans.js';
import { fill, h, iconBtn, leaveField, svg } from '../core.js';
import { numberInput } from '../ui.js';

/** The editor's words, in one place for translations. */
const tr = messages('cooling.curve', {
  axis: 'Temperature, °C',
  chart: 'Fan curve: temperature against speed',
  pumpMinimum: 'pump minimum {speed}',
  stopsBelow: 'fan stops below {speed}',
  minimum: 'minimum {speed}',
  point: 'Point',
  pointNumber: 'Point {number}',
  temperatureOf: 'Temperature of the selected point',
  inputOf: 'Input of the selected point, in {unit}',
  speedOf: 'Speed of the selected point',
  add: 'Add a point',
  remove: 'Remove the selected point',
});

/* ─── The curve editor ─── */

/**
 * An SVG fan-curve editor. points: [[°C, %]], edited as a draft (onChange gets
 * every change). live() returns {temp, duty, rpm} for the operating point.
 * `tall`: the chart grows with its width (Cooling's detail, where the curve is
 * the page's main thing), up to 440 px high. `readOnly`: the curve and its live
 * point only, nothing to edit (a preset's curve).
 * `speed`: speeds in rpm instead of percent, for one fan whose speed at each duty
 * was measured: how a duty reads (`rpm`), and which one a speed needs (`duty`).
 * The points stay in percent. `limits.stops_below`: the duty that fan stops under.
 */
export function curveEditor({ points, smooth = true, range = [20, 100], limits = {}, kind = 'fan', live = () => null, onChange, axis = tr('axis'), unit = '°C', tall = false, readOnly = false, speed = null }) {
  const fanAxisTitle = () => axis;
  let pts = (Array.isArray(points) ? points : []).map((p) => [num(p[0]), num(p[1])]).sort((a, b) => a[0] - b[0]);
  if (pts.length < 2) pts = [[30, 30], [80, 100]];
  let sel = -1;
  let isSmooth = smooth;
  const hist = [];
  const fut = [];
  const [X0, X1] = range;
  const el = h('div', { class: ['curve', tall && 'tall', readOnly && 'read-only'] });
  const svgEl = svg('svg', { class: 'curve-svg', role: readOnly ? 'img' : 'group', 'aria-label': tr('chart') });
  el.append(svgEl);
  let W = 600, H = 260;
  const M = { l: 44, r: 16, t: 14, b: 42 };
  const X = (t) => M.l + ((t - X0) / (X1 - X0)) * (W - M.l - M.r);
  const Y = (d) => M.t + (1 - d / 100) * (H - M.t - M.b);
  const T = (px) => X0 + ((px - M.l) / (W - M.l - M.r)) * (X1 - X0);
  const D = (py) => (1 - (py - M.t) / (H - M.t - M.b)) * 100;
  const pid = uid('hatch');
  const gGrid = svg('g', { class: 'c-grid' });
  const gBand = svg('g', { class: 'c-band' });
  const area = svg('path', { class: 'c-area' });
  const line = svg('path', { class: 'c-line' });
  const gLive = svg('g', { class: 'c-live' });
  const gPts = svg('g', { class: 'c-points' });
  svgEl.append(svg('defs', {}, svg('pattern', { id: pid, width: 6, height: 6, patternUnits: 'userSpaceOnUse', patternTransform: 'rotate(45)' }, svg('line', { x1: 0, y1: 0, x2: 0, y2: 6, class: 'c-hatch' }))), gGrid, gBand, area, line, gLive, gPts);

  const floorPct = kind === 'pump' ? num(limits.floor, num(limits.min_duty, 0)) : Math.max(num(limits.min_duty, 0), num(limits.stops_below, 0));
  /** A duty in words: "45 %" or "950 rpm". */
  const speedText = (d, digits = 0) => (speed ? `${speed.rpm(d)} rpm` : fmtPct(d, digits));
  const bandText = () => (floorPct > 0 ? tr(kind === 'pump' ? 'pumpMinimum' : limits.can_stop ? 'stopsBelow' : 'minimum', { speed: speedText(floorPct, 1) }) : '');

  function snapshot() { hist.push(pts.map((p) => [...p])); if (hist.length > 60) hist.shift(); fut.length = 0; }
  function emitChange() { onChange?.(pts.map((p) => [...p])); }

  function drawStatic() {
    fill(gGrid);
    // About ten grid lines, at round values, whatever the input's unit.
    const span = X1 - X0;
    const gridStep = [10, 20, 25, 50, 100, 200, 250, 500, 1000, 2500, 5000].find((s) => span / s <= 12) || 10000;
    for (let t = Math.ceil(X0 / gridStep) * gridStep; t <= X1; t += gridStep) {
      gGrid.append(svg('line', { x1: r2(X(t)), x2: r2(X(t)), y1: M.t, y2: H - M.b }));
      gGrid.append(svg('text', { x: r2(X(t)), y: H - M.b + 18, 'text-anchor': 'middle', class: 'c-axis' }, String(t)));
    }
    for (let d = 0; d <= 100; d += 25) {
      gGrid.append(svg('line', { x1: M.l, x2: W - M.r, y1: r2(Y(d)), y2: r2(Y(d)) }));
      gGrid.append(svg('text', { x: M.l - 8, y: r2(Y(d) + 4), 'text-anchor': 'end', class: 'c-axis' }, speed ? String(speed.rpm(d)) : fmtPct(d)));
    }
    gGrid.append(svg('text', { x: r2((M.l + W - M.r) / 2), y: H - 4, 'text-anchor': 'middle', class: 'c-axis c-title' }, fanAxisTitle()));
    fill(gBand);
    if (floorPct > 0) {
      gBand.append(svg('rect', { x: M.l, y: r2(Y(floorPct)), width: r2(W - M.l - M.r), height: r2(Y(0) - Y(floorPct)), fill: `url(#${pid})`, class: 'c-band-rect' }));
      gBand.append(svg('text', { x: M.l + 8, y: r2(Y(floorPct) - 6), class: 'c-band-text' }, bandText()));
    }
  }

  function drawCurve() {
    const f = curveFn(pts, isSmooth);
    let d = '';
    for (let px = M.l; px <= W - M.r; px += 2) d += `${px === M.l ? 'M' : 'L'}${r2(px)} ${r2(Y(clamp(f(T(px)), 0, 100)))}`;
    line.setAttribute('d', d);
    area.setAttribute('d', `${d}L${r2(W - M.r)} ${r2(Y(0))}L${M.l} ${r2(Y(0))}Z`);
    fill(gPts);
    pts.forEach((p, i) => {
      if (readOnly) {
        gPts.append(svg('g', { class: 'c-pt' }, svg('circle', { class: 'c-dot', cx: r2(X(p[0])), cy: r2(Y(p[1])), r: 4 })));
        return;
      }
      const g = svg('g', {
        class: ['c-pt', i === sel && 'sel'].filter(Boolean).join(' '), tabindex: '0', role: 'slider',
        'aria-label': tr('pointNumber', { number: i + 1 }), 'aria-valuemin': '0', 'aria-valuemax': '100', 'aria-valuenow': String(Math.round(p[1])),
        'aria-valuetext': `${fmtNum(p[0], 1)} ${unit}, ${speedText(p[1], 1)}`, dataset: { i: String(i) },
      }, svg('circle', { class: 'c-hit', cx: r2(X(p[0])), cy: r2(Y(p[1])), r: 12 }), svg('circle', { class: 'c-dot', cx: r2(X(p[0])), cy: r2(Y(p[1])), r: 5 }));
      gPts.append(g);
    });
    updateFields();
    drawLive();
  }

  function drawLive() {
    fill(gLive);
    const st = live();
    if (!st || typeof st.temp !== 'number') return;
    const t = clamp(st.temp, X0, X1);
    const f = curveFn(pts, isSmooth);
    const target = clamp(f(st.temp), 0, 100);
    const duty = typeof st.duty === 'number' ? st.duty : target;
    gLive.append(svg('line', { class: 'c-now', x1: r2(X(t)), x2: r2(X(t)), y1: M.t, y2: H - M.b }));
    gLive.append(svg('circle', { class: 'c-op', cx: r2(X(t)), cy: r2(Y(duty)), r: 6 }));
    const text = `${Math.round(st.temp)} ${unit} → ${fmtPct(duty)}${typeof st.rpm === 'number' ? ` · ${formatNumber(Math.round(st.rpm))} rpm` : ''}`;
    const tw = text.length * 6.4 + 14, th = 20;
    // The first spot beside the operating point that covers no curve point and stays in the chart.
    const ox = X(t), oy = Y(duty);
    const spots = [[ox + 10, oy - 30], [ox + 10, oy + 10], [ox - 10 - tw, oy - 30], [ox - 10 - tw, oy + 10], [ox + 10, oy - 56], [ox - 10 - tw, oy - 56]];
    const inside = ([x, y]) => x >= M.l + 2 && x + tw <= W - M.r - 2 && y >= M.t && y + th <= H - M.b;
    const clear = ([x, y]) => !pts.some((q) => { const px = X(q[0]), py = Y(q[1]); return px > x - 9 && px < x + tw + 9 && py > y - 9 && py < y + th + 9; });
    let [lx, ly] = spots.find((sp) => inside(sp) && clear(sp)) || spots.find(inside) || spots[0];
    lx = clamp(lx, M.l + 2, Math.max(M.l + 2, W - M.r - tw - 2));
    ly = clamp(ly, M.t, H - M.b - th);
    gLive.append(svg('rect', { class: 'c-chip', x: r2(lx), y: r2(ly), width: r2(tw), height: 20, rx: 4 }), svg('text', { class: 'c-chip-text', x: r2(lx + 7), y: r2(ly + 14) }, text));
  }

  // Point fields under the chart
  const tIn = numberInput({ value: '', step: 1, label: unit === '°C' ? tr('temperatureOf') : tr('inputOf', { unit }), onChange: (v) => setSel([v, null]), width: '72px' });
  const dIn = numberInput({ value: '', step: speed ? 10 : 1, min: 0, max: speed ? speed.rpm(100) : 100, label: tr('speedOf'), onChange: (v) => { setSel([null, speed ? speed.duty(v) : v]); updateFields(true); }, width: '72px' });
  const addBtn = iconBtn('plus', tr('add'), () => addPoint());
  const delBtn = iconBtn('trash', tr('remove'), () => removePoint(sel));
  // In groups that stay whole where the line wraps (a phone): the buttons beside the speed.
  const fieldsRow = h('div', { class: 'curve-fields' }, h('span', { class: 'lab' }, tr('point')),
    h('span', { class: 'curve-field-group' }, tIn, h('span', { class: 'unit' }, unit)),
    h('span', { class: 'curve-field-group' }, dIn, h('span', { class: 'unit' }, speed ? 'rpm' : '%'), addBtn, delBtn));
  if (!readOnly) el.append(fieldsRow);
  /** `typed`: also the speed just typed (a speed in rpm the fan can't turn at becomes one it can). */
  function updateFields(typed = false) {
    const p = pts[sel];
    tIn.disabled = dIn.disabled = !p;
    delBtn.disabled = !p || pts.length <= 2;
    addBtn.disabled = pts.length >= CURVE_LIMITS.max_points;
    if (p) {
      if (document.activeElement !== tIn) tIn.value = fieldNum(p[0], 1);
      if (document.activeElement !== dIn || (typed && speed)) dIn.value = speed ? String(speed.rpm(p[1])) : fieldNum(p[1], 1);
    } else { tIn.value = ''; dIn.value = ''; }
  }
  function limitsFor(i) {
    const lo = i > 0 ? pts[i - 1][0] + 1 : X0;
    const hi = i < pts.length - 1 ? pts[i + 1][0] - 1 : X1;
    return [lo, hi];
  }
  function setSel([t, d]) {
    if (sel < 0) return;
    snapshot();
    const [lo, hi] = limitsFor(sel);
    if (t != null) pts[sel][0] = clamp(t, lo, hi);
    if (d != null) pts[sel][1] = clamp(d, 0, 100);
    drawCurve();
    emitChange();
  }
  function addPoint(at = null) {
    if (pts.length >= CURVE_LIMITS.max_points) return;
    snapshot();
    let p = at;
    if (!p) {
      // Between the selected point and the next one (or the widest gap).
      let i = sel >= 0 && sel < pts.length - 1 ? sel : 0;
      if (sel < 0) { let best = 0; for (let k = 0; k < pts.length - 1; k++) if (pts[k + 1][0] - pts[k][0] > best) { best = pts[k + 1][0] - pts[k][0]; i = k; } }
      const t = (pts[i][0] + (pts[i + 1]?.[0] ?? X1)) / 2;
      p = [Math.round(t), Math.round(curveFn(pts, isSmooth)(t))];
    }
    pts.push(p);
    pts.sort((a, b) => a[0] - b[0]);
    sel = pts.indexOf(p);
    drawCurve();
    emitChange();
    gPts.querySelector(`[data-i="${sel}"]`)?.focus();
  }
  function removePoint(i) {
    if (i < 0 || pts.length <= 2) return;
    snapshot();
    pts.splice(i, 1);
    sel = Math.min(i, pts.length - 1);
    drawCurve();
    emitChange();
  }

  // Dragging points; double-click adds one; dragging far off the chart removes it.
  svgEl.addEventListener('pointerdown', (e) => {
    const g = e.target.closest('.c-pt');
    if (!g || readOnly) return;
    e.preventDefault();
    const i = Number(g.dataset.i);
    leaveField();
    sel = i;
    snapshot();
    const rect = svgEl.getBoundingClientRect();
    const sx = W / rect.width, sy = H / rect.height;
    let off = false;
    const move = (ev) => {
      const px = (ev.clientX - rect.left) * sx, py = (ev.clientY - rect.top) * sy;
      off = px < M.l - 30 || px > W - M.r + 30 || py < M.t - 30 || py > H - M.b + 30;
      const step = ev.altKey ? 0.1 : 1;
      const [lo, hi] = limitsFor(sel);
      pts[sel] = [clamp(Math.round(T(px) / step) * step, lo, hi), clamp(Math.round(D(py) / step) * step, 0, 100)];
      drawCurve();
      el.classList.toggle('removing', off && pts.length > 2);
    };
    const up = () => {
      el.classList.remove('removing');
      // The snapshot taken when the drag began brings the point back on Ctrl+Z.
      if (off && pts.length > 2) { pts.splice(sel, 1); sel = -1; drawCurve(); }
      emitChange();
      gPts.querySelector(`[data-i="${sel}"]`)?.focus();
    };
    /** A cancelled drag (Escape, or the browser took the pointer): the points as they were. */
    const cancel = () => {
      el.classList.remove('removing');
      const before = hist.pop();
      if (before) pts = before;
      sel = Math.min(i, pts.length - 1);
      drawCurve();
      gPts.querySelector(`[data-i="${sel}"]`)?.focus();
    };
    // The group is redrawn while dragging; listen on the svg instead.
    svgEl.setPointerCapture(e.pointerId);
    svgEl.addEventListener('pointermove', move);
    const end = (done) => {
      svgEl.removeEventListener('pointermove', move);
      svgEl.removeEventListener('pointerup', onUp);
      svgEl.removeEventListener('pointercancel', onCancel);
      window.removeEventListener('keydown', onKey, true);
      done();
    };
    const onUp = () => end(up);
    const onCancel = () => end(cancel);
    const onKey = (ev) => {
      if (ev.key !== 'Escape') return;
      ev.preventDefault();
      ev.stopPropagation();
      if (svgEl.hasPointerCapture(e.pointerId)) svgEl.releasePointerCapture(e.pointerId);
      end(cancel);
    };
    svgEl.addEventListener('pointerup', onUp);
    svgEl.addEventListener('pointercancel', onCancel);
    window.addEventListener('keydown', onKey, true);
    drawCurve();
  });
  svgEl.addEventListener('dblclick', (e) => {
    if (readOnly || e.target.closest('.c-pt')) return;
    const rect = svgEl.getBoundingClientRect();
    const px = (e.clientX - rect.left) * (W / rect.width), py = (e.clientY - rect.top) * (H / rect.height);
    if (px < M.l || px > W - M.r || py < M.t || py > H - M.b) return;
    addPoint([Math.round(T(px)), Math.round(clamp(D(py), 0, 100))]);
  });
  svgEl.addEventListener('focusin', (e) => {
    const g = e.target.closest('.c-pt');
    if (g && Number(g.dataset.i) !== sel) { sel = Number(g.dataset.i); for (const x of gPts.children) x.classList.toggle('sel', x === g); updateFields(); }
  });
  svgEl.addEventListener('keydown', (e) => {
    const g = e.target.closest('.c-pt');
    if (!g || readOnly) return;
    const i = Number(g.dataset.i);
    const step = e.shiftKey ? 5 : 1;
    let dt = 0, dd = 0;
    if (e.key === 'ArrowLeft') dt = -step;
    else if (e.key === 'ArrowRight') dt = step;
    else if (e.key === 'ArrowUp') dd = step;
    else if (e.key === 'ArrowDown') dd = -step;
    else if (e.key === '+' || e.key === '=') { e.preventDefault(); addPoint(); return; }
    else if (e.key === '-' || e.key === 'Delete' || e.key === 'Backspace') { e.preventDefault(); removePoint(i); gPts.querySelector(`[data-i="${sel}"]`)?.focus(); return; }
    else return;
    e.preventDefault();
    sel = i;
    snapshot();
    const [lo, hi] = limitsFor(i);
    pts[i] = [clamp(pts[i][0] + dt, lo, hi), clamp(pts[i][1] + dd, 0, 100)];
    drawCurve();
    emitChange();
    gPts.querySelector(`[data-i="${i}"]`)?.focus();
  });
  el.addEventListener('keydown', (e) => {
    // In a number field Ctrl+Z undoes the typing, not a point move.
    if (readOnly || !(e.ctrlKey || e.metaKey) || e.key.toLowerCase() !== 'z' || e.target instanceof HTMLInputElement) return;
    e.preventDefault();
    if (e.shiftKey) { const n = fut.pop(); if (!n) return; hist.push(pts); pts = n; }
    else { const p = hist.pop(); if (!p) return; fut.push(pts); pts = p; }
    sel = Math.min(sel, pts.length - 1);
    drawCurve();
    emitChange();
  });

  const ro = new ResizeObserver((entries) => {
    const w = Math.round(entries[0].contentRect.width);
    if (!w) return;
    W = Math.max(320, w);
    // Tall: about 0.4 of the width, so a wide detail gets a chart worth reading.
    H = innerWidth < 600 ? (tall ? 240 : 200) : tall ? Math.round(clamp(W * 0.4, 260, 440)) : 260;
    svgEl.setAttribute('viewBox', `0 0 ${W} ${H}`);
    svgEl.style.height = `${H}px`;
    drawStatic();
    drawCurve();
  });
  ro.observe(el);
  return {
    el,
    get points() { return pts.map((p) => [...p]); },
    set(points) { snapshot(); pts = points.map((p) => [num(p[0]), num(p[1])]).sort((a, b) => a[0] - b[0]); sel = -1; drawCurve(); emitChange(); },
    setSmooth(v) { isSmooth = v; drawCurve(); },
    redrawLive: drawLive,
    destroy() { ro.disconnect(); },
  };
}
