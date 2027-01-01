// The tabs of a device's page built with h(): Lighting (its mode and the
// preview, the layer stack around the linked lighting), Screen, LED layout
// (the drawing beside its zones and setup, where it sits on the layout), Mouse,
// Headset and Microphone; Fans is Cooling's view (fans.js). Each is
// `tab(d, el, signal, ctx)`: it fills `el` and ends what it started with
// `signal`; `ctx.page` is the page (reload, what it shows of the device).
// Settings and About are Lit (devices/settings.js). No tab has a heading of its
// own (the tab's name says it): each part is a card with its title (dvCard).

import { clamp, clone, enc, isObj, mod, num } from '../../lib/util.js';
import { fmtNum, humanize } from '../../lib/format.js';
import { shownName } from '../../lib/effect-words.js';
import { messages } from '../../lib/i18n.js';
import { handBackOf, screenTries } from '../../lib/devices.js';
import { optionName, optionText } from '../../lib/device-words.js';
import { zoneOfPort } from '../../lib/led-parts.js';
import { zoneName } from '../../lib/reading-names.js';
import {
  api, apiMaybe, btn, busy, emit, fill, h, icon, iconBtn, keepFocus, loadDevices, loadEffects, loadLayout,
  on, reducedMotion, reportError, storage, store, toast,
} from '../../core.js';
import { badge, confirmDialog, emptyState, needsNewer, note, numberInput, poll, segmented, selectInput } from '../../ui.js';
import { onThisPc, refreshStatus, thisPcOnly } from '../../shell.js';
import {
  builtinState, deviceLedCount, isCandelaChoice, isOffChoice, lcdFor, loadLcds, loadScene,
  MODE_LABEL, optionsIn, patchDevice, setupDevices, followOwnEffects,
} from '../../data.js';
import { cachedDrawing, devicePlate, getDrawing, highlight, invalidateDrawing, wholeMm } from '../../drawings.js';
import { sceneEditor } from '../../editors/layers.js';
import { boardShapeEditor } from '../../editors/board-shape.js';
import '../../editors/led-ports.js';
import { canDetect, detectButton } from '../../editors/detect.js';
import { memorySlots } from '../../editors/memory-slots.js';
import { monitorSetup } from '../../editors/monitor-setup.js';
import { optionRows } from '../../editors/options.js';
import { deviceHref as audioDeviceHref } from '../../lib/audio.js';
import { infoTip } from '../../ui.js';
import { fanControlView } from '../fans.js';
import { lcdCard, lcdContext, lcdShape } from '../screens.js';
import { isLit, MODE_TEXT, modeLine, sceneOfStack, statLayers, stillOnly } from './model.js';
import { groupInfo, groupMembersOf, loadGroups } from './group.js';
import { coolerCard } from './cooler.js';

/** A mouse's settings the running profile set for now. */
const held = messages('devices.fornow', {
  fromProfile: 'From the profile',
  ownValue: 'The mouse’s own value: {value}. It comes back when the profile ends. A change here is saved on the mouse and counts from now on.',
  on: 'on',
  off: 'off',
});
const tr = messages('devices.tabs', {
  'layout.single': 'single LED',
  'layout.strip': 'strip',
  'layout.ring': 'ring',
  'layout.matrixSize': '{w}×{h} matrix',
  'layout.matrix': 'matrix',
  'layout.points': 'custom shape',
  turnedOnScreen: '{name} turned on, with its screen',
  turnedOffScreen: '{name} turned off, with its screen',
  turnedOn: '{name} turned on',
  turnedOff: '{name} turned off',
  turnOnFailed: 'Couldn\'t turn on {name}',
  turnOffFailed: 'Couldn\'t turn off {name}',
  turnOn: 'Turn on',
  turningOn: 'Turning on…',
  onlyHere: 'Only on the PC Candela runs on',
  isOff: '{name} is turned off',
  'isOffText.lighting': 'Candela sends it nothing, so it shows what it does by itself. Turn it on to see its lighting here.',
  renamed: 'Renamed to {name}',
  renameFailed: 'Couldn\'t rename the device',
  placed: 'Placed under Lighting › Arrange',
  notPlaced: 'Not placed under Lighting › Arrange yet',
  aboutLayout: 'About Arrange',
  layoutHelp: 'The linked lighting reaches a device where it sits under Lighting › Arrange; a device not placed there gets none of it.',
  modeHelp: 'Linked: it shows its part of the linked lighting, where it sits under Lighting › Arrange. This device only: it runs layers of its own.',
  openLayout: 'Arrange',
  liveColours: '{name}, live colours',
  mode: 'Mode',
  memoryShared: 'The memory sticks share their effects (Memory), and they light this stick unless it has effects of its own (This device only). ',
  memoryCan: 'The memory sticks can share one set of effects across all of them. ',
  openMemory: 'Open Memory',
  brightness: 'Brightness {pct} %',
  brightnessTitle: 'The preview shows colours at full brightness, so they stay readable',
  thisDeviceOnly: 'This device only',
  lightingFor: 'Lighting for {name}',
  ownHardware: 'It runs its own hardware lighting, so effects don’t drive it. Its driver options choose what it shows.',
  loadFailed: 'Couldn\'t load this device’s lighting: {why}',
  stillOnly: 'Still colours only',
  stillOnlyHelp: 'It may save every colour it gets, so moving effects don’t play on it. It shows the effect’s main colour instead, or the accent colour.',
  shows: 'Shows',
  showsHelp: 'It may save everything it is sent, so moving effects don’t play on it live. While one moves, it plays the closest of its own, or shows one colour.',
  showsEffect: 'Closest effect',
  showsColour: 'Main colour',
  showsAccent: 'Accent colour',
  oneDevice: 'Lighting for one device',
  linkedMore: { one: '{effect} and {n} more layer', other: '{effect} and {n} more layers' },
  linkedProfile: '{linked}, {profile} profile',
  noLinked: 'No linked layer reaches it',
  keepsOff: 'The device keeps its LEDs off, also while Candela is closed.',
  offGames: 'Its LEDs are off: Candela sends it black. Game effects still light it; turn them off in Settings if you want it dark.',
  noLinkedDark: 'No linked layer reaches it, so it stays dark unless it has layers of its own.',
  startLinked: 'Start from linked lighting',
  startLinkedTitle: 'Replace these layers with a copy of the linked layers that reach this device',
  stackHelp: 'Layers above draw over the linked lighting; layers below show through where it lets them (its blend and opacity).',
  solid: 'Solid colour',
  modeSaid: '{name}: {mode}',
  undo: 'Undo',
  modeFailed: 'Couldn\'t change {name}’s lighting',
  readLinkedFailed: 'Couldn\'t read the linked lighting',
  nothingToCopy: 'No linked layers reach this device, so there is nothing to copy.',
  replaceAsk: 'Replace {name}’s layers?',
  replaceText: 'Its {layers} are replaced by a copy of the {linked} that reach it. You can undo this right after.',
  layers: { one: '{n} layer', other: '{n} layers' },
  linkedLayers: { one: '{n} linked layer', other: '{n} linked layers' },
  replace: 'Replace layers',
  copied: { one: 'Copied {n} linked layer', other: 'Copied {n} linked layers' },
  builtin: 'Built-in lighting',
  effect: 'Effect',
  changeFailed: 'Couldn\'t change {name}',
  keptBy: '{app} is running and changes these settings too, so Candela only shows them while it runs. Quit it to change them here.',
  noBuiltin: 'This device has no built-in lighting settings.',
  builtinHere: 'The built-in lighting can only be changed on the PC Candela runs on.',
  notSaved: 'Your last change to {name} wasn’t saved',
  layersCard: 'Layers',
  screensHere: 'Screens can only be set up on the PC Candela runs on.',
  noScreen: 'This device has no screen Candela can drive.',
  layoutLabel: '{name}, LED layout',
  drawing: 'Drawing',
  product: 'Product',
  numbers: 'LED numbers',
  prevLed: 'Previous LED',
  walk: 'Walk the LEDs',
  nextLed: 'Next LED',
  offNote: '{name} is turned off. ',
  offNoteText: 'Identify and the walk light the real LEDs, so they need it on.',
  zones: 'Zones',
  zone: 'Zone {n}',
  pointHint: 'Point at an LED or a zone to find it',
  tapHint: 'Tap an LED or a zone to find it',
  pointLed: 'LED {k} · {zone}',
  pointZone: '{zone} · {range}',
  walkAt: 'LED {k} of {total}',
  walkAtZone: 'LED {k} of {total}, {zone}, LED {at}',
  walkNewer: 'Walking the LEDs needs a newer Candela service.',
  lightFailed: 'Couldn\'t light the LED',
  pauseWalk: 'Pause the walk',
  pause: 'Pause',
  needsNewer: 'Needs a newer Candela service',
  size: '{w} × {h} mm',
  plainClient: 'A plain drawing: this service version sends no product drawings.',
  plain: 'A plain drawing: Candela doesn’t know this product’s exact layout, so its LEDs follow the driver’s zones.',
  driverReports: { one: 'The driver reports {n} LED; this layout has {leds}.', other: 'The driver reports {n} LEDs; this layout has {leds}.' },
  walkCheck: 'Walk the LEDs to check the order on your hardware, then confirm.',
  looksRight: 'Looks right',
  confirmed: 'Layout confirmed',
  range: 'LEDs {from}–{to}',
  rangeOne: 'LED {k}',
  noLeds: 'No LEDs',
  countLabel: '{zone}: LED count, {lo} to {hi}',
  zoneWord: 'Zone',
  zoneNow: { one: '{zone} now has {n} LED', other: '{zone} now has {n} LEDs' },
  resizeFailed: 'Couldn\'t resize the zone',
  of: 'of {hi}',
  zoneSub: '{range}, {layout}',
  noZones: 'This device reports no zones.',
  setup: 'Setup',
  detectText: 'Not sure what is plugged in? Candela can find out, port by port.',
  onlyHereDot: 'Only on the PC Candela runs on.',
  unknownSetup: 'This version of the website doesn\'t know the setup “{kind}”.',
  turnItOn: 'Turn it on (switch at the top) to read and change its settings.',
  readMouse: 'Read from mouse',
  readMouseTitle: 'Read the settings from the mouse again',
  mouseCard: 'Settings on the mouse',
  mouseAbout: 'These settings live on the mouse, as in Armoury Crate: a change is saved on the mouse at once and stays when Candela is closed or the mouse is used on another PC.',
  mouseUnsaved: 'For now a change here isn’t saved on the mouse: Candela couldn’t read the mouse’s own lighting before showing its colours, and saving would keep Candela’s colour as the mouse’s own. A change lasts until the mouse loses power.',
  mouseHere: 'The mouse’s settings can only be changed on the PC Candela runs on.',
  mouseSome: 'Some settings could not be read; Read from mouse tries again.',
  readingMouse: 'Reading the mouse’s settings…',
  mouseFailed: 'Couldn\'t read the mouse: {why}',
  reading: 'Reading…',
  readHeadset: 'Read from headset',
  readHeadsetTitle: 'Read the settings the headset keeps again',
  headsetCard: 'Settings on the headset',
  headsetAbout: 'Candela sends these settings when you change them and again whenever the headset connects. Those marked “Kept on the headset” are stored on it and stay when Candela is closed.',
  keptOnHeadset: 'Kept on the headset',
  managed: 'Settings are managed by {app} while it runs. Quit it to change them here; Candela then sends yours.',
  headsetHere: 'The headset’s settings can only be changed on the PC Candela runs on.',
  headsetUnknown: '{names}: shown once the headset is on and in range; Read from headset tries again.',
  readingHeadset: 'Reading the headset’s settings…',
  headsetFailed: 'Couldn\'t read the headset: {why}',
  headsetMic: 'Microphone level and mute',
  headsetMicHelp: 'The Audio page sets them, as Windows does: they are the headset’s own.',
  headsetMicOpen: 'Audio page',
  readDevice: 'Read from device',
  readDeviceTitle: 'Read the settings from the device again',
  micCard: 'Settings on the microphone',
  micAbout: 'The device’s own settings. Its dial, touch pad or Elgato’s software can change them too: while this tab is open, Candela reads them again twice a second.',
  deviceHere: 'The device’s settings can only be changed on the PC Candela runs on.',
  deviceSome: 'Some settings could not be read; Read from device tries again.',
  readingDevice: 'Reading the device’s settings…',
  deviceFailed: 'Couldn\'t read the device: {why}',
});

/** The lighting device a screen is built into (its Screen tab shows the screen), or null. @param {any} l */
export function screenOwner(l) {
  return (store.devices || []).find((/** @type {any} */ d) => lcdFor(d, cachedDrawing(d.id)) === l) || null;
}

/** Screens that belong to no lighting device get a device page of their own. */
export function standaloneLcds() {
  return (Array.isArray(store.lcds) ? store.lcds : []).filter((l) => !screenOwner(l));
}

/**
 * A card of a tab built with h(): a <cd-card> with its title (an h3) and,
 * at the end of its head, `actions`; `kids` are its content.
 * @param {string} heading
 * @param {{ actions?: Node | Node[] | null, part?: string, cls?: string, help?: string, hint?: string }} [o]
 * @param {...any} kids
 * @returns {HTMLElement}
 */
export function dvCard(heading, { actions = null, part = '', cls = '', help = '', hint = '' } = {}, ...kids) {
  const c = /** @type {any} */ (h('cd-card', { class: cls || null, dataset: part ? { part } : null }, ...kids));
  c.heading = heading;
  if (help) c.help = help;
  if (hint) c.hint = hint;
  c.level = 3;
  if (actions) c.actions = actions;
  return c;
}

function layoutLabel(layout) {
  switch (layout?.type) {
    case 'single': return tr('layout.single');
    case 'linear': return tr('layout.strip');
    case 'ring': return tr('layout.ring');
    case 'matrix': return layout.width && layout.height ? tr('layout.matrixSize', { w: layout.width, h: layout.height }) : tr('layout.matrix');
    case 'points': return tr('layout.points');
    default: return layout?.type || '';
  }
}

/** Rows telling how a device that plays loops (wireless fans) shows the lighting

/** Turns a device on or off (`PATCH /api/devices/{id}`), with its screen. @param {any} d @param {boolean} v */
export async function setEnabled(d, v) {
  try {
    await patchDevice(d.id, { enabled: v });
    d.enabled = v;
    const screen = lcdFor(d, cachedDrawing(d.id));
    toast(tr(screen ? (v ? 'turnedOnScreen' : 'turnedOffScreen') : v ? 'turnedOn' : 'turnedOff', { name: d.name }), { kind: 'ok' });
    if (screen) loadLcds(true).catch(() => {});
    loadLayout(true).catch(() => {});
    refreshStatus();
    await loadDevices(true).catch(() => {});
    return true;
  } catch (e) {
    reportError(e, v ? tr('turnOnFailed', { name: d.name }) : tr('turnOffFailed', { name: d.name }));
    return false;
  }
}

/** A device that is turned off: what that means, and Turn on. @param {any} d @param {string} what  what the tab would show (`isOffText.<what>`) */
export function turnedOff(d, what) {
  const here = onThisPc();
  const on = btn(tr('turnOn'), () => busy(on, () => setEnabled(d, true), tr('turningOn')), { primary: true, icon: 'power', disabled: !here, title: here ? null : tr('onlyHere') });
  on.dataset.role = 'turn-on';
  return h('section', { class: 'card pad dv-off', dataset: { part: 'turned-off' } },
    emptyState(tr('isOff', { name: d.name }), tr(/** @type {any} */ (`isOffText.${what}`)), on));
}

export async function renameDevice(d, v) {
  try {
    const res = await patchDevice(d.id, { name: v });
    d.name = res?.name || v || d.info?.name || d.name;
    document.title = `${d.name} – Candela`;
    loadLayout(true).catch(() => {});
    loadDevices(true).catch(() => {});
    toast(tr('renamed', { name: d.name }), { kind: 'ok' });
  } catch (e) { reportError(e, tr('renameFailed')); }
}

/* ─── Lighting menu: Linked / This device only / Built-in / Off ─── */

const stashKey = (id) => `devscene.${store.profile.active || ''}.${id}`;
/** A scene to keep in the browser for later, without the lights' off mark. */
function unmarked(scene) {
  const s = clone(scene);
  delete s.off;
  return s;
}

/** Linked layers that reach a device: all-device layers and those naming it. */
function linkedLayersFor(scene, id) {
  return (Array.isArray(scene?.layers) ? scene.layers : []).filter((l) => isObj(l) && (!Array.isArray(l.devices) || l.devices.includes(id)));
}

/** A copy of linked layers as layers of one device's own effects. */
function asDeviceLayers(layers) {
  return clone(layers).map((l) => {
    const { devices, ...rest } = l;
    return { ...rest, zones: null };
  });
}

/** A mode's words in the mode control (model.js MODE_TEXT): long, and short for a phone. @param {string} k */
export const modeLabel = (k) => [h('span', { class: 'long' }, MODE_TEXT[k][0]), h('span', { class: 'short', 'aria-hidden': 'true' }, MODE_TEXT[k][1])];

/**
 * Where it sits on the layout, in one line: whether the linked lighting knows
 * where it is, and the one way to the layout from a device's page. `ids`: the
 * device, or the memory sticks.
 * @param {string | string[]} ids @param {AbortSignal} signal
 */
export function layoutLine(ids, signal) {
  const list = Array.isArray(ids) ? ids : [ids];
  const where = h('p', { class: 'dv-where' });
  const say = () => {
    const placed = (store.layout?.devices || []).some((x) => list.includes(x.id));
    where.textContent = placed ? tr('placed') : tr('notPlaced');
  };
  say();
  on('layout', say, signal);
  const help = /** @type {any} */ (document.createElement('cd-help'));
  help.label = tr('aboutLayout');
  help.text = tr('layoutHelp');
  return h('div', { class: 'dv-where-line', dataset: { part: 'on-layout' } }, where, help,
    h('a', { class: 'btn sm', href: list.length === 1 ? `#/lighting/layout/${enc(list[0])}` : '#/lighting/layout', dataset: { role: 'open-layout' } }, icon('layout'), h('span', {}, tr('openLayout'))));
}

/**
 * What a device that only takes still colours shows: a small choice, with the
 * effect of its own it plays now beside "Closest effect". `sync` reads the
 * device again. @param {any} d @param {any} page the detail's `page`
 */
function stillShows(d, page) {
  const now = () => page.device || d;
  const own = !!now().still?.effects?.length;
  const line = h('div', { class: 'dv-still', dataset: { part: 'still-only' } });
  if (!own) line.append(h('p', { class: 'mode-help' }, `${tr('stillOnly')} `, h('cd-help', { label: tr('stillOnly'), text: tr('stillOnlyHelp') })));
  if (!isObj(now().still)) return { el: line, sync() {} };
  let sending = 0;
  const options = [{ value: 'colour', label: tr('showsColour') }, { value: 'accent', label: tr('showsAccent') }];
  if (own) options.unshift({ value: 'effect', label: tr('showsEffect') });
  const seg = segmented({
    label: tr('shows'), options, value: null,
    onChange: async (shows) => {
      sending += 1;
      try {
        const res = await patchDevice(d.id, { still_shows: shows });
        if (isObj(res?.still)) now().still = res.still;
      } catch (e) { reportError(e, tr('changeFailed', { name: d.name })); }
      sending -= 1;
      sync();
    },
  });
  const plays = h('span', { class: 'dv-still-plays', dataset: { role: 'plays' } });
  seg.querySelector('input[value="effect"] + span')?.append(plays);
  line.append(h('div', { class: 'dv-still-shows' }, h('span', { class: 'mode-help' }, tr('shows')),
    own ? h('cd-help', { label: tr('shows'), text: tr('showsHelp') }) : null, seg));
  function sync() {
    if (sending) return;
    const { shows, plays: name } = now().still || {};
    seg.set(shows);
    plays.textContent = optionText(name);
  }
  sync();
  return { el: line, sync };
}

/**
 * Lighting: the card "Mode" (Linked, This device only, Built-in, Lights off;
 * one line saying what it shows; its live colours on the product drawing),
 * then the card "Layers" (the stack around the linked lighting, or its own
 * layers) or "Built-in lighting".
 * @param {any} d @param {HTMLElement} el @param {AbortSignal} signal @param {any} ctx
 */
export function lightingTab(d, el, signal, ctx) {
  if (!d.enabled) { el.append(turnedOff(d, 'lighting')); return null; }
  const sceneUrl = `/api/devices/${enc(d.id)}/scene`;
  /** The tag of the device's own effects as last read or set here (editors/layers.js has it while they are edited). @type {string | null} */
  let tag = null;
  const tagged = { onTag: (/** @type {string | null} */ now) => { tag = now; } };
  let mode = null;
  /** null: linked; else its scene. */
  let devScene = null;
  let editor = null;
  let edCtrl = null;
  let switching = false;

  const modeSlot = h('div', { class: 'mode-row' });
  const helpEl = h('p', { class: 'mode-help' });
  const plate = isLit(d) || lcdFor(d) ? devicePlate(d.id, { variant: 'page', pad: 24, lcdMs: 500, label: tr('liveColours', { name: d.name }) }, signal) : null;
  const brightChip = h('span', { class: 'plate-chip', hidden: true });
  const errBox = h('div');
  const groupBox = h('div', { hidden: true });
  const still = stillOnly(d) ? stillShows(d, ctx.page) : null;
  const main = dvCard(tr('mode'), { actions: modeSlot, part: 'lighting-main', cls: 'dv-light-main', help: tr('modeHelp') },
    helpEl, still?.el, errBox,
    plate ? h('div', { class: 'plate-wrap dv-preview' }, plate.el, brightChip) : null);
  const grid = h('div', { class: 'dv-light-grid' });
  el.append(groupBox, main, grid);

  // A memory stick: the sticks share one menu (Memory); this page is for this stick alone.
  if (d.info?.kind === 'memory' && groupMembersOf('memory').length >= 2) {
    const showGroup = () => {
      const g = groupInfo('memory');
      if (store.groups === null) { groupBox.hidden = true; return; }
      groupBox.hidden = false;
      const shared = g && !g.linked;
      fill(groupBox, note(h('span', {},
        shared ? tr('memoryShared')
          : tr('memoryCan'),
        h('a', { href: '#/devices/group:memory/lighting' }, tr('openMemory'))), '', 'layers'));
    };
    showGroup();
    on('groups', showGroup, signal);
    if (store.groups === undefined) loadGroups().catch(() => {});
  }

  const syncBright = () => {
    const b = num(store.status?.brightness, 1);
    brightChip.hidden = b >= 0.995;
    brightChip.textContent = tr('brightness', { pct: Math.round(b * 100) });
    brightChip.title = tr('brightnessTitle');
  };
  syncBright();
  on('status', syncBright, signal);

  const b0 = builtinState(d);
  // Switching to or from the built-in lighting is a driver option: this PC's only.
  const optionsHere = onThisPc() || !b0;
  const fixed = !optionsHere && b0.kind !== 'candela';
  const options = [{ value: 'linked', label: modeLabel('linked'), icon: 'link', disabled: fixed }, { value: 'own', label: modeLabel('own'), icon: 'layers', disabled: fixed, title: tr('thisDeviceOnly') }];
  if (b0) options.push({ value: 'builtin', label: modeLabel('builtin'), icon: 'chip', disabled: !optionsHere, title: optionsHere ? null : tr('onlyHere') });
  options.push({ value: 'off', label: modeLabel('off'), icon: 'off', disabled: fixed || (!optionsHere && !!(b0.mo.options || []).find(isOffChoice)) });
  const seg = segmented({ label: tr('lightingFor', { name: d.name }), options, value: null, onChange: (v) => switchMode(v), cls: 'mode-seg' });
  seg.dataset.role = 'mode';

  if (d.in_engine === false && !b0) {
    helpEl.textContent = tr('ownHardware');
    grid.append(builtinPanel());
    return null;
  }

  function computeMode() {
    const b = builtinState(d);
    if (b?.kind === 'builtin') return 'builtin';
    if (b?.kind === 'off') return 'off';
    if (!devScene) return 'linked';
    if (devScene.off) return 'off';
    if (devScene.over_linked) return 'linked';
    return (Array.isArray(devScene.layers) && devScene.layers.length) || (Array.isArray(devScene.below) && devScene.below.length) ? 'own' : 'off';
  }

  /** Whether the device's own scene is being read: the page's updates meanwhile build nothing, load() does. */
  let loading = false;

  async function load() {
    let r = null;
    loading = true;
    try {
      if (typeof d.linked === 'boolean') r = await api.get(sceneUrl, tagged);
    } catch (e) {
      if (signal.aborted) return;
      if (!e.missing) { fill(errBox, note(tr('loadFailed', { why: e.message }), 'bad')); return; }
    } finally { loading = false; }
    if (signal.aborted) return;
    if (r === null && typeof d.linked !== 'boolean') {
      fill(modeSlot, needsNewer(tr('oneDevice')));
      mode = 'linked';
      devScene = null;
      show();
      return;
    }
    devScene = r?.linked === false && isObj(r.scene) ? r.scene : null;
    mode = computeMode();
    fill(modeSlot, seg);
    seg.set(mode);
    show();
  }

  /** What the linked lighting is for this device: its top effect and the profile. */
  let linked = { effect: '', count: -1 };
  async function readLinked() {
    try {
      const [scene, catalog] = await Promise.all([api.get('/api/scene'), loadEffects().catch(() => null)]);
      const layers = linkedLayersFor(scene, d.id).filter((l) => l.enabled !== false);
      const top = layers[layers.length - 1];
      const info = top ? catalog?.effects?.find((e) => e.kind === top.effect?.type) : null;
      linked = { effect: top ? (shownName(top.name, info) || info?.name || humanize(top.effect?.type || 'effect')) : '', count: layers.length };
    } catch { linked = { effect: '', count: 0 }; }
    if (signal.aborted) return;
    setHelp();
    editor?.setLinkedText?.(linkedText());
  }
  const profileName = () => store.profile.active || '';
  const linkedText = () => {
    if (!linked.effect) return linked.count === 0 ? tr('noLinked') : '';
    const what = linked.count > 1 ? tr('linkedMore', { effect: linked.effect, n: linked.count - 1 }) : linked.effect;
    return profileName() ? tr('linkedProfile', { linked: what, profile: profileName() }) : what;
  };
  // (count -1: not read yet, so nothing is said.)

  /** The one line under the mode: what it shows. The linked lighting is edited from its row in Layers. */
  function setHelp() {
    const counts = editor?.counts?.() || { above: 0, below: 0 };
    let text = modeLine(mode || 'linked', { effect: linked.effect, profile: profileName(), ...(mode === 'linked' ? counts : {}) });
    const b = builtinState(d);
    if (mode === 'off' && b && offChoice(b.mo)) text = tr('keepsOff');
    else if (mode === 'off' && d.reactions !== false) text = tr('offGames');
    if (mode === 'linked' && linked.count === 0) text = tr('noLinkedDark');
    fill(helpEl, h('span', {}, text));
  }

  /** Builds the parts that depend on the mode. */
  function show() {
    edCtrl?.abort();
    editor?.destroy();
    editor = null;
    fill(grid);
    setHelp();
    ctx.page.updateSums();
    emit('device-mode', d.id);
    // Lights off has nothing more than its line.
    if (mode === 'linked') {
      grid.append(stackCard());
    } else if (mode === 'own') {
      edCtrl = new AbortController();
      signal.addEventListener('abort', () => edCtrl.abort());
      const saveState = h('span', { class: 'save-state', role: 'status' });
      editor = sceneEditor({ mode: 'device', deviceId: d.id, signal: edCtrl.signal, saveState, onSaved: () => { d.linked = false; } });
      const copyBtnEl = btn(tr('startLinked'), () => copyLinked(), { sm: true, ghost: true, icon: 'copy', title: tr('startLinkedTitle') });
      editor.layersPanel.append(h('div', { class: 'panel-foot' }, copyBtnEl, saveState));
      grid.append(layersCard(editor, 'own-layers'));
      editor.start();
    } else if (mode === 'builtin') {
      grid.append(builtinPanel());
    }
  }

  /**
   * Linked: one stack for this device: its layers above the linked lighting,
   * the linked lighting as a fixed row (its blend and opacity), its layers
   * below. Every change is saved; with nothing left the device is plainly
   * linked again.
   */
  function stackCard() {
    edCtrl = new AbortController();
    signal.addEventListener('abort', () => edCtrl.abort());
    const saveState = h('span', { class: 'save-state', role: 'status' });
    editor = sceneEditor({
      mode: 'device', deviceId: d.id, signal: edCtrl.signal, saveState, stack: true,
      extras: () => statLayers(d, signalNames),
      onSaved: () => {
        if (!editor) return;
        const now = sceneOfStack(editor.scene.layers);
        devScene = now;
        d.linked = !now;
        setHelp();
        emit('device-mode', d.id);
        store.scene = null;
        loadScene(true).catch(() => {});
      },
    });
    editor.layersPanel.append(h('div', { class: 'panel-foot' }, saveState));
    editor.start();
    editor.setLinkedText(linkedText());
    return layersCard(editor, 'stack', tr('stackHelp'));
  }

  /** The signals the service has, for the gallery's "stats" layers. */
  let signalNames = new Set();
  apiMaybe('/api/signals').then((r) => {
    const list = Array.isArray(r?.catalog) ? r.catalog : [];
    signalNames = new Set(list.map((s) => s.name).filter(Boolean));
  }).catch(() => {});

  const offChoice = (mo) => (mo.options || []).find(isOffChoice);
  const candelaChoice = (mo) => (mo.options || []).find(isCandelaChoice);
  const builtinChoices = (mo) => (mo.options || []).filter((x) => !isOffChoice(x) && !isCandelaChoice(x));

  async function setOption(o, value) {
    const res = await patchDevice(d.id, { options: { [o.key]: value } });
    const upd = Array.isArray(res?.options) ? res.options.find((x) => x.key === o.key) : null;
    o.value = upd ? upd.value : value;
    if (Array.isArray(res?.options)) d.options = res.options;
  }

  async function initialScene() {
    const stash = storage.get(stashKey(d.id), null);
    if (isObj(stash) && !stash.over_linked && Array.isArray(stash.layers) && stash.layers.length) {
      storage.remove(stashKey(d.id));
      return { layers: stash.layers, over_linked: false };
    }
    // A fresh start: one plain colour, not a copy of the linked layers (those
    // are a click away: "Start from linked lighting").
    const catalog = await loadEffects().catch(() => null);
    const solid = catalog?.effects?.find((e) => e.kind === 'solid');
    const layers = [{ name: solid?.en || solid?.name || tr('solid'), enabled: true, effect: clone(solid?.example) || { type: 'solid', color: '#ff7800' }, blend: 'normal', opacity: 1, zones: null }];
    return { layers, over_linked: false };
  }

  /** The scene the editor holds now, as the service keeps it. */
  function editorScene() {
    if (!editor?.scene) return devScene;
    if (mode === 'linked') return sceneOfStack(editor.scene.layers);
    return clone({ layers: editor.scene.layers, over_linked: !!editor.scene.over_linked });
  }

  async function switchMode(next) {
    if (switching || next === mode) { seg.set(mode); return; }
    // Not disabled while in flight: that would throw keyboard focus away.
    switching = true;
    seg.setAttribute('aria-busy', 'true');
    const prev = mode;
    let undo = null;
    try {
      await editor?.flush();
      tag = editor?.tag ?? tag;
      devScene = clone(editorScene());
      const b = builtinState(d);
      const keeps = (s) => isObj(s) && ((Array.isArray(s.layers) && s.layers.length) || (Array.isArray(s.below) && s.below.length) || s.over_linked);
      if (next === 'builtin') {
        const choices = builtinChoices(b.mo);
        const remembered = storage.get(`builtin.${d.id}`, null);
        await setOption(b.mo, choices.includes(remembered) ? remembered : choices[0]);
      } else if (next === 'off') {
        if (b && offChoice(b.mo)) await setOption(b.mo, offChoice(b.mo));
        else {
          // A mark: the service draws it black and keeps its effects in the profile.
          await api.patch(sceneUrl, { off: true }, tagged);
          devScene = { ...(devScene || { layers: [], over_linked: true }), off: true };
          d.linked = false;
          if (b && b.kind !== 'candela') await setOption(b.mo, candelaChoice(b.mo));
        }
        undo = prev;
      } else {
        if (b && b.kind !== 'candela') await setOption(b.mo, candelaChoice(b.mo));
        if (next === 'linked') {
          const marked = !!devScene?.off;
          if (marked && devScene.over_linked) {
            // Its lights on: the stack around the linked lighting as it was, else plainly linked.
            await api.patch(sceneUrl, { off: false }, tagged);
            const plain = !devScene.layers?.length && !devScene.below?.length && (devScene.linked_blend ?? 'normal') === 'normal' && num(devScene.linked_opacity, 1) >= 1;
            devScene = plain ? null : unmarked(devScene);
          }
          // Back to linked: its stack around the linked lighting, if it had one (kept while off by an older website).
          const stash = storage.get(stashKey(d.id), null);
          if (devScene && !devScene.over_linked) {
            if (keeps(devScene)) { storage.set(stashKey(d.id), unmarked(devScene)); undo = prev; }
            await api.del(sceneUrl, tagged);
            devScene = null;
          }
          if (!devScene && !marked && isObj(stash) && stash.over_linked) {
            await api.put(sceneUrl, stash, tagged);
            devScene = stash;
            storage.remove(stashKey(d.id));
          }
          d.linked = !devScene;
        } else {
          const own = devScene && !devScene.over_linked && devScene.layers?.length ? devScene : null;
          const scene = own ? { layers: own.layers, over_linked: false } : await initialScene();
          if (devScene?.over_linked) storage.set(stashKey(d.id), unmarked(devScene));
          await api.put(sceneUrl, scene, tagged);
          devScene = scene;
          d.linked = false;
        }
      }
      mode = computeMode();
      seg.set(mode);
      show();
      store.scene = null;
      loadScene(true).catch(() => {});
      loadDevices(true).catch(() => {});
      toast(tr('modeSaid', { name: d.name, mode: MODE_LABEL[mode] }), {
        kind: 'ok', timeout: undo ? 6000 : 2400,
        action: undo ? { label: tr('undo'), run: () => switchMode(undo) } : undefined,
      });
    } catch (e) {
      seg.set(mode);
      reportError(e, tr('modeFailed', { name: d.name }));
    } finally {
      switching = false;
      seg.removeAttribute('aria-busy');
    }
  }

  async function copyLinked() {
    if (!editor) return;
    let layers;
    try { layers = asDeviceLayers(linkedLayersFor(await api.get('/api/scene'), d.id)); } catch (e) { reportError(e, tr('readLinkedFailed')); return; }
    if (!layers.length) { toast(tr('nothingToCopy'), { timeout: 3200 }); return; }
    const old = editor.scene.layers;
    if (old.length) {
      const ok = await confirmDialog({
        title: tr('replaceAsk', { name: d.name }),
        message: tr('replaceText', { layers: tr('layers', { n: old.length }), linked: tr('linkedLayers', { n: layers.length }) }),
        confirm: tr('replace'), danger: false,
      });
      if (!ok || !editor) return;
    }
    editor.replaceLayers(layers, tr('copied', { n: layers.length }));
  }

  /** Built-in: the device's own effects and their settings. */
  function builtinPanel() {
    const b = builtinState(d);
    const rows = h('div', { class: 'opt-list' });
    const box = dvCard(tr('builtin'), { part: 'builtin', cls: 'builtin' }, rows);
    if (b) {
      const choices = builtinChoices(b.mo);
      const cur = choices.includes(b.value) ? b.value : choices[0];
      const options = choices.map((c) => ({ value: c, label: optionText(c) }));
      const ctl = choices.length <= 4 && options.map((o) => o.label).join('').length <= 40
        ? segmented({ label: tr('effect'), options, value: cur, onChange: (v) => pick(v) })
        : selectInput({ label: tr('effect'), options, value: cur, onChange: (v) => pick(v), cls: choices.length > 8 ? 'long' : null });
      async function pick(v) {
        try {
          await setOption(b.mo, v);
          storage.set(`builtin.${d.id}`, v);
          ctx.page.updateSums();
        } catch (e) { reportError(e, tr('changeFailed', { name: d.name })); }
      }
      rows.append(h('div', { class: 'opt-line' }, h('span', { class: 'lab' }, tr('effect')), h('div', { class: 'ctl' }, ctl, b.mo.help ? infoTip(optionText(b.mo.help)) : null)));
    }
    const rest = optionsIn(d, 'lighting').filter((o) => o !== b?.mo);
    // An Elgato Wave device's lights share the block Elgato's Wave Link writes
    // whole: while it runs, Candela shows them and leaves them to it.
    const keptBy = d.info?.driver === 'elgato_wave' && typeof d.managed_by === 'string' ? d.managed_by : '';
    if (keptBy && rest.length) {
      box.insertBefore(note(tr('keptBy', { app: keptBy }), 'warn'), rows);
      rows.append(h('fieldset', { class: 'disabled-group', disabled: true }, h('div', { class: 'opt-list' }, ...optionRows(d, rest, () => ctx.page.reload(), patchDevice, { compact: true }))));
    } else if (rest.length) rows.append(...optionRows(d, rest, () => ctx.page.reload(), patchDevice, { compact: true }));
    if (!b && !rest.length) rows.append(h('p', { class: 'help' }, tr('noBuiltin')));
    if (onThisPc()) return box;
    box.append(h('p', { class: 'help' }, tr('builtinHere')));
    return thisPcOnly(box);
  }

  // Edits under way go into the profile they were made for; then the menu shows the running one.
  on('profile-switched', async () => {
    const failed = editor ? await editor.settle() : null;
    if (signal.aborted) return;
    if (failed) reportError(failed, tr('notSaved', { name: d.name }));
    load();
    readLinked();
  }, signal);
  signal.addEventListener('abort', () => editor?.destroy());
  followOwnEffects({ url: sceneUrl, editor: () => editor, tag: () => tag, busy: () => loading || switching, load }, signal);
  load();
  readLinked();
  return {
    refresh() {
      still?.sync();
      if (loading) return;
      const m = computeMode();
      if (m !== mode && !switching && !editor?.busy()) { mode = m; seg.set(m); show(); }
    },
  };
}

/**
 * The card "Layers": a layer list beside the selected layer's settings. The
 * list's own head names it no more: the card does.
 * @param {any} editor  sceneEditor()'s
 * @param {string} part
 */
export function layersCard(editor, part, help = '') {
  editor.layersPanel.querySelector('.panel-head h2')?.remove();
  return dvCard(tr('layersCard'), { part, cls: 'dv-stack', help }, h('div', { class: 'dv-stack-grid' }, editor.layersPanel, editor.insp));
}

/* ─── Screen menu: the device's LCD ─── */

/**
 * `retry`: the card offers "Try again" for a screen Candela gave up (a screen's
 * own page has it in its head); the ASUS panel's tries have theirs in any case.
 * `owner`: the device it is built into, whose name it goes by here rather than the
 * screen's own ("Virtual AIO screen").
 */
export function screenTab(l, el, signal, { retry = true, owner = null } = {}) {
  // Screen settings and its flash memory are the PC's: other computers only look.
  const here = onThisPc();
  if (!here) el.append(note(tr('screensHere'), '', 'info'));
  const slot = h('div');
  el.append(here ? slot : thisPcOnly(slot));
  if (!l) { slot.append(note(tr('noScreen'))); return null; }
  /** What the list and the header say of its tries: they are told when that changes. */
  const told = (/** @type {any} */ x) => { const tries = screenTries(x); return !tries ? '' : tries.stopped ? tries.reason : 'trying'; };
  const keep = (/** @type {number} */ i, /** @type {any} */ fresh) => {
    const changed = told(store.lcds[i]) !== told(fresh);
    store.lcds[i] = fresh;
    if (changed) emit('lcds', store.lcds);
  };
  const ctx = lcdContext(signal, (fresh, redraw) => {
    if (fresh.id !== l.id) return;
    const i = (store.lcds || []).findIndex((x) => x.id === fresh.id);
    if (i >= 0) keep(i, fresh);
    if (redraw || lcdShape(fresh) !== card.shape) draw(fresh); else { card.adopt(fresh); card.updateStatus(); }
  });
  let card = null;
  /** Builds the card again, with the focus (and text being typed) where it was. */
  function draw(x) {
    keepFocus(slot, () => {
      card?.destroy();
      card = lcdCard(x, ctx, { embedded: true, retry, owner });
      fill(slot, card.el);
    }, { keepText: true });
  }
  ctx.ready.then(() => {
    if (signal.aborted) return;
    draw((store.lcds || []).find((x) => x.id === l.id) || l);
    let first = true;
    poll(async () => {
      if (first) { first = false; return; }
      const fresh = await apiMaybe(`/api/lcds/${enc(l.id)}`).catch(() => null);
      if (!fresh || signal.aborted || !card) return;
      const i = (store.lcds || []).findIndex((x) => x.id === fresh.id);
      if (i >= 0) keep(i, fresh);
      const busyHere = card.el.contains(document.activeElement) && document.activeElement !== document.body;
      if (lcdShape(fresh) !== card.shape && !busyHere && !card.busy()) draw(fresh);
      else { card.adopt(fresh, true); card.updateStatus(); }
    }, 1000, signal);
    // At the screen's frame rate, counted from the start of each fetch; nothing
    // runs while the window is hidden.
    let timer = 0;
    let fetching = false;
    const previews = async () => {
      clearTimeout(timer);
      if (signal.aborted || document.hidden || fetching) return;
      const started = performance.now();
      fetching = true;
      await card?.pollPreview();
      fetching = false;
      if (signal.aborted || document.hidden) return;
      const every = card?.previewEvery() ?? 330;
      timer = setTimeout(previews, Math.max(0, every - (performance.now() - started)));
    };
    document.addEventListener('visibilitychange', () => { if (!document.hidden) previews(); }, { signal });
    previews();
  });
  signal.addEventListener('abort', () => card?.destroy());
  return null;
}

/* ─── LED layout menu: numbers, order, identify and walk, zones, setup ─── */

/** The setups of plain LED ports: the kind's name, and what it was called before. */
const PORT_SETUPS = ['led_channels', 'corsair_channels'];

/** Remembers that the user checked a device's LED layout (after a walk). */
export const verifiedKey = (id) => `verified.${id}`;
/** Whether the LED counts of its drawing and its driver differ, not yet checked. @param {any} d */
export function layoutWarning(d) {
  const dr = cachedDrawing(d.id);
  if (!dr || dr.client) return false;
  if (dr.leds.length === deviceLedCount(d)) return false;
  const v = storage.get(verifiedKey(d.id), null);
  return !(v && v.leds === dr.leds.length && v.driver === deviceLedCount(d));
}

/**
 * LED layout, a workbench: the card "Drawing" (the product or
 * its LED numbers, the walk through the LEDs) stays in view on the left, and
 * beside it "Zones" (resizable ones take a count), the device's setup (with
 * Detect connected devices) and where it sits on the layout, in one line with
 * the only way to the layout from its page. The drawing and the zones point at
 * each other: a zone row pointed at or focused marks its LEDs, an LED pointed
 * at marks its zone's row and is named under the drawing. With nothing to set
 * up the drawing takes the room. Identify is in the page's header.
 *
 * A controller with plain LED ports has them first, over the whole width
 * (editors/led-ports.js, with Detect connected devices); "Zones" then has only
 * the zones that aren't on a port, such as a board's own LEDs.
 * @param {any} d @param {HTMLElement} el @param {AbortSignal} signal @param {any} ctx
 */
export function layoutTab(d, el, signal, ctx) {
  const productRow = h('div', { class: 'product-row' });
  const plate = devicePlate(d.id, { variant: 'layout', pad: 44, numbers: true, lcdMs: 1500, label: tr('layoutLabel', { name: d.name }) }, signal);
  const viewSeg = segmented({
    label: tr('drawing'), value: 'numbers', cls: 'sm',
    options: [{ value: 'product', label: tr('product') }, { value: 'numbers', label: tr('numbers') }],
    onChange: (v) => plate.setNumbers(v === 'numbers'),
  });
  const walkText = h('span', { class: 'walk-text tnum', 'aria-live': 'polite' });
  const prevBtn = iconBtn('step-back', tr('prevLed'), () => step(-1));
  const playBtn = iconBtn('play', tr('walk'), () => (walk.timer ? pause() : play()));
  const nextBtn = iconBtn('step-fwd', tr('nextLed'), () => step(1));
  // (A device that only takes still lighting can't be walked through.)
  const walkBox = stillOnly(d) ? null : h('div', { class: 'walk', role: 'group', 'aria-label': tr('walk') }, prevBtn, playBtn, nextBtn, walkText);
  // What is pointed at; the walk's own line takes its place while it runs.
  // On a touch screen one taps instead of pointing: a tap keeps its mark until the next.
  const hint = () => tr(globalThis.matchMedia?.('(pointer: coarse)').matches ? 'tapHint' : 'pointHint');
  /** A touch lifts off the screen after a tap: its mark stays. @param {PointerEvent} e */
  const lifts = (e) => e.pointerType === 'touch';
  const pointText = h('span', { class: 'lay-point tnum', dataset: { role: 'point' } }, hint());
  const warnBox = h('div');
  const zonesBox = h('div', { class: 'zone-list' });
  const setupBox = h('div', { class: 'setup' });
  const offNote = d.enabled || stillOnly(d) ? null : note([h('strong', {}, tr('offNote', { name: d.name })), h('span', {}, tr('offNoteText'))], 'info');
  const zonesCard = dvCard(tr('zones'), { part: 'zones', cls: 'lay-zones' }, zonesBox);
  const drawCard = dvCard(tr('drawing'), { actions: viewSeg, part: 'drawing', cls: 'lay-main' },
    h('div', { class: 'plate-wrap dv-preview lay-plate' }, plate.el),
    h('div', { class: 'plate-tools' }, walkBox, pointText), productRow);
  const bench = h('div', { class: 'lay-bench', dataset: { part: 'bench' } },
    h('div', { class: 'bench-draw' }, drawCard),
    h('div', { class: 'bench-side' }, zonesCard, setupBox, layoutLine(d.id, signal)));
  /** The plain LED ports, for a controller that has them. @type {any} */
  const ports = PORT_SETUPS.includes(d.setup) ? h('cd-led-ports', { class: 'lay-ports' }) : null;
  if (ports) {
    const changed = () => { invalidateDrawing(d.id); ctx.page.reload(); };
    ports.device = d;
    ports.zones = d.zones;
    ports.detect = canDetect(d) ? detectButton(d, () => { ports.reload(); changed(); }) : null;
    ports.addEventListener('changed', changed);
    ports.addEventListener('ports', () => renderZones());
  }
  // (DOM append writes a null as the text "null".)
  el.append(...(offNote ? [offNote] : []), ...(ports ? [ports] : []), warnBox, bench);
  if (!d.enabled) { prevBtn.disabled = playBtn.disabled = nextBtn.disabled = true; }

  const walk = { k: -1, timer: 0 };
  let dr = null;
  const n = () => dr?.leds.length || deviceLedCount(d);

  /** Whether the setup has been read: until then the bench keeps its side. */
  let setupRead = false;
  /** Nothing to set up: the drawing takes the room, and a wide flat one (a keyboard) the whole width. */
  function fitBench() {
    const light = setupRead && !setupBox.childElementCount;
    const sz = dr ? wholeMm(dr) : null;
    bench.classList.toggle('light', light);
    bench.classList.toggle('flat', light && !!sz && num(sz[0]) / Math.max(1, num(sz[1])) >= 2.2);
  }

  function zoneOf(k) {
    const zs = dr?.zones?.length ? dr.zones : null;
    if (zs) {
      const zi = zs.findIndex((z) => k >= num(z.start) && k < num(z.start) + num(z.count));
      if (zi >= 0) return { name: zoneName(zs[zi].name) || tr('zone', { n: zi + 1 }), at: k - num(zs[zi].start), zi };
    }
    let start = 0;
    for (const [zi, z] of (d.zones || []).entries()) {
      if (k < start + num(z.led_count)) return { name: zoneName(z.name) || tr('zone', { n: zi + 1 }), at: k - start, zi };
      start += num(z.led_count);
    }
    return null;
  }

  /* The drawing and the zone rows point at each other. */
  let hotRow = null;
  /** Marks zone `zi`'s row (null: none), scrolled into the list's view. */
  function markRow(zi) {
    const row = zi == null ? null : zonesBox.querySelector(`.zl-row[data-zone="${zi}"]`);
    if (row === hotRow) return;
    hotRow?.classList.remove('hot');
    hotRow = row;
    if (!row) return;
    row.classList.add('hot');
    const r = row.getBoundingClientRect(), box = zonesBox.getBoundingClientRect();
    if (r.top < box.top) zonesBox.scrollTop -= box.top - r.top;
    else if (r.bottom > box.bottom) zonesBox.scrollTop += r.bottom - box.bottom;
  }
  /** Zone `zi` marked on the drawing and in the list, `text` under the drawing. */
  function point(zi, text) {
    markRow(zi);
    plate.highlightZone(zi);
    pointText.textContent = text;
  }
  const unpoint = () => point(null, hint());
  let frame = 0;
  let at = [0, 0];
  /** The LED at `at` and its zone marked, or nothing. */
  const pointAt = () => {
    const i = plate.ledAt(at[0], at[1]);
    if (i < 0) { unpoint(); return; }
    const z = zoneOf(i);
    point(z ? z.zi : null, z ? tr('pointLed', { k: i + 1, zone: z.name }) : tr('walkAt', { k: i + 1, total: n() }));
  };
  plate.el.addEventListener('pointermove', (e) => {
    if (lifts(e)) return;
    at = [e.clientX, e.clientY];
    if (frame) return;
    frame = requestAnimationFrame(() => { frame = 0; pointAt(); });
  });
  // A tap marks what it hit, or clears the mark beside every LED: at its click, which
  // comes after the focus has left a zone tapped before.
  let tapped = false;
  plate.el.addEventListener('pointerdown', (e) => { tapped = lifts(e); });
  plate.el.addEventListener('click', (e) => {
    if (!tapped) return;
    at = [e.clientX, e.clientY];
    pointAt();
  });
  plate.el.addEventListener('pointerleave', (e) => { if (lifts(e)) return; cancelAnimationFrame(frame); frame = 0; unpoint(); });
  signal.addEventListener('abort', () => cancelAnimationFrame(frame));

  async function show(k) {
    const total = n();
    if (!total) return;
    walk.k = mod(k, total);
    plate.setWalk(walk.k);
    const z = zoneOf(walk.k);
    walkText.textContent = z ? tr('walkAtZone', { k: walk.k + 1, total, zone: z.name, at: z.at + 1 }) : tr('walkAt', { k: walk.k + 1, total });
    try {
      await highlight(d.id, { ranges: [{ start: walk.k, count: 1, color: '#ffffff' }], fill: '#000000', ms: 2500 });
    } catch (e) {
      pause();
      if (e.missing) { walkText.textContent = tr('walkNewer'); prevBtn.disabled = playBtn.disabled = nextBtn.disabled = true; } else reportError(e, tr('lightFailed'));
    }
  }
  function step(dir) { pause(); show(walk.k < 0 ? 0 : walk.k + dir); }
  function play() {
    if (walk.timer) return;
    fill(playBtn, icon('pause'));
    playBtn.setAttribute('aria-label', tr('pauseWalk'));
    playBtn.title = tr('pause');
    show(walk.k < 0 ? 0 : walk.k + 1);
    walk.timer = setInterval(() => show(walk.k + 1), reducedMotion() ? 600 : 200);
    confirmRow();
  }
  function pause() {
    clearInterval(walk.timer);
    walk.timer = 0;
    fill(playBtn, icon('play'));
    playBtn.setAttribute('aria-label', tr('walk'));
    playBtn.title = tr('walk');
  }
  function end() {
    pause();
    if (walk.k >= 0) highlight(d.id, { ranges: [], ms: 0 }).catch(() => {});
    walk.k = -1;
    plate.setWalk(-1);
  }
  signal.addEventListener('abort', end);
  if (store.features.highlight === false) { prevBtn.disabled = playBtn.disabled = nextBtn.disabled = true; walkText.textContent = tr('needsNewer'); }

  function renderProduct() {
    const exact = dr && !dr.client && dr.exact !== false;
    // Its size beside the card's name: the header has its LEDs, About its product.
    /** @type {any} */ (drawCard).hint = dr ? tr('size', { w: Math.round(dr.size_mm[0]), h: Math.round(dr.size_mm[1]) }) : '';
    fill(productRow, exact ? null : h('p', { class: 'pr-note' }, icon('info'), dr?.client ? tr('plainClient') : tr('plain')));
  }

  function confirmRow() {
    if (!dr || dr.client || dr.leds.length === deviceLedCount(d)) { fill(warnBox); return; }
    const v = storage.get(verifiedKey(d.id), null);
    const ok = v && v.leds === dr.leds.length && v.driver === deviceLedCount(d);
    fill(warnBox, ok ? null : note([
      h('strong', {}, tr('driverReports', { n: deviceLedCount(d), leds: dr.leds.length })),
      stillOnly(d) ? null : h('span', {}, tr('walkCheck')),
      h('div', { class: 'inline' }, btn(tr('looksRight'), () => {
        storage.set(verifiedKey(d.id), { leds: dr.leds.length, driver: deviceLedCount(d) });
        confirmRow();
        ctx.page.updateSums();
        toast(tr('confirmed'), { kind: 'ok', timeout: 1800 });
      }, { sm: true, icon: 'check' })),
    ], 'warn'));
  }

  /** What the zone rows show of the zones: they are built again only when this changes. */
  const zonesKey = (zones) => JSON.stringify((Array.isArray(zones) ? zones : []).map((z) => [z.name, z.led_count, z.resizable, z.layout]));
  let shownZones = '';
  /** LED counts on their way to the service. */
  let resizing = 0;
  /** The rows wait while a count is being typed or saved: built again under the cursor, the half-typed number would be lost (and a browser sends "change" for a field taken away mid-edit). */
  let zonesWaiting = false;
  function renderZones() {
    if (resizing || zonesBox.contains(document.activeElement)) { zonesWaiting = true; return; }
    zonesWaiting = false;
    shownZones = zonesKey(d.zones);
    hotRow = null;
    fill(zonesBox);
    const zones = Array.isArray(d.zones) ? d.zones : [];
    const onPort = (z) => !!ports && ports.portNames.some((name) => zoneOfPort(z, name));
    // Shown with its port, above; until the ports are read, no zone comes and goes.
    zonesCard.hidden = !!ports && (!ports.portNames.length || zones.every(onPort));
    let start = 0;
    zones.forEach((z, zi) => {
      const cnt = num(z.led_count);
      if (onPort(z)) { start += cnt; return; }
      const name = zoneName(z.name) || tr('zone', { n: zi + 1 });
      const range = cnt === 1 ? tr('rangeOne', { k: start + 1 }) : cnt ? tr('range', { from: start + 1, to: start + cnt }) : tr('noLeds');
      let countEl;
      let budgetBar = null;
      if (Array.isArray(z.resizable)) {
        const [lo, hi] = z.resizable;
        const input = numberInput({
          value: cnt, min: lo, max: hi, step: 1, int: true, label: tr('countLabel', { zone: name, lo, hi }), width: '76px',
          onChange: async (v) => {
            resizing++;
            try {
              const res = await api.post(`/api/devices/${enc(d.id)}/zones/${zi}`, { led_count: v });
              if (Array.isArray(res?.zones)) d.zones = res.zones; else z.led_count = v;
              loadLayout(true).catch(() => {});
              loadDevices(true).catch(() => {});
              refreshStatus();
              toast(tr('zoneNow', { zone: zoneName(z.name) || tr('zoneWord'), n: v }), { kind: 'ok' });
            } catch (e) {
              reportError(e, tr('resizeFailed'));
              input.value = cnt;
            } finally {
              resizing--;
              if (!signal.aborted && (zonesWaiting || zonesKey(d.zones) !== shownZones)) renderZones();
            }
          },
        });
        countEl = h('span', { class: 'zl-count' }, input, h('span', { class: 'help' }, tr('of', { hi })));
        budgetBar = h('span', { class: 'zl-budget', 'aria-hidden': 'true' }, h('span', { style: { width: `${clamp(cnt / Math.max(1, hi), 0, 1) * 100}%` } }));
      } else countEl = h('span', { class: 'zl-count tnum' }, String(cnt));
      // One line: its name, the LEDs it spans, its count; its shape in the tooltip.
      const row = h('div', { class: ['zl-row', budgetBar && 'sized'], tabindex: '0', title: tr('zoneSub', { range, layout: layoutLabel(z.layout) || tr('layout.strip') }), dataset: { zone: String(zi) } },
        h('span', { class: 'zl-text' }, h('span', { class: 'zl-name' }, name), h('span', { class: 'zl-sub tnum' }, range)),
        countEl, budgetBar);
      const on = () => point(zi, tr('pointZone', { zone: name, range }));
      row.addEventListener('pointerenter', on); row.addEventListener('pointerleave', (e) => { if (!lifts(e)) unpoint(); });
      row.addEventListener('focusin', on); row.addEventListener('focusout', unpoint);
      zonesBox.append(row);
      start += cnt;
    });
    if (!zones.length) zonesBox.append(h('p', { class: 'help' }, tr('noZones')));
  }

  async function renderSetup() {
    fill(setupBox);
    const reload = () => { invalidateDrawing(d.id); ctx.page.reload(); };
    // A board Candela has no drawing of: drawn in the shape picked here.
    const shapeEl = boardShapeEditor(d);
    if (shapeEl) setupBox.append(h('section', { class: 'card pad board-card' }, shapeEl));
    // A COMMANDER CORE's cooler: its ring check and its screen.
    const cooler = coolerCard(d, signal, () => { invalidateDrawing(d.id); loadDevices(true).catch(() => {}); ctx.page.reload(); });
    if (cooler) setupBox.append(cooler);
    // Its setup options, and finding out what is plugged in beside them.
    const opts = optionsIn(d, 'layout');
    const detect = !ports && canDetect(d) ? detectButton(d, reload) : null;
    if (opts.length || detect) {
      setupBox.append(dvCard(tr('setup'), { part: 'setup', actions: detect, cls: 'lay-setup' },
        opts.length && !onThisPc() ? h('p', { class: 'help' }, tr('onlyHereDot')) : null,
        opts.length ? thisPcOnly(h('div', { class: 'opt-list' }, optionRows(d, opts, reload, patchDevice, { compact: true, setup: true })))
          : h('p', { class: 'help' }, tr('detectText'))));
    }
    let setup = null;
    if (!ports && store.features.setup !== false && (d.setup !== undefined ? !!d.setup : true)) {
      try {
        setup = await api.get(`/api/devices/${enc(d.id)}/setup`);
        store.features.setup = true;
        setupDevices.add(d.id);
      } catch (e) {
        setup = null;
      }
    }
    if (signal.aborted) return;
    setupRead = true;
    if (!isObj(setup)) { fitBench(); return; }
    // The monitor backlight beside the drawing, which shows its strips: a strip pointed at marks its LEDs there.
    const mark = (range, text) => { plate.highlightLeds(range); markRow(null); pointText.textContent = range ? text : hint(); };
    if (setup.kind === 'monitor_backlight') setupBox.append(monitorSetup(d, setup, signal, reload, { side: true, mark }));
    else if (setup.kind === 'memory_slots') setupBox.append(memorySlots(d, setup, signal, reload));
    else setupBox.append(dvCard(tr('setup'), { part: 'setup' }, note(tr('unknownSetup', { kind: setup.kind }))));
    fitBench();
  }

  function refreshAll() {
    getDrawing(d.id).then((x) => {
      if (signal.aborted) return;
      dr = x;
      fitBench();
      renderProduct();
      confirmRow();
    });
    renderZones();
  }
  refreshAll();
  renderSetup();
  on('drawing', (id) => { if (id === d.id) refreshAll(); }, signal);
  // Rows that waited for the count's field are built once the focus has left the list.
  zonesBox.addEventListener('focusout', () => setTimeout(() => { if (zonesWaiting && !signal.aborted) renderZones(); }));
  return {
    /** The page's zones as they are now (a resize, a detection, a rescan); nothing is built while they are the same. */
    refresh() {
      const now = ctx.page.device;
      if (now && now.id === d.id && Array.isArray(now.zones) && zonesKey(now.zones) !== zonesKey(d.zones)) d.zones = now.zones;
      if (zonesKey(d.zones) === shownZones) return;
      if (ports) {
        ports.zones = d.zones;
        ports.reload();
      }
      refreshAll();
    },
  };
}

/* ─── Settings menu: Windows-style settings cards ─── */

/** What a Mouse, Headset or Microphone tab says while the device is turned off. */
const TURN_IT_ON = tr('turnItOn');

/**
 * The one card of a Mouse, Headset or Microphone tab: "Read from …" in its
 * head, a line for what reading did, what the settings are, and their rows.
 * @param {string} heading @param {HTMLElement} readBtn @param {HTMLElement} status @param {string} about @param {...any} kids
 */
function optionsCard(heading, readBtn, status, about, ...kids) {
  return dvCard(heading, { actions: readBtn, part: 'device-options' }, h('p', { class: 'help' }, about), status, ...kids);
}

/** Mouse: the settings a mouse keeps itself. @param {any} d @param {HTMLElement} el @param {AbortSignal} signal @param {any} ctx */
export function mouseTab(d, el, signal, ctx) {
  const status = h('p', { class: 'mode-help', role: 'status' });
  const readBtn = btn(tr('readMouse'), () => read(), { sm: true, icon: 'refresh', title: tr('readMouseTitle') });
  const list = h('div', { class: 'set-list' });
  const unsavedBox = h('div', { hidden: true });
  el.append(optionsCard(tr('mouseCard'), readBtn, status,
    tr('mouseAbout'),
    unsavedBox, list));

  /** Marks what the running profile set, with the mouse's own value. @param {any[]} known @param {any[]} rows */
  function marks(known, rows) {
    known.forEach((o, i) => {
      rows[i]?.querySelector('[data-role="for-now"]')?.remove();
      const own = d.own_options?.[o.key];
      if (own === undefined) return;
      const value = typeof own === 'boolean' ? held(own ? 'on' : 'off') : typeof own === 'number' ? `${fmtNum(own, 3)}${o.unit ? ` ${o.unit}` : ''}` : String(own);
      const mark = badge(held('fromProfile'), '', { title: held('ownValue', { value }) });
      mark.dataset.role = 'for-now';
      rows[i]?.querySelector('.set-title')?.append(' ', mark);
    });
  }

  function render() {
    const opts = optionsIn(d, 'mouse');
    const known = opts.filter((o) => o.value !== null && o.value !== undefined);
    const patch = async (/** @type {string} */ id, /** @type {any} */ change) => {
      const res = await patchDevice(id, change);
      // (A value changed here is the mouse's own from now on.)
      if (res && 'own_options' in res) { d.own_options = res.own_options; marks(known, rows); }
      return res;
    };
    const rows = optionRows(d, known, () => ctx.page.reload(), patch, { cards: true });
    marks(known, rows);
    // A driver that can't save without keeping its live colour on the mouse says so
    // in each setting's help (the ASUS ROG mouse driver's UNSAVED_NOTE).
    const unsaved = opts.some((o) => typeof o.help === 'string' && o.help.includes('lasts until the mouse loses power'));
    unsavedBox.hidden = !unsaved;
    fill(unsavedBox, unsaved ? note(tr('mouseUnsaved'), 'warn') : null);
    if (onThisPc()) fill(list, ...rows);
    else fill(list, note(tr('mouseHere'), '', 'info'), thisPcOnly(h('div', { class: 'set-list' }, rows)));
    if (known.length < opts.length && known.length) list.append(h('p', { class: 'help' }, tr('mouseSome')));
  }

  async function read() {
    await busy(readBtn, async () => {
      status.textContent = tr('readingMouse');
      try {
        const fresh = await api.post(`/api/devices/${enc(d.id)}/refresh`);
        if (signal.aborted) return;
        Object.assign(d, fresh);
        render();
        status.textContent = '';
        ctx.page.updateSums();
      } catch (e) {
        if (signal.aborted) return;
        status.textContent = tr('mouseFailed', { why: e.message });
      }
    }, tr('reading'));
  }

  if (d.enabled === false) {
    status.textContent = TURN_IT_ON;
    readBtn.disabled = true;
  } else read();
  return { refresh() {} };
}

/* ─── Headset: a headset's own settings ─── */

/** Headset: the settings a headset keeps, or Candela sends it. @param {any} d @param {HTMLElement} el @param {AbortSignal} signal @param {any} ctx */
export function headsetTab(d, el, signal, ctx) {
  const status = h('p', { class: 'mode-help', role: 'status' });
  const readBtn = btn(tr('readHeadset'), () => read(), { sm: true, icon: 'refresh', title: tr('readHeadsetTitle') });
  const managedBox = h('div', { hidden: true });
  const list = h('div', { class: 'set-list' });
  const micBox = h('div', { class: 'set-list', hidden: true });
  el.append(optionsCard(tr('headsetCard'), readBtn, status,
    tr('headsetAbout'),
    managedBox, list, micBox));

  function render() {
    const opts = optionsIn(d, 'audio');
    // A setting the headset keeps is known once read: none while it is off or away.
    const unknown = opts.filter((o) => o.on_device && (o.value === null || o.value === undefined));
    const shown = opts.filter((o) => !unknown.includes(o));
    const rows = shown.map((o) => {
      const row = optionRows(d, [o], () => ctx.page.reload(), patchDevice, { cards: true })[0];
      if (o.on_device) row?.querySelector('.set-title')?.append(' ', badge(tr('keptOnHeadset')));
      return row;
    }).filter(Boolean);
    // Its maker's app sends its own settings while it runs: Candela leaves them to it.
    const app = typeof d.managed_by === 'string' ? d.managed_by : '';
    managedBox.hidden = !app;
    fill(managedBox, app ? note(tr('managed', { app }), 'warn') : null);
    if (app) fill(list, h('fieldset', { class: 'disabled-group', disabled: true }, h('div', { class: 'set-list' }, rows)));
    else if (onThisPc()) fill(list, ...rows);
    else fill(list, note(tr('headsetHere'), '', 'info'), thisPcOnly(h('div', { class: 'set-list' }, rows)));
    if (unknown.length) list.append(h('p', { class: 'help' }, tr('headsetUnknown', { names: unknown.map(optionName).join(', ') })));
  }

  async function read() {
    await busy(readBtn, async () => {
      status.textContent = tr('readingHeadset');
      try {
        const fresh = await api.post(`/api/devices/${enc(d.id)}/refresh`);
        if (signal.aborted) return;
        Object.assign(d, fresh);
        render();
        status.textContent = '';
        ctx.page.updateSums();
      } catch (e) {
        if (signal.aborted) return;
        render();
        status.textContent = tr('headsetFailed', { why: e.message });
      }
    }, tr('reading'));
  }

  // A headset's standard controls (`uac_…`) leave its microphone's level and mute to
  // the Audio page where that sets them (Windows): one row opens its microphone there.
  async function findMic() {
    const opts = optionsIn(d, 'audio');
    if (!opts.some((o) => o.key.startsWith('uac_')) || opts.some((o) => o.key === 'uac_mic_level')) return;
    const sound = await apiMaybe('/api/audio/devices').catch(() => null);
    if (signal.aborted) return;
    const mic = (Array.isArray(sound?.inputs) ? sound.inputs : []).find((m) => isObj(m) && m.linked?.id === d.id);
    if (!mic) return;
    fill(micBox, h('div', { class: 'set-row', 'data-role': 'headset-mic' },
      h('span', { class: 'set-ico' }, icon('mic')),
      h('div', { class: 'set-text' }, h('span', { class: 'set-title' }, tr('headsetMic'), infoTip(tr('headsetMicHelp')))),
      h('div', { class: 'set-ctl' }, h('a', { class: 'btn sm ghost', href: audioDeviceHref(String(mic.id)) }, tr('headsetMicOpen')))));
    micBox.hidden = false;
  }

  if (d.enabled === false) {
    status.textContent = TURN_IT_ON;
    readBtn.disabled = true;
    render();
  } else read().then(findMic);
  return { refresh() {} };
}

/* ─── Microphone: a microphone's or audio interface's own settings ─── */

/**
 * Microphone (the Elgato Wave devices): the device's own settings, read again
 * twice a second while the tab is open, as its dial, touch pad or Elgato's
 * software change them too.
 * @param {any} d @param {HTMLElement} el @param {AbortSignal} signal @param {any} ctx
 */
export function audioTab(d, el, signal, ctx) {
  const status = h('p', { class: 'mode-help', role: 'status' });
  const readBtn = btn(tr('readDevice'), () => read(), { sm: true, icon: 'refresh', title: tr('readDeviceTitle') });
  const managedBox = h('div', { hidden: true });
  const list = h('div', { class: 'set-list' });
  el.append(optionsCard(tr('micCard'), readBtn, status,
    tr('micAbout'),
    managedBox, list));
  const knownIn = () => optionsIn(d, 'audio').filter((o) => o.value !== null && o.value !== undefined);
  const shape = () => JSON.stringify([d.managed_by ?? null, knownIn().map((o) => [o.key, o.value, o.min, o.max])]);
  let shown = '';
  // A control in use is not drawn again under the pointer or the keyboard.
  let pressed = false;
  list.addEventListener('pointerdown', () => { pressed = true; });
  for (const t of ['pointerup', 'pointercancel']) window.addEventListener(t, () => { pressed = false; }, { signal });
  const inUse = () => pressed || list.contains(document.activeElement);

  function render() {
    const opts = optionsIn(d, 'audio');
    const known = knownIn();
    shown = shape();
    const rows = optionRows(d, known, () => ctx.page.reload(), patchDevice, { cards: true });
    // Elgato's Wave Link changes them too while it runs: Candela shows them and
    // leaves them to it, so neither undoes the other's changes.
    const app = typeof d.managed_by === 'string' ? d.managed_by : '';
    managedBox.hidden = !app;
    fill(managedBox, app ? note(tr('keptBy', { app }), 'warn') : null);
    if (app) fill(list, h('fieldset', { class: 'disabled-group', disabled: true }, h('div', { class: 'set-list' }, rows)));
    else if (onThisPc()) fill(list, ...rows);
    else fill(list, note(tr('deviceHere'), '', 'info'), thisPcOnly(h('div', { class: 'set-list' }, rows)));
    if (known.length < opts.length && known.length) list.append(h('p', { class: 'help' }, tr('deviceSome')));
  }

  async function fetchFresh() {
    const fresh = await api.post(`/api/devices/${enc(d.id)}/refresh`);
    if (signal.aborted) return false;
    Object.assign(d, fresh);
    return true;
  }

  async function read() {
    await busy(readBtn, async () => {
      status.textContent = tr('readingDevice');
      try {
        if (!(await fetchFresh())) return;
        render();
        status.textContent = '';
      } catch (e) {
        if (signal.aborted) return;
        status.textContent = tr('deviceFailed', { why: e.message });
      }
    }, tr('reading'));
  }

  if (d.enabled === false) {
    status.textContent = TURN_IT_ON;
    readBtn.disabled = true;
    render();
    return { refresh() {} };
  }
  read();
  // Read again every half second while the tab is open and the page shows (not
  // while it is handed back: Candela has let go of it), and drawn again only
  // when something changed and no control is in use.
  let reading = false;
  const timer = setInterval(async () => {
    if (reading || signal.aborted || document.hidden || readBtn.disabled || inUse() || handBackOf(d)) return;
    reading = true;
    try {
      if ((await fetchFresh()) && !inUse() && shape() !== shown) render();
    } catch { /* the next read tries again */ } finally { reading = false; }
  }, 500);
  signal.addEventListener('abort', () => clearInterval(timer));
  return { refresh() {} };
}

/* ─── About menu ─── */


/* ─── Fans: Cooling's view of this device's channels ─── */

export function fansTab(d, el, signal) {
  // Fan control is the PC's: on other computers the view says so and its
  // settings are disabled, while its list still opens each channel to watch.
  return fanControlView({ deviceId: d.id, el, signal });
}
