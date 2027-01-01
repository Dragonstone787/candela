// Signal events: an event fired when a signal crosses a value, such as cpu_hot when
// cpu.temp rises above 80 °C (`GET`/`PUT /api/thresholds`). They are the same in
// every profile; each profile's reactions decide what they do. Shown on Lighting ›
// Effects next to the reactions, and edited in its inspector.

import { clone, isObj, num } from '../lib/util.js';
import { fmtValue } from '../lib/format.js';
import {
  eventNameFor, rearmText, roundedAt, thresholdProblem, thresholdSide, thresholdState,
  thresholdText,
} from '../lib/bindings.js';
import {
  api, apiMaybe, append, btn, fill, guardUnsaved, h, icon, iconBtn, reportError, setProps, toast,
} from '../core.js';
import {
  badge, formRow, note, numberInput, poll, saveStateText, segmented, switchInput,
  textInput,
} from '../ui.js';
import { createSceneSaver } from '../data.js';
import { signalField } from './signal-browser.js';
import { messages } from '../lib/i18n.js';

const tr = messages('lighting.thresholds', {
  lineNow: '{line}, now {value}',
  testSend: 'Test: send {event}',
  theEvent: 'the event',
  useNamed: 'Use the signal event {event}',
  deleted: 'Deleted the signal event {event}',
  reactionsPlay: { one: '{n} reaction of this profile plays when {event} fires.', other: '{n} reactions of this profile play when {event} fires.' },
  rearmMargin: 'After firing, it fires again once the value {again}. This keeps a value hovering at the line from firing over and over.',
  rearmAt: 'After firing, it fires again as soon as the value is back on the other side: once it {again}.',
  rearm: 'After firing, it fires again as soon as the value is back on the other side.',
  title: 'Signal events',
  add: 'Add',
  addTitle: 'Fire an event when a value crosses a line',
  inEveryProfile: 'in every profile',
  unfinished: 'a signal event that isn’t complete',
  notTaken: 'signal events Candela didn’t take',
  notSavedYet: 'Not saved yet: {problem}',
  notSaved: 'Not saved: {message}',
  noSignalChosen: 'No signal chosen',
  empty: 'No signal events. Add one to fire an event when a value crosses a line, such as cpu_hot when the CPU passes 80 °C; a reaction can then flash the lights.',
  noEventName: 'No event name',
  noValueRightNow: 'No value right now',
  atMost: 'There can be at most {max} signal events.',
  undo: 'Undo',
  testFromTheWebsite: 'Test from the website',
  sent: 'Sent {event}',
  testFailed: 'Couldn’t send the test event',
  one: 'Signal event',
  test: 'Test',
  testTitle: 'Send the event now, as if the value had crossed the line',
  duplicateSignalEvent: 'Duplicate signal event',
  deleteSignalEvent: 'Delete signal event',
  pick: 'Pick or type a signal, e.g. cpu.temp',
  signal: 'Signal',
  firesWhenTheValueRises: 'Fires when the value rises above this',
  firesWhenTheValueFalls: 'Fires when the value falls below this',
  above: 'Above',
  below: 'Below',
  firesWhenTheValue: 'Fires when the value',
  'side.above': 'Rises above',
  'side.below': 'Falls below',
  'side.both': 'Either way',
  marginLabel: 'Margin: how far the value must come back before the event can fire again',
  eventExample: 'e.g. cpu_hot',
  eventName: 'Event name',
  firesWhenIt: 'Fires when it',
  margin: 'Margin',
  event: 'Event',
  eventHelp: 'Reactions use this name, like a game’s events.',
  used: 'Used',
  useThisSignalEvent: 'Use this signal event',
  now: 'Now',
  reactions: 'Reactions',
  sameEverywhere: 'Signal events are the same in every profile; each profile’s reactions decide what the lights do.',
  showThisReaction: 'Show this reaction',
  nothingReacts: 'Nothing in this profile reacts to {event} yet.',
  nameFirst: 'Give the event a name, then add a reaction to it.',
  addAReaction: 'Add a reaction',
});

/** A sensor-kind icon for a signal's unit, as on the Sensors page. */
const UNIT_ICON = { '°C': 's-temperature', '%': 's-load', W: 's-power', MHz: 's-clock', V: 's-voltage', A: 's-current', RPM: 'fan', rpm: 'fan' };
/** Most rules the service takes. */
const MAX_RULES = 64;

/**
 * The signal events of the service, for the layer editor of the linked effects.
 * ctx:
 * - signal: the page's AbortSignal;
 * - items(): the signals for the pickers; values(): their values now;
 * - head(title, tools): puts the inspector's head up and gives its title element;
 * - isSel(i) and select(i): the editor's selection (null: nothing);
 * - reactionsFor(event): [{ i, reaction, name }] of the profile that the event plays;
 *   addReaction(event) and selectReaction(i);
 * - saveState: the page's save-state element.
 * @param {Record<string, any>} ctx
 */
export function thresholdsEditor(ctx) {
  /** The rules as edited here, and the service's state of the ones it has (same order). */
  let rules = [];
  let status = [];
  let supported = false;
  const listEl = h('ul', { class: 'list', 'aria-label': tr('title') });
  const addBtn = btn(tr('add'), () => addRule(), { sm: true, icon: 'plus', title: tr('addTitle') });
  const panel = h('section', { class: 'panel', hidden: true },
    h('div', { class: 'panel-head' }, h('h2', {}, tr('title')), h('span', { class: 'hint' }, tr('inEveryProfile')), h('div', { class: 'tools' }, addBtn)),
    listEl);
  /** What shows a rule live: its row's line and the inspector's "Now". */
  const shown = new Map();
  let errorSlot = null;
  let lastError = null;
  let poller = null;

  const saver = createSceneSaver({
    url: '/api/thresholds',
    signal: ctx.signal,
    getBody: () => ({ thresholds: rules.map(clean) }),
    onState: (state, err) => {
      if (ctx.saveState) saveStateText(ctx.saveState, state);
      lastError = state === 'error' ? err : null;
      if (state === 'saved') poller?.now();
      showError();
    },
  });
  guardUnsaved(() => (rules.some((r) => thresholdProblem(r)) ? tr('unfinished')
    : saver.failed() ? tr('notTaken') : null), ctx.signal);
  window.addEventListener('pagehide', () => saver.beacon(), { signal: ctx.signal });

  /** A rule as the service takes it, without empty sides. */
  function clean(r) {
    const out = { enabled: r.enabled !== false, signal: String(r.signal || '').trim(), hysteresis: Math.max(0, num(r.hysteresis)), event: String(r.event || '').trim() };
    if (typeof r.above === 'number') out.above = r.above;
    if (typeof r.below === 'number') out.below = r.below;
    return out;
  }
  /** Saves every rule once they are all complete; until then, says what is missing. */
  function changed({ list = false } = {}) {
    if (list) renderList();
    ctx.onChange?.();
    if (rules.some((r) => thresholdProblem(r))) {
      saver.cancel();
      if (ctx.saveState) saveStateText(ctx.saveState, 'pending');
    } else saver.schedule();
    showError();
  }
  function showError() {
    if (!errorSlot?.isConnected) return;
    const r = rules.find((_, i) => ctx.isSel(i));
    const problem = r ? thresholdProblem(r) : '';
    errorSlot.hidden = !problem && !lastError;
    if (problem) fill(errorSlot, note(tr('notSavedYet', { problem }), 'warn'));
    else if (lastError) fill(errorSlot, note(tr('notSaved', { message: lastError.message }), 'bad'));
  }

  const unitOf = (name) => ctx.items().find((it) => it.value === name)?.unit || '';
  const withUnit = (v, unit) => `${fmtValue(v, unit)}${unit ? ` ${unit}` : ''}`;
  /** A rule in words: "cpu.temp rises above 80 °C". */
  const ruleLine = (r) => (r.signal ? `${r.signal} ${thresholdText(r, unitOf(r.signal))}` : tr('noSignalChosen'));

  /* ── The list ── */

  function renderList() {
    fill(listEl);
    shown.clear();
    if (!rules.length) {
      listEl.append(h('li', { class: 'list-empty' }, tr('empty')));
      return;
    }
    rules.forEach((r, i) => {
      const sub = h('span', { class: 'item-sub' });
      const li = h('li', { class: ['item', ctx.isSel(i) && 'sel', r.enabled === false && 'disabled'], dataset: { i: String(i) } });
      li.append(
        setProps(switchInput({
          checked: r.enabled !== false, label: tr('useNamed', { event: r.event || '' }).trim(),
          onChange: (v) => { r.enabled = v; li.classList.toggle('disabled', !v); changed(); if (ctx.isSel(i)) ctx.select(i); },
        }), { dataset: { role: 'switch' } }),
        h('button', { type: 'button', class: 'item-main', dataset: { role: 'main' }, 'aria-current': ctx.isSel(i) ? 'true' : null, onclick: () => ctx.select(i) },
          h('span', { class: 'th-glyph', 'aria-hidden': 'true' }, icon(UNIT_ICON[unitOf(r.signal)] || 'sensors')),
          h('span', { class: 'item-text' }, h('span', { class: 'item-title' }, r.event || tr('noEventName')), sub)),
        h('span', { class: 'item-tools' }, setProps(iconBtn('bolt', tr('testSend', { event: r.event || tr('theEvent') }), () => testRule(r), { disabled: !r.event }), { dataset: { role: 'test' } })));
      listEl.append(li);
      shown.set(r, { sub });
    });
    showLive();
  }

  /** The live parts: each row's line with the value now, and the inspector's state. */
  function showLive() {
    const values = ctx.values() || {};
    // The service's state follows its own list: only while that is the list shown.
    const fresh = !saver.busy() && status.length === rules.length;
    rules.forEach((r, i) => {
      const s = shown.get(r);
      if (!s) return;
      const unit = unitOf(r.signal);
      const v = values[r.signal];
      if (s.sub) s.sub.textContent = typeof v === 'number' ? tr('lineNow', { line: ruleLine(r), value: withUnit(v, unit) }) : ruleLine(r);
      if (s.now?.isConnected) {
        fill(s.now, typeof v === 'number' ? h('b', { class: 'tnum' }, withUnit(v, unit)) : h('span', { class: 'help' }, r.signal ? tr('noValueRightNow') : ''));
        const st = thresholdState(r, fresh ? status[i] : null, unit);
        if (fresh && r.signal && (typeof v === 'number' || r.enabled === false)) s.now.append(badge(st.text, st.kind));
      }
    });
  }

  /* ── Rules ── */

  /** A new rule on a signal that has a value now, near the top of its usual range. */
  function newRule() {
    const items = ctx.items();
    const values = ctx.values() || {};
    const has = (n) => typeof values[n] === 'number';
    const signal = ['cpu.temp', 'gpu.temp', 'aio.coolant_temp', 'gpu.hotspot'].find(has)
      || items.find((it) => Array.isArray(it.range) && has(it.value))?.value
      || items.find((it) => has(it.value))?.value || 'cpu.temp';
    const it = items.find((x) => x.value === signal);
    const range = Array.isArray(it?.range) ? it.range.map((x) => num(x)) : [0, has(signal) ? Math.max(1, Math.abs(values[signal]) * 2) : 100];
    return { enabled: true, signal, above: roundedAt(range, 0.8), hysteresis: roundedAt([0, range[1] - range[0]], 0.05), event: eventNameFor(signal, rules.map((r) => r.event)) };
  }
  function addRule() {
    if (rules.length >= MAX_RULES) { toast(tr('atMost', { max: MAX_RULES })); return; }
    rules.push(newRule());
    changed({ list: true });
    ctx.select(rules.length - 1);
  }
  function duplicateRule(i) {
    const copy = clone(rules[i]);
    const taken = rules.map((r) => r.event);
    let name = `${copy.event}_copy`;
    for (let k = 2; taken.includes(name); k++) name = `${copy.event}_copy_${k}`;
    copy.event = name;
    rules.splice(i + 1, 0, copy);
    changed({ list: true });
    ctx.select(i + 1);
  }
  function deleteRule(i) {
    const [gone] = rules.splice(i, 1);
    changed({ list: true });
    ctx.select(rules.length ? Math.min(i, rules.length - 1) : null);
    toast(tr('deleted', { event: gone.event || '' }).trim(), { action: { label: tr('undo'), run: () => { rules.splice(i, 0, gone); changed({ list: true }); ctx.select(i); } } });
  }
  async function testRule(r) {
    if (!r.event) return;
    try {
      await saver.flush();
      const v = ctx.values()?.[r.signal];
      await api.post('/api/events', { name: r.event.trim(), value: typeof v === 'number' ? v : num(r.above ?? r.below, 1), text: tr('testFromTheWebsite') });
      toast(tr('sent', { event: r.event }), { kind: 'ok', timeout: 1800 });
    } catch (e) { reportError(e, tr('testFailed')); }
  }

  /* ── The inspector ── */

  /** Fills the inspector's body with rule i; false when there is no such rule. */
  function inspector(body, i) {
    const r = rules[i];
    if (!r) return false;
    const title = ctx.head(r.event || tr('one'), [
      btn(tr('test'), () => testRule(r), { sm: true, icon: 'bolt', title: tr('testTitle') }),
      iconBtn('dup', tr('duplicateSignalEvent'), () => duplicateRule(i)),
      iconBtn('trash', tr('deleteSignalEvent'), () => deleteRule(i), { class: 'danger' }),
    ]);
    errorSlot = h('div', { hidden: true });
    const now = h('span', { class: 'inline th-now' });
    shown.set(r, { ...shown.get(r), now });
    const unit = () => unitOf(r.signal);
    const unitEls = [];
    const unitEl = () => { const el = h('span', { class: 'help' }, unit()); unitEls.push(el); return el; };

    const sig = h('input', { type: 'text', value: r.signal || '', placeholder: tr('pick'), 'aria-label': tr('signal') });
    const signalChanged = () => { for (const el of unitEls) el.textContent = unit(); update(); };
    const sigField = signalField(sig, ctx.items, { onPick: (it) => { r.signal = it.value; signalChanged(); } });
    sig.addEventListener('change', () => { r.signal = sig.value.trim(); signalChanged(); });

    // The value it fires at: above, below, or both (crossing either way, or a range).
    const aboveIn = numberInput({ value: r.above ?? '', step: 'any', label: tr('firesWhenTheValueRises'), onChange: (v) => { r.above = v; update(); } });
    const belowIn = numberInput({ value: r.below ?? '', step: 'any', label: tr('firesWhenTheValueFalls'), onChange: (v) => { r.below = v; update(); } });
    const aboveRow = formRow(tr('above'), h('span', { class: 'pair' }, aboveIn, unitEl()));
    const belowRow = formRow(tr('below'), h('span', { class: 'pair' }, belowIn, unitEl()));
    const showSides = (side) => {
      for (const el of aboveRow) el.hidden = side === 'below';
      for (const el of belowRow) el.hidden = side === 'above';
    };
    const sideSeg = segmented({
      label: tr('firesWhenTheValue'), value: thresholdSide(r) || 'above',
      options: [{ value: 'above', label: tr('side.above') }, { value: 'below', label: tr('side.below') }, { value: 'both', label: tr('side.both') }],
      onChange: (side) => {
        // The value it had stays; a side it gains starts at the same value (crossing it either way).
        const at = r.above ?? r.below ?? 0;
        if (side === 'below') delete r.above; else r.above ??= at;
        if (side === 'above') delete r.below; else r.below ??= at;
        aboveIn.value = r.above ?? '';
        belowIn.value = r.below ?? '';
        showSides(side);
        update();
      },
    });
    showSides(thresholdSide(r) || 'above');

    const rearm = h('p', { class: 'help' });
    const margin = numberInput({ value: num(r.hysteresis), min: 0, step: 'any', label: tr('marginLabel'), onChange: (v) => { r.hysteresis = v; update(); } });
    const event = textInput({ value: r.event || '', live: true, maxlength: 128, placeholder: tr('eventExample'), label: tr('eventName'), onChange: (v) => { r.event = v.trim(); title.textContent = r.event || tr('one'); update(); } });
    const form = h('div', { class: 'form' });
    append(form, [
      formRow(tr('signal'), sigField.el),
      formRow(tr('firesWhenIt'), sideSeg),
      aboveRow, belowRow,
      formRow(tr('margin'), h('div', { class: 'stack th-margin' }, h('span', { class: 'pair' }, margin, unitEl()), rearm)),
      formRow(tr('event'), event, tr('eventHelp')),
      formRow(tr('used'), h('label', { class: 'switch-row' }, switchInput({ checked: r.enabled !== false, label: tr('useThisSignalEvent'), onChange: (v) => { r.enabled = v; update(); } }), h('span', {}, tr('useThisSignalEvent')))),
      formRow(tr('now'), now),
    ]);
    const reactions = h('div', { class: 'stack' });
    body.append(errorSlot, form, h('div', { class: 'insp-sub' }, h('h3', {}, tr('reactions'))), reactions,
      h('p', { class: 'help' }, tr('sameEverywhere')));

    function renderReactions() {
      fill(reactions);
      const list = r.event ? ctx.reactionsFor(r.event) : [];
      if (list.length) {
        reactions.append(h('div', { class: 'inline wrap' }, list.map(({ i: k, reaction, name }) => btn(`${reaction.event} · ${name}`, () => ctx.selectReaction(k), { sm: true, title: tr('showThisReaction') }))));
      }
      reactions.append(h('p', { class: 'help' }, list.length
        ? tr('reactionsPlay', { n: list.length, event: r.event })
        : r.event ? tr('nothingReacts', { event: r.event }) : tr('nameFirst')),
      h('div', {}, btn(tr('addAReaction'), () => ctx.addReaction(r.event), { sm: true, icon: 'plus', disabled: !r.event })));
    }
    /** The texts that follow the rule, and its row in the list; after an edit, a save. */
    function update({ save = true } = {}) {
      const u = unit();
      const again = rearmText(r, u);
      rearm.textContent = num(r.hysteresis) > 0
        ? tr('rearmMargin', { again })
        : again ? tr('rearmAt', { again }) : tr('rearm');
      const row = listEl.querySelector(`li[data-i="${i}"]`);
      if (row) {
        row.querySelector('.item-title').textContent = r.event || tr('noEventName');
        row.classList.toggle('disabled', r.enabled === false);
        const sw = /** @type {HTMLInputElement | null} */ (row.querySelector('input.switch'));
        if (sw) sw.checked = r.enabled !== false;
        const glyph = row.querySelector('.th-glyph');
        if (glyph) fill(glyph, icon(UNIT_ICON[u] || 'sensors'));
        const test = /** @type {HTMLButtonElement | null} */ (row.querySelector('[data-role="test"]'));
        if (test) { test.disabled = !r.event; test.setAttribute('aria-label', tr('testSend', { event: r.event || tr('theEvent') })); }
      }
      renderReactions();
      if (save) changed(); else showError();
      showLive();
    }
    update({ save: false });
    return true;
  }

  /** The service's rules, and from then on their state every 2 s while the page shows. */
  async function start() {
    const res = await apiMaybe('/api/thresholds').catch(() => null);
    if (ctx.signal.aborted) return;
    supported = isObj(res) && Array.isArray(res.thresholds);
    panel.hidden = !supported;
    if (!supported) return;
    rules = res.thresholds.filter(isObj).map((r) => ({ ...r }));
    status = Array.isArray(res.status) ? res.status : [];
    renderList();
    poller = poll(async () => {
      if (!rules.length) return;
      const next = await api.get('/api/thresholds').catch(() => null);
      if (ctx.signal.aborted || !isObj(next)) return;
      status = Array.isArray(next.status) ? next.status : [];
      showLive();
    }, 2000, ctx.signal);
  }

  /**
   * Adds a rule on a reading that has a value now, without selecting it (the
   * reaction picker makes a reaction to it): the rule, or null at the limit.
   */
  function addQuiet() {
    if (rules.length >= MAX_RULES) { toast(tr('atMost', { max: MAX_RULES })); return null; }
    const r = newRule();
    rules.push(r);
    changed({ list: true });
    return r;
  }

  /**
   * The rule `ready` describes (a ready-made one such as "On the beat"), added
   * without selecting it unless it is there: the rule, or null at the limit.
   */
  function addReady(ready) {
    const had = rules.find((r) => r.signal === ready.signal && r.event === ready.event);
    if (had) return had;
    if (rules.length >= MAX_RULES) { toast(tr('atMost', { max: MAX_RULES })); return null; }
    const r = { enabled: true, ...clone(ready) };
    rules.push(r);
    changed({ list: true });
    return r;
  }

  return {
    panel, listEl, start, inspector, renderList, showLive, addQuiet, addReady,
    get rules() { return rules; },
    get supported() { return supported; },
    /** The events of the rules, for the reaction picker: [{value, label}]. */
    events: () => rules.filter((r) => r.event).map((r) => ({ value: r.event, label: ruleLine(r) })),
    /** The rule that fires `event`, and where it is. */
    find: (event) => { const i = rules.findIndex((r) => r.event && r.event === event); return i < 0 ? null : { i, rule: rules[i], text: ruleLine(rules[i]) }; },
    flush: () => saver.flush(),
  };
}
