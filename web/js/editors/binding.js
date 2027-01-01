// A parameter that is a number or bound to a signal (the ⚡ button in a layer's
// settings): which signal, joined with a second one, mapped linearly or through a
// curve, with a deadband and smoothing, and what it gives while the signal is
// missing. Bindings that use none of the newer settings are saved as they were.
// The editor speaks in words: "Reading: GPU temperature (now 50 °C)", "Lowest at
// 30 °C gives 0", "Smooth over 1 s"; joining a second reading and the curve are
// under More.

import { inSentence, messages } from '../lib/i18n.js';
import { clamp, isObj, num } from '../lib/util.js';
import { fmtNum, fmtValue } from '../lib/format.js';
import { valueName } from '../lib/reading-names.js';
import { signalName } from '../lib/signals.js';
import {
  bindingInput, bindingSummary, COMBINE_OPS, curveFromLinear, fallbackValue, holdInput,
  inputForReading, inputForTyped, mapBinding, setSmoothingSeconds, smoothingSeconds,
} from '../lib/bindings.js';
import { fill, h, icon } from '../core.js';
import { fader, numberInput, segmented, selectInput } from '../ui.js';
import { signalField } from './signal-browser.js';
import { bindingCurve } from './binding-curve.js';

const tr = messages('lighting.binding', {
  withOther: '{name} with {other}',
  smoothed: 'smoothed over {s} s',
  now: 'now',
  noValue: 'no value right now',
  noValueOf: '{name}: no value right now',
  theValue: 'the value',
  scale: '{min} to {max}',
  gives: 'gives {what}',
  endGives: '{word}: {what}',
  curveHelp: 'The signal across, {what} up; flat beyond the first and last points. Drag points; double-click adds one, dragging one off the chart removes it. Arrow keys move the focused point, + and − add and remove.',
  nowFrom: 'Now from {held}, gives {out}',
  nowGives: 'Now gives {out}',
  driveFromASignal: 'Drive {label} from a signal',
  thisValue: 'this value',
  driveFromASignal2: 'Drive from a signal',
  value: 'Value',
  chooseAReading: 'Choose a reading',
  onACurve: 'on a curve',
  pick: 'Pick a reading, e.g. GPU temperature',
  reading: 'Reading',
  theSecondReading: 'The second reading',
  secondReading: 'Second reading',
  joinWithASecondReading: 'Join with a second reading',
  no: 'No',
  'op.diff': 'Difference (first minus second)',
  shape: 'Shape',
  straightLine: 'Straight line',
  curve: 'Curve',
  scaleShare: '0 to 1 (0 to 100 %)',
  endReading: '{word}: the reading',
  lowestAt: 'Lowest at',
  highestAt: 'Highest at',
  between: 'Between them {what} follows in a straight line; it runs {scale}.',
  bandLabel: 'Ignore changes smaller than this, in the reading’s units',
  smoothingInSeconds: 'Smoothing in seconds',
  valueWhileTheReadingHas: 'Value while the reading has stopped',
  more: 'More',
  joinWith: 'Join with',
  smoothOver: 'Smooth over',
  ignoreChangesUnder: 'Ignore changes under',
  ifTheReadingStops: 'If the reading stops',
  fallbackUsed: 'this value is used',
  nowNoReading: 'Now gives {out} (no reading)',
});

/**
 * The editor of a bindable parameter `p` ({key, label, min, max, step, percent,
 * unit, default}): a fader, or with ⚡ pressed, the binding. get() and set(v) read
 * and write the parameter (a number or a binding object). ctx: signals() gives the
 * last `GET /api/signals`, items() the signals for the pickers, and `live` is the
 * set of functions the layer editor runs whenever new values arrive.
 * @param {Record<string, any>} p
 * @param {() => any} get
 * @param {(v: any) => void} set
 * `constant(value, onInput)`, if given, makes the editor of the fixed value (speed
 * in words, arrows for a direction) in place of the plain fader.
 * @param {{ signals: () => any, items: () => any[], live: Set<() => void>, constant?: ((value: number, onInput: (v: number) => void) => HTMLElement | null) | null }} ctx
 */
export function bindingEditor(p, get, set, ctx) {
  const min = num(p.min, 0), max = num(p.max, 1);
  const cur = get();
  let lastConst = typeof cur === 'number' ? cur : clamp(num(p.default, (min + max) / 2), min, max);
  let lastBinding = isObj(cur) ? cur : null;
  // Choices not saved (yet): a way to combine picked before its second signal, and
  // the curve of a binding switched back to a straight line.
  const draft = { op: '', with: '', curve: null };
  const content = h('div', { class: 'bind-body' });
  const top = h('div', { class: 'bind-top' });
  // ⚡ binds the value to a signal (a sensor, a game value); pressed again, it is fixed again.
  const bindBtn = h('button', { type: 'button', class: 'icon-btn sm bind-btn', 'aria-pressed': String(isObj(cur)), 'aria-label': tr('driveFromASignal', { label: p.label || tr('thisValue') }), title: tr('driveFromASignal2') }, icon('bolt'));
  bindBtn.addEventListener('click', () => {
    if (isObj(get())) set(lastConst);
    else {
      lastBinding = lastBinding || { signal: '', input: [0, 1], output: [min < 0 && max > 0 ? 0 : min, max], smoothing: 0.5 };
      set(lastBinding);
    }
    bindBtn.setAttribute('aria-pressed', String(isObj(get())));
    render(isObj(get()));
  });
  let open = isObj(cur) && !cur.signal;
  /** The input the binding holds within its deadband, as the service does. */
  let held = null;
  /** What runs when new values arrive, for the binding shown now, and its curve. */
  let follow = null;
  let curve = null;

  function render(focusSignal = false) {
    fill(content);
    fill(top);
    if (follow) ctx.live.delete(follow);
    follow = null;
    curve?.destroy();
    curve = null;
    const v = get();
    if (!isObj(v)) {
      const onInput = (x) => { lastConst = x; set(x); };
      const own = ctx.constant?.(num(v, lastConst), onInput) || null;
      const f = own ? null : fader({ value: num(v, lastConst), min, max, step: p.step, percent: !!p.percent, unit: p.unit || '', label: p.label || tr('value'), onInput });
      top.append(own || f.el, bindBtn);
      top.classList.toggle('own', !!own);
      content.hidden = true;
      return;
    }
    const b = v;
    if (focusSignal) open = true;
    const chipText = h('span', { class: 'bind-chip-text' });
    const chip = h('button', { type: 'button', class: 'bind-chip', 'aria-expanded': String(open) }, icon('bolt'), chipText, icon('down'));
    chip.addEventListener('click', () => { open = !open; chip.setAttribute('aria-expanded', String(open)); content.hidden = !open; });
    top.append(chip, bindBtn);
    content.hidden = !open;
    lastBinding = b;
    if (!Array.isArray(b.input)) b.input = [0, 1];
    if (!Array.isArray(b.output)) b.output = [min, max];
    if (typeof b.smoothing !== 'number') b.smoothing = 0;
    if (isObj(b.combine)) { draft.op = b.combine.op || ''; draft.with = b.combine.with || ''; }
    held = null;
    const values = () => (isObj(ctx.signals()?.signals) ? ctx.signals().signals : {});
    const info = (name) => (ctx.signals()?.catalog || []).find((c) => c.name === name) || ctx.items().find((it) => it.value === name) || null;
    const unitOf = (name) => info(name)?.unit || '';
    /** A reading's name in words ("GPU temperature"); its id when it has none. */
    const nameOf = (name) => { const i = info(name); return String((i?.description ? valueName(i.description) : i && signalName(i)) || name || ''); };
    /** The binding in a line: "GPU temperature, 30–90 °C, smoothed over 0.5 s". */
    const summary = () => {
      if (!b.signal) return tr('chooseAReading');
      const c = isObj(b.combine) && b.combine.with ? b.combine : null;
      const u = inUnit();
      const range = Array.isArray(b.curve) && b.curve.length ? tr('onACurve') : `${fmtNum(b.input[0])}–${fmtNum(b.input[1])}${u ? ` ${u}` : ''}`;
      const s = smoothingSeconds(b);
      const what = c ? tr('withOther', { name: nameOf(b.signal), other: nameOf(c.with) }) : nameOf(b.signal);
      return [what, range, ...(s ? [tr('smoothed', { s: fmtNum(s) })] : [])].join(', ');
    };
    const changed = () => { set(b); chipText.textContent = summary(); chip.title = bindingSummary(b); update(); };
    /** The input's unit: the signal's, unless it is joined with a signal of another unit. */
    const inUnit = () => (!isObj(b.combine) || unitOf(b.combine.with) === unitOf(b.signal) ? unitOf(b.signal) : '');
    chipText.textContent = summary();
    chip.title = bindingSummary(b);
    const nowText = (el, name) => {
      const val = values()[name];
      if (typeof val === 'number') fill(el, `${nameOf(name) !== name ? `${nameOf(name)}, ` : ''}${tr('now')} `, h('b', {}, fmtValue(val, unitOf(name))), unitOf(name) ? ` ${unitOf(name)}` : '');
      else el.textContent = !name ? '' : nameOf(name) !== name ? tr('noValueOf', { name: nameOf(name) }) : tr('noValue');
      el.title = name || '';
    };

    // The signal
    const sig = h('input', { type: 'text', value: b.signal || '', placeholder: tr('pick'), 'aria-label': tr('reading') });
    const now = h('span', { class: 'bind-now' });
    const pair = (key, idx, label) => numberInput({ value: b[key][idx], step: 'any', label, onChange: (x) => { b[key][idx] = x; changed(); } });
    /** The last reading Candela knows (a name typed halfway is none). */
    let known = info(b.signal);
    const sigField = signalField(sig, ctx.items, {
      onPick: (it) => {
        b.input = inputForReading(b.input, known, it);
        b.signal = it.value;
        known = it;
        changed();
        renderMapping();
      },
    });
    // A name typed in full brings its range as a picked one does.
    sig.addEventListener('change', () => {
      const name = sig.value.trim(), it = info(name);
      b.input = inputForTyped(b.input, b.signal, name, known, it);
      b.signal = name;
      known = it || known;
      changed();
      renderMapping();
    });

    // Combined with a second signal: saved once both the way and the signal are chosen.
    const withInput = h('input', { type: 'text', value: draft.with, placeholder: tr('theSecondReading'), 'aria-label': tr('secondReading') });
    const withNow = h('span', { class: 'bind-now' });
    const withField = signalField(withInput, ctx.items, { onPick: (it) => { draft.with = it.value; applyCombine(); } });
    const withRow = h('span', { class: 'bind-with', hidden: !draft.op }, withField.el, withNow);
    const applyCombine = () => {
      const w = draft.with.trim();
      const before = JSON.stringify(b.combine ?? null);
      if (draft.op && w) b.combine = { op: draft.op, with: w };
      else delete b.combine;
      changed();
      if (JSON.stringify(b.combine ?? null) !== before) renderMapping();
    };
    const opSel = selectInput({
      label: tr('joinWithASecondReading'), value: draft.op, cls: 'compact',
      options: [{ value: '', label: tr('no') }, ...COMBINE_OPS.map((o) => ({ value: o.value, label: o.value === 'diff' ? tr('op.diff') : o.label }))],
      onChange: (op) => {
        draft.op = op;
        withRow.hidden = !op;
        applyCombine();
        if (op && !draft.with) withInput.focus();
      },
    });
    withInput.addEventListener('change', () => { draft.with = withInput.value.trim(); applyCombine(); });

    // How the value maps: a straight line between two ranges, or a curve.
    // Rows of the grid below (`display: contents`), so their labels line up with the others.
    const mapping = h('div', { class: 'bind-rows' });
    const modeSeg = segmented({
      label: tr('shape'), value: Array.isArray(b.curve) ? 'curve' : 'linear', cls: 'sm',
      options: [{ value: 'linear', label: tr('straightLine') }, { value: 'curve', label: tr('curve') }],
      onChange: (m) => {
        if (m === 'curve') b.curve = draft.curve || curveFromLinear(b);
        else { draft.curve = b.curve; delete b.curve; }
        changed();
        renderMapping();
      },
    });
    function renderMapping() {
      curve?.destroy();
      curve = null;
      fill(mapping);
      const unit = inUnit();
      if (!Array.isArray(b.curve)) {
        // "Lowest at 30 °C gives 0 %", "Highest at 90 °C gives 100 %".
        const what = p.label ? inSentence(p.label) : tr('theValue');
        const scale = p.percent || p.show === 'percent' ? tr('scaleShare') : tr('scale', { min: fmtNum(min), max: fmtNum(max) });
        const end = (idx, word) => [
          h('span', { class: 'lab' }, word),
          h('span', { class: 'pair' }, pair('input', idx, tr('endReading', { word })), h('span', { class: 'help' }, unit), h('span', { class: 'to' }, tr('gives', { what })), pair('output', idx, tr('endGives', { word, what })))];
        mapping.append(...end(0, tr('lowestAt')), ...end(1, tr('highestAt')),
          h('span', { class: 'lab' }), h('span', { class: 'help' }, tr('between', { what, scale })));
        return;
      }
      // The signal's usual range, unless a sum or a difference makes another one.
      const range = info(b.signal)?.range;
      const sameUnits = !isObj(b.combine) || ['max', 'min', 'avg'].includes(b.combine.op);
      curve = bindingCurve({
        points: b.curve, y: [min, max], percent: !!p.percent, unit, label: p.label || tr('value'),
        x: sameUnits && Array.isArray(range) ? range : null,
        live: () => (held === null ? null : { input: held, output: mapBinding(b, held) }),
        onChange: (pts) => { b.curve = pts; changed(); },
      });
      mapping.append(h('div', { class: 'bind-wide stack' }, curve.el,
        h('p', { class: 'help' }, tr('curveHelp', { what: p.label ? inSentence(p.label) : tr('theValue') }))));
    }

    // Deadband and smoothing
    const band = numberInput({
      value: num(b.hysteresis) || '', min: 0, step: 'any', nullable: true, placeholder: '0', label: tr('bandLabel'),
      onChange: (x) => { if (!x) delete b.hysteresis; else b.hysteresis = x; held = null; changed(); },
    });
    const bandUnit = h('span', { class: 'help' });
    const smoothing = numberInput({ value: smoothingSeconds(b), min: 0, max: 600, step: 0.1, label: tr('smoothingInSeconds'), onChange: (x) => { setSmoothingSeconds(b, x); changed(); } });
    const fallback = numberInput({
      value: typeof b.fallback === 'number' ? b.fallback : '', step: 'any', nullable: true, placeholder: fmtNum(fallbackValue({ ...b, fallback: null })), label: tr('valueWhileTheReadingHas'),
      onChange: (x) => { if (x === null) delete b.fallback; else b.fallback = x; changed(); },
    });
    const meterFill = h('span');
    const outText = h('span', { class: 'tnum' });
    // Joining a second reading and the curve are seldom needed: under More, open
    // by itself when the binding uses them.
    const more = h('details', { class: 'bind-more', open: isObj(b.combine) || Array.isArray(b.curve) || !!draft.op },
      h('summary', {}, tr('more')),
      h('div', { class: 'bind-grid' },
        h('span', { class: 'lab' }, tr('joinWith')), h('span', { class: 'pair' }, opSel, withRow),
        h('span', { class: 'lab' }, tr('shape')), h('span', { class: 'pair' }, modeSeg)));
    content.append(
      h('div', { class: 'bind-grid' },
        h('span', { class: 'lab' }, tr('reading')), h('span', { class: 'pair bind-sig' }, sigField.el),
        h('span', { class: 'lab' }), now,
        mapping,
        h('span', { class: 'lab' }, tr('smoothOver')), h('span', { class: 'pair' }, smoothing, h('span', { class: 'help' }, 's')),
        h('span', { class: 'lab' }, tr('ignoreChangesUnder')), h('span', { class: 'pair' }, band, bandUnit),
        h('span', { class: 'lab' }, tr('ifTheReadingStops')), h('span', { class: 'pair' }, fallback, h('span', { class: 'help' }, tr('fallbackUsed')))),
      more,
      h('div', { class: 'meter-row' }, h('div', { class: 'meter', 'aria-hidden': 'true' }, meterFill), outText));

    /** The value the binding gives, as the fixed value would read. */
    const shownOut = (out) => (p.percent || p.show === 'percent' ? `${Math.round(out * 100)} %` : `${fmtNum(out, 3)}${p.unit ? ` ${p.unit}` : ''}`);
    function update() {
      nowText(now, b.signal);
      nowText(withNow, draft.op ? draft.with.trim() : '');
      bandUnit.textContent = inUnit();
      fallback.placeholder = fmtNum(fallbackValue({ ...b, fallback: null }));
      held = holdInput(held, bindingInput(b, values()), Math.max(0, num(b.hysteresis)));
      let out;
      if (held !== null) {
        out = mapBinding(b, held);
        outText.textContent = isObj(b.combine)
          ? tr('nowFrom', { held: `${fmtValue(held, inUnit())}${inUnit() ? ` ${inUnit()}` : ''}`, out: shownOut(out) })
          : tr('nowGives', { out: shownOut(out) });
      } else {
        out = fallbackValue(b);
        outText.textContent = tr('nowNoReading', { out: shownOut(out) });
      }
      meterFill.style.width = `${clamp((out - min) / (max - min || 1), 0, 1) * 100}%`;
      curve?.redrawLive();
    }
    renderMapping();
    follow = update;
    ctx.live.add(update);
    update();
    if (focusSignal) sig.focus();
  }
  render();
  return h('div', { class: 'bind' }, top, content);
}
