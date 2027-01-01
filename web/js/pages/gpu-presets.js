// GPU presets on the Performance page (#/performance), its Presets tab: each
// card's presets, one per line with its values, like the user modes of a card
// maker's tuning tool. A click applies one through the same checks and "Keep
// these values?" trial as Apply; the built-in "Default" is Reset. Presets are saved, renamed, updated and
// deleted here, by card, and here the running profile gets the preset it applies
// to the card while it runs (`PUT /api/profiles/{name}/settings`): this is the one
// place for it; a profile's page shows it and links here.

import { enc, isObj } from '../lib/util.js';
import { listText } from '../lib/format.js';
import { gpuSaid } from '../lib/gpu-words.js';
import { fmtValue, nowOf, sameSetting, SETTING_LABEL, settingsOf, takesNoLimit } from '../lib/gpu.js';
import { api, btn, busy, fill, h, icon, iconBtn, keepFocus, store, toast } from '../core.js';
import { confirmDialog, note, openMenu, promptDialog, selectInput } from '../ui.js';
import { onThisPc } from '../shell.js';
import { messages } from '../lib/i18n.js';
import { importButton } from './gpu-import.js';
import { setActions } from '../kit/menu.js';
import '../kit/help.js';

/** The words it shows, in one place for translations. */
const t = messages('performance.presets', {
  presets: 'Presets',
  aboutPresets: 'About presets',
  about: 'Values saved for this card. A click applies a preset, with the same questions and “Keep these values?” as Apply; a profile can apply one while it runs.',
  defaults: 'The card’s defaults, as “Reset to defaults” writes them',
  usedBy: { one: 'Profile {names} applies it while it runs', other: 'Profiles {names} apply it while they run' },
  // Never on the card, or changed since: nothing applies it unasked.
  notKept: 'Not applied yet: hotkeys and profiles skip it',
  save: 'Save as preset',
  fromOthers: 'Profiles saved by MSI Afterburner for this card become presets here. Those of ASUS GPU Tweak III are shown, not imported yet.',
  profileSet: 'Profile “{profile}” applies “{preset}” to {name}',
  profileNone: 'Profile “{profile}” sets no preset for {name}',
  profileFailed: 'Profile “{profile}” not changed: {error}',
  saved: 'Saved preset “{name}”',
  saveFailed: 'Couldn’t save the preset: {error}',
  presetSays: '“{name}”: {error}',
  deleted: 'Deleted preset “{name}”',
  deleteFailed: 'Couldn’t delete “{name}”: {error}',
  renamed: 'Renamed to “{name}”',
  updated: 'Updated “{name}”',
  // A preset's ⋯ and context menu.
  moreFor: 'More for preset {name}',
  'menu.apply': 'Apply',
  'menu.reset': 'Reset to the defaults…',
  'menu.updateSliders': 'Update with the values on the sliders',
  'menu.updateCard': 'Update with the card’s values now',
  'menu.rename': 'Rename…',
  'menu.delete': 'Delete…',
  setBy: 'set by profile “{profile}”',
  quoted: '“{name}”',
  default: 'Default',
  'state.applied': 'Profile “{profile}” applies “{preset}” while it runs. A profile that sets no preset for this card puts the values from before back.',
  'state.changed': 'Profile “{profile}” applied “{preset}”, and values were changed on this page since. Those stay; a profile with another preset for this card replaces them.',
  'state.waiting': 'Profile “{profile}” applies “{preset}” once the change on this card is kept or undone.',
  'state.skipped': 'Profile “{profile}” doesn’t apply “{preset}”: {why}.',
  'state.failed': 'Profile “{profile}” couldn’t apply “{preset}”: {why}.',
  'state.restoreFailed': 'The values from before “{preset}” (profile “{profile}”) couldn’t be put back yet: {why}. Candela tries again.',
  noPresets: 'Candela can’t change anything on this card, so it has no presets.',
  needName: 'Enter a name.',
  tooLong: 'Use at most {max} characters.',
  isDefault: '“Default” is the card’s own defaults: choose another name.',
  taken: 'This card has a preset with this name already.',
  newName: 'Preset {i}',
  onlyHere: 'Only on the PC Candela runs on',
  saveSliders: 'Save the values on the sliders, with the changes you haven’t applied',
  saveNow: 'Save the card’s values now',
  noPreset: 'No preset (the values set here)',
  defaultLong: 'Default (the card’s defaults)',
  presetOf: 'Preset of profile “{profile}” for {name}',
  whileRuns: 'While profile “{profile}” runs:',
  cantChange: 'Candela can’t change this card’s values now (see above)',
  doesntFit: 'Doesn’t fit this card now: {why}',
  appliedBy: { one: 'Applied by profile {names} while it runs', other: 'Applied by profiles {names} while they run' },
  hasNow: 'The card has these values now',
  click: 'Click to apply',
  clickAsks: 'Click to apply (asks first)',
  newTitle: 'New preset for {name}',
  name: 'Name',
  savePreset: 'Save preset',
  savesSliders: 'Saves the values on the sliders, with the changes you haven’t applied. Nothing is written to the card.',
  savesNow: 'Saves the card’s values now: every value Candela can change on it. Apply the preset later with a click, or let a profile apply it.',
  saving: 'Saving…',
  renameTitle: 'Rename “{name}”',
  rename: 'Rename',
  updateTitle: 'Update “{name}”?',
  getsSliders: '“{name}” gets the values on the sliders, with the changes you haven’t applied.',
  getsNow: '“{name}” gets the card’s values now.',
  newFromNow: { one: 'Profile {names} applies the new values from now on.', other: 'Profiles {names} apply the new values from now on.' },
  newOnceKept: { one: 'Profile {names} skips it until you applied it here and kept the values.', other: 'Profiles {names} skip it until you applied it here and kept the values.' },
  update: 'Update preset',
  deleteTitle: 'Delete “{name}”?',
  deleteUsed: { one: 'Profile {names} applies it and stops doing so.', other: 'Profiles {names} apply it and stop doing so.' },
  keepsValues: 'The card keeps the values it has now.',
  delete: 'Delete preset',
});

/** A preset's name on show. @param {any} p */
const shownName = (p) => (p.builtin ? presetName(String(p.name || 'Default')) : p.name);

/** The longest preset name the service takes. */
const MAX_NAME = 40;

/**
 * A preset's values as the page's drafts: {setting key: value}, for the settings
 * this card has; "no limit" stays `null` (`takesNoLimit`), and a number is a
 * limit at that clock, so the preview says what is written.
 * @param {any} g  The card of `GET /api/gpu`.
 * @param {unknown} values  The preset's values, by `PUT /api/gpu/{id}` field.
 * @returns {Record<string, number | null>}
 */
export function presetDraft(g, values) {
  /** @type {Record<string, number | null>} */
  const d = {};
  if (!isObj(values)) return d;
  for (const key of settingsOf(g)) {
    const field = g?.[key]?.field;
    const v = field ? /** @type {any} */ (values)[field] : undefined;
    if (typeof v === 'number') d[key] = v;
    else if (v === null && takesNoLimit(key, g[key])) d[key] = null;
  }
  return d;
}

/**
 * Whether the card has the preset's values now; "Default": every value at its
 * default.
 * @param {any} g
 * @param {any} p
 */
function onCard(g, p) {
  if (p.builtin) return settingsOf(g).every((k) => !g[k]?.supported || !g[k]?.changed);
  const d = presetDraft(g, p.values);
  const keys = Object.keys(d);
  return keys.length > 0 && keys.every((k) => sameSetting(d[k], nowOf(g[k]), g[k]?.step));
}

/**
 * The name of the preset card `id` has now: a saved one whose values it has,
 * else "Default" when every value is at its default; null for values of its own.
 * @param {any} g
 * @param {any} data  `GET /api/gpu`.
 * @returns {string | null}
 */
export function presetOnCard(g, data) {
  const all = data?.presets?.[g?.id];
  const presets = Array.isArray(all) ? all.filter((p) => isObj(p) && typeof p.id === 'string') : [];
  const own = presets.find((p) => !p.builtin && onCard(g, p));
  if (own) return String(own.name);
  const builtin = presets.find((p) => p.builtin);
  return (builtin ? onCard(g, builtin) : settingsOf(g).every((k) => !g[k]?.supported || !g[k]?.changed)) ? String(builtin?.name || 'Default') : null;
}

/**
 * "Power limit 500 W · Core clock offset +100 MHz": a preset's values in words.
 * @param {any} g
 * @param {unknown} values
 */
export function valuesText(g, values) {
  const d = presetDraft(g, values);
  return Object.entries(d).map(([k, v]) => `${SETTING_LABEL[k] || k} ${fmtValue(v, k, g[k])}`).join(' · ');
}

/**
 * The values on the card's sliders, with the changes not applied yet, by field:
 * every value Candela can change on this card ("no limit" as `null`).
 * @param {any} g
 * @param {Record<string, number | null>} draft
 */
function sliderValues(g, draft) {
  /** @type {Record<string, number | null>} */
  const out = {};
  for (const key of settingsOf(g)) {
    const c = g[key];
    if (!isObj(c) || !c.supported || !c.field || !(c.max > c.min)) continue;
    const v = draft[key] !== undefined ? draft[key] : nowOf(c);
    if (typeof v === 'number' || (v === null && takesNoLimit(key, c))) out[c.field] = v;
  }
  return out;
}

/**
 * "set by profile “Gaming”" when the running profile's preset on card `id` set the
 * value the card has now; null otherwise.
 * @param {any} data  `GET /api/gpu`.
 * @param {string} id
 * @param {any} c  The setting's control.
 * @returns {string | null}
 */
export function setByProfile(data, id, c) {
  const st = data?.profile_presets?.[id];
  if (!isObj(st) || st.state !== 'applied' || !isObj(c)) return null;
  const list = Array.isArray(data?.presets?.[id]) ? data.presets[id] : [];
  const v = list.find((x) => isObj(x) && x.id === st.preset)?.values?.[c.field];
  return v !== undefined && sameSetting(v, nowOf(c), c.step) ? t('setBy', { profile: st.profile }) : null;
}

/** “Gaming” and “Racing”. @param {string[]} names */
const quoted = (names) => listText(names.map((name) => t('quoted', { name })));

/** A preset's name on show: the card's defaults have one in every language. @param {string} name */
export const presetName = (name) => (name === 'Default' ? t('default') : name);

/**
 * What profiles do on this card now (`profile_presets` of `GET /api/gpu`).
 * @param {any} s
 * @returns {[string, string] | null}  Text and note kind.
 */
function profileText(s) {
  if (!isObj(s) || typeof s.profile !== 'string') return null;
  const said = { profile: s.profile, preset: presetName(s.name || s.preset), why: gpuSaid(String(s.error || '')).replace(/[.\s]+$/, '') };
  switch (s.state) {
    case 'applied': return [t('state.applied', said), ''];
    case 'changed': return [t('state.changed', said), ''];
    case 'waiting': return [t('state.waiting', said), ''];
    case 'skipped': return [t('state.skipped', said), 'warn'];
    case 'failed': return [t('state.failed', said), 'warn'];
    case 'restore_failed': return [t('state.restoreFailed', said), 'bad'];
    default: return null;
  }
}

/**
 * The presets row of card `id`.
 * @param {string} id
 * @param {{
 *   gpu: () => any,
 *   data: () => any,
 *   drafts: () => Record<string, number | null>,
 *   apply: (p: any, button: HTMLButtonElement) => Promise<void>,
 *   reset: (button: HTMLButtonElement) => Promise<void>,
 *   refresh: () => void,
 *   name: () => string,
 * }} hooks
 */
export function presetBar(id, hooks) {
  const list = h('div', { class: 'gpu-preset-list', role: 'group', 'aria-label': t('presets') });
  const saveBtn = btn(t('save'), () => save(saveBtn), { sm: true, icon: 'plus' });
  // MSI Afterburner's and GPU Tweak III's saved profiles (Windows only).
  const importBtn = importButton(id, { gpu: hooks.gpu, name: hooks.name, refresh: hooks.refresh, names: () => ownPresets().map((p) => String(p.name)) });
  const status = h('div', { class: 'gpu-presets-status', 'aria-live': 'polite' });
  // The running profile's preset for this card.
  const inProfile = h('div', { class: 'inline gpu-preset-profile' });
  // Why a card without anything to change has no presets.
  const off = h('p', { class: 'help', hidden: true }, t('noPresets'));
  // What presets are, and where imported ones come from: behind a "?" at the end of the row.
  const about = /** @type {import('../kit/help.js').CdHelp} */ (document.createElement('cd-help'));
  about.label = t('aboutPresets');
  about.text = importBtn ? [t('about'), t('fromOthers')] : t('about');
  const el = h('section', { class: 'gpu-presets', 'aria-label': t('presets') },
    list,
    h('div', { class: 'gpu-presets-row' }, saveBtn, importBtn, about),
    off,
    inProfile,
    status);
  let shown = '';

  const presetsOf = () => {
    const all = hooks.data()?.presets?.[id];
    return Array.isArray(all) ? all.filter((p) => isObj(p) && typeof p.id === 'string') : [];
  };
  const ownPresets = () => presetsOf().filter((p) => !p.builtin);

  /** Why `name` can't name a preset of this card; null when it can. */
  const nameProblem = (/** @type {string} */ name, /** @type {string | null} */ except) => {
    if (!name) return t('needName');
    if (name.length > MAX_NAME) return t('tooLong', { max: MAX_NAME });
    if (name.toLowerCase() === 'default') return t('isDefault');
    if (ownPresets().some((p) => p.id !== except && String(p.name).trim().toLowerCase() === name.toLowerCase())) return t('taken');
    return null;
  };
  const freeName = () => {
    const names = new Set(ownPresets().map((p) => String(p.name).toLowerCase()));
    let n = 1;
    while (names.has(t('newName', { i: n }).toLowerCase())) n++;
    return t('newName', { i: n });
  };

  function update(/** @type {any} */ g) {
    if (!g) return;
    const presets = presetsOf();
    const here = onThisPc();
    const any = settingsOf(g).some((k) => g[k]?.supported);
    const writable = settingsOf(g).some((k) => g[k]?.writable);
    const drafts = Object.keys(hooks.drafts()).length > 0;
    const state = hooks.data()?.profile_presets?.[id];
    const running = typeof store.profile?.active === 'string' ? store.profile.active : '';
    const key = JSON.stringify([presets, presets.map((p) => onCard(g, p)), here, any, writable, drafts, state, running]);
    // Greyed out, not gone, on a card with nothing to change.
    if (any) delete el.dataset.off; else el.dataset.off = '';
    off.hidden = any;
    list.hidden = !any;
    inProfile.hidden = !any || !running;
    if (key === shown) return;
    shown = key;
    keepFocus(el, () => {
      fill(list, ...presets.map((p) => row(g, p, { here, writable, drafts })));
      fill(inProfile, running ? profileChoice(presets, running, here) : null);
      saveBtn.disabled = !here || !any || presets.length > 20;
      saveBtn.title = !here ? t('onlyHere') : drafts ? t('saveSliders') : t('saveNow');
      if (importBtn) importBtn.disabled = !here || !any;
      const text = profileText(state);
      fill(status, text ? note(text[0], text[1], 'profiles') : null);
    });
  }

  /**
   * The preset the running profile applies to this card while it runs: the one
   * place to choose it (a profile's page shows it and links here).
   * @param {any[]} presets
   * @param {string} running  The running profile's name.
   * @param {boolean} here
   */
  function profileChoice(presets, running, here) {
    const value = presets.find((p) => Array.isArray(p.used_by) && p.used_by.includes(running))?.id || '';
    const sel = selectInput({
      options: [{ value: '', label: t('noPreset') }, ...presets.map((p) => ({ value: p.id, label: p.builtin ? t('defaultLong') : p.name }))],
      value, label: t('presetOf', { profile: running, name: hooks.name() }), settle: null,
      onChange: (v) => setProfilePreset(running, v, sel),
    });
    sel.disabled = !here;
    if (!here) sel.title = t('onlyHere');
    return [h('span', { class: 'help' }, t('whileRuns', { profile: running })), sel];
  }

  /**
   * Gives profile `name` preset `preset` for this card ('' for none): its other
   * cards and its fans stay as they are.
   * @param {string} name
   * @param {string} preset
   * @param {HTMLSelectElement} sel
   */
  async function setProfilePreset(name, preset, sel) {
    sel.disabled = true;
    try {
      const s = await api.get(`/api/profiles/${enc(name)}/settings`);
      const gpu = { ...(isObj(s?.gpu) ? s.gpu : {}) };
      if (preset) gpu[id] = preset; else delete gpu[id];
      await api.put(`/api/profiles/${enc(name)}/settings`, { gpu });
      const p = presetsOf().find((x) => x.id === preset);
      toast(preset ? t('profileSet', { profile: name, preset: p?.name || preset, name: hooks.name() }) : t('profileNone', { profile: name, name: hooks.name() }), { kind: 'ok' });
    } catch (e) {
      toast(t('profileFailed', { profile: name, error: e.message }), { kind: 'error' });
    }
    shown = '';
    hooks.refresh();
  }

  /**
   * One preset's line: the preset, its values, and the profiles that apply it.
   * @param {any} g
   * @param {any} p
   * @param {{ here: boolean, writable: boolean, drafts: boolean }} at
   */
  function row(g, p, at) {
    const users = Array.isArray(p.used_by) ? p.used_by.filter((/** @type {unknown} */ u) => typeof u === 'string') : [];
    const one = chip(g, p, at);
    const main = /** @type {HTMLButtonElement} */ (one.querySelector('.gpu-preset-main'));
    const el = h('div', { class: 'gpu-preset-row', dataset: { preset: p.id } },
      one,
      h('span', { class: 'gpu-preset-values' }, p.builtin ? t('defaults') : valuesText(g, p.values)),
      p.kept === false ? h('span', { class: 'help gpu-preset-users' }, t('notKept'))
        : users.length ? h('span', { class: 'help gpu-preset-users' }, t('usedBy', { n: users.length, names: quoted(users) })) : null);
    // Its right click: the same actions as its ⋯.
    setActions(el, { name: shownName(p), items: () => items(g, p, at, main) });
    return el;
  }

  /**
   * One preset: a click applies it; its menu renames, updates or deletes it.
   * @param {any} g
   * @param {any} p
   * @param {{ here: boolean, writable: boolean, drafts: boolean }} at
   */
  function chip(g, p, at) {
    const current = onCard(g, p);
    const users = Array.isArray(p.used_by) ? p.used_by.filter((u) => typeof u === 'string') : [];
    const problem = typeof p.problem === 'string' && p.problem ? gpuSaid(p.problem) : '';
    const why = !at.here ? t('onlyHere') : !at.writable ? t('cantChange') : problem ? t('doesntFit', { why: problem }) : '';
    const title = [
      p.builtin ? t('defaults') : valuesText(g, p.values),
      users.length ? t('appliedBy', { n: users.length, names: quoted(users) }) : '',
      why || (current ? t('hasNow') : p.builtin ? t('clickAsks') : t('click')),
    ].filter(Boolean).join('\n');
    const main = /** @type {HTMLButtonElement} */ (h('button', {
      type: 'button', class: 'gpu-preset-main', title, disabled: !!why, 'aria-pressed': current ? 'true' : 'false',
      dataset: { key: `preset:${p.id}` },
      onclick: () => (p.builtin ? hooks.reset(main) : hooks.apply(p, main)),
    }, h('span', { class: 'gpu-preset-name' }, shownName(p)), users.length ? icon('profiles', 'gpu-preset-used') : null));
    const more = p.builtin ? null : iconBtn('more', t('moreFor', { name: shownName(p) }), () => menu(more, g, p, at, main), { disabled: !at.here, class: 'gpu-preset-more' });
    if (more) more.setAttribute('aria-haspopup', 'menu');
    return h('div', { class: ['gpu-preset', current && 'on', problem && 'bad', p.builtin && 'builtin'] }, main, more);
  }

  /**
   * A preset's actions, for its ⋯ and its row's right click: apply it ("Default":
   * reset, asked first), update it, rename it, delete it (asked first). The same
   * reasons as its button's keep them from being chosen.
   * @param {any} g @param {any} p @param {{ here: boolean, writable: boolean, drafts: boolean }} at
   * @param {HTMLButtonElement} main  The preset's button, busy while it applies.
   * @returns {import('../kit/menu.js').MenuItem[]}
   */
  function items(g, p, at, main) {
    const head = { group: p.builtin ? t('defaults') : valuesText(g, p.values) || p.name };
    const apply = { label: p.builtin ? t('menu.reset') : t('menu.apply'), icon: p.builtin ? 'reset' : 'check', disabled: main.disabled,
      run: () => { if (p.builtin) hooks.reset(main); else hooks.apply(p, main); } };
    if (p.builtin) return [head, apply];
    return [
      head,
      apply,
      { label: at.drafts ? t('menu.updateSliders') : t('menu.updateCard'), icon: 'refresh', disabled: !at.here, run: () => { updateValues(p, at.drafts); } },
      { label: t('menu.rename'), icon: 'edit', disabled: !at.here, run: () => { rename(p); } },
      { separator: true },
      { label: t('menu.delete'), icon: 'trash', danger: true, disabled: !at.here, run: () => { remove(p); } },
    ];
  }

  /** The ⋯ menu: the preset's actions (items()), in the menu of this page. */
  function menu(/** @type {HTMLElement} */ anchor, /** @type {any} */ g, /** @type {any} */ p, /** @type {any} */ at, /** @type {HTMLButtonElement} */ main) {
    openMenu(anchor, items(g, p, at, main).filter((i) => !('separator' in i))
      .map((i) => ('label' in i ? { label: i.label, icon: i.icon, disabled: i.disabled, onSelect: i.run } : i)), { align: 'end' });
  }

  async function save(/** @type {HTMLButtonElement} */ button) {
    const g = hooks.gpu();
    if (!g) return;
    const draft = hooks.drafts();
    const fromSliders = Object.keys(draft).length > 0;
    const name = await promptDialog({
      title: t('newTitle', { name: hooks.name() }),
      label: t('name'),
      value: freeName(),
      confirm: t('savePreset'),
      help: fromSliders
        ? t('savesSliders')
        : t('savesNow'),
      validate: (v) => nameProblem(v, null),
    });
    if (!name) return;
    await busy(button, async () => {
      try {
        await api.post(`/api/gpu/${enc(id)}/presets`, fromSliders ? { name, values: sliderValues(g, draft) } : { name });
        toast(t('saved', { name }), { kind: 'ok' });
      } catch (e) {
        toast(t('saveFailed', { error: e.message }), { kind: 'error' });
      }
    }, t('saving'));
    hooks.refresh();
  }

  async function rename(/** @type {any} */ p) {
    const name = await promptDialog({ title: t('renameTitle', { name: p.name }), label: t('name'), value: p.name, confirm: t('rename'), validate: (v) => nameProblem(v, p.id) });
    if (!name || name === p.name) return;
    await change(p, { name }, t('renamed', { name }));
  }

  async function updateValues(/** @type {any} */ p, /** @type {boolean} */ fromSliders) {
    const g = hooks.gpu();
    if (!g) return;
    const users = Array.isArray(p.used_by) ? p.used_by : [];
    const ok = await confirmDialog({
      title: t('updateTitle', { name: p.name }),
      message: [fromSliders ? t('getsSliders', { name: p.name }) : t('getsNow', { name: p.name }), users.length ? t(fromSliders ? 'newOnceKept' : 'newFromNow', { n: users.length, names: quoted(users) }) : ''].filter(Boolean).join(' '),
      confirm: t('update'),
      danger: false,
    });
    if (!ok) return;
    await change(p, fromSliders ? { values: sliderValues(g, hooks.drafts()) } : { current: true }, t('updated', { name: p.name }));
  }

  async function change(/** @type {any} */ p, /** @type {object} */ body, /** @type {string} */ done) {
    try {
      await api.put(`/api/gpu/${enc(id)}/presets/${enc(p.id)}`, body);
      toast(done, { kind: 'ok' });
    } catch (e) {
      toast(t('presetSays', { name: p.name, error: e.message }), { kind: 'error' });
    }
    hooks.refresh();
  }

  async function remove(/** @type {any} */ p) {
    const users = Array.isArray(p.used_by) ? p.used_by : [];
    const ok = await confirmDialog({
      title: t('deleteTitle', { name: p.name }),
      message: [users.length ? t('deleteUsed', { n: users.length, names: quoted(users) }) : '', t('keepsValues')].filter(Boolean).join(' '),
      confirm: t('delete'),
    });
    if (!ok) return;
    try {
      await api.del(`/api/gpu/${enc(id)}/presets/${enc(p.id)}`);
      toast(t('deleted', { name: p.name }), { kind: 'ok' });
    } catch (e) {
      toast(t('deleteFailed', { name: p.name, error: e.message }), { kind: 'error' });
    }
    hooks.refresh();
  }

  return { el, update };
}
