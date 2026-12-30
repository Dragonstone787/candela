// The items of a metrics layer, in the On-screen display page's inspector
// (inspector.js): one line each (the grip, the name, a small tag of its group,
// marks for a style or rules of its own, edit and remove; the description in
// its tooltip), reordered by dragging the grip or with its arrow keys; the
// editor of an item's label, unit, style and rules opens under its line. Add
// opens the signal browser; "Or by name" takes a signal's name. Presets puts in a
// ready-made list.

import { debounce, isObj, uid } from '../../lib/util.js';
import { messages } from '../../lib/i18n.js';
import { metricName } from '../../lib/reading-names.js';
import { signalOptions } from '../../lib/signals.js';
import { isLinked, ITEM_PRESETS, metricEntry, moveItem, opName, packEntry, presetShown, RULE_OPS, ruleText, withPreset } from '../../lib/osd.js';
import { btn, h, icon, iconBtn, toast } from '../../core.js';
import { colorField, numberInput, selectInput } from '../../ui.js';
import { noteSignalUse, openSignalBrowser, signalField } from '../../editors/signal-browser.js';
import { copyName, setActions } from '../../kit/menu.js';
import '../../kit/button.js';
import '../../kit/help.js';

/** The words it shows, in one place for translations. */
const t = messages('osd.items', {
  items: 'Items',
  help: 'Drag an item by its grip to change the order, or use the arrow keys on it. Neighbours of one group share a row (FPS, GPU, CPU, RAM); a signal, the 1% and 0.1% lows and the frame-time graph get rows of their own. A built-in metric with a label of its own starts a row, which the next ones of its group join. Hover an item for what it is.',
  about: 'About {name}',
  list: 'What it shows, in order',
  add: 'Add',
  addLabel: 'Add a metric or a signal',
  addTitle: 'Add to the layer',
  presets: 'Presets',
  presetsLabel: 'Ready-made lists of items',
  'preset.fps': 'Only the frame rate',
  'preset.compact': 'Compact',
  'preset.compactDetail': 'Frame rate, temperatures',
  'preset.line': 'One line',
  'preset.lineDetail': 'Side by side, for an edge of the screen',
  'preset.standard': 'Standard',
  'preset.standardDetail': 'With loads and RAM',
  'preset.full': 'Full',
  'preset.fullDetail': 'With lows, a graph, clocks and power',
  presetSet: 'Items: {name}',
  byName: 'Or by name: wt.speed…',
  byNameLabel: 'A signal by name',
  empty: 'Empty',
  moveHelp: 'Use the arrow keys to move it up or down.',
  move: 'Move {name}',
  moveTitle: 'Drag to move',
  edit: 'Style and rules of {name}',
  editTitle: 'Style and rules',
  remove: 'Remove {name}',
  removeTitle: 'Remove',
  moveUp: 'Move up',
  moveDown: 'Move down',
  ownStyle: 'Own style',
  rules: { one: '{n} rule', other: '{n} rules' },
  signal: 'Signal',
  kept: 'Kept',
  keptText: 'Candela keeps it in the file and leaves it out here.',
  newer: 'An entry of a newer Candela',
  builtins: 'Built-in metrics',
  frameRate: 'Frame rate',
  inLayer: 'In the layer',
  // The editor.
  label: 'Label',
  unit: 'Unit',
  unitNone: 'None',
  decimals: 'Decimals',
  auto: 'Auto',
  style: 'Style',
  aboutStyle: 'Linked texts follow the text style (Display settings); unlinked, a text has a colour of its own.',
  aboutGraphStyle: 'Linked, the line takes the values’ colour (Display settings).',
  'look.label_color': 'Label',
  'look.value_color': 'Value',
  'look.unit_color': 'Unit',
  line: 'Line',
  colourOf: '{name} colour',
  valueSize: 'Value size',
  labelSize: 'Label size',
  sizeLabel: '{name} in pixels',
  weight: 'Weight',
  linkedWeight: 'Linked ({weight})',
  bold: 'Bold',
  normal: 'Normal',
  bolds: 'bold',
  normals: 'normal',
  linked: '{name}: linked to the text style',
  linkedTitle: 'Linked to the text style; press for a colour of its own',
  ownTitle: 'Its own colour; press to link it to the text style again',
  // Rules.
  rulesHead: 'Rules',
  aboutRules: 'Change colours while the value is above, below or at a number, such as a red speed above 1000. The first that holds wins.',
  addRule: 'Add rule',
  whenValue: 'When the value is',
  whenSlowest: 'When its slowest frame is',
  elseWhen: 'Else when',
  ruleOp: 'Rule {n}: comparison',
  ruleValue: 'Rule {n}: value',
  ruleColour: 'Rule {n}: {name} colour',
  ruleChanges: 'Rule {n} changes the {name} colour',
  ruleWeight: 'Rule {n}: weight',
  weightAsIs: 'Weight as is',
  removeRule: 'Remove rule {n}',
  removeRuleTitle: 'Remove the rule',
});

/** The groups of the built-in metrics, in the order the browser lists them. */
const GROUPS = ['FPS', 'GPU', 'CPU', 'RAM'];
const STYLE_FIELDS = ['label_color', 'value_color', 'unit_color'];

/** What a metric entry is called in the list. */
function entryName(e) {
  if (e.kind === 'builtin') return e.label || metricName(e.def.name) || e.id;
  if (e.kind === 'signal') return e.label || e.signal;
  return t('newer');
}

/**
 * The Items section of a metrics layer.
 * @param {any} ctx  The page's.
 * @param {any} l  The layer.
 * @param {Set<string>} open  Items whose editor is open (`<layer>:<index>`).
 * @param {() => void} rerender  Draws the inspector again.
 */
export function itemsSection(ctx, l, open, rerender) {
  const list = Array.isArray(l.metrics) ? l.metrics : [];
  const max = ctx.data()?.limits?.metrics ?? 32;
  const ol = h('ol', { class: 'osd-metrics osdp-items', 'aria-label': t('list') });
  const moveHelpId = uid('osdmv');
  // Saved, and drawn again at once, also with the focus in the list (the inspector waits for it to leave otherwise).
  const saveList = (next) => ctx.saveLayer((x) => { x.metrics = next; return x; });
  const setList = (next) => { const p = ctx.saveLayer((x) => { x.metrics = next; return x; }); rerender(); return p; };
  const signals = () => ctx.signals();
  const signalItems = () => signalOptions(signals(), ctx.games());
  const signalUnit = (name) => {
    const s = signals();
    const c = Array.isArray(s?.catalog) ? s.catalog.find((x) => x.name === name) : null;
    if (c) return c.unit || '';
    const r = Array.isArray(s?.sensors) ? s.sensors.find((x) => x.name === name) : null;
    return r?.unit || '';
  };
  /** The built-in metrics for the browser, before the signals. */
  const builtinItems = () => {
    const have = new Set(list.filter((m) => typeof m === 'string'));
    const catalog = ctx.catalog();
    const order = [...GROUPS, ...new Set(catalog.map((d) => d.group))].filter((x, k, a) => a.indexOf(x) === k);
    return order.flatMap((g) => catalog.filter((d) => d.group === g).map((d) => ({
      value: d.id, title: metricName(d.name), label: metricName(d.description), detail: have.has(d.id) ? t('inLayer') : d.unit || '',
      section: t('builtins'), category: g === 'FPS' ? t('frameRate') : g, builtin: d.id,
    })));
  };

  list.forEach((m, i) => ol.append(itemRow(m, i)));
  if (!list.length) ol.append(h('li', { class: 'osd-empty muted' }, t('empty')));
  const addBtn = btn(t('add'), () => {
    openSignalBrowser(addBtn, () => [...builtinItems(), ...signalItems()], {
      title: t('addTitle'),
      onPick: (it) => setList([...list, it.builtin ? it.builtin : { signal: it.value }]),
    });
  }, { sm: true, icon: 'plus', disabled: list.length >= max });
  addBtn.setAttribute('aria-label', t('addLabel'));
  // The ready-made lists, the one shown now marked.
  const shown = presetShown(l, ctx.catalog());
  const presets = h('cd-menu', { placement: 'bottom-end' }, h('cd-button', { small: true, icon: 'layout', label: t('presets'), title: t('presetsLabel'), dataset: { role: 'presets' } }));
  /** @type {any} */ (presets).label = t('presetsLabel');
  /** @type {any} */ (presets).items = ITEM_PRESETS.map((p) => ({
    label: t(/** @type {any} */ (`preset.${p.id}`)), detail: p.id === 'fps' ? '' : t(/** @type {any} */ (`preset.${p.id}Detail`)), checked: p.id === shown, radio: true,
    run: () => {
      if (p.id === presetShown(ctx.layer(), ctx.catalog())) return;
      open.clear();
      const saved = ctx.saveLayer((x) => withPreset(x, p, ctx.catalog()), { step: true });
      rerender();
      const at = ctx.edits();
      // Undone from the message only while it is the last change.
      saved?.then((ok) => {
        if (ok) toast(t('presetSet', { name: t(/** @type {any} */ (`preset.${p.id}`)) }), { kind: 'ok', undo: () => { if (ctx.edits() === at) ctx.undo(); } });
      });
    },
  }));
  const sigInput = h('input', { type: 'text', placeholder: t('byName'), 'aria-label': t('byNameLabel'), disabled: list.length >= max });
  const addSignal = () => {
    const name = sigInput.value.trim();
    if (!name) { sigInput.focus(); return; }
    sigInput.value = '';
    noteSignalUse(name);
    setList([...list, { signal: name }]);
  };
  sigInput.addEventListener('keydown', (e) => { if (e.key === 'Enter' && sigInput.getAttribute('aria-activedescendant') === null) { e.preventDefault(); addSignal(); } });
  sigInput.addEventListener('focus', () => { if (!signals()) ctx.refreshSignals(); });
  const field = signalField(sigInput, signalItems, { onPick: () => addSignal() });
  return h('section', { class: 'osdp-sec', dataset: { sec: 'items' } },
    h('div', { class: 'osdp-sec-head' }, h('h3', {}, t('items')), h('cd-help', { label: t('about', { name: t('items') }), text: t('help') }),
      h('span', { class: 'osdp-sec-tools' }, presets, addBtn)),
    ol,
    h('p', { class: 'vh', id: moveHelpId }, t('moveHelp')),
    h('div', { class: 'inline osd-add-signal' }, field.el));

  function itemRow(m, i) {
    const e = metricEntry(m, ctx.catalog());
    const name = entryName(e);
    const openKey = `${l.id}:${i}`;
    const isOpen = open.has(openKey);
    const toggle = () => { if (open.has(openKey)) open.delete(openKey); else open.add(openKey); rerender(); };
    const move = (d) => {
      if (i + d < 0 || i + d >= list.length) return;
      const refocus = row.contains(document.activeElement);
      open.clear();
      setList(moveItem(list, i, i + d));
      // The keys go on moving the same item.
      if (refocus) /** @type {HTMLElement | null} */ (document.querySelector(`.osds-insp .osdp-item[data-i="${i + d}"] .osd-grip`))?.focus();
    };
    const remove = () => { open.clear(); setList(list.filter((_, j) => j !== i)); };
    const grip = h('button', { type: 'button', class: 'icon-btn sm osd-grip', 'aria-label': t('move', { name }), 'aria-describedby': moveHelpId, title: t('moveTitle') }, icon('grip'));
    // One line: the name, marks for its own style and rules, a small tag of its group; the description in the tooltip.
    const sub = e.kind === 'builtin' ? metricName(e.def.description || '') : e.kind === 'signal' ? e.signal : t('keptText');
    const row = h('li', { class: ['osd-metric', 'osdp-item', e.kind === 'other' && 'other', isOpen && 'open'], dataset: { i: String(i) }, title: sub }, grip,
      h('div', { class: 'osd-m-text' }, h('span', { class: 'osd-m-name' }, name)));
    const chips = h('span', { class: 'osdp-item-chips' });
    if (e.kind !== 'other') {
      if (!isLinked(e.style)) chips.append(h('span', { class: 'osds-imark own', title: t('ownStyle'), role: 'img', 'aria-label': t('ownStyle') }, icon('unlink')));
      if (e.rules?.length) {
        const n = t('rules', { n: e.rules.length });
        chips.append(h('span', { class: 'osds-imark', title: n, role: 'img', 'aria-label': n }, icon('bolt'), h('span', { 'aria-hidden': 'true' }, String(e.rules.length))));
      }
      chips.append(h('span', { class: 'osds-tag' }, e.kind === 'builtin' ? e.def.group : t('signal')));
    } else chips.append(h('span', { class: 'osds-tag' }, t('kept')));
    row.append(chips);
    const tools = h('span', { class: 'osdp-item-tools' });
    if (e.kind !== 'other') {
      const edit = iconBtn('edit', t('edit', { name }), toggle, { title: t('editTitle') });
      edit.setAttribute('aria-expanded', String(isOpen));
      tools.append(edit);
    }
    tools.append(iconBtn('trash', t('remove', { name }), remove, { class: 'danger', title: t('removeTitle') }));
    row.append(tools);
    if (isOpen && e.kind !== 'other') row.append(itemEditor(e, (next) => saveList(list.map((x, j) => (j === i ? packEntry(next) : x)))));
    setActions(row, { name, items: () => [
      ...(e.kind !== 'other' ? [{ label: t('editTitle'), icon: 'edit', run: toggle }] : []),
      { label: t('moveUp'), icon: 'up', disabled: i === 0, run: () => move(-1) },
      { label: t('moveDown'), icon: 'down', disabled: i === list.length - 1, run: () => move(1) },
      copyName(name),
      { separator: true },
      { label: t('removeTitle'), icon: 'trash', danger: true, run: remove },
    ] });
    grip.addEventListener('keydown', (ev) => {
      const d = ev.key === 'ArrowUp' ? -1 : ev.key === 'ArrowDown' ? 1 : 0;
      if (!d || ev.altKey || ev.ctrlKey || ev.metaKey) return;
      ev.preventDefault();
      move(d);
    });
    grip.addEventListener('pointerdown', (ev) => dragRow(ev, row, grip));
    return row;
  }

  /**
   * Drags an item by its grip; the order is saved on release. The row moves in the
   * list as the pointer passes the others' middles.
   */
  function dragRow(ev, row, grip) {
    if (ev.button !== 0) return;
    ev.preventDefault();
    grip.focus({ preventScroll: true });
    const startY = ev.clientY;
    let moved = false;
    row.classList.add('dragging');
    const life = new AbortController();
    const onMove = (e) => {
      if (e.pointerId !== ev.pointerId) return;
      if (!moved && Math.abs(e.clientY - startY) < 4) return;
      moved = true;
      e.preventDefault();
      const others = [...ol.children].filter((x) => x !== row && x.classList.contains('osd-metric'));
      const before = others.find((x) => { const r = x.getBoundingClientRect(); return e.clientY < r.top + r.height / 2; });
      if (before) { if (row.nextElementSibling !== before) ol.insertBefore(row, before); } else if (ol.lastElementChild !== row) ol.append(row);
    };
    const end = (e, cancelled = false) => {
      if (e.pointerId !== ev.pointerId) return;
      life.abort();
      row.classList.remove('dragging');
      if (!moved) return;
      if (cancelled) { rerender(); return; }
      const order = [...ol.children].filter((x) => x.classList.contains('osd-metric')).map((x) => Number(/** @type {HTMLElement} */ (x).dataset.i));
      if (order.some((j, k) => j !== k)) { open.clear(); setList(order.map((j) => list[j])); } else rerender();
    };
    window.addEventListener('pointermove', onMove, { signal: life.signal, passive: false });
    window.addEventListener('pointerup', (e) => end(e), { signal: life.signal });
    window.addEventListener('pointercancel', (e) => end(e, true), { signal: life.signal });
    ctx.signal.addEventListener('abort', () => life.abort(), { once: true, signal: life.signal });
  }

  /** Label, unit, decimals, style and rules of one item. */
  function itemEditor(e, commit) {
    const cur = structuredClone(e);
    const own = isObj(cur.style) ? { ...cur.style } : {};
    const base = ctx.style();
    const put = () => commit({ ...cur, style: own });
    const wrap = h('div', { class: 'osdp-editor' });

    // What it says.
    const fields = h('div', { class: 'osdp-fields' });
    // The row's label; the frame-time graph (`row: null`) has none.
    const rowLabel = e.kind === 'builtin' ? (e.def.row === undefined ? e.def.group : e.def.row) : e.signal;
    if (rowLabel !== null) {
      const label = h('input', { type: 'text', value: cur.label || '', maxlength: 32, placeholder: rowLabel, 'aria-label': t('label'), spellcheck: 'false', autocomplete: 'off' });
      label.addEventListener('change', () => { cur.label = label.value.trim(); put(); });
      fields.append(h('label', { class: 'osdp-field osds-grow' }, h('span', {}, t('label')), label));
    }
    if (e.kind === 'signal') {
      const unit = h('input', { type: 'text', value: cur.unit || '', maxlength: 16, placeholder: signalUnit(e.signal) || t('unitNone'), 'aria-label': t('unit'), spellcheck: 'false', autocomplete: 'off', class: 'osds-short' });
      unit.addEventListener('change', () => { cur.unit = unit.value.trim(); put(); });
      const decimals = selectInput({
        label: t('decimals'), value: typeof cur.decimals === 'number' ? String(cur.decimals) : '',
        options: [{ value: '', label: t('auto') }, ...[0, 1, 2, 3].map((d) => ({ value: String(d), label: String(d) }))],
        onChange: (v) => { if (v === '') delete cur.decimals; else cur.decimals = Number(v); put(); },
        cls: 'compact',
      });
      fields.append(h('label', { class: 'osdp-field' }, h('span', {}, t('unit')), unit), h('label', { class: 'osdp-field' }, h('span', {}, t('decimals')), decimals));
    }
    if (fields.childElementCount) wrap.append(fields);

    // Its look: each text linked to the text style, or its own. The frame-time
    // graph is a line in the value colour.
    const graph = e.kind === 'builtin' && e.id === 'frame_graph';
    const looks = h('div', { class: 'osdp-looks' });
    const saveSoon = debounce(put, 300);
    for (const k of graph ? ['value_color'] : STYLE_FIELDS) {
      const name = graph ? t('line') : t(`look.${k}`);
      const linked = own[k] == null;
      const color = colorField(own[k] || base[k] || '#ffffff', (v) => { own[k] = v; saveSoon(); }, { label: t('colourOf', { name }) });
      color.classList.toggle('linked', linked);
      for (const inp of color.querySelectorAll('input')) /** @type {HTMLInputElement} */ (inp).disabled = linked;
      const link = linkToggle(linked, name, (nowLinked) => { if (nowLinked) delete own[k]; else own[k] = base[k] || '#ffffff'; put(); });
      looks.append(h('div', { class: 'osdp-look' }, h('span', { class: 'osdp-look-name' }, name), link, color));
    }
    const sizeField = (k, name) => {
      const input = numberInput({ value: own[k] ?? '', min: 8, max: 48, step: 0.5, nullable: true, label: t('sizeLabel', { name }), placeholder: String(base[k] ?? ''), cls: 'osdp-size', onChange: (v) => { if (v == null) delete own[k]; else own[k] = v; put(); } });
      return h('label', { class: 'osdp-field' }, h('span', {}, name), input);
    };
    const bold = selectInput({
      label: t('weight'), value: own.bold == null ? '' : own.bold ? 'bold' : 'normal', cls: 'compact',
      options: [{ value: '', label: t('linkedWeight', { weight: base.bold ? t('bolds') : t('normals') }) }, { value: 'bold', label: t('bold') }, { value: 'normal', label: t('normal') }],
      onChange: (v) => { if (v === '') delete own.bold; else own.bold = v === 'bold'; put(); },
    });
    if (!graph) looks.append(h('div', { class: 'osdp-fields' }, sizeField('value_size', t('valueSize')), sizeField('label_size', t('labelSize')), h('label', { class: 'osdp-field' }, h('span', {}, t('weight')), bold)));
    wrap.append(h('div', { class: 'osdp-sub-head' }, h('h4', {}, t('style')), h('cd-help', { label: t('about', { name: t('style') }), text: graph ? t('aboutGraphStyle') : t('aboutStyle') })), looks);

    // Rules: the first that holds changes colours. Each in two lines: when, then what changes.
    const rules = Array.isArray(cur.rules) ? cur.rules.map((r) => ({ ...r, style: { ...(r.style || {}) } })) : [];
    const putRules = () => { cur.rules = rules; put(); };
    const saveRules = debounce(putRules, 300);
    const ruleList = h('div', { class: 'osdp-rules' });
    const unitText = e.kind === 'builtin' ? e.def.unit || '' : cur.unit || signalUnit(e.signal);
    rules.forEach((r, j) => {
      const n = j + 1;
      const op = selectInput({ label: t('ruleOp', { n }), value: r.op, options: RULE_OPS.map(([o]) => ({ value: o, label: opName(o) })), cls: 'compact', onChange: (v) => { r.op = v; putRules(); } });
      const val = numberInput({ value: r.value, step: 'any', label: t('ruleValue', { n }), cls: 'osdp-rule-n', onChange: (v) => { r.value = v; putRules(); } });
      const ruleColor = (k, name) => {
        const set = r.style[k] != null;
        const cf = colorField(r.style[k] || '#ff4040', (v) => { r.style[k] = v; saveRules(); }, { label: t('ruleColour', { n, name: name.toLowerCase() }), compact: true });
        const tg = h('input', { type: 'checkbox', checked: set, 'aria-label': t('ruleChanges', { n, name: name.toLowerCase() }) });
        tg.addEventListener('change', () => { if (tg.checked) r.style[k] = r.style[k] || '#ff4040'; else delete r.style[k]; putRules(); });
        cf.classList.toggle('linked', !set);
        return h('label', { class: 'osdp-rule-col' }, tg, h('span', {}, name), cf);
      };
      const rb = selectInput({
        label: t('ruleWeight', { n }), value: r.style.bold == null ? '' : r.style.bold ? 'bold' : 'normal', cls: 'compact',
        options: [{ value: '', label: t('weightAsIs') }, { value: 'bold', label: t('bold') }, { value: 'normal', label: t('normal') }],
        onChange: (v) => { if (v === '') delete r.style.bold; else r.style.bold = v === 'bold'; putRules(); },
      });
      ruleList.append(h('div', { class: 'osdp-rule', title: ruleText(r, unitText) },
        h('div', { class: 'osdp-rule-if' },
          h('span', { class: 'osdp-rule-when' }, j === 0 ? (graph ? t('whenSlowest') : t('whenValue')) : t('elseWhen')),
          op, val, unitText ? h('span', { class: 'muted' }, unitText) : null,
          iconBtn('trash', t('removeRule', { n }), () => { rules.splice(j, 1); putRules(); rerender(); }, { class: 'danger', title: t('removeRuleTitle') })),
        h('div', { class: ['osdp-rule-then', graph && 'one'] }, ...(graph ? [ruleColor('value_color', t('line'))]
          : [ruleColor('value_color', t('look.value_color')), ruleColor('label_color', t('look.label_color')), ruleColor('unit_color', t('look.unit_color')), rb]))));
    });
    const addRule = btn(t('addRule'), () => { rules.push({ op: '>', value: rules.at(-1)?.value ?? 0, style: { value_color: '#ff4040' } }); putRules(); rerender(); }, { sm: true, icon: 'plus', disabled: rules.length >= 8 });
    wrap.append(h('div', { class: 'osdp-sub-head' }, h('h4', {}, t('rulesHead')), h('cd-help', { label: t('about', { name: t('rulesHead') }), text: t('aboutRules') }), addRule),
      ...(rules.length ? [ruleList] : []));
    return wrap;
  }

  /** A button that links a text to the text style or gives it its own look. */
  function linkToggle(linked, name, onChange) {
    const b = h('button', {
      type: 'button', class: ['icon-btn', 'sm', 'osdp-link', linked && 'on'], 'aria-pressed': String(linked),
      'aria-label': t('linked', { name }), title: linked ? t('linkedTitle') : t('ownTitle'),
    }, icon(linked ? 'link' : 'unlink'));
    b.addEventListener('click', () => onChange(!linked));
    return b;
  }
}
