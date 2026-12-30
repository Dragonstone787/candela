// Monitor backlight setup (Corsair LS100): strips around a monitor.

import { clamp, clone, debounce, enc, isObj, num, r2 } from '../lib/util.js';
import { humanize } from '../lib/format.js';
import { EDGE_COLORS } from '../lib/color.js';
import {
  api, btn, fill, h, icon, iconBtn, loadDevices, loadEffects, reportError, store, svg, toast,
} from '../core.js';
import {
  confirmDialog, infoTip, note, numberInput, saveStateText, segmented, selectInput,
} from '../ui.js';
import { changeScene, putSetup } from '../data.js';
import { highlight } from '../drawings.js';
import { messages } from '../lib/i18n.js';

const tr = messages('devices.backlight', {
  'mode.none': 'Off',
  'mode.single': 'Single monitor',
  'mode.ultrawide': 'Ultrawide',
  'mode.dual': 'Dual',
  'mode.strips': 'Custom',
  fit: 'Fit',
  'fit.physical': 'Real length',
  'fit.stretched': 'Stretched',
  check: 'Check strips',
  checkTitle: 'Light each strip in its own colour on the real hardware, LED 1 white',
  ambience: 'Use for screen ambience',
  ambienceTitle: 'Map these strips to the monitor edges in a screen ambience layer',
  heading: 'Monitor backlight',
  help: 'Tell Candela how the strips sit around your monitor, as seen from the front. Strips come in {lengths} mm, at {perMetre} LEDs per metre.',
  alongEdge: 'LEDs along an edge',
  alongEdgeHelp: 'For screen ambience. Real length: each LED samples the screen where it really is. Stretched: each edge’s LEDs spread over the whole edge.',
  budget: '{label}: {used} of {max} LEDs',
  bothChannels: 'Both channels',
  stripMark: 'Strip {j} · LEDs {from}–{to}',
  channelNo: 'Lighting channel {i}',
  thisChannel: 'This channel',
  diagonal: 'Monitor diagonal in inches',
  aspect: 'Aspect ratio',
  direction: 'Direction',
  clockwise: 'Clockwise',
  counterclockwise: 'Counter-clockwise',
  monitor: 'Monitor',
  directionHelp: 'Seen from the front. Clockwise starts at the bottom-left corner going up, counter-clockwise at the bottom-right going up, like iCUE.',
  strips: 'Strips, in chain order',
  stripsLabel: 'Strips in chain order',
  stripLength: 'Strip {j} length',
  stripSize: '{mm} mm, {n} LEDs',
  stripEdge: 'Strip {j} edge',
  notOnMonitor: 'Not on the monitor',
  stripMonitor: 'Strip {j} monitor',
  leftMonitor: 'Left monitor',
  rightMonitor: 'Right monitor',
  earlier: 'Move strip {j} earlier in the chain',
  later: 'Move strip {j} later in the chain',
  removeStrip: 'Remove strip {j}',
  addStrip: 'Add strip',
  stripsMax: 'Strips, in chain order (at most {maxStrips})',
  overChannel: '{channel} has {used} LEDs; the controller takes {perChannel} per channel.',
  overAll: 'The controller takes {total} LEDs in all.',
  notApplied: 'Not applied.',
  checking: 'Each strip lights in the colour of its number here for 8 seconds; LED 1 is white.',
  checkFailed: 'Couldn\'t light the strips',
  mapFailed: 'Couldn\'t read the edge map',
  noStrips: 'No strips sit on a monitor edge yet.',
  noEffect: 'This service has no screen ambience effect.',
  addTitle: 'Add screen ambience?',
  addLayers: 'Add layers',
  addLayer: 'Add layer',
  follows: '{name} follows your monitor now',
  ambienceFailed: 'Couldn\'t set up screen ambience',
  'edge.top': 'Top',
  'edge.right': 'Right',
  'edge.bottom': 'Bottom',
  'edge.left': 'Left',
  sketch: 'Strips around the monitor, chain starting at the filled dot',
  sketchDual: 'Strips around the monitors, chain starting at the filled dot',
  updated: { one: 'Updated {n} screen ambience layer', other: 'Updated {n} screen ambience layers' },
  getsLayers: '{name} gets a layer per monitor ({n}) of its own that colours its strips from the edges of your monitor. Its lighting mode becomes This device only.',
  getsLayer: '{name} gets a layer of its own that colours its strips from the edges of your monitor. Its lighting mode becomes This device only.',
  getsLayersOnTop: '{name} gets a layer per monitor ({n}) on top of its own layers that colours its strips from the edges of your monitor.',
  getsLayerOnTop: '{name} gets a layer on top of its own layers that colours its strips from the edges of your monitor.',
});

/* ═════════════════════════════ Monitor backlight setup (Corsair LS100) ═════════════════════════════ */

let LEDS_PER_M = 60;
const STRIP_LEDS = (mm) => Math.round((num(mm) * LEDS_PER_M) / 1000);
const ASPECTS = [[16, 9], [16, 10], [21, 9], [32, 9]];
const setupModes = () => [['none', tr('mode.none')], ['single', tr('mode.single')], ['ultrawide', tr('mode.ultrawide')], ['dual', tr('mode.dual')], ['strips', tr('mode.strips')]];
const EDGES = ['top', 'right', 'bottom', 'left'];

/** The strips a preset puts around the monitor, in chain order (iCUE's setups). */
function presetStrips(mode, direction) {
  const cw = direction !== 'counterclockwise';
  if (mode === 'single') return cw ? [[250, 'left'], [450, 'top'], [250, 'right'], [450, 'bottom']] : [[250, 'right'], [450, 'top'], [250, 'left'], [450, 'bottom']];
  if (mode === 'ultrawide') return cw ? [[250, 'left'], [450, 'top'], [450, 'top'], [250, 'right'], [450, 'bottom'], [450, 'bottom']] : [[250, 'right'], [450, 'top'], [450, 'top'], [250, 'left'], [450, 'bottom'], [450, 'bottom']];
  if (mode === 'dual') return cw ? [[250, 'left', 0], [450, 'top', 0], [450, 'top', 1], [250, 'right', 1], [450, 'bottom', 1], [450, 'bottom', 0]] : [[250, 'right', 1], [450, 'top', 1], [450, 'top', 0], [250, 'left', 0], [450, 'bottom', 0], [450, 'bottom', 1]];
  return [];
}

/** A front-view sketch of one channel: the monitor(s) and the strips around them. */
function backlightSketch(ch) {
  const D = num(ch.monitor?.diagonal_in, 27);
  const [a, b] = Array.isArray(ch.monitor?.aspect) ? ch.monitor.aspect.map((v) => num(v, 1)) : [16, 9];
  const diag = Math.hypot(a, b);
  const MW = (D * 25.4 * a) / diag, MH = (D * 25.4 * b) / diag;
  const given = Array.isArray(ch.strips) && ch.strips.length && (ch.mode === 'strips' || !ch._edited);
  const strips = (given ? ch.strips.map((x) => [num(x.length_mm), x.edge || null, num(x.monitor, 0)]) : presetStrips(ch.mode, ch.direction)).filter((x) => x[1]);
  const dual = ch.mode === 'dual' || strips.some((x) => x[2] === 1);
  const gap = 20;
  const W = dual ? MW * 2 + gap : MW;
  const pad = 46;
  const vb = `${-pad} ${-pad} ${W + 2 * pad} ${MH + 2 * pad}`;
  const g = svg('g', {});
  const mons = dual ? [0, MW + gap] : [0];
  for (const x of mons) g.append(svg('rect', { class: 'bl-mon', x: r2(x), y: 0, width: r2(MW), height: r2(MH), rx: 6, 'vector-effect': 'non-scaling-stroke' }));
  // Strips per monitor edge, centred, in chain order; draw with direction arrows.
  const cw = ch.direction !== 'counterclockwise';
  const byEdge = new Map();
  strips.forEach(([len, edge, m = 0], j) => { const k = `${m}:${edge}`; if (!byEdge.has(k)) byEdge.set(k, []); byEdge.get(k).push({ len, j }); });
  const off = 16;
  let first = null;
  for (const [k, list] of byEdge) {
    const [m, edge] = k.split(':');
    const x0 = mons[Number(m)] || 0;
    const horizontal = edge === 'top' || edge === 'bottom';
    const E = horizontal ? MW : MH;
    const total = list.reduce((s, x) => s + x.len, 0);
    // Traversal sense along the edge (front view): clockwise runs top →, right ↓, bottom ←, left ↑.
    const plus = cw ? edge === 'top' || edge === 'right' : edge === 'bottom' || edge === 'left';
    let at = plus ? (E - total) / 2 : (E + total) / 2;
    for (const { len, j } of list) {
      const s0 = at, s1 = plus ? at + len : at - len;
      at = s1;
      const pt = (s) => (edge === 'top' ? [x0 + s, -off] : edge === 'bottom' ? [x0 + s, MH + off] : edge === 'left' ? [x0 - off, s] : [x0 + MW + off, s]);
      const [ax, ay] = pt(clamp(s0, 0, E)), [bx, by] = pt(clamp(s1, 0, E));
      const color = EDGE_COLORS[j % EDGE_COLORS.length];
      g.append(svg('line', { class: 'bl-strip', x1: r2(ax), y1: r2(ay), x2: r2(bx), y2: r2(by), stroke: color, 'vector-effect': 'non-scaling-stroke' }));
      const mx = (ax + bx) / 2, my = (ay + by) / 2;
      const ang = Math.atan2(by - ay, bx - ax);
      const L = 16;
      g.append(svg('path', { class: 'bl-arrow', fill: color, d: `M${r2(mx + Math.cos(ang) * L)} ${r2(my + Math.sin(ang) * L)}L${r2(mx + Math.cos(ang + 2.4) * L)} ${r2(my + Math.sin(ang + 2.4) * L)}L${r2(mx + Math.cos(ang - 2.4) * L)} ${r2(my + Math.sin(ang - 2.4) * L)}Z` }));
      const lx = edge === 'left' ? ax - 14 : edge === 'right' ? ax + 14 : mx;
      const ly = edge === 'top' ? ay - 12 : edge === 'bottom' ? ay + 22 : my;
      g.append(svg('text', { class: 'bl-len', x: r2(lx), y: r2(ly), 'text-anchor': edge === 'left' ? 'end' : edge === 'right' ? 'start' : 'middle' }, `${j + 1}`));
      if (j === 0) first = [ax, ay];
    }
  }
  if (first) g.append(svg('circle', { class: 'bl-start', cx: r2(first[0]), cy: r2(first[1]), r: 7 }));
  return svg('svg', { class: 'bl-sketch', viewBox: vb, role: 'img', 'aria-label': tr(dual ? 'sketchDual' : 'sketch') }, g);
}

/**
 * The LS100 setup: per channel an arrangement, monitor size, direction and strips.
 * `side`: beside the device's drawing (the LED layout tab), which shows the
 * strips, so a channel has no sketch of its own and folds, those in use open.
 * `mark(range, text)`: a strip pointed at, its LEDs [from, to) of the device
 * (null when it no longer is), for the drawing to mark.
 * @param {any} d @param {any} setup @param {AbortSignal} signal @param {() => void} [onChanged]
 * @param {{ side?: boolean, mark?: ((range: [number, number] | null, text: string) => void) | null }} [opts]
 */
export function monitorSetup(d, setup, signal, onChanged, { side = false, mark = null } = {}) {
  const lim = isObj(setup.limits) ? setup.limits : {};
  const perChannel = num(lim.channel_leds ?? lim.leds_per_channel ?? lim.per_channel, 138);
  const total = num(lim.total_leds ?? lim.total ?? lim.max_leds, 192);
  const lengths = Array.isArray(lim.strip_lengths_mm) ? lim.strip_lengths_mm : Array.isArray(lim.strip_lengths) ? lim.strip_lengths : [250, 350, 450, 1400];
  const maxStrips = num(lim.max_strips ?? lim.strips_per_channel, 8);
  if (typeof lim.leds_per_m === 'number' && lim.leds_per_m > 0) LEDS_PER_M = lim.leds_per_m;
  const chNames = Array.isArray(lim.channels) ? lim.channels : null;
  const modes = setupModes().filter(([v]) => !Array.isArray(lim.modes) || lim.modes.includes(v));
  const aspects = Array.isArray(lim.aspects) && lim.aspects.length ? lim.aspects : ASPECTS;
  const [dMin, dMax] = Array.isArray(lim.diagonal_in) ? lim.diagonal_in.map((v) => num(v)) : [10, 100];
  const edges = Array.isArray(lim.edges) && lim.edges.length ? lim.edges : EDGES;
  const value = clone(isObj(setup.value) ? setup.value : { channels: [] });
  if (!Array.isArray(value.channels)) value.channels = [];
  const nCh = Math.max(value.channels.length, chNames ? chNames.length : num(lim.channels, 2));
  while (value.channels.length < nCh) value.channels.push({ mode: 'none', monitor: { diagonal_in: 27, aspect: [16, 9] }, direction: 'clockwise', strips: [] });
  const box = h('section', { class: ['card pad setup-ls', side && 'bl-side'], dataset: { part: 'backlight' } });
  /** The channels shown open (side): at first those in use. */
  const open = new Set(value.channels.map((ch, i) => (ch.mode && ch.mode !== 'none' ? i : -1)).filter((i) => i >= 0));
  const errBox = h('div', { 'aria-live': 'polite' });
  const warnBox = h('div', { class: 'stack' });
  const totalBar = h('div', { class: 'budget' });
  const chBoxes = h('div', { class: 'bl-channels' });
  const fitSeg = segmented({
    label: tr('fit'), value: value.fit || 'physical', cls: 'sm',
    options: [{ value: 'physical', label: tr('fit.physical') }, { value: 'stretched', label: tr('fit.stretched') }].filter((o) => !Array.isArray(lim.fits) || lim.fits.includes(o.value)),
    onChange: (v) => { value.fit = v; changed(); },
  });
  const state = h('span', { class: 'save-state', role: 'status' });
  const checkBtn = btn(tr('check'), () => checkStrips(), { sm: true, icon: 'identify', title: tr('checkTitle') });
  const ambBtn = btn(tr('ambience'), () => useForAmbience(), { sm: true, icon: 'lcd', title: tr('ambienceTitle') });
  box.append(
    h('div', { class: 'card-h' }, h('h3', {}, tr('heading')), state),
    h('p', { class: 'help' }, tr('help', { lengths: lengths.join(', '), perMetre: LEDS_PER_M })),
    totalBar, warnBox, chBoxes,
    h('div', { class: 'opt-line' }, h('span', { class: 'lab' }, tr('alongEdge')), h('div', { class: 'ctl' }, fitSeg, infoTip(tr('alongEdgeHelp')))),
    errBox,
    h('div', { class: 'inline' }, checkBtn, ambBtn));

  const stripsOf = (ch) => (ch.mode === 'none' ? [] : (ch.mode === 'strips' || (!ch._edited && Array.isArray(ch.strips) && ch.strips.length)) ? (ch.strips || []).map((x) => num(x.length_mm)) : presetStrips(ch.mode, ch.direction).map((x) => x[0]));
  const ledsOf = (ch) => stripsOf(ch).reduce((n, mm) => n + STRIP_LEDS(mm), 0);
  const budget = (used, max, label) => h('div', { class: ['budget-row', used > max && 'over'] },
    h('span', { class: 'budget-text tnum' }, tr('budget', { label, used, max })),
    h('span', { class: 'budget-bar', 'aria-hidden': 'true' }, h('span', { style: { width: `${clamp(used / max, 0, 1) * 100}%` } })));

  function renderWarnings(list) {
    fill(warnBox, ...(Array.isArray(list) ? list : []).map((w) => note(String(w), 'warn')));
  }

  function render() {
    fill(chBoxes);
    value.channels.forEach((ch, i) => chBoxes.append(channelCard(ch, i)));
    const used = value.channels.reduce((n, ch) => n + ledsOf(ch), 0);
    fill(totalBar, budget(used, total, tr('bothChannels')));
  }

  /** Where channel `i`'s LEDs start in the device: after the channels before it. */
  const baseOf = (i) => value.channels.slice(0, i).reduce((n, ch) => n + ledsOf(ch), 0);
  /** A strip that marks its LEDs on the drawing while it is pointed at or has the focus. */
  function marks(el, i, j) {
    if (!mark) return el;
    const on = () => {
      const lens = stripsOf(value.channels[i]);
      const from = baseOf(i) + lens.slice(0, j).reduce((n, mm) => n + STRIP_LEDS(mm), 0);
      const to = from + STRIP_LEDS(lens[j]);
      mark([from, to], tr('stripMark', { j: j + 1, from: from + 1, to }));
    };
    const off = () => mark(null, '');
    el.addEventListener('pointerenter', on); el.addEventListener('pointerleave', off);
    el.addEventListener('focusin', on); el.addEventListener('focusout', off);
    return el;
  }

  function channelCard(ch, i) {
    const used = ledsOf(ch);
    const title = chNames?.[i] || tr('channelNo', { i: i + 1 });
    // Beside the drawing a channel folds: its name and LEDs are its summary.
    const card = side ? h('details', { class: 'bl-ch bl-fold', open: open.has(i) }) : h('div', { class: 'bl-ch' });
    if (side) card.addEventListener('toggle', () => { if (card.open) open.add(i); else open.delete(i); });
    const modeSeg = segmented({
      label: title, value: ch.mode || 'none', cls: 'sm wrap',
      options: modes.map(([v, label]) => ({ value: v, label })),
      onChange: (v) => {
        if (v === 'strips' && !(ch.strips || []).length) ch.strips = presetStrips('single', ch.direction).map(([len, edge]) => ({ length_mm: len, edge, monitor: 0 }));
        ch.mode = v;
        ch._edited = v !== 'strips';
        changed();
        render();
      },
    });
    const head = h('div', { class: 'bl-ch-head' }, h('h4', {}, title), budget(used, perChannel, tr('thisChannel')));
    card.append(side ? h('summary', {}, icon('chev', 'chev'), head) : head, modeSeg);
    if (ch.mode && ch.mode !== 'none') {
      const mon = ch.monitor || (ch.monitor = { diagonal_in: 27, aspect: [16, 9] });
      const diag = numberInput({ value: num(mon.diagonal_in, 27), min: dMin, max: dMax, step: 0.5, width: '72px', label: tr('diagonal'), onChange: (v) => { mon.diagonal_in = v; changed(); redrawSketch(); } });
      const asp = selectInput({
        label: tr('aspect'), value: (mon.aspect || [16, 9]).join(':'),
        options: aspects.map((x) => ({ value: x.join(':'), label: x.join(':') === '43:18' ? '21:9 (3440 × 1440)' : x.join(':') })),
        onChange: (v) => { mon.aspect = v.split(':').map(Number); changed(); redrawSketch(); },
      });
      const dir = segmented({
        label: tr('direction'), value: ch.direction || 'clockwise', cls: 'sm',
        options: [{ value: 'clockwise', label: tr('clockwise') }, { value: 'counterclockwise', label: tr('counterclockwise') }],
        onChange: (v) => { ch.direction = v; if (ch.mode !== 'strips') ch._edited = true; changed(); redrawSketch(); },
      });
      const sketchSlot = side ? null : h('div', { class: 'bl-sketch-wrap' }, backlightSketch(ch));
      const redrawSketch = () => { if (sketchSlot) fill(sketchSlot, backlightSketch(ch)); };
      card._redraw = redrawSketch;
      const lens = stripsOf(ch);
      card.append(h('div', { class: 'bl-grid' },
        h('div', { class: 'opt-list' },
          h('div', { class: 'opt-line' }, h('span', { class: 'lab' }, tr('monitor')), h('div', { class: 'ctl' }, diag, h('span', { class: 'unit' }, 'in'), asp)),
          h('div', { class: 'opt-line' }, h('span', { class: 'lab' }, tr('direction')), h('div', { class: 'ctl' }, dir, infoTip(tr('directionHelp')))),
          ch.mode === 'strips' ? stripList(ch, redrawSketch, i) : presetChain(lens, i)),
        sketchSlot));
    }
    return card;
  }

  /** An edge of the monitor, by the service's id of it. @param {string} e */
  const edgeName = (e) => (e === 'top' || e === 'right' || e === 'bottom' || e === 'left' ? tr(`edge.${e}`) : humanize(e));

  /** A preset's strips in chain order, each in its colour (as Check strips lights them). @param {number[]} lens @param {number} i  its channel */
  function presetChain(lens, i) {
    return h('div', { class: 'strip-box' },
      h('span', { class: 'lab' }, tr('strips')),
      h('ol', { class: 'strip-swatches', 'aria-label': tr('stripsLabel') }, ...lens.map((mm, j) => marks(h('li', {},
        h('span', { class: 'strip-no', style: { '--c': EDGE_COLORS[j % EDGE_COLORS.length] } }, String(j + 1)), `${mm} mm`), i, j))));
  }

  function stripList(ch, redraw, i) {
    const list = h('ol', { class: 'strip-chain', 'aria-label': tr('stripsLabel') });
    const strips = ch.strips || (ch.strips = []);
    const twoMonitors = () => strips.some((x) => num(x.monitor) === 1);
    const draw = () => {
      fill(list);
      strips.forEach((st, j) => {
        const len = selectInput({ label: tr('stripLength', { j: j + 1 }), value: st.length_mm, options: lengths.map((mm) => ({ value: mm, label: tr('stripSize', { mm, n: STRIP_LEDS(mm) }) })), onChange: (v) => { st.length_mm = Number(v); changed(); redraw(); render(); } });
        const edge = selectInput({
          label: tr('stripEdge', { j: j + 1 }), value: st.edge ?? '',
          options: [...edges.map((e) => ({ value: e, label: edgeName(e) })), { value: '', label: tr('notOnMonitor') }],
          onChange: (v) => { st.edge = v || null; changed(); redraw(); },
        });
        const monSel = twoMonitors() ? selectInput({ label: tr('stripMonitor', { j: j + 1 }), value: num(st.monitor), options: [{ value: 0, label: tr('leftMonitor') }, { value: 1, label: tr('rightMonitor') }], onChange: (v) => { st.monitor = Number(v); changed(); redraw(); } }) : null;
        list.append(marks(h('li', { class: 'strip' },
          h('span', { class: 'strip-no', style: { '--c': EDGE_COLORS[j % EDGE_COLORS.length] } }, String(j + 1)), len, edge, monSel,
          iconBtn('up', tr('earlier', { j: j + 1 }), () => { [strips[j - 1], strips[j]] = [strips[j], strips[j - 1]]; changed(); draw(); redraw(); }, { disabled: j === 0 }),
          iconBtn('down', tr('later', { j: j + 1 }), () => { [strips[j + 1], strips[j]] = [strips[j], strips[j + 1]]; changed(); draw(); redraw(); }, { disabled: j === strips.length - 1 }),
          iconBtn('x', tr('removeStrip', { j: j + 1 }), () => { strips.splice(j, 1); changed(); draw(); redraw(); render(); })), i, j));
      });
    };
    draw();
    const add = btn(tr('addStrip'), () => { if (strips.length >= maxStrips) return; strips.push({ length_mm: 450, edge: 'top', monitor: 0 }); changed(); draw(); redraw(); render(); }, { sm: true, icon: 'plus' });
    return h('div', { class: 'strip-box' }, h('span', { class: 'lab' }, tr('stripsMax', { maxStrips })), list, add);
  }

  /** What goes to the service: our bookkeeping stays here; presets send no strips. */
  const body = () => ({
    channels: value.channels.map((ch) => {
      const { _edited, ...rest } = ch;
      if (rest.mode !== 'strips') delete rest.strips;
      return rest;
    }),
    fit: value.fit || 'physical',
  });

  const save = debounce(async () => {
    const used = value.channels.map(ledsOf);
    const over = used.findIndex((n) => n > perChannel);
    if (over >= 0 || used.reduce((a, b) => a + b, 0) > total) {
      fill(errBox, note(over >= 0 ? tr('overChannel', { channel: chNames?.[over] || tr('channelNo', { i: over + 1 }), used: used[over], perChannel }) : tr('overAll', { total }), 'warn'));
      saveStateText(state, 'error');
      return;
    }
    saveStateText(state, 'saving');
    try {
      await putSetup(d.id, body());
      fill(errBox);
      saveStateText(state, 'saved');
      // The service derives the strips of a preset and says what doesn't fit.
      const fresh = await api.get(`/api/devices/${enc(d.id)}/setup`).catch(() => null);
      if (isObj(fresh?.value) && !save.pending()) {
        fresh.value.channels?.forEach((ch, i) => { if (value.channels[i]) { value.channels[i].strips = ch.strips; value.channels[i]._edited = false; } });
        renderWarnings(fresh.warnings);
        if (!box.contains(document.activeElement) || document.activeElement === document.body) render();
        else for (const c of chBoxes.children) c._redraw?.();
      }
      onChanged?.();
    } catch (e) {
      fill(errBox, note([h('strong', {}, tr('notApplied')), h('span', {}, e.message)], 'bad'));
      saveStateText(state, 'error');
    }
  }, 500);
  function changed() { saveStateText(state, 'pending'); save(); }
  signal.addEventListener('abort', () => save.flush());

  /** Each strip in its own colour, LED 1 white, for a few seconds. */
  async function checkStrips() {
    const ranges = [];
    let base = 0;
    value.channels.forEach((ch) => {
      const list = stripsOf(ch);
      if (!list.length) return;
      let at = base;
      list.forEach((mm, j) => { const n = STRIP_LEDS(mm); ranges.push({ start: at, count: n, color: EDGE_COLORS[j % EDGE_COLORS.length] }); at += n; });
      ranges.push({ start: base, count: 1, color: '#ffffff' });
      base = at;
    });
    try {
      await highlight(d.id, { ranges, fill: '#000000', ms: 8000 });
      toast(tr('checking'), { timeout: 4000 });
    } catch (e) { reportError(e, tr('checkFailed')); }
  }

  async function useForAmbience() {
    let r;
    try { r = await api.get(`/api/devices/${enc(d.id)}/edge_map`); } catch (e) { reportError(e, tr('mapFailed')); return; }
    const entries = Array.isArray(r) ? r : Array.isArray(r?.map) ? r.map : Array.isArray(r?.entries) ? r.entries : [];
    const monitors = Array.isArray(r?.monitors) && r.monitors.length ? r.monitors : [{ name: d.name, map: entries }];
    const unmapped = r?.unmapped || 'off';
    if (!entries.length) { toast(tr('noStrips')); return; }
    try {
      let n = 0;
      const fix = (layers) => {
        for (const l of layers || []) {
          if (l?.effect?.type !== 'screen_ambience') continue;
          const map = Array.isArray(l.effect.map) ? l.effect.map.filter((x) => x.device !== d.id) : [];
          l.effect.map = [...map, ...entries];
          n++;
        }
      };
      const { saved } = await changeScene((scene) => {
        n = 0;
        fix(scene.layers);
        fix(scene.devices?.[d.id]?.layers);
        return n ? scene : null;
      });
      if (saved) {
        toast(tr('updated', { n }), { kind: 'ok' });
        return;
      }
      const catalog = await loadEffects().catch(() => null);
      const amb = catalog?.effects?.find((e) => e.kind === 'screen_ambience');
      if (!amb) { toast(tr('noEffect')); return; }
      // Its own effects, with their tag: the new layers go on top of them.
      const url = `/api/devices/${enc(d.id)}/scene`;
      /** @type {string | null} */
      let match = null;
      const r = await api.get(url, { onTag: (/** @type {string | null} */ t) => { match = t; } });
      const own = r?.linked === false && isObj(r.scene) ? r.scene : null;
      const has = !!own && (!!own.layers?.length || !!own.below?.length);
      const many = monitors.length > 1;
      const ok = await confirmDialog({
        title: tr('addTitle'),
        message: tr(has ? (many ? 'getsLayersOnTop' : 'getsLayerOnTop') : (many ? 'getsLayers' : 'getsLayer'), { name: d.name, n: monitors.length }),
        confirm: many ? tr('addLayers') : tr('addLayer'), danger: false,
      });
      if (!ok) return;
      const layers = monitors.map((m, i) => ({ name: many ? m.name || `${amb.en || amb.name} ${i + 1}` : amb.en || amb.name, enabled: true, effect: { ...clone(amb.example), map: m.map, unmapped, ...(many ? { screen: i } : {}) }, blend: 'normal', opacity: 1, zones: null }));
      // Choosing an effect turns its lights on again: no off mark.
      const scene = has ? { ...own, layers: [...(own.layers || []), ...layers] } : { layers, over_linked: false };
      delete scene.off;
      await api.put(url, scene, { match });
      toast(tr('follows', { name: d.name }), { kind: 'ok' });
      store.scene = null;
      loadDevices(true).catch(() => {});
    } catch (e) { reportError(e, tr('ambienceFailed')); }
  }

  renderWarnings(setup.warnings);
  render();
  return box;
}
