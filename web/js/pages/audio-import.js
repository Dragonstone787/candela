// "Import from other programs" on the Audio page
// (docs/protocols/device-settings-import.md): the equalisers and audio settings
// Equalizer APO (with Peace), AutoEq files, SteelSeries Sonar, Logitech G HUB,
// Solaar and EasyEffects saved (`GET /api/audio/import`), grouped by program,
// every item with its table: each value as found, as Candela would set it, and
// whether that is exact, approximate or left out, with why. An output's or a
// microphone's effects have a checkbox, the device they are for (suggested
// where the file says so, "Check" where it is only a guess, none where Candela
// can't tell; "Any" leaves it open) and a name; "Select all" and "None" per
// program, and one "Import selected" saves each ticked item as a saved preset
// (`POST /api/audio/import`). Nothing is applied: a saved preset is used from a
// device's page. A headset's own settings are only shown, with where to set
// them: the import never writes to a device. Programs whose format isn't known
// are listed as found.

import { enc, isObj } from '../lib/util.js';
import { api, btn, busy, deviceHref, fill, h, LONG_TIMEOUT, toast } from '../core.js';
import { badge, emptyState, importWindow, note, selectInput, textInput } from '../ui.js';
import { hidePrivate } from '../kit/secret.js';
import { onThisPc } from '../shell.js';
import { formatList, messages } from '../lib/i18n.js';
import { importText } from '../lib/audio.js';

/** The longest saved preset name the service takes. */
const MAX_NAME = 64;

const t = messages('audio.import', {
  title: 'Import audio settings from other programs',
  help: 'Their files are only read. Each equaliser you import becomes a saved preset, used from a device’s page on the Audio page; nothing is applied here, and nothing is written to a device.',
  looking: 'Looking for other programs’ audio settings…',
  folder: 'Another folder or file',
  folderPlaceholder: 'Another folder or file: an AutoEq file, a .peace file, a preset (optional)',
  lookThere: 'Look there',
  lookingThere: 'Looking…',
  couldntLook: 'Couldn’t look for other programs’ audio settings: {why}',
  none: 'No audio settings from other programs found',
  lookedIn: 'Candela looked in {places}. Name another folder or a file above.',
  nameIt: 'Name a folder or a file above: Equalizer APO’s config folder, an AutoEq file, a .peace file or an EasyEffects preset.',
  located: { one: '1 other program found, format not known', other: '{n} other programs found, format not known' },
  why: ' — {why}',
  unknown: 'Programs Candela can’t read yet',
  version: ' · version {v}',
  cantRead: 'Can’t be read: {why}',
  emptyFile: 'Nothing in this file.',
  empty: 'Nothing in it.',
  nothingUsable: 'Nothing in it can be imported.',
  selectAll: 'Select all',
  selectNone: 'None',
  // The table of an item: each value as found, as Candela would set it, and how it comes over.
  found: 'Found',
  how: 'How',
  exact: 'Exact',
  approximate: 'Approximate',
  leftOut: 'Left out',
  inUse: 'In use',
  builtIn: 'Built in',
  importOne: 'Import {name}',
  headset: 'Headset',
  forOutput: 'For output',
  forMicrophone: 'For microphone',
  outputOf: 'The output {name} is for',
  microphoneOf: 'The microphone {name} is for',
  anyOutput: 'Any output (choose when you use it)',
  anyMicrophone: 'Any microphone (choose when you use it)',
  check: 'Check',
  saveAs: 'Save as',
  nameOf: 'Name of the saved preset for {name}',
  open: 'Open {name}',
  openHeadset: 'Open the headset',
  tickFirst: 'Tick the items to import first.',
  notYet: 'Not yet: ',
  needsName: '“{name}”: give the saved preset a name',
  nameTwice: '“{name}”: another ticked item has this name',
  savedAsDevice: 'Saved as “{name}”. Use it from the device’s page on the Audio page (Saved presets).',
  savedAsOutput: 'Saved as “{name}”. Use it from an output’s page on the Audio page (Saved presets).',
  savedAsMicrophone: 'Saved as “{name}”. Use it from a microphone’s page on the Audio page (Saved presets).',
  couldntImport: 'Couldn’t import: {why}',
  couldntImportIt: 'Couldn’t import it: {why}',
  unknownWhy: 'unknown',
  saved: { one: 'Saved 1 preset. Nothing was applied.', other: 'Saved {n} presets. Nothing was applied.' },
  importSelected: 'Import selected',
  importing: 'Importing…',
  close: 'Close',
});

/** How a value comes over, in words: the service's ids to the words above. */
const QUALITY = /** @type {const} */ ({ exact: 'exact', approximate: 'approximate', left_out: 'leftOut' });

/** @param {unknown} q A line's quality; one this page doesn't know as the service names it. */
const qualityName = (q) => (Object.hasOwn(QUALITY, String(q)) ? t(QUALITY[/** @type {keyof typeof QUALITY} */ (q)]) : String(q));

/** An item's label, a word of the service's. @param {string} l */
const labelBadge = (l) => (l === 'In use' ? badge(t('inUse'), 'ok') : badge(l === 'Built in' ? t('builtIn') : l, ''));

/** @param {unknown} v @returns {any[]} */
const arr = (v) => (Array.isArray(v) ? v.filter(isObj) : []);

/** @param {unknown} list */
function notesOf(list) {
  return Array.isArray(list) && list.length ? list.map((n) => h('p', { class: 'help' }, String(n))) : null;
}

/**
 * The translation table: found, Candela, how, why.
 * @param {any[]} lines
 */
function linesTable(lines) {
  if (!lines.length) return h('p', { class: 'help' }, t('empty'));
  return h('table', { class: 'imp-lines' },
    h('thead', {}, h('tr', {}, h('th', {}, t('found')), h('th', {}, 'Candela'), h('th', {}, t('how')))),
    h('tbody', {}, lines.map((l) => h('tr', { 'data-quality': String(l.quality) },
      h('td', {}, String(l.found ?? ''), l.from ? h('span', { class: 'help' }, ` (${l.from})`) : null),
      h('td', {}, l.candela ? String(l.candela) : '—'),
      h('td', {}, badge(qualityName(l.quality), l.quality === 'exact' ? 'ok' : l.quality === 'left_out' ? '' : 'warn'),
        l.why ? h('span', { class: 'help' }, ` ${importText(l.why)}`) : null)))));
}

/**
 * One item: its checkbox, device, name, table and the result after import.
 * @param {any} file
 * @param {any} it
 * @param {{ outputs: { value: string, label: string }[], inputs: { value: string, label: string }[] }} options
 */
function itemBlock(file, it, options) {
  const effects = it.target === 'output' || it.target === 'microphone';
  const usable = effects && !!it.importable && !it.problem;
  const m = isObj(it.match) ? it.match : {};
  const box = /** @type {HTMLInputElement} */ (h('input', { type: 'checkbox', disabled: !usable || !onThisPc() }));
  box.setAttribute('aria-label', t('importOne', { name: it.name }));
  const state = { device: typeof m.device === 'string' && effects ? m.device : '', name: String(it.name || '').slice(0, MAX_NAME) };
  const mic = it.target === 'microphone';
  const sel = usable ? selectInput({
    label: t(mic ? 'microphoneOf' : 'outputOf', { name: it.name }),
    options: [{ value: '', label: t(mic ? 'anyMicrophone' : 'anyOutput') }, ...(mic ? options.inputs : options.outputs)],
    value: state.device,
    onChange: (v) => { state.device = v; },
    settle: null,
  }) : null;
  const nameInput = usable ? textInput({ value: state.name, label: t('nameOf', { name: it.name }), maxlength: MAX_NAME, live: true, onChange: (v) => { state.name = v.trim(); } }) : null;
  const result = h('div', { class: 'imp-result', 'aria-live': 'polite' });
  const guess = typeof m.device === 'string' && !m.sure;
  const pointer = it.target === 'headset' && it.pointer
    ? note(h('span', {}, String(it.pointer), typeof m.device === 'string' ? [' ', h('a', { href: deviceHref(m.device) }, m.name ? t('open', { name: m.name }) : t('openHeadset'))] : null), 'warn')
    : null;
  const labels = Array.isArray(it.labels) ? it.labels : [];
  const el = h('section', { class: 'imp-item', 'data-item': `${file.path}|${it.key}`, 'data-target': String(it.target) },
    h('div', { class: 'imp-head' },
      h('label', { class: 'imp-line' }, effects ? box : null, h('h4', {}, String(it.name))),
      labels.map(labelBadge)),
    it.problem ? note(t('cantRead', { why: importText(it.problem) }), 'bad') : null,
    effects || it.target === 'headset' ? h('div', { class: 'imp-line imp-for' },
      h('span', { class: 'help' }, t(it.target === 'headset' ? 'headset' : mic ? 'forMicrophone' : 'forOutput')),
      sel || h('span', {}, m.name ? String(m.name) : '—'),
      guess ? badge(t('check'), 'warn') : null,
      m.why ? h('span', { class: 'help' }, String(m.why)) : null) : null,
    nameInput ? h('label', { class: 'imp-line imp-name' }, h('span', { class: 'help' }, t('saveAs')), nameInput) : null,
    effects && !usable && !it.problem ? note(t('nothingUsable'), 'warn') : null,
    linesTable(arr(it.lines)),
    pointer,
    notesOf(it.notes), result);
  return { el, box, result, file, it, state };
}

/**
 * The import dialog.
 * @param {() => void} done  Called once something was saved.
 */
export function openImport(done = () => {}) {
  const list = h('div', { class: 'imp-found', 'aria-live': 'polite' }, h('p', { class: 'help' }, t('looking')));
  let folder = '';
  /** @type {ReturnType<typeof itemBlock>[]} */
  let blocks = [];
  const folderInput = textInput({ hide: 'parts', value: '', label: t('folder'), placeholder: t('folderPlaceholder'), onChange: (v) => { folder = v.trim(); } });
  const look = btn(t('lookThere'), () => busy(look, load, t('lookingThere')));

  async function load() {
    let v;
    try {
      v = await api.get(`/api/audio/import${folder ? `?folder=${enc(folder)}` : ''}`, { timeout: LONG_TIMEOUT });
    } catch (e) {
      fill(list, note(t('couldntLook', { why: e.message }), 'bad'));
      return;
    }
    const opt = (/** @type {any} */ d) => ({ value: String(d.id), label: String(d.name) });
    const options = { outputs: arr(v?.outputs).map(opt), inputs: arr(v?.inputs).map(opt) };
    const programs = arr(v?.programs);
    const searched = Array.isArray(v?.searched) ? v.searched : [];
    const located = arr(v?.located);
    const unknown = Array.isArray(v?.unknown) ? v.unknown : [];
    blocks = [];
    const sections = programs.map((prog) => {
      /** @type {ReturnType<typeof itemBlock>[]} */
      const mine = [];
      const files = arr(prog.files).map((f) => {
        const items = arr(f.items).map((it) => itemBlock(f, it, options));
        mine.push(...items);
        return h('div', { class: 'imp-file' },
          hidePrivate(h('p', { class: 'help imp-path' }, f.path, typeof f.version === 'string' ? t('version', { v: f.version }) : '')),
          f.problem ? note(t('cantRead', { why: importText(f.problem) }), 'bad') : null,
          notesOf(f.notes),
          !f.problem && !items.length ? h('p', { class: 'help' }, t('emptyFile')) : null,
          items.map((b) => b.el));
      });
      blocks.push(...mine);
      const usable = mine.filter((b) => !b.box.disabled);
      const all = btn(t('selectAll'), () => { usable.forEach((b) => { b.box.checked = true; }); }, { sm: true, ghost: true });
      const none = btn(t('selectNone'), () => { mine.forEach((b) => { b.box.checked = false; }); }, { sm: true, ghost: true });
      return h('section', { class: 'imp-program', 'data-program': prog.program },
        h('div', { class: 'dlg-part-head' }, h('h3', {}, prog.program_name), usable.length ? [all, none] : null),
        typeof prog.note === 'string' ? h('p', { class: 'help' }, importText(prog.note)) : null,
        files);
    });
    fill(list,
      programs.length ? sections : emptyState(t('none'), searched.length ? t('lookedIn', { places: formatList(searched.map(String)) }) : t('nameIt')),
      located.length ? h('details', { class: 'imp-more' },
        h('summary', {}, t('located', { n: located.length })),
        h('ul', {}, located.map((x) => h('li', {}, hidePrivate(h('span', {}, `${x.program_name}: ${x.path}`)), h('span', { class: 'help' }, t('why', { why: x.why })))))) : null,
      unknown.length ? h('details', { class: 'imp-more' }, h('summary', {}, t('unknown')), h('ul', {}, unknown.map((u) => h('li', {}, importText(u))))) : null,
      Array.isArray(v?.after) && v.after.length ? h('div', { class: 'imp-after' }, v.after.map((/** @type {unknown} */ a) => h('p', { class: 'help' }, importText(a)))) : null);
  }

  /** "Import selected": every ticked item, in one request. */
  async function importSelected() {
    fill(status);
    const chosen = blocks.filter((b) => b.box.checked && !b.box.disabled);
    if (!chosen.length) {
      fill(status, note(t('tickFirst'), 'warn'));
      return;
    }
    const problems = [];
    /** @type {Set<string>} */
    const names = new Set();
    for (const b of chosen) {
      fill(b.result);
      if (!b.state.name) problems.push(t('needsName', { name: b.it.name }));
      else if (names.has(b.state.name.toLowerCase())) problems.push(t('nameTwice', { name: b.state.name }));
      names.add(b.state.name.toLowerCase());
    }
    if (problems.length) {
      fill(status, note(h('span', {}, t('notYet'), h('ul', {}, problems.map((x) => h('li', {}, x)))), 'warn'));
      return;
    }
    const items = chosen.map((b) => ({ path: b.file.path, item: b.it.key, name: b.state.name, device: b.state.device || null }));
    let res;
    try {
      res = await api.post('/api/audio/import', { items, ...(folder ? { folder } : {}) }, { timeout: LONG_TIMEOUT });
    } catch (e) {
      fill(status, note(t('couldntImport', { why: e.message }), 'bad'));
      return;
    }
    const results = arr(res?.results);
    chosen.forEach((b, i) => {
      const r = results[i] || {};
      if (r.ok) {
        b.box.checked = false;
        b.box.disabled = true;
        fill(b.result, note(t(b.state.device ? 'savedAsDevice' : b.it.target === 'microphone' ? 'savedAsMicrophone' : 'savedAsOutput', { name: r.name }), 'ok'));
      } else {
        fill(b.result, note(t('couldntImportIt', { why: r.error || t('unknownWhy') }), 'bad'));
      }
    });
    const saved = results.filter((r) => r.ok).length;
    toast(t('saved', { n: saved }), { kind: saved ? 'ok' : 'error' });
    if (saved) done();
  }

  const { status } = importWindow({
    title: t('title'),
    folder: { label: t('folder'), input: folderInput, look, help: t('help') },
    list,
    close: t('close'),
    confirm: t('importSelected'),
    busyText: t('importing'),
    onImport: importSelected,
    disabled: !onThisPc(),
  });
  load();
}
