// "Import from other programs" on the Profiles page
// (docs/protocols/lighting-profile-import.md): the lighting OpenRGB (and its
// Effects Plugin), Logitech G HUB, Corsair iCUE, ASUS Armoury Crate and Razer
// Synapse 3 exports saved (`GET /api/lighting/import`), grouped by program,
// every profile with its devices: what each shows there, the Candela device it
// goes to (suggested where the ids say so, "Check" where it is only a guess,
// nothing chosen where Candela can't tell), the layers it would get, and what
// is left out and why. Devices whose LED count isn't set up yet are offered too,
// marked so. A device starts ticked only when its match is sure (a "Check" one
// waits for the user), and a profile starts ticked when one of its devices does;
// ticking a device ticks its profile. A checkbox per profile and per device, "Select all" and
// "None" per program, and one "Import selected" that saves each chosen profile
// as a new Candela profile (`POST /api/lighting/import`). Nothing is applied
// and nothing is sent to a device: the user switches to the profile the usual
// way. Programs whose format isn't known are listed as found.

import { enc, isObj } from '../lib/util.js';
import { api, btn, busy, fill, h, LONG_TIMEOUT, toast } from '../core.js';
import { badge, emptyState, importWindow, note, selectInput, textInput } from '../ui.js';
import { hidePrivate } from '../kit/secret.js';
import { onThisPc } from '../shell.js';
import { profileHref } from '../lib/profiles.js';
import { messages, served } from '../lib/i18n.js';

const tr = messages('profiles.import', {
  title: 'Import lighting from other programs',
  help: 'Their files are only read. Each profile you import becomes a new Candela profile, every device with effects of its own; nothing is applied until you switch to it, and devices not in it stay dark there.',
  looking: 'Looking for other programs’ lighting…',
  notLooked: 'Couldn’t look for other programs’ lighting: {error}',
  folder: 'Another folder or file',
  folderHint: 'Another folder or exported file (optional)',
  look: 'Look there',
  lookBusy: 'Looking…',
  deviceFor: 'Candela device for {name}',
  choose: 'Choose a device… (or skip it)',
  check: 'Check',
  allSticks: 'All {n} memory sticks',
  pieceOn: '{what} on {place}',
  approx: '{from} (approximate: {what})',
  nothing: 'Nothing of it can be imported.',
  layers: 'On {name}, Candela would make these layers:',
  leftOut: 'Left out:',
  leftOutOn: 'Left out on {name}:',
  nameFor: 'Name of the new profile for {name}',
  inUse: 'In use',
  saveAs: 'Save as',
  nothingInProfile: 'Nothing in this profile can be imported.',
  noDevices: 'No devices in it.',
  noLeds: '{name} · 0 LEDs, set up on Devices first',
  version: 'version {version}',
  oldCopy: 'old copy',
  unread: 'Can’t be read: {why}',
  noProfile: 'No profile in this file.',
  all: 'Select all',
  none: 'None',
  empty: 'No lighting from other programs found',
  emptyIn: 'Candela looked in {places}. Name another folder or an exported file above.',
  emptyName: 'Name a folder or an exported file above: OpenRGB’s configuration folder, a .cueprofile or a .ChromaEffects file.',
  unknown: { one: '{n} other program found, format not known', other: '{n} other programs found, format not known' },
  tickFirst: 'Tick the profiles to import first.',
  chooseFor: 'choose a Candela device for {device} in “{profile}”, or untick it',
  tickOne: '“{profile}”: tick at least one device and choose where it goes',
  giveName: '“{profile}”: give the new profile a name',
  notYet: 'Not yet:',
  failed: 'Couldn’t import: {error}',
  failedOne: 'Couldn’t import it: {error}',
  noReason: 'unknown',
  saved: 'Saved as “{name}”. {open} to look at it, and switch to it when the other program is closed.',
  open: 'Open it',
  done: { one: 'Imported {n} profile. Nothing was applied.', other: 'Imported {n} profiles. Nothing was applied.' },
  close: 'Close',
  confirm: 'Import selected',
  importing: 'Importing…',
});

/** The longest profile name the service takes. */
const MAX_NAME = 64;

/** The choice of every memory stick the import proposes together. */
const ALL = '*all';

/**
 * What the service says about an import (why something is left out, how sure a device
 * is, the warning), in the language on show; one there are no words for stays as it came.
 * (web/test/service-words.test.js holds them to the service's.) @param {unknown} text
 */
const importSaid = (text) => served('service.lightingImport', String(text));

/** A list of things left out, each with why. @param {any[]} list */
function skippedList(list) {
  return h('ul', { class: 'imp-list' }, list.map((s) => h('li', {}, h('span', {}, s.what), h('span', { class: 'help' }, ` — ${importSaid(s.why)}`))));
}

/** @param {unknown} list */
function notesOf(list) {
  return Array.isArray(list) && list.length ? list.map((n) => h('p', { class: 'help' }, String(n))) : null;
}

/** @param {unknown} v @returns {any[]} */
const arr = (v) => (Array.isArray(v) ? v.filter(isObj) : []);

/**
 * One device of a profile: its checkbox, what it shows, the Candela device it
 * goes to, the layers and what's left out.
 * @param {any} d
 * @param {{ value: string, label: string }[]} options  This PC's devices.
 * @param {() => void} changed  Called when the user ticks or unticks it.
 */
function deviceRow(d, options, changed) {
  const m = isObj(d.match) ? d.match : {};
  // The memory as a whole: its first stick with the others (`also`), offered as one choice.
  const all = typeof m.device === 'string' && Array.isArray(m.also) && m.also.length ? [m.device, ...m.also.map(String)] : [];
  // Only a sure match starts ticked: a "Check" one is the user's to confirm.
  const state = { on: !!(d.importable && m.device && m.sure), target: all.length ? ALL : typeof m.device === 'string' ? m.device : '', all };
  const box = /** @type {HTMLInputElement} */ (h('input', { type: 'checkbox', checked: state.on, disabled: !d.importable }));
  box.addEventListener('change', () => {
    state.on = box.checked;
    changed();
  });
  const sel = selectInput({
    label: tr('deviceFor', { name: d.name }),
    options: [{ value: '', label: tr('choose') }, ...(all.length ? [{ value: ALL, label: tr('allSticks', { n: all.length }) }] : []), ...options],
    value: state.target,
    onChange: (v) => {
      state.target = v;
      if (v && d.importable) { state.on = true; box.checked = true; changed(); }
    },
    settle: null,
  });
  sel.toggleAttribute('disabled', !d.importable);
  const pieces = arr(d.pieces);
  const p = isObj(d.preview) ? d.preview : null;
  const left = [...arr(d.left_out), ...(p ? arr(p.left_out) : [])];
  const el = h('div', { class: 'imp-device', 'data-device': d.key },
    h('div', { class: 'imp-head' },
      h('label', { class: 'imp-line' }, box, h('strong', {}, d.name)),
      sel,
      m.device && !m.sure ? badge(tr('check'), 'warn') : null,
      m.why ? h('span', { class: 'help' }, importSaid(m.why)) : null),
    pieces.length ? h('ul', { class: 'imp-list' }, pieces.map((x) => h('li', {}, tr('pieceOn', { what: x.what, place: x.place }),
      h('span', { class: 'help' }, ` — ${x.approx ? tr('approx', { from: x.from, what: x.approx }) : x.from}`)))) : h('p', { class: 'help' }, tr('nothing')),
    p && Array.isArray(p.layers) && p.layers.length ? [h('p', {}, tr('layers', { name: p.name })), h('ul', { class: 'imp-list' }, p.layers.map((/** @type {string} */ l) => h('li', {}, l)))] : null,
    left.length ? [h('p', {}, tr('leftOut')), skippedList(left)] : null,
    notesOf([...(Array.isArray(d.notes) ? d.notes : []), ...(p && Array.isArray(p.notes) ? p.notes : [])]));
  return { el, state, name: d.name, key: d.key, importable: !!d.importable };
}

/**
 * One profile: its checkbox, a name, its devices and the result after import.
 * @param {any} file
 * @param {any} p
 * @param {{ value: string, label: string }[]} options
 */
function profileBlock(file, p, options) {
  const box = /** @type {HTMLInputElement} */ (h('input', { type: 'checkbox', disabled: !p.importable || !onThisPc() }));
  let name = String(p.name || '').slice(0, MAX_NAME);
  const nameInput = textInput({ value: name, label: tr('nameFor', { name: p.name }), maxlength: MAX_NAME, live: true, onChange: (v) => { name = v.trim(); } });
  // Ticked like its devices: while one of them is (a profile with none ticked
  // would import nothing). Ticking the profile itself stays the user's choice.
  const follow = () => { box.checked = !box.disabled && devices.some((d) => d.importable && d.state.on); };
  /** @type {ReturnType<typeof deviceRow>[]} */
  const devices = arr(p.devices).map((d) => deviceRow(d, options, () => follow()));
  follow();
  const labels = Array.isArray(p.labels) ? p.labels : [];
  const result = h('div', { class: 'imp-result', 'aria-live': 'polite' });
  const el = h('section', { class: 'imp-item', 'data-profile': `${file.path}|${p.key}` },
    h('div', { class: 'imp-head' },
      h('label', { class: 'imp-line' }, box, h('h4', {}, p.name)),
      labels.map((/** @type {string} */ l) => (l === 'In use' ? badge(tr('inUse'), 'ok') : badge(l, '')))),
    p.importable ? h('label', { class: 'imp-line imp-name' }, h('span', { class: 'help' }, tr('saveAs')), nameInput) : note(tr('nothingInProfile'), 'warn'),
    devices.length ? h('div', { class: 'imp-devices' }, devices.map((d) => d.el)) : h('p', { class: 'help' }, tr('noDevices')),
    arr(p.left_out).length ? [h('p', {}, tr('leftOut')), skippedList(arr(p.left_out))] : null,
    notesOf(p.notes), result);
  return { el, box, result, file, p, devices, name: () => name };
}

/**
 * The import dialog.
 * @param {() => void} done
 */
export function openImport(done = () => {}) {
  const list = h('div', { class: 'imp-found', 'aria-live': 'polite' }, h('p', { class: 'help' }, tr('looking')));
  let folder = '';
  /** @type {ReturnType<typeof profileBlock>[]} */
  let blocks = [];
  const folderInput = textInput({ hide: 'parts', value: '', label: tr('folder'), placeholder: tr('folderHint'), onChange: (v) => { folder = v.trim(); } });
  const look = btn(tr('look'), () => busy(look, load, tr('lookBusy')));

  async function load() {
    let v;
    try {
      v = await api.get(`/api/lighting/import${folder ? `?folder=${enc(folder)}` : ''}`, { timeout: LONG_TIMEOUT });
    } catch (e) {
      fill(list, note(tr('notLooked', { error: e.message }), 'bad'));
      return;
    }
    // A device without LEDs set up yet is offered too, marked so (its layers light
    // it once its LED count is set on Devices).
    const options = arr(v?.devices).map((d) => {
      const name = `${d.name}${d.vendor ? ` (${d.vendor})` : ''}`;
      return { value: String(d.id), label: d.leds === 0 ? tr('noLeds', { name }) : name };
    });
    const programs = arr(v?.programs);
    const searched = Array.isArray(v?.searched) ? v.searched : [];
    const located = arr(v?.located);
    blocks = [];
    const sections = programs.map((prog) => {
      const mine = [];
      const files = arr(prog.files).map((f) => {
        const profiles = arr(f.profiles).map((p) => profileBlock(f, p, options));
        mine.push(...profiles);
        return h('div', { class: 'imp-file' },
          hidePrivate(h('p', { class: 'help imp-path' }, f.path, typeof f.version === 'string' ? ` · ${tr('version', { version: f.version })}` : '', f.old ? ` · ${tr('oldCopy')}` : '')),
          f.problem ? note(tr('unread', { why: importSaid(f.problem) }), 'bad') : null,
          notesOf(f.notes),
          !f.problem && !profiles.length ? h('p', { class: 'help' }, tr('noProfile')) : null,
          profiles.map((b) => b.el));
      });
      blocks.push(...mine);
      const usable = mine.filter((b) => !b.box.disabled);
      const all = btn(tr('all'), () => { usable.forEach((b) => { b.box.checked = true; }); }, { sm: true, ghost: true });
      const none = btn(tr('none'), () => { mine.forEach((b) => { b.box.checked = false; }); }, { sm: true, ghost: true });
      return h('section', { class: 'imp-program', 'data-program': prog.program },
        h('div', { class: 'dlg-part-head' }, h('h3', {}, prog.program_name), usable.length ? [all, none] : null),
        files);
    });
    fill(list,
      programs.length ? sections : emptyState(tr('empty'), searched.length ? tr('emptyIn', { places: searched.join(', ') }) : tr('emptyName')),
      located.length ? h('details', { class: 'imp-more' },
        h('summary', {}, tr('unknown', { n: located.length })),
        h('ul', {}, located.map((x) => h('li', {}, hidePrivate(h('span', {}, `${x.program_name}: ${x.path}`)), h('span', { class: 'help' }, ` — ${x.why}`))))) : null,
      v?.fight ? note(importSaid(v.fight), 'warn') : null);
  }

  /** "Import selected": every ticked profile with its ticked devices. */
  async function importSelected() {
    fill(status);
    const chosen = blocks.filter((b) => b.box.checked && !b.box.disabled);
    if (!chosen.length) {
      fill(status, note(tr('tickFirst'), 'warn'));
      return;
    }
    const problems = [];
    const items = [];
    for (const b of chosen) {
      fill(b.result);
      /** @type {Record<string, string | string[]>} */
      const devices = {};
      for (const d of b.devices.filter((x) => x.importable && x.state.on)) {
        if (!d.state.target) problems.push(tr('chooseFor', { device: d.name, profile: b.p.name }));
        else devices[d.key] = d.state.target === ALL ? d.state.all : d.state.target;
      }
      if (!Object.keys(devices).length) problems.push(tr('tickOne', { profile: b.p.name }));
      if (!b.name()) problems.push(tr('giveName', { profile: b.p.name }));
      items.push({ path: b.file.path, profile: b.p.key, name: b.name(), devices });
    }
    if (problems.length) {
      fill(status, note(h('span', {}, `${tr('notYet')} `, h('ul', {}, problems.map((x) => h('li', {}, x)))), 'warn'));
      return;
    }
    let res;
    try {
      res = await api.post('/api/lighting/import', { items, ...(folder ? { folder } : {}) }, { timeout: LONG_TIMEOUT });
    } catch (e) {
      fill(status, note(tr('failed', { error: e.message }), 'bad'));
      return;
    }
    const results = arr(res?.results);
    chosen.forEach((b, i) => {
      const r = results[i] || {};
      if (r.ok) {
        b.box.checked = false;
        const [before, after = ''] = tr('saved', { name: r.name }).split('{open}');
        fill(b.result, note(h('span', {}, before, h('a', { href: profileHref(r.name) }, tr('open')), after), 'ok'),
          arr(r.devices).map((d) => [arr(d.left_out).length ? [h('p', {}, tr('leftOutOn', { name: d.device_name || d.device })), skippedList(arr(d.left_out))] : null, notesOf(d.notes)]));
      } else {
        fill(b.result, note(tr('failedOne', { error: r.error || tr('noReason') }), 'bad'));
      }
    });
    const saved = results.filter((r) => r.ok).length;
    toast(tr('done', { n: saved }), { kind: saved ? 'ok' : 'error' });
    if (saved) done();
  }

  const { status } = importWindow({
    title: tr('title'),
    folder: { label: tr('folder'), input: folderInput, look, help: tr('help') },
    list,
    close: tr('close'),
    confirm: tr('confirm'),
    busyText: tr('importing'),
    onImport: importSelected,
    disabled: !onThisPc(),
  });
  load();
}
