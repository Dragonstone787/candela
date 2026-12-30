// A small curve editor for a binding: the signal's value across, what the
// parameter gets up. Its points are dragged, added and removed like the fan
// curves' points, and it is drawn with the same classes, so it looks the same.

import { clamp, num, r2 } from '../lib/util.js';
import { fieldNum, fmtNum } from '../lib/format.js';
import { curveAt, MAX_CURVE_POINTS } from '../lib/bindings.js';
import { fill, h, iconBtn, leaveField, svg } from '../core.js';
import { numberInput } from '../ui.js';
import { messages } from '../lib/i18n.js';

const tr = messages('lighting.binding-curve', {
  inputIn: 'Input of the selected point, in {unit}',
  input: 'Input of the selected point',
  outputShare: '{label} at the selected point, 0 to 1',
  output: '{label} at the selected point',
  pointGives: '{input} gives {output}',
  gives: 'gives',
  value: 'Value',
  curve: 'Curve: the signal across, {label} up',
  pointN: 'Point {n}',
  addAPoint: 'Add a point',
  removeTheSelectedPoint: 'Remove the selected point',
  point: 'Point',
});

/** A round step near `v`: 1, 2 or 5 times a power of ten. @param {number} v */
function niceStep(v) {
  if (!(v > 0) || !Number.isFinite(v)) return 1;
  const p = 10 ** Math.floor(Math.log10(v));
  const m = v / p;
  return (m < 1.5 ? 1 : m < 3.5 ? 2 : m < 7.5 ? 5 : 10) * p;
}
/** `v` on a grid of `step`, without float noise. */
const snap = (v, step) => Number((Math.round(v / step) * step).toPrecision(6));

/**
 * The curve of a binding. points: [[input, output]], sorted by input (2 to 32; two
 * at one input make a step). y: the parameter's range, the chart's height (shown as
 * percent with `percent`). x: the range the signal usually spans, or null; the
 * chart spans that and every point. live() gives {input, output} now, or null.
 * onChange gets every change.
 */
export function bindingCurve({ points, y = [0, 1], percent = false, x = null, unit = '', live = () => null, onChange, label = tr('value') }) {
  let pts = (Array.isArray(points) ? points : []).map((p) => [num(p[0]), num(p[1])]);
  if (pts.length < 2) pts = [[0, num(y[0])], [1, num(y[1], 1)]];
  let sel = -1;
  const hist = [];
  const fut = [];
  const fmtY = (v) => (percent ? `${fmtNum(v * 100, 1)} %` : fmtNum(v, 3));
  const fmtX = (v) => `${fmtNum(v, 3)}${unit ? ` ${unit}` : ''}`;
  const el = h('div', { class: 'curve bind-curve' });
  const svgEl = svg('svg', { class: 'curve-svg', role: 'group', 'aria-label': tr('curve', { label }) });
  el.append(svgEl);
  let W = 480;
  const H = 168;
  const M = { l: 44, r: 12, t: 10, b: 26 };

  /* The chart spans the usual range of the signal and every point (with some room
     beyond them, where the curve stays flat), and the parameter's range up. */
  let X0 = 0, X1 = 1, Y0 = 0, Y1 = 1;
  function domain() {
    let lo = Math.min(...pts.map((p) => p[0])), hi = Math.max(...pts.map((p) => p[0]));
    if (Array.isArray(x) && Number.isFinite(x[0]) && Number.isFinite(x[1])) { lo = Math.min(lo, x[0], x[1]); hi = Math.max(hi, x[0], x[1]); }
    const span = hi - lo || Math.max(1, Math.abs(lo) * 0.2);
    X0 = lo - span * 0.08;
    X1 = hi + span * 0.08;
    Y0 = Math.min(num(y[0]), ...pts.map((p) => p[1]));
    Y1 = Math.max(num(y[1], 1), ...pts.map((p) => p[1]));
    if (Y1 - Y0 < 1e-9) Y1 = Y0 + 1;
  }
  domain();
  const xStep = () => niceStep((X1 - X0) / 120);
  const yStep = () => (percent ? 0.01 : niceStep((Y1 - Y0) / 100));
  const X = (v) => M.l + ((v - X0) / (X1 - X0)) * (W - M.l - M.r);
  const Y = (v) => M.t + (1 - (v - Y0) / (Y1 - Y0)) * (H - M.t - M.b);
  const T = (px) => X0 + ((px - M.l) / (W - M.l - M.r)) * (X1 - X0);
  const D = (py) => Y0 + (1 - (py - M.t) / (H - M.t - M.b)) * (Y1 - Y0);

  const gGrid = svg('g', { class: 'c-grid' });
  const area = svg('path', { class: 'c-area' });
  const line = svg('path', { class: 'c-line' });
  const gLive = svg('g', { class: 'c-live' });
  const gPts = svg('g', { class: 'c-points' });
  svgEl.append(gGrid, area, line, gLive, gPts);

  function snapshot() { hist.push(pts.map((p) => [...p])); if (hist.length > 60) hist.shift(); fut.length = 0; }
  function emitChange() { onChange?.(pts.map((p) => [...p])); }

  function drawGrid() {
    fill(gGrid);
    const sx = niceStep((X1 - X0) / 5);
    for (let t = Math.ceil(X0 / sx) * sx; t <= X1 + 1e-9; t += sx) {
      gGrid.append(svg('line', { x1: r2(X(t)), x2: r2(X(t)), y1: M.t, y2: H - M.b }),
        svg('text', { x: r2(X(t)), y: H - M.b + 17, 'text-anchor': 'middle', class: 'c-axis' }, fmtNum(t, 3)));
    }
    for (let k = 0; k <= 4; k++) {
      const v = Y0 + ((Y1 - Y0) * k) / 4;
      gGrid.append(svg('line', { x1: M.l, x2: W - M.r, y1: r2(Y(v)), y2: r2(Y(v)) }),
        svg('text', { x: M.l - 6, y: r2(Y(v) + 4), 'text-anchor': 'end', class: 'c-axis' }, percent ? `${Math.round(v * 100)}%` : fmtNum(v, 2)));
    }
  }

  function drawCurve() {
    let d = '';
    for (let px = M.l; px <= W - M.r; px += 2) d += `${px === M.l ? 'M' : 'L'}${r2(px)} ${r2(Y(clamp(curveAt(pts, T(px)), Y0, Y1)))}`;
    line.setAttribute('d', d);
    area.setAttribute('d', `${d}L${r2(W - M.r)} ${r2(Y(Y0))}L${M.l} ${r2(Y(Y0))}Z`);
    fill(gPts);
    pts.forEach((p, i) => {
      gPts.append(svg('g', {
        class: ['c-pt', i === sel && 'sel'].filter(Boolean).join(' '), tabindex: '0', role: 'slider',
        'aria-label': tr('pointN', { n: i + 1 }), 'aria-valuemin': String(Y0), 'aria-valuemax': String(Y1), 'aria-valuenow': String(p[1]),
        'aria-valuetext': tr('pointGives', { input: fmtX(p[0]), output: fmtY(p[1]) }), dataset: { i: String(i) },
      }, svg('circle', { class: 'c-hit', cx: r2(X(p[0])), cy: r2(Y(p[1])), r: 11 }), svg('circle', { class: 'c-dot', cx: r2(X(p[0])), cy: r2(Y(p[1])), r: 4.5 })));
    });
    updateFields();
    drawLive();
  }

  function drawLive() {
    fill(gLive);
    const st = live();
    if (!st || typeof st.input !== 'number') return;
    const t = clamp(st.input, X0, X1);
    const out = typeof st.output === 'number' ? clamp(st.output, Y0, Y1) : clamp(curveAt(pts, st.input), Y0, Y1);
    gLive.append(svg('line', { class: 'c-now', x1: r2(X(t)), x2: r2(X(t)), y1: M.t, y2: H - M.b }),
      svg('circle', { class: 'c-op', cx: r2(X(t)), cy: r2(Y(out)), r: 5.5 }));
  }

  function redraw() { domain(); drawGrid(); drawCurve(); }

  // The selected point's numbers, under the chart.
  const inField = numberInput({ value: '', step: 'any', label: unit ? tr('inputIn', { unit }) : tr('input'), onChange: (v) => setSel(v, null), width: '84px' });
  const outField = numberInput({ value: '', step: 'any', label: percent ? tr('outputShare', { label }) : tr('output', { label }), onChange: (v) => setSel(null, v), width: '84px' });
  const addBtn = iconBtn('plus', tr('addAPoint'), () => addPoint());
  const delBtn = iconBtn('trash', tr('removeTheSelectedPoint'), () => removePoint(sel));
  el.append(h('div', { class: 'curve-fields' }, h('span', { class: 'lab' }, tr('point')), inField, unit ? h('span', { class: 'unit' }, unit) : null,
    h('span', { class: 'to' }, tr('gives')), outField, addBtn, delBtn));
  function updateFields() {
    const p = pts[sel];
    inField.disabled = outField.disabled = !p;
    delBtn.disabled = !p || pts.length <= 2;
    addBtn.disabled = pts.length >= MAX_CURVE_POINTS;
    if (p) {
      if (document.activeElement !== inField) inField.value = fieldNum(p[0], 4);
      if (document.activeElement !== outField) outField.value = fieldNum(p[1], 4);
    } else { inField.value = ''; outField.value = ''; }
  }
  /** Where point i may go across: between its neighbours (at one of them makes a step). */
  const limitsFor = (i) => [i > 0 ? pts[i - 1][0] : -Infinity, i < pts.length - 1 ? pts[i + 1][0] : Infinity];
  function setSel(vx, vy) {
    if (sel < 0) return;
    snapshot();
    const [lo, hi] = limitsFor(sel);
    if (vx != null) pts[sel][0] = clamp(vx, lo, hi);
    if (vy != null) pts[sel][1] = vy;
    redraw();
    emitChange();
  }
  function addPoint(at = null) {
    if (pts.length >= MAX_CURVE_POINTS) return;
    snapshot();
    let p = at;
    if (!p) {
      // Halfway between the selected point and the next one, or across the widest gap.
      let i = sel >= 0 && sel < pts.length - 1 ? sel : 0;
      if (sel < 0 || sel >= pts.length - 1) {
        let best = -1;
        for (let k = 0; k < pts.length - 1; k++) if (pts[k + 1][0] - pts[k][0] > best) { best = pts[k + 1][0] - pts[k][0]; i = k; }
      }
      const t = (pts[i][0] + pts[i + 1][0]) / 2;
      p = [snap(t, xStep()), snap(curveAt(pts, t), yStep())];
    }
    let at2 = pts.findIndex((q) => q[0] > p[0]);
    if (at2 < 0) at2 = pts.length;
    pts.splice(at2, 0, p);
    sel = at2;
    redraw();
    emitChange();
    focusSel();
  }
  function removePoint(i) {
    if (i < 0 || pts.length <= 2) return;
    snapshot();
    pts.splice(i, 1);
    sel = Math.min(i, pts.length - 1);
    redraw();
    emitChange();
  }
  const focusSel = () => gPts.querySelector(`[data-i="${sel}"]`)?.focus();

  // Dragging points; double-click adds one; dragging one far off the chart removes it.
  svgEl.addEventListener('pointerdown', (e) => {
    const g = e.target.closest('.c-pt');
    if (!g || e.button !== 0) return;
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
      const fine = ev.altKey ? 10 : 1;
      const [lo, hi] = limitsFor(sel);
      pts[sel] = [clamp(snap(T(px), xStep() / fine), Math.max(lo, X0), Math.min(hi, X1)), clamp(snap(D(py), yStep() / fine), Y0, Y1)];
      drawCurve();
      el.classList.toggle('removing', off && pts.length > 2);
    };
    const up = () => {
      el.classList.remove('removing');
      // The snapshot taken when the drag began brings the point back on Ctrl+Z.
      if (off && pts.length > 2) { pts.splice(sel, 1); sel = -1; }
      redraw();
      emitChange();
      focusSel();
    };
    const cancel = () => {
      el.classList.remove('removing');
      const before = hist.pop();
      if (before) pts = before;
      sel = Math.min(i, pts.length - 1);
      redraw();
      focusSel();
    };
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
    if (e.target.closest('.c-pt')) return;
    const rect = svgEl.getBoundingClientRect();
    const px = (e.clientX - rect.left) * (W / rect.width), py = (e.clientY - rect.top) * (H / rect.height);
    if (px < M.l || px > W - M.r || py < M.t || py > H - M.b) return;
    addPoint([snap(T(px), xStep()), clamp(snap(D(py), yStep()), Y0, Y1)]);
  });
  svgEl.addEventListener('focusin', (e) => {
    const g = e.target.closest('.c-pt');
    if (g && Number(g.dataset.i) !== sel) { sel = Number(g.dataset.i); for (const c of gPts.children) c.classList.toggle('sel', c === g); updateFields(); }
  });
  svgEl.addEventListener('keydown', (e) => {
    const g = e.target.closest('.c-pt');
    if (!g) return;
    const i = Number(g.dataset.i);
    const k = e.shiftKey ? 10 : 1;
    let dx = 0, dy = 0;
    if (e.key === 'ArrowLeft') dx = -k;
    else if (e.key === 'ArrowRight') dx = k;
    else if (e.key === 'ArrowUp') dy = k;
    else if (e.key === 'ArrowDown') dy = -k;
    else if (e.key === '+' || e.key === '=') { e.preventDefault(); addPoint(); return; }
    else if (e.key === '-' || e.key === 'Delete' || e.key === 'Backspace') { e.preventDefault(); removePoint(i); focusSel(); return; }
    else return;
    e.preventDefault();
    sel = i;
    snapshot();
    const [lo, hi] = limitsFor(i);
    pts[i] = [clamp(snap(pts[i][0] + dx * xStep(), xStep()), lo, hi), snap(clamp(pts[i][1] + dy * yStep(), Y0, Y1), yStep())];
    // The chart grows with a point moved past its edge.
    redraw();
    emitChange();
    focusSel();
  });
  el.addEventListener('keydown', (e) => {
    if (!(e.ctrlKey || e.metaKey) || e.key.toLowerCase() !== 'z' || e.target instanceof HTMLInputElement) return;
    e.preventDefault();
    if (e.shiftKey) { const n = fut.pop(); if (!n) return; hist.push(pts); pts = n; }
    else { const p = hist.pop(); if (!p) return; fut.push(pts); pts = p; }
    sel = Math.min(sel, pts.length - 1);
    redraw();
    emitChange();
  });

  const ro = new ResizeObserver((entries) => {
    const w = Math.round(entries[0].contentRect.width);
    if (!w || w === W) return;
    W = Math.max(240, w);
    svgEl.setAttribute('viewBox', `0 0 ${W} ${H}`);
    redraw();
  });
  ro.observe(el);
  svgEl.setAttribute('viewBox', `0 0 ${W} ${H}`);
  redraw();
  return {
    el,
    get points() { return pts.map((p) => [...p]); },
    redrawLive: drawLive,
    destroy() { ro.disconnect(); },
  };
}
