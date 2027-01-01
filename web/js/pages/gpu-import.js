// "Import from other programs" in a card's presets row on the Performance page
// (Windows): the profiles MSI Afterburner and ASUS GPU Tweak III saved for this
// card (`GET /api/gpu/import`), each with exactly what Candela would set and what
// it leaves out and why. A checkbox per profile ("Select all" and "None" per
// program), each with the name it would get, and one "Import selected" save
// each ticked profile as a normal preset (`POST /api/gpu/import`, one per
// profile) once every name is free; nothing is applied here: a preset is
// applied with a click, through the usual checks and "Keep these values?". From GPU Tweak III
// only a profile's V/F curve is imported; its slider values are shown as the
// file has them, since what they hold isn't confirmed yet.

import { gpuSaid } from '../lib/gpu-words.js';
import { enc, isObj } from '../lib/util.js';
import { fmtValue, SETTING_LABEL } from '../lib/gpu.js';
import { formatNumber, messages } from '../lib/i18n.js';
import { api, btn, busy, fill, h, LONG_TIMEOUT, store, toast } from '../core.js';
import { badge, emptyState, importWindow, note, textInput } from '../ui.js';
import { hidePrivate } from '../kit/secret.js';
import { onThisPc } from '../shell.js';

const tr = messages('performance.import', {
  open: 'Import from other programs',
  openTitle: 'Profiles saved by MSI Afterburner for this card (those of ASUS GPU Tweak III are shown, not imported yet)',
  title: 'Import from other programs: {name}',
  help: 'Their files are only read. Each profile you import becomes a preset of this card; nothing is written to the card until you apply one.',
  slidersShown: 'Boost clock, memory clock, power target and temperature target are shown as the file has them, not imported: what GPU Tweak III stores there isn’t confirmed yet.',
  asFile: 'As the file has them:',
  cardIs: 'Card: {model}',
  boostClock: 'Boost clock {value}',
  memoryClock: 'Memory clock {value}',
  powerTarget: 'Power target {value}',
  tempTarget: 'Temperature target {value}',
  ownCurve: 'Its own V/F curve: {n} points, {from} to {to} mV',
  ownCurveExchanged: 'Its own V/F curve: {n} points, {from} to {to} mV (stored exchanged, read the right way round)',
  curveProblem: 'Its curve can’t be used: {why}',
  notNumbers: 'Not numbers: {list}',
  importOne: 'Import {profile}',
  nothing: 'Nothing to import',
  saveAs: 'Save as preset',
  presetName: 'Preset name',
  atStart: 'Applied by Afterburner at its start',
  builtin: 'Built-in mode',
  exported: 'Exported file',
  wouldSet: 'Candela would set:',
  leftOut: 'Left out:',
  nameStartup: 'Afterburner start-up',
  nameSlot: 'Afterburner {slot}',
  needName: 'enter a name',
  tooLong: 'use at most {max} characters',
  isDefault: '“Default” is the card’s own defaults: choose another name',
  taken: 'this card has a preset with this name already',
  twice: 'another ticked profile has this name',
  looking: 'Looking for profiles…',
  folder: 'Another folder or file',
  folderHint: 'Another folder or profile file (optional)',
  look: 'Look there',
  lookingShort: 'Looking…',
  lookFailed: 'Couldn’t look for profiles: {error}',
  all: 'Select all',
  none: 'None',
  noneFound: 'No profiles found for this card',
  searched: 'Candela looked in {folders}.',
  nameFolder: 'Above, name the folder MSI Afterburner keeps its profiles in.',
  unmatched: { one: '{n} other file not for this PC’s cards', other: '{n} other files not for this PC’s cards' },
  tickFirst: 'Tick the profiles to import first.',
  problem: '{profile}: {why}',
  notYet: 'Not yet: ',
  added: 'Added preset “{name}”. Click it in the presets row to apply it.',
  addFailed: 'Couldn’t add the preset: {error}',
  addedAll: { one: 'Added {n} preset. Nothing is written to the card until you apply one.', other: 'Added {n} presets. Nothing is written to the card until you apply one.' },
  someFailed: '{n} of the profiles couldn’t be added: see why under each.',
  close: 'Close',
  importSelected: 'Import selected',
  importing: 'Importing…',
});

/** The longest preset name the service takes. */
const MAX_NAME = 40;

/**
 * The "Import from other programs" button of card `id`; null off Windows,
 * where the other programs' files aren't.
 * @param {string} id
 * @param {{ gpu: () => any, name: () => string, refresh: () => void, names: () => string[] }} hooks
 * @returns {HTMLButtonElement | null}
 */
export function importButton(id, hooks) {
  if (store.status?.platform !== 'windows') return null;
  const b = /** @type {HTMLButtonElement} */ (btn(tr('open'), () => openImport(id, hooks), { sm: true, ghost: true, icon: 'download' }));
  b.title = tr('openTitle');
  return b;
}

/** A setting's label, as the sliders have it. @param {string} key */
const label = (key) => SETTING_LABEL[key] || key;

/**
 * One translated value: "Core clock offset +180 MHz", with where it came from.
 * @param {any} g  The card of `GET /api/gpu`.
 * @param {any} line
 */
function valueLine(g, line) {
  const c = isObj(g?.[line.setting]) ? g[line.setting] : { unit: line.unit };
  return h('li', {},
    h('strong', {}, `${label(line.setting)} ${fmtValue(line.value, line.setting, c)}`),
    h('span', { class: 'help' }, ` — ${gpuSaid(line.from)}`));
}

/** A list of things left out, each with why. @param {any[]} list */
function skippedList(list) {
  return h('ul', { class: 'imp-list' }, list.map((s) => h('li', {}, h('span', {}, gpuSaid(s.what)), h('span', { class: 'help' }, ` — ${gpuSaid(s.why)}`))));
}

/**
 * What a GPU Tweak III profile holds besides what Candela would set: its
 * slider values as read, its curve, what can't be read.
 * @param {any} p
 */
function tweakRead(p) {
  const r = isObj(p.read) ? p.read : null;
  // A file that can't be read: its why_not says so.
  if (!r) return null;
  const num = (/** @type {unknown} */ v, /** @type {string} */ unit) => (typeof v === 'number' ? `${formatNumber(v)} ${unit}` : '–');
  const curve = Array.isArray(r.curve) ? r.curve : [];
  return [
    h('p', {}, tr('asFile')),
    h('ul', { class: 'imp-list' },
      r.model ? h('li', {}, tr('cardIs', { model: r.model })) : null,
      h('li', {}, tr('boostClock', { value: num(r.gpu_clock_mhz, 'MHz') })),
      h('li', {}, tr('memoryClock', { value: num(r.memory_clock_mhz, 'MHz') })),
      h('li', {}, tr('powerTarget', { value: num(r.power_target_pct, '%') })),
      h('li', {}, tr('tempTarget', { value: num(r.temp_target_c, '°C') })),
      curve.length ? h('li', {}, tr(r.exchanged ? 'ownCurveExchanged' : 'ownCurve', { n: curve.length, from: curve[0][0], to: curve[curve.length - 1][0] })) : null,
      r.curve_problem ? h('li', {}, tr('curveProblem', { why: gpuSaid(r.curve_problem) })) : null,
      Array.isArray(r.unreadable) && r.unreadable.length ? h('li', {}, tr('notNumbers', { list: r.unreadable.join(', ') })) : null),
    h('p', { class: 'help' }, tr('slidersShown')),
  ];
}

/**
 * One profile found for the card: its checkbox, its preview and the name it
 * would be saved under.
 * @param {any} p
 * @param {any} g
 * @param {string} name  The suggested name.
 */
function profileBlock(p, g, name) {
  const tweak = p.program === 'gpu_tweak';
  const t = isObj(p.translation) ? p.translation : {};
  const lines = Array.isArray(t.lines) ? t.lines : [];
  const whyNot = tweak && !p.importable && !t.refused ? p.why_not : null;
  // GPU Tweak III: why the curve can't be added says it once, above.
  const skipped = (Array.isArray(t.skipped) ? t.skipped : []).filter((/** @type {any} */ s) => !(whyNot && s.what === 'V/F curve'));
  const warning = t.curve?.warning;
  const usable = p.set != null && !!p.importable;
  const box = /** @type {HTMLInputElement} */ (h('input', { type: 'checkbox', disabled: !usable || !onThisPc() }));
  box.setAttribute('aria-label', tr('importOne', { profile: titleOf(p) }));
  if (!p.importable) box.title = gpuSaid(p.why_not) || tr('nothing');
  const pick = { name };
  const nameInput = usable ? textInput({ value: name, label: tr('saveAs'), placeholder: tr('presetName'), live: true, onChange: (v) => { pick.name = v.trim(); } }) : null;
  const result = h('div', { class: 'imp-result', 'aria-live': 'polite' });
  const head = h('div', { class: 'imp-head' },
    p.set == null ? null : box,
    h('h4', {}, titleOf(p)),
    p.at_start ? badge(tr('atStart'), 'warn') : null,
    p.builtin_mode ? badge(tr('builtin')) : null,
    p.exported ? badge(tr('exported')) : null,
    h('span', { class: 'help' }, p.file));
  const el = h('section', { class: 'imp-item' }, head,
    t.refused ? note(gpuSaid(t.refused), 'bad') : null,
    whyNot ? note(gpuSaid(whyNot), 'warn') : null,
    lines.length ? [h('p', {}, tr('wouldSet')), h('ul', { class: 'imp-list' }, lines.map((l) => valueLine(g, l)))] : null,
    warning ? note(gpuSaid(warning), 'warn') : null,
    skipped.length ? [h('p', {}, tr('leftOut')), skippedList(skipped)] : null,
    tweak ? tweakRead(p) : null,
    notesOf([...(Array.isArray(p.notes) ? p.notes : []), ...(Array.isArray(t.notes) ? t.notes : [])]),
    nameInput ? h('div', { class: 'imp-line imp-name' }, h('span', { class: 'help' }, tr('saveAs')), nameInput) : null,
    result);
  return { el, box, p, pick, result };
}

/** @param {unknown} list */
function notesOf(list) {
  return Array.isArray(list) && list.length ? list.map((n) => h('p', { class: 'help' }, gpuSaid(String(n)))) : null;
}

/** A profile found, by its program and its name there. @param {any} p */
const titleOf = (p) => `${p.program_name} · ${gpuSaid(p.label)}`;

/** A free preset name like "Afterburner slot 1" or "GPU Tweak User Mode". @param {any} p @param {Set<string>} lower  Names taken, lower case; the new one is added. */
function suggestName(p, lower) {
  const base = p.program === 'gpu_tweak' ? `GPU Tweak ${p.label}` : p.set === 'Startup' ? tr('nameStartup') : tr('nameSlot', { slot: String(gpuSaid(p.label)).toLowerCase() });
  let name = base;
  for (let n = 2; lower.has(name.toLowerCase()); n++) name = `${base} (${n})`;
  name = name.slice(0, MAX_NAME);
  lower.add(name.toLowerCase());
  return name;
}

/**
 * What is wrong with preset name `v`, or null.
 * @param {string} v
 * @param {string[]} taken  The card's presets.
 * @param {Set<string>} chosen  The other ticked profiles' names, lower case.
 */
function nameProblem(v, taken, chosen) {
  if (!v) return tr('needName');
  if (v.length > MAX_NAME) return tr('tooLong', { max: MAX_NAME });
  if (v.toLowerCase() === 'default') return tr('isDefault');
  if (taken.some((n) => n.toLowerCase() === v.toLowerCase())) return tr('taken');
  if (chosen.has(v.toLowerCase())) return tr('twice');
  return null;
}

/**
 * The import dialog of card `id`.
 * @param {string} id
 * @param {{ gpu: () => any, name: () => string, refresh: () => void, names: () => string[] }} hooks
 */
function openImport(id, hooks) {
  const list = h('div', { class: 'imp-found', 'aria-live': 'polite' }, h('p', { class: 'help' }, tr('looking')));
  let folder = '';
  const folderInput = textInput({ hide: 'parts', value: '', label: tr('folder'), placeholder: tr('folderHint'), onChange: (v) => { folder = v.trim(); } });
  const look = btn(tr('look'), () => busy(look, load, tr('lookingShort')));
  const top = h('div', { class: 'imp-top' });
  /** @type {ReturnType<typeof profileBlock>[]} */
  let blocks = [];

  async function load() {
    let v;
    try {
      v = await api.get(`/api/gpu/import${folder ? `?folder=${enc(folder)}` : ''}`, { timeout: LONG_TIMEOUT });
    } catch (e) {
      fill(list, note(tr('lookFailed', { error: e.message }), 'bad'));
      return;
    }
    fill(top, typeof v?.reapply === 'string' ? note(gpuSaid(v.reapply), 'warn') : null);
    const card = Array.isArray(v?.cards) ? v.cards.find((/** @type {any} */ c) => c?.gpu === id) : null;
    const profiles = Array.isArray(card?.profiles) ? card.profiles.filter(isObj) : [];
    const g = hooks.gpu();
    const searched = Array.isArray(v?.searched) ? v.searched : [];
    const unmatched = Array.isArray(v?.unmatched) ? v.unmatched.filter(isObj) : [];
    const lower = new Set(hooks.names().map((n) => n.toLowerCase()));
    const made = profiles.map((p) => profileBlock(p, g, p.set != null && p.importable ? suggestName(p, lower) : ''));
    blocks = made;
    // By program, with "Select all" and "None" for each.
    /** @type {Map<string, typeof made>} */
    const by = new Map();
    for (const b of made) by.set(String(b.p.program_name), [...(by.get(String(b.p.program_name)) || []), b]);
    // Afterburner's first: GPU Tweak III's are shown, not imported yet.
    const tweakLast = [...by].sort(([, a], [, b]) => Number(a[0].p.program === 'gpu_tweak') - Number(b[0].p.program === 'gpu_tweak'));
    const sections = tweakLast.map(([program, mine]) => {
      const usable = mine.filter((b) => !b.box.disabled);
      return h('section', { class: 'imp-program', 'data-program': program },
        h('div', { class: 'dlg-part-head' }, h('h3', {}, program), !usable.length ? null : [
          btn(tr('all'), () => usable.forEach((b) => { b.box.checked = true; }), { sm: true, ghost: true }),
          btn(tr('none'), () => mine.forEach((b) => { b.box.checked = false; }), { sm: true, ghost: true })]),
        mine.map((b) => b.el));
    });
    fill(list,
      notesOf(card?.notes),
      profiles.length
        ? sections
        : emptyState(tr('noneFound'), searched.length ? tr('searched', { folders: searched.join(', ') }) : tr('nameFolder')),
      unmatched.length ? h('details', { class: 'imp-more' },
        h('summary', {}, tr('unmatched', { n: unmatched.length })),
        h('ul', {}, unmatched.map((u) => h('li', {}, hidePrivate(h('span', {}, u.path)), h('span', { class: 'help' }, ` — ${gpuSaid(u.why)}`))))) : null);
  }

  /** "Import selected": each ticked profile saved as a preset under its name. */
  async function importSelected() {
    fill(status);
    const chosen = blocks.filter((b) => b.box.checked && !b.box.disabled);
    if (!chosen.length) {
      fill(status, note(tr('tickFirst'), 'warn'));
      return;
    }
    const taken = hooks.names();
    const problems = [];
    /** @type {Set<string>} */
    const names = new Set();
    for (const b of chosen) {
      const why = nameProblem(b.pick.name, taken, names);
      if (why) problems.push(tr('problem', { profile: titleOf(b.p), why }));
      names.add(b.pick.name.toLowerCase());
    }
    if (problems.length) {
      fill(status, note(h('span', {}, tr('notYet'), h('ul', {}, problems.map((x) => h('li', {}, x)))), 'warn'));
      return;
    }
    let saved = 0;
    for (const b of chosen) {
      try {
        await api.post('/api/gpu/import', { gpu: id, path: b.p.path, set: b.p.set, name: b.pick.name, ...(folder ? { folder } : {}) }, { timeout: LONG_TIMEOUT });
        saved += 1;
        b.box.checked = false;
        b.box.disabled = true;
        fill(b.result, note(tr('added', { name: b.pick.name }), 'ok'));
      } catch (e) {
        fill(b.result, note(tr('addFailed', { error: e.message }), 'bad'));
      }
    }
    if (saved) toast(tr('addedAll', { n: saved }), { kind: 'ok' });
    if (saved < chosen.length) fill(status, note(tr('someFailed', { n: chosen.length - saved }), 'bad'));
    hooks.refresh();
  }

  const { status } = importWindow({
    title: tr('title', { name: hooks.name() }),
    folder: { label: tr('folder'), input: folderInput, look, help: tr('help') },
    top,
    list,
    close: tr('close'),
    confirm: tr('importSelected'),
    busyText: tr('importing'),
    onImport: importSelected,
    disabled: !onThisPc(),
  });
  load();
}
