// "Import from other programs" on the Cooling page's Curves: the fan curves
// FanControl, CoolerControl and fancontrol saved (`GET /api/fans/import`),
// each with exactly the Candela curve it becomes, what is approximated and by
// how much, what is left out and why, and the Candela sensor for each of the
// other program's sensors (a list to pick from; "Check" where the match is
// only a guess, nothing chosen where Candela can't tell). A checkbox per
// curve ("Select all" and "None" per program) and one "Import selected" save
// each ticked curve as a new shared curve (`POST /api/fans/import`, one per
// curve), after the checks each needs: a difference over 5 % accepted, every
// sensor chosen. Nothing is applied: no fan follows a curve until its fans are
// ticked under Curves, where the dialog's answer points. A mix that takes the
// highest of several curves becomes those curves, for a fan that follows them
// all. A curve that isn't
// one Candela curve can be ticked only for its approximation; SpeedFan's
// curves are shown only, and programs whose format isn't known are listed as
// found.

import { enc, isObj } from '../lib/util.js';
import { maskPrivate } from '../lib/private.js';
import { api, btn, busy, fill, h, LONG_TIMEOUT, store, toast } from '../core.js';
import { badge, emptyState, importWindow, note, selectInput, textInput } from '../ui.js';
import { hidePrivate } from '../kit/secret.js';
import { onThisPc } from '../shell.js';
import { loadFans } from '../data.js';
import { formatList, formatNumber, messages } from '../lib/i18n.js';
import { sourceName } from '../lib/reading-names.js';

const t = messages('cooling.import', {
  button: 'Import from other programs',
  buttonTitle: 'Fan curves saved by FanControl, CoolerControl or fancontrol',
  point: '{temp} °C → {duty} %',
  sensorFor: 'Candela sensor for {name}',
  chooseSensor: 'Choose a sensor…',
  check: 'Check',
  runsThere: 'Runs these fans there:',
  here: ' — here: {name}',
  hereCheck: ' — here: {name} (check)',
  hereWhy: ' — here: {why}',
  pickUnderCurves: 'pick the fan under Curves',
  points: 'Points: {points}',
  lines: 'Straight lines between them; hysteresis {hysteresis} °C; response time 2 s',
  average: 'Follows the average of its sensors',
  hottest: 'Follows the hottest of its sensors',
  savedAs: 'Saved as “{name}”. {open} and tick the fans that should follow it.',
  savedAsRan: 'Saved as “{name}”. {open} and tick the fans that should follow it ({fans} ran it there).',
  openUnderCurves: 'Open it under Curves',
  couldntSave: 'Couldn’t save it: {why}',
  wouldSave: 'Candela would save this shared curve:',
  wouldSaveAll: 'The highest of these counts. Candela would save each as a shared curve; let the fan follow them all:',
  savedAll: 'Saved as {names}. Let the fan follow them all, on the Cooling page.',
  savedAllRan: 'Saved as {names}. Let the fan follow them all, on the Cooling page ({fans} ran it there).',
  differs: 'It differs from the other program’s curve by up to {pct} %.',
  accept: 'Accept the difference',
  fixed: 'A fixed speed of {duty} %: set these fans to Fixed on the Cooling page.',
  handBack: 'The device’s own control: these fans stay with it, or choose Hand back for them on the Cooling page.',
  notOne: 'Not one Candela curve: {why}.',
  unknown: 'unknown',
  members: 'The curves it combines are offered on their own below.',
  approx: 'An approximation that behaves differently',
  approxTicked: 'Ticking this curve imports the approximation.',
  approxText: 'Two points from its lower to its upper temperature: the fans follow the temperature instead of holding a speed.',
  follows: 'Follows:',
  leftOut: 'Left out:',
  inUse: 'In use',
  backup: 'Backup',
  version: 'Version {v}',
  cantRead: 'Can’t be read: {why}',
  idle: 'Not driven by {program} (off, or without a curve), so not imported: {names}.',
  noCurve: 'No curve in use in this file.',
  looking: 'Looking for fan curves…',
  folder: 'Another folder or file',
  folderPlaceholder: 'Another folder or configuration file (optional)',
  lookThere: 'Look there',
  lookingThere: 'Looking…',
  backups: 'Also FanControl’s backups',
  couldntLook: 'Couldn’t look for fan curves: {why}',
  onlyRead: 'Their files are only read. Tick the curves to import: each becomes a shared curve, and runs no fan until you tick its fans under Curves.',
  full: 'There are 32 shared curves already: delete one to import another.',
  none: 'No fan curves found',
  lookedIn: 'Candela looked in {places}. Name another folder or file below.',
  nameIt: 'Name the folder or file below: FanControl’s Configurations folder, CoolerControl’s config.toml or a fancontrol file.',
  located: { one: '1 other program found, format not known', other: '{n} other programs found, format not known' },
  why: ' — {why}',
  importOne: 'Import {name}',
  selectAll: 'Select all',
  selectNone: 'None',
  tickFirst: 'Tick the curves to import first.',
  notYet: 'Not yet: ',
  problemAccept: 'accept the difference of “{name}”, or untick it',
  problemSensor: 'choose a Candela sensor for {sensor} in “{name}”',
  savedCount: { one: 'Saved 1 shared curve. No fan follows it yet.', other: 'Saved {n} shared curves. No fan follows them yet.' },
  notSaved: { one: '1 of the curves couldn’t be saved: see why under each.', other: '{n} of the curves couldn’t be saved: see why under each.' },
  importSelected: 'Import selected',
  importing: 'Importing…',
  title: 'Import fan curves from other programs',
  close: 'Close',
});

/** A number as the service rounds them. @param {unknown} v */
const num = (v) => (typeof v === 'number' ? formatNumber(v, { maximumFractionDigits: 2 }) : '–');

/** The points of a curve, as a line of text. @param {unknown} points */
const pointsText = (points) => (Array.isArray(points) ? formatList(points.map((p) => t('point', { temp: num(p[0]), duty: num(p[1]) })), 'unit') : '');

/** A list of things left out, each with why. @param {any[]} list */
function skippedList(list) {
  return h('ul', { class: 'imp-list' }, list.map((s) => h('li', {}, h('span', {}, s.what), h('span', { class: 'help' }, t('why', { why: s.why })))));
}

/** @param {unknown} list */
function notesOf(list) {
  return Array.isArray(list) && list.length ? list.map((n) => h('p', { class: 'help' }, String(n))) : null;
}

/**
 * The "Import from other programs" button of the Curves tab.
 * @returns {HTMLButtonElement}
 */
export function importButton() {
  const b = /** @type {HTMLButtonElement} */ (btn(t('button'), () => openImport(), { sm: true, ghost: true, icon: 'download', disabled: !onThisPc() }));
  b.title = t('buttonTitle');
  b.dataset.role = 'fan-import';
  return b;
}

/**
 * The Candela sensors a curve can follow, for the pickers.
 * @returns {{ value: string, label: string }[]}
 */
function sensorOptions() {
  const list = Array.isArray(store.fans?.sensors) ? store.fans.sensors : [];
  return list.filter(isObj).map((s) => ({ value: String(s.id), label: `${s.name}${typeof s.value === 'number' ? ` (${num(s.value)} ${s.unit || ''})` : ''}` }));
}

/**
 * The other program's sensors of an offer, each with a Candela sensor to
 * follow: the suggestion chosen, "Check" where it is only a guess.
 * @param {any[]} sources
 * @param {Record<string, string>} picks  Filled with the choices.
 */
function sourceRows(sources, picks) {
  const options = sensorOptions();
  return h('div', { class: 'imp-sources' }, sources.map((s) => {
    const m = isObj(s.match) ? s.match : {};
    if (typeof m.signal === 'string') picks[s.id] = m.signal;
    const sel = selectInput({
      label: t('sensorFor', { name: s.name || s.id }),
      options: [{ value: '', label: t('chooseSensor') }, ...options],
      value: typeof m.signal === 'string' ? m.signal : '',
      onChange: (v) => { if (v) picks[s.id] = v; else delete picks[s.id]; },
      settle: null,
    });
    // FanControl's own name for it, else the Candela sensor it matches; its
    // internal id only in the tooltip.
    const what = [s.device, s.name || sourceName(m.signal_name || '') || s.id].filter(Boolean).join(' · ');
    return h('div', { class: 'imp-source' },
      h('span', { class: 'imp-what', title: maskPrivate(s.id) }, what),
      sel,
      m.signal && !m.sure ? badge(t('check'), 'warn') : null,
      m.why ? h('span', { class: 'help' }, String(m.why)) : null);
  }));
}

/** The other program's fans of an offer, with the Candela channel suggested. @param {any[]} outputs */
function outputList(outputs) {
  if (!outputs.length) return null;
  return [h('p', {}, t('runsThere')), h('ul', { class: 'imp-list' }, outputs.map((o) => {
    const m = isObj(o.match) ? o.match : {};
    return h('li', {}, h('span', { title: maskPrivate(o.id) }, o.name || o.id), h('span', { class: 'help' },
      m.name ? t(m.sure ? 'here' : 'hereCheck', { name: m.name }) : t('hereWhy', { why: m.why || t('pickUnderCurves') })));
  }))];
}

/**
 * What the curve would be.
 * @param {any} p  The plan.
 * @param {number} sensors
 */
function planLines(p, sensors) {
  return h('ul', { class: 'imp-list' },
    h('li', {}, t('points', { points: pointsText(p.points) })),
    h('li', {}, t('lines', { hysteresis: num(p.hysteresis) })),
    sensors > 1 ? h('li', {}, t(p.combine === 'average' ? 'average' : 'hottest')) : null);
}

/**
 * One offer: its checkbox, what it becomes, its sensors, what is left out,
 * and where the result goes.
 * @param {any} file
 * @param {any} o
 */
function offerBlock(file, o) {
  const outcome = isObj(o.outcome) ? o.outcome : {};
  const sources = Array.isArray(o.sources) ? o.sources.filter(isObj) : [];
  const outputs = Array.isArray(o.outputs) ? o.outputs.filter(isObj) : [];
  /** @type {Record<string, string>} */
  const picks = {};
  const state = { accept: false, approximate: false };
  const result = h('div', { class: 'imp-result', 'aria-live': 'polite' });
  // A curve, or an approximation the user asks for: SpeedFan's never.
  const highest = outcome.type === 'highest' && Array.isArray(outcome.curves) ? outcome.curves.filter(isObj) : [];
  const saves = outcome.type === 'curve' || highest.length > 0;
  const approxOnly = !saves && isObj(outcome.approx) && file.program !== 'speedfan';
  const box = /** @type {HTMLInputElement} */ (h('input', { type: 'checkbox', disabled: !((saves && o.importable) || approxOnly) || !onThisPc() }));
  box.setAttribute('aria-label', t('importOne', { name: o.name }));
  const head = h('div', { class: 'imp-head' }, h('label', { class: 'imp-line' }, box, h('h5', {}, o.name)), badge(o.kind));

  const parts = [];
  if (saves) {
    if (highest.length) parts.push(h('p', {}, t('wouldSaveAll')), highest.map((c) => [h('p', { class: 'imp-curve' }, String(c.name)), planLines(c, Array.isArray(c.inputs) ? c.inputs.length : 1)]));
    else parts.push(h('p', {}, t('wouldSave')), planLines(outcome, sources.length));
    const off = (highest.length ? highest : [outcome]).filter((c) => !c.exact);
    if (off.length) parts.push(note(t('differs', { pct: num(Math.max(...off.map((c) => Number(c.error) || 0))) }), 'warn'));
    if (o.needs_accept) {
      const acc = h('input', { type: 'checkbox' });
      acc.addEventListener('change', () => { state.accept = acc.checked; });
      parts.push(h('label', { class: 'imp-line imp-accept' }, acc, h('span', {}, t('accept'))));
    }
  } else if (outcome.type === 'fixed') {
    parts.push(note(t('fixed', { duty: num(outcome.duty) })));
  } else if (outcome.type === 'hand_back') {
    parts.push(note(t('handBack')));
  } else {
    parts.push(note(t('notOne', { why: outcome.why || t('unknown') }), 'bad'));
    if (Array.isArray(outcome.members) && outcome.members.length) parts.push(h('p', { class: 'help' }, t('members')));
  }
  const withSources = saves || isObj(outcome.approx);
  let approx = null;
  if (isObj(outcome.approx)) {
    approx = h('details', { class: 'imp-approx' }, h('summary', {}, t('approx')),
      h('p', { class: 'help' }, t('approxText')),
      planLines(outcome.approx, sources.length),
      approxOnly ? h('p', { class: 'help' }, t('approxTicked')) : null);
    if (approxOnly) {
      state.approximate = true;
      box.addEventListener('change', () => { if (box.checked) /** @type {HTMLDetailsElement} */ (approx).open = true; });
    }
  }
  const leftOut = Array.isArray(o.left_out) ? o.left_out : [];
  const el = h('section', { class: 'imp-item', 'data-offer': o.key }, head,
    outputList(outputs), parts,
    withSources && sources.length ? [h('p', {}, t('follows')), sourceRows(sources, picks)] : null,
    leftOut.length ? [h('p', {}, t('leftOut')), skippedList(leftOut)] : null,
    notesOf(o.notes), approx, result);
  return { el, box, result, file, o, picks, state, sources };
}

/**
 * One file found: its offers.
 * @param {any} f
 */
function fileBlock(f) {
  const offers = (Array.isArray(f.offers) ? f.offers.filter(isObj) : []).map((o) => offerBlock(f, o));
  const idle = Array.isArray(f.idle) ? f.idle : [];
  const el = h('section', { class: 'imp-file' },
    h('div', { class: 'imp-head' }, h('h4', {}, `${f.program_name} · ${f.file}`),
      f.active ? badge(t('inUse'), 'ok') : null, f.backup ? badge(t('backup')) : null,
      typeof f.version === 'number' ? badge(t('version', { v: f.version }), f.newer ? 'warn' : '') : null),
    hidePrivate(h('p', { class: 'help imp-path' }, f.path)),
    f.problem ? note(t('cantRead', { why: f.problem }), 'bad') : null,
    notesOf(f.notes),
    idle.length ? h('p', { class: 'help' }, t('idle', { program: f.program_name, names: formatList(idle.map(String)) })) : null,
    !f.problem && !offers.length ? h('p', { class: 'help' }, t('noCurve')) : null,
    offers.map((b) => b.el));
  return { el, offers, program: String(f.program_name) };
}

/** The import dialog. */
function openImport() {
  const list = h('div', { class: 'imp-found', 'aria-live': 'polite' }, h('p', { class: 'help' }, t('looking')));
  let folder = '';
  let backups = false;
  let stop = '';
  /** @type {ReturnType<typeof offerBlock>[]} */
  let blocks = [];
  const folderInput = textInput({ hide: 'parts', value: '', label: t('folder'), placeholder: t('folderPlaceholder'), onChange: (v) => { folder = v.trim(); } });
  const look = btn(t('lookThere'), () => busy(look, load, t('lookingThere')));
  const backupBox = h('input', { type: 'checkbox' });
  backupBox.addEventListener('change', () => { backups = backupBox.checked; busy(look, load, t('lookingThere')); });
  const top = h('div', { class: 'imp-top' });

  async function load() {
    await loadFans().catch(() => {});
    let v;
    try {
      const q = [folder ? `folder=${enc(folder)}` : '', backups ? 'backups=1' : ''].filter(Boolean).join('&');
      v = await api.get(`/api/fans/import${q ? `?${q}` : ''}`, { timeout: LONG_TIMEOUT });
    } catch (e) {
      fill(list, note(t('couldntLook', { why: e.message }), 'bad'));
      return;
    }
    stop = typeof v?.stop_other === 'string' ? v.stop_other : '';
    const room = isObj(v?.room) ? v.room : {};
    fill(top, room.curves === 0 ? note(t('full'), 'warn') : null);
    const files = (Array.isArray(v?.files) ? v.files.filter(isObj) : []).map((f) => fileBlock(f));
    blocks = files.flatMap((f) => f.offers);
    const searched = Array.isArray(v?.searched) ? v.searched : [];
    const located = Array.isArray(v?.located) ? v.located.filter(isObj) : [];
    // By program, with "Select all" and "None" for each.
    /** @type {Map<string, typeof files>} */
    const by = new Map();
    for (const f of files) by.set(f.program, [...(by.get(f.program) || []), f]);
    const sections = [...by].map(([program, fs]) => {
      const mine = fs.flatMap((f) => f.offers);
      const usable = mine.filter((b) => !b.box.disabled);
      return h('section', { class: 'imp-program', 'data-program': program },
        h('div', { class: 'dlg-part-head' }, h('h3', {}, program), !usable.length ? null : [
          btn(t('selectAll'), () => usable.forEach((b) => { b.box.checked = true; }), { sm: true, ghost: true }),
          btn(t('selectNone'), () => mine.forEach((b) => { b.box.checked = false; }), { sm: true, ghost: true })]),
        fs.map((f) => f.el));
    });
    fill(list,
      files.length
        ? sections
        : emptyState(t('none'), searched.length ? t('lookedIn', { places: formatList(searched.map(String)) }) : t('nameIt')),
      located.length ? h('details', { class: 'imp-more' },
        h('summary', {}, t('located', { n: located.length })),
        h('ul', {}, located.map((x) => h('li', {}, hidePrivate(h('span', {}, `${x.program_name}: ${x.path}`)), h('span', { class: 'help' }, t('why', { why: x.why })))))) : null);
  }

  /** "Import selected": each ticked curve saved in turn, with its own checks. */
  async function importSelected() {
    fill(status);
    const chosen = blocks.filter((b) => b.box.checked && !b.box.disabled);
    if (!chosen.length) {
      fill(status, note(t('tickFirst'), 'warn'));
      return;
    }
    const problems = [];
    for (const b of chosen) {
      if (b.o.needs_accept && !b.state.accept) problems.push(t('problemAccept', { name: b.o.name }));
      for (const src of b.sources) {
        if (!b.picks[src.id]) problems.push(t('problemSensor', { sensor: src.name || src.id, name: b.o.name }));
      }
    }
    if (problems.length) {
      fill(status, note(h('span', {}, t('notYet'), h('ul', {}, problems.map((x) => h('li', {}, x)))), 'warn'));
      return;
    }
    let saved = 0;
    let done = 0;
    for (const b of chosen) {
      const body = { path: b.file.path, offer: b.o.key, sensors: b.picks, approximate: b.state.approximate, accept_error: b.state.accept, ...(folder ? { folder } : {}), ...(backups ? { backups: true } : {}) };
      try {
        const res = await api.post('/api/fans/import', body, { timeout: LONG_TIMEOUT });
        const c = res?.curve || {};
        saved += Array.isArray(res?.curves) ? res.curves.length : 1;
        done += 1;
        b.box.checked = false;
        b.box.disabled = true;
        const outs = Array.isArray(res?.outputs) ? res.outputs.filter(isObj) : [];
        const ran = outs.map((x) => x.match?.name).filter(Boolean);
        const all = Array.isArray(res?.curves) ? res.curves.filter(isObj) : [];
        if (all.length > 1) {
          const [start, end = ''] = t(ran.length ? 'savedAllRan' : 'savedAll', { fans: formatList(ran) }).split('{names}');
          const links = all.map((x, i) => [i ? ', ' : '', h('a', { href: `#/cooling/curves/${enc(x.id)}` }, String(x.name))]);
          fill(b.result, note(h('span', {}, start, links, end), 'ok'), note(String(res?.stop_other || stop), 'warn'));
          continue;
        }
        const [before, after = ''] = (ran.length ? t('savedAsRan', { name: c.name, fans: formatList(ran) }) : t('savedAs', { name: c.name })).split('{open}');
        fill(b.result,
          note(h('span', {}, before, h('a', { href: `#/cooling/curves/${enc(c.id)}` }, t('openUnderCurves')), after), 'ok'),
          note(String(res?.stop_other || stop), 'warn'));
      } catch (e) {
        fill(b.result, note(t('couldntSave', { why: e.message }), 'bad'));
      }
    }
    await loadFans(true).catch(() => {});
    if (saved) toast(t('savedCount', { n: saved }), { kind: 'ok' });
    if (done < chosen.length) fill(status, note(t('notSaved', { n: chosen.length - done }), 'bad'));
  }

  const { status } = importWindow({
    title: t('title'),
    folder: { label: t('folder'), input: folderInput, look, help: t('onlyRead') },
    options: h('label', { class: 'imp-line' }, backupBox, h('span', {}, t('backups'))),
    top,
    list,
    close: t('close'),
    confirm: t('importSelected'),
    busyText: t('importing'),
    onImport: importSelected,
    disabled: !onThisPc(),
  });
  load();
}
