// Components: LED layouts of fans and other parts, their files and their editor.

import { clone, num } from '../lib/util.js';
import { api, btn, busy, fill, h, iconBtn, svg, toast, vh } from '../core.js';
import { openDialog } from '../kit/dialog.js';
import { numberInput, segmented, selectInput, switchInput, textInput } from '../ui.js';
import { formatList, messages } from '../lib/i18n.js';
import { readPoints } from '../lib/points-text.js';

const tr = messages('modules.component-editor', {
  picture: '{name}: LED layout',
  ledTitle: 'LED {n}: {group} {index}',
  myFan: 'My fan',
  ring: 'Ring',
  myStrip: 'My strip',
  strip: 'Strip',
  hubRing: 'Hub ring',
  outerRing: 'Outer ring',
  cantCheck: 'This service version can’t check components.',
  shape: 'Shape',
  arc: 'Arc',
  line: 'Line',
  points: 'Points',
  groupName: 'Group name',
  earlier: 'Earlier on the wire',
  later: 'Later on the wire',
  removeGroup: 'Remove this group',
  centre: 'Centre (mm)',
  radiusMm: 'Radius (mm)',
  radius: 'Radius',
  firstLedAt: 'First LED at (°)',
  fromAngle: 'From (°)',
  startAngle: 'Start angle',
  angleHelp: '0 is 12 o’clock, 90 is 3 o’clock',
  direction: 'Direction',
  clockwise: 'Clockwise',
  anticlockwise: 'Anticlockwise',
  toAngle: 'To (°)',
  endAngle: 'End angle',
  from: 'From (mm)',
  to: 'To (mm)',
  pointsLabel: 'Points, one "x, y" per line in mm',
  pointsMm: 'Points (mm, one “x, y” per line)',
  pointsBad: { one: 'Line {lines} can’t be read: two numbers, such as 12.5, 40', other: 'Lines {lines} can’t be read: two numbers each, such as 12.5, 40' },
  backwards: 'Wire runs backwards',
  ledSizeMm: 'LED size (mm)',
  ledSize: 'LED size',
  groupNo: 'Group {n}',
  stripNo: 'Strip {n}',
  ringNo: 'Ring {n}',
  name: 'Name',
  id: 'Id',
  lianLiCodes: 'Lian Li wireless fan type codes',
  linkTypes: 'iCUE LINK device types',
  linkExample: 'e.g. 12 or 12:0',
  box: 'Box (mm, width × height)',
  kind: 'Kind',
  fan: 'Fan',
  round: 'Round',
  other: 'Other',
  description: 'Description',
  author: 'Author',
  fixedId: 'Fixed once saved',
  idHelp: 'How files know it',
  vendor: 'Vendor',
  'fits.lianLi': 'Where it fits: Lian Li wireless fan type',
  'fits.lianLiHelp': 'The code Candela names for fans it has no layout for (Devices page, after a rescan). Several: 40, 41 or 40-43.',
  'fits.link': 'Where it fits: iCUE LINK device',
  'fits.linkHelp': 'The device type Candela names for LINK devices it has no layout for, or type:model for that model only. Several: 12, 13:1.',
  'fits.corsair': 'Where it fits: Corsair RGB channels',
  'fits.corsairSwitch': 'Fits the Commander and Lighting Node channels and ports',
  'fits.corsairText': 'Commander CORE ports, Commander PRO and Lighting Node channels',
  'fits.corsairHelp': 'A fan, strip or block on Corsair’s older RGB controllers: picked by hand on a Lighting Node or Commander PRO channel, matched by its LED count on a Commander CORE.',
  'fits.argb': 'Where it fits: any ARGB port',
  'fits.argbSwitch': 'Fits any ARGB port',
  'fits.argbHelp': 'A plain ARGB fan or strip (three-pin 5 V): offered on every port that only sends colours down the wire, whoever made the controller (motherboard ARGB headers, Lighting Node and Commander PRO channels, OpenRGB zones that take an LED count). One that fits Corsair’s RGB channels fits here too.',
  ledsHeading: 'LEDs, in the order the wire runs',
  addRing: 'Add a ring',
  addLine: 'Add a line',
  checkHelp: 'To check the order on the real fans, save, then open the device’s LED layout and walk the LEDs: LED 1 lights first.',
  save: 'Save',
  saveNew: 'Save component',
  savedNotes: 'Saved. {notes}',
  saved: 'Saved; Candela looked for your devices again',
  saving: 'Saving…',
  export: 'Export',
  edit: 'Edit {name}',
  newOne: 'New component',
  cancel: 'Cancel',
  unsaved: 'the component {name}',
  make: 'Make a layout for it',
  component: 'Component',
  group: 'group',
  codesExample: 'e.g. 41',
  counts: '{leds} in {groups}. LED 1 (larger) is the first on the wire; the line follows the wire.',
  leds: { one: '{n} LED', other: '{n} LEDs' },
  groups: { one: '{n} group', other: '{n} groups' },
});

/* ─── Components: LED layouts of fans and other parts, and their editor ─── */

/** The LED positions of one component group, in mm, in the order the Rust side
 * computes them (degrees clockwise from 12 o'clock). */
function componentGroupPositions(g) {
  const at = (c, r, deg) => { const a = (deg * Math.PI) / 180; return [num(c?.[0]) + num(r) * Math.sin(a), num(c?.[1]) - num(r) * Math.cos(a)]; };
  const n = Math.max(1, Math.round(num(g.count, 1)));
  let pts = [];
  if (g.shape === 'ring') {
    const step = (360 / n) * (g.clockwise === false ? -1 : 1);
    pts = Array.from({ length: n }, (_, i) => at(g.center, g.radius, num(g.start_deg) + step * i));
  } else if (g.shape === 'arc') {
    const step = n > 1 ? (num(g.end_deg) - num(g.start_deg)) / (n - 1) : 0;
    pts = Array.from({ length: n }, (_, i) => at(g.center, g.radius, num(g.start_deg) + step * i));
  } else if (g.shape === 'line') {
    const f = g.from || [0, 0], t = g.to || [0, 0];
    pts = Array.from({ length: n }, (_, i) => { const k = n > 1 ? i / (n - 1) : 0.5; return [num(f[0]) + (num(t[0]) - num(f[0])) * k, num(f[1]) + (num(t[1]) - num(f[1])) * k]; });
  } else if (g.shape === 'points') {
    pts = (Array.isArray(g.points) ? g.points : []).map((p) => [num(p?.[0]), num(p?.[1])]);
  }
  if (g.reverse) pts.reverse();
  return pts;
}

/** Every LED of a component in wire order: position and the group it is in. */
function componentLeds(def) {
  const out = [];
  (def.groups || []).forEach((g, gi) => componentGroupPositions(g).forEach((p, i) => out.push({ x: p[0], y: p[1], group: gi, index: i })));
  return out;
}

const COMPONENT_COLORS = ['#ff5a5f', '#3fa7ff', '#ffb000', '#33d17a', '#c061cb', '#2ec4b6', '#f66151', '#9a9996'];

/** A component's picture: its box (a fan as frame and opening), every LED numbered
 * in wire order, and a thin line along the wire. */
function componentPreview(def, { size = 260, numbers = true } = {}) {
  const [w, hgt] = Array.isArray(def.size_mm) ? def.size_mm.map((v) => Math.max(1, num(v, 1))) : [120, 120];
  const pad = Math.max(w, hgt) * 0.08;
  const s = svg('svg', { viewBox: `${-pad} ${-pad} ${w + 2 * pad} ${hgt + 2 * pad}`, class: 'comp-svg', role: 'img', 'aria-label': tr('picture', { name: def.name || tr('component') }), width: size, height: Math.round((size * (hgt + 2 * pad)) / (w + 2 * pad)) });
  if (def.kind === 'strip') s.append(svg('rect', { x: 0, y: 0, width: w, height: hgt, rx: Math.min(4, Math.min(w, hgt) / 2), class: 'comp-body' }));
  else if (def.kind === 'other') s.append(svg('rect', { x: 0, y: 0, width: w, height: hgt, rx: Math.min(6, Math.min(w, hgt) / 8), class: 'comp-body' }));
  // A pump head or a water block: a round cap.
  else if (def.kind === 'round') s.append(svg('rect', { x: 0, y: 0, width: w, height: hgt, rx: Math.min(w, hgt) / 2, class: 'comp-body' }));
  else {
    const m = Math.min(w, hgt);
    s.append(svg('rect', { x: 0, y: 0, width: w, height: hgt, rx: 5, class: 'comp-body' }));
    s.append(svg('circle', { cx: w / 2, cy: hgt / 2, r: 0.475 * m, class: 'comp-detail' }));
    s.append(svg('circle', { cx: w / 2, cy: hgt / 2, r: 0.183 * m, class: 'comp-detail' }));
  }
  const leds = componentLeds(def);
  const dot = Math.max(1.5, Math.min(w, hgt) / 40);
  if (leds.length > 1) s.append(svg('polyline', { points: leds.map((l) => `${l.x.toFixed(2)},${l.y.toFixed(2)}`).join(' '), class: 'comp-wire' }));
  leds.forEach((l, i) => {
    const color = COMPONENT_COLORS[l.group % COMPONENT_COLORS.length];
    const c = svg('circle', { cx: l.x, cy: l.y, r: i === 0 ? dot * 1.5 : dot, fill: color, class: i === 0 ? 'comp-led first' : 'comp-led' });
    c.append(svg('title', {}, tr('ledTitle', { n: i + 1, group: def.groups?.[l.group]?.name || tr('group'), index: l.index + 1 })));
    s.append(c);
    if (numbers && (leds.length <= 64 || i % 2 === 0)) s.append(svg('text', { x: l.x, y: l.y - dot * 1.9, class: 'comp-num' }, String(i + 1)));
  });
  return s;
}

/** Fan type codes from a component's fits (`lianli_wireless:42` → 42). */
export const fitCodes = (fits) => (Array.isArray(fits) ? fits : []).map((f) => /^lianli_wireless:(\d{1,3})$/.exec(String(f).trim())?.[1]).filter(Boolean).map(Number);
/** iCUE LINK devices from a component's fits: `corsair_icue_link:7:2` → '7:2' (type 7,
 * model 2), `corsair_icue_link:7` → '7' (every model of type 7). */
export const linkFits = (fits) => (Array.isArray(fits) ? fits : []).map((f) => /^corsair_icue_link:(\d{1,3}(?::\d{1,3})?)$/.exec(String(f).trim())?.[1]).filter(Boolean);
/** A component's fits other than those starting with `prefix`, kept when the input
 * for one kind of fit changes. */
const fitsBut = (fits, prefix) => (Array.isArray(fits) ? fits : []).filter((f) => !String(f).trim().startsWith(prefix));
/** Whether a component fits Corsair's older RGB channels and ports (`corsair_rgb`). */
export const fitsRgb = (fits) => (Array.isArray(fits) ? fits : []).some((f) => String(f).trim() === 'corsair_rgb');
/** The fit a `#/modules/<module>/new/…` link names: `41` is Lian Li wireless fan type
 * 41, `link-12-0` iCUE LINK device type 12, model 0 (`link-12`: every model). */
export function fitFromLink(s) {
  const t = String(s ?? '');
  if (/^\d{1,3}$/.test(t) && Number(t) <= 255) return `lianli_wireless:${Number(t)}`;
  const m = /^link-(\d{1,3})(?:-(\d{1,3}))?$/.exec(t);
  if (!m || Number(m[1]) > 255 || (m[2] != null && Number(m[2]) > 255)) return null;
  return `corsair_icue_link:${Number(m[1])}${m[2] != null ? `:${Number(m[2])}` : ''}`;
}
/** "36–39" or "40, 42". */
export function codeList(codes) {
  const c = [...new Set(codes)].sort((a, b) => a - b);
  if (c.length > 2 && c[c.length - 1] - c[0] === c.length - 1) return `${c[0]}–${c[c.length - 1]}`;
  return c.join(', ');
}

/** A new component to start from, fitting `fits` (fit strings). */
export function componentTemplate(kind = 'fan2', fits = []) {
  const base = { format: 'candela.component/1', id: '', name: '', vendor: '', kind: 'fan', size_mm: [120, 120], fits: [...fits], version: 1 };
  if (kind === 'fan1') return { ...base, name: tr('myFan'), groups: [{ name: tr('ring'), shape: 'ring', count: 16, center: [60, 60], radius: 52, start_deg: 0, clockwise: true, led_mm: 4 }] };
  if (kind === 'strip') return { ...base, name: tr('myStrip'), kind: 'strip', size_mm: [300, 12], groups: [{ name: tr('strip'), shape: 'line', count: 18, from: [8, 6], to: [292, 6], led_mm: 4 }] };
  return { ...base, name: tr('myFan'), groups: [
    { name: tr('hubRing'), shape: 'ring', count: 8, center: [60, 60], radius: 20, start_deg: 0, clockwise: true, led_mm: 4 },
    { name: tr('outerRing'), shape: 'ring', count: 24, center: [60, 60], radius: 54, start_deg: 0, clockwise: true, led_mm: 4 },
  ] };
}

/** An id from a name: `user.my_new_fan`. */
export const componentSlug = (name) => `user.${String(name || 'component').toLowerCase().normalize('NFKD').replace(/\p{M}/gu, '').replace(/[^a-z0-9]+/g, '_').replace(/^_+|_+$/g, '').slice(0, 50) || 'component'}`;

export const downloadText = (name, text, type = 'application/json') => downloadBlob(name, new Blob([text], { type }));

/** Saves a file through the browser. @param {string} name @param {Blob} blob */
export function downloadBlob(name, blob) {
  const url = URL.createObjectURL(blob);
  const a = h('a', { href: url, download: name });
  document.body.append(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

/** The file of a component as it is shared: the editor's fields in a fixed order. */
export function componentFile(def) {
  const groups = (def.groups || []).map((g) => {
    const out = { name: g.name, shape: g.shape };
    if (g.shape === 'points') out.points = (g.points || []).map((p) => [num(p[0]), num(p[1])]);
    else out.count = Math.round(num(g.count, 1));
    if (g.shape === 'ring' || g.shape === 'arc') { out.center = [num(g.center?.[0]), num(g.center?.[1])]; out.radius = num(g.radius); out.start_deg = num(g.start_deg); }
    if (g.shape === 'ring') out.clockwise = g.clockwise !== false;
    if (g.shape === 'arc') out.end_deg = num(g.end_deg);
    if (g.shape === 'line') { out.from = [num(g.from?.[0]), num(g.from?.[1])]; out.to = [num(g.to?.[0]), num(g.to?.[1])]; }
    if (g.reverse) out.reverse = true;
    out.led_mm = num(g.led_mm, 4);
    return out;
  });
  const out = { format: 'candela.component/1', id: def.id, name: def.name, vendor: def.vendor || '', kind: def.kind || 'fan', size_mm: [num(def.size_mm?.[0], 120), num(def.size_mm?.[1], 120)], groups, fits: def.fits || [] };
  if (def.description) out.description = def.description;
  if (def.author) out.author = def.author;
  out.version = Math.max(1, Math.round(num(def.version, 1)));
  return out;
}

/**
 * The component editor (a dialog): name, kind, box, where it fits, and its LED
 * groups in wire order, with a live picture. `def`: the component to edit (a copy
 * is made); `existing`: the id it is saved under (null for a new one). Calls
 * onSaved(id) after saving. Returns the dialog.
 * @param {{ def?: any, existing?: string | null, onSaved?: (id?: any) => void }} [options]
 * @returns {HTMLDialogElement}
 */
export function openComponentEditor({ def, existing = null, onSaved } = {}) {
  const d = clone(def || componentTemplate());
  if (!Array.isArray(d.groups)) d.groups = [];
  let idTouched = !!existing || !!d.id;
  if (!d.id) d.id = componentSlug(d.name);
  const err = h('p', { class: 'field-error', 'aria-live': 'polite' });
  const counts = h('p', { class: 'help tnum' });
  const previewBox = h('div', { class: 'comp-preview' });
  const groupsBox = h('div', { class: 'comp-groups' });
  let checkTimer = 0;
  let saved = false;
  const redraw = () => {
    fill(previewBox, componentPreview(d, { size: 300 }));
    const n = componentLeds(d).length;
    counts.textContent = tr('counts', { leds: tr('leds', { n }), groups: tr('groups', { n: d.groups.length }) });
    clearTimeout(checkTimer);
    checkTimer = setTimeout(check, 350);
  };
  const check = async () => {
    try {
      await api.post('/api/components/check', componentFile(d));
      err.textContent = '';
      return true;
    } catch (e) {
      err.textContent = e.missing ? tr('cantCheck') : e.message;
      return false;
    }
  };
  const field = (label, control, help) => h('label', { class: 'field' }, h('span', {}, label), control, help ? h('span', { class: 'help' }, help) : null);
  // Two numbers edited together; `get` reads the current pair, so each input
  // keeps the other's latest value.
  const pair = (label, get, onChange, opts = {}) => field(label, h('div', { class: 'inline' },
    numberInput({ value: num(get()?.[0]), step: 0.5, label: `${label} x`, onChange: (x) => onChange([x, num(get()?.[1])]), width: '6em', ...opts }),
    numberInput({ value: num(get()?.[1]), step: 0.5, label: `${label} y`, onChange: (y) => onChange([num(get()?.[0]), y]), width: '6em', ...opts })));
  const renderGroups = () => {
    fill(groupsBox, ...d.groups.map((g, gi) => {
      const set = (k, v) => { g[k] = v; redraw(); };
      const shape = selectInput({
        label: tr('shape'), value: g.shape,
        options: [{ value: 'ring', label: tr('ring') }, { value: 'arc', label: tr('arc') }, { value: 'line', label: tr('line') }, { value: 'points', label: tr('points') }],
        onChange: (v) => {
          const [w, hh] = d.size_mm;
          const cx = num(w) / 2, cy = num(hh) / 2;
          const n = componentGroupPositions(g).length || 8;
          if (v === 'ring') Object.assign(g, { shape: v, count: n, center: [cx, cy], radius: Math.min(cx, cy) * 0.8, start_deg: 0, clockwise: true });
          else if (v === 'arc') Object.assign(g, { shape: v, count: n, center: [cx, cy], radius: Math.min(cx, cy) * 0.8, start_deg: -90, end_deg: 90 });
          else if (v === 'line') Object.assign(g, { shape: v, count: n, from: [num(w) * 0.08, cy], to: [num(w) * 0.92, cy] });
          else Object.assign(g, { shape: v, points: componentGroupPositions(g).map((p) => [Math.round(p[0] * 10) / 10, Math.round(p[1] * 10) / 10]) });
          renderGroups();
          redraw();
        },
      });
      const rows = [
        h('div', { class: 'inline comp-group-head' },
          h('span', { class: 'comp-swatch', style: { background: COMPONENT_COLORS[gi % COMPONENT_COLORS.length] } }),
          textInput({ value: g.name, label: tr('groupName'), maxlength: 40, live: true, onChange: (v) => set('name', v) }),
          shape,
          iconBtn('up', tr('earlier'), () => { if (gi > 0) { [d.groups[gi - 1], d.groups[gi]] = [d.groups[gi], d.groups[gi - 1]]; renderGroups(); redraw(); } }, { disabled: gi === 0 }),
          iconBtn('down', tr('later'), () => { if (gi < d.groups.length - 1) { [d.groups[gi + 1], d.groups[gi]] = [d.groups[gi], d.groups[gi + 1]]; renderGroups(); redraw(); } }, { disabled: gi === d.groups.length - 1 }),
          iconBtn('trash', tr('removeGroup'), () => { d.groups.splice(gi, 1); renderGroups(); redraw(); }, { disabled: d.groups.length <= 1 })),
      ];
      const grid = h('div', { class: 'comp-fields' });
      if (g.shape !== 'points') grid.append(field('LEDs', numberInput({ value: num(g.count, 8), min: 1, max: 255, int: true, label: 'LEDs', onChange: (v) => set('count', v), width: '6em' })));
      if (g.shape === 'ring' || g.shape === 'arc') {
        grid.append(pair(tr('centre'), () => g.center, (v) => set('center', v)));
        grid.append(field(tr('radiusMm'), numberInput({ value: num(g.radius, 20), min: 0.5, step: 0.5, label: tr('radius'), onChange: (v) => set('radius', v), width: '6em' })));
        grid.append(field(g.shape === 'ring' ? tr('firstLedAt') : tr('fromAngle'), numberInput({ value: num(g.start_deg), step: 1, label: tr('startAngle'), onChange: (v) => set('start_deg', v), width: '6em' }), tr('angleHelp')));
      }
      if (g.shape === 'ring') grid.append(field(tr('direction'), segmented({ label: tr('direction'), value: g.clockwise === false ? 'ccw' : 'cw', options: [{ value: 'cw', label: tr('clockwise') }, { value: 'ccw', label: tr('anticlockwise') }], onChange: (v) => set('clockwise', v === 'cw') })));
      if (g.shape === 'arc') grid.append(field(tr('toAngle'), numberInput({ value: num(g.end_deg, 90), step: 1, label: tr('endAngle'), onChange: (v) => set('end_deg', v), width: '6em' })));
      if (g.shape === 'line') {
        grid.append(pair(tr('from'), () => g.from, (v) => set('from', v)));
        grid.append(pair(tr('to'), () => g.to, (v) => set('to', v)));
      }
      if (g.shape === 'points') {
        const ta = h('textarea', { rows: 4, spellcheck: 'false', 'aria-label': tr('pointsLabel'), class: 'comp-points' }, (g.points || []).map((p) => `${num(p[0])}, ${num(p[1])}`).join('\n'));
        // A line that can't be read is told by its number; the others are drawn.
        const unread = h('span', { class: 'help comp-points-bad', 'aria-live': 'polite' });
        ta.addEventListener('input', () => {
          const { points, bad } = readPoints(ta.value);
          g.points = points;
          if (bad.length) ta.setAttribute('aria-invalid', 'true'); else ta.removeAttribute('aria-invalid');
          unread.textContent = bad.length ? tr('pointsBad', { n: bad.length, lines: formatList(bad.map(String)) }) : '';
          redraw();
        });
        const pointsField = field(tr('pointsMm'), ta);
        pointsField.append(unread);
        grid.append(pointsField);
      }
      grid.append(field(tr('backwards'), switchInput({ checked: !!g.reverse, label: tr('backwards'), onChange: (v) => set('reverse', v) })));
      grid.append(field(tr('ledSizeMm'), numberInput({ value: num(g.led_mm, 4), min: 1, max: 30, step: 0.5, label: tr('ledSize'), onChange: (v) => set('led_mm', v), width: '6em' })));
      rows.push(grid);
      return h('fieldset', { class: 'comp-group' }, h('legend', {}, vh(tr('groupNo', { n: gi + 1 }))), rows);
    }));
  };
  const addGroup = (shape) => {
    const [w, hh] = d.size_mm.map((v) => num(v, 120));
    const g = shape === 'line'
      ? { name: tr('stripNo', { n: d.groups.length + 1 }), shape: 'line', count: 10, from: [w * 0.1, hh * 0.9], to: [w * 0.9, hh * 0.9], led_mm: 4 }
      : { name: tr('ringNo', { n: d.groups.length + 1 }), shape: 'ring', count: 12, center: [w / 2, hh / 2], radius: Math.min(w, hh) * 0.35, start_deg: 0, clockwise: true, led_mm: 4 };
    d.groups.push(g);
    renderGroups();
    redraw();
  };
  const nameIn = textInput({ value: d.name, label: tr('name'), maxlength: 80, live: true, onChange: (v) => { d.name = v; if (!idTouched) { d.id = componentSlug(v); idIn.value = d.id; } redraw(); } });
  const idIn = textInput({ value: d.id, label: tr('id'), maxlength: 64, live: true, onChange: (v) => { d.id = v.trim(); idTouched = true; redraw(); } });
  if (existing) idIn.disabled = true;
  const codesIn = textInput({
    value: codeList(fitCodes(d.fits)), label: tr('lianLiCodes'), placeholder: tr('codesExample'), live: true,
    onChange: (v) => {
      const codes = [];
      for (const part of v.split(/[,\s]+/).filter(Boolean)) {
        const m = /^(\d{1,3})(?:[-–](\d{1,3}))?$/.exec(part);
        if (!m) continue;
        const a = Number(m[1]), b = m[2] ? Number(m[2]) : a;
        for (let c = Math.min(a, b); c <= Math.max(a, b) && c <= 255 && codes.length < 32; c++) codes.push(c);
      }
      d.fits = [...fitsBut(d.fits, 'lianli_wireless:'), ...[...new Set(codes)].map((c) => `lianli_wireless:${c}`)];
      redraw();
    },
  });
  const linkIn = textInput({
    value: linkFits(d.fits).join(', '), label: tr('linkTypes'), placeholder: tr('linkExample'), live: true,
    onChange: (v) => {
      const picks = [];
      for (const part of v.split(/[,\s]+/).filter(Boolean)) {
        const m = /^(\d{1,3})(?::(\d{1,3}))?$/.exec(part);
        if (!m || Number(m[1]) > 255 || (m[2] != null && Number(m[2]) > 255) || picks.length >= 32) continue;
        picks.push(m[2] != null ? `${Number(m[1])}:${Number(m[2])}` : `${Number(m[1])}`);
      }
      d.fits = [...fitsBut(d.fits, 'corsair_icue_link:'), ...[...new Set(picks)].map((p) => `corsair_icue_link:${p}`)];
      redraw();
    },
  });
  const sizeIn = pair(tr('box'), () => d.size_mm, (v) => { d.size_mm = v.map((x) => Math.max(5, num(x, 120))); redraw(); }, { min: 5, max: 2000 });
  const kindIn = segmented({ label: tr('kind'), value: d.kind || 'fan', options: [{ value: 'fan', label: tr('fan') }, { value: 'round', label: tr('round') }, { value: 'strip', label: tr('strip') }, { value: 'other', label: tr('other') }], onChange: (v) => { d.kind = v; redraw(); } });
  const descIn = h('textarea', { rows: 2, maxlength: 600, 'aria-label': tr('description') }, d.description || '');
  descIn.addEventListener('input', () => { d.description = descIn.value; });
  const authorIn = textInput({ value: d.author || '', label: tr('author'), maxlength: 80, live: true, onChange: (v) => { d.author = v; } });
  const form = h('div', { class: 'stack' },
    h('div', { class: 'comp-fields' },
      field(tr('name'), nameIn),
      field(tr('id'), idIn, existing ? tr('fixedId') : tr('idHelp')),
      field(tr('vendor'), textInput({ value: d.vendor || '', label: tr('vendor'), maxlength: 60, live: true, onChange: (v) => { d.vendor = v; } })),
      field(tr('kind'), kindIn),
      field(tr('fits.lianLi'), codesIn, tr('fits.lianLiHelp')),
      field(tr('fits.link'), linkIn, tr('fits.linkHelp')),
      field(tr('fits.corsair'), h('label', { class: 'switch-row' },
        switchInput({ checked: fitsRgb(d.fits), label: tr('fits.corsairSwitch'), onChange: (on) => { d.fits = [...fitsBut(d.fits, 'corsair_rgb'), ...(on ? ['corsair_rgb'] : [])]; redraw(); } }),
        h('span', {}, tr('fits.corsairText'))),
      tr('fits.corsairHelp')),
      field(tr('fits.argb'), h('label', { class: 'switch-row' },
        switchInput({ checked: (Array.isArray(d.fits) ? d.fits : []).some((f) => String(f).trim() === 'argb'), label: tr('fits.argbSwitch'), onChange: (on) => { d.fits = [...fitsBut(d.fits, 'argb'), ...(on ? ['argb'] : [])]; redraw(); } }),
        h('span', {}, tr('fits.argbSwitch'))),
      tr('fits.argbHelp')),
      sizeIn),
    h('h3', { class: 'comp-h' }, tr('ledsHeading')),
    groupsBox,
    h('div', { class: 'inline' }, btn(tr('addRing'), () => addGroup('ring'), { sm: true, icon: 'plus' }), btn(tr('addLine'), () => addGroup('line'), { sm: true, icon: 'plus' })),
    h('div', { class: 'comp-fields' }, field(tr('description'), descIn), field(tr('author'), authorIn)),
    err);
  const body = h('div', { class: 'comp-editor' }, form, h('div', { class: 'stack comp-side' }, previewBox, counts,
    h('p', { class: 'help' }, tr('checkHelp'))));
  const save = btn(existing ? tr('save') : tr('saveNew'), async () => {
    const file = componentFile(d);
    await busy(save, async () => {
      try {
        const r = await api.put(`/api/components/${encodeURIComponent(file.id)}`, file);
        const notes = Array.isArray(r?.notes) ? r.notes.filter(Boolean) : [];
        toast(notes.length ? tr('savedNotes', { notes: notes.join(' ') }) : tr('saved'), { kind: 'ok', timeout: notes.length ? 9000 : 4000 });
        saved = true;
        dlg.close();
        onSaved?.(file.id);
      } catch (e) { err.textContent = e.message; }
    }, tr('saving'));
  }, { primary: true });
  const exportBtn = btn(tr('export'), () => { const f = componentFile(d); downloadText(`${f.id || 'component'}.json`, `${JSON.stringify(f, null, 2)}\n`); }, { icon: 'copy' });
  // The component as it was opened, so Cancel, Escape and × can tell whether anything changed.
  let opened = null;
  const dlg = openDialog({
    heading: existing ? tr('edit', { name: d.name || d.id }) : tr('newOne'), body, wide: true, cls: 'comp-dialog',
    footer: [btn(tr('cancel'), () => dlg.tryClose()), exportBtn, save],
    unsaved: () => (!saved && opened !== null && JSON.stringify(d) !== opened ? tr('unsaved', { name: d.name || d.id || '' }).trim() : null),
    // Closed, it checks nothing more.
    onClose: () => clearTimeout(checkTimer),
  });
  renderGroups();
  redraw();
  opened = JSON.stringify(d);
  nameIn.setAttribute('autofocus', '');
  return dlg;
}

/** A link that fixes what a rescan note is about: a Lian Li wireless fan type no
 * component fits yet opens the component editor for that type. */
export function noteAction(text) {
  const t = String(text);
  const make = (path) => h('span', {}, ' ', h('a', { href: `#/modules/${String(path).startsWith('link-') ? 'corsair_icue_link' : 'lianli_wireless'}/new/${path}` }, tr('make')));
  const code = /lianli_wireless:(\d{1,3})\b/.exec(t)?.[1];
  if (code != null && Number(code) <= 255) return make(Number(code));
  // An iCUE LINK device no component fits (`corsair_icue_link:12:0`).
  const link = /corsair_icue_link:(\d{1,3})(?::(\d{1,3}))?\b/.exec(t);
  if (link && fitFromLink(`link-${link[1]}${link[2] != null ? `-${link[2]}` : ''}`)) {
    return make(`link-${Number(link[1])}${link[2] != null ? `-${Number(link[2])}` : ''}`);
  }
  return null;
}
