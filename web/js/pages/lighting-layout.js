// Lighting › Arrange, the second of the canvas's two modes (lighting-canvas.js):
// where each device sits on the canvas, and its parts. The devices and their
// parts in the panel on the left; the selected one's placement on the right;
// what shows behind the devices and how to move them in the stage's toolbar;
// saved or not, undo and redo in the page's header. The stage is the canvas's:
// in this mode its boxes are buttons to drag, resize and turn.

import { clamp, clone, debounce, enc, isObj, mod, num } from '../lib/util.js';
import { fieldNum } from '../lib/format.js';
import { formatList, formatNumber, messages } from '../lib/i18n.js';
import { zoneName } from '../lib/reading-names.js';
import {
  api, append, btn, deviceHref, fill, h, icon, iconBtn, leaveField, loadDevices, loadLayout, on, reportError, requestDraw,
  storage, store, toast,
} from '../core.js';
import { html } from '../base/lit.js';
import { openDialog } from '../kit/dialog.js';
import { pickRow } from '../kit/list.js';
import {
  emptyState, infoTip, needsNewer, note, selectInput, switchInput, textInput, typedNumber,
} from '../ui.js';
import { KIND_LABEL, loadScene, patchDevice } from '../data.js';
import { cachedDrawing, deviceThumb, getDrawing, identifyDevice } from '../drawings.js';
import { boardShapeEditor } from '../editors/board-shape.js';
import {
  applyLocal, BACKDROPS, clampPlacement, dragPlacement, fromMm, isHeaderPart, isRowPart, ledLocal, partIsWhole, partLabel,
  partSize, partZones, placeBeside, rectOfPart, rotatedBBox, scaleBar, splitDialog, toMm, zonesBox,
} from '../editors/stage.js';
import { stillOnly } from './devices/model.js';
import { typing } from './lighting-effects.js';

/** The words it shows, in one place for translations. */
const t = messages('lighting.layout', {
  undo: 'Undo',
  undoTitle: 'Undo (Ctrl+Z)',
  redo: 'Redo',
  redoTitle: 'Redo (Ctrl+Y)',
  tools: 'Saved state, undo and redo',
  backdrop: 'Backdrop',
  'hint.place': 'Place devices where they sit in your setup. Sizes are real: a 120 mm fan is drawn 120 mm wide.',
  'hint.drag': 'Drag to move, a corner to resize (Shift: free proportions; product drawings keep theirs), the round handle to rotate.',
  'hint.keys': 'Arrow keys move 1 mm, with Shift 10 mm. [ and ] rotate.',
  'hint.pan': 'Space-drag pans, Ctrl + wheel zooms.',
  'hint.slots': 'A graphics card dragged near a PCIe slot of a motherboard snaps into it and comes to the front; memory dragged near the memory slots snaps onto them. Both lock there and move with the board; drag them away to take them out.',
  'hint.title': 'How to move devices',
  about: 'About {what}',
  tree: 'Devices and parts on the layout',
  devices: 'Devices',
  'short.x': 'X',
  'short.y': 'Y',
  'short.w': 'W',
  'short.h': 'H',
  'short.rotation': 'Rotation',
  'field.x': 'X in millimetres',
  'field.y': 'Y in millimetres',
  'field.w': 'Width in millimetres',
  'field.h': 'Height in millimetres',
  'field.rotation': 'Rotation in degrees',
  keepProportions: 'Keep proportions',
  drawingProportions: 'A product drawing keeps its proportions',
  straighten: 'Straighten',
  realSize: 'Real size',
  realSizeTitle: 'Back to the product’s real size',
  identify: 'Identify',
  identifyTitle: 'Blink it white a few times on your hardware, to find it in your PC',
  mirrorLabel: 'Mirrored left to right',
  mirrored: 'Mirrored',
  mirrorTip: 'For a fan or strip mounted the other way round.',
  partsTip: 'LED order never changes: parts only move where LEDs sit. Moving the device moves its parts along, except a part linked with another device (a pump head on the CPU socket) and what is on a motherboard’s headers.',
  partsTipTitle: 'About parts',
  parts: 'Parts',
  noLeds: '{part} has no LEDs now',
  'slot.onBoard': '{slot} on {board}',
  'slot.taken': '{where}: {other} is there now',
  'slot.label': 'Memory slot',
  'slot.help': 'Puts this stick on that slot of {boards} and locks it there: it moves with the board. Drag it near a slot and it snaps in; drag it away, or Unlock, to let it go. Which stick is in which slot? Identify blinks this one. The slot names are a guess: check them on the board.',
  'kit.on': 'On {label}',
  'kit.onOf': 'On {label} of {board}',
  'kit.title': 'Lays the memory on slots {names}, its first slot on {first}, and locks it there',
  'kit.titleMore': 'Lays the memory on slots {names}, its first slot on {first}, and locks it there (the board has {n} slots, the memory {slots})',
  'kit.label': 'Memory slots',
  'kit.help': 'All the sticks are one device: it lies on the board’s memory slots as a whole and locks there, moving with the board. Drag it near the slots and it snaps in; drag it away, or Unlock, to let it go. Each stick sits in the slot set under Devices › the memory › LED layout › Memory slots. To turn one stick on its own, place its zone separately (Zones and parts). The slot names are a guess.',
  'mem.notOn': 'Not on the slots.',
  'mem.on': 'On {label} of {board}.',
  'mem.locked': 'On {label} of {board}: locked, moves with the board.',
  'mem.unlocked': 'On {label} of {board}, not locked.',
  unlock: 'Unlock',
  'mem.unlockTitle': 'Let it go from the board: it stays where it is and moves on its own',
  lock: 'Lock',
  'mem.lockTitle': 'Lock it on the slots: it moves with the board',
  'mem.lockFailed': 'Couldn\'t lock {name} on the board',
  'mem.locked.toast': '{name} is on {label} of {board} and moves with it',
  pumpHead: 'pump head',
  'socket.label': 'CPU socket',
  'socket.none': 'With a motherboard on the layout, its {what} can sit on the board’s CPU socket and move with the board.',
  'socket.of': '{slot} of {board}',
  'socket.onIt': 'On the CPU socket',
  'socket.put': 'Put the {what} on the CPU socket',
  'socket.on': 'On {slot}',
  'socket.centres': 'Centres the {what} on {slot} of {board} at its real size and links it with the board',
  unlink: 'Unlink',
  'socket.unlinkTitle': 'Move the {what} on its own again; moving the board leaves it where it is',
  'socket.onMoves': 'On {slot}, moves with {board}.',
  'socket.onNotLinked': 'On {slot}, not linked with the board.',
  'socket.ownLinked': 'Placed on its own, linked with a board, not on a socket.',
  'socket.own': 'Placed on its own, not on a socket.',
  'socket.inDrawing': 'In {name}’s drawing.',
  'socket.help': 'Puts the {what} on its own, centred on the socket at its real size, and links it with the board: moving the board takes it along. The radiator and its fans stay where they are.',
  saving: 'Saving…',
  saved: 'Saved',
  notSaved: 'Not saved',
  unsaved: 'Unsaved',
  'socket.seated': 'The pump head of {name} is on the CPU socket and moves with the board',
  'socket.failed': 'Couldn\'t put the pump head on the CPU socket',
  'card.slot': 'Slot {n}',
  'card.label': 'PCIe slot',
  'card.none': 'With a motherboard on the layout, the card can lock into one of its PCIe x16 slots and move with the board.',
  'card.of': '{slot} of {board}',
  'card.taken': '{name} is in {slot}',
  'card.lockTitle': 'Locks the card into {slot} of {board}: it moves with the board',
  'card.unlockTitle': 'Take it out of the slot: it stays where it is and moves on its own',
  'card.in': 'In {slot} of {board}: locked, moves with the board.',
  'card.gone': 'In a slot of a board that isn’t on the layout now.',
  'card.notIn': 'Not in a slot.',
  'card.help': 'Drag the card near a slot on the board and it snaps in; drag it away, or Unlock, to take it out.',
  'card.seated': '{name} is in {slot} of {board} and moves with it',
  'link.together': '{names} now move together',
  'link.failed': 'Couldn\'t link them',
  'link.unlinkFailed': 'Couldn\'t unlink {name}',
  'link.noOther': 'There is no other device on the layout to link with',
  'link.linkedWith': { one: 'linked with {n} other device', other: 'linked with {n} other devices' },
  link: 'Link',
  'link.title': 'Link {name} with…',
  'link.text': 'Linked devices move together on the layout: drag one, or nudge it with the arrow keys, and the others follow. Each one keeps its own size and rotation. Devices already linked to one you pick join too.',
  cancel: 'Cancel',
  movesWith: 'Moves with',
  movesWithNames: 'Moves with {names}',
  select: 'Select {name}',
  change: 'Change…',
  'link.unlinkTitle': 'Move it on its own again',
  linkWith: 'Link with…',
  'link.withTitle': 'Move it together with other devices, such as RAM sticks with their motherboard',
  'empty.heading': 'Nothing on the layout yet',
  'empty.go': 'Go to devices',
  'empty.unlinked': 'No device is linked',
  notShown: 'Not on the canvas · {n}',
  device: 'Device',
  leds: { one: '{n} LED', other: '{n} LEDs' },
  realSizeMm: 'real size {w} × {h} mm',
  zones: { one: '{n} zone', other: '{n} zones' },
  zoneN: 'zone {n}',
  'part.row': 'A row of {name}: {leds} in {what}, placed on its own.',
  'part.header': '{leds} on {header} of {name}.',
  'part.of': 'Part of {name}: {leds} of {what}.',
  'part.rowIdle': 'A row of {name}. Not in use: {group} has no fans now.',
  'part.idle': 'Part of {name}. Not in use: {zone} has {leds} now.',
  'part.idleGone': 'Part of {name}. Not in use: the device has no such zone now.',
  itsZone: 'its zone',
  partName: 'Part name',
  rejoin: 'Rejoin',
  rejoinTitle: 'Put these LEDs back into the device',
  name: 'Name',
  ring: 'Ring: a fan',
  ringTip: 'Lays the LEDs round the part, the first at the top, clockwise; chases and gauges go round it. For a fan on an ARGB header’s chain.',
  ringTipTitle: 'About rings',
  needsParts: 'Placing parts of a device on their own',
  noZones: 'This device reports no zones.',
  zoneTitle: 'Zone {n}',
  'zone.in': '{leds}, in {part}',
  'zone.own': '{leds}, placed on its own',
  'zone.split': { one: '{leds}, split into {n} run', other: '{leds}, split into {n} runs' },
  'zone.with': '{leds}, with the device',
  placeSeparately: 'Place separately',
  placeSeparatelyTitle: 'Give this zone its own place on the layout',
  changeRuns: 'Change runs',
  split: 'Split',
  splitTitle: 'Place runs of these LEDs separately, such as strips of a chain',
  rejoinAll: 'Rejoin all',
  'run.whole': 'whole zone',
  'run.wholeRing': 'whole zone, ring',
  'run.leds': 'LEDs {from}–{to}',
  'run.ledsRing': 'LEDs {from}–{to}, ring',
  rejoinPart: 'Rejoin {name}',
  orphans: { one: '{n} part for zones this device doesn\'t have now; kept in case they come back.', other: '{n} parts for zones this device doesn\'t have now; kept in case they come back.' },
  removeThem: 'Remove them',
  moveFailed: 'Couldn\'t move {name}',
  detached: '{zone} has its own place now, next to {name}',
  theZone: 'The zone',
  loadFailed: 'Couldn\'t load the layout: {why}',
});

/** "12 LEDs", the number as the language writes it. @param {number} n */
const ledsText = (n) => t('leds', { n: formatNumber(n) });

/**
 * Arrange in the canvas `host` (see effectsMode for what a host is), with
 * device `focusId` selected (`#/lighting/layout/<id>`), or nothing.
 * @param {import('./lighting-effects.js').ModeHost} host
 * @param {string | null} [focusId]
 */
export function arrangeMode(host, focusId = null) {
  const { stage, signal, slots } = host;
  stage.backdrop = BACKDROPS[storage.get('layout.backdrop', 'none')] ? storage.get('layout.backdrop', 'none') : 'none';
  let sel = focusId ? { id: focusId, k: -1 } : null;
  const undo = [];
  const redo = [];
  const saveState = h('span', { class: 'save-state', role: 'status' });
  const undoBtn = iconBtn('undo', t('undo'), () => undoLast(), { disabled: true, title: t('undoTitle') });
  const redoBtn = iconBtn('redo', t('redo'), () => redoLast(), { disabled: true, title: t('redoTitle') });
  undoBtn.dataset.role = 'undo';
  redoBtn.dataset.role = 'redo';
  const backdropSel = selectInput({
    label: t('backdrop'), value: stage.backdrop, cls: 'compact',
    options: Object.entries(BACKDROPS).map(([k, b]) => ({ value: k, label: b.label })),
    onChange: (v) => { stage.backdrop = v; storage.set('layout.backdrop', v); stage.artDirty = true; stage.fit(); },
  });
  const hintTip = infoTip([
    t('hint.place'),
    t('hint.drag'),
    t('hint.keys'),
    t('hint.pan'),
    t('hint.slots'),
  ], t('hint.title'));
  append(slots.tools, [h('div', { class: 'lt-tools', role: 'group', 'aria-label': t('tools'), dataset: { part: 'tools' } }, saveState, undoBtn, redoBtn)]);
  append(slots.bar, [h('label', { class: 'lt-backdrop' }, h('span', { class: 'lt-bar-label' }, t('backdrop')), backdropSel), hintTip]);
  // The scale, bottom left on the stage.
  append(slots.over, [h('div', { class: 'lt-scale' }, scaleBar(stage))]);

  // Left: devices and parts
  const devList = h('ul', { class: 'tree', 'aria-label': t('tree') });
  const empty = h('div', { hidden: true });
  // Devices that don't follow the linked lighting: each a link to where it can be linked again.
  const awayCount = h('span');
  const awayList = h('ul', { class: 'tree' });
  const away = h('details', { class: 'more lt-away', hidden: true, dataset: { part: 'away' } }, h('summary', {}, icon('chev'), awayCount), awayList);
  append(slots.left, [h('section', { class: 'panel lt-devices', 'aria-labelledby': 'lt-devices-h' }, h('h2', { class: 'panel-h', id: 'lt-devices-h' }, t('devices')), devList, empty, away)]);

  // Right: inspector
  const fields = {};
  const placeText = (key, p) => (key === 'rotation' ? fieldNum(num(p?.rotation), 0) : String(Math.round(toMm(p?.[key]))));
  const placeGrid = h('div', { class: 'place-grid' });
  for (const [key, unit] of [['x', 'mm'], ['y', 'mm'], ['w', 'mm'], ['h', 'mm'], ['rotation', '°']]) {
    const label = t(`short.${key}`);
    const input = typedNumber({ 'aria-label': t(`field.${key}`) }, {
      unit, step: 1, after: () => placeGrid, onStep: (v) => { input.value = String(v); input.dispatchEvent(new Event('change')); },
    });
    input.addEventListener('change', () => {
      const s = selected();
      const v = input.read();
      if (!s) return;
      if (v == null || Number.isNaN(v)) { input.value = placeText(key, stage.rectOf(s.i, s.k)); return; }
      const before = snapshot(s.i);
      const cur = stage.rectOf(s.i, s.k);
      let p = { ...cur };
      if (key === 'rotation') p.rotation = v;
      else p[key] = fromMm(v);
      if ((lockAspect || fixedShape(s.i, s.k)) && (key === 'w' || key === 'h') && cur.w && cur.h) {
        const k = key === 'w' ? p.w / cur.w : p.h / cur.h;
        if (key === 'w') p.h = cur.h * k; else p.w = cur.w * k;
        p.x = cur.x + cur.w / 2 - p.w / 2;
        p.y = cur.y + cur.h / 2 - p.h / 2;
      }
      moveTo(s.i, s.k, clampPlacement(p, stage.W, stage.H));
      commit(s.i, before);
    });
    fields[key] = input;
    placeGrid.append(h('label', { class: `pf pf-${key}` }, h('span', {}, label), input, h('span', { class: 'unit' }, unit)));
  }
  let lockAspect = storage.get('layout.lock', true);
  const lockBtn = h('button', { type: 'button', class: 'icon-btn sm lock', 'aria-pressed': String(lockAspect), 'aria-label': t('keepProportions'), title: t('keepProportions') }, icon('link'));
  lockBtn.addEventListener('click', () => { lockAspect = !lockAspect; storage.set('layout.lock', lockAspect); lockBtn.setAttribute('aria-pressed', String(lockAspect)); });
  placeGrid.querySelector('.pf-w').after(lockBtn);
  const selTitle = h('h2', { class: 'insp-title' });
  const selInfo = h('p', { class: 'help' });
  const straighten = btn(t('straighten'), () => {
    const s = selected();
    if (!s) return;
    const before = snapshot(s.i);
    moveTo(s.i, s.k, { ...stage.rectOf(s.i, s.k), rotation: 0 });
    commit(s.i, before);
  }, { sm: true, icon: 'reset' });
  const resetSize = btn(t('realSize'), () => {
    const s = selected();
    const dr = s && cachedDrawing(s.d.id);
    if (!s || s.k >= 0 || !dr || dr.client) return;
    const before = snapshot(s.i);
    const p = stage.rectOf(s.i, -1);
    const w = fromMm(dr.size_mm[0]), hh = fromMm(dr.size_mm[1]);
    moveTo(s.i, -1, clampPlacement({ ...p, x: p.x + p.w / 2 - w / 2, y: p.y + p.h / 2 - hh / 2, w, h: hh }, stage.W, stage.H));
    commit(s.i, before);
  }, { sm: true, icon: 'fit', title: t('realSizeTitle') });
  const identBtn = btn(t('identify'), () => identifySelection(), { sm: true, icon: 'identify', title: t('identifyTitle') });
  const slotBox = h('div', { class: 'slot-box', hidden: true });
  const socketBox = h('div', { class: 'slot-box socket-box', hidden: true });
  const cardBox = h('div', { class: 'slot-box card-box', hidden: true });
  const boardBox = h('div', { class: 'slot-box board-box', hidden: true });
  const linkBox = h('div', { class: 'link-box', hidden: true });
  const mirrorSw = switchInput({ label: t('mirrorLabel'), onChange: (v) => setMirror(v) });
  const mirrorRow = h('label', { class: 'switch-row' }, mirrorSw, h('span', {}, t('mirrored')), infoTip(t('mirrorTip')));
  const partFields = h('div', { class: 'stack' });
  const zonesBody = h('div', { class: 'parts-body' });
  const partsTip = infoTip(t('partsTip'), t('partsTipTitle'));
  // Inside the summary: the tip opens, the section doesn't fold.
  partsTip.addEventListener('click', (e) => e.preventDefault());
  const partsDet = h('details', { class: 'more parts', open: true }, h('summary', {}, icon('chev'), t('parts'), partsTip), zonesBody);
  append(slots.right, [h('div', { class: 'lay-insp', dataset: { part: 'placement' } }, selTitle, selInfo, h('div', { class: 'inline' }, identBtn), partFields, slotBox, socketBox, cardBox, boardBox, linkBox, placeGrid,
    h('div', { class: 'inline' }, straighten, resetSize), mirrorRow, partsDet)]);

  const devs = () => stage.devices();
  const partsSupported = () => devs().some((d) => Array.isArray(d.parts));
  const devInfo = (id) => (store.devices || []).find((d) => d.id === id);
  function selected() {
    if (!sel) return null;
    const i = devs().findIndex((d) => d.id === sel.id);
    if (!stage.shows(i)) return null;
    let k = sel.k >= 0 && devs()[i].parts?.[sel.k] ? sel.k : -1;
    // A device placed as its rows (a hub) has no place of its own: its first row stands for it.
    if (k < 0 && !stage.framed(i)) {
      if (!devs()[i].parts?.length) return null;
      k = 0;
    }
    return { i, k, d: devs()[i] };
  }
  /** Whether part k of device i is what is on a motherboard's header: an item by itself. */
  const onHeader = (i, k) => k >= 0 && isHeaderPart(devs()[i]?.parts?.[k]);
  /** Whether device i is placed as its rows (no box of its own, see placedAsRows). */
  const asRows = (i) => i >= 0 && !stage.framed(i);
  function snapshot(i) {
    const d = devs()[i];
    const snap = { id: d.id, placement: clone(d.placement), parts: Array.isArray(d.parts) ? clone(d.parts) : null };
    // A graphics card's slot, and its link with the board (from a service with PCIe slots).
    if ('mount' in d) Object.assign(snap, { mount: clone(d.mount ?? null), link: d.link ?? null });
    // Memory's lock on a board's slots is its link with the board: undo takes it back too.
    if (d.kind === 'memory') snap.memLink = d.link ?? null;
    return snap;
  }
  /* Links: devices with the same link move together (RAM sticks and their board, a radiator's fans). */
  const linkOf = (d) => (typeof d?.link === 'string' && d.link ? d.link : null);
  const linksSupported = () => devs().some((d) => 'link' in d);
  const indexOf = (id) => devs().findIndex((x) => x.id === id);
  /** Indices of the devices that move with device i (i first), or just [i]. */
  function linkedIdx(i) {
    const l = asRows(i) ? null : linkOf(devs()[i]);
    const out = [i];
    // A device placed as its rows isn't on the layout itself, so nothing moves it (nor its rows).
    if (l) devs().forEach((x, j) => { if (j !== i && linkOf(x) === l && isObj(x.placement) && !asRows(j)) out.push(j); });
    return out;
  }
  /** Parts linked with device i (a pump head on its board's CPU socket), as [device index, part index]. */
  function linkedParts(i) {
    const l = linkOf(devs()[i]);
    const out = [];
    if (l) devs().forEach((x, j) => (Array.isArray(x.parts) ? x.parts : []).forEach((pt, q) => { if (pt?.link === l) out.push([j, q]); }));
    return out;
  }
  /**
   * What moving device i takes along: the devices linked with it (i first), the
   * parts linked with it, and the devices those parts belong to (to save them).
   */
  function moveGroup(i) {
    const group = linkedIdx(i);
    const parts = linkedParts(i);
    return { group, parts, owners: [...new Set([...group, ...parts.map(([j]) => j)])] };
  }
  /**
   * Moves device i to `next` and the devices in `starts` (index → rectangle when the
   * move began) and the parts in `parts` ({ j, q, p }: device, part, rectangle when
   * the move began) by as much, kept on the canvas together.
   */
  function moveLinked(i, starts, next, parts = []) {
    const p0 = starts.get(i);
    let dx = next.x - p0.x, dy = next.y - p0.y;
    // As far as every one of them can go, each by its outline as drawn (a turned
    // device may reach closer to an edge than its unturned rectangle).
    const reach = (p, ax, ay) => clampPlacement({ ...p, x: p.x + ax, y: p.y + ay }, stage.W, stage.H);
    for (const p of [...starts.values(), ...parts.map((x) => x.p)]) {
      dx = clamp(dx, reach(p, -1e6, 0).x - p.x, reach(p, 1e6, 0).x - p.x);
      dy = clamp(dy, reach(p, 0, -1e6).y - p.y, reach(p, 0, 1e6).y - p.y);
    }
    for (const [j, p] of starts) moveTo(j, -1, clampPlacement({ ...(j === i ? next : p), x: p.x + dx, y: p.y + dy }, stage.W, stage.H));
    for (const { j, q, p } of parts) moveTo(j, q, clampPlacement({ ...p, x: p.x + dx, y: p.y + dy }, stage.W, stage.H));
  }
  /** Whether box (i, k) shows a product drawing (or whole zones of one): real sizes, scaled but never stretched. */
  function fixedShape(i, k) {
    const d = devs()[i];
    const dr = d && cachedDrawing(d.id);
    if (!dr || dr.client) return false;
    return k < 0 || (!!d.parts?.[k] && partIsWhole(d.parts[k]));
  }
  /** Blinks the selected device, or only the selected part's LEDs, on the hardware. */
  function identifySelection() {
    const s = selected();
    if (!s) return;
    const { i, k, d } = s;
    if (k < 0) { identifyDevice(d, identBtn); return; }
    const first = num(d.led_start);
    const leds = stage.ledsOf(i, k).map((j) => j - first);
    if (!leds.length) { toast(t('noLeds', { part: partLabel(d, d.parts[k]) })); return; }
    identifyDevice(d, identBtn, leds, partLabel(d, d.parts[k]));
  }

  /* Memory slots: a RAM stick goes onto a slot of a motherboard on the layout. */
  /** The slots of `kind` (`memory`, or `cpu` for sockets) of the boards shown. */
  function boardSlots(kind = 'memory') {
    const out = [];
    devs().forEach((b, i) => {
      const dr = cachedDrawing(b.id);
      if (!stage.shows(i) || !dr || dr.client || !isObj(b.placement)) return;
      for (const slot of Array.isArray(dr.slots) ? dr.slots : []) if (slot.kind === kind && Array.isArray(slot.rect_mm)) out.push({ board: b, dr, slot });
    });
    return out;
  }
  /** The placement that puts a stick drawn `mm` big onto `slot` of `board`, at the board's scale. */
  function slotPlacement({ board, dr, slot }, mm) {
    const p = board.placement;
    const kx = p.w / dr.size_mm[0], ky = p.h / dr.size_mm[1];
    const [sx, sy, sw, sh] = slot.rect_mm.map(Number);
    let lx = (sx + sw / 2) * kx - p.w / 2;
    const ly = (sy + sh / 2) * ky - p.h / 2;
    if (p.mirror) lx = -lx;
    const a = (num(p.rotation) * Math.PI) / 180;
    const cx = p.x + p.w / 2 + lx * Math.cos(a) - ly * Math.sin(a);
    const cy = p.y + p.h / 2 + lx * Math.sin(a) + ly * Math.cos(a);
    const k = (kx + ky) / 2;
    const w = mm[0] * k, hh = mm[1] * k;
    return { x: cx - w / 2, y: cy - hh / 2, w, h: hh, rotation: mod(num(p.rotation) + (sh > sw ? 90 : 0), 360), mirror: false };
  }
  /** The placement that lays a memory device (its sticks drawn upright side by side in `slots` slots at
   * 9.5 mm, turned `turn` degrees, `mm` big) on the slots of one board, its first slot on the board's first. */
  function kitPlacement(spots, mm, slots, turn) {
    if (!spots.length) return null;
    const centre = (p) => [p.x + p.w / 2, p.y + p.h / 2];
    const { board, dr } = spots[0];
    const k = (board.placement.w / dr.size_mm[0] + board.placement.h / dr.size_mm[1]) / 2;
    const c0 = centre(slotPlacement(spots[0], [1, 1]));
    let dir, pitch;
    if (spots[1]) {
      const c1 = centre(slotPlacement(spots[1], [1, 1]));
      pitch = Math.hypot(c1[0] - c0[0], c1[1] - c0[1]) || 9.5 * k;
      dir = [(c1[0] - c0[0]) / pitch, (c1[1] - c0[1]) / pitch];
    } else {
      // One slot: the next one would be beside it, across its long side.
      const [, , sw, sh] = spots[0].slot.rect_mm.map(Number);
      const a = ((num(board.placement.rotation) + (sh > sw ? 0 : 90)) * Math.PI) / 180;
      dir = [Math.cos(a), Math.sin(a)];
      pitch = 9.5 * k;
    }
    const along = ((slots - 1) / 2) * pitch;
    const cx = c0[0] + dir[0] * along, cy = c0[1] + dir[1] * along;
    const w = mm[0] * k, hh = mm[1] * k;
    // The kit's slots run left to right when it is upright: turn that onto the board's slot row.
    const phi = (Math.atan2(dir[1], dir[0]) * 180) / Math.PI;
    return { x: cx - w / 2, y: cy - hh / 2, w, h: hh, rotation: mod(Math.round((phi - turn) * 10) / 10, 360), mirror: false };
  }
  /** The memory slots setup of a memory device (`null` from an older service). */
  const slotSetups = new Map();
  async function slotSetup(id) {
    if (slotSetups.has(id)) return slotSetups.get(id);
    const v = await api.get(`/api/devices/${enc(id)}/setup`).then((x) => (isObj(x) && x.kind === 'memory_slots' && isObj(x.value) ? x.value : null), () => null);
    slotSetups.set(id, v);
    return v;
  }
  /** A memory slot button's title: the slot (on which board), and the memory in it now. */
  function slotTitle(spot, manyBoards, other) {
    const where = manyBoards ? t('slot.onBoard', { slot: spot.slot.name, board: spot.board.name }) : spot.slot.name;
    return other ? t('slot.taken', { where, other: other.name }) : where;
  }
  function renderSlots(s) {
    fill(slotBox);
    slotBox.hidden = true;
    if (!s || s.k >= 0 || s.d.kind !== 'memory') return;
    const dr = cachedDrawing(s.d.id);
    const spots = boardSlots();
    if (!dr || !spots.length) {
      // Opened on the memory before the drawings came: try again once they are here.
      const missing = devs().filter((x) => (x.id === s.d.id || x.kind === 'motherboard') && !cachedDrawing(x.id));
      if (missing.length) {
        Promise.all(missing.map((x) => getDrawing(x.id).catch(() => null))).then(() => {
          const now = selected();
          if (now && now.d.id === s.d.id && now.k < 0 && missing.some((x) => cachedDrawing(x.id))) renderSlots(now);
        });
      }
      return;
    }
    const sticks = Array.isArray(dr.zones) ? dr.zones.length : 0;
    if (s.d.setup === 'memory_slots' || sticks > 1) {
      // Every stick in one device: it goes onto the board's slots as a whole.
      const id = s.d.id;
      slotSetup(id).then((setup) => {
        const now = selected();
        if (!now || now.d.id !== id || now.k >= 0) return;
        renderKitSlots(s, dr, spots, setup);
      });
      return;
    }
    const mm = dr.size_mm;
    const centre = (p) => [p.x + p.w / 2, p.y + p.h / 2];
    const near = (p, q) => Math.hypot(centre(p)[0] - centre(q)[0], centre(p)[1] - centre(q)[1]) < 0.3;
    const boards = [...new Set(spots.map((x) => x.board.name))];
    const buttons = spots.map((spot) => {
      const target = slotPlacement(spot, mm);
      const here = near(s.d.placement, target);
      const other = devs().find((x) => x.id !== s.d.id && x.kind === 'memory' && isObj(x.placement) && near(x.placement, target));
      const b = btn(shortSlot(spot.slot.name), () => lockMemory(s.i, { board: spot.board, slot: spot.slot.name, p: target, label: shortSlot(spot.slot.name) }),
        { sm: true, title: slotTitle(spot, boards.length > 1, other) });
      b.setAttribute('aria-pressed', String(here));
      if (other) b.classList.add('taken');
      return b;
    });
    const onSlot = spots.find((spot) => near(s.d.placement, slotPlacement(spot, mm)));
    append(slotBox, [h('div', { class: 'opt-line' }, h('span', { class: 'lab' }, t('slot.label'),
      infoTip(t('slot.help', { boards: formatList(boards, 'disjunction') }), t('about', { what: t('slot.label') }))), h('div', { class: 'inline wrap' }, buttons)),
      memoryLockRow(s, onSlot ? { board: onSlot.board, slot: onSlot.slot.name, p: slotPlacement(onSlot, mm), label: shortSlot(onSlot.slot.name) } : null)]);
    slotBox.hidden = false;
  }
  /** The kit's buttons: lay it on a board's slots, the sticks in the slots its setup names. */
  function renderKitSlots(s, dr, spots, setup) {
    fill(slotBox);
    const sticks = Array.isArray(dr.zones) ? dr.zones.length : 0;
    // An older service draws the sticks lying one under the other, without empty slots.
    const slots = setup ? num(setup.slots, sticks) : sticks;
    const turn = setup ? num(setup.rotation, 0) : 270;
    const boardsWith = [...new Set(spots.map((x) => x.board.id))];
    const rows = boardsWith.map((bid) => {
      const own = spots.filter((x) => x.board.id === bid);
      const target = kitPlacement(own, dr.size_mm, slots, turn);
      if (!target) return null;
      const names = own.slice(0, slots).map((x) => x.slot.name.replace(/^DIMM_/, ''));
      const label = `${names[0]}${names.length > 1 ? `–${names[names.length - 1]}` : ''}`;
      const seat = { board: own[0].board, slot: own[0].slot.name, p: target, label };
      const b = btn(boardsWith.length > 1 ? t('kit.onOf', { label, board: own[0].board.name }) : t('kit.on', { label }), () => lockMemory(s.i, seat),
        { sm: true, icon: 'chip', title: slots > own.length ? t('kit.titleMore', { names: names.join(', '), first: names[0], n: own.length, slots }) : t('kit.title', { names: names.join(', '), first: names[0] }) });
      b.setAttribute('aria-pressed', String(isObj(s.d.placement) && memNear(s.d.placement, target)));
      return h('div', { class: 'inline wrap' }, b);
    }).filter(Boolean);
    const on = boardsWith.map((bid) => {
      const own = spots.filter((x) => x.board.id === bid);
      const target = kitPlacement(own, dr.size_mm, slots, turn);
      const names = own.slice(0, slots).map((x) => shortSlot(x.slot.name));
      return target && isObj(s.d.placement) && memNear(s.d.placement, target) ? { board: own[0].board, slot: own[0].slot.name, p: target, label: names.length > 1 ? `${names[0]}–${names[names.length - 1]}` : names[0] } : null;
    }).find(Boolean) || null;
    append(slotBox, [h('div', { class: 'stack mem-lay' }, h('span', { class: 'lab' }, t('kit.label'), infoTip(t('kit.help'), t('about', { what: t('kit.label') }))), ...rows), memoryLockRow(s, on)]);
    slotBox.hidden = false;
  }
  /** Whether memory sits locked on `seat` (the place it lies on now, or null), with Unlock or Lock. */
  function memoryLockRow(s, seat) {
    if (!seat) return h('p', { class: 'help mem-state' }, t('mem.notOn'));
    const locked = !!linkOf(s.d) && linkOf(s.d) === linkOf(seat.board);
    if (!linksSupported()) return h('p', { class: 'help mem-state' }, t('mem.on', { label: seat.label, board: seat.board.name }));
    return h('div', { class: 'stack' },
      h('p', { class: 'help mem-state' }, t(locked ? 'mem.locked' : 'mem.unlocked', { label: seat.label, board: seat.board.name })),
      h('div', { class: 'inline' }, locked
        ? btn(t('unlock'), () => unlockMemory(s.i), { sm: true, icon: 'unlink', title: t('mem.unlockTitle') })
        : btn(t('lock'), () => lockMemory(s.i, seat), { sm: true, icon: 'link', title: t('mem.lockTitle') })));
  }
  /* Memory locks onto a board's slots: placed there (dragged near, or with a slot button),
     it is linked with the board and moves with it; dragged away, it is let go. */
  const memCentre = (p) => [p.x + p.w / 2, p.y + p.h / 2];
  const memNear = (p, q) => Math.hypot(memCentre(p)[0] - memCentre(q)[0], memCentre(p)[1] - memCentre(q)[1]) < 0.3;
  const shortSlot = (name) => String(name).replace(/^DIMM_/, '');
  /** Where memory device d can lie on the boards' memory slots: [{board, slot, p, label}], free places only. */
  function memorySeats(d) {
    const dr = cachedDrawing(d.id);
    const spots = boardSlots();
    if (!dr || dr.client || !spots.length || !Array.isArray(dr.size_mm)) return [];
    const sticks = Array.isArray(dr.zones) ? dr.zones.length : 0;
    if (d.setup === 'memory_slots' || sticks > 1) {
      // Every stick in one device: the kit lies on one board's slots as a whole.
      const setup = slotSetups.get(d.id) ?? null;
      const slots = setup ? num(setup.slots, sticks) : sticks;
      const turn = setup ? num(setup.rotation, 0) : 270;
      return [...new Set(spots.map((x) => x.board.id))].map((bid) => {
        const own = spots.filter((x) => x.board.id === bid);
        const p = kitPlacement(own, dr.size_mm, slots, turn);
        const names = own.slice(0, slots).map((x) => shortSlot(x.slot.name));
        return p ? { board: own[0].board, slot: own[0].slot.name, p, label: names.length > 1 ? `${names[0]}–${names[names.length - 1]}` : names[0] } : null;
      }).filter(Boolean);
    }
    return spots.map((spot) => ({ board: spot.board, slot: spot.slot.name, p: slotPlacement(spot, dr.size_mm), label: shortSlot(spot.slot.name) }))
      .filter((x) => !devs().some((o) => o.id !== d.id && o.kind === 'memory' && isObj(o.placement) && memNear(o.placement, x.p)));
  }
  /** The place among `seats` that memory at `p` is dropped near (its centre within a third of its length), or null. */
  function memorySeatNear(seats, p) {
    let best = null;
    for (const seat of seats) {
      const dist = Math.hypot(memCentre(p)[0] - memCentre(seat.p)[0], memCentre(p)[1] - memCentre(seat.p)[1]);
      if (dist <= Math.max(seat.p.w, seat.p.h) * 0.35 && (!best || dist < best.dist)) best = { seat, dist };
    }
    return best?.seat || null;
  }
  /** The place memory device d lies on now and is locked to (linked with that board), or null. */
  function memoryLockedSeat(d) {
    if (d?.kind !== 'memory' || !isObj(d.placement) || !linkOf(d)) return null;
    return memorySeats(d).find((seat) => memNear(d.placement, seat.p) && linkOf(seat.board) === linkOf(d)) || null;
  }
  /** Puts memory i on `seat` and locks it there, in one undo step: linked with the board, so it moves with it. */
  async function lockMemory(i, seat, before = snapshot(i)) {
    const d = devs()[i];
    if (!d) return;
    if (linksSupported() && !linkOf(seat.board)) {
      // The board's first link: it gets one of its own, which the memory joins.
      const link = `link-${Date.now().toString(36)}`;
      try { await patchDevice(seat.board.id, { link }); seat.board.link = link; } catch (e) { reportError(e, t('mem.lockFailed', { name: d.name })); }
    }
    moveTo(i, -1, clampPlacement(seat.p, stage.W, stage.H));
    if (linkOf(seat.board)) d.link = linkOf(seat.board);
    await commit(i, before);
    if (linkOf(d)) toast(t('mem.locked.toast', { name: d.name, label: seat.label, board: seat.board.name }), { kind: 'ok', timeout: 2400 });
    loadLayout(true).catch(() => {});
    renderList();
    refreshSelection();
  }
  /** Lets memory i go from its board, where it is now (dropped off the slots: placed there in the same undo step). */
  async function unlockMemory(i, before = snapshot(i)) {
    const d = devs()[i];
    if (!d) return;
    d.link = null;
    await commit(i, before);
    loadLayout(true).catch(() => {});
    renderList();
    refreshSelection();
  }

  /* CPU sockets: an AIO's pump head goes onto a board's CPU socket, linked with the board. */
  /** The zones of device d that sit on a CPU socket (its pump head), from its drawing. */
  function pumpZones(d) {
    const dr = cachedDrawing(d.id);
    if (!dr || dr.client || !Array.isArray(dr.zones)) return [];
    return dr.zones.map((z, zi) => (z?.mount === 'cpu' ? zi : -1)).filter((zi) => zi >= 0);
  }
  /** A socket's centre on the canvas, and how far from it something still sits on it. */
  function socketSpot(spot) {
    const c = slotPlacement(spot, [0, 0]);
    const p = spot.board.placement;
    const k = (p.w / spot.dr.size_mm[0] + p.h / spot.dr.size_mm[1]) / 2;
    const [, , sw, sh] = spot.slot.rect_mm.map(Number);
    return { x: c.x, y: c.y, reach: (Math.min(sw, sh) * k) / 2 };
  }
  const onSpot = (r, spot) => { const c = socketSpot(spot); return Math.hypot(r.x + r.w / 2 - c.x, r.y + r.h / 2 - c.y) <= c.reach; };
  function renderSocket(s) {
    fill(socketBox);
    socketBox.hidden = true;
    if (!s) return;
    const zs = pumpZones(s.d);
    const boards = devs().filter((x) => x.kind === 'motherboard' && isObj(x.placement));
    const missing = [s.d, ...boards].filter((x) => !cachedDrawing(x.id));
    if (missing.length) {
      // Opened before the drawings came: try again once they are here.
      Promise.all(missing.map((x) => getDrawing(x.id).catch(() => null))).then(() => {
        const now = selected();
        if (now && now.d.id === s.d.id && now.k === s.k && missing.some((x) => cachedDrawing(x.id))) renderSocket(now);
      });
    }
    if (!zs.length) return;
    const parts = Array.isArray(s.d.parts) ? s.d.parts : [];
    const held = parts.map((pt, k) => ({ pt, k })).find(({ pt }) => partZones(pt).some((z) => zs.includes(z)));
    // On a part: only for the pump head's own part.
    if (s.k >= 0 && held?.k !== s.k) return;
    const spots = boardSlots('cpu');
    const zone = devInfo(s.d.id)?.zones?.[zs[0]] || s.d.zones?.[zs[0]];
    const what = (zone?.name || 'pump').toLowerCase().startsWith('pump') ? t('pumpHead') : zoneName(zone.name);
    const lab = h('span', { class: 'lab' }, t('socket.label'));
    if (!spots.length) {
      append(socketBox, [lab, h('p', { class: 'help' }, t('socket.none', { what }))]);
      socketBox.hidden = false;
      return;
    }
    const on = held ? spots.find((spot) => onSpot(held.pt, spot)) : null;
    const linked = !!held?.pt.link;
    const boardsWith = [...new Set(spots.map((x) => x.board.id))];
    const name = (spot) => (boardsWith.length > 1 ? t('socket.of', { slot: spot.slot.name, board: spot.board.name }) : spot.slot.name);
    const buttons = spots.length === 1
      ? [btn(on && linked ? t('socket.onIt') : t('socket.put', { what }), () => seatPump(s.i, null), { sm: true, icon: 'chip', title: t('socket.centres', { what, slot: name(spots[0]), board: spots[0].board.name }) })]
      : spots.map((spot) => btn(t('socket.on', { slot: name(spot) }), () => seatPump(s.i, spot), { sm: true, icon: 'chip', title: t('socket.centres', { what, slot: spot.slot.name, board: spot.board.name }) }));
    buttons.forEach((b, q) => b.setAttribute('aria-pressed', String(!!on && linked && (spots.length === 1 || spots[q] === on))));
    const unlink = linked ? btn(t('unlink'), () => unlinkPart(s.i, held.k), { sm: true, icon: 'unlink', title: t('socket.unlinkTitle', { what }) }) : null;
    const state = on ? (linked ? t('socket.onMoves', { slot: name(on), board: on.board.name }) : t('socket.onNotLinked', { slot: name(on) }))
      : held ? t(linked ? 'socket.ownLinked' : 'socket.own') : t('socket.inDrawing', { name: s.d.name });
    lab.append(infoTip(t('socket.help', { what }), t('about', { what: t('socket.label') })));
    append(socketBox, [lab, h('p', { class: 'help socket-state' }, state), h('div', { class: 'inline wrap' }, buttons, unlink)]);
    socketBox.hidden = false;
  }
  /** Puts device i's pump head on `spot` (a CPU socket), or on the free one nearest to it. */
  async function seatPump(i, spot) {
    const d = devs()[i];
    if (!d) return;
    const before = snapshot(i);
    setSave('', t('saving'));
    try {
      await api.post(`/api/devices/${enc(d.id)}/pump_on_socket`, spot ? { board: spot.board.id, socket: spot.slot.name } : {});
      undo.push(before); if (undo.length > 50) undo.shift();
      redo.length = 0;
      undoBtn.disabled = false;
      redoBtn.disabled = true;
      await loadLayout(true);
      setSave('ok', t('saved'));
      const k = (devs()[indexOf(d.id)]?.parts || []).findIndex((pt) => partZones(pt).some((z) => pumpZones(d).includes(z)));
      if (k >= 0) select(d.id, k);
      toast(t('socket.seated', { name: d.name }), { kind: 'ok', timeout: 2400 });
    } catch (e) {
      setSave('bad', t('notSaved'));
      reportError(e, t('socket.failed'));
    }
  }
  /** Takes part k of device i out of its link: it stays where it is when the board moves. */
  function unlinkPart(i, k) {
    const d = devs()[i];
    if (!d?.parts?.[k]) return;
    const before = snapshot(i);
    const next = { ...d.parts[k] };
    delete next.link;
    d.parts[k] = next;
    commit(i, before);
    refreshSelection();
    renderList();
  }

  /* PCIe slots: a graphics card locks into a board's x16 slot and moves with the board. */
  /** The mm a card's top edge sits above its slot, and how near a slot its corner snaps in (as the service). */
  const CARD_ABOVE_SLOT = 4, CARD_REACH = 30;
  const mountOf = (d) => (isObj(d?.mount) && d.mount.board && d.mount.slot ? d.mount : null);
  const slotsKnown = (d) => !!d && 'mount' in d;
  /** "PCIEX16_2" → "Slot 2". */
  const slotLabel = (name) => { const m = /(\d+)$/.exec(String(name)); return m ? t('card.slot', { n: m[1] }) : String(name); };
  /** Canvas units per mm of a board as it lies. */
  const boardScale = ({ board, dr }) => (board.placement.w / dr.size_mm[0] + board.placement.h / dr.size_mm[1]) / 2;
  /** Where point [x, y] (mm) of a board's drawing is on the canvas, the board turned and mirrored as it lies. */
  function boardPoint({ board, dr }, [x, y]) {
    const p = board.placement;
    let lx = x * (p.w / dr.size_mm[0]) - p.w / 2;
    if (p.mirror) lx = -lx;
    const ly = y * (p.h / dr.size_mm[1]) - p.h / 2;
    const a = (num(p.rotation) * Math.PI) / 180;
    return [p.x + p.w / 2 + lx * Math.cos(a) - ly * Math.sin(a), p.y + p.h / 2 + lx * Math.sin(a) + ly * Math.cos(a)];
  }
  /** A card drawn `mm` big in PCIe slot `spot`: its bracket end at the board's rear edge, its top just above the slot. */
  function cardInSlot(spot, mm) {
    const k = boardScale(spot);
    const w = mm[0] * k, hh = mm[1] * k;
    const [cx, cy] = boardPoint(spot, [mm[0] / 2, num(spot.slot.rect_mm[1]) - CARD_ABOVE_SLOT + mm[1] / 2]);
    const p = spot.board.placement;
    return clampPlacement({ x: cx - w / 2, y: cy - hh / 2, w, h: hh, rotation: mod(num(p.rotation), 360), mirror: !!p.mirror }, stage.W, stage.H);
  }
  /** The size a card is drawn (mm). */
  function cardMm(d) {
    const dr = cachedDrawing(d.id);
    return Array.isArray(dr?.size_mm) ? dr.size_mm : [toMm(d.placement.w), toMm(d.placement.h)];
  }
  /** The PCIe slots of the boards on the layout, each with `taken` (another card is in it) and `by` (that card). */
  function cardSlots(d) {
    return boardSlots('gpu').filter((spot) => spot.board.id !== d.id).map((spot) => {
      const by = devs().find((x) => x.id !== d.id && mountOf(x)?.board === spot.board.id && x.mount.slot === spot.slot.name) || null;
      return { ...spot, taken: !!by, by };
    });
  }
  /** The free slot a card at `p` is near: its top left corner (as drawn) within reach of a card's in that slot. */
  function slotNear(spots, p) {
    const a = (num(p.rotation) * Math.PI) / 180;
    const hw = p.w / 2, hh = p.h / 2;
    const lx = p.mirror ? hw : -hw;
    const corner = [p.x + hw + lx * Math.cos(a) + hh * Math.sin(a), p.y + hh + lx * Math.sin(a) - hh * Math.cos(a)];
    let best = null;
    for (const spot of spots) {
      if (spot.taken) continue;
      const [sx, sy] = boardPoint(spot, [0, num(spot.slot.rect_mm[1]) - CARD_ABOVE_SLOT]);
      const dist = Math.hypot(corner[0] - sx, corner[1] - sy);
      if (dist <= CARD_REACH * boardScale(spot) && (!best || dist < best.dist)) best = { spot, dist };
    }
    return best?.spot || null;
  }
  /**
   * Outlines of where a dragged card or memory would go, one per free place
   * ({board, slot, p, label}); nearHint() marks the one it snaps into.
   */
  let hintEls = [];
  function showHints(items) {
    clearHints();
    const z = stage.cam.z;
    for (const it of items) {
      const p = it.p;
      const [cx, cy] = stage.toScreen(p.x + p.w / 2, p.y + p.h / 2);
      const w = p.w * z, hh = p.h * z;
      const el = h('div', {
        class: 'slot-hint', 'aria-hidden': 'true', dataset: { board: it.board, slot: it.slot },
        style: { left: `${(cx - w / 2).toFixed(1)}px`, top: `${(cy - hh / 2).toFixed(1)}px`, width: `${w.toFixed(1)}px`, height: `${hh.toFixed(1)}px`, transform: p.rotation ? `rotate(${p.rotation}deg)` : '' },
      }, h('span', {}, it.label));
      stage.overlay.append(el);
      hintEls.push({ el, it });
    }
  }
  function slotHints(spots, mm) {
    showHints(spots.filter((spot) => !spot.taken).map((spot) => ({ board: spot.board.id, slot: spot.slot.name, p: cardInSlot(spot, mm), label: slotLabel(spot.slot.name) })));
  }
  function nearHint(at) { for (const x of hintEls) x.el.classList.toggle('near', !!at && x.it.board === at.board.id && x.it.slot === (at.slot?.name ?? at.slot)); }
  function clearHints() { for (const x of hintEls) x.el.remove(); hintEls = []; }
  function renderCard(s) {
    fill(cardBox);
    cardBox.hidden = true;
    if (!s || s.k >= 0 || s.d.kind !== 'gpu' || !slotsKnown(s.d) || !isObj(s.d.placement)) return;
    const boards = devs().filter((x) => x.kind === 'motherboard' && isObj(x.placement));
    const missing = [s.d, ...boards].filter((x) => !cachedDrawing(x.id));
    if (missing.length) {
      // Opened before the drawings came: try again once they are here.
      Promise.all(missing.map((x) => getDrawing(x.id).catch(() => null))).then(() => {
        const now = selected();
        if (now && now.d.id === s.d.id && now.k < 0 && missing.some((x) => cachedDrawing(x.id))) renderCard(now);
      });
    }
    const lab = h('span', { class: 'lab' }, t('card.label'));
    const spots = cardSlots(s.d);
    if (!spots.length) {
      append(cardBox, [lab, h('p', { class: 'help' }, t('card.none'))]);
      cardBox.hidden = false;
      return;
    }
    const m = mountOf(s.d);
    const multi = new Set(spots.map((x) => x.board.id)).size > 1;
    const name = (spot) => (multi ? t('card.of', { slot: slotLabel(spot.slot.name), board: spot.board.name }) : slotLabel(spot.slot.name));
    const isOn = (spot) => !!m && m.board === spot.board.id && m.slot === spot.slot.name;
    const buttons = spots.map((spot) => {
      const b = btn(name(spot), () => seatCard(s.i, spot), {
        sm: true, icon: 'chip', disabled: spot.taken,
        title: spot.taken ? t('card.taken', { name: spot.by.name, slot: spot.slot.name }) : t('card.lockTitle', { slot: spot.slot.name, board: spot.board.name }),
      });
      b.setAttribute('aria-pressed', String(isOn(spot)));
      b.dataset.slot = spot.slot.name;
      if (spot.taken) b.classList.add('taken');
      return b;
    });
    const at = m ? spots.find(isOn) : null;
    const unlock = m ? btn(t('unlock'), () => releaseCard(s.i), { sm: true, icon: 'unlink', title: t('card.unlockTitle') }) : null;
    const state = at ? t('card.in', { slot: at.slot.name, board: at.board.name })
      : m ? t('card.gone') : t('card.notIn');
    lab.append(infoTip(t('card.help'), t('about', { what: t('card.label') })));
    append(cardBox, [lab, h('p', { class: 'help card-state' }, state), h('div', { class: 'inline wrap' }, buttons, unlock)]);
    cardBox.hidden = false;
  }
  /** Locks card i into PCIe slot `spot`. */
  function seatCard(i, spot, before = snapshot(i)) {
    const d = devs()[i];
    if (!d) return;
    d.mount = { board: spot.board.id, slot: spot.slot.name };
    moveTo(i, -1, cardInSlot(spot, cardMm(d)), { carryParts: false });
    commit(i, before);
    stage.restack();
    refreshSelection();
    toast(t('card.seated', { name: d.name, slot: spot.slot.name, board: spot.board.name }), { kind: 'ok', timeout: 2400 });
  }
  /** Takes card i out of its slot: it stays where it is (or where it was dropped), on its own. */
  function releaseCard(i, before = snapshot(i)) {
    const d = devs()[i];
    if (!d) return;
    d.mount = null;
    d.link = null;
    commit(i, before);
    stage.restack();
    refreshSelection();
    renderList();
  }
  function renderBoard(s) {
    fill(boardBox);
    boardBox.hidden = true;
    if (!s || s.k >= 0 || s.d.kind !== 'motherboard') return;
    const ed = boardShapeEditor(devInfo(s.d.id), { compact: true });
    if (!ed) return;
    boardBox.append(ed);
    boardBox.hidden = false;
  }

  /** Puts the devices `ids` into one link (merging the links they had) and saves it. */
  async function linkDevices(ids, { quiet = false } = {}) {
    const list = ids.map((id) => devs()[indexOf(id)]).filter(Boolean);
    if (list.length < 2) return;
    const link = list.map(linkOf).find(Boolean) || `link-${Date.now().toString(36)}`;
    const old = new Set(list.map(linkOf).filter((l) => l && l !== link));
    const join = devs().filter((d) => ids.includes(d.id) || (linkOf(d) && old.has(linkOf(d))));
    try {
      await Promise.all(join.filter((d) => linkOf(d) !== link).map((d) => patchDevice(d.id, { link })));
      for (const d of join) d.link = link;
      if (!quiet) toast(t('link.together', { names: list.map((d) => d.name).join(', ') }), { kind: 'ok', timeout: 2400 });
    } catch (e) { reportError(e, t('link.failed')); }
    loadLayout(true).catch(() => {});
    refreshSelection();
    renderList();
  }
  /** Takes device i out of its link; a device left alone in it is unlinked too. */
  async function unlinkDevice(i) {
    const d = devs()[i];
    const l = linkOf(d);
    const mates = linkedIdx(i).slice(1).map((j) => devs()[j]);
    const gone = mates.length <= 1 ? [d, ...mates] : [d];
    // Parts linked with it (a pump head on the board's socket) are let go too once
    // no device keeps the link.
    const left = devs().some((x) => !gone.includes(x) && linkOf(x) === l);
    const partOwners = left ? [] : devs().filter((x) => Array.isArray(x.parts) && x.parts.some((pt) => pt?.link === l));
    try {
      await Promise.all(gone.map((x) => patchDevice(x.id, { link: '' })));
      for (const x of gone) x.link = null;
      await Promise.all(partOwners.map((x) => {
        x.parts = x.parts.map((pt) => { if (pt?.link !== l) return pt; const next = { ...pt }; delete next.link; return next; });
        return patchDevice(x.id, { parts: clone(x.parts) });
      }));
    } catch (e) { reportError(e, t('link.unlinkFailed', { name: d.name })); }
    loadLayout(true).catch(() => {});
    refreshSelection();
    renderList();
  }
  function linkDialog(i) {
    const d = devs()[i];
    const mine = new Set(linkedIdx(i).map((j) => devs()[j].id));
    const others = devs().filter((x, j) => x.id !== d.id && isObj(x.placement) && !asRows(j) && stage.shows(j));
    if (!others.length) { toast(t('link.noOther')); return; }
    const picked = new Set([...mine].filter((id) => id !== d.id));
    const rows = others.map((x, n) => pickRow({
      checked: picked.has(x.id),
      autofocus: n === 0,
      heading: x.name,
      description: linkOf(x) && !mine.has(x.id) ? t('link.linkedWith', { n: devs().filter((y) => y.id !== x.id && linkOf(y) === linkOf(x)).length }) : null,
      graphic: deviceThumb(x.id, { cls: 'thumb-svg' }),
      onChange: (on) => { if (on) picked.add(x.id); else picked.delete(x.id); ok.disabled = !picked.size && mine.size < 2; },
    }));
    const ok = btn(t('link'), async () => {
      dlg.close();
      const unpicked = [...mine].filter((id) => id !== d.id && !picked.has(id));
      if (unpicked.length) {
        await Promise.all(unpicked.map((id) => patchDevice(id, { link: '' }).catch(() => {})));
        for (const id of unpicked) { const x = devs()[indexOf(id)]; if (x) x.link = null; }
      }
      if (picked.size) await linkDevices([d.id, ...picked]);
      else await unlinkDevice(indexOf(d.id));
    }, { primary: true, disabled: !picked.size });
    const dlg = openDialog({
      heading: t('link.title', { name: d.name }),
      body: html`<p class="dlg-text">${t('link.text')}</p><ul class="kit-picks">${rows}</ul>`,
      footer: [btn(t('cancel'), () => dlg.close()), ok],
    });
  }
  function renderLinks(s) {
    fill(linkBox);
    linkBox.hidden = true;
    if (!s || s.k >= 0 || !linksSupported() || !isObj(s.d.placement)) return;
    const mates = linkedIdx(s.i).slice(1).map((j) => devs()[j]);
    const partMates = linkedParts(s.i).map(([j, q]) => ({ d: devs()[j], q }));
    if (mates.length || partMates.length) {
      linkBox.append(
        h('span', { class: 'lab' }, t('movesWith')),
        h('div', { class: 'inline wrap' }, mates.map((m) => (!stage.shows(indexOf(m.id)) ? h('a', { class: 'chip-btn', href: deviceHref(m.id, 'lighting') }, icon('link'), h('span', {}, m.name)) : h('button', { type: 'button', class: 'chip-btn', title: t('select', { name: m.name }), onclick: () => show(m.id, -1) }, icon('link'), h('span', {}, m.name)))),
          partMates.map(({ d: m, q }) => { const label = `${partLabel(m, m.parts[q])} · ${m.name}`; return h('button', { type: 'button', class: 'chip-btn', title: t('select', { name: label }), onclick: () => show(m.id, q) }, icon('link'), h('span', {}, label)); })),
        h('div', { class: 'inline' }, btn(t('change'), () => linkDialog(s.i), { sm: true, icon: 'link' }), btn(t('unlink'), () => unlinkDevice(s.i), { sm: true, icon: 'unlink', title: t('link.unlinkTitle') })));
    } else {
      linkBox.append(h('div', { class: 'inline' }, btn(t('linkWith'), () => linkDialog(s.i), { sm: true, icon: 'link', title: t('link.withTitle') })));
    }
    linkBox.hidden = false;
  }

  function setSave(state, text) {
    saveState.className = `save-state ${state === 'ok' ? 'ok' : state === 'bad' ? 'bad' : ''}`;
    fill(saveState, state === 'ok' ? icon('check') : state === 'bad' ? icon('warn') : '', text || '');
  }

  /** The mark of a part that moves with a device (a pump head on a board's socket). */
  function partLink(pt) {
    const with_ = pt?.link ? devs().filter((x) => linkOf(x) === pt.link) : [];
    return with_.length ? h('span', { class: 'tree-link', title: t('movesWithNames', { names: with_.map((x) => x.name).join(', ') }) }, icon('link')) : null;
  }

  function renderList() {
    const list = devs();
    fill(devList);
    list.forEach((d, i) => {
      if (!stage.shows(i)) return;
      // An item that is a part: named by its port, or what is on the header, with the hub's or
      // board's name beside it (not twice, for a cooler that is only its pump head).
      const item = (pt, k) => devList.append(h('li', {}, h('button', {
        type: 'button', class: 'tree-item', 'aria-pressed': String(sel?.id === d.id && sel.k === k), dataset: { i: String(i), k: String(k) },
        'aria-label': partLabel(d, pt) === d.name ? d.name : `${partLabel(d, pt)}, ${d.name}`,
        onclick: () => show(d.id, k),
      }, deviceThumb(d.id, { cls: 'thumb-svg' }), h('span', { class: 'tree-name tree-two' }, h('span', {}, partLabel(d, pt)), partLabel(d, pt) === d.name ? null : h('small', { class: 'tree-of' }, d.name)),
      partLink(pt))));
      const parts = stage.shownParts(i).map(([pt, k]) => ({ pt, k }));
      // A hub placed as its rows: each row is an item of its own.
      if (asRows(i)) {
        for (const { pt, k } of parts) item(pt, k);
        return;
      }
      devList.append(h('li', {}, h('button', {
        type: 'button', class: 'tree-item', 'aria-pressed': String(sel?.id === d.id && sel.k < 0), dataset: { i: String(i), k: '-1' },
        onclick: () => show(d.id, -1),
      }, deviceThumb(d.id, { cls: 'thumb-svg' }), h('span', { class: 'tree-name' }, d.name),
      linkOf(d) && linkedIdx(i).length > 1 ? h('span', { class: 'tree-link', title: t('movesWithNames', { names: linkedIdx(i).slice(1).map((j) => devs()[j].name).join(', ') }) }, icon('link')) : null)));
      for (const { pt, k } of parts.filter((x) => !isHeaderPart(x.pt))) {
        devList.append(h('li', { class: 'sub' }, h('button', {
          type: 'button', class: 'tree-item', 'aria-pressed': String(sel?.id === d.id && sel.k === k), dataset: { i: String(i), k: String(k) },
          onclick: () => show(d.id, k),
        }, h('span', { class: 'tree-name' }, partLabel(d, pt)), partLink(pt))));
      }
      for (const { pt, k } of parts.filter((x) => isHeaderPart(x.pt))) item(pt, k);
    });
    const gone = (store.devices || []).filter((d) => {
      const mode = d.enabled === false ? null : stage.modeOf(d.id);
      return mode && mode !== 'linked' && !stage.shows(indexOf(d.id));
    });
    away.hidden = !gone.length;
    awayCount.textContent = t('notShown', { n: gone.length });
    fill(awayList, ...gone.map((d) => h('li', {}, h('a', { class: 'tree-item', href: deviceHref(d.id, 'lighting') }, deviceThumb(d.id, { cls: 'thumb-svg' }), h('span', { class: 'tree-name' }, d.name)))));
    empty.hidden = list.length > 0 && !stage.empty();
    if (stage.empty()) fill(empty, emptyState(t('empty.unlinked'), ''));
    else if (!list.length) fill(empty, emptyState(t('empty.heading'), '', h('a', { class: 'btn', href: '#/devices' }, t('empty.go'))));
  }

  function refreshSelection() {
    const s = selected();
    // The boxes are Arrange's only while it is on (in Effects they show the lighting).
    for (const e of host.active() ? stage.entries : []) {
      const on = !!s && e.i === s.i && e.k === s.k;
      e.box.classList.toggle('sel', on);
      // The rows of a hub and what is on a board's headers are on their own: picking one marks no other.
      e.box.classList.toggle('kin', !!s && !on && ((e.i === s.i && !asRows(s.i) && !onHeader(s.i, s.k) && !onHeader(e.i, e.k)) || (s.k < 0 && e.k < 0 && linkedIdx(s.i).includes(e.i))
        || (s.k < 0 && e.k >= 0 && linkedParts(s.i).some(([j, q]) => j === e.i && q === e.k))));
      e.label?.classList.toggle('sel', on);
      fill(e.box);
      if (on) for (const hk of ['nw', 'ne', 'se', 'sw', 'rot']) e.box.append(h('span', { class: 'hd', dataset: { h: hk }, 'aria-hidden': 'true' }));
    }
    for (const b of devList.querySelectorAll('button')) b.setAttribute('aria-pressed', String(!!s && Number(b.dataset.i) === s.i && Number(b.dataset.k) === s.k));
    // On a narrow stage the picked device's parts are named.
    stage.layoutLabels();
    renderInspector();
    host.changed();
  }

  function showPlacement() {
    const s = selected();
    if (!s) return;
    const p = stage.rectOf(s.i, s.k);
    for (const [k, input] of Object.entries(fields)) {
      if (document.activeElement !== input) input.value = placeText(k, p);
    }
    straighten.disabled = !num(p?.rotation);
    mirrorSw.checked = !!p?.mirror;
    const fixed = fixedShape(s.i, s.k);
    lockBtn.disabled = fixed;
    lockBtn.setAttribute('aria-pressed', String(fixed || lockAspect));
    lockBtn.title = fixed ? t('drawingProportions') : t('keepProportions');
    const dr = cachedDrawing(s.d.id);
    resetSize.hidden = s.k >= 0 || !dr || dr.client;
    if (!resetSize.hidden) resetSize.disabled = Math.round(toMm(p.w)) === Math.round(dr.size_mm[0]) && Math.round(toMm(p.h)) === Math.round(dr.size_mm[1]);
  }

  function renderInspector() {
    const s = selected();
    placeGrid.hidden = !s;
    straighten.parentElement.hidden = !s;
    identBtn.parentElement.hidden = !s || stillOnly(devInfo(s.d.id));
    mirrorRow.hidden = !s;
    partsDet.hidden = !s;
    fill(partFields);
    renderSlots(s);
    renderSocket(s);
    renderCard(s);
    renderBoard(s);
    renderLinks(s);
    if (!s) return;
    const { i, k, d } = s;
    if (k < 0) {
      selTitle.textContent = d.name;
      const dr = cachedDrawing(d.id);
      selInfo.textContent = [KIND_LABEL[d.kind] || t('device'), ledsText(num(d.led_count)), dr && !dr.client ? t('realSizeMm', { w: Math.round(dr.size_mm[0]), h: Math.round(dr.size_mm[1]) }) : null].filter(Boolean).join(', ');
    } else {
      const pt = d.parts[k];
      selTitle.textContent = partLabel(d, pt);
      const z = devInfo(d.id)?.zones?.[pt.zone] || d.zones?.[pt.zone];
      const n = stage.ledsOf(i, k).length;
      const what = num(pt.zones, 1) > 1 ? t('zones', { n: num(pt.zones) }) : zoneName(z?.name) || t('zoneN', { n: pt.zone + 1 });
      const row = isRowPart(pt);
      selInfo.textContent = n && row ? t('part.row', { name: d.name, leds: ledsText(n), what })
        : n && isHeaderPart(pt) ? t('part.header', { name: d.name, leds: ledsText(n), header: pt.header })
        : n ? t('part.of', { name: d.name, leds: ledsText(n), what })
        : row ? t('part.rowIdle', { name: d.name, group: zoneName(pt.group) })
          : z ? t('part.idle', { name: d.name, zone: zoneName(z.name) || t('itsZone'), leds: ledsText(num(z.led_count)) }) : t('part.idleGone', { name: d.name });
      const nameInput = textInput({
        value: pt.name || '', placeholder: partLabel(d, { ...pt, name: '' }), maxlength: 64, label: t('partName'),
        onChange: (v) => {
          const before = snapshot(i);
          d.parts[k] = { ...d.parts[k], name: v.trim().slice(0, 64) };
          stage.setLayout(stage.layout);
          commit(i, before);
          renderList();
          refreshSelection();
        },
      });
      // A row is always placed on its own; a hub placed as its rows has no place to select or rejoin.
      const actions = [
        asRows(i) ? null : btn(t('select', { name: d.name }), () => show(d.id, -1), { sm: true }),
        row ? null : btn(t('rejoin'), () => removeParts(i, [k]), { sm: true, icon: 'rejoin', title: t('rejoinTitle') }),
      ].filter(Boolean);
      // (append() writes a null as the text "null": only real nodes go in.)
      partFields.append(...[h('label', { class: 'field' }, h('span', {}, t('name')), nameInput),
        // A part of one zone can be a ring (a fan on an ARGB header's chain); a row of zones can't.
        num(pt.zones, 1) <= 1 && !row ? h('label', { class: 'switch-row' },
          switchInput({ checked: !!pt.ring, label: t('ring'), onChange: (v) => setRing(i, k, v) }), h('span', {}, t('ring')),
          infoTip(t('ringTip'), t('ringTipTitle'))) : null,
        actions.length ? h('div', { class: 'inline' }, actions) : null].filter(Boolean));
    }
    showPlacement();
    renderZones(s);
  }

  /* Parts of the selected device: zones or runs of LEDs placed on their own. */
  function renderZones(s) {
    const { i, d } = s;
    fill(zonesBody);
    if (!partsSupported()) { zonesBody.append(needsNewer(t('needsParts'))); return; }
    const info = devInfo(d.id);
    const zones = Array.isArray(info?.zones) ? info.zones : (d.zones || []);
    const parts = Array.isArray(d.parts) ? d.parts : [];
    if (!zones.length) { zonesBody.append(h('p', { class: 'help' }, t('noZones'))); return; }
    const listEl = h('ul', { class: 'zone-parts' });
    // A selected row (a hub's port) lists its own zones only, the fans on that port.
    const selPart = s.k >= 0 ? parts[s.k] : null;
    if (selPart && isRowPart(selPart)) {
      partZones(selPart).forEach((zi) => {
        const z = zones[zi];
        if (!z) return;
        listEl.append(h('li', { class: 'zp' }, h('div', { class: 'zp-head' }, h('span', { class: 'zp-name' }, zoneName(z.name) || t('zoneTitle', { n: zi + 1 })),
          h('span', { class: 'help' }, ledsText(num(z.led_count))))));
      });
      zonesBody.append(listEl);
      return;
    }
    // A device that comes in rows (a hub's ports) is always placed as its rows, each on its own.
    const inRow = (pt) => num(pt.zones, 1) > 1 || isRowPart(pt);
    zones.forEach((z, zi) => {
      const mine = parts.map((pt, k) => ({ pt, k })).filter((x) => !inRow(x.pt) && x.pt.zone === zi);
      const row = parts.map((pt, k) => ({ pt, k })).find((x) => inRow(x.pt) && partZones(x.pt).includes(zi));
      if (row) {
        const [inBefore, inAfter = ''] = t('zone.in', { leds: ledsText(num(z.led_count)) }).split('{part}');
        listEl.append(h('li', { class: 'zp' },
          h('div', { class: 'zp-head' }, h('span', { class: 'zp-name' }, zoneName(z.name) || t('zoneTitle', { n: zi + 1 })),
            h('span', { class: 'help' }, inBefore,
              h('button', { type: 'button', class: 'linkish', onclick: () => show(d.id, row.k) }, partLabel(d, row.pt)), inAfter))));
        return;
      }
      const n = num(z.led_count);
      const whole = mine.find(({ pt }) => num(pt.start) === 0 && (pt.count == null || num(pt.count) >= n));
      const splittable = !z.layout || ['linear', 'single', 'points'].includes(z.layout.type);
      const state = whole ? t('zone.own', { leds: ledsText(n) }) : mine.length ? t('zone.split', { leds: ledsText(n), n: mine.length }) : t('zone.with', { leds: ledsText(n) });
      const actions = [];
      // One zone is the whole device: move the device itself instead.
      if (!mine.length && zones.length > 1) actions.push(btn(t('placeSeparately'), () => detachZone(i, zi), { sm: true, icon: 'detach', title: t('placeSeparatelyTitle') }));
      if (splittable && n > 1 && d.kind !== 'memory') actions.push(btn(mine.length && !whole ? t('changeRuns') : t('split'), () => splitZone(i, zi), { sm: true, icon: 'split', title: t('splitTitle') }));
      if (mine.length) actions.push(btn(mine.length > 1 ? t('rejoinAll') : t('rejoin'), () => removeParts(i, mine.map((x) => x.k)), { sm: true, icon: 'rejoin' }));
      listEl.append(h('li', { class: 'zp' },
        h('div', { class: 'zp-head' }, h('span', { class: 'zp-name' }, zoneName(z.name) || t('zoneTitle', { n: zi + 1 })), h('span', { class: 'help' }, state)),
        mine.length ? h('div', { class: 'zp-parts' }, mine.map(({ pt, k }) => h('div', { class: 'zp-part', 'aria-current': sel?.id === d.id && sel.k === k ? 'true' : null },
          h('button', { type: 'button', class: 'linkish', onclick: () => show(d.id, k) },
            partLabel(d, pt), h('small', {}, pt.count == null && !num(pt.start) ? t(pt.ring ? 'run.wholeRing' : 'run.whole')
              : t(pt.ring ? 'run.ledsRing' : 'run.leds', { from: num(pt.start) + 1, to: pt.count == null ? n : Math.min(n, num(pt.start) + num(pt.count)) }))),
          iconBtn('rejoin', t('rejoinPart', { name: partLabel(d, pt) }), () => removeParts(i, [k]))))) : null,
        h('div', { class: 'zp-actions' }, actions)));
    });
    const orphans = parts.map((pt, k) => ({ pt, k })).filter(({ pt }) => !zones[pt.zone]);
    if (orphans.length) {
      listEl.append(h('li', { class: 'zp' }, h('span', { class: 'help warn-text' }, t('orphans', { n: orphans.length })),
        h('div', { class: 'zp-actions' }, btn(t('removeThem'), () => removeParts(i, orphans.map((x) => x.k)), { sm: true, icon: 'trash' }))));
    }
    // What parts are: in the tip on the Parts heading.
    zonesBody.append(listEl);
  }

  function select(id, k = -1) {
    sel = id ? { id, k } : null;
    refreshSelection();
  }

  /**
   * Selects box (id, k) from outside the stage (the list, a link, the address)
   * with the focus on it, and brings it out from under the placement if that
   * covers it: the stage pans just so far.
   */
  function show(id, k = -1) {
    select(id, k);
    const s = selected();
    const box = s && stage.entry(s.i, s.k)?.box;
    if (!box) return;
    box.focus({ preventScroll: true });
    const panel = slots.right.closest('.lt-right');
    if (!panel || panel.hidden || getComputedStyle(panel).position !== 'absolute') return;
    const b = box.getBoundingClientRect(), p = panel.getBoundingClientRect(), st = stage.el.getBoundingClientRect();
    const over = b.right + 24 - p.left;
    if (over > 0) stage.pan(-Math.min(over, Math.max(0, b.left - st.left - 24)), 0);
  }

  /** Shows rectangle `next` for box (i, k) and moves its LEDs along, before saving. */
  function moveTo(i, k, next, { carryParts = true } = {}) {
    const d = devs()[i];
    const prev = stage.rectOf(i, k);
    if (!prev) return;
    const leds = stage.ledsOf(i, k);
    const local = ledLocal(stage, leds, prev);
    const flip = !!prev.mirror !== !!next.mirror;
    if (k < 0) d.placement = { ...d.placement, ...next };
    else d.parts[k] = { ...d.parts[k], ...next };
    applyLocal(stage, leds, local, stage.rectOf(i, k), flip);
    if (k < 0 && carryParts && Array.isArray(d.parts) && d.parts.length) {
      const dx = next.x - prev.x, dy = next.y - prev.y;
      if (dx || dy) {
        d.parts.forEach((pt, q) => {
          // A linked part (a pump head on a board's socket) moves with what it is linked with.
          // What is on a board's header is an item by itself.
          if (pt?.link || isHeaderPart(pt)) return;
          const pl = stage.ledsOf(i, q);
          const pLocal = ledLocal(stage, pl, pt);
          d.parts[q] = { ...pt, ...clampPlacement({ ...rectOfPart(pt), x: pt.x + dx, y: pt.y + dy }, stage.W, stage.H) };
          applyLocal(stage, pl, pLocal, d.parts[q]);
        });
      }
    }
    stage.changed();
    showPlacement();
  }

  /**
   * Lays part k of device i out as a ring, or as its zone has it. A ring in a long
   * strip's rectangle would be a flat oval, so such a part becomes a fan's square,
   * 120 mm, where it was (one drawn from a product drawing keeps its real size).
   */
  function setRing(i, k, on) {
    const d = devs()[i];
    if (!d?.parts?.[k]) return;
    const before = snapshot(i);
    const next = { ...d.parts[k] };
    if (on) {
      next.ring = true;
      const r = rotatedBBox(next);
      if (!fixedShape(i, k) && Math.max(next.w, next.h) > 1.25 * Math.min(next.w, next.h)) {
        const side = fromMm(120);
        Object.assign(next, clampPlacement({ ...rectOfPart(next), x: r.x + r.w / 2 - side / 2, y: r.y + r.h / 2 - side / 2, w: side, h: side }, stage.W, stage.H));
      }
    } else delete next.ring;
    d.parts[k] = next;
    stage.setLayout(stage.layout);
    refreshSelection();
    commit(i, before);
  }

  function setMirror(v) {
    const s = selected();
    if (!s) return;
    const before = snapshot(s.i);
    moveTo(s.i, s.k, { ...stage.rectOf(s.i, s.k), mirror: v }, { carryParts: false });
    commit(s.i, before);
  }

  let pendingCommits = 0;
  async function commit(i, before, { record = true, redoing = false } = {}) {
    const d = devs()[i];
    if (!d) return;
    const body = {};
    if (JSON.stringify(before.placement) !== JSON.stringify(d.placement)) body.placement = clone(d.placement);
    if (before.parts && JSON.stringify(before.parts) !== JSON.stringify(d.parts)) body.parts = clone(d.parts);
    // A graphics card into a slot (POST .../gpu_in_slot) or out of one (mount: null).
    const remount = 'mount' in before && JSON.stringify(before.mount ?? null) !== JSON.stringify(d.mount ?? null);
    const seat = remount ? mountOf(d) : null;
    if (remount && !seat) { body.mount = null; body.link = ''; }
    if ('memLink' in before && (before.memLink ?? null) !== (d.link ?? null)) body.link = d.link || '';
    if (!Object.keys(body).length && !seat) return;
    if (body.placement && !partsSupported() && body.placement.mirror === undefined) delete body.placement.mirror;
    if (record) { undo.push(before); if (undo.length > 50) undo.shift(); if (!redoing) redo.length = 0; }
    undoBtn.disabled = !undo.length;
    redoBtn.disabled = !redo.length;
    pendingCommits++;
    setSave('', t('saving'));
    try {
      let res = Object.keys(body).length ? await patchDevice(d.id, body) : null;
      if (seat) res = await api.post(`/api/devices/${enc(d.id)}/gpu_in_slot`, { board: seat.board, slot: seat.slot });
      const cur = devs().find((x) => x.id === d.id);
      if (cur && remount && res) { cur.mount = res.mount ?? null; cur.link = res.link ?? null; }
      if (cur && !dragging) {
        if (isObj(res?.placement)) cur.placement = res.placement;
        if (Array.isArray(res?.parts)) cur.parts = res.parts;
        const info = devInfo(d.id);
        if (info) { if (isObj(res?.placement)) info.placement = res.placement; if (Array.isArray(res?.parts)) info.parts = res.parts; }
        stage.changed();
        showPlacement();
      }
      // Cards in a board's slots follow the board (the service puts them there).
      const carries = d.kind === 'motherboard' && devs().some((x) => mountOf(x)?.board === d.id);
      if (body.parts || remount || carries || (body.placement && before.placement?.mirror !== body.placement.mirror)) loadLayout(true).catch(() => {});
      if (--pendingCommits === 0) setSave('ok', t('saved'));
    } catch (e) {
      pendingCommits--;
      setSave('bad', t('notSaved'));
      reportError(e, t('moveFailed', { name: d.name }));
      if (record) undo.pop();
      undoBtn.disabled = !undo.length;
      restore(before);
    }
  }

  /** Saves the devices of `befores` (snapshots from before a linked move) as one undo step. */
  async function commitMany(befores, { record = true, redoing = false } = {}) {
    if (befores.length === 1) return commit(indexOf(befores[0].id), befores[0], { record, redoing });
    if (record) { undo.push(befores); if (undo.length > 50) undo.shift(); if (!redoing) redo.length = 0; }
    undoBtn.disabled = !undo.length;
    redoBtn.disabled = !redo.length;
    await Promise.all(befores.map((b) => (indexOf(b.id) < 0 ? null : commit(indexOf(b.id), b, { record: false }))));
  }

  function restore(snap) {
    const i = devs().findIndex((x) => x.id === snap.id);
    if (i < 0) return;
    const d = devs()[i];
    if ('mount' in snap) { d.mount = snap.mount; d.link = snap.link; }
    if ('memLink' in snap) d.link = snap.memLink;
    const sameParts = JSON.stringify(snap.parts) === JSON.stringify(d.parts ?? null);
    if (sameParts) moveTo(i, -1, snap.placement, { carryParts: false });
    else {
      d.placement = snap.placement;
      if (snap.parts) d.parts = snap.parts;
      stage.setLayout(stage.layout);
      renderList();
    }
    refreshSelection();
  }

  /** Undo or redo of a linked move: every device back to its snapshot, saved as one step. */
  async function swapMany(snaps, toRedo) {
    const live = snaps.filter((b) => indexOf(b.id) >= 0);
    if (!live.length) return;
    const nows = live.map((b) => snapshot(indexOf(b.id)));
    if (toRedo) { redo.push(nows); redoBtn.disabled = false; }
    for (const b of live) restore(b);
    if (toRedo) await Promise.all(live.map((b, q) => commit(indexOf(b.id), nows[q], { record: false })));
    else await commitMany(nows, { record: true, redoing: true });
  }

  async function undoLast() {
    const u = undo.pop();
    undoBtn.disabled = !undo.length;
    if (!u) return;
    if (Array.isArray(u)) { await swapMany(u, true); return; }
    const i = devs().findIndex((d) => d.id === u.id);
    if (i < 0) return;
    const now = snapshot(i);
    redo.push(now);
    redoBtn.disabled = false;
    // A device that isn't on the canvas now goes back too, unseen: it isn't selected.
    if (sel?.id !== u.id && stage.shows(i)) sel = { id: u.id, k: -1 };
    if (sel?.id === u.id && u.parts && sel.k >= u.parts.length) sel.k = -1;
    restore(u);
    await commit(devs().findIndex((d) => d.id === u.id), now, { record: false });
  }

  async function redoLast() {
    const r = redo.pop();
    redoBtn.disabled = !redo.length;
    if (!r) return;
    if (Array.isArray(r)) { await swapMany(r, false); return; }
    const i = devs().findIndex((d) => d.id === r.id);
    if (i < 0) return;
    const now = snapshot(i);
    restore(r);
    await commit(devs().findIndex((d) => d.id === r.id), now, { record: true, redoing: true });
  }

  function takenRects(i) {
    const out = [];
    devs().forEach((x, j) => {
      if (j !== i && isObj(x.placement) && !asRows(j)) out.push(rotatedBBox(x.placement));
      for (const pt of Array.isArray(x.parts) ? x.parts : []) out.push(rotatedBBox(pt));
    });
    return out;
  }

  function detachZone(i, zi) {
    const d = devs()[i];
    const info = devInfo(d.id);
    const zone = (info?.zones || d.zones || [])[zi];
    const dr = cachedDrawing(d.id);
    // What is on a motherboard's header goes back to being the item it was (every fan of a row).
    const item = dr && !dr.client ? dr.headers.find((g) => zi >= num(g.zone) && zi < num(g.zone) + num(g.zones, 1)
      && !(d.parts || []).some((pt) => partZones(pt).some((z) => z >= num(g.zone) && z < num(g.zone) + num(g.zones, 1)))) : null;
    const what = item ? { zone: num(item.zone), zones: num(item.zones, 1), header: item.name, label: item.label } : { zone: zi };
    const zr = dr && !dr.client ? zonesBox(dr, partZones(what)) : null;
    const size = Array.isArray(zr) ? { w: fromMm(zr[2]), h: fromMm(zr[3]) } : partSize({ ...d, zones: info?.zones || d.zones }, zone, null);
    const at = placeBeside(d, size, stage.W, stage.H, takenRects(i));
    const before = snapshot(i);
    d.parts = [...(d.parts || []), { ...what, start: 0, count: null, name: '', ...clampPlacement({ ...at, ...size, rotation: 0, mirror: false }, stage.W, stage.H) }];
    sel = { id: d.id, k: d.parts.length - 1 };
    stage.setLayout(stage.layout);
    renderList();
    refreshSelection();
    commit(i, before);
    toast(t('detached', { zone: item?.label || zoneName(zone?.name) || t('theZone'), name: d.name }), { kind: 'ok', timeout: 2400 });
  }

  async function splitZone(i, zi) {
    const d = devs()[i];
    const info = devInfo(d.id);
    const zones = info?.zones || d.zones || [];
    const existing = (d.parts || []).filter((pt) => pt.zone === zi);
    const runs = await splitDialog({ dev: { ...d, zones }, zoneIndex: zi, runs: existing.length ? existing : null, maxRuns: Math.max(1, 64 - (d.parts || []).filter((pt) => pt.zone !== zi).length) });
    if (!runs || signal.aborted) return;
    const j = devs().findIndex((x) => x.id === d.id);
    if (j < 0) return;
    const before = snapshot(j);
    const keep = (d.parts || []).filter((pt) => pt.zone !== zi);
    const taken = takenRects(j).filter((r) => !existing.some((pt) => { const b = rotatedBBox(pt); return b.x === r.x && b.y === r.y && b.w === r.w && b.h === r.h; }));
    const made = runs.map((r, q) => {
      const old = existing[q];
      const size = old ? { w: old.w, h: old.h } : r.ring ? { w: fromMm(120), h: fromMm(120) } : partSize({ ...d, zones }, zones[zi], r.count == null ? num(zones[zi]?.led_count) - r.start : r.count);
      const at = old ? { x: old.x, y: old.y } : placeBeside(d, size, stage.W, stage.H, taken);
      const rect = clampPlacement({ ...at, ...size, rotation: old ? num(old.rotation) : 0, mirror: old ? !!old.mirror : false }, stage.W, stage.H);
      taken.push(rotatedBBox(rect));
      return { zone: zi, start: r.start, count: r.count, name: r.name, ...(r.ring ? { ring: true } : {}), ...rect };
    });
    d.parts = [...keep, ...made];
    sel = { id: d.id, k: keep.length };
    stage.setLayout(stage.layout);
    renderList();
    refreshSelection();
    commit(j, before);
  }

  function removeParts(i, ks) {
    const d = devs()[i];
    const before = snapshot(i);
    const gone = new Set(ks);
    d.parts = (d.parts || []).filter((_, k) => !gone.has(k));
    sel = { id: d.id, k: -1 };
    stage.setLayout(stage.layout);
    renderList();
    refreshSelection();
    commit(i, before);
  }

  /** Smart guides: a moved box snaps its edges and centre to other boxes (6 px), not to devices moving with it. */
  function snapper(i, k, moving = new Set(), movingParts = new Set()) {
    const others = [];
    devs().forEach((x, j) => {
      const rects = [];
      if (!stage.shows(j)) return;
      if (!(j === i && k < 0) && !(k < 0 && moving.has(j)) && isObj(x.placement) && !asRows(j)) rects.push(x.placement);
      stage.shownParts(j).forEach(([pt, q]) => { if (!(j === i && q === k) && !movingParts.has(`${j}:${q}`)) rects.push(pt); });
      for (const r of rects) { const b = rotatedBBox(r); others.push(b); }
    });
    const xs = [], ys = [];
    for (const b of others) { xs.push(b.x, b.x + b.w / 2, b.x + b.w); ys.push(b.y, b.y + b.h / 2, b.y + b.h); }
    return (p) => {
      const tol = 6 / stage.cam.z;
      const b = rotatedBBox(p);
      const mine = { x: [b.x, b.x + b.w / 2, b.x + b.w], y: [b.y, b.y + b.h / 2, b.y + b.h] };
      let bestX = null, bestY = null;
      for (const v of xs) for (const m of mine.x) { const dd = v - m; if (Math.abs(dd) < tol && (!bestX || Math.abs(dd) < Math.abs(bestX.d))) bestX = { d: dd, at: v }; }
      for (const v of ys) for (const m of mine.y) { const dd = v - m; if (Math.abs(dd) < tol && (!bestY || Math.abs(dd) < Math.abs(bestY.d))) bestY = { d: dd, at: v }; }
      stage.showGuides(bestX?.at ?? null, bestY?.at ?? null);
      const snapMm = fromMm(1);
      return {
        ...p,
        x: bestX ? p.x + bestX.d : Math.round(p.x / snapMm) * snapMm,
        y: bestY ? p.y + bestY.d : Math.round(p.y / snapMm) * snapMm,
      };
    };
  }

  // Pointer: move, resize, rotate; pan with space, the middle button or on empty space.
  let dragging = false;
  let spaceDown = false;
  stage.el.addEventListener('pointerdown', (e) => {
    if (!host.active()) return;
    // What was typed for the selected device goes to it before another one, or none, is selected.
    leaveField();
    const box = e.target.closest('.dev-box');
    if (e.button === 1 || (e.button === 0 && (spaceDown || !box))) {
      e.preventDefault();
      const lets = !box && e.button === 0 && !spaceDown;
      host.pan(e, () => { if (lets) select(null); });
      return;
    }
    if (e.button !== 0 || !box) return;
    const i = Number(box.dataset.i), k = Number(box.dataset.k);
    const d = devs()[i];
    if (!d) return;
    if (sel?.id !== d.id || sel.k !== k) select(d.id, k);
    e.preventDefault();
    const live = stage.entry(i, k)?.box || box;
    live.focus({ preventScroll: true });
    const handle = e.target.closest('[data-h]');
    const mode = handle ? handle.dataset.h : 'move';
    const rect = stage.el.getBoundingClientRect();
    const units = (ev) => stage.toUnits(ev.clientX - rect.left, ev.clientY - rect.top);
    const before = snapshot(i);
    const p0 = { ...stage.rectOf(i, k) };
    const start = units(e);
    // A graphics card snaps into a PCIe slot it is dragged near; a card in a slot is dragged out of it alone.
    const card = k < 0 && mode === 'move' && d.kind === 'gpu' && slotsKnown(d) ? { spots: cardSlots(d), mm: cardMm(d), was: mountOf(d), at: null } : null;
    if (card && !card.spots.some((x) => !x.taken)) card.spots = [];
    // Memory snaps onto a board's slots and locks there; memory locked on them is dragged off alone.
    const mem = k < 0 && mode === 'move' && d.kind === 'memory' && linksSupported() ? { seats: memorySeats(d), was: memoryLockedSeat(d), at: null } : null;
    if (d.kind === 'memory') slotSetup(d.id).catch(() => {});
    // Moving a linked device moves the devices and parts linked with it (resizing and rotating don't).
    const { group, parts: linkedPs, owners } = k < 0 && mode === 'move' && !card?.was && !mem?.was ? moveGroup(i) : { group: [i], parts: [], owners: [i] };
    const befores = owners.map((j) => snapshot(j));
    const starts = new Map(group.map((j) => [j, { ...stage.rectOf(j, -1) }]));
    const partStarts = linkedPs.map(([j, q]) => ({ j, q, p: { ...stage.rectOf(j, q) } }));
    const snap = snapper(i, k, new Set(group), new Set(linkedPs.map(([j, q]) => `${j}:${q}`)));
    let moved = false;
    const ledsWere = stage.pos.slice();
    live.setPointerCapture(e.pointerId);
    live.classList.add('drag');
    dragging = true;
    const onMove = (ev) => {
      if (!moved && Math.hypot(ev.clientX - e.clientX, ev.clientY - e.clientY) < 3) return;
      moved = true;
      const next = dragPlacement(mode, p0, start, units(ev), ev, stage.W, stage.H, mode === 'move' ? snap : null, fixedShape(i, k));
      if (group.length > 1 || partStarts.length) moveLinked(i, starts, next, partStarts);
      else moveTo(i, k, next);
      if (card?.spots.length) {
        if (!hintEls.length) slotHints(card.spots, card.mm);
        card.at = slotNear(card.spots, stage.rectOf(i, -1));
        nearHint(card.at);
      }
      if (mem?.seats.length && group.length === 1) {
        if (!hintEls.length) showHints(mem.seats.map((seat) => ({ board: seat.board.id, slot: seat.slot, p: seat.p, label: seat.label })));
        mem.at = memorySeatNear(mem.seats, stage.rectOf(i, -1));
        nearHint(mem.at);
      }
    };
    const end = () => {
      live.removeEventListener('pointermove', onMove);
      live.removeEventListener('pointerup', onUp);
      live.removeEventListener('pointercancel', cancel);
      live.classList.remove('drag');
      dragging = false;
      host.dragging(null);
      stage.showGuides(null, null);
      clearHints();
      stage.layoutLabels();
    };
    // Taken away (a second finger made it a pinch): everything is back where it was, nothing is saved.
    const cancel = () => {
      end();
      if (!moved) return;
      for (const b of befores) Object.assign(devs()[indexOf(b.id)], { placement: b.placement, ...(b.parts ? { parts: b.parts } : {}) });
      stage.pos.set(ledsWere);
      stage.changed();
      showPlacement();
    };
    const onUp = () => {
      end();
      if (!moved) return;
      if (card?.at) {
        // Into the slot: the others that moved with it are saved where they are.
        const rest = befores.filter((b) => b.id !== d.id);
        if (rest.length) commitMany(rest);
        seatCard(i, card.at, before);
        return;
      }
      if (card?.was) { releaseCard(i, before); return; }
      if (mem?.at) {
        const rest = befores.filter((b) => b.id !== d.id);
        if (rest.length) commitMany(rest);
        lockMemory(i, mem.at, before);
        return;
      }
      if (mem?.was) { unlockMemory(i, before); return; }
      if (owners.length > 1) commitMany(befores); else commit(i, before);
    };
    live.addEventListener('pointermove', onMove);
    live.addEventListener('pointerup', onUp);
    live.addEventListener('pointercancel', cancel);
    host.dragging(cancel);
  });
  document.addEventListener('keydown', (e) => { if (host.active() && e.code === 'Space' && !e.target.closest('input, textarea, select, button, a')) { spaceDown = true; stage.el.classList.add('can-pan'); if (stage.el.matches(':hover')) e.preventDefault(); } }, { signal });
  document.addEventListener('keyup', (e) => { if (e.code === 'Space') { spaceDown = false; stage.el.classList.remove('can-pan'); } }, { signal });

  stage.overlay.addEventListener('focusin', (e) => {
    if (!host.active()) return;
    const box = e.target.closest('.dev-box');
    if (!box) return;
    const d = devs()[Number(box.dataset.i)];
    const k = Number(box.dataset.k);
    if (d && (sel?.id !== d.id || sel.k !== k)) select(d.id, k);
  });

  // Keyboard: arrows move 1 mm (Shift 10) with the devices linked to it, Alt+arrows resize, [ and ] rotate.
  let keyBefore = null;
  const keyCommit = debounce(() => {
    const befores = keyBefore;
    keyBefore = null;
    if (befores?.length) commitMany(befores.filter((b) => indexOf(b.id) >= 0));
  }, 450);
  stage.overlay.addEventListener('keydown', (e) => {
    if (!host.active()) return;
    const box = e.target.closest('.dev-box');
    if (!box) return;
    const i = Number(box.dataset.i), k = Number(box.dataset.k);
    const p = { ...stage.rectOf(i, k) };
    const step = fromMm(e.shiftKey ? 10 : 1);
    let next = null;
    if (e.key === 'Escape') { e.stopPropagation(); select(null); box.blur(); return; }
    if (e.code === 'BracketLeft' || e.code === 'BracketRight') {
      const delta = (e.code === 'BracketLeft' ? -1 : 1) * (e.shiftKey ? 1 : 15);
      next = { ...p, rotation: mod(num(p.rotation) + delta, 360) };
    } else if (e.key.startsWith('Arrow')) {
      const dx = e.key === 'ArrowLeft' ? -step : e.key === 'ArrowRight' ? step : 0;
      const dy = e.key === 'ArrowUp' ? -step : e.key === 'ArrowDown' ? step : 0;
      next = e.altKey ? { ...p, w: p.w + dx, h: p.h + dy } : { ...p, x: p.x + dx, y: p.y + dy };
    }
    if (!next) return;
    e.preventDefault();
    const moving = e.key.startsWith('Arrow') && !e.altKey;
    const { group, parts: linkedPs, owners } = k < 0 && moving ? moveGroup(i) : { group: [i], parts: [], owners: [i] };
    // A different box than the pending nudges: save those first.
    if (keyBefore && (keyBefore[0].id !== devs()[i].id || keyBefore.length !== owners.length)) keyCommit.flush();
    if (!keyBefore) keyBefore = owners.map((j) => snapshot(j));
    if (group.length > 1 || linkedPs.length) moveLinked(i, new Map(group.map((j) => [j, { ...stage.rectOf(j, -1) }])), next, linkedPs.map(([j, q]) => ({ j, q, p: { ...stage.rectOf(j, q) } })));
    else moveTo(i, k, clampPlacement(next, stage.W, stage.H));
    setSave('', t('unsaved'));
    keyCommit();
  });

  // Ctrl+Z undoes, Ctrl+Y and Ctrl+Shift+Z redo, outside fields that take typing.
  document.addEventListener('keydown', (e) => {
    if (!host.active() || !(e.ctrlKey || e.metaKey) || e.altKey || typing(e.target) || document.querySelector('dialog[open]')) return;
    const k = e.key.toLowerCase();
    if (k !== 'z' && k !== 'y') return;
    e.preventDefault();
    keyCommit.flush();
    if (k === 'y' || e.shiftKey) redoLast(); else undoLast();
  }, { signal });

  function applyLayout(layout) {
    if (dragging || !layout || pendingCommits) {
      if (layout && !signal.aborted) setTimeout(() => { if (store.layout === layout && !dragging) applyLayout(layout); }, 400);
      return;
    }
    stage.setLayout(layout);
    renderList();
    refreshSelection();
  }

  // Other devices follow the linked lighting than before: a selected one that went isn't selected any more.
  stage.onShown = () => {
    if (sel && !stage.shows(indexOf(sel.id))) sel = null;
    renderList();
    refreshSelection();
  };
  on('layout', applyLayout, signal);
  on('devices', () => { stage.artDirty = true; requestDraw(); renderList(); if (selected()) renderInspector(); }, signal);
  on('drawing', () => { if (selected()) showPlacement(); }, signal);
  if (store.layout) applyLayout(store.layout);
  loadLayout(true).catch((e) => { if (!signal.aborted) slots.notes.append(note(t('loadFailed', { why: e.message }), 'bad')); });
  Promise.all([loadDevices(true), loadScene(true).catch(() => null)]).then(() => { if (!signal.aborted) { renderList(); stage.changed(); } }).catch(() => {});
  return {
    /** Whether the placement shows: a device or part is selected. */
    hasRight: () => !!selected(),
    hasLibrary: () => false,
    /** The mode came on (its boxes are buttons again: the selection's marks back on them) or went. @param {boolean} on */
    activate(on) {
      if (!on) { keyCommit.flush(); spaceDown = false; stage.el.classList.remove('can-pan'); clearHints(); }
      renderList();
      refreshSelection();
    },
    /** Escape: the selection goes. Whether there was one. */
    escape() {
      if (!selected()) return false;
      select(null);
      return true;
    },
    clearSelection() { select(null); },
    /** Selects device `id` (`#/lighting/layout/<id>`), with the focus on its box. @param {string} id */
    focus(id) {
      if (!stage.shows(indexOf(id)) && !away.hidden) away.open = true;
      show(id, -1);
    },
    cleanup: () => { keyCommit.flush(); },
  };
}
