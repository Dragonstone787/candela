// Device groups: the memory sticks as one, at `#/devices/group:memory`, in the
// frame of a device (devices.js): the same header, its actions acting on every
// stick (groupState, groupBrightness, setGroupEnabled, groupHandBack,
// groupTakeBack), and tabs as a device's: Lighting with the same modes (the
// sticks share one set of layers as "This device only"), and LED layout with
// the sticks, their slots and where they sit on the layout. Each stick's own
// page has its settings, its About and effects of its own.

import { clone, enc, isObj } from '../../lib/util.js';
import { messages } from '../../lib/i18n.js';
import { handBackOf } from '../../lib/devices.js';
import { api, deviceHref, emit, fill, h, loadDevices, loadLayout, on, reportError, storage, store, toast } from '../../core.js';
import { emptyState, needsNewer, note, segmented } from '../../ui.js';
import { deviceLedCount, findDevice, followOwnEffects, GROUP_KIND, GROUP_NAME, patchDevice } from '../../data.js';
import { devicePlate, invalidateDrawing } from '../../drawings.js';
import { sceneEditor } from '../../editors/layers.js';
import { memorySlots } from '../../editors/memory-slots.js';
import { refreshStatus } from '../../shell.js';
import { isLit, MODE_TEXT, needsAttention, stateOf } from './model.js';
import { handBack, takeBack } from './handback.js';
import { dvCard, layersCard, layoutLine, modeLabel } from './tabs.js';

const t = messages('devices.group', {
  sticks: { one: '{n} stick', other: '{n} sticks' },
  leds: { one: '{n} LED', other: '{n} LEDs' },
  turnedOff: 'Turned off',
  turnedOffWhy: 'Candela sends the sticks nothing.',
  handedBack: 'Handed back',
  attention: 'Needs attention',
  attentionWhy: '{name}: {state}',
  partlyOff: 'Partly off',
  partlyOffWhy: 'Some sticks are turned off.',
  running: 'Running',
  brightFailed: 'Couldn\'t change the brightness of {name}',
  turnedOn: '{name} turned on',
  turnedOffToast: '{name} turned off',
  turnOnFailed: 'Couldn\'t turn on {name}',
  turnOffFailed: 'Couldn\'t turn off {name}',
  'help.linked': 'Each stick shows its part of the linked lighting, where it sits under Lighting › Arrange.',
  'help.own': 'One set of layers across all the sticks, as they sit under Lighting › Arrange: a wave crosses them, a gauge fills them like one meter. A stick with effects of its own keeps them.',
  'help.off': 'Every stick is dark (unless it has effects of its own): Candela sends them black. Pick another mode to light them again.',
  mode: 'Mode',
  lightingFor: 'Lighting for {name}',
  liveColours: '{name}, live colours',
  noSticks: 'No sticks connected',
  noSticksText: 'Memory sticks appear here once Candela drives them (RAM lighting needs PawnIO and administrator rights).',
  sharedEffects: 'Shared effects for the memory sticks',
  loadFailed: 'Couldn\'t load the lighting: {why}',
  layers: 'Layers',
  linkedHelp: 'The linked lighting runs on the canvas; the sticks show the part of it where they sit.',
  editLinked: 'Edit the linked lighting',
  rainbow: 'Rainbow wave',
  modeSet: '{name}: {mode}',
  modeFailed: 'Couldn\'t change the lighting of {name}',
  sticksCard: 'Sticks',
  sticksHelp: 'Each stick’s own page has its settings, its About and effects of its own.',
  ownPage: '{name}: its own page',
});

/** The groups the service knows (`GET /api/groups`); null on an older service. */
export async function loadGroups() {
  try {
    store.groups = await api.get('/api/groups');
  } catch (e) {
    if (e.status === 404 || e.missing) store.groups = null;
    else throw e;
  }
  emit('groups');
  return store.groups;
}
/** @param {string} gid */
export const groupInfo = (gid) => (Array.isArray(store.groups) ? store.groups.find((g) => g.id === gid) : null);
/** The connected members of a group, in device order. @param {string} gid */
export const groupMembersOf = (gid) => (store.devices || []).filter((d) => d.info?.kind === GROUP_KIND[gid]);
/** "2 sticks · Corsair · 22 LEDs" @param {string} gid */
export function groupFacts(gid) {
  const members = groupMembersOf(gid);
  const vendors = [...new Set(members.map((d) => d.info?.vendor).filter(Boolean))];
  const leds = members.reduce((sum, d) => sum + deviceLedCount(d), 0);
  return [t('sticks', { n: members.length }), vendors.join(', '), t('leds', { n: leds })].filter(Boolean).join(' · ');
}

/** The group's tabs, in the order of a device's (model.js TABS). */
export const GROUP_TABS = /** @type {const} */ (['lighting', 'layout']);

/** Its state in one badge: turned off, handed back or needing a look when any stick is, else running. @param {string} gid */
export function groupState(gid) {
  const members = groupMembersOf(gid);
  if (!members.length || members.every((d) => !d.enabled)) return { label: t('turnedOff'), tone: '', why: t('turnedOffWhy') };
  const handed = members.find((d) => d.enabled && handBackOf(d));
  if (handed) return { label: t('handedBack'), tone: '', why: stateOf(handed).why };
  const bad = members.find((d) => needsAttention(d));
  if (bad) return { label: t('attention'), tone: 'warn', why: t('attentionWhy', { name: bad.name, state: stateOf(bad).label }) };
  if (members.some((d) => !d.enabled)) return { label: t('partlyOff'), tone: '', why: t('partlyOffWhy') };
  const held = members.find((d) => d.held);
  if (held) return { label: stateOf(held).label, tone: '', why: stateOf(held).why };
  return { label: t('running'), tone: 'ok', why: '' };
}

/** Every stick's own brightness at once; false when a stick didn't take it. @param {string} gid @param {number} v */
export async function groupBrightness(gid, v) {
  let ok = true;
  for (const d of groupMembersOf(gid).filter(isLit)) {
    const cal = { brightness: v, balance: Array.isArray(d.calibration?.balance) ? d.calibration.balance : [1, 1, 1] };
    try {
      await patchDevice(d.id, { calibration: cal });
      d.calibration = cal;
    } catch (e) { ok = false; reportError(e, t('brightFailed', { name: d.name })); }
  }
  return ok;
}

/** Turns every stick on or off. @param {string} gid @param {boolean} v */
export async function setGroupEnabled(gid, v) {
  const name = GROUP_NAME[gid];
  try {
    for (const d of groupMembersOf(gid)) {
      if (!!d.enabled === v) continue;
      await patchDevice(d.id, { enabled: v });
      d.enabled = v;
    }
    toast(v ? t('turnedOn', { name }) : t('turnedOffToast', { name }), { kind: 'ok' });
  } catch (e) { reportError(e, v ? t('turnOnFailed', { name }) : t('turnOffFailed', { name })); }
  loadLayout(true).catch(() => {});
  refreshStatus();
  await loadDevices(true).catch(() => {});
}

/**
 * Hands every stick back: one after the other, each asked as a device is (what
 * goes with one may take the others along); a stick kept stops it.
 * @param {string} gid @param {(on: boolean) => void} busy
 */
export async function groupHandBack(gid, busy) {
  for (const m of groupMembersOf(gid)) {
    const d = findDevice(m.id);
    if (!d?.enabled || handBackOf(d)) continue;
    await handBack({ kind: 'device', id: d.id, name: d.name }, busy);
    const now = findDevice(m.id);
    if (now?.enabled && !handBackOf(now)) return;
  }
}

/** Takes every stick back, and turns on those turned off. @param {string} gid @param {(on: boolean) => void} busy */
export async function groupTakeBack(gid, busy) {
  for (const m of groupMembersOf(gid)) {
    const d = findDevice(m.id);
    if (d?.enabled && handBackOf(d)) await takeBack({ kind: 'device', id: d.id, name: d.name }, busy);
  }
  if (groupMembersOf(gid).some((d) => !d.enabled)) await setGroupEnabled(gid, true);
}

/** The group's mode, in a device's words: linked, its own layers (shared by the sticks) or off. @param {any} scene */
const groupMode = (scene) => (!scene ? 'linked' : !scene.off && Array.isArray(scene.layers) && scene.layers.length ? 'own' : 'off');
/** Where the page keeps the sticks' shared layers while they are linked, for "This device only" again, as a device's page does. @param {string} gid */
const stashKey = (gid) => `devscene.${store.profile.active || ''}.group:${gid}`;
const GROUP_MODE_ICON = /** @type {Record<string, string>} */ ({ linked: 'link', own: 'layers', off: 'off' });
/** @param {string} mode */
const groupHelp = (mode) => (mode === 'linked' ? t('help.linked') : mode === 'own' ? t('help.own') : mode === 'off' ? t('help.off') : '');

/**
 * The group's Lighting tab, as a device's: the card "Mode" (Linked, This
 * device only, Lights off; one line; the sticks' live colours), then "Layers".
 * @param {HTMLElement} root @param {AbortSignal} signal @param {string} gid
 */
export function groupLightingTab(root, signal, gid) {
  const name = GROUP_NAME[gid];
  const sceneUrl = `/api/groups/${enc(gid)}/scene`;
  /** The tag of the group's own effects as last read or set here (editors/layers.js has it while they are edited). @type {string | null} */
  let tag = null;
  const tagged = { onTag: (/** @type {string | null} */ now) => { tag = now; } };
  const modeSlot = h('div', { class: 'mode-row' });
  const helpEl = h('p', { class: 'mode-help' });
  const errBox = h('div');
  const previewCol = h('div', { class: 'plate-wrap dv-preview group-preview' });
  const grid = h('div', { class: 'dv-light-grid' });
  root.append(dvCard(t('mode'), { actions: modeSlot, part: 'lighting-main', cls: 'dv-light-main' }, helpEl, errBox, previewCol), grid);
  let scene = null;
  let mode = null;
  let editor = null;
  let edCtrl = null;
  let shape = '';
  const seg = segmented({
    label: t('lightingFor', { name }), value: null, cls: 'mode-seg',
    options: ['linked', 'own', 'off'].map((v) => ({ value: v, label: modeLabel(v), icon: GROUP_MODE_ICON[v] })),
    onChange: (v) => switchMode(v),
  });
  seg.dataset.role = 'mode';

  function renderPreview() {
    const members = groupMembersOf(gid);
    const key = JSON.stringify(members.map((d) => d.id));
    if (key === shape) return;
    shape = key;
    // The sticks with their live colours, one under the other.
    fill(previewCol, members.length
      ? h('div', { class: 'group-stack' }, members.map((d) => devicePlate(d.id, { variant: 'page', pad: 10, lcdMs: 500, label: t('liveColours', { name: d.name }) }, signal).el))
      : emptyState(t('noSticks'), t('noSticksText')));
  }

  let loading = false;
  async function load() {
    loading = true;
    try {
      const r = await api.get(sceneUrl, tagged);
      scene = r?.linked === false && isObj(r.scene) ? r.scene : null;
    } catch (e) {
      if (signal.aborted) return;
      fill(errBox, e.status === 404 ? needsNewer(t('sharedEffects')) : note(t('loadFailed', { why: e.message }), 'bad'));
      return;
    } finally { loading = false; }
    if (signal.aborted) return;
    mode = groupMode(scene);
    fill(modeSlot, seg);
    seg.set(mode);
    show();
  }

  function show() {
    edCtrl?.abort();
    editor?.destroy();
    editor = null;
    fill(grid);
    helpEl.textContent = groupHelp(mode);
    if (mode === 'own') {
      edCtrl = new AbortController();
      signal.addEventListener('abort', () => edCtrl.abort());
      const saveState = h('span', { class: 'save-state', role: 'status' });
      editor = sceneEditor({ mode: 'group', groupId: gid, signal: edCtrl.signal, saveState, onSaved: () => loadGroups().catch(() => {}) });
      editor.layersPanel.append(h('div', { class: 'panel-foot' }, saveState));
      grid.append(layersCard(editor, 'own-layers'));
      editor.start();
    } else if (mode === 'linked') {
      grid.append(dvCard(t('layers'), { part: 'stack', cls: 'dv-stack' },
        h('p', { class: 'help' }, t('linkedHelp')),
        h('div', { class: 'inline' }, h('a', { class: 'btn sm', href: '#/lighting' }, t('editLinked')))));
    }
  }

  /** The linked layers that reach any stick, as a start for shared effects. */
  async function startingLayers() {
    try {
      const linked = await api.get('/api/scene');
      const ids = new Set(groupMembersOf(gid).map((d) => d.id));
      const layers = (Array.isArray(linked?.layers) ? linked.layers : []).filter((l) => isObj(l) && (!Array.isArray(l.devices) || l.devices.some((x) => ids.has(x))));
      if (layers.length) return clone(layers).map((l) => ({ ...l, devices: null }));
    } catch { /* a plain start below */ }
    const fx = store.effects?.effects?.find((e) => e.kind === 'rainbow_wave');
    return [{ name: fx?.en || fx?.name || t('rainbow'), enabled: true, effect: clone(fx?.example) || { type: 'rainbow_wave', speed: 0.15 }, blend: 'normal', opacity: 1, devices: null }];
  }

  let switching = false;
  async function switchMode(v) {
    if (switching || v === mode) { seg.set(mode); return; }
    switching = true;
    const before = mode;
    try {
      await editor?.flush();
      tag = editor?.tag ?? tag;
      const layers = Array.isArray(scene?.layers) ? scene.layers : [];
      if (v === 'off') {
        // A mark: the service draws the sticks black and keeps the shared layers.
        await api.patch(sceneUrl, { off: true }, tagged);
        scene = { ...(scene || { layers: [], over_linked: true }), off: true };
      } else if (scene?.off && (v === 'linked' ? scene.over_linked && !layers.length : layers.length)) {
        // Its lights on: linked as it was, or its layers back.
        await api.patch(sceneUrl, { off: false }, tagged);
        if (v === 'linked') scene = null;
        else {
          scene = { ...scene };
          delete scene.off;
        }
      } else if (v === 'linked') {
        if (layers.length) storage.set(stashKey(gid), clone(layers));
        await api.del(sceneUrl, tagged);
        scene = null;
      } else {
        const kept = storage.get(stashKey(gid), null);
        scene = { layers: Array.isArray(kept) && kept.length ? kept : await startingLayers(), over_linked: false };
        await api.put(sceneUrl, scene, tagged);
        storage.remove(stashKey(gid));
      }
      mode = v;
      toast(t('modeSet', { name, mode: MODE_TEXT[v][0] }), { kind: 'ok' });
      loadGroups().catch(() => {});
      show();
    } catch (e) {
      mode = before;
      seg.set(before);
      reportError(e, t('modeFailed', { name }));
    } finally { switching = false; }
  }

  renderPreview();
  on('devices', () => renderPreview(), signal);
  followOwnEffects({ url: sceneUrl, editor: () => editor, tag: () => tag, busy: () => loading || switching, load }, signal);
  load();
  loadGroups().catch(() => {});
  signal.addEventListener('abort', () => { edCtrl?.abort(); editor?.destroy(); });
}

/**
 * The group's LED layout tab: the card "Sticks" (each with its LEDs and a way
 * to its own page: effects of its own, its settings, About), each stick's
 * slots (its setup), and where they sit on the layout, in one line.
 * @param {HTMLElement} root @param {AbortSignal} signal @param {string} gid
 */
export function groupLayoutTab(root, signal, gid) {
  const list = h('div', { class: 'zone-list' });
  const setupBox = h('div', { class: 'setup' });
  root.append(dvCard(t('sticksCard'), { part: 'zones' }, list, h('p', { class: 'help' }, t('sticksHelp'))), setupBox,
    layoutLine(groupMembersOf(gid).map((d) => d.id), signal));
  let shape = '';
  function renderSticks() {
    const members = groupMembersOf(gid);
    const key = JSON.stringify(members.map((d) => [d.id, d.name, deviceLedCount(d)]));
    if (key === shape) return;
    shape = key;
    fill(list, members.map((d) => h('div', { class: 'zl-row' },
      h('span', { class: 'zl-text' }, h('a', { class: 'zl-name', href: deviceHref(d.id), title: t('ownPage', { name: d.name }) }, d.name), h('span', { class: 'zl-sub' }, t('leds', { n: deviceLedCount(d) }))))));
  }
  async function renderSetups() {
    for (const d of groupMembersOf(gid)) {
      if (d.setup === false) continue;
      const setup = await api.get(`/api/devices/${enc(d.id)}/setup`).catch(() => null);
      if (signal.aborted) return;
      if (isObj(setup) && setup.kind === 'memory_slots') setupBox.append(memorySlots(d, setup, signal, () => { invalidateDrawing(d.id); loadDevices(true).catch(() => {}); }));
    }
  }
  renderSticks();
  on('devices', renderSticks, signal);
  renderSetups();
}
