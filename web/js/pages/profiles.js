// @ts-check
// Profiles (docs/design/ui-plan.md 8.9, "As built: Tiles"): one grid of equal
// profile tiles, the running one first, and under it the automatic rules as rows
// of one height. lib/profiles.js holds the logic (order, places, which rule is in
// effect and why the running profile runs); this module draws and writes.
//
// - `#/profiles`: the grid and the rules.
// - `#/profiles/<name>` (`#/profiles/profile/<name>` for a profile named
//   "automatic"): the same, with the profile's side sheet open: its look and
//   state, Lighting, Fans, Graphics cards, the rules that choose it, its hotkey,
//   Duplicate, Export and Delete. Back closes it, a reload keeps it, another tile replaces
//   the address, an unknown name goes back to `#/profiles` (as on Games).
// - `#/profiles/automatic`: the same page, scrolled to the rules.
//
// A tile: the profile's colours, its name, Run (or Running in the same place),
// its layers' names, and four places in fixed order: the layers that are on, the
// fan channels and graphics cards it sets, and the rule that chooses it (green
// while it applies now, struck through while it is off). One answer, `GET
// /api/profiles` with its `summary`, draws every tile.
//
// A rule: its order (drag the grip; the grip's arrow keys or the row's menu),
// on/off, what it waits for (a program, a full-screen game, a device, the
// microphone; a green dot on what is so now, `GET /api/triggers`), time and days,
// the profile, a mark while it applies, the devices it pauses. Edited in place under its row and saved at once (`PATCH
// /api/settings`, `games.auto_profiles`), with Undo for remove, on/off and moves;
// an incomplete rule isn't saved and has a warning mark. A save reads the rules
// again and changes only the page's own (lib/list-change.js), so a rule added
// meanwhile in another window stays.

import { CdElement, icon } from '../base/element.js';
import { litPage } from '../base/page.js';
import { html, live, nothing, repeat } from '../base/lit.js';
import { api, apiMaybe, loadDevices, loadEffects, on, PAGES, reportError, store } from '../core.js';
import { loadFans } from '../data.js';
import { activateProfile, loadProfiles, onThisPc } from '../shell.js';
import { combobox, poll, promptDialog } from '../ui.js';
import { confirmDialog, openDialog } from '../kit/dialog.js';
import { toast } from '../kit/toast.js';
import { actions } from '../kit/menu.js';
import { followedCurves, presetWords } from '../lib/fans.js';
import { humanize, numberSame } from '../lib/format.js';
import { layerLine, reactionLine, shownName } from '../lib/effect-words.js';
import { formatList, language, messages } from '../lib/i18n.js';
import { channelName, screenName } from '../lib/reading-names.js';
import { cleanRule, clockMinutes, DAYS, hasMore, ruleIssue } from '../lib/schedule.js';
import {
  chooserOf, conditionsOf, daysOf, isSaved, moveRule, nameIssue, normProc, profileHref, profilesRoute, ruleInEffect, ruleMark,
  savedRules, slotsOf, spanOf, stateOf, tileOrder, uniqueName,
} from '../lib/profiles.js';
import { mergeList, mergeMap, saveMerged } from '../lib/list-change.js';
import { clone, enc, isObj } from '../lib/util.js';
import { bandsOf, layerBands, layerSwatch, paintSwatches } from './profile-look.js';
import { allHotkeys, does, hotkeyFor } from './keyboard/hotkey-dialog.js';
import { openImport } from './lighting-import.js';
import { profileImportLines } from './settings/backup-words.js';
import './profile-devices.js';
import '../kit/button.js';
import '../kit/display.js';
import '../kit/help.js';
import '../kit/hotkey.js';
import '../kit/input.js';
import '../kit/layout.js';
import '../kit/menu.js';
import '../kit/select.js';
import '../kit/sheet.js';
import '../kit/switch.js';

/** The words it shows, in one place for translations. */
const t = messages('profiles', {
  title: 'Profiles',
  titleOf: '{name} – Profiles',
  newProfile: 'New profile',
  import: 'Import',
  importFile: 'A profile file…',
  importOther: 'From other programs…',
  importOtherDetail: 'OpenRGB, G HUB, iCUE, Armoury Crate, Synapse',
  onlyHere: 'Only on the PC Candela runs on',
  grid: 'Your profiles',
  loading: 'Loading…',
  // A tile.
  run: 'Run',
  runName: 'Run {name}',
  running: 'Running',
  yourChoice: 'Your choice',
  noLayers: 'No layers',
  ownLayers: { one: '{n} device with its own layers', other: '{n} devices with their own layers' },
  slotLighting: { none: 'Lighting: no layer on', one: 'Lighting: {n} layer', other: 'Lighting: {n} layers' },
  slotFans: { none: 'Fans: not set', one: 'Fans: sets {n} channel', other: 'Fans: sets {n} channels' },
  slotGpu: { none: 'Graphics cards: not set', one: 'Graphics cards: a preset for {n} card', other: 'Graphics cards: a preset for {n} cards' },
  slotRule: 'Chosen by rule {n}: {what}',
  slotRuleNow: 'Chosen by rule {n}: {what}, applies now',
  slotRuleOff: 'Chosen by rule {n}: {what}, off',
  slotRuleMore: { one: '{n} more rule', other: '{n} more rules' },
  slotNoRule: 'Chosen by: only you',
  slotUnknown: '{what}: not known yet',
  anyProgram: 'Any program',
  anyTime: 'Any time',
  weekdays: 'Weekdays',
  weekends: 'Weekends',
  // Why it runs: the tile's link, the sheet's state.
  stateRule: 'Running · rule {n}',
  stateRuleGone: 'Running · a rule',
  stateAlert: 'Running · alert “{name}”',
  stateChoiceOver: 'Running · your choice over rule {n}',
  stateChoice: 'Your choice · back when rule {n} stops applying',
  notRunning: 'Not running',
  // The menu of a tile, the sheet's actions, the dialogs.
  open: 'Open',
  rename: 'Rename…',
  renameName: 'Rename {name}',
  duplicate: 'Duplicate…',
  duplicateBtn: 'Duplicate',
  export: 'Export',
  delete: 'Delete…',
  deleteBtn: 'Delete',
  heldRunning: 'Runs now',
  heldSelected: 'Your choice',
  whyNotDelete: 'Why it can’t be deleted',
  deleteHeldRunning: 'The profile that runs can’t be deleted: run another one first.',
  deleteHeldSelected: 'Your chosen profile can’t be deleted: run another one first.',
  newName: 'New profile',
  name: 'Name',
  create: 'Create',
  duplicateTitle: 'Duplicate “{name}”',
  copyName: 'Name of the copy',
  copyOf: '{name} copy',
  renameTitle: 'Rename “{name}”',
  renameConfirm: 'Rename',
  importTitle: 'Import “{name}”',
  importConfirm: 'Import',
  replaceTitle: 'Replace “{name}”?',
  replaceText: 'A profile with this name exists. Replace it with the one in the file, or import the file under another name?',
  replace: 'Replace',
  importAs: 'Import as…',
  cancel: 'Cancel',
  noProfile: 'it holds no profile',
  nameEmpty: 'Enter a name.',
  nameLong: 'Use at most 64 characters.',
  nameTaken: 'A profile with this name exists already.',
  deleteHeading: 'Delete “{name}”?',
  deleteMessage: 'Its lighting, fans and graphics card presets go. Rules that use it stop switching.',
  deleteAlerts: 'These alerts no longer switch to it: {list}.',
  deleteConfirm: 'Delete profile',
  created: 'Created {name}',
  createFailed: 'Couldn’t create the profile',
  duplicateFailed: 'Couldn’t duplicate {name}',
  copyFailed: 'Couldn’t copy the settings besides the lighting to {name}',
  renamed: 'Renamed to {name}',
  renameFailed: 'Couldn’t rename {name}',
  deleted: 'Deleted {name}',
  deleteFailed: 'Couldn’t delete {name}',
  importFailed: 'Couldn’t import {file}',
  loadFailed: 'Couldn’t load the profiles',
  // The sheet.
  lookLabel: '{name}: your devices as lit now',
  lighting: 'Lighting',
  lightingHelp: 'The layers top first, as on the Lighting page. Lighting, Cooling and Performance change the profile that runs: for another profile, Run · edit runs it first.',
  reactions: 'Reactions',
  ownEffects: 'Own effects',
  devices: { one: '{n} device', other: '{n} devices' },
  none: 'None',
  off: 'Off',
  reading: 'Reading…',
  unreadable: 'Couldn’t read it',
  fans: 'Fans',
  fansHelp: 'While the profile runs, the channels it names run its mode; the others keep their own settings. They are changed on the Cooling page while it runs.',
  gpu: 'Graphics cards',
  gpuHelp: 'A preset goes on the card two seconds after the profile starts, with the same checks as on the Performance page. The values from before come back when a profile without a preset for the card runs, and when Candela stops.',
  notSet: 'Not set',
  notAvailable: 'Not available',
  notConnected: '{name} (not connected)',
  presetGone: '{id} (deleted)',
  cardDefaults: 'Card defaults',
  onCard: 'On the card now',
  gpuChanged: 'Changed since',
  gpuChangedTitle: 'Values were changed on the Performance page since: those stay.',
  gpuWaiting: 'Waits',
  gpuWaitingTitle: 'A change on the Performance page waits to be kept or undone.',
  gpuSkipped: 'Not applied',
  displays: 'Monitors',
  displaysHelp: 'Set two seconds after the profile starts. What a monitor had before comes back when a profile that doesn’t set it runs, and when Candela stops.',
  hdr: 'HDR',
  hdrOf: 'HDR on {name}',
  hdrAsIs: 'HDR as it is',
  hdrOn: 'HDR on',
  hdrOff: 'HDR off',
  rateOf: 'Refresh rate of {name}',
  rateAsIs: 'Rate as it is',
  lightOf: 'Brightness of {name}',
  lightAsIs: 'Brightness as it is',
  lightAt: 'Brightness {n} %',
  lightHelp: 'The brightness is the monitor’s own. In HDR many monitors ignore it. One that doesn’t answer Candela has no choice for it here.',
  hz: '{n} Hz',
  displayChanged: 'Changed by you or a game since: that stays.',
  gpuFailed: 'Failed',
  gpuRestoreFailed: 'Not put back',
  fixed: '{n} %',
  curve: 'Curve {name}',
  ownCurve: 'Its own curve',
  curveGone: 'A deleted curve',
  hardware: 'Hardware control',
  cardControl: 'The card’s own control',
  leftAlone: 'Left alone',
  chosenBy: 'Chosen by',
  chosenHelp: 'The rules that switch to this profile, by their number in Automatic. A rule opens there.',
  onlyYou: 'Only you',
  addRuleFor: 'Add a rule for {name}',
  hotkey: 'Hotkey',
  hotkeyHelp: 'A key that switches to this profile from any program.',
  hotkeySet: 'Set a hotkey…',
  hotkeyChange: 'Change the hotkey',
  editIn: 'Edit in {page}',
  runEdit: 'Run · edit',
  runEditTitle: 'Run {name}, then edit it in {page}',
  pageLighting: 'Lighting',
  pageCooling: 'Cooling',
  pagePerformance: 'Performance',
  // The rules.
  rules: 'Automatic',
  rulesHelp: 'A rule applies while everything it waits for is so (a green dot marks what is so now); Candela checks every couple of seconds. The first rule that applies chooses the profile (drag a grip or use the arrow keys on it to change the order), and every rule that applies pauses its devices. Your own choice comes back when no rule applies. Changes are saved at once.',
  addRule: 'Add rule',
  noRules: 'No rules',
  ruleUse: 'Use rule {n}',
  ruleOpen: 'Rule {n}: {what}',
  grip: 'Move rule {n}',
  gripTitle: 'Drag, or use the up and down arrow keys',
  moveHelp: 'The up and down arrow keys move it.',
  runningNow: 'Running now',
  markNow: 'Now',
  markNowTitle: 'It chooses the profile that runs now',
  markHeld: 'Waiting',
  markHeldTitle: 'It applies, but {name} runs as you chose it, until the rule stops applying',
  markPauses: 'Pauses',
  markPausesTitle: 'It applies and pauses its devices; it has no profile to run',
  issueEmpty: 'Needs something to wait for: not saved',
  issueTime: 'Choose when it starts and ends: not saved',
  issueProfile: 'Choose a profile or devices to pause: not saved',
  pauses: { one: 'Pauses {n} device: {names}', other: 'Pauses {n} devices: {names}' },
  pausesNone: 'Pauses no device',
  moreFor: 'More for rule {n}',
  edit: 'Edit',
  closeEditor: 'Close',
  moveUp: 'Move up',
  moveDown: 'Move down',
  remove: 'Remove',
  removed: 'Rule {n} removed',
  ruleOn: 'Rule {n} on',
  ruleOff: 'Rule {n} off',
  moved: 'Rule {n} is now rule {m}',
  undone: 'Put back as it was',
  saveFailed: 'Couldn’t save the rules',
  rulesFailed: 'Couldn’t load the rules',
  program: 'Program',
  programOf: 'Rule {n}: program',
  browse: 'Browse…',
  browseTitle: 'Pick the program’s .exe file',
  knownGames: 'Games Candela knows',
  isGame: 'Game',
  isGameOf: 'Rule {n}: the program is a game',
  gameAbout: 'About games',
  gameHelp: 'While a game runs, graphics card and RAM lighting holds still, automatic updates wait, and its sessions are recorded. Turn it off for a program that is no game.',
  soNow: 'So now',
  while: 'While',
  whileOf: 'Rule {n}: only while',
  whileAbout: 'About the game and the microphone',
  whileHelp: 'A game counts while it fills the screen; one that Candela knows or that is installed counts until it exits. The microphone counts while any program records from it, except mixers that always do (Wave Link, Voicemeeter, NVIDIA Broadcast). A short moment doesn’t count, and a rule stops about 10 seconds after what it waits for.',
  fullscreenGame: 'Full-screen game',
  microphone: 'Microphone in use',
  // On a phone, for a rule that waits for one of these or a device.
  shownOnPc: 'Shown on PC only',
  notHere: 'Not on this system',
  device: 'Device',
  deviceOf: 'Rule {n}: only while plugged in',
  deviceAbout: 'About devices',
  deviceHelp: 'Any device of this model counts, by its USB ids. A wireless one counts while its receiver is plugged in.',
  anyDevice: 'Any',
  deviceAway: '{name} (not plugged in)',
  devicesCandela: 'In Candela',
  devicesOther: 'Others',
  time: 'Time',
  onlyAtTimes: 'Rule {n}: only at certain times',
  from: 'Rule {n}: from',
  until: 'Rule {n}: until',
  daysOf: 'Rule {n}: days it starts on',
  timesAbout: 'About times',
  timesHelp: 'No day chosen: every day. A window over midnight belongs to the day it starts; the same time twice is a whole day from then.',
  profile: 'Profile',
  profileOf: 'Rule {n}: profile',
  onlyPauses: 'None: only pauses',
  profileGone: '{name} (deleted)',
  pause: 'Pause',
  pauseOf: 'Rule {n}: devices to pause',
  pauseAbout: 'About pausing devices',
  pauseHelp: 'Paused devices go back to their hardware mode while the rule applies, for games whose anti-cheat objects to some (SMBus RAM, graphics cards). Pausing graphics-card or RAM lighting, or the motherboard’s fans, also stops reading the CPU and motherboard sensors through PawnIO.',
  done: 'Done',
});

const chanKey = (/** @type {any} */ c) => `${c.device}/${c.channel}`;
const chanName = channelName;

/** Each rule's key on the page, kept while it moves. @type {WeakMap<object, number>} */
const RULE_KEYS = new WeakMap();
let ruleIds = 0;
const keyOf = (/** @type {object} */ r) => {
  if (!RULE_KEYS.has(r)) RULE_KEYS.set(r, ++ruleIds);
  return /** @type {number} */ (RULE_KEYS.get(r));
};

/** A value with its objects' fields in one order, so the same rule reads the same from any side. @param {any} v @returns {any} */
const sorted = (v) => (Array.isArray(v) ? v.map(sorted) : isObj(v) ? Object.fromEntries(Object.keys(v).sort().map((k) => [k, sorted(v[k])])) : v);
/** A rule as saved, in words that match it among the service's rules. @param {any} r */
const ruleText = (r) => JSON.stringify(sorted(cleanRule(r)));
/** Each rule on the page as it was last read or saved (its `ruleText`), so a rule changed here is found there. @type {WeakMap<object, string>} */
const SAVED = new WeakMap();

/** A day's short and long name in the language on show (Monday is DAYS' first). @param {number} i */
function dayNames(i) {
  const date = new Date(Date.UTC(2024, 0, 1 + i, 12));
  const fmt = (/** @type {'short' | 'long'} */ weekday) => {
    try { return new Intl.DateTimeFormat(language(), { weekday, timeZone: 'UTC' }).format(date); } catch { return DAYS[i][weekday === 'short' ? 1 : 2]; }
  };
  return { short: fmt('short'), long: fmt('long') };
}

/** A rule's time in a few words: "22:00–07:00 Fri Sat" ('' without one). @param {any} time */
function timeWords(time) {
  if (!isObj(time)) return { span: '', days: '' };
  const d = daysOf(time);
  const days = d.kind === 'every' ? '' : d.kind === 'weekdays' ? t('weekdays') : d.kind === 'weekends' ? t('weekends')
    : d.days.map((id) => dayNames(DAYS.findIndex((x) => x[0] === id)).short).join(' ');
  return { span: spanOf(time), days };
}

/**
 * Asks what to do with a file whose profile's name is taken: replace that profile,
 * import under another name, or neither.
 * @param {string} name @returns {Promise<'replace' | 'rename' | null>}
 */
function askReplace(name) {
  return new Promise((resolve) => {
    /** @type {'replace' | 'rename' | null} */
    let answer = null;
    const done = (/** @type {'replace' | 'rename' | null} */ v) => { answer = v; d.close(); };
    const d = openDialog({
      heading: t('replaceTitle', { name }),
      body: html`<p class="dlg-text">${t('replaceText')}</p>`,
      footer: html`<cd-button label=${t('cancel')} autofocus @click=${() => done(null)}></cd-button>
        <cd-button label=${t('importAs')} @click=${() => done('rename')}></cd-button>
        <cd-button label=${t('replace')} primary danger @click=${() => done('replace')}></cd-button>`,
      onClose: () => resolve(answer),
    });
  });
}

/** A condition in words. @param {{ kind: string, text: string }} c */
const conditionWords = (c) => (c.kind === 'game' ? t('fullscreenGame') : c.kind === 'microphone' ? t('microphone') : c.kind === 'private' ? t('shownOnPc') : c.text);

/** What a rule waits for besides its time: "cs2.exe + Microphone in use" ('' nothing). @param {any} r */
const waitsFor = (r) => conditionsOf(r).map(conditionWords).join(' + ');

/** What a rule waits for, short: "cs2.exe", "22:00–07:00", "cs2.exe 18:00–23:00". @param {any} r */
function ruleWhat(r) {
  return [waitsFor(r), spanOf(r?.time)].filter(Boolean).join(' ') || t('anyProgram');
}

class ProfilesPage extends CdElement {
  static properties = {
    route: { attribute: false },
    rules: { state: true },
    rulesLoaded: { state: true },
    processes: { state: true },
    triggers: { state: true },
    editing: { state: true },
    dragging: { state: true },
    dropAt: { state: true },
    switching: { state: true },
    detail: { state: true },
    gpus: { state: true },
    displays: { state: true },
    hotkeys: { state: true },
  };

  constructor() {
    super();
    /** @type {string[]} */
    this.route = [];
    /** The rules as on the page (an incomplete one isn't saved yet). @type {any[]} */
    this.rules = [];
    this.rulesLoaded = false;
    /** The programs running now (normalised); null when the service can't say. @type {string[] | null | undefined} */
    this.processes = undefined;
    /** `GET /api/triggers`, with the devices while an editor is open; null when the service can't say. @type {any} */
    this.triggers = null;
    /** The rule whose editor is open (its key), 0 none. */
    this.editing = 0;
    /** The programs of the games of `GET /api/programs` (normalised), read once an editor opens; null when the service can't say. @type {Set<string> | null | undefined} */
    this.gamePrograms = undefined;
    /** The rule being dragged (its key), 0 none, and where it would go. */
    this.dragging = 0;
    this.dropAt = -1;
    this.switching = '';
    /** The open profile's scene and settings (null: not read yet). @type {{ name: string, scene: any, settings: any } | null} */
    this.detail = null;
    /** `GET /api/gpu`: undefined until needed, null without GPU tuning. @type {any} */
    this.gpus = undefined;
    /** `GET /api/displays` where monitors can be set, else null. @type {any} */
    this.displays = null;
    /** The brightness of the monitors that answer, in percent, by id. @type {Map<string, number>} */
    this.lights = new Map();
    /** Every hotkey; null until read, and where there can be none (Linux). @type {import('./keyboard/hotkey-dialog.js').Hotkey[] | null} */
    this.hotkeys = null;
    /** The sheet's address was added to the history here (closing it goes Back). */
    this.pushed = false;
    this.lastName = '';
    /** The address names the rules: scroll to them once they are in. */
    this.scrollRules = false;
    /** The rules as last saved (JSON), so a change that saves nothing new sends nothing. */
    this.savedJson = '';
    /** @type {Promise<unknown>} */
    this.writing = Promise.resolve();
    /** The effects' names came, or can't be had. */
    this.effectsAsked = false;
    /** @type {number | undefined} */
    this.typingTimer = undefined;
  }

  connectedCallback() {
    super.connectedCallback();
    const again = () => this.requestUpdate();
    on('profile', () => { this.#readDetail(true); again(); }, this.life);
    on('devices', again, this.life);
    on('effects', again, this.life);
    on('fans', again, this.life);
    // Back from the background or a lost connection: rules made elsewhere meanwhile
    // (not while one is being edited here).
    on('reconnected', () => {
      if (!this.editing) this.#loadRules();
      this.#readDetail(true);
    }, this.life);
    loadDevices().catch(() => {});
    loadEffects().catch(() => {}).finally(() => { this.effectsAsked = true; again(); });
    this.#loadRules();
    poll(() => loadProfiles().catch((e) => { if (!store.profileNames.length) reportError(e, t('loadFailed')); }), 4000, this.life);
    poll(() => this.#readProcesses(), 5000, this.life);
    poll(() => this.#readTriggers(), 5000, this.life);
    // The open profile's settings: what its presets do on the cards, and its hotkey.
    poll(async () => { if (profilesRoute(this.route).name) await Promise.all([this.#readDetail(true), this.#readHotkeys()]); }, 5000, this.life);
    // Escape closes the sheet from the grid too.
    document.addEventListener('keydown', (e) => {
      if (e.key !== 'Escape' || e.defaultPrevented || !profilesRoute(this.route).name) return;
      if (/** @type {Element} */ (e.target).closest?.('input, select, textarea, dialog, cd-menu, [popover]')) return;
      this.#closeSheet();
    }, { signal: this.life });
  }

  /** @param {Map<string, unknown>} changed */
  willUpdate(changed) {
    if ((changed.has('editing') && this.editing) || (changed.has('rulesLoaded') && this.rulesLoaded)) this.#readTriggers();
    if (changed.has('editing') && this.editing) this.#readGames();
    const { name, rules } = profilesRoute(this.route);
    document.title = `${name ? t('titleOf', { name }) : t('title')} – Candela`;
    if (changed.has('route')) {
      if (!name) this.pushed = false;
      else if (!this.lastName && changed.get('route') !== undefined) this.pushed = true;
      if (name !== this.lastName) {
        this.detail = null;
        if (name) { this.#readDetail(false, name); this.#readHotkeys(); }
      }
      this.lastName = name;
      // The rules' address: to them once the tiles and the rules are in (they push them down).
      if (rules) this.scrollRules = true;
    }
  }

  updated() {
    paintSwatches(this);
    /** @type {any} */ (this.querySelector('cd-sheet'))?.updateComplete.then(() => paintSwatches(this));
    this.#attachPickers();
    const { name } = profilesRoute(this.route);
    this.closest('.page')?.classList.toggle('pf-sheet-open', !!name);
    if (this.scrollRules && this.rulesLoaded && store.profileNames.length) {
      this.scrollRules = false;
      this.querySelector('.pf-rules-sec')?.scrollIntoView({ block: 'start' });
    }
    // An address naming no profile (gone, or a wrong link): back to the grid.
    if (name && store.profileNames.length && !store.profileNames.includes(name)) {
      this.lastName = '';
      this.pushed = false;
      location.replace('#/profiles');
    }
  }

  /* ─── Data ─── */

  async #refresh() {
    try { await loadProfiles(); } catch (e) { reportError(e, t('loadFailed')); }
  }

  /** The open profile's scene and settings. @param {boolean} quiet  keeps what shows on a failure @param {string} [name] */
  async #readDetail(quiet, name = profilesRoute(this.route).name) {
    if (!name) return;
    const [scene, settings] = await Promise.all([
      api.get(`/api/profiles/${enc(name)}`).catch(() => null),
      apiMaybe(`/api/profiles/${enc(name)}/settings`).catch(() => null),
    ]);
    if (name !== profilesRoute(this.route).name) return;
    if (quiet && this.detail?.name === name && (!scene || !settings)) return;
    this.detail = { name, scene, settings };
    if (isObj(settings?.gpu) && Object.keys(settings.gpu).length && this.gpus === undefined) {
      this.gpus = null;
      apiMaybe('/api/gpu').then((g) => { this.gpus = isObj(g) ? g : false; }, () => { this.gpus = false; });
    }
    if (isObj(settings?.displays)) {
      apiMaybe('/api/displays').then((d) => { this.displays = isObj(d) && d.supported ? d : null; }, () => {});
      // The monitors themselves are asked once, as the sheet opens.
      apiMaybe(`/api/displays/brightness${quiet ? '?fresh=false' : ''}`).then((v) => {
        this.lights = new Map((v?.monitors ?? []).filter((/** @type {any} */ m) => typeof m?.level === 'number').map((/** @type {any} */ m) => [m.id, m.level]));
        this.requestUpdate();
      }, () => {});
    }
    if (isObj(settings?.fans) && Object.keys(settings.fans).length && !store.fans) loadFans(true).catch(() => null).then(() => this.requestUpdate());
  }

  async #readHotkeys() {
    this.hotkeys = onThisPc() ? await allHotkeys() : null;
  }

  async #loadRules() {
    try {
      const s = await api.get('/api/settings');
      const list = (Array.isArray(s?.games?.auto_profiles) ? s.games.auto_profiles : []).filter(isObj);
      this.rules = clone(list);
      for (const r of this.rules) SAVED.set(r, ruleText(r));
      this.savedJson = JSON.stringify(savedRules(this.rules));
      this.rulesLoaded = true;
    } catch (e) { reportError(e, t('rulesFailed')); }
  }

  async #readProcesses() {
    try {
      const p = await apiMaybe('/api/processes');
      const next = p && Array.isArray(p.running) ? p.running.map(normProc) : null;
      if (JSON.stringify(next) !== JSON.stringify(this.processes)) this.processes = next;
    } catch { this.processes = null; }
  }

  /** What the rules wait for, and the devices to choose from while one is edited; nothing while neither is needed. */
  async #readTriggers() {
    const editing = !!this.editing;
    if (!editing && !this.rules.some(hasMore)) return;
    try {
      const next = await apiMaybe(`/api/triggers${editing ? '?devices=true' : ''}`);
      if (next && !next.devices && this.triggers?.devices) next.devices = this.triggers.devices;
      if (JSON.stringify(next) !== JSON.stringify(this.triggers)) this.triggers = next;
    } catch { this.triggers = null; }
  }

  /** The games' programs, once: whether a rule's program is one. */
  async #readGames() {
    if (this.gamePrograms !== undefined) return;
    this.gamePrograms = null;
    try {
      const p = await apiMaybe('/api/programs');
      const games = (Array.isArray(p?.games) ? p.games : []).filter((g) => isObj(g) && g.kind === 'game');
      this.gamePrograms = new Set(games.flatMap((g) => [g.process, ...(Array.isArray(g.others) ? g.others : [])]).map(normProc));
    } catch { /* not known: a typed program is no game */ }
  }

  /** Marks rule `r`'s program as a game or not, after it was typed or picked: yes for one known as a game (`known`: picked from the games). @param {any} r @param {boolean} [known] */
  #markGame(r, known = false) {
    if (!r.process) delete r.game;
    else r.game = known || normProc(r.process) === 'aces' || !!this.gamePrograms?.has(normProc(r.process));
  }

  /** @param {unknown} proc */
  #isRunning(proc) {
    return Array.isArray(this.processes) && !!proc && this.processes.includes(normProc(proc));
  }

  /* ─── Profiles: run, new, duplicate, rename, delete, files ─── */

  /** The dialog's check of a new name. @param {string} [own] */
  #check(own = '') {
    return (/** @type {string} */ v) => {
      const issue = nameIssue(v, store.profileNames, own);
      return issue === 'empty' ? t('nameEmpty') : issue === 'long' ? t('nameLong') : issue === 'taken' ? t('nameTaken') : null;
    };
  }

  /** @param {string} n */
  async #run(n) {
    this.switching = n;
    try { await activateProfile(n); } finally { this.switching = ''; }
  }

  /** Opens a profile's sheet (after it was made or renamed). @param {string} name */
  #show(name) {
    if (profilesRoute(this.route).name) location.replace(profileHref(name));
    else location.hash = profileHref(name);
  }

  async #create() {
    const name = await promptDialog({ title: t('newProfile'), label: t('name'), value: uniqueName(t('newName'), store.profileNames), confirm: t('create'), help: null, validate: this.#check() });
    if (!name) return;
    const solid = store.effects?.effects?.find((/** @type {any} */ e) => e.kind === 'solid');
    const scene = { layers: [{ name: solid?.en || solid?.name || 'Solid colour', enabled: true, effect: clone(solid?.example) || { type: 'solid', color: '#ff7800' }, blend: 'normal', opacity: 1, devices: null }], reactions: [] };
    try {
      await api.put(`/api/profiles/${enc(name)}`, scene);
      await this.#refresh();
      toast(t('created', { name }), { kind: 'ok' });
      this.#show(name);
    } catch (e) { reportError(e, t('createFailed')); }
  }

  /** @param {string} name */
  async #duplicate(name) {
    const copy = await promptDialog({ title: t('duplicateTitle', { name }), label: t('copyName'), value: uniqueName(t('copyOf', { name }), store.profileNames), confirm: t('duplicateBtn'), help: null, validate: this.#check() });
    if (!copy) return;
    try {
      await api.put(`/api/profiles/${enc(copy)}`, await api.get(`/api/profiles/${enc(name)}`));
      // Its fans, graphics cards, monitors and mice too, which only this PC may set.
      const extra = onThisPc() ? await apiMaybe(`/api/profiles/${enc(name)}/settings`).catch(() => null) : null;
      const more = Object.fromEntries(['fans', 'gpu', 'displays', 'devices'].filter((k) => Object.keys(extra?.[k] || {}).length).map((k) => [k, extra[k]]));
      if (Object.keys(more).length) {
        await api.put(`/api/profiles/${enc(copy)}/settings`, more).catch((e) => reportError(e, t('copyFailed', { name: copy })));
      }
      await this.#refresh();
      toast(t('created', { name: copy }), { kind: 'ok' });
      this.#show(copy);
    } catch (e) { reportError(e, t('duplicateFailed', { name })); }
  }

  /** @param {string} name */
  async #rename(name) {
    const to = await promptDialog({ title: t('renameTitle', { name }), label: t('name'), value: name, confirm: t('renameConfirm'), help: null, validate: this.#check(name) });
    if (!to || to === name) return;
    try {
      const res = await api.post(`/api/profiles/${enc(name)}/rename`, { to });
      const now = typeof res?.name === 'string' ? res.name : to;
      // The rules name it anew: the page's too, as the service saved them.
      for (const r of this.rules) if (r.profile === name) { r.profile = now; SAVED.set(r, ruleText(r)); }
      this.savedJson = JSON.stringify(savedRules(this.rules));
      // Known here at once, so the open sheet follows it to its new address.
      store.profileNames = store.profileNames.map((x) => (x === name ? now : x));
      if (profilesRoute(this.route).name === name) { this.lastName = now; location.replace(profileHref(now)); }
      await this.#refresh();
      toast(t('renamed', { name: now }), { kind: 'ok' });
      this.requestUpdate();
    } catch (e) { reportError(e, t('renameFailed', { name })); }
  }

  /** Why a profile can't be deleted ('' it can). @param {string} n */
  #held(n) {
    const { active, selected } = store.profile;
    return n === active ? t('deleteHeldRunning') : n === selected ? t('deleteHeldSelected') : '';
  }

  /** @param {string} name */
  async #remove(name) {
    // The alerts that switch to it: they switch to none afterwards.
    /** @type {string[]} */
    let alerts = [];
    try {
      const list = (await api.get('/api/alerts'))?.alerts;
      if (Array.isArray(list)) alerts = list.filter((a) => a?.profile === name).map((a) => String(a.title || a.name || ''));
    } catch { /* asked without them */ }
    const message = alerts.length ? `${t('deleteMessage')} ${t('deleteAlerts', { list: formatList(alerts) })}` : t('deleteMessage');
    const ok = await confirmDialog({ heading: t('deleteHeading', { name }), message, confirm: t('deleteConfirm') });
    if (!ok) return;
    try {
      await api.del(`/api/profiles/${enc(name)}`);
      if (profilesRoute(this.route).name === name) { this.pushed = false; location.replace('#/profiles'); }
      await this.#refresh();
      toast(t('deleted', { name }), { kind: 'ok' });
    } catch (e) { reportError(e, t('deleteFailed', { name })); }
  }

  /** @param {string} name */
  #export(name) {
    const a = document.createElement('a');
    a.href = `/api/profiles/${enc(name)}/export`;
    a.download = '';
    document.body.append(a);
    a.click();
    a.remove();
  }

  /** A profile file (`GET /api/profiles/{name}/export`'s), chosen and imported. */
  #importFile() {
    const picker = document.createElement('input');
    picker.type = 'file';
    picker.accept = '.json,application/json';
    picker.addEventListener('change', async () => {
      const f = picker.files?.[0];
      if (!f) return;
      try {
        const file = JSON.parse(await f.text());
        if (!isObj(file)) throw new Error(t('noProfile'));
        await this.#importProfile({ ...file, name: String(file.name || f.name.replace(/(\.candela-profile)?\.json$/i, '')).trim().slice(0, 64) });
      } catch (e) { reportError(e, t('importFailed', { file: f.name })); }
    }, { once: true });
    picker.click();
  }

  /**
   * Imports a profile file's content. Where a profile has its name, it asks: replace
   * that one, or import under another name. (A file that says "replace" itself never
   * overwrites one.) The toast says what came in and what doesn't fit this PC.
   * @param {Record<string, any>} file @param {boolean} [replace]
   */
  async #importProfile(file, replace = false) {
    let name = String(file.name);
    const issue = nameIssue(name, store.profileNames);
    if (issue && !(replace && issue === 'taken')) {
      const how = issue === 'taken' ? await askReplace(name) : 'rename';
      if (!how) return;
      replace = how === 'replace';
      if (!replace) {
        const other = await promptDialog({ title: t('importTitle', { name }), label: t('name'), value: uniqueName(name || t('newName'), store.profileNames), confirm: t('importConfirm'), help: null, validate: this.#check() });
        if (!other) return;
        name = other;
      }
    }
    /** @type {any} */
    let res;
    try {
      res = await api.post('/api/profiles/import', { ...file, name, replace });
    } catch (e) {
      // Made meanwhile, elsewhere: the names are read again, and it asks.
      if (/** @type {any} */ (e)?.status !== 409 || store.profileNames.includes(name)) throw e;
      await this.#refresh();
      if (!store.profileNames.includes(name)) throw e;
      await this.#importProfile({ ...file, name });
      return;
    }
    const got = typeof res?.name === 'string' ? res.name : name;
    await Promise.all([this.#refresh(), this.#loadRules()]);
    const [said, left] = profileImportLines(res, got);
    toast(left ? html`${said}<br>${left}` : said, {
      kind: left ? 'warn' : 'ok', timeout: left ? 9000 : undefined,
      action: got === store.profile.active ? undefined : { label: t('run'), run: () => { this.#run(got); } },
    });
    this.#show(got);
  }

  /** A profile's menu (a right click on its tile). @param {string} n */
  #menu(n) {
    const here = onThisPc();
    return { name: n, items: () => {
      const held = this.#held(n);
      return [
        ...(n === store.profile.active ? [] : [{ label: t('run'), icon: 'play', run: () => { this.#run(n); } }]),
        { label: t('open'), icon: 'profiles', href: profileHref(n) },
        { label: t('rename'), icon: 'edit', disabled: !here, detail: here ? undefined : t('onlyHere'), run: () => { this.#rename(n); } },
        { label: t('duplicate'), icon: 'dup', run: () => { this.#duplicate(n); } },
        { label: t('export'), icon: 'download', run: () => this.#export(n) },
        { separator: /** @type {const} */ (true) },
        { label: t('delete'), icon: 'trash', danger: true, disabled: !!held || !here,
          detail: held ? (n === store.profile.active ? t('heldRunning') : t('heldSelected')) : here ? undefined : t('onlyHere'), run: () => { this.#remove(n); } },
      ];
    } };
  }

  /* ─── The grid ─── */

  /** Why a profile runs, in words ('' for none). @param {string} n */
  #stateText(n) {
    const st = stateOf(n, this.rules, store.profile);
    if (st.kind === 'running') {
      if (st.by === 'rule') return (st.index ?? -1) >= 0 ? t('stateRule', { n: /** @type {number} */ (st.index) + 1 }) : t('stateRuleGone');
      if (st.by === 'alert') return t('stateAlert', { name: st.alert });
      if (st.by === 'choice' && (st.index ?? -1) >= 0) return t('stateChoiceOver', { n: /** @type {number} */ (st.index) + 1 });
      return t('running');
    }
    if (st.kind === 'choice') {
      const at = ruleInEffect(this.rules, store.profile);
      return at >= 0 ? t('stateChoice', { n: at + 1 }) : t('yourChoice');
    }
    return '';
  }

  /**
   * A place of a tile: its icon and a short value, named in words (a tooltip and
   * for screen readers); dimmed when it sets nothing.
   * @param {string} part @param {string} ic @param {string} value @param {string} name @param {string} [cls]
   */
  #slot(part, ic, value, name, cls = '') {
    return html`<span class=${['pf-slot', !value && 'is-none', cls].filter(Boolean).join(' ')} data-slot=${part} role="img" aria-label=${name} title=${name}>
      ${icon(ic)}<span aria-hidden="true">${value || '–'}</span></span>`;
  }

  /** The rule place of a tile. @param {string} n @param {number} inEffect */
  #ruleSlot(n, inEffect) {
    const c = chooserOf(this.rules, n, inEffect);
    if (!c) return this.#slot('rule', 'bolt', '', t('slotNoRule'), 'pf-slot-rule');
    const what = ruleWhat(c.rule);
    const now = ruleMark(this.rules, c.index, store.profile, store.profileNames) === 'now';
    const more = c.count > 1 ? `; ${t('slotRuleMore', { n: c.count - 1 })}` : '';
    const name = `${now ? t('slotRuleNow', { n: c.index + 1, what }) : c.on ? t('slotRule', { n: c.index + 1, what }) : t('slotRuleOff', { n: c.index + 1, what })}${more}`;
    return this.#slot('rule', 'bolt', `${what}${c.count > 1 ? ` +${c.count - 1}` : ''}`, name, ['pf-slot-rule', now && 'is-now', !c.on && 'is-off'].filter(Boolean).join(' '));
  }

  /** A layer's effect in the catalogue. @param {any} l */
  #effectOf(l) {
    const effects = Array.isArray(store.effects?.effects) ? store.effects.effects : [];
    return effects.find((/** @type {any} */ e) => e.kind === l?.effect?.type);
  }

  /** What a layer is called here. @param {any} l */
  #layerName(l) { return shownName(l.name, this.#effectOf(l)) || humanize(l.effect?.type || 'layer'); }

  /** @param {string} n @param {boolean} open @param {number} inEffect */
  #tile(n, open, inEffect) {
    const s = slotsOf(store.profileSummary?.[n]);
    const running = n === store.profile.active;
    const st = stateOf(n, this.rules, store.profile);
    const label = [n, this.#stateText(n)].filter(Boolean).join(', ');
    const names = s ? (s.top.length ? s.top.map((l) => this.#layerName(l)).join(', ') : s.ownDevices ? t('ownLayers', { n: s.ownDevices }) : t('noLayers')) : '';
    const bands = s ? layerBands(s.top.length ? s.top : s.own) : null;
    return html`<div class=${['pf-tile', open && 'is-open', running && 'is-running'].filter(Boolean).join(' ')} role="listitem" data-profile=${n}
        ${actions(this.#menu(n))} @click=${(/** @type {MouseEvent} */ e) => this.#tileClick(e)}>
      <a class="pf-tile-link" href=${profileHref(n)} aria-label=${label} aria-current=${open ? 'true' : nothing}
        @click=${(/** @type {MouseEvent} */ e) => this.#linkClick(e, n)}></a>
      ${bands ? bandsOf(bands, 'pf-sw') : html`<span class="pf-sw pf-sw-wait" aria-hidden="true"></span>`}
      <span class="pf-tile-text" aria-hidden="true">
        <span class="pf-tile-line"><span class="pf-tile-name" title=${n}>${n}</span></span>
        <span class="pf-tile-sub">${st.kind === 'choice' ? html`<span class="pf-choice">${t('yourChoice')}</span>` : nothing}${names}</span>
      </span>
      <span class="pf-tile-act">${running ? html`<span class="pf-running" title=${this.#stateText(n)}>${t('running')}</span>`
        : html`<cd-button class="pf-run" small icon="play" label=${t('run')} full-label=${t('runName', { name: n })}
          ?busy=${this.switching === n} @click=${() => this.#run(n)}></cd-button>`}</span>
      <span class="pf-slots">
        ${s ? this.#slot('lighting', 'lighting', s.layers ? String(s.layers) : '', t('slotLighting', { n: s.layers }))
          : this.#slot('lighting', 'lighting', '', t('slotUnknown', { what: t('lighting') }))}
        ${s ? this.#slot('fans', 'fan', s.fans ? String(s.fans) : '', t('slotFans', { n: s.fans }))
          : this.#slot('fans', 'fan', '', t('slotUnknown', { what: t('fans') }))}
        ${s ? this.#slot('gpu', 'k-gpu', s.gpu ? String(s.gpu) : '', t('slotGpu', { n: s.gpu }))
          : this.#slot('gpu', 'k-gpu', '', t('slotUnknown', { what: t('gpu') }))}
        ${this.rulesLoaded ? this.#ruleSlot(n, inEffect) : this.#slot('rule', 'bolt', '', t('slotUnknown', { what: t('chosenBy') }), 'pf-slot-rule')}
      </span>
    </div>`;
  }

  /** A click on a tile but not on its controls opens it, as its link does. @param {MouseEvent} e */
  #tileClick(e) {
    if (/** @type {Element} */ (e.target).closest('a, button, cd-button')) return;
    /** @type {HTMLElement | null} */ (/** @type {Element} */ (e.currentTarget).querySelector('.pf-tile-link'))?.click();
  }

  /** With a sheet open, another tile replaces the address; the open one closes it. @param {MouseEvent} e @param {string} n */
  #linkClick(e, n) {
    const open = profilesRoute(this.route).name;
    if (e.button !== 0 || e.ctrlKey || e.metaKey || e.shiftKey || e.altKey || !open) return;
    e.preventDefault();
    if (open === n) this.#closeSheet();
    else location.replace(profileHref(n));
  }

  #closeSheet() {
    if (this.pushed) { this.pushed = false; history.back(); } else location.replace('#/profiles');
  }

  /* ─── The sheet ─── */

  /**
   * Where a part is changed: a pencil to its page while the profile runs; for
   * another one, Run · edit runs it first (those pages change the running one).
   * @param {string} n @param {string} page @param {string} href @param {boolean} [anyPc]
   */
  #edit(n, page, href, anyPc = false) {
    if (!anyPc && !onThisPc()) return nothing;
    if (store.profile.active === n) {
      return html`<cd-button class="pf-go" small ghost icon-only icon="edit" label=${t('editIn', { page })} href=${href}></cd-button>`;
    }
    const title = t('runEditTitle', { name: n, page });
    return html`<cd-button class="pf-go" small ghost icon="play" label=${t('runEdit')} full-label=${title} title=${title} ?busy=${this.switching === n}
      @click=${async () => { await this.#run(n); if (store.profile.active === n) location.hash = href; }}></cd-button>`;
  }

  /** A part of the sheet. @param {string} part @param {string} title @param {string | string[]} help @param {unknown} tools @param {unknown} body */
  #part(part, title, help, tools, body) {
    return html`<section class="pfs-part" data-part=${part}>
      <div class="pfs-head"><h3>${title}</h3>${help ? html`<cd-help label=${title} .text=${help}></cd-help>` : nothing}<span class="pfs-tools">${tools}</span></div>
      ${body}
    </section>`;
  }

  /** @param {string} n */
  #lightingPart(n) {
    const scene = this.detail?.name === n ? this.detail.scene : undefined;
    const edit = this.#edit(n, t('pageLighting'), '#/lighting', true);
    if (!scene || !(store.effects || this.effectsAsked)) return this.#part('lighting', t('lighting'), t('lightingHelp'), edit, html`<p class="pfs-none">${scene === null ? t('unreadable') : t('reading')}</p>`);
    const effectName = (/** @type {any} */ l) => this.#effectOf(l)?.name;
    const deviceName = (/** @type {string} */ id) => (store.devices || []).find((/** @type {any} */ d) => d.id === id)?.name || id;
    const layers = (Array.isArray(scene.layers) ? scene.layers : []).filter(isObj).slice().reverse();
    const reactions = (Array.isArray(scene.reactions) ? scene.reactions : []).filter(isObj);
    const own = Object.keys(isObj(scene.devices) ? scene.devices : {}).length + Object.keys(isObj(scene.groups) ? scene.groups : {}).length;
    return this.#part('lighting', t('lighting'), t('lightingHelp'), edit, html`
      ${layers.length ? html`<ul class="pfs-layers" role="list">${layers.map((l) => html`<li class=${l.enabled === false ? 'off' : ''}>
        <span class="pfs-chip" data-swatch=${layerSwatch(l)} aria-hidden="true"></span>
        <span class="pfs-layer-name">${this.#layerName(l)}</span>
        <span class="pfs-layer-line">${l.enabled === false ? t('off') : layerLine(l, { effectName: effectName(l), deviceName })}</span>
      </li>`)}</ul>` : nothing}
      <dl class="pfs-kv">
        ${layers.length ? nothing : html`<div><dt>${t('lighting')}</dt><dd class="pfs-faint">${t('noLayers')}</dd></div>`}
        <div><dt>${t('reactions')}</dt><dd class=${reactions.length ? '' : 'pfs-faint'} title=${reactions.map((r) => reactionLine(r, store.effects?.reactions?.find((/** @type {any} */ x) => x.kind === r.effect?.type)?.name)).join('\n') || nothing}>${reactions.length || t('none')}</dd></div>
        ${own ? html`<div><dt>${t('ownEffects')}</dt><dd>${t('devices', { n: own })}</dd></div>` : nothing}
      </dl>`);
  }

  /** A channel's mode in words. @param {any} c @param {any} cfg */
  #modeText(c, cfg) {
    const presets = (store.fans?.presets || []).filter((/** @type {any} */ p) => (p.kind || 'fan') === (c?.kind === 'pump' ? 'pump' : 'fan'));
    switch (cfg?.mode) {
      case 'preset': {
        const p = presets.find((/** @type {any} */ x) => x.id === cfg.preset);
        return p ? presetWords(p).name : humanize(cfg.preset || 'preset');
      }
      case 'fixed': return t('fixed', { n: Math.round(Number(cfg.duty) || 0) });
      case 'curve': {
        const names = followedCurves(cfg).map((id) => (id ? (store.fans?.curves || []).find((/** @type {any} */ x) => x.id === id)?.name || t('curveGone') : t('ownCurve')));
        if (names.length > 1) return names.join(' + ');
        return cfg.curve && names[0] !== t('curveGone') ? t('curve', { name: names[0] }) : names[0];
      }
      case 'hardware': return c?.gpu ? t('cardControl') : t('hardware');
      default: return t('leftAlone');
    }
  }

  /** @param {string} n */
  #fansPart(n) {
    const edit = this.#edit(n, t('pageCooling'), '#/cooling');
    const x = this.detail?.name === n ? this.detail.settings : undefined;
    if (store.features?.fans === false || x === null) return this.#part('fans', t('fans'), t('fansHelp'), nothing, html`<p class="pfs-none">${t('notAvailable')}</p>`);
    if (!x) return this.#part('fans', t('fans'), t('fansHelp'), edit, html`<p class="pfs-none">${t('reading')}</p>`);
    const fans = isObj(x.fans) ? x.fans : {};
    const channels = Array.isArray(store.fans?.channels) ? store.fans.channels : [];
    const byKey = new Map(channels.map((c) => [chanKey(c), c]));
    const rows = Object.entries(fans).flatMap(([device, chans]) => Object.entries(isObj(chans) ? chans : {}).map(([channel, cfg]) => {
      const c = byKey.get(`${device}/${channel}`);
      const dev = c ? (c.gpu?.name || c.device_name || device) : device;
      return { dev, name: c ? chanName(c) : channel, mode: this.#modeText(c, cfg), absent: !c };
    }));
    if (!rows.length) return this.#part('fans', t('fans'), t('fansHelp'), edit, html`<p class="pfs-none">${t('notSet')}</p>`);
    return this.#part('fans', t('fans'), t('fansHelp'), edit, html`<dl class="pfs-kv">${rows.map((r) => html`<div class=${r.absent ? 'is-absent' : ''}>
      <dt title=${`${r.dev} · ${r.name}`}><span class="pfs-dev">${r.dev}</span> ${r.absent ? t('notConnected', { name: r.name }) : r.name}</dt><dd>${r.mode}</dd></div>`)}</dl>`);
  }

  /** What a profile's preset did on a card: a short word, its reason in the tooltip. @param {any} st */
  #gpuState(st) {
    const why = String(st?.error || '');
    switch (st?.state) {
      case 'applied': return html`<span class="pfs-ok" role="img" aria-label=${t('onCard')} title=${t('onCard')}>${icon('check')}</span>`;
      case 'changed': return html`<cd-badge title=${t('gpuChangedTitle')}>${t('gpuChanged')}</cd-badge>`;
      case 'waiting': return html`<cd-badge title=${t('gpuWaitingTitle')}>${t('gpuWaiting')}</cd-badge>`;
      case 'skipped': return html`<cd-badge tone="warn" title=${why || nothing}>${t('gpuSkipped')}</cd-badge>`;
      case 'failed': return html`<cd-badge tone="warn" title=${why || nothing}>${t('gpuFailed')}</cd-badge>`;
      case 'restore_failed': return html`<cd-badge tone="bad" title=${why || nothing}>${t('gpuRestoreFailed')}</cd-badge>`;
      default: return nothing;
    }
  }

  /** Only the cards the profile gives a preset; the others keep their own values. @param {string} n */
  #gpuPart(n) {
    const edit = this.#edit(n, t('pagePerformance'), '#/performance');
    const x = this.detail?.name === n ? this.detail.settings : undefined;
    if (x === null || this.gpus === false) return this.#part('gpu', t('gpu'), t('gpuHelp'), nothing, html`<p class="pfs-none">${t('notAvailable')}</p>`);
    if (!x) return this.#part('gpu', t('gpu'), t('gpuHelp'), edit, html`<p class="pfs-none">${t('reading')}</p>`);
    const set = isObj(x.gpu) ? x.gpu : {};
    if (!Object.keys(set).length) return this.#part('gpu', t('gpu'), t('gpuHelp'), edit, html`<p class="pfs-none">${t('notSet')}</p>`);
    if (!this.gpus) return this.#part('gpu', t('gpu'), t('gpuHelp'), edit, html`<p class="pfs-none">${t('reading')}</p>`);
    const cards = Array.isArray(this.gpus.gpus) ? this.gpus.gpus.filter((/** @type {any} */ g) => isObj(g) && g.id) : [];
    const names = numberSame(cards.map((/** @type {any} */ g) => g.name || g.id));
    const presets = isObj(this.gpus.presets) ? this.gpus.presets : {};
    const status = isObj(x.gpu_status) ? x.gpu_status : {};
    const rows = Object.entries(set).map(([id, value]) => {
      const i = cards.findIndex((/** @type {any} */ g) => g.id === id);
      const p = (Array.isArray(presets[id]) ? presets[id] : []).find((/** @type {any} */ q) => q?.id === value);
      const st = isObj(status[id]) && status[id].profile === n ? status[id] : null;
      return { name: i >= 0 ? names[i] : t('notConnected', { name: id }), preset: p ? (p.builtin ? t('cardDefaults') : p.name) : t('presetGone', { id: value }), absent: i < 0, st };
    });
    return this.#part('gpu', t('gpu'), t('gpuHelp'), edit, html`<dl class="pfs-kv">${rows.map((r) => html`<div class=${r.absent ? 'is-absent' : ''}>
      <dt title=${r.name}>${r.name}</dt><dd>${r.preset}${r.st ? html` ${this.#gpuState(r.st)}` : nothing}</dd></div>`)}</dl>`);
  }

  /**
   * The monitors, where they can be set: what the profile sets on each, chosen
   * right here (no other page has them). One it sets that isn't connected shows too.
   * @param {string} n
   */
  #displaysPart(n) {
    const x = this.detail?.name === n ? this.detail.settings : undefined;
    const set = isObj(x?.displays) ? x.displays : {};
    const list = Array.isArray(this.displays?.displays) ? this.displays.displays.filter((/** @type {any} */ d) => isObj(d) && d.id) : [];
    if (!x || !list.length) return nothing;
    const gone = Object.keys(set).filter((id) => !list.some((/** @type {any} */ d) => d.id === id))
      .map((id) => ({ id, name: t('notConnected', { name: set[id].name || id }), hdr: set[id].hdr ?? null, refresh_rates: set[id].refresh ? [set[id].refresh] : [], absent: true }));
    const levels = Array.from({ length: 21 }, (_, i) => 100 - i * 5);
    const off = !onThisPc();
    const pick = (/** @type {any} */ d, /** @type {string} */ role, /** @type {string} */ label, /** @type {any[]} */ options, /** @type {string} */ value, /** @type {(v: string) => object} */ change) => html`<cd-select
      small data-role=${role} label=${label} hide-label .options=${options} .value=${live(value)} ?disabled=${off}
      @change=${(/** @type {Event} */ e) => this.#setDisplay(n, d, change(/** @type {any} */ (e.target).value))}></cd-select>`;
    const row = (/** @type {any} */ d) => {
      const mine = isObj(set[d.id]) ? set[d.id] : {};
      const rates = [...new Set([...(d.refresh_rates || []), ...(mine.refresh ? [mine.refresh] : [])])].sort((a, b) => b - a);
      const st = x.active && isObj(x.display_status?.[d.id]) ? x.display_status[d.id] : null;
      return html`<div class=${d.absent ? 'is-absent' : ''} data-display=${d.id}>
        <dt title=${screenName(d.name)}>${screenName(d.name)}${st ? html` ${this.#displayState(st)}` : nothing}</dt>
        <dd>
          ${typeof d.hdr === 'boolean' || typeof mine.hdr === 'boolean' ? pick(d, 'hdr', t('hdrOf', { name: d.name }),
            [{ value: '', label: t('hdrAsIs') }, { value: 'on', label: t('hdrOn') }, { value: 'off', label: t('hdrOff') }],
            typeof mine.hdr === 'boolean' ? (mine.hdr ? 'on' : 'off') : '', (v) => ({ hdr: v ? v === 'on' : undefined })) : nothing}
          ${rates.length ? pick(d, 'refresh', t('rateOf', { name: d.name }),
            [{ value: '', label: t('rateAsIs') }, ...rates.map((hz) => ({ value: String(hz), label: t('hz', { n: hz }) }))],
            mine.refresh ? String(mine.refresh) : '', (v) => ({ refresh: v ? Number(v) : undefined })) : nothing}
          ${this.lights.has(d.id) || typeof mine.brightness === 'number' ? pick(d, 'brightness', t('lightOf', { name: d.name }),
            [{ value: '', label: t('lightAsIs') }, ...[...new Set([...levels, ...(typeof mine.brightness === 'number' ? [mine.brightness] : [])])].sort((a, b) => b - a).map((n) => ({ value: String(n), label: t('lightAt', { n }) }))],
            typeof mine.brightness === 'number' ? String(mine.brightness) : '', (v) => ({ brightness: v ? Number(v) : undefined })) : nothing}
        </dd></div>`;
    };
    return this.#part('displays', t('displays'), [t('displaysHelp'), ...(this.lights.size ? [t('lightHelp')] : [])], nothing, html`<dl class="pfs-kv pfs-displays">${[...list, ...gone].map(row)}</dl>`);
  }

  /** What the running profile did to a monitor: a short word, its reason in the tooltip. @param {any} st */
  #displayState(st) {
    if (st.state === 'changed') return html`<cd-badge title=${t('displayChanged')}>${t('gpuChanged')}</cd-badge>`;
    if (st.state === 'failed') return html`<cd-badge tone="warn" title=${st.error || nothing}>${t('gpuFailed')}</cd-badge>`;
    return nothing;
  }

  /**
   * Sets something on a monitor in profile `n`; shown at once.
   * @param {string} n @param {any} d  The monitor. @param {object} change  `hdr`, `refresh` or `brightness`; undefined leaves it as it is.
   */
  async #setDisplay(n, d, change) {
    const x = this.detail?.name === n ? this.detail.settings : null;
    if (!x) return;
    const before = isObj(x.displays) ? x.displays : {};
    const mine = { ...before[d.id], ...change, name: d.absent ? before[d.id]?.name : d.name };
    const displays = { ...before, [d.id]: JSON.parse(JSON.stringify(mine)) };
    if (mine.hdr === undefined && mine.refresh === undefined && mine.brightness === undefined) delete displays[d.id];
    x.displays = displays;
    this.requestUpdate();
    try {
      // Read again right before: only this monitor changes, the others stay as set elsewhere.
      const { answer } = await saveMerged({
        read: () => api.get(`/api/profiles/${enc(n)}/settings`),
        merge: (now) => ({ displays: mergeMap(before, displays, isObj(now?.displays) ? now.displays : {}) }),
        write: (body) => api.put(`/api/profiles/${enc(n)}/settings`, body),
      });
      this.#saved(n, answer);
    } catch (e) {
      x.displays = before;
      this.requestUpdate();
      reportError(e, t('saveFailed'));
    }
  }

  /**
   * Settings of profile `n` as the service saved them; read again a moment after,
   * when a running profile has been applied.
   * @param {string} n @param {any} saved
   */
  #saved(n, saved) {
    if (this.detail?.name === n && isObj(saved)) this.detail = { ...this.detail, settings: saved };
    this.#refresh();
    if (saved?.active) setTimeout(() => { if (this.isConnected) this.#readDetail(true); }, 3500);
  }

  /** The rules that choose a profile; one opens in Automatic. @param {string} n */
  #chosenPart(n) {
    const mine = this.rules.map((r, i) => ({ r, i })).filter(({ r }) => r.profile === n);
    const add = html`<cd-button class="pf-go" small ghost icon-only icon="plus" label=${t('addRuleFor', { name: n })} @click=${() => this.#addRule(n)}></cd-button>`;
    return this.#part('chosen', t('chosenBy'), t('chosenHelp'), add, mine.length
      ? html`<ul class="pfs-rules" role="list">${mine.map(({ r, i }) => {
        const mark = ruleMark(this.rules, i, store.profile, store.profileNames);
        const tw = timeWords(r.time);
        return html`<li class=${r.enabled === false ? 'off' : ''}>
          <button type="button" class="pfs-rule" @click=${() => this.#openRule(r)}>
            <span class="pfs-rule-no">${i + 1}</span>
            <span class="pfs-rule-what">${waitsFor(r) || (tw.span ? '' : t('anyProgram'))}${tw.span ? html` <span class="pfs-faint">${tw.span}${tw.days ? ` ${tw.days}` : ''}</span>` : nothing}</span>
            ${mark === 'now' ? html`<span class="pf-now" title=${t('markNowTitle')}>${t('markNow')}</span>`
              : mark === 'held' ? html`<span class="pf-held" title=${t('markHeldTitle', { name: store.profile.active })}>${t('markHeld')}</span>`
                : r.enabled === false ? html`<span class="pfs-faint">${t('off')}</span>` : nothing}
          </button></li>`;
      })}</ul>`
      : html`<p class="pfs-none">${t('onlyYou')}</p>`);
  }

  /** The hotkey that switches to it, or the way to one; nothing where it can't be set. @param {string} n */
  #hotkeyPart(n) {
    if (!this.hotkeys) return nothing;
    /** @type {import('./keyboard/hotkey-dialog.js').Action} */
    const action = { action: 'profile', name: n };
    const mine = this.hotkeys.find(does(action));
    const set = async () => { await hotkeyFor(action); await this.#readHotkeys(); };
    return this.#part('hotkey', t('hotkey'), t('hotkeyHelp'), mine
      ? html`<cd-keys value=${mine.key} sign=${mine.sign ?? nothing}></cd-keys>
        <cd-button class="pf-go" small ghost icon-only icon="edit" label=${t('hotkeyChange')} data-role="hotkey" @click=${set}></cd-button>`
      : html`<cd-button class="pf-go" small ghost icon="plus" label=${t('hotkeySet')} data-role="hotkey" @click=${set}></cd-button>`, nothing);
  }

  /** @param {string} n */
  #sheetBody(n) {
    if (!n || !store.profileNames.includes(n)) return nothing;
    const s = slotsOf(store.profileSummary?.[n]);
    const running = n === store.profile.active;
    const held = this.#held(n);
    const here = onThisPc();
    const state = this.#stateText(n);
    return html`<div class="pfs">
      <div class="pfs-top" data-part="state">
        ${running ? html`<cd-profile-stage class="pfs-look" label=${t('lookLabel', { name: n })}></cd-profile-stage>`
          : s ? bandsOf(layerBands(s.top.length ? s.top : s.own), 'pfs-strip') : html`<span class="pfs-strip pf-sw-wait"></span>`}
        <div class="pfs-state">
          <span class=${running ? 'pfs-state-text run' : 'pfs-state-text'}>${state || t('notRunning')}</span>
          <cd-button small ghost icon-only icon="edit" label=${t('renameName', { name: n })} data-role="rename" ?disabled=${!here} title=${here ? nothing : t('onlyHere')}
            @click=${() => this.#rename(n)}></cd-button>
          ${running ? nothing : html`<cd-button primary small icon="play" label=${t('run')} full-label=${t('runName', { name: n })} data-role="run-now" autofocus
            ?busy=${this.switching === n} @click=${() => this.#run(n)}></cd-button>`}
        </div>
      </div>
      ${this.#lightingPart(n)}
      ${this.#fansPart(n)}
      ${this.#gpuPart(n)}
      ${this.#displaysPart(n)}
      <cd-profile-devices .name=${n} .settings=${this.detail?.name === n ? this.detail.settings : null} .devices=${store.devices}
        @saved=${(/** @type {CustomEvent} */ e) => this.#saved(n, e.detail)}></cd-profile-devices>
      ${this.#chosenPart(n)}
      ${this.#hotkeyPart(n)}
      <div class="pfs-manage">
        <cd-button small icon="dup" label=${t('duplicateBtn')} data-role="duplicate" @click=${() => this.#duplicate(n)}></cd-button>
        <cd-button small icon="download" label=${t('export')} data-role="export" @click=${() => this.#export(n)}></cd-button>
        <span class="pfs-delete">
          <cd-button small danger icon="trash" label=${t('deleteBtn')} data-role="delete" ?disabled=${!!held || !here} title=${here ? nothing : t('onlyHere')}
            @click=${() => this.#remove(n)}></cd-button>
          ${held ? html`<cd-help label=${t('whyNotDelete')} .text=${held} data-role="delete-why"></cd-help>` : nothing}
        </span>
      </div>
    </div>`;
  }

  /* ─── The rules ─── */

  /**
   * Saves the rules as they are on the page (the complete ones), after the
   * writes before it; nothing when that changes nothing. The rules are read
   * again right before, and only what changed here goes into them. Rejects when
   * it failed.
   */
  #write() {
    const run = async () => {
      const page = this.rules.filter(isSaved);
      const after = page.map(cleanRule);
      if (JSON.stringify(after) === this.savedJson) return;
      const before = JSON.parse(this.savedJson || '[]');
      const keys = new Map(after.map((c, i) => [c, SAVED.get(page[i]) ?? ruleText(c)]));
      const key = (/** @type {any} */ r) => keys.get(r) ?? ruleText(r);
      const { next } = await saveMerged({
        read: () => api.get('/api/settings'),
        merge: (s) => {
          const games = isObj(s?.games) ? clone(s.games) : {};
          const now = (Array.isArray(games.auto_profiles) ? games.auto_profiles : []).filter(isObj);
          games.auto_profiles = mergeList(before, after, now, key);
          return { games };
        },
        write: (body) => api.patch('/api/settings', body),
      });
      this.#took(next.games.auto_profiles, page, after);
      loadProfiles().catch(() => {});
    };
    const p = this.writing.catch(() => {}).then(run);
    this.writing = p;
    return p;
  }

  /**
   * The rules as saved (`list`), from the page's rules `page` written as `after`:
   * rules from elsewhere show; what changed on the page meanwhile (a rule added,
   * removed or being typed in) stays as it is.
   * @param {any[]} list @param {any[]} page @param {any[]} after
   */
  #took(list, page, after) {
    this.savedJson = JSON.stringify(list.map(cleanRule));
    after.forEach((c, i) => SAVED.set(page[i], ruleText(c)));
    if (JSON.stringify(list) === JSON.stringify(after)) return;
    const mine = new Map(after.map((c, i) => [c, page[i]]));
    const wrote = new Set(page);
    const there = new Set(this.rules);
    const shown = list.map((x) => {
      const r = mine.get(x);
      if (r) return r;
      const c = clone(x);
      SAVED.set(c, ruleText(c));
      return c;
    }).filter((r) => !wrote.has(r) || there.has(r));
    this.rules.forEach((r, i) => { if (!wrote.has(r)) shown.splice(Math.min(i, shown.length), 0, r); });
    this.rules = shown;
  }

  /**
   * A change of the rules: saved at once; with `text`, a toast with Undo that
   * puts `before` back. A failure is said, and the rules are read again.
   * @param {any[]} [before] @param {string} [text]
   */
  async #changed(before, text) {
    this.requestUpdate();
    clearTimeout(this.typingTimer);
    try {
      await this.#write();
    } catch (e) {
      reportError(e, t('saveFailed'));
      this.editing = 0;
      await this.#loadRules();
      return;
    }
    if (!before || !text) return;
    toast(text, {
      kind: 'ok',
      undo: async () => {
        this.rules = before;
        this.editing = 0;
        try {
          await this.#write();
          toast(t('undone'), { kind: 'ok', timeout: 1800 });
        } catch (e) {
          reportError(e, t('saveFailed'));
          await this.#loadRules();
        }
      },
    });
  }

  /** Typing: saved once it pauses. */
  #typed() {
    this.requestUpdate();
    clearTimeout(this.typingTimer);
    this.typingTimer = window.setTimeout(() => this.#changed(), 800);
  }

  /** @param {string} [profile] */
  #addRule(profile) {
    const r = { enabled: true, process: '', profile: profile || store.profile.selected || store.profileNames[0] || '', pause_devices: [] };
    this.rules = [...this.rules, r];
    this.editing = keyOf(r);
    if (profile && !matchMedia('(min-width: 900px)').matches) this.#closeSheet();
    this.updateComplete.then(() => {
      this.querySelector(`[data-rule="${keyOf(r)}"]`)?.scrollIntoView({ block: 'nearest' });
      const input = /** @type {any} */ (this.querySelector('.pfr-editor cd-input.pf-proc'));
      input?.updateComplete.then(() => input.control?.focus());
    });
  }

  /** Opens a rule's editor (from the sheet). @param {any} r */
  #openRule(r) {
    this.editing = keyOf(r);
    if (!matchMedia('(min-width: 900px)').matches) this.#closeSheet();
    this.updateComplete.then(() => this.querySelector(`[data-rule="${keyOf(r)}"]`)?.scrollIntoView({ block: 'center' }));
  }

  /** @param {number} from @param {number} to @param {boolean} [refocus]  the grip keeps the focus */
  #move(from, to, refocus = false) {
    if (from === to || to < 0 || to >= this.rules.length) return;
    const before = this.rules;
    const r = before[from];
    this.rules = moveRule(before, from, to);
    if (refocus) this.updateComplete.then(() => /** @type {HTMLElement | null} */ (this.querySelector(`[data-rule="${keyOf(r)}"] .pfr-grip`))?.focus());
    this.#changed(before, t('moved', { n: from + 1, m: to + 1 }));
  }

  /** @param {number} i */
  #removeRule(i) {
    const before = this.rules;
    this.rules = before.filter((_, j) => j !== i);
    if (this.editing === keyOf(before[i])) this.editing = 0;
    this.#changed(before, t('removed', { n: i + 1 }));
  }

  /** @param {any} r @param {number} i @param {boolean} on */
  #turn(r, i, on) {
    const before = this.rules.map((x) => (x === r ? { ...x } : x));
    r.enabled = on;
    this.rules = [...this.rules];
    // The copy of the rule as it was takes its key, so Undo keeps its row.
    RULE_KEYS.set(before[i], keyOf(r));
    this.#changed(before, on ? t('ruleOn', { n: i + 1 }) : t('ruleOff', { n: i + 1 }));
  }

  /**
   * Drags a rule by its grip: the rows show where it would go, it moves on
   * release. A press without moving does nothing (the arrow keys move it too).
   * @param {PointerEvent} ev @param {any} r
   */
  #drag(ev, r) {
    if (ev.button !== 0) return;
    const startY = ev.clientY;
    const life = new AbortController();
    let moved = false;
    const rows = () => /** @type {HTMLElement[]} */ ([...this.querySelectorAll('.pfr-item')]);
    const onMove = (/** @type {PointerEvent} */ e) => {
      if (e.pointerId !== ev.pointerId) return;
      if (!moved && Math.abs(e.clientY - startY) < 4) return;
      moved = true;
      e.preventDefault();
      this.dragging = keyOf(r);
      const list = rows();
      const at = list.findIndex((x) => { const b = x.getBoundingClientRect(); return e.clientY < b.top + b.height / 2; });
      this.dropAt = at < 0 ? list.length : at;
    };
    const end = (/** @type {PointerEvent} */ e, cancelled = false) => {
      if (e.pointerId !== ev.pointerId) return;
      life.abort();
      const from = this.rules.indexOf(r);
      const drop = this.dropAt;
      this.dragging = 0;
      this.dropAt = -1;
      if (!moved || cancelled || from < 0 || drop < 0) return;
      const to = drop > from ? drop - 1 : drop;
      this.#move(from, to);
    };
    window.addEventListener('pointermove', onMove, { signal: life.signal });
    window.addEventListener('pointerup', (e) => end(e), { signal: life.signal });
    window.addEventListener('pointercancel', (e) => end(e, true), { signal: life.signal });
    ev.preventDefault();
    /** @type {HTMLElement} */ (ev.currentTarget).focus({ preventScroll: true });
  }

  /** The program fields suggest programs (ui.js, combobox): once each, when it is in the page. */
  #attachPickers() {
    for (const el of /** @type {NodeListOf<HTMLElement & { control?: HTMLInputElement, updateComplete: Promise<unknown> }>} */ (this.querySelectorAll('cd-input.pf-proc:not([data-picker])'))) {
      el.setAttribute('data-picker', '');
      el.updateComplete.then(() => {
        if (!el.control) return;
        combobox(el.control, () => {
          const seen = new Set();
          /** @type {{ value: string, label: string, group: string }[]} */
          const items = [];
          const add = (/** @type {string} */ value, /** @type {string} */ label, /** @type {string} */ group) => {
            const k = normProc(value);
            if (!k || seen.has(k)) return;
            seen.add(k);
            items.push({ value, label, group });
          };
          add('aces.exe', 'War Thunder', t('knownGames'));
          for (const p of this.processes || []) add(p, '', t('runningNow'));
          return items;
        }, /** @type {any} */ ({
          onPick: (/** @type {{ value: string, group: string }} */ it) => {
            const r = this.rules.find((x) => String(keyOf(x)) === el.dataset.rule);
            if (r) { r.process = it.value; this.#markGame(r, it.group === t('knownGames')); this.#changed(); }
          },
        }));
      });
    }
  }

  /** Windows' own file picker: only the file name is kept, so the rule matches wherever the program is. @param {any} r */
  #browse(r) {
    const picker = document.createElement('input');
    picker.type = 'file';
    picker.accept = '.exe,application/x-msdownload';
    picker.addEventListener('change', () => {
      const file = picker.files?.[0];
      if (file) { r.process = file.name; this.#markGame(r); this.#changed(); }
    }, { once: true });
    picker.click();
  }

  /** The editor under a rule's row. @param {any} r @param {number} i */
  #editor(r, i) {
    const n = i + 1;
    const on = isObj(r.time);
    const t0 = on ? r.time : { from: '18:00', to: '23:00' };
    const days = daysOf(t0).days;
    const names = store.profileNames;
    /** @type {{ value: string, label: string, disabled?: boolean }[]} */
    const options = [{ value: '', label: t('onlyPauses') }, ...names.map((p) => ({ value: p, label: p }))];
    if (r.profile && !names.includes(r.profile)) options.push({ value: r.profile, label: t('profileGone', { name: r.profile }) });
    const ids = Array.isArray(r.pause_devices) ? r.pause_devices : (r.pause_devices = []);
    const devs = Array.isArray(store.devices) ? store.devices : [];
    const known = new Set(devs.map((/** @type {any} */ d) => d.id));
    const pausable = [...devs.map((/** @type {any} */ d) => ({ id: d.id, name: d.name })), ...ids.filter((/** @type {string} */ id) => !known.has(id)).map((/** @type {string} */ id) => ({ id, name: t('notConnected', { name: id }) }))];
    const day = (/** @type {string} */ id, /** @type {boolean} */ v) => {
      if (!isObj(r.time)) return;
      const chosen = new Set(daysOf(r.time).days);
      if (v) chosen.add(id); else chosen.delete(id);
      const list = DAYS.map((d) => d[0]).filter((d) => chosen.has(d));
      if (list.length && list.length < 7) r.time.days = list; else delete r.time.days;
      this.#changed();
    };
    const setTime = (/** @type {'from' | 'to'} */ k, /** @type {string} */ v) => {
      if (!isObj(r.time)) return;
      r.time[k] = v;
      if (clockMinutes(v) !== null) this.#changed(); else this.requestUpdate();
    };
    const can = this.triggers?.available;
    const only = (/** @type {'fullscreen_game' | 'microphone'} */ k, /** @type {string} */ label) => html`<label class="chip" title=${can && !can[k] ? t('notHere') : ''}>
      <input type="checkbox" data-while=${k} .checked=${live(r[k] === true)} ?disabled=${!!can && !can[k] && r[k] !== true}
        @change=${(/** @type {Event} */ e) => { if (/** @type {HTMLInputElement} */ (e.target).checked) r[k] = true; else delete r[k]; this.#changed(); }}><span>${label}</span></label>`;
    /** @type {{ usb: string, name: string, candela: boolean }[]} */
    const plugged = Array.isArray(this.triggers?.devices) ? this.triggers.devices : [];
    // Two models with one name ("USB keyboard") are told apart by their ids.
    const nameOf = (/** @type {{ usb: string, name?: string }} */ d) => (!d.name ? d.usb : plugged.some((x) => x.name === d.name && x.usb !== d.usb) ? `${d.name} (${d.usb})` : d.name);
    /** @type {{ value: string, label: string, group?: string }[]} */
    const deviceOptions = [{ value: '', label: t('anyDevice') }];
    if (r.device?.usb && !plugged.some((d) => d.usb === r.device.usb)) {
      deviceOptions.push({ value: r.device.usb, label: this.triggers?.devices ? t('deviceAway', { name: nameOf(r.device) }) : nameOf(r.device) });
    }
    for (const own of [true, false]) {
      for (const d of plugged) if (!!d.candela === own) deviceOptions.push({ value: d.usb, label: nameOf(d), group: t(own ? 'devicesCandela' : 'devicesOther') });
    }
    return html`<div class="pfr-editor" data-part="rule-editor">
      <span class="pfr-label">${t('program')}</span>
      <div class="pfr-field">
        <cd-input class="pf-proc" data-rule=${String(keyOf(r))} label=${t('programOf', { n })} hide-label placeholder=${t('anyProgram')} .value=${live(r.process || '')}
          @input=${(/** @type {Event} */ e) => { r.process = String(/** @type {any} */ (e.target).value || '').trim(); this.#markGame(r); this.#typed(); }}
          @change=${() => this.#changed()}></cd-input>
        <cd-button small icon="folder" label=${t('browse')} title=${t('browseTitle')} @click=${() => this.#browse(r)}></cd-button>
        ${r.process ? html`<label class="chip pfr-game"><input type="checkbox" aria-label=${t('isGameOf', { n })} .checked=${live(r.game !== false)}
          @change=${(/** @type {Event} */ e) => { r.game = /** @type {HTMLInputElement} */ (e.target).checked; this.#changed(); }}><span>${t('isGame')}</span></label>
        <cd-help label=${t('gameAbout')} .text=${t('gameHelp')}></cd-help>` : nothing}
      </div>
      <span class="pfr-label">${t('while')} <cd-help label=${t('whileAbout')} .text=${t('whileHelp')}></cd-help></span>
      <div class="pfr-field">
        ${r.private === true ? html`<span class="pfs-faint">${t('shownOnPc')}</span>`
          : html`<div class="chips pfr-while" role="group" aria-label=${t('whileOf', { n })}>${only('fullscreen_game', t('fullscreenGame'))}${only('microphone', t('microphone'))}</div>`}
      </div>
      ${r.private === true ? nothing : html`<span class="pfr-label">${t('device')} <cd-help label=${t('deviceAbout')} .text=${t('deviceHelp')}></cd-help></span>
      <div class="pfr-field">
        <cd-select small class="pfr-device" label=${t('deviceOf', { n })} hide-label .options=${deviceOptions} .value=${live(r.device?.usb || '')}
          @change=${(/** @type {Event} */ e) => {
            const usb = String(/** @type {any} */ (e.target).value || '');
            const d = plugged.find((x) => x.usb === usb);
            if (!usb) delete r.device;
            else if (d) r.device = { usb, ...(d.name ? { name: d.name } : {}) };
            this.#changed();
          }}></cd-select>
      </div>`}
      <span class="pfr-label">${t('time')}</span>
      <div class="pfr-field">
        <cd-switch label=${t('onlyAtTimes', { n })} hide-label ?checked=${on}
          @change=${(/** @type {Event} */ e) => { if (/** @type {any} */ (e.target).checked) r.time = { from: '18:00', to: '23:00' }; else delete r.time; this.#changed(); }}></cd-switch>
        ${on ? html`
          <cd-input type="time" class="pfr-time" label=${t('from', { n })} hide-label .value=${live(t0.from || '')}
            @change=${(/** @type {Event} */ e) => setTime('from', /** @type {any} */ (e.target).value)}></cd-input>
          <span class="pfs-faint" aria-hidden="true">–</span>
          <cd-input type="time" class="pfr-time" label=${t('until', { n })} hide-label .value=${live(t0.to || '')}
            @change=${(/** @type {Event} */ e) => setTime('to', /** @type {any} */ (e.target).value)}></cd-input>
          <div class="chips pfr-days" role="group" aria-label=${t('daysOf', { n })}>${DAYS.map(([id], k) => {
            const dn = dayNames(k);
            return html`<label class="chip" title=${dn.long}>
              <input type="checkbox" aria-label=${dn.long} .checked=${live(days.includes(id))}
                @change=${(/** @type {Event} */ e) => day(id, /** @type {HTMLInputElement} */ (e.target).checked)}><span>${dn.short}</span></label>`;
          })}</div>
          <cd-help label=${t('timesAbout')} .text=${t('timesHelp')}></cd-help>`
          : html`<span class="pfs-faint">${t('anyTime')}</span>`}
      </div>
      <span class="pfr-label">${t('profile')}</span>
      <div class="pfr-field">
        <cd-select small label=${t('profileOf', { n })} hide-label .options=${options} .value=${live(r.profile || '')}
          @change=${(/** @type {Event} */ e) => { r.profile = /** @type {any} */ (e.target).value; this.#changed(); }}></cd-select>
      </div>
      <span class="pfr-label">${t('pause')} <cd-help label=${t('pauseAbout')} .text=${t('pauseHelp')}></cd-help></span>
      <div class="pfr-field">
        <div class="chips pfr-pause" role="group" aria-label=${t('pauseOf', { n })}>${pausable.map((d) => html`<label class="chip">
          <input type="checkbox" .checked=${live(ids.includes(d.id))} @change=${(/** @type {Event} */ e) => {
            const v = /** @type {HTMLInputElement} */ (e.target).checked;
            r.pause_devices = v ? [...new Set([...ids, d.id])] : ids.filter((/** @type {string} */ x) => x !== d.id);
            this.#changed();
          }}><span>${d.name}</span></label>`)}</div>
      </div>
      <div class="pfr-editor-end">
        <cd-button small icon="check" label=${t('done')} @click=${() => { this.editing = 0; this.#changed(); }}></cd-button>
      </div>
    </div>`;
  }

  /** @param {any} r @param {number} i @param {number} count */
  #ruleRow(r, i, count) {
    const n = i + 1;
    const key = keyOf(r);
    const open = this.editing === key;
    const tw = timeWords(r.time);
    const mark = ruleMark(this.rules, i, store.profile, store.profileNames);
    const issue = ruleIssue(r);
    const problem = issue === 'empty' ? t('issueEmpty') : issue === 'time' ? t('issueTime') : issue === 'profile' ? t('issueProfile') : '';
    const paused = Array.isArray(r.pause_devices) ? r.pause_devices : [];
    const pausedNames = paused.map((/** @type {string} */ id) => (store.devices || []).find((/** @type {any} */ d) => d.id === id)?.name || id);
    const known = store.profileNames.includes(r.profile);
    const s = slotsOf(store.profileSummary?.[r.profile]);
    const items = () => [
      { label: open ? t('closeEditor') : t('edit'), icon: 'edit', run: () => { this.editing = open ? 0 : key; } },
      { label: t('moveUp'), icon: 'up', disabled: i === 0, run: () => this.#move(i, i - 1) },
      { label: t('moveDown'), icon: 'down', disabled: i === count - 1, run: () => this.#move(i, i + 1) },
      { separator: /** @type {const} */ (true) },
      { label: t('remove'), icon: 'trash', danger: true, run: () => this.#removeRule(i) },
    ];
    const drop = this.dragging ? (this.dropAt === i ? 'drop-before' : this.dropAt === count && i === count - 1 ? 'drop-after' : '') : '';
    const cls = ['pfr', r.enabled === false && 'off', open && 'is-open', mark && `is-${mark}`, problem && 'is-bad', this.dragging === key && 'is-drag'].filter(Boolean).join(' ');
    const waits = conditionsOf(r, { running: (p) => this.#isRunning(p), now: this.triggers?.now });
    const what = [waitsFor(r) || t('anyProgram'), tw.span ? `${tw.span}${tw.days ? ` ${tw.days}` : ''}` : t('anyTime'), r.profile || t('onlyPauses')].join(', ');
    return html`<li class=${['pfr-item', drop].filter(Boolean).join(' ')} data-rule=${String(key)}>
      <div class=${cls} ${actions({ name: t('ruleOpen', { n, what: ruleWhat(r) }), items })}>
        <button type="button" class="pfr-grip" aria-label=${t('grip', { n })} aria-describedby="pf-move-help" title=${t('gripTitle')}
          @pointerdown=${(/** @type {PointerEvent} */ e) => this.#drag(e, r)}
          @keydown=${(/** @type {KeyboardEvent} */ e) => {
            const d = e.key === 'ArrowUp' ? -1 : e.key === 'ArrowDown' ? 1 : 0;
            if (!d || e.altKey || e.ctrlKey || e.metaKey) return;
            e.preventDefault();
            this.#move(i, i + d, true);
          }}>${icon('grip')}<span class="pfr-no" aria-hidden="true">${n}</span></button>
        <cd-switch label=${t('ruleUse', { n })} hide-label ?checked=${live(r.enabled !== false)}
          @change=${(/** @type {Event} */ e) => this.#turn(r, i, !!(/** @type {any} */ (e.target).checked))}></cd-switch>
        <button type="button" class="pfr-main" aria-expanded=${open ? 'true' : 'false'} aria-label=${t('ruleOpen', { n, what })}
          @click=${() => { this.editing = open ? 0 : key; }}>
          <span class=${waits.length ? 'pfr-waits' : 'pfr-waits pfs-faint'} title=${waits.length > 1 ? waitsFor(r) : nothing}>${waits.length ? waits.map((c, k) => html`${k ? html`<span class="pfs-faint"> + </span>` : nothing}<span
            class=${c.kind === 'process' ? 'pfr-proc' : ''} data-waits=${c.kind}>${conditionWords(c)}${c.met ? html`<span class="pf-dot" title=${c.kind === 'process' ? t('runningNow') : t('soNow')}></span>` : nothing}</span>`) : t('anyProgram')}</span>
          <span class=${tw.span ? 'pfr-time-text' : 'pfr-time-text pfs-faint'}>${tw.span ? html`${tw.span}${tw.days ? html` <span class="pfs-faint">${tw.days}</span>` : nothing}` : t('anyTime')}</span>
          <span class="pfr-to">${icon('chev')}${r.profile ? html`<span class="pfr-sw-box">${s ? bandsOf(layerBands(s.top.length ? s.top : s.own), 'pfr-sw') : html`<span class="pfr-sw pf-sw-wait"></span>`}</span>
            <span class=${known ? 'pfr-prof' : 'pfr-prof is-bad'}>${known ? r.profile : t('profileGone', { name: r.profile })}</span>` : html`<span class="pfr-prof pfs-faint">${t('onlyPauses')}</span>`}</span>
        </button>
        <span class="pfr-mark">${problem ? html`<span class="pfr-bad" role="img" aria-label=${problem} title=${problem}>${icon('warn')}</span>`
          : mark === 'now' ? html`<span class="pf-now" title=${t('markNowTitle')}>${t('markNow')}</span>`
            : mark === 'held' ? html`<span class="pf-held" title=${t('markHeldTitle', { name: store.profile.active })}>${t('markHeld')}</span>`
              : mark === 'pauses' ? html`<span class="pf-held" title=${t('markPausesTitle')}>${t('markPauses')}</span>` : nothing}</span>
        <span class=${paused.length ? 'pfr-pause' : 'pfr-pause is-none'} role="img" aria-label=${paused.length ? t('pauses', { n: paused.length, names: pausedNames.join(', ') }) : t('pausesNone')}
          title=${paused.length ? t('pauses', { n: paused.length, names: pausedNames.join(', ') }) : t('pausesNone')}>${paused.length ? html`${icon('pause')}<span aria-hidden="true">${paused.length}</span>` : nothing}</span>
        <cd-menu label=${t('moreFor', { n })} placement="bottom-end" .items=${items()}>
          <cd-button small ghost icon-only icon="more" label=${t('moreFor', { n })}></cd-button>
        </cd-menu>
      </div>
      ${open ? this.#editor(r, i) : nothing}
    </li>`;
  }

  #rulesSection() {
    const add = html`<cd-button small icon="plus" label=${t('addRule')} data-role="add-rule" @click=${() => this.#addRule()}></cd-button>`;
    return html`<section class="pf-rules-sec" aria-labelledby="pf-rules-h" data-part="pf-auto-rules">
      <div class="pf-sec-head">
        <h2 id="pf-rules-h">${t('rules')}</h2>${this.rules.length ? html`<span class="pf-count">${this.rules.length}</span>` : nothing}
        <cd-help label=${t('rules')} .text=${t('rulesHelp')}></cd-help>
        <span class="pf-sec-tools">${add}</span>
      </div>
      <p id="pf-move-help" hidden>${t('moveHelp')}</p>
      ${!this.rulesLoaded ? html`<p class="pfs-none" role="status">${t('loading')}</p>`
        : this.rules.length ? html`<ol class="pfr-list" role="list">${repeat(this.rules, (r) => keyOf(r), (r, i) => this.#ruleRow(r, i, this.rules.length))}</ol>`
          : html`<div class="pf-empty" data-part="no-rules">${t('noRules')}</div>`}
    </section>`;
  }

  render() {
    const { name } = profilesRoute(this.route);
    const names = tileOrder(store.profileNames, store.profile.active);
    const here = onThisPc();
    const inEffect = ruleInEffect(this.rules, store.profile);
    const importMenu = [
      { label: t('importFile'), icon: 'upload', run: () => this.#importFile() },
      { label: t('importOther'), detail: here ? t('importOtherDetail') : t('onlyHere'), icon: 'download', disabled: !here, run: () => openImport(() => this.#refresh()) },
    ];
    const open = name && store.profileNames.includes(name) ? name : '';
    return html`<cd-page heading=${t('title')}
      .actions=${html`<cd-button icon="plus" label=${t('newProfile')} data-role="new-profile" @click=${() => this.#create()}></cd-button>
        <cd-menu label=${t('import')} placement="bottom-end" .items=${importMenu}><cd-button icon="upload" label=${t('import')} data-role="import"></cd-button></cd-menu>`}>
      <section class="pf-grid-sec" aria-label=${t('grid')}>
        ${names.length ? html`<div class="pf-grid" role="list" aria-label=${t('grid')} data-part="pf-grid">
            ${repeat(names, (n) => n, (n) => this.#tile(n, n === open, inEffect))}
          </div>` : html`<p class="pfs-none" role="status">${t('loading')}</p>`}
      </section>
      ${this.#rulesSection()}
      <cd-sheet class="pf-sheet" heading=${open} .open=${live(!!open)}
        .body=${() => this.#sheetBody(open)}
        @close=${() => { if (profilesRoute(this.route).name) this.#closeSheet(); }}></cd-sheet>
    </cd-page>`;
  }
}
customElements.define('cd-profiles-page', ProfilesPage);

PAGES.profiles = litPage('cd-profiles-page', { title: t('title'), key: () => 'profiles' });
