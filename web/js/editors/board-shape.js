// Board shape: what a motherboard Candela doesn't know by name looks like (its
// form factor, a screen, lit parts, memory slots), which its drawing is made in.
// On the device's LED layout tab and in Lighting › Layout.

import { isObj } from '../lib/util.js';
import { btn, h, loadDevices, loadLayout, reportError, toast } from '../core.js';
import { saveStateText, segmented, selectInput, switchInput } from '../ui.js';
import { patchDevice } from '../data.js';
import { invalidateDrawing } from '../drawings.js';
import { messages } from '../lib/i18n.js';

const tr = messages('lighting.board-shape', {
  eatx: 'E-ATX, 305 × 277 mm: three x16 slots',
  atx: 'ATX, 305 × 244 mm: two x16 slots',
  matx: 'Micro-ATX, 244 × 244 mm: two x16 slots',
  mitx: 'Mini-ITX, 170 × 170 mm: one x16 slot, two memory slots',
  noScreen: 'No screen',
  'screen.io': 'On the I/O cover',
  'screen.vrm': 'On the VRM heatsink',
  'screen.chipset': 'On the chipset',
  formFactor: 'Form factor',
  screen: 'Screen',
  litIOCover: 'Lit I/O cover',
  litChipset: 'Lit chipset',
  plainAtx: 'Plain ATX',
  backToAnAtxBoard: 'Back to an ATX board without a screen or lights',
  memorySlots: 'Memory slots',
  miniItxBoardsHaveTwo: 'Mini-ITX boards have two',
  isDrawnAsAPlain: '{name} is drawn as a plain ATX board again',
  failed: 'Couldn’t change the board’s shape',
  boardShape: 'Board shape',
  help: 'Candela has no drawing of this board, so it draws a typical one in the shape you pick. The LEDs stay where they are; a pump head on the socket and a graphics card in a slot move with it.',
});

export const FORMS = [
  { value: 'eatx', label: 'E-ATX', get title() { return tr('eatx'); } },
  { value: 'atx', label: 'ATX', get title() { return tr('atx'); } },
  { value: 'micro_atx', label: 'Micro-ATX', get title() { return tr('matx'); } },
  { value: 'mini_itx', label: 'Mini-ITX', get title() { return tr('mitx'); } },
];
export const SCREENS = [
  { value: 'none', get label() { return tr('noScreen'); } },
  { value: 'io_cover', get label() { return tr('screen.io'); } },
  { value: 'vrm', get label() { return tr('screen.vrm'); } },
  { value: 'chipset', get label() { return tr('screen.chipset'); } },
];
export const DEFAULT_SHAPE = Object.freeze({ form: 'atx', screen: 'none', io_rgb: false, chipset_rgb: false, dimms: 4 });

/** The shape as the service would keep it: every field, Mini-ITX with two memory slots. */
export function normalShape(s) {
  const v = { ...DEFAULT_SHAPE, ...(isObj(s) ? s : {}) };
  if (!FORMS.some((f) => f.value === v.form)) v.form = 'atx';
  if (!SCREENS.some((f) => f.value === v.screen)) v.screen = 'none';
  // No room above a Mini-ITX board's socket: its screen goes on the I/O cover.
  if (v.form === 'mini_itx' && v.screen === 'vrm') v.screen = 'io_cover';
  v.io_rgb = !!v.io_rgb;
  v.chipset_rgb = !!v.chipset_rgb;
  v.dimms = v.form === 'mini_itx' || Number(v.dimms) <= 2 ? 2 : 4;
  return v;
}

/**
 * The board shape controls of device `d` (its view from /api/devices, with
 * `board`), or null when it isn't a board Candela draws in a shape you pick.
 * `onSaved(view)` hears of each change the service took.
 * @param {any} d @param {{ compact?: boolean, onSaved?: (v: any) => void }} [opts]
 */
export function boardShapeEditor(d, { compact = false, onSaved } = {}) {
  if (!isObj(d?.board)) return null;
  let shape = normalShape(d.board.shape);
  let custom = !!d.board.custom;
  const state = h('span', { class: 'save-state', role: 'status' });
  const words = h('p', { class: 'help board-words' }, d.board.words || '');
  let saving = Promise.resolve();

  const formSel = selectInput({ label: tr('formFactor'), value: shape.form, options: FORMS.map((f) => ({ value: f.value, label: f.label })), onChange: (v) => change({ form: v }) });
  const screenSel = selectInput({ label: tr('screen'), value: shape.screen, options: SCREENS.map((s) => ({ value: s.value, label: s.label })), onChange: (v) => change({ screen: v }) });
  const ioSw = switchInput({ checked: shape.io_rgb, label: tr('litIOCover'), onChange: (v) => change({ io_rgb: v }) });
  const chipSw = switchInput({ checked: shape.chipset_rgb, label: tr('litChipset'), onChange: (v) => change({ chipset_rgb: v }) });
  const name = `board-dimms-${String(d.id).replace(/[^a-z0-9]/gi, '-')}`;
  let dimmSeg = makeDimms();
  const dimmBox = h('div', { class: 'board-dimms' }, dimmSeg);
  const reset = btn(tr('plainAtx'), () => save(null), { sm: true, ghost: true, icon: 'reset', title: tr('backToAnAtxBoard') });
  reset.hidden = !custom;

  function makeDimms() {
    return segmented({
      label: tr('memorySlots'), name, value: shape.dimms, cls: 'compact',
      options: [{ value: 2, label: '2' }, { value: 4, label: '4', disabled: shape.form === 'mini_itx', title: shape.form === 'mini_itx' ? tr('miniItxBoardsHaveTwo') : '' }],
      onChange: (v) => change({ dimms: Number(v) }),
    });
  }
  function change(part) {
    const next = normalShape({ ...shape, ...part });
    if (JSON.stringify(next) === JSON.stringify(shape)) return;
    save(next);
  }
  function show(v) {
    shape = normalShape(v?.board?.shape);
    custom = !!v?.board?.custom;
    formSel.value = shape.form;
    screenSel.value = shape.screen;
    ioSw.checked = shape.io_rgb;
    chipSw.checked = shape.chipset_rgb;
    const fresh = makeDimms();
    dimmSeg.replaceWith(fresh);
    dimmSeg = fresh;
    words.textContent = v?.board?.words || '';
    reset.hidden = !custom;
  }
  function save(next) {
    saveStateText(state, 'saving');
    saving = saving.then(async () => {
      try {
        const v = await patchDevice(d.id, { board: next });
        d.board = v?.board ?? d.board;
        show(v);
        saveStateText(state, 'saved');
        invalidateDrawing(d.id);
        loadDevices(true).catch(() => {});
        loadLayout(true).catch(() => {});
        onSaved?.(v);
        if (!next) toast(tr('isDrawnAsAPlain', { name: d.name }), { kind: 'ok', timeout: 2000 });
      } catch (e) {
        saveStateText(state, 'error');
        reportError(e, tr('failed'));
        show({ board: { shape, custom, words: words.textContent } });
      }
    });
  }

  const row = (label, control) => h('label', { class: 'board-field' }, h('span', { class: 'lab' }, label), control);
  const switchRow = (sw, label) => h('label', { class: 'switch-row' }, sw, h('span', {}, label));
  return h('div', { class: ['board-shape', compact && 'compact'], dataset: { device: d.id } },
    h('div', { class: 'board-head' }, compact ? h('span', { class: 'lab' }, tr('boardShape')) : h('h3', { class: 'side-h' }, tr('boardShape')), state),
    words,
    h('div', { class: 'board-grid' },
      row(tr('formFactor'), formSel),
      row(tr('screen'), screenSel),
      h('div', { class: 'board-field' }, h('span', { class: 'lab' }, tr('memorySlots')), dimmBox)),
    h('div', { class: 'board-switches' }, switchRow(ioSw, tr('litIOCover')), switchRow(chipSw, tr('litChipset'))),
    h('p', { class: 'help' }, tr('help')),
    h('div', { class: 'inline' }, reset));
}
