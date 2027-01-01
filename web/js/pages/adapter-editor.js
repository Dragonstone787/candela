// Games: the editor of a data source (an adapter file). The source (type, address,
// file, binary layout) has a form; everything else, and anything the form doesn't
// cover, is the JSON below it. Both edit one definition: a change in either
// shows in the other.

import { debounce, enc, isObj, uid } from '../lib/util.js';
import { fmtNum, jsonErrorText } from '../lib/format.js';
import { valueName } from '../lib/reading-names.js';
import { guideText } from '../lib/guide-words.js';
import {
  ADAPTER_KINDS, describeTemplate, FIELD_TYPES, formatBind, hexBytes, layoutProblems, lengthFromText, lengthList,
  parseBind, parseMagic, SOURCE_TYPES, switchType,
} from '../lib/adapters.js';
import { api, btn, busy, fill, h, icon, iconBtn, keepFocus, toast } from '../core.js';
import { splitPrivate, standIn } from '../lib/private.js';
import '../kit/input.js';
import { hidePrivate, secretTip } from '../kit/secret.js';
import { copyBtn, infoTip, kitRow, note, selectInput, switchInput, typedNumber } from '../ui.js';
import { openDialog } from '../kit/dialog.js';
import '../kit/layout.js';
import { messages } from '../lib/i18n.js';

const tr = messages('games.adapter-editor', {
  validJson: { one: 'Valid JSON, {n} line', other: 'Valid JSON, {n} lines' },
  packets: { one: '{n} kind of datagram, with its own values: edit them in the JSON below.', other: '{n} kinds of datagram, each with its own values: edit them in the JSON below.' },
  magicPlaces: { one: 'Bytes at {n} place: edit them in the JSON below.', other: 'Bytes at {n} places: edit them in the JSON below.' },
  'value.removeNamed': 'Remove value {n} ({name})',
  'value.remove': 'Remove value {n}',
  bytes: 'bytes',
  fields: 'Fields: id, name, description, type (http_poll, http_push, udp_json, udp_binary, shared_memory, tcp_json, pipboy, file or script), enabled, process, steam_app, in_match and detail (JSON Pointers), stale_ms; url or urls, interval_ms and timeout_ms for http_poll; token for http_push; bind for UDP; layout [{name, offset, type, bit, scale, description, unit, range}], length and magic, or packets, for udp_binary; map, layout and magic, or maps, and interval_ms for shared_memory; connect for tcp_json and pipboy; path, patterns and keep for file; command, cwd and env for script; decode, select and divide to shape each document; signals [{name, path, scale, offset, description, unit, range, when}] and events [{name, path, on, threshold, pattern, cooldown_ms, scale, value, description, when, key}]. Press Ctrl+S to save.',
  thisPcOnly: 'Adapters can only be changed on the PC Candela runs on.',
  jsonLabel: 'Adapter definition as JSON',
  mustBeObject: 'The definition must be a JSON object, in braces { }.',
  fixFirst: 'Fix the JSON below first: the form edits the same definition.',
  sourceType: 'Source type',
  source: 'Source',
  address: 'Address',
  addressHelp: 'A web address on this PC that the game or a tool serves its data at.',
  addresses: 'Addresses',
  addressesHelp: 'Several addresses: edit them in the JSON below.',
  memory: 'Memory',
  memoryHelp: 'The name the game gives the memory it shares with other programs, such as $R3E.',
  memoryPieces: 'Several pieces of memory: edit them in the JSON below.',
  every: 'Every',
  everyMs: 'Every, in milliseconds',
  pushAddress: 'Push address',
  pushHelp: 'The game sends its data to the push address shown with the game, with the push token in it.',
  pushLater: 'Once it is saved, the push address and the push token show with the game, to put into the game’s configuration.',
  port: 'Port',
  gameAddress: 'Game address',
  gameAddressHelp: 'Where the game offers its data: an address and port, or just the port for a game on this PC. Candela connects to it while the game runs.',
  file: 'File',
  fileHelp: 'The log file the game writes. %USERPROFILE% and other %VARIABLES%, ~ for your home folder, and * or ? in the file name work; the newest file that matches is followed.',
  filesHelp: 'Several files: edit them in the JSON below.',
  command: 'Command',
  commandHelp: 'The program and its arguments are command, a list in the JSON below, such as ["python", "my_game.py"].',
  program: 'Program',
  processFileHelp: 'Optional. The file is followed only while this program runs, and the game counts as running meanwhile.',
  processHelp: 'Optional. The game counts as running only while this program runs.',
  datagrams: 'Datagrams',
  fromOthersLabel: 'Take datagrams from other computers too',
  fromOthers: 'From other computers too',
  fromOthersHelp: 'Any computer on your network can then send this data source values. Leave it off unless the game runs on another PC.',
  listensOn: 'Listens on {host} (set in the JSON). A port here listens on this PC only again.',
  listensHere: 'Candela listens on this PC only (127.0.0.1), where the game sends its data.',
  anySize: 'Any size',
  sizesLabel: 'Datagram sizes in bytes',
  sizesError: 'Sizes are whole numbers of bytes, 1 to 65507, separated by commas (at most 16).',
  magicAt: 'Where the magic bytes start, in bytes',
  magicLabel: 'Magic bytes, in hexadecimal',
  magicError: 'Hexadecimal bytes, two digits each, such as 01000000 or CE FA.',
  sizes: 'Sizes',
  sizesHelp: 'Datagrams of other sizes are ignored, and the data source says so. Several sizes: 311, 331.',
  magicBytes: 'Magic bytes',
  atByte: 'at byte',
  magicHelp: 'Optional. Only data with these bytes at that place counts, as a check that it comes from the game.',
  valuesInEachDatagram: 'Values in each datagram',
  valuesInMemory: 'Values in the memory',
  valuesHelp: 'Each value is a signal, named id.name; events and the other rules read it as /name.',
  valuesAbout: 'Offsets count in bytes from the start. Types: u8 to u64 are whole numbers, i8 to i64 whole numbers with a sign, f32 and f64 decimals; le means little-endian (most games), be big-endian. Each value is multiplied by its scale.',
  aboutTheValues: 'About the values',
  'value.name': 'Value {n}: name',
  'value.offset': 'Value {n}: offset in bytes',
  'value.type': 'Value {n}: type',
  choose: 'Choose',
  'value.scale': 'Value {n}: scale',
  'value.unit': 'Value {n}: unit',
  addValue: 'Add value',
  name: 'Name',
  offset: 'Offset',
  type: 'Type',
  scale: 'Scale',
  unit: 'Unit',
  remove: 'Remove',
  format: 'Format',
  cancel: 'Cancel',
  create: 'Create',
  save: 'Save',
  idError: 'The id may only use lowercase letters, digits and _.',
  idTaken: 'A data source with the id “{id}” exists already. Choose another id, or edit that one.',
  idStays: 'The id must stay “{id}”. To rename a data source, create a new one and delete this one.',
  created: 'Created {id}',
  saved: 'Saved {id}',
  refused: 'The service didn’t accept it, so nothing was written.',
  saving: 'Saving…',
  idLabel: 'Id',
  idHelp: 'Lowercase letters, digits and _',
  filePrefix: 'File: ',
  whereTheDataComesFrom: 'Where the data comes from',
  definition: 'Definition',
  theFieldsOfADefinition: 'The fields of a definition',
  newDataSource: 'New data source',
  editId: 'Edit {id}',
  theNew: 'the new data source',
  theOne: 'the data source {id}',
  fixToEdit: 'Fix the JSON below to edit the source here.',
  fileToken: 'The file it asks for. TOKEN becomes the push token once it is saved.',
  fileReady: 'The file it asks for, with this data source’s address and push token:',
  copy: 'Copy',
  copiedTheTextForThe: 'Copied the text for the game',
});

/** The fields a definition may have, behind the "?" of the JSON. */
const fieldsHelp = () => tr('fields');

/** What a refusal from another computer means here. */
const thisPcOnly = () => tr('thisPcOnly');
/** A request's error for people: a 403 is about where the page runs. */
export const adapterError = (e) => (e?.status === 403 ? thisPcOnly() : e?.message || String(e));

/**
 * Opens the editor.
 * @param {object} o
 * @param {string} o.id  The adapter's id ('' for a new one).
 * @param {any} o.definition
 * @param {string} [o.text]  The file's text when it isn't valid JSON: it opens as it is, to be mended.
 * @param {boolean} o.isNew
 * @param {string} [o.file]
 * @param {any[]} o.adapters  The adapters listed now, to refuse a taken id.
 * @param {{ token?: string | null, url?: string | null }} [o.push]  An existing push adapter's token and address.
 * @param {(id: string) => void} o.onSaved  With the adapter's id, once its file is written.
 */
export function openAdapterEditor({ id, definition, text, isNew, file, adapters, push, onSaved }) {
  let dirty = false;
  const ta = h('textarea', { wrap: 'off', spellcheck: 'false', autocomplete: 'off', autocapitalize: 'off', 'aria-label': tr('jsonLabel') });
  ta.value = typeof text === 'string' && !isObj(definition) ? text : JSON.stringify(definition ?? {}, null, 2);
  // The push token, addresses on the network and user names in the JSON: until a
  // click in it or typing, a copy with them blurred stands in its place.
  const veil = h('pre', { class: 'code-veil', 'aria-hidden': 'true' });
  let editing = false;
  const cover = () => {
    // Where the token is can't be told in JSON that isn't valid: all of it is covered then.
    let valid = true;
    try { JSON.parse(ta.value); } catch { valid = false; }
    const tokens = [...ta.value.matchAll(/"token"\s*:\s*"((?:[^"\\]|\\.)+)"/g)].map((m) => m[1]);
    const parts = editing ? [] : valid ? splitPrivate(ta.value, [...tokens, push?.token]) : ta.value ? [{ text: ta.value, kind: 'secret' }] : [];
    const hides = parts.some((p) => p.kind);
    veil.hidden = !hides;
    ta.classList.toggle('veiled', hides);
    ta.title = hides ? secretTip(false) : '';
    fill(veil, hides ? parts.map((p) => (p.kind ? h('span', { class: 'kit-blur' }, standIn(p.text)) : p.text)) : null);
    follow();
  };
  const follow = () => { veil.scrollTop = ta.scrollTop; veil.scrollLeft = ta.scrollLeft; };
  const uncover = () => { if (!editing) { editing = true; cover(); } };
  ta.addEventListener('click', uncover);
  ta.addEventListener('blur', () => { editing = false; cover(); });
  const gutter = h('pre', { class: 'gutter', 'aria-hidden': 'true' });
  const status = h('div', { class: 'code-status', role: 'status' });
  const serverErr = h('div', { 'aria-live': 'polite' });
  const idInput = isNew ? h('input', { type: 'text', value: id || '', placeholder: 'my_game', spellcheck: 'false', autocomplete: 'off' }) : null;
  const sourceBox = h('div', { class: 'ad-source' });
  let lines = -1;
  let errLine = 0;

  const paintGutter = () => {
    const n = ta.value.split('\n').length;
    const key = `${n}:${errLine}`;
    if (gutter.dataset.key !== key) {
      gutter.dataset.key = key;
      lines = n;
      const frag = document.createDocumentFragment();
      for (let i = 1; i <= n; i++) frag.append(i === errLine ? h('span', { class: 'err' }, `${i}\n`) : `${i}\n`);
      fill(gutter, frag);
    }
    gutter.scrollTop = ta.scrollTop;
  };
  /** The definition as the JSON says now, or null (the error shows under it). */
  const validate = () => {
    try {
      const v = JSON.parse(ta.value);
      if (!isObj(v)) throw new Error(tr('mustBeObject'));
      errLine = 0;
      status.className = 'code-status ok';
      fill(status, icon('check'), tr('validJson', { n: lines < 0 ? ta.value.split('\n').length : lines }));
      paintGutter();
      return v;
    } catch (e) {
      const info = jsonErrorText(e, ta.value);
      errLine = info.line || 0;
      status.className = 'code-status bad';
      fill(status, icon('warn'), hidePrivate(h('span', {}, info.text)));
      paintGutter();
      return null;
    }
  };
  /** Writes a definition into the JSON, where the user was reading. */
  const writeDef = (v) => {
    const top = ta.scrollTop;
    ta.value = JSON.stringify(v, null, 2);
    ta.scrollTop = top;
    cover();
    validate();
  };
  /** Changes the definition from the form; the JSON must be readable first. */
  const edit = (fn) => {
    const v = validate();
    if (!v) { fill(serverErr, note(tr('fixFirst'), 'bad')); return false; }
    fn(v);
    dirty = true;
    fill(serverErr);
    writeDef(v);
    return true;
  };

  /* ─── The source form ─── */

  const sourceKey = (v) => JSON.stringify([v?.type, typeof v?.url === 'string', Array.isArray(v?.urls) || isObj(v?.urls), Array.isArray(v?.layout) ? v.layout.length : -1]);
  /** Builds the form for the definition's type; kept while the user edits it. */
  function renderSource(v) {
    sourceBox.dataset.key = sourceKey(v);
    keepFocus(sourceBox, () => fill(sourceBox, sourceForm(v)));
  }

  function sourceForm(v) {
    const type = typeof v.type === 'string' ? v.type : '';
    const rows = [];
    const typeSel = selectInput({
      label: tr('sourceType'), value: type,
      options: SOURCE_TYPES.map((t) => ({ value: t, label: `${ADAPTER_KINDS[t]} (${t})` })),
      onChange: (t) => {
        const switched = edit((d) => {
          const next = switchType(d, t);
          for (const k of Object.keys(d)) delete d[k];
          Object.assign(d, next);
        });
        if (switched) renderSource(validate());
      },
    });
    typeSel.dataset.role = 'type';
    rows.push(kitRow(tr('source'), typeSel));
    if (type === 'http_poll') {
      if (typeof v.url === 'string' || !v.urls) {
        rows.push(kitRow(tr('address'), textField(tr('address'), v.url ?? '', 'http://127.0.0.1:8080/', (t) => edit((d) => { d.url = t; }), 'url'), tr('addressHelp')));
      } else rows.push(kitRow(tr('addresses'), h('p', { class: 'help' }, tr('addressesHelp'))));
      rows.push(everyRow(v, '250'));
    } else if (type === 'http_push') {
      rows.push(kitRow(tr('pushAddress'), h('p', { class: 'help' }, push?.url
        ? tr('pushHelp')
        : tr('pushLater'))));
    } else if (type === 'udp_json' || type === 'udp_binary') {
      rows.push(kitRow(tr('port'), bindField(v.bind)));
    } else if (type === 'shared_memory') {
      rows.push(kitRow(tr('memory'), Array.isArray(v.maps)
        ? h('p', { class: 'help' }, tr('memoryPieces'))
        : textField(tr('memory'), v.map ?? '', '$R3E', (t) => edit((d) => { d.map = t.trim(); }), 'map'), tr('memoryHelp')));
      rows.push(everyRow(v, '50'));
    } else if (type === 'tcp_json') {
      rows.push(kitRow(tr('gameAddress'), textField(tr('gameAddress'), v.connect == null ? '' : String(v.connect), '127.0.0.1:49123', (t) => edit((d) => { d.connect = t.trim(); }), 'connect'),
        tr('gameAddressHelp')));
    } else if (type === 'file') {
      const path = Array.isArray(v.path) ? h('p', { class: 'help' }, tr('filesHelp')) : textField(tr('file'), v.path ?? '', '%USERPROFILE%\\Saved Games\\…\\Journal.*.log', (t) => edit((d) => { d.path = t; }), 'path');
      path.classList.add('ad-path');
      rows.push(kitRow(tr('file'), path, tr('fileHelp')));
    } else if (type === 'script') {
      rows.push(kitRow(tr('command'), h('p', { class: 'help' }, tr('commandHelp'))));
    }
    rows.push(kitRow(tr('program'), textField(tr('program'), v.process ?? '', 'game.exe', (t) => edit((d) => { if (t.trim()) d.process = t.trim(); else delete d.process; }), 'process'),
      type === 'file' ? tr('processFileHelp') : tr('processHelp')));
    // Several kinds of datagram (`packets`, such as F1's) are edited as JSON.
    if (type === 'udp_binary' && Array.isArray(v.packets)) {
      rows.push(kitRow(tr('datagrams'), h('p', { class: 'help' }, tr('packets', { n: v.packets.length }))));
    } else if (type === 'udp_binary' || (type === 'shared_memory' && !Array.isArray(v.maps))) rows.push(...datagramRows(v));
    return h('cd-form', {}, rows);
  }

  /** How often a source looks. */
  const everyRow = (v, usual) => kitRow(tr('every'), numField(v.interval_ms, { label: tr('everyMs'), min: 20, max: 60000, placeholder: usual, unit: 'ms', role: 'interval' }, (n) => edit((d) => { if (n === null) delete d.interval_ms; else d.interval_ms = n; })));

  function textField(label, value, placeholder, onInput, role) {
    // An address or a path with a user name in it stays blurred until a click.
    const input = h('cd-input', { private: 'parts', value, placeholder, label, 'hide-label': true, dataset: { role } });
    input.addEventListener('input', () => onInput(input.value));
    return input;
  }

  /** A field for a number, a comma for decimals read too. `event`: what tells of a step with Up or Down. */
  function numberBox(value, { step = 1, min, max, unit, event = 'change', ...attrs }) {
    const shown = (/** @type {unknown} */ v) => fmtNum(v, 12);
    const input = typedNumber({ value: shown(value), ...attrs },
      { step, min, max, unit, onStep: (v) => { input.value = shown(v); input.dispatchEvent(new Event(event)); } });
    return input;
  }

  function numField(value, { label, min, max, placeholder, unit, role }, onChange) {
    const input = numberBox(value, { min, max, unit, placeholder, 'aria-label': label, dataset: { role } });
    input.addEventListener('change', () => {
      const typed = input.read();
      if (typed == null) { onChange(null); return; }
      const n = Math.round(typed);
      if (!Number.isFinite(n)) return;
      const kept = Math.min(max, Math.max(min, n));
      // The form shows what the definition below it gets.
      input.value = String(kept);
      onChange(kept);
    });
    return unit ? h('span', { class: 'inline' }, input, h('span', { class: 'unit' }, unit)) : input;
  }

  /** The UDP port, and whether other computers may send: this PC only unless switched. */
  function bindField(bind) {
    const b = parseBind(bind);
    const warn = h('div');
    const port = numberBox(b.port, { min: 1, max: 65535, placeholder: '5300', dataset: { role: 'port' }, 'aria-label': tr('port') });
    const all = switchInput({ checked: b.all, label: tr('fromOthersLabel'), onChange: () => save() });
    const allText = h('span', { class: 'muted' }, tr('fromOthers'));
    const showWarn = () => { fill(warn, all.checked ? note(tr('fromOthersHelp'), 'warn') : null); warn.hidden = !all.checked; };
    const save = () => {
      const p = Math.round(Number(port.read()));
      if (!(p >= 1 && p <= 65535)) { showWarn(); return; }
      edit((d) => { d.bind = formatBind(p, all.checked); });
      showWarn();
    };
    port.addEventListener('change', save);
    showWarn();
    return h('div', { class: 'stack' },
      h('div', { class: 'inline' }, port, h('label', { class: 'switch-row' }, all, allText)),
      b.host ? hidePrivate(h('p', { class: 'help' }, tr('listensOn', { host: b.host })))
        : h('p', { class: 'help' }, tr('listensHere')),
      warn);
  }

  /* ─── Binary datagrams and shared memory: which ones count, and where each value is ─── */

  function datagramRows(v) {
    const lenErr = h('p', { class: 'field-error', 'aria-live': 'polite' });
    const len = h('input', { type: 'text', value: lengthList(v.length).join(', '), placeholder: tr('anySize'), spellcheck: 'false', autocomplete: 'off', dataset: { role: 'length' }, 'aria-label': tr('sizesLabel') });
    len.addEventListener('input', () => {
      const L = lengthFromText(len.value);
      if (L === null) { lenErr.textContent = tr('sizesError'); return; }
      lenErr.textContent = '';
      edit((d) => { if (L === undefined) delete d.length; else d.length = L; });
      paintProblems();
    });
    const m = parseMagic(v.magic);
    const magicErr = h('p', { class: 'field-error', 'aria-live': 'polite' });
    const magicOff = numberBox(m.offset, { min: 0, max: 65506, dataset: { role: 'magic-offset' }, 'aria-label': tr('magicAt') });
    const magicHex = h('input', { type: 'text', value: m.hex, placeholder: 'e.g. 01000000', spellcheck: 'false', autocomplete: 'off', dataset: { role: 'magic-hex' }, 'aria-label': tr('magicLabel') });
    const saveMagic = () => {
      const raw = magicHex.value.trim();
      if (!raw) { magicErr.textContent = ''; edit((d) => { delete d.magic; }); return; }
      const hex = hexBytes(raw);
      if (!hex) { magicErr.textContent = tr('magicError'); return; }
      magicErr.textContent = '';
      const off = Math.max(0, Math.round(Number(magicOff.read()) || 0));
      edit((d) => { d.magic = off ? { offset: off, hex } : hex; });
    };
    magicHex.addEventListener('input', saveMagic);
    magicOff.addEventListener('change', saveMagic);

    const problems = h('div');
    const paintProblems = () => {
      const d = validate();
      const p = d ? layoutProblems(d.layout, lengthList(d.length)) : [];
      fill(problems, p.length ? note(h('ul', {}, p.map((x) => h('li', {}, x))), 'warn') : null);
    };
    const table = layoutTable(v.layout, paintProblems);
    paintProblems();
    return [
      v.type === 'shared_memory' ? null : kitRow(tr('sizes'), h('div', { class: 'stack' }, h('span', { class: 'inline' }, len, h('span', { class: 'unit' }, tr('bytes'))), lenErr),
        tr('sizesHelp')),
      kitRow(tr('magicBytes'), Array.isArray(v.magic)
        ? h('p', { class: 'help' }, tr('magicPlaces', { n: v.magic.length }))
        : h('div', { class: 'stack' }, h('span', { class: 'inline ad-magic' }, magicHex, h('span', { class: 'muted' }, tr('atByte')), magicOff), magicErr),
        tr('magicHelp')),
      h('div', { class: 'full stack' }, h('div', { class: 'ad-layout-head' }, h('h3', { class: 'sec-title' }, tr(v.type === 'shared_memory' ? 'valuesInMemory' : 'valuesInEachDatagram'), infoTip([
        tr('valuesHelp'),
        tr('valuesAbout')], tr('aboutTheValues')))), table, problems),
    ];
  }

  function layoutTable(layout, onChange) {
    const list = Array.isArray(layout) ? layout : [];
    const body = h('tbody');
    const typeOpts = FIELD_TYPES.map(([t]) => ({ value: t, label: t }));
    const set = (i, fn) => { edit((d) => { if (!Array.isArray(d.layout)) d.layout = []; if (!isObj(d.layout[i])) d.layout[i] = {}; fn(d.layout[i]); }); onChange(); };
    list.forEach((f, i) => {
      const n = i + 1;
      const name = h('input', { type: 'text', value: f?.name ?? '', placeholder: 'rpm', spellcheck: 'false', autocomplete: 'off', 'aria-label': tr('value.name', { n }), dataset: { role: 'name' } });
      name.addEventListener('input', () => set(i, (x) => { x.name = name.value.trim(); }));
      const offset = numberBox(f?.offset, { min: 0, max: 65506, event: 'input', 'aria-label': tr('value.offset', { n }), dataset: { role: 'offset' } });
      offset.addEventListener('input', () => { const at = offset.read(); if (at != null && Number.isFinite(at)) set(i, (x) => { x.offset = Math.max(0, Math.round(at)); }); });
      const type = selectInput({ label: tr('value.type', { n }), value: f?.type ?? '', options: f?.type ? typeOpts : [{ value: '', label: tr('choose'), disabled: true }, ...typeOpts], onChange: (t) => set(i, (x) => { x.type = t; }), cls: 'compact' });
      type.dataset.role = 'vtype';
      const scale = numberBox(f?.scale, { step: 'any', event: 'input', placeholder: '1', 'aria-label': tr('value.scale', { n }), dataset: { role: 'scale' } });
      scale.addEventListener('input', () => set(i, (x) => { const by = scale.read(); if (by == null || !Number.isFinite(by)) delete x.scale; else x.scale = by; }));
      const unit = h('input', { type: 'text', value: f?.unit ?? '', maxlength: 16, spellcheck: 'false', autocomplete: 'off', 'aria-label': tr('value.unit', { n }), dataset: { role: 'unit' } });
      unit.addEventListener('input', () => set(i, (x) => { if (unit.value.trim()) x.unit = unit.value.trim(); else delete x.unit; }));
      const del = iconBtn('trash', f?.name ? tr('value.removeNamed', { n, name: f.name }) : tr('value.remove', { n }), () => {
        if (edit((d) => { if (Array.isArray(d.layout)) d.layout.splice(i, 1); })) renderSource(validate());
      }, { class: 'danger' });
      body.append(h('tr', { dataset: { i: String(i) }, title: valueName(f?.description ?? '') || null }, h('td', { class: 'num faint' }, String(n)), h('td', {}, name), h('td', {}, offset), h('td', {}, type), h('td', {}, scale), h('td', {}, unit), h('td', {}, del)));
    });
    const add = btn(tr('addValue'), () => {
      const d = validate();
      const prev = Array.isArray(d?.layout) ? d.layout.filter(isObj) : [];
      const last = prev[prev.length - 1];
      const size = last ? (FIELD_TYPES.find(([t]) => t === last.type)?.[1] ?? 4) : 0;
      const next = { name: `value_${prev.length + 1}`, offset: last && typeof last.offset === 'number' ? last.offset + size : 0, type: last?.type || 'f32le' };
      if (edit((x) => { if (!Array.isArray(x.layout)) x.layout = []; x.layout.push(next); })) {
        renderSource(validate());
        const rows = sourceBox.querySelectorAll('.ad-layout tbody tr');
        rows[rows.length - 1]?.querySelector('input')?.focus();
      }
    }, { sm: true, icon: 'plus' });
    return h('div', { class: 'stack' },
      h('div', { class: 'table-wrap' }, h('table', { class: 'table ad-layout' },
        h('thead', {}, h('tr', {}, h('th', { class: 'num' }, '#'), h('th', {}, tr('name')), h('th', {}, tr('offset')), h('th', {}, tr('type')), h('th', {}, tr('scale')), h('th', {}, tr('unit')), h('th', {}, h('span', { class: 'vh' }, tr('remove'))))),
        body)),
      h('div', {}, add));
  }

  /* ─── The JSON, the id, saving ─── */

  // The form follows the JSON while the user types there (unless the type or the
  // layout's length changed, it keeps its controls and only their values change).
  const followJson = debounce(() => {
    const v = validate();
    if (!v || sourceBox.contains(document.activeElement)) return;
    renderSource(v);
  }, 300);
  ta.addEventListener('input', () => {
    uncover();
    dirty = true;
    fill(serverErr);
    const v = validate();
    if (idInput && v && typeof v.id === 'string' && document.activeElement === ta) idInput.value = v.id;
    followJson();
  });
  ta.addEventListener('scroll', () => { gutter.scrollTop = ta.scrollTop; follow(); });
  idInput?.addEventListener('input', () => {
    dirty = true;
    const v = validate();
    if (v) { v.id = idInput.value.trim(); writeDef(v); }
  });
  const format = btn(tr('format'), () => { const v = validate(); if (v) writeDef(v); }, { sm: true, ghost: true, class: 'left' });
  const cancel = btn(tr('cancel'), () => dlg.tryClose());
  const saveBtn = btn(isNew ? tr('create') : tr('save'), () => save(), { primary: true });
  const save = async () => {
    const def = validate();
    if (!def) { ta.focus(); return; }
    const adapterId = isNew ? (idInput.value.trim() || (typeof def.id === 'string' ? def.id : '')) : id;
    if (!/^[a-z0-9_]+$/.test(adapterId)) {
      fill(serverErr, note(tr('idError'), 'bad'));
      (idInput || ta).focus();
      return;
    }
    if (isNew && adapters.some((a) => a.id === adapterId)) {
      fill(serverErr, note(tr('idTaken', { id: adapterId }), 'bad'));
      idInput.focus();
      return;
    }
    if (def.id !== undefined && def.id !== adapterId && !isNew) {
      fill(serverErr, note(tr('idStays', { id: adapterId }), 'bad'));
      return;
    }
    def.id = adapterId;
    await busy(saveBtn, async () => {
      try {
        await api.put(`/api/adapters/${enc(adapterId)}`, def);
        dirty = false;
        dlg.close();
        toast(isNew ? tr('created', { id: adapterId }) : tr('saved', { id: adapterId }), { kind: 'ok' });
        onSaved(adapterId);
      } catch (e) {
        fill(serverErr, note([h('strong', {}, tr('refused')), h('span', {}, adapterError(e))], 'bad'));
      }
    }, tr('saving'));
  };
  ta.addEventListener('keydown', (e) => {
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 's') { e.preventDefault(); save(); }
  });

  const about = aboutBlock(definition, push);
  const jsonId = uid('adjson');
  const body = h('cd-stack', { class: 'ad-editor', gap: 'l' },
    about,
    idInput ? h('cd-form', {}, kitRow(tr('idLabel'), idInput, tr('idHelp'))) : (file ? h('p', { class: 'help' }, tr('filePrefix'), hidePrivate(h('code', {}, file))) : null),
    h('section', { class: 'ad-sec' }, h('h3', { class: 'sec-title' }, tr('whereTheDataComesFrom')), sourceBox),
    h('section', { class: 'ad-sec' }, h('div', { class: 'inline' }, h('h3', { class: 'sec-title', id: jsonId }, tr('definition')), infoTip(fieldsHelp(), tr('theFieldsOfADefinition'))),
      h('div', { class: 'code', role: 'group', 'aria-labelledby': jsonId }, gutter, ta, veil),
      status),
    serverErr);
  const dlg = openDialog({
    heading: isNew ? tr('newDataSource') : tr('editId', { id }),
    wide: true,
    tall: true,
    body,
    footer: [format, cancel, saveBtn],
    // Cancel, Escape and × ask before dropping changes; the adapter keeps its saved definition.
    unsaved: () => (dirty ? (isNew ? tr('theNew') : tr('theOne', { id })) : null),
  });
  cover();
  const v0 = validate();
  if (v0) renderSource(v0);
  else fill(sourceBox, h('p', { class: 'help' }, tr('fixToEdit')));
  // The form comes first: start there, at the top of the dialog.
  (idInput || sourceBox.querySelector('select, input') || ta).setAttribute('autofocus', '');
  return dlg;
}

/** A template's text, and the file it asks for with the token and address filled in. */
function aboutBlock(definition, push) {
  const { intro, code } = describeTemplate(definition?.description, { token: push?.token, pushUrl: push?.url });
  if (!intro && !code) return null;
  const parts = [intro ? hidePrivate(h('p', { class: 'help ad-about' }, guideText(intro)), [push?.token]) : null];
  if (code) {
    const unfilled = /\bTOKEN\b/.test(code);
    parts.push(h('div', { class: 'ad-code' },
      h('div', { class: 'ad-code-head' }, h('span', { class: 'help' }, unfilled ? tr('fileToken') : tr('fileReady')),
        copyBtn(code, tr('copy'), tr('copiedTheTextForThe'))),
      hidePrivate(h('pre', { class: 'ad-code-text', tabindex: '0' }, code), [push?.token])));
  }
  return h('div', { class: 'stack' }, parts);
}
