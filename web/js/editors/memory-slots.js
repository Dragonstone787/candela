// Memory slots: which RAM stick sits in which slot of the board, and how the sticks
// are turned in the drawing (like the DRAM view in iCUE).

import { clamp, clone, debounce, isObj, num } from '../lib/util.js';
import { EDGE_COLORS } from '../lib/color.js';
import { fill, h, iconBtn, reportError, store, toast } from '../core.js';
import { note, saveStateText, segmented, selectInput } from '../ui.js';
import { putSetup } from '../data.js';
import { cachedDrawing, getDrawing, highlight } from '../drawings.js';
import { messages } from '../lib/i18n.js';

const tr = messages('devices.memory', {
  upright: 'Upright',
  slots: 'Memory slots',
  sticks: 'Sticks in slot order',
  turn: 'Turn the sticks',
  turned: 'Turned {t}° clockwise',
  uprightTitle: 'Upright, the first slot on the left',
  help: 'Put each stick in the slot it sits in on the board: drag it onto another slot, or pick the slot in the list. Zones and effects follow the slots, from the first. Identify lights one stick so you can tell them apart.',
  onBoard: 'Slots on the board',
  drawing: 'Drawing',
  slot: 'Slot {k}',
  move: 'Move {stick} to {slot}',
  slotEmpty: '{slot}: empty',
  empty: 'Empty',
  swap: 'Swap {a} with {b}',
  stickTitle: 'Drag onto another slot, or click it and then the slot',
  zoneLeft: 'Zone {zone} · Left to another program',
  slotOf: 'Slot of {name}',
  swapWith: '{slot} (swap with {n})',
  identify: 'Identify {name}',
  lit: '{name} lights up for 5 seconds.',
  lightFailed: 'Couldn\'t light the stick',
  notApplied: 'Not applied.',
  none: 'No sticks found: nothing to place.',
  stickPicked: '{stick} in {slot}, picked: choose a slot',
  stickIn: '{stick} in {slot}',
  zoneLeds: { one: 'Zone {zone} · {n} LED', other: 'Zone {zone} · {n} LEDs' },
});

const turns = () => [[0, tr('upright')], [90, '90°'], [180, '180°'], [270, '270°']];

/** The memory slot names of a board on this PC whose drawing is loaded, if it has `n` slots. */
function boardSlotNames(n) {
  for (const b of store.devices || []) {
    if (b.info?.kind !== 'motherboard') continue;
    const slots = (cachedDrawing(b.id)?.slots || []).filter((s) => s.kind === 'memory');
    if (slots.length === n) return slots.map((s) => String(s.name).replace(/^DIMM_/, ''));
  }
  return null;
}

/** The `memory_slots` setup of a memory device: slot count, each stick's slot, the turn. */
export function memorySlots(d, setup, signal, onChanged) {
  const lim = isObj(setup.limits) ? setup.limits : {};
  const maxSlots = clamp(num(lim.max_slots, 16), 1, 64);
  const sticks = (Array.isArray(lim.sticks) ? lim.sticks : []).filter((s) => isObj(s) && s.id);
  const value = clone(isObj(setup.value) ? setup.value : {});
  value.slots = clamp(num(value.slots, Math.max(4, sticks.length)), Math.max(1, sticks.length), maxSlots);
  value.rotation = turns().some(([t]) => t === num(value.rotation)) ? num(value.rotation) : 0;
  if (!isObj(value.sticks)) value.sticks = {};
  // Every stick in a slot: the ones without one take the first free slots.
  for (const s of sticks) {
    const at = num(value.sticks[s.id], 0);
    if (at < 1 || at > value.slots) delete value.sticks[s.id];
  }
  for (const s of sticks) {
    if (value.sticks[s.id]) continue;
    const used = new Set(Object.values(value.sticks).map(Number));
    for (let k = 1; k <= value.slots; k++) if (!used.has(k)) { value.sticks[s.id] = k; break; }
  }

  const box = h('section', { class: 'card pad mem-setup' });
  const state = h('span', { class: 'save-state', role: 'status' });
  const errBox = h('div', { 'aria-live': 'polite' });
  const slotsEl = h('div', { class: 'mem-slots', role: 'list', 'aria-label': tr('slots') });
  const listEl = h('ol', { class: 'mem-list', 'aria-label': tr('sticks') });
  const countSel = h('span');
  const turnSeg = segmented({
    label: tr('turn'), name: `mem-turn-${d.id}`, value: value.rotation,
    options: turns().map(([t, label]) => ({ value: t, label, title: t ? tr('turned', { t }) : tr('uprightTitle') })),
    onChange: (t) => { value.rotation = Number(t); changed(); },
  });
  box.append(
    h('div', { class: 'card-h' }, h('h3', {}, tr('slots')), state),
    h('p', { class: 'help' }, tr('help')),
    h('div', { class: 'mem-controls' },
      h('label', { class: 'mem-field' }, h('span', { class: 'lab' }, tr('onBoard')), countSel),
      h('div', { class: 'mem-field' }, h('span', { class: 'lab' }, tr('drawing')), turnSeg)),
    slotsEl, listEl, errBox);

  let picked = null;
  const slotOf = (id) => num(value.sticks[id], 0);
  const stickIn = (k) => sticks.find((s) => slotOf(s.id) === k) || null;
  const colorOf = (s) => EDGE_COLORS[sticks.indexOf(s) % EDGE_COLORS.length];
  const ordered = () => [...sticks].sort((a, b) => slotOf(a.id) - slotOf(b.id));

  /** Puts stick `id` in slot `k`, swapping with the stick there. */
  function moveTo(id, k) {
    const from = slotOf(id);
    if (!from || from === k) return;
    const other = stickIn(k);
    value.sticks[id] = k;
    if (other) value.sticks[other.id] = from;
    picked = null;
    changed();
    render();
  }

  function render() {
    const names = boardSlotNames(value.slots);
    const slotName = (k) => (names ? names[k - 1] : tr('slot', { k }));
    fill(countSel, selectInput({
      label: tr('onBoard'), value: value.slots,
      options: Array.from({ length: maxSlots - Math.max(1, sticks.length) + 1 }, (_, i) => {
        const n = Math.max(1, sticks.length) + i;
        return { value: n, label: String(n) };
      }),
      onChange: (v) => {
        value.slots = Number(v);
        // Sticks past the last slot move to the first free ones.
        for (const s of sticks) if (slotOf(s.id) > value.slots) delete value.sticks[s.id];
        for (const s of sticks) {
          if (value.sticks[s.id]) continue;
          for (let k = 1; k <= value.slots; k++) if (!stickIn(k)) { value.sticks[s.id] = k; break; }
        }
        changed();
        render();
      },
    }));
    fill(slotsEl, ...Array.from({ length: value.slots }, (_, i) => {
      const k = i + 1;
      const s = stickIn(k);
      const slot = h('div', { class: ['mem-slot', s && 'full'], role: 'listitem', 'data-slot': k });
      slot.addEventListener('dragover', (e) => { if (e.dataTransfer?.types.includes('text/x-candela-stick')) { e.preventDefault(); slot.classList.add('over'); } });
      slot.addEventListener('dragleave', () => slot.classList.remove('over'));
      slot.addEventListener('drop', (e) => {
        e.preventDefault();
        slot.classList.remove('over');
        const id = e.dataTransfer?.getData('text/x-candela-stick');
        if (id) moveTo(id, k);
      });
      const label = h('span', { class: 'mem-slot-name' }, slotName(k));
      if (!s) {
        const empty = h('button', {
          type: 'button', class: 'mem-empty', disabled: !picked,
          'aria-label': picked ? tr('move', { stick: picked.name, slot: slotName(k) }) : tr('slotEmpty', { slot: slotName(k) }),
          onclick: () => { if (picked) moveTo(picked.id, k); },
        }, h('span', {}, tr('empty')));
        slot.append(label, empty);
        return slot;
      }
      const stick = h('button', {
        type: 'button', class: 'mem-stick', draggable: 'true', style: { '--c': colorOf(s) },
        'aria-pressed': String(picked?.id === s.id),
        'aria-label': picked && picked.id !== s.id ? tr('swap', { a: picked.name, b: s.name }) : tr(picked?.id === s.id ? 'stickPicked' : 'stickIn', { stick: s.name, slot: slotName(k) }),
        title: tr('stickTitle'),
        onclick: () => {
          if (picked && picked.id !== s.id) moveTo(picked.id, k);
          else { picked = picked?.id === s.id ? null : s; render(); slotsEl.querySelector(`[data-slot="${k}"] .mem-stick`)?.focus(); }
        },
      }, h('span', { class: 'mem-bar', 'aria-hidden': 'true' }), h('span', { class: 'mem-stick-no tnum' }, String(sticks.indexOf(s) + 1)));
      stick.addEventListener('dragstart', (e) => {
        e.dataTransfer?.setData('text/x-candela-stick', s.id);
        if (e.dataTransfer) e.dataTransfer.effectAllowed = 'move';
        stick.classList.add('dragging');
      });
      stick.addEventListener('dragend', () => stick.classList.remove('dragging'));
      slot.append(label, stick);
      return slot;
    }));
    let start = 0;
    fill(listEl, ...ordered().map((s, zi) => {
      const first = start;
      const leds = num(s.leds, 0);
      start += leds;
      return h('li', { class: 'mem-row' },
        h('span', { class: 'strip-no', style: { '--c': colorOf(s) } }, String(sticks.indexOf(s) + 1)),
        h('span', { class: 'mem-row-name' }, s.name, h('small', { class: 'help', 'data-part': 'stick-facts' },
          s.left === true ? tr('zoneLeft', { zone: zi + 1 }) : tr('zoneLeds', { zone: zi + 1, n: leds }))),
        selectInput({
          label: tr('slotOf', { name: s.name }), value: slotOf(s.id),
          options: Array.from({ length: value.slots }, (_, i) => {
            const other = stickIn(i + 1);
            return { value: i + 1, label: `${slotName(i + 1)}${other && other.id !== s.id ? tr('swapWith', { slot: slotName(i + 1), n: sticks.indexOf(other) + 1 }) : ''}` };
          }),
          onChange: (v) => moveTo(s.id, Number(v)),
        }),
        iconBtn('identify', tr('identify', { name: s.name }), () => identify(s, first, leds), { disabled: !leds }));
    }));
  }

  async function identify(s, start, count) {
    try {
      await highlight(d.id, { ranges: [{ start, count, color: colorOf(s) }], fill: '#000000', ms: 5000 });
      toast(tr('lit', { name: s.name }), { timeout: 3000 });
    } catch (e) { reportError(e, tr('lightFailed')); }
  }

  const save = debounce(async () => {
    saveStateText(state, 'saving');
    try {
      await putSetup(d.id, { slots: value.slots, rotation: value.rotation, sticks: value.sticks });
      fill(errBox);
      saveStateText(state, 'saved');
      onChanged?.();
    } catch (e) {
      fill(errBox, note([h('strong', {}, tr('notApplied')), h('span', {}, e.message)], 'bad'));
      saveStateText(state, 'error');
    }
  }, 400);
  function changed() { saveStateText(state, 'pending'); save(); }
  signal.addEventListener('abort', () => save.flush());

  if (!sticks.length) box.append(note(tr('none'), ''));
  render();
  // The boards' drawings name the slots (A1, B2): asked for here, so the names don't
  // depend on which page was open before; drawn again when one comes that wasn't there.
  const boards = (store.devices || []).filter((b) => b.info?.kind === 'motherboard' && !cachedDrawing(b.id));
  for (const b of boards) {
    getDrawing(b.id).then(() => { if (!signal.aborted) render(); }, () => {});
  }
  return box;
}

