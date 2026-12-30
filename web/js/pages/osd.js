// On-screen display page (`#/osd`): one window, no page scroll. Three columns in
// one frame:
//
// - the rail (pages/osd/rail.js): the layers in the overlay's order, one line
//   each with its switch; a group is a bracket holding its layers (a main group
//   also its sub-groups, brackets inside it); Add.
// - the preview (pages/osd/preview.js): the screen with every layer drawn by the
//   service as the overlay draws it, live; drag one to move it; "Layer" zooms to
//   the selected one so it reads, "Fit" shows the whole screen.
// - the inspector (pages/osd/inspector.js): the selected layer or group, its
//   sections scrolling on their own under jump links; with nothing selected,
//   what can be added.
//
// The head holds the frame rate (it opens its settings), "Display settings" (a
// side sheet, pages/osd/settings.js, with what is set once: text style, the key,
// the windows it shows over, the frame rate), the display's own switch and
// state, and "Show on screen". `#/osd/settings[/text-style|when|frame-rate]`
// opens the sheet there. Below 900 px the columns stack and the page scrolls.
// Every change is saved at once (`PUT /api/osd`); undo and redo (in the rail's
// head, Ctrl+Z and Ctrl+Y) bring the layers, the groups and the text style back.

import { debounce, isObj } from '../lib/util.js';
import { editHistory } from '../lib/edit-history.js';
import { messages } from '../lib/i18n.js';
import {
  BACKGROUNDS, changedKey, frameRateText, freeCorner, groupIdOf, groupItems, groupKey, groupLook, groupOf, groupRule, kindName, layerName, mainGroupOf,
  newGroup, newLayerId, osdStatusText, parentOf, programName, reorderGroup, subgroupsOf,
} from '../lib/osd.js';
import { knownGames, loadPrograms } from '../editors/program-picker.js';
import { api, apiMaybe, btn, busy, fill, h, PAGES, reportError, toast } from '../core.js';
import { confirmDialog, needsNewer, note, openMenu, pageHead, poll, saveStateText } from '../ui.js';
import { copyName, isTextField } from '../kit/menu.js';
import { createRail } from './osd/rail.js';
import { createPreview } from './osd/preview.js';
import { createInspector } from './osd/inspector.js';
import { createSettings, SETTINGS_PARTS } from './osd/settings.js';
import '../kit/switch.js';
import '../kit/help.js';

/** The words it shows, in one place for translations. */
const t = messages('osd.page', {
  title: 'On-screen display',
  loading: 'Loading…',
  cantLoad: 'Couldn’t load the on-screen display: {error}',
  thisPage: 'This on-screen display page',
  previewOnly: 'Preview only',
  previewOnlyTitle: 'The on-screen display shows on Windows; here the page draws only the preview.',
  fps: 'FPS',
  fpsLabel: 'Frame rate: {text}. Opens its settings',
  settings: 'Display settings',
  show: 'Show the on-screen display',
  showOnScreen: 'Show on screen',
  showOnScreenTitle: 'Shows every layer that is on for a few seconds, also while the display is off',
  onlyWindows: 'Only on Windows',
  shownAs: 'What {name} gets shows for {s} s',
  anyOther: 'any other program',
  shownAll: 'Every layer that is on shows for {s} s',
  edit: 'Edit',
  hide: 'Hide',
  showIt: 'Show',
  rename: 'Rename',
  takeOut: 'Take out of {name}',
  moveInto: 'Move into {name}',
  ungroup: 'Ungroup',
  remove: 'Remove…',
  group: 'Group',
  groupN: 'Group {n}',
  itsGroup: 'its group',
  into: '{what} (into {group})',
  metricsDetail: 'Frame rate, temperatures, any signal',
  nowPlayingDetail: 'The song or video playing (Spotify, YouTube Music in a browser…)',
  volumeDetail: 'The system volume, when it changes',
  notificationsDetail: 'Candela’s alerts, and messages Windows hides in games',
  groupDetail: 'Layers placed together, for some games or all',
  groupIn: 'Group in {group}',
  groupInDetail: 'Layers together inside {group}, with its spacing and look',
  removeLayer: 'Remove {name}?',
  removeLayerText: 'The layer and its items go; you can add a new one at any time.',
  removeGroup: 'Remove the group {name}?',
  removeGroupText: { one: 'Its layer stays, on its own where the group was.', other: 'Its {n} layers stay, each on its own where the group was.' },
  removeGroupEmpty: 'It has no layers.',
  removeGroupSubs: { one: 'Its group stays, on its own where this one was.', other: 'Its {n} groups stay, each on its own where this one was.' },
  removeSubText: 'Its layers stay in {name}.',
  removeOk: 'Remove',
  notSaved: 'Not saved',
});

PAGES.osd = {
  title: t('title'),
  // `#/osd` and `#/osd/settings[/<part>]`: one view; the second opens the settings sheet.
  key: () => 'osd',
  mount(/** @type {HTMLElement} */ root, /** @type {AbortSignal} */ signal, rest = []) {
    document.title = `${t('title')} – Candela`;
    return osdView(root, signal, rest);
  },
};

/** The defaults of a new layer, by kind. Those without a place of their own go to a free corner. */
const NEW_LAYER = {
  metrics: { name: 'Metrics', metrics: ['gpu_temp', 'cpu_temp'], show: 'always', seconds: 6 },
  now_playing: { name: 'Now playing', anchor: 'bottom_left', offset: [16, 64], metrics: [], show: 'on_change', seconds: 6 },
  volume: { name: 'Volume', anchor: 'bottom', offset: [0, 96], metrics: [], show: 'on_change', seconds: 2 },
  notifications: { name: 'Notifications', metrics: [], alerts: true, windows: 'none', show: 'always', seconds: 8 },
};
const ID_BASE = { metrics: 'layer', now_playing: 'now_playing', volume: 'volume', notifications: 'notifications' };

/**
 * @param {HTMLElement} root
 * @param {AbortSignal} signal
 * @param {string[]} rest
 */
export function osdView(root, signal, rest = []) {
  /** `GET /api/osd` as last read. */
  let data = null;
  let signals = null;
  let games = null;
  let built = false;
  /** Saves under way, and how many were started: a read from before a save doesn't undo it. */
  let saving = 0;
  let saveGen = 0;
  /** The layer being edited, by id, or the group, by `group:<id>`; '' none. */
  let selected = '';
  /** "Preview as": `undefined` every layer, else the program whose layers the preview shows. */
  let previewAs = undefined;

  /* ─── The head ─── */

  const saveState = h('span', { class: 'save-state osds-save', role: 'status' });
  const onlyChip = h('span', { class: 'chip-sm osds-only', title: t('previewOnlyTitle'), hidden: true }, t('previewOnly'));
  const fpsValue = h('span', { class: 'osds-fps-value' }, '–');
  const fpsChip = h('button', { type: 'button', class: 'osds-chip osds-fps', onclick: () => openSettings('frame-rate') },
    h('span', { class: 'dot' }), h('span', { class: 'osds-fps-name' }, t('fps')), fpsValue);
  const settingsBtn = btn(t('settings'), () => (sheet.isOpen ? sheet.close() : openSettings('')), { sm: true, icon: 'settings', class: 'osds-settings-btn' });
  settingsBtn.setAttribute('aria-expanded', 'false');
  // Named also where narrower windows show only its icon (css/pages/osd.css).
  settingsBtn.setAttribute('aria-label', t('settings'));
  const stateEl = h('span', { class: 'state osds-state' }, h('span', { class: 'dot' }), h('span', { class: 'osds-state-text' }, '…'));
  const master = /** @type {any} */ (document.createElement('cd-switch'));
  master.label = t('show');
  master.hideLabel = true;
  master.addEventListener('change', () => { save({ enabled: master.checked }); renderHead(); });
  const masterEl = h('span', { class: 'osds-master' }, stateEl, master);
  const previewBtn = btn(t('showOnScreen'), () => busy(previewBtn, async () => {
    try {
      const r = await api.post('/api/osd/preview', previewAs === undefined ? { seconds: 6 } : { seconds: 6, program: previewAs || '-' });
      const s = r?.seconds ?? 6;
      toast(previewAs !== undefined ? t('shownAs', { name: previewAs ? programName(previewAs, knownGames()) : t('anyOther'), s }) : t('shownAll', { s }), { kind: 'ok', timeout: 2400 });
      statusPoll.now();
    } catch (e) {
      reportError(e, t('showOnScreen'));
    }
  }), { sm: true, icon: 'play', title: t('showOnScreenTitle'), class: 'osds-show-btn' });
  previewBtn.setAttribute('aria-label', t('showOnScreen'));
  const head = pageHead(t('title'), '', [saveState, onlyChip, fpsChip, settingsBtn, masterEl, previewBtn]);

  const frame = h('div', { class: 'osds' }, h('p', { class: 'help osds-loading' }, t('loading')));
  const page = h('div', { class: 'osds-page' }, frame);
  root.append(head.el, page);

  /* ─── Undo and redo ─── */

  /** The layers, the groups and the text style after each change, with what was selected then. */
  const past = /** @type {ReturnType<typeof editHistory<string>>} */ (editHistory());
  const snapshot = () => JSON.stringify({ layers: layers(), groups: groups(), style: style() });
  /** The snapshot recorded last, to see a change made elsewhere (another window). */
  let recorded = '';
  /** Undo steps wait for the save under way, and for each other. */
  let turn = Promise.resolve();
  let lastSave = /** @type {Promise<unknown>} */ (Promise.resolve());

  /** Takes a step back or does it again. @param {'undo' | 'redo'} way */
  function step(way) {
    turn = turn.then(async () => {
      saveGroupSoon.flush();
      await lastSave;
      const from = settings();
      const to = signal.aborted ? null : past[way]();
      if (!to) return;
      recorded = to.state;
      if (!(await save(JSON.parse(to.state), undefined, { record: false })) || signal.aborted) return;
      // What came back or changed is selected, so it is in view.
      select([changedKey(from, settings()), selected, to.extra, layers()[0]?.id].find((k) => k && placed(k)) || '');
    });
    return turn;
  }

  /* ─── Data and saving ─── */

  const settings = () => (isObj(data?.settings) ? data.settings : {});
  const layers = () => (Array.isArray(settings().layers) ? settings().layers : []);
  const groups = () => (Array.isArray(settings().groups) ? settings().groups : []);
  const catalog = () => (Array.isArray(data?.metrics) ? data.metrics : []);
  const style = () => (isObj(settings().style) ? settings().style : {});
  /** The selected group (a main group or a sub-group), or `null`. */
  const group = () => { const id = groupIdOf(selected); return id === null ? null : groups().find((g) => g.id === id) || null; };
  /** The selected layer, or `null`. */
  const layer = () => (groupIdOf(selected) !== null || !selected ? null : layers().find((l) => l.id === selected) || null);
  /** What a key of the preview places: a free layer, or a group. */
  const placed = (key) => { const id = groupIdOf(key); return id === null ? layers().find((l) => l.id === key) || null : groups().find((g) => g.id === id) || null; };
  /** The preview's key of what holds the selection: the main group of a layer or a sub-group. */
  const selectedKey = () => {
    const l = layer();
    if (l) { const g = mainGroupOf(settings(), l); return g ? groupKey(g.id) : l.id; }
    const g = group();
    return g ? groupKey((parentOf(settings(), g) || g).id) : '';
  };
  const nameOf = (l) => layerName(l);

  /**
   * Saves part of the settings; the answer is the whole view. Shown at once (the
   * answer then puts it in the service's words). A refused value comes back with
   * the service's reason (`onError`), else in a toast. A change is recorded for
   * undo once it is saved; `step`: as a step of its own, however soon after another.
   */
  function save(patch, onError, { step: own = false, record = true } = {}) {
    const p = saveNow(patch, onError, { own, record });
    lastSave = p;
    return p;
  }
  async function saveNow(patch, onError, { own, record }) {
    data = { ...data, settings: { ...settings(), ...patch } };
    saving++;
    const gen = ++saveGen;
    saveStateText(saveState, 'saving');
    sync();
    preview.refreshPictures();
    try {
      const d = await api.put('/api/osd', patch);
      if (signal.aborted) return true;
      // A later save's answer is newer: this one's is not shown.
      if (gen === saveGen) {
        data = d;
        if (own) past.cut();
        const state = snapshot();
        if (record) past.record(state, selected);
        else if (state !== recorded) past.reset(state, selected);
        recorded = state;
        if (own) past.cut();
      }
      saveStateText(saveState, 'saved');
      sync();
      preview.refreshPictures();
      return true;
    } catch (e) {
      saveStateText(saveState, 'error');
      if (onError) onError(e.message); else reportError(e, t('notSaved'));
      try { data = await api.get('/api/osd'); } catch { /* keep what is shown */ }
      noteElsewhere();
      sync({ force: true });
      return false;
    } finally { saving--; }
  }
  /** What was read isn't what was saved last here: changed elsewhere, so there is nothing of it to take back. */
  function noteElsewhere() {
    const state = snapshot();
    if (state === recorded) return;
    recorded = state;
    past.reset(state, selected);
  }
  /** Saves the layers with the selected one changed by `change`. */
  function saveLayer(change, opts) {
    const cur = layer();
    if (!cur) return undefined;
    return save({ layers: layers().map((l) => (l.id === cur.id ? change(structuredClone(l)) || l : l)) }, undefined, opts);
  }
  /** Saves the groups with the selected one (or `id`) changed by `change`. */
  function saveGroup(change, id = group()?.id) {
    if (!id) return undefined;
    return save({ groups: groups().map((g) => (g.id === id ? change(structuredClone(g)) || g : g)) });
  }
  const saveGroupSoon = debounce((change, id) => saveGroup(change, id), 350);
  /** Saves where a key of the preview sits. */
  function savePlace(key, anchor, offset, soon = false) {
    const id = groupIdOf(key);
    const change = (x) => { x.anchor = anchor; x.offset = offset; return x; };
    if (id !== null) {
      if (soon) {
        // Shown at once, saved once the keys rest.
        data = { ...data, settings: { ...settings(), groups: groups().map((g) => (g.id === id ? change(structuredClone(g)) : g)) } };
        sync();
        saveGroupSoon(change, id);
      } else saveGroup(change, id);
    } else save({ layers: layers().map((l) => (l.id === key ? change(structuredClone(l)) : l)) });
  }
  const setLayerOn = (id, on) => save({ layers: layers().map((x) => (x.id === id ? { ...x, enabled: on } : x)) });
  const setGroupOn = (id, on) => save({ groups: groups().map((x) => (x.id === id ? { ...x, enabled: on } : x)) });

  /* ─── Layers and groups ─── */

  /** The group a new layer goes into: the selected one, or the selected layer's. */
  const intoNow = () => group()?.id || layer()?.group || '';
  /** The main group a new group goes into, by what `into` is: a main group, or a sub-group's. */
  const mainOf = (into) => { const g = groups().find((x) => x.id === into); return g ? parentOf(settings(), g) || g : null; };

  /** What can be added, with a group's name when a layer would go into it. */
  function addChoices(into = intoNow()) {
    const max = data?.limits?.layers ?? 16;
    const maxGroups = data?.limits?.groups ?? 16;
    const full = layers().length >= max;
    const gName = into ? (groups().find((g) => g.id === into)?.name || t('itsGroup')) : '';
    const what = (k) => (into ? t('into', { what: kindName(k), group: gName }) : kindName(k));
    const main = into ? mainOf(into) : null;
    const groupsFull = groups().length >= maxGroups;
    return [
      { kind: 'metrics', label: what('metrics'), detail: t('metricsDetail'), icon: 'osd', disabled: full, into },
      { kind: 'now_playing', label: what('now_playing'), detail: t('nowPlayingDetail'), icon: 'music', disabled: full, into },
      { kind: 'volume', label: what('volume'), detail: t('volumeDetail'), icon: 'volume', disabled: full, into },
      { kind: 'notifications', label: what('notifications'), detail: t('notificationsDetail'), icon: 'bell', disabled: full, into },
      ...(main ? [{ kind: 'group', label: t('groupIn', { group: main.name || t('group') }), detail: t('groupInDetail', { group: main.name || t('group') }), icon: 'folder', disabled: groupsFull, into: main.id }] : []),
      { kind: 'group', label: t('group'), detail: t('groupDetail'), icon: 'folder', disabled: groupsFull, into: '' },
    ];
  }

  function addMenu(anchor, into = intoNow()) {
    openMenu(anchor, addChoices(into).map((c) => ({
      label: c.label, detail: c.detail, icon: c.icon, disabled: c.disabled,
      onSelect: () => (c.kind === 'group' ? addGroup('', c.into) : addLayer(c.kind, c.into)),
    })), { align: 'start' });
  }

  /**
   * Where in `list` a layer of group `gid` goes last: after the last layer it
   * holds (a main group: its sub-groups' too); an empty sub-group's first after
   * its main group's last. -1: none there.
   */
  function endOf(list, gid) {
    const g = groups().find((x) => x.id === gid);
    if (!g) return -1;
    const ids = new Set([g.id, ...subgroupsOf(settings(), g).map((x) => x.id)]);
    let last = -1;
    list.forEach((l, i) => { if (l.group && ids.has(l.group)) last = i; });
    const p = parentOf(settings(), g);
    return last < 0 && p ? endOf(list, p.id) : last;
  }
  /** `list` with `items` put in after group `gid`'s last layer (at the end without one). */
  const putAfter = (list, gid, items) => { const at = endOf(list, gid); return at >= 0 ? [...list.slice(0, at + 1), ...items, ...list.slice(at + 1)] : [...list, ...items]; };

  /** Whether a background draws something: a plate or a border. */
  const drawn = (b) => !!b && (!!b.plate || (b.border_width ?? 0) > 0);
  /**
   * The groups, after something with background `bg` goes into group `gid`:
   * where the group whose background `gid` uses has none, it takes `bg` (a
   * plate per item, so what is in it already looks as it did).
   */
  function adopting(gid, bg, list = groups()) {
    const g = list.find((x) => x.id === gid);
    if (!g || !drawn(bg)) return list;
    const p = g.parent && g.background_from !== 'own' ? list.find((x) => x.id === g.parent) : null;
    const owner = p || g;
    if (drawn(owner.background)) return list;
    return list.map((x) => (x.id === owner.id ? { ...x, background: { ...bg }, plates: 'each' } : x));
  }

  function addLayer(kind, into = intoNow()) {
    const list = layers();
    const id = newLayerId(list, ID_BASE[kind] || 'layer');
    const l = {
      id, kind, enabled: true, monitor: 'foreground', scale: 1, opacity: 1, background: { ...BACKGROUNDS.plate }, cover: true,
      group: into, when: 'group', programs: [], ...freeCorner(settings()), ...NEW_LAYER[kind], name: kindName(kind),
      // In a group: the group's background.
      background_from: into ? 'group' : 'own',
    };
    const gs = into ? adopting(into, l.background) : groups();
    save({ ...(gs !== groups() ? { groups: gs } : {}), layers: into ? putAfter(list, into, [l]) : [...list, l] });
    select(id);
  }

  /**
   * A new group: in main group `parent` ('' a main group of its own); with
   * `withLayer`, around that layer, where it was (it stays selected): in the
   * layer's main group when it is in one.
   */
  function addGroup(withLayer = '', parent = '') {
    const id = newLayerId(groups(), 'group');
    const l = withLayer ? layers().find((x) => x.id === withLayer) : null;
    const into = l ? mainGroupOf(settings(), l)?.id || '' : parent;
    const g = newGroup(id, t('groupN', { n: groups().length + 1 }), into);
    if (!into) Object.assign(g, l ? { anchor: l.anchor, offset: l.offset, monitor: l.monitor } : freeCorner(settings()));
    if (l) {
      save({ groups: [...groups(), g], layers: layers().map((x) => (x.id === l.id ? { ...x, group: id, background_from: 'group' } : x)) });
      inspector.render({ force: true });
      return;
    }
    save({ groups: [...(into ? adopting(into, g.background) : groups()), g] });
    select(groupKey(id));
  }

  /**
   * Puts a layer into a group (at its end), or ('') takes it out: out of a
   * sub-group into its main group (where it is), else on its own where its
   * main group is (`alone`: on its own in any case).
   */
  function moveToGroup(id, gid, { alone = false } = {}) {
    const all = layers();
    const l = all.find((x) => x.id === id);
    if (!l || (l.group || '') === gid) return;
    const up = !gid && !alone ? parentOf(settings(), groupOf(settings(), l)) : null;
    if (up) {
      save({ layers: all.map((x) => (x.id === id ? { ...x, group: up.id } : x)) });
    } else if (!gid) {
      const g = mainGroupOf(settings(), l);
      save({ layers: all.map((x) => (x.id === id ? { ...x, group: '', ...(g ? { anchor: g.anchor, offset: g.offset, monitor: g.monitor } : {}) } : x)) });
    } else {
      // Into a group: it takes the group's background (its own is kept for "Own").
      const moving = { ...l, group: gid, background_from: 'group' };
      const own = l.background_from === 'group' && groupOf(settings(), l) ? groupLook(settings(), groupOf(settings(), l)).background : l.background;
      const gs = adopting(gid, own);
      save({ ...(gs !== groups() ? { groups: gs } : {}), layers: putAfter(all.filter((x) => x.id !== id), gid, [moving]) });
    }
    inspector.render({ force: true });
  }

  /**
   * A sub-group as a main group of its own, looking and placed as it did in
   * main group `p` (at its place, with what it took from it).
   */
  function standalone(g, p) {
    const look = groupLook(settings(), g);
    const rule = groupRule(settings(), g);
    const clamp = (v, lo, hi) => Math.round(Math.min(hi, Math.max(lo, v)) * 100) / 100;
    return {
      ...g, parent: '', anchor: p.anchor, offset: p.offset, monitor: p.monitor,
      scale: clamp((p.scale ?? 1) * (g.scale ?? 1), 0.5, 3), opacity: clamp((p.opacity ?? 1) * (g.opacity ?? 1), 0.2, 1),
      direction: look.direction, gap: look.gap, align: look.align, background: look.background, plates: look.shared ? 'shared' : 'each',
      when: rule.when, programs: rule.programs,
    };
  }

  /**
   * Puts a group into main group `pid` (at its end; it then follows its
   * spacing, look and programs), or ('') takes a sub-group out, on its own
   * where its main group is. A group holding groups stays a main group.
   */
  function moveGroupTo(gid, pid) {
    const g = groups().find((x) => x.id === gid);
    if (!g || (g.parent || '') === pid || gid === pid) return;
    if (pid) {
      const target = groups().find((x) => x.id === pid);
      if (!target || parentOf(settings(), target) || subgroupsOf(settings(), g).length) return;
      const next = { ...g, parent: pid, arrange_from: 'group', background_from: 'group', when: !g.when || g.when === 'always' ? 'group' : g.when };
      const mine = layers().filter((l) => l.group === gid);
      const rest = layers().filter((l) => l.group !== gid);
      // Its layers after the main group's last (endOf reads the groups as they are now: `pid` is a main group).
      const was = groupLook(settings(), g).background;
      save({ groups: adopting(pid, was).map((x) => (x.id === gid ? next : x)), layers: putAfter(rest, pid, mine) });
    } else {
      const p = parentOf(settings(), g);
      if (!p) return;
      save({ groups: groups().map((x) => (x.id === gid ? standalone(g, p) : x)) });
    }
    inspector.render({ force: true });
  }

  /** Moves an item (a layer's id or a sub-group's key) of group `gid` one place earlier (-1) or later (1) in it. */
  function moveInGroup(gid, key, d) {
    const g = groups().find((x) => x.id === gid);
    if (!g) return;
    const order = groupItems(settings(), g).map((it) => (it.kind === 'layer' ? it.item.id : groupKey(it.item.id)));
    const i = order.indexOf(key);
    const j = i + d;
    if (i < 0 || j < 0 || j >= order.length) return;
    [order[i], order[j]] = [order[j], order[i]];
    save({ layers: reorderGroup(settings(), gid, order) });
  }

  /** Removes a layer, once the user agrees. */
  async function removeLayer(l) {
    if (!(await confirmDialog({ title: t('removeLayer', { name: nameOf(l) }), message: t('removeLayerText'), confirm: t('removeOk') }))) return;
    const rest = layers().filter((x) => x.id !== l.id);
    save({ layers: rest });
    select(rest[0]?.id || '');
  }

  /**
   * Takes a group away. A sub-group's layers stay in its main group, where it
   * was; a main group's own layers stay, each on its own where the group was,
   * and its sub-groups become main groups there, looking as they did.
   */
  function ungroup(g) {
    const p = parentOf(settings(), g);
    if (p) {
      const inIt = layers().filter((l) => l.group === g.id);
      save({ groups: groups().filter((x) => x.id !== g.id), layers: layers().map((l) => (l.group === g.id ? { ...l, group: p.id } : l)) });
      select(inIt[0]?.id || groupKey(p.id));
      return;
    }
    const subs = subgroupsOf(settings(), g);
    const inIt = layers().filter((l) => l.group === g.id);
    save({
      groups: groups().filter((x) => x.id !== g.id).map((x) => (subs.some((s) => s.id === x.id) ? standalone(x, g) : x)),
      layers: layers().map((l) => (l.group === g.id ? { ...l, group: '', anchor: g.anchor, offset: g.offset, monitor: g.monitor } : l)),
    });
    select(inIt[0]?.id || (subs[0] ? groupKey(subs[0].id) : layers()[0]?.id || ''));
  }

  /** Removes a group, once the user agrees. */
  async function removeGroup(g) {
    const p = parentOf(settings(), g);
    const n = layers().filter((l) => l.group === g.id).length;
    const subs = subgroupsOf(settings(), g).length;
    const message = p
      ? (n ? t('removeSubText', { name: p.name || t('group') }) : t('removeGroupEmpty'))
      : [n ? t('removeGroupText', { n }) : (subs ? '' : t('removeGroupEmpty')), subs ? t('removeGroupSubs', { n: subs }) : ''].filter(Boolean).join(' ');
    const ok = await confirmDialog({ title: t('removeGroup', { name: g.name || t('group') }), message, confirm: t('removeOk') });
    if (ok) ungroup(g);
  }

  /** The context menu of a layer or group (the rail's rows and the preview's layers). */
  function menuOf(key) {
    const gid = groupIdOf(key);
    const thing = () => (gid === null ? layers().find((l) => l.id === key) : groups().find((g) => g.id === gid));
    const now = thing();
    const name = now ? (gid === null ? nameOf(now) : now.name || t('group')) : key;
    return {
      name,
      items: () => {
        const x = thing();
        if (!x) return [];
        const on = gid === null ? !!x.enabled : x.enabled !== false;
        const g = gid === null ? groupOf(settings(), x) : null;
        const label = gid === null ? nameOf(x) : x.name || t('group');
        // A group: out of its main group, or into another main group (one without groups in it).
        const parent = gid === null ? null : parentOf(settings(), x);
        const intoGroups = gid === null || parent || subgroupsOf(settings(), x).length ? [] : groups().filter((m) => m.id !== x.id && !parentOf(settings(), m));
        return [
          { label: t('edit'), icon: 'edit', run: () => select(key) },
          { label: on ? t('hide') : t('showIt'), icon: on ? 'off' : 'osd', run: () => (gid === null ? setLayerOn(x.id, !on) : setGroupOn(x.id, !on)) },
          { label: t('rename'), icon: 'edit', run: () => { select(key, { zoom: false }); inspector.focusName(); } },
          copyName(label),
          ...(g ? [{ label: t('takeOut', { name: g.name || t('group') }), icon: 'detach', run: () => moveToGroup(x.id, '') }] : []),
          ...(parent ? [{ label: t('takeOut', { name: parent.name || t('group') }), icon: 'detach', run: () => moveGroupTo(x.id, '') }] : []),
          ...intoGroups.map((m) => ({ label: t('moveInto', { name: m.name || t('group') }), icon: 'folder', run: () => moveGroupTo(x.id, m.id) })),
          { separator: true },
          gid === null
            ? { label: t('remove'), icon: 'trash', danger: true, run: () => removeLayer(x) }
            : { label: t('ungroup'), icon: 'unlink', run: () => ungroup(x) },
        ];
      },
    };
  }

  /* ─── The selection ─── */

  function select(id, { zoom = true } = {}) {
    // A name being typed (an undo can land meanwhile): drawing the inspector anew would save it as
    // it stands. It stays for the same layer, and the rest is drawn once it is left; for another,
    // it is left first, so it is saved to the layer it was typed for.
    const a = document.activeElement;
    const typing = a instanceof HTMLElement && inspector.el.contains(a) && isTextField(a) ? a : null;
    const same = id === selected;
    if (typing && !same) typing.blur();
    selected = id;
    rail.render();
    inspector.render({ force: !(typing && same) });
    preview.chose(selectedKey(), { zoom });
    preview.renderStage();
    preview.refreshPictures();
  }

  /* ─── The parts ─── */

  const ctx = {
    signal,
    data: () => data, settings, layers, groups, catalog, style,
    selected: () => selected, layer, group, placed, selectedKey,
    signals: () => signals, games: () => games, refreshSignals,
    previewAs: () => previewAs, setPreviewAs: (v) => { previewAs = v; },
    save, saveLayer, saveGroup, savePlace, nudgePlace: (key, offset) => { const p = placed(key); if (p) savePlace(key, p.anchor, offset, true); },
    setLayerOn, setGroupOn, addChoices, addMenu, addLayer, addGroup, moveToGroup, moveGroupTo, moveInGroup, removeLayer, removeGroup,
    select, menuOf,
    edits: () => saveGen, undo: () => step('undo'), redo: () => step('redo'), canUndo: () => past.canUndo, canRedo: () => past.canRedo,
  };
  const rail = createRail(ctx);
  const preview = createPreview(ctx);
  const inspector = createInspector(ctx);
  const sheet = createSettings({
    data: () => data, settings, layers, save, signal,
    opened: (open) => {
      frame.classList.toggle('sheet-open', open);
      settingsBtn.setAttribute('aria-expanded', String(open));
      if (!open) frame.style.removeProperty('--osd-sheet-w');
      // The address says it, so a reload or a link comes back to it.
      const want = open ? `#/osd/settings${shownPart ? `/${shownPart}` : ''}` : '#/osd';
      if (location.hash.startsWith('#/osd') && location.hash !== want) history.replaceState(history.state, '', want);
    },
    resized: () => measureSheet(),
  });
  /** The part of the settings the address names. */
  let shownPart = '';
  function openSettings(part) {
    shownPart = SETTINGS_PARTS.includes(part) ? part : '';
    sheet.open(shownPart);
    if (sheet.isOpen) measureSheet();
  }
  /** The sheet's width, which the frame leaves free (css/pages/osd.css), so the preview stays in view. */
  function measureSheet() {
    const w = sheet.sheet.dialog?.getBoundingClientRect().width || 0;
    if (w > 0) frame.style.setProperty('--osd-sheet-w', `${Math.round(w)}px`);
  }
  page.append(sheet.sheet);

  /* ─── Keeping the page in step ─── */

  function renderHead() {
    const s = settings();
    const st = osdStatusText(data?.status, s);
    stateEl.className = `state osds-state ${st.kind}`;
    const text = stateEl.querySelector('.osds-state-text');
    if (text && text.textContent !== st.text) { text.textContent = st.text; stateEl.title = st.text; }
    if (document.activeElement !== master) master.checked = !!s.enabled;
    const here = data?.supported !== false;
    onlyChip.hidden = here;
    fpsChip.hidden = !here;
    previewBtn.disabled = !here;
    previewBtn.title = here ? t('showOnScreenTitle') : t('onlyWindows');
    const fr = data?.frame_rate;
    const line = frameRateText(fr);
    const fps = typeof fr?.fps === 'number' && Number.isFinite(fr.fps) ? String(Math.round(fr.fps)) : '–';
    if (fpsValue.textContent !== fps) fpsValue.textContent = fps;
    fpsChip.className = `osds-chip osds-fps ${line.kind}`;
    const label = t('fpsLabel', { text: line.text });
    if (fpsChip.getAttribute('aria-label') !== label) { fpsChip.setAttribute('aria-label', label); fpsChip.title = line.text; }
  }

  /** Shows the saved settings in every part the user isn't editing. */
  function sync({ force = false } = {}) {
    if (!built) return;
    // Removed elsewhere (another window saved): nothing is selected.
    if (selected && !layer() && !group()) selected = '';
    rail.render();
    preview.renderPreviewAs();
    preview.renderStage();
    inspector.render({ force });
    inspector.syncPlace();
    renderHead();
    sheet.update();
  }

  /** Where the frame starts, so it reaches the window's bottom (css/pages/osd.css). */
  const measure = () => page.style.setProperty('--osd-top', `${Math.round(frame.getBoundingClientRect().top + window.scrollY)}px`);

  function build() {
    built = true;
    fill(frame, rail.el, preview.el, inspector.el);
    selected = layers()[0]?.id || (groups()[0] ? groupKey(groups()[0].id) : '');
    measure();
    sync({ force: true });
    preview.start();
    route(rest);
  }

  async function refresh() {
    const gen = saveGen;
    let d;
    try { d = await apiMaybe('/api/osd'); } catch (e) {
      if (!data) fill(frame, note(t('cantLoad', { error: e.message }), 'bad'));
      return;
    }
    if (signal.aborted) return;
    if (d === null || !Array.isArray(d?.settings?.layers)) { fill(frame, needsNewer(t('thisPage'))); return; }
    // A save started meanwhile: its answer is newer than this.
    if (saving || gen !== saveGen) return;
    data = d;
    noteElsewhere();
    if (!built) build(); else sync();
  }

  async function refreshSignals() {
    try {
      [signals, games] = await Promise.all([api.get('/api/signals'), games ? Promise.resolve(games) : api.get('/api/games').catch(() => null)]);
    } catch { /* tried again soon */ }
  }

  /** `#/osd/settings[/<part>]` opens the settings there; `#/osd` closes them. */
  function route(r) {
    if (!built) return;
    if (r[0] === 'settings') openSettings(r[1] || '');
    else if (sheet.isOpen) sheet.close();
  }

  // A pointer held down (a slider dragged) makes one step.
  page.addEventListener('pointerdown', () => past.hold(true), { signal });
  for (const up of ['pointerup', 'pointercancel']) document.addEventListener(up, () => past.hold(false), { signal });
  // Outside fields that take typing, where Ctrl+Z is the field's own.
  document.addEventListener('keydown', (e) => {
    if (!built || !(e.ctrlKey || e.metaKey) || e.altKey || isTextField(e.target) || document.querySelector('dialog[open]:not(.osds-page *), .pop')) return;
    const k = e.key.toLowerCase();
    if (k !== 'z' && k !== 'y') return;
    e.preventDefault();
    step(k === 'y' || e.shiftKey ? 'redo' : 'undo');
  }, { signal });

  const ro = new ResizeObserver(() => { measure(); if (sheet.isOpen) measureSheet(); });
  ro.observe(page);
  window.addEventListener('resize', () => { measure(); if (sheet.isOpen) measureSheet(); }, { signal });
  signal.addEventListener('abort', () => { ro.disconnect(); sheet.close(); });

  // The games' names and icons for the chips and lists (this PC only; elsewhere the file names show).
  loadPrograms().then(() => { if (!signal.aborted && built) { rail.render(); preview.renderPreviewAs(); inspector.render(); sheet.update(); } });
  // Once a second, so a preview's seconds, the frame rate and the window in front read right.
  const statusPoll = poll(refresh, 1000, signal);
  poll(() => preview.refreshPictures(), 1000, signal);
  poll(refreshSignals, 2000, signal);

  return {
    update: (/** @type {string[]} */ r) => route(r || []),
  };
}
