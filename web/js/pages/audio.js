// @ts-check
// Audio (docs/develop/website.md, "The pages"): the PC's sound on one overview page, in
// rows that share their columns (name, level, Me, Stream, state, the end), so
// the levels, the sliders and their numbers line up down the page:
//
// - Two facts on top: **You hear on** (the default output: its level, how
//   Candela's effects stand on it, the headset it belongs to) and **Your
//   voice** (the microphone the stream mix goes out of, else the default one:
//   its level while measured, with Show level beside Settings, how the effects
//   stand, and whether it goes into the stream mix). How the effects stand is
//   said in words from their state ("Default · No effects", "Effects on ·
//   Clean voice"), the effects themselves are in the device's settings.
// - **Programs** (pages/audio/mixes.js, programs.js): ChatMix's switch and Add
//   channel in its head, ChatMix's bar under it while it is on; one row per
//   channel of the stream mix, then per program only you hear (Add to stream).
// - **Stream** (mixes.js): one row, how the stream mix stands, its level, the
//   microphone it goes out of and through what.
// - **Other devices**: the rest in Playback, Recording and Not connected, each
//   a compact row with its level and how its effects stand; Show levels (it
//   opens the microphones: Windows shows them in use meanwhile) and Import in
//   the head.
//
// A device's settings open in place, one at a time: under the two facts for
// theirs, under its row for another; the rows above never move, and the row
// clicked stays where it was in the window. Its effects come first (Simple or
// Advanced, remembered in this browser; pages/audio/effects.js), with how loud
// a microphone's sound arrives and its Clip lamp at their head, then Set up by
// measuring (a microphone's, in Simple); beside them on a wide page a
// microphone's test recording and who hears it, Elgato Wave Link's card on a
// Wave microphone (pages/audio/wavelink.js), the headset it belongs to and
// whether the lights listen to it. An open microphone shows its level by
// itself (from this PC, until Hide level), and stops when it closes.
//
// Game profiles (pages/audio/profiles.js, once the service has them) and
// Lighting and screens (what the lights and screens listen to: what was
// Settings › Sound) are buttons in the page's header that open a panel at the
// side. Without the Audio effects module one line over the page says what it
// brings, with Turn on. Nothing that follows the sound changes the page's
// layout: levels repaint bars, and each line that says something about the
// sound has its place. Changes apply at once, with Undo in a toast, from this
// PC only.
//
// Addresses (lib/audio.js): `#/audio` the overview; `#/audio/devices/<id>`
// (the id encoded) opens that device's settings once a list has it (one
// listed by neither: a toast says so, and the address is the overview's);
// `#/audio/profiles` and `#/audio/lighting[/<row>]` open their panel (a row
// scrolled to and marked, as Settings does; pages/settings/search-index.js
// lists the rows the searches find). The old addresses lead here
// (lib/route.js): the Mixer's and `#/audio/devices` to the overview,
// `#/audio/outputs[/<id>]` and `#/audio/inputs[/<id>]` to that device or the
// default of their kind, Settings › Sound's to Lighting and screens (those of
// its Microphone effects and Wave Link cards to the default microphone), and
// the effects' former tab on the Modules page to the devices.

import { PAGES, storage, store } from '../core.js';
import { litPage } from '../base/page.js';
import { CdElement, icon, setAttr } from '../base/element.js';
import { html, live, nothing, repeat } from '../base/lit.js';
import { api } from '../lib/api.js';
import { isObj } from '../lib/util.js';
import { formatNumber, language, messages } from '../lib/i18n.js';
import { soundStatus } from '../lib/service.js';
import { chosenSources, levelOf, sourceRows, sourcesSummary, toggleSource } from '../lib/audio-sources.js';
import { audioHref, audioView, chosenDevice, deviceGroups, deviceHref, effectsState, findRow, isWaveMic, levelsQuery, overviewDevices } from '../lib/audio.js';
import { PLUGIN_ACTIONS, clippingText, inputPeakDb, isInstalled, moduleOffered } from '../lib/micfx.js';
import { linkedDevice, linkedHref } from '../lib/audio-apps.js';
import { poll } from '../ui.js';
import { toast } from '../kit/toast.js';
import { actions } from '../kit/menu.js';
import '../kit/button.js';
import '../kit/display.js';
import '../kit/help.js';
import '../kit/layout.js';
import '../kit/segmented.js';
import '../kit/sheet.js';
import '../kit/switch.js';
import { card, cards, categoryNotes, olderNote, settingRow } from './settings/parts.js';
import { here, save } from './settings/store.js';
import { AudioEffects } from './audio/effects.js';
import { WaveLinkCard } from './audio/wavelink.js';
import { AudioMixes } from './audio/mixes.js';
import { AudioExtras } from './audio/extras.js';
import { openImport } from './audio-import.js';

/** @typedef {import('../lib/service.js').SoundLine} SoundLine */
/** @typedef {import('../lib/audio-sources.js').SourceRow} SourceRow */
/** @typedef {import('../lib/audio.js').ListedDevice} ListedDevice */
/** @typedef {import('../lib/audio.js').AudioPanel} AudioPanel */
/** @typedef {import('../lib/micfx.js').DeviceKind} DeviceKind */

/** How often the levels are asked for while they show. */
const LEVELS_EVERY = 120;
/** How often the list is asked for when it has no levels to show: sound devices this system can't list, or an older service. */
const LIST_EVERY = 5000;

/** The page's words (lib/i18n.js), in one place. */
const t = messages('audio', {
  title: 'Audio',
  'panel.profiles': 'Game profiles',
  'panel.lighting': 'Lighting and screens',
  heard: 'You hear on',
  voice: 'Your voice',
  facts: 'What you hear on and your voice',
  noOutput: 'No output is listed.',
  noInput: 'No microphone is listed.',
  settings: 'Settings',
  close: 'Close',
  settingsOf: 'Settings of {name}',
  closeOf: 'Close the settings of {name}',
  // A device's context menu.
  'menu.settings': 'Open settings',
  'menu.close': 'Close settings',
  'menu.linked': 'Open {name}',
  programs: 'Programs',
  level: 'Level',
  me: 'Me',
  meText: 'what you hear',
  stream: 'Stream',
  streamText: 'what the stream gets',
  noPrograms: 'No program has sound open now. Start one, and it shows here.',
  programsHere: 'The programs show on the PC Candela runs on.',
  others: 'Other devices',
  noOthers: 'No other sound device is listed.',
  default: 'Default',
  notConnected: 'Not connected',
  'fx.on': 'Effects on',
  'fx.preset': 'Effects on · {preset}',
  'fx.profile': 'Effects on · {preset} (game profile)',
  'fx.off': 'No effects',
  'fx.no_plugin': 'Effects set · plugin not on it',
  'fx.blocked': 'Effects blocked by Windows',
  'fx.enhancements_off': 'Effects held: enhancements off in Windows',
  'fx.unavailable': 'Effects not available here',
  'fx.muted': 'Muted in Windows',
  'fx.held': 'Muted · hold to talk',
  'fx.passthrough': 'Effects on · sound untouched',
  'fx.noise_failed': 'Effects on · noise removal not working',
  'fx.outdated': 'Effects on · older version',
  unmute: 'Unmute',
  unmuteFull: 'Unmute {name} in Windows',
  inStream: 'In the stream mix',
  notInStream: 'Not in the stream mix',
  playback: 'Playback',
  recording: 'Recording',
  gone: 'Not connected',
  inputsText: 'Their levels show when asked: measuring opens the microphones.',
  inputsMeasuring: 'Windows shows a microphone as in use while its level shows.',
  showLevels: 'Show levels',
  hideLevels: 'Hide levels',
  showLevel: 'Show level',
  hideLevel: 'Hide level',
  showLevelFull: 'Show this microphone’s level (Windows shows it as in use meanwhile)',
  peak: 'Arrives at',
  peakText: 'How loud the microphone’s sound arrives at Candela’s effects, before them (its loudest moment in the last second, below full scale). Shown while an app records through them.',
  clip: 'Clip',
  clipOn: 'Clipping now: {why}',
  clipOff: 'Not clipping',
  mode: 'View',
  simple: 'Simple',
  advanced: 'Advanced',
  modeText: 'Simple: the volume, noise removal and a preset. Advanced: every effect in the order it runs. Both set the same effects; switching changes nothing.',
  importOther: 'Import',
  importOtherFull: 'Import from other programs',
  importOtherText: 'Equalisers and audio settings saved by Equalizer APO, Peace, SteelSeries Sonar, G HUB, Solaar or EasyEffects',
  noDevices: 'No sound device is listed.',
  effects: 'Effects',
  lights: 'Lights and screens',
  listen: 'Lights listen to this device',
  listenText: 'The Audio effect and bindings follow what is ticked; several are mixed. Lighting and screens has the rest.',
  'listenDefault.output': 'Heard now as the default output.',
  'listenDefault.input': 'Heard now as the default input.',
  noProfiles: 'Audio profiles per game aren’t in this version of the Candela service.',
  noModule: 'Effects and the stream mix need the Audio effects module.',
  noModuleHelp: 'Candela’s own effects for your speakers, headphones and microphones (an equaliser, noise removal, a compressor…) and the stream mix come with the Audio effects module. Nothing of it runs until it is on. Until then the page has ChatMix and the programs only you hear, and a device’s settings say what the module brings there.',
  aboutModule: 'About the Audio effects module',
  turnOn: 'Turn on',
  turnOnFull: 'Turn on the Audio effects module',
  turningOn: 'Turning on…',
  onlyHere: 'Only on the PC Candela runs on',
  notListed: 'The device the link names isn’t listed now.',
  levelOf: '{name} level',
  lightingText: 'What the Audio effect, bindings and screens listen to.',
  sound: 'Listening',
  hint: 'Applied at once',
  now: 'What Candela hears',
  listening: 'Listening',
  layers: 'Layers’ own',
  playing: 'Now playing',
  sources: 'Listen to',
  sourcesText: 'The Audio effect and bindings to the sound follow what is ticked here; several are mixed. An Audio layer can also pick a source of its own in its settings.',
  playbackText: 'What a device plays, as you hear it.',
  sourceInputs: 'Microphones and line-in',
  app: 'One app',
  appText: 'Only that app’s sound, such as music without the game’s. Needs Windows 10 version 2004 or later.',
  noApp: 'No app has sound open now. Start one, and it shows here.',
  notHere: 'Not available here.',
  looking: 'Looking for sound devices…',
  one: 'Candela needs at least one source to listen to. Tick another first.',
  older: 'The sound settings',
  olderDevices: 'Listing the sound devices',
  aSource: 'A source',
  inputsOff: '{label}: not listened to, as Microphones for layers is off.',
  tooMany: '{label}: not listened to; at most four layer sources listen at once.',
  listeningTo: 'Listening to {what}',
  defaultOnly: 'Only the default output can be listened to here: {why}.',
  cantList: 'this system can’t list its sound devices',
  couldntAsk: 'Couldn’t ask about the sound: {why}',
  loading: 'Loading…',
  'switch.enabled': 'Light to what the PC plays',
  'switch.enabledText': 'The Audio effect, bindings and screens can follow the sound the PC plays. Candela only listens while one of them uses it; off, it never does.',
  'switch.auto_gain': 'Same at any volume',
  'switch.auto_gainText': 'Turns quiet sound up and loud sound down, so the lights react alike at any volume.',
  'switch.layer_inputs': 'Microphones for layers',
  'switch.layer_inputsText': 'An Audio layer can listen to a microphone or line-in of its own (in the layer’s settings). Off, only the choice below can use them. Set on this PC only, as other computers can change the lighting.',
  'switch.now_playing': 'Song playing',
  'switch.now_playingText': 'Reads the title and artist of what an app plays (Spotify, a browser) from Windows’ media controls, for {media.title} and {media.artist} on screens.',
  'said.enabled.on': 'Candela may listen to the sound',
  'said.enabled.off': 'Candela no longer listens to the sound',
  'said.auto_gain.on': 'The lights react alike at any volume',
  'said.auto_gain.off': 'The lights follow the volume',
  'said.now_playing.on': 'Candela reads the song playing',
  'said.now_playing.off': 'Candela no longer reads the song playing',
  'said.layer_inputs.on': 'Audio layers may listen to microphones',
  'said.layer_inputs.off': 'Audio layers no longer listen to microphones',
});

/** Lighting and screens' switches: the setting and its row's id. */
const SWITCHES = /** @type {const} */ ([
  ['enabled', 'sound'],
  ['auto_gain', 'sound-auto-gain'],
  ['layer_inputs', 'sound-layer-inputs'],
  ['now_playing', 'sound-now-playing'],
]);

/** A panel's name. @param {AudioPanel} panel */
const panelName = (panel) => (panel === 'profiles' ? t('panel.profiles') : t('panel.lighting'));

/**
 * What the audio layers with a source of their own hear, and those left dark.
 * @param {any} audio  `GET /api/audio`
 * @returns {SoundLine[]}
 */
function layerLines(audio) {
  /** @type {SoundLine[]} */
  const out = [];
  for (const l of Array.isArray(audio?.layer_sources) ? audio.layer_sources : []) {
    if (!isObj(l)) continue;
    const st = soundStatus({ ...audio, capture: l.capture }, { demo: store.status?.demo === true }).capture;
    const label = typeof l.label === 'string' && l.label ? l.label : t('aSource');
    // After the colon with a small letter; German keeps its capital there.
    const said = language() === 'de' ? st.text : `${st.text.charAt(0).toLowerCase()}${st.text.slice(1)}`;
    out.push({ ...st, text: `${label}: ${said}` });
  }
  for (const l of Array.isArray(audio?.layer_sources_skipped) ? audio.layer_sources_skipped : []) {
    if (!isObj(l)) continue;
    const label = typeof l.label === 'string' && l.label ? l.label : t('aSource');
    out.push({ text: l.reason === 'inputs_off' ? t('inputsOff', { label }) : t('tooMany', { label }), kind: 'warn' });
  }
  return out;
}

/** `text` as a sentence: a capital first and a full stop at its end. @param {string} text */
const sentence = (text) => {
  const s = text.charAt(0).toUpperCase() + text.slice(1);
  return /[.!?]$/.test(s) ? s : `${s}.`;
};

/** A line of what Candela hears: a dot in its colour and the text. @param {SoundLine} l */
const line = (l) => html`<span class=${`settings-state ${l.kind || ''}`}>${l.text}</span>${l.detail ? html`<span class="settings-muted">${l.detail}</span>` : nothing}`;

/** A level bar: live while `metered`, else a still, empty one. @param {string | null} key @param {string} name @param {boolean} metered */
const levelBar = (key, name, metered) => (key && metered
  ? html`<span class="audio-level" data-level=${key} role="meter" aria-label=${t('levelOf', { name })} aria-valuemin="0" aria-valuemax="100" aria-valuenow="0"><span></span></span>`
  : html`<span class="audio-level off" aria-hidden="true"><span></span></span>`);

/** The key of a device on the page: its kind and id. @param {{ kind: DeviceKind, id: string }} r */
const keyOf = (r) => `${r.kind}:${r.id}`;

/** The id of a device's open settings. @param {ListedDevice} r */
const panelId = (r) => `au-panel-${keyOf(r).replace(/[^a-z0-9]/gi, '-')}`;

/** What the shell covers of the window at its top and its bottom (a phone's bars), in px. */
function viewInsets() {
  const box = (/** @type {string} */ sel) => {
    const r = document.querySelector(sel)?.getBoundingClientRect();
    return r && r.height ? r : null;
  };
  const bar = box('cd-tab-bar');
  return { top: Math.max(0, box('cd-top-bar')?.bottom ?? 0), bottom: bar ? Math.max(0, innerHeight - bar.top) : 0 };
}

/** Scrolling that moves the page smoothly, unless the person asked for less motion. */
const smooth = () => (matchMedia('(prefers-reduced-motion: reduce)').matches ? 'auto' : 'smooth');

class CdAudio extends CdElement {
  static properties = {
    route: { attribute: false },
    audio: { state: true },
    devices: { state: true },
    error: { state: true },
    measure: { state: true },
    measureOne: { state: true },
    stage: { state: true },
    mode: { state: true },
  };

  /** A change on its way: the switches and ticks wait. */
  #busy = false;
  /** @type {{ now: () => void } | null} */
  #levels = null;
  /** Ends the long wait after a list without levels. @type {(() => void) | null} */
  #wake = null;
  /** Counts the addresses, so a late mark never follows an earlier one. */
  #turn = 0;
  /** The device whose settings are open, so another one starts at its chain's first stage. */
  #shown = '';
  /** The one level was turned on by a microphone's settings opening (not by Show level): it stops when they close. */
  #autoMeasure = false;
  /** Hide level was pressed with a microphone's settings open: they don't start by themselves again while the page lives. */
  #measureHidden = false;
  /** The fact or row clicked to open or close, and where it was in the window then. @type {{ key: string, top: number, at: number } | null} */
  #anchor = null;
  /** The device open at the last update ('' none). */
  #placed = '';

  constructor() {
    super();
    /** @type {string[]} */
    this.route = [];
    /** GET /api/audio. @type {Record<string, any> | null} */
    this.audio = null;
    /** GET /api/audio/devices. @type {Record<string, any> | null} */
    this.devices = null;
    this.error = '';
    /** Whether the microphones' levels show (measuring opens them), all but those on Bluetooth. */
    this.measure = false;
    /** The one microphone whose level shows besides, by its id ('' none): opens that one only. */
    this.measureOne = '';
    /** The stage of the chain whose editor shows in the open settings ('' the first). */
    this.stage = '';
    /** How a device's effects show: Simple or Advanced, remembered in this browser. @type {'simple' | 'advanced'} */
    this.mode = storage.get('audio.effects-view', 'simple') === 'advanced' ? 'advanced' : 'simple';
    /** Candela's effects on the devices: how they stand on each, and each device's effects. */
    this.effects = new AudioEffects(this);
    /** Wave Link's card, or the line to its module, where Wave Link can run. */
    this.wavelink = new WaveLinkCard(this);
    /** The stream mix: its channels' rows and the Stream row. */
    this.mixes = new AudioMixes(this);
    /** The parts from the service's newer APIs: programs, ChatMix, game profiles, linked devices, noise. */
    this.extras = new AudioExtras(this);
  }

  connectedCallback() {
    super.connectedCallback();
    poll(async () => {
      try {
        const a = await api.get('/api/audio');
        if (!this.#busy) this.audio = a;
        this.error = '';
      } catch (e) {
        this.error = e?.missing ? 'missing' : String(e?.message);
      }
      if (!this.#levels) this.#levels = poll(() => this.#readLevels(), LEVELS_EVERY, this.life);
    }, 2000, this.life);
  }

  /** Whether a device's settings are open (the effects are asked for more often then). */
  windowOpen() {
    return !!audioView(this.route).device;
  }

  /** The device whose settings the address opens, or null. */
  #open() {
    const view = audioView(this.route);
    return view.device ? chosenDevice(this.devices, this.effects.fx, view.device, view.kind) : null;
  }

  /** @param {import('../base/lit.js').PropertyValues<this>} changed */
  willUpdate(changed) {
    // Out of the page (an answer that came after it left): the address and the
    // title are another page's now.
    if (!this.isConnected) return;
    const view = audioView(this.route);
    if (view.device || view.kind) this.#follow(view);
    else if (this.route[0] === 'devices') this.#address(audioHref());
    const open = this.#open();
    // Another device: its chain's first stage.
    const id = open ? keyOf(open) : '';
    if (id !== this.#shown) {
      this.#shown = id;
      this.stage = '';
    }
    this.#measureMicrophone(open);
    const { panel } = audioView(this.route);
    const title = `${panel ? `${panelName(panel)} – ` : ''}${t('title')} – Candela`;
    if (document.title !== title) document.title = title;
    if (!changed.has('route')) return;
    this.mixes.now();
    this.effects.now();
    this.extras.now();
    const turn = ++this.#turn;
    if (view.row) this.updateComplete.then(() => { if (turn === this.#turn) this.#reveal(view.row); });
  }

  /**
   * Keeps a device's address as it says: the device it names once a list has
   * it; a toast once both lists answered without it, and the overview's
   * address. An old address that named a kind and no device
   * (`#/audio/devices/input`) is the default device of that kind's once one
   * is listed.
   * @param {{ device: string, kind: DeviceKind | null }} view
   */
  #follow({ device, kind }) {
    const answered = !!this.devices && !!(this.effects.fx || this.effects.error);
    if (device) {
      const found = findRow(this.devices, this.effects.fx, device, kind ?? 'output');
      if (found) {
        if (kind) this.#address(deviceHref(device));
        return;
      }
      if (!answered) return;
      toast(t('notListed'), { kind: 'warn' });
      this.#address(audioHref());
      return;
    }
    if (!kind) return;
    const d = chosenDevice(this.devices, this.effects.fx, '', kind);
    if (d && d.kind === kind) this.#address(deviceHref(d.id));
    else if (answered) this.#address(audioHref());
  }

  /**
   * Puts `href` in the address bar in place of the address (no step back to
   * it), and follows it: the router hears nothing of it.
   * @param {string} href  An address of this page (lib/audio.js).
   */
  #address(href) {
    history.replaceState(history.state, '', href);
    this.route = href.split('/').slice(2).map((s) => decodeURIComponent(s));
  }

  async #readLevels() {
    let d;
    try {
      d = await api.get(`/api/audio/devices${levelsQuery(this.measure, this.measureOne)}`);
    } catch (e) {
      d = e?.missing ? { missing: true } : { supported: false, error: e?.message };
    }
    if (!this.isConnected) return;
    // Only a new list renders again; new levels only repaint the bars.
    const shape = (/** @type {any} */ x) => JSON.stringify([x?.outputs, x?.inputs, x?.apps, x?.supported, x?.app_capture, x?.missing]);
    if (shape(d) !== shape(this.devices)) this.devices = d;
    else this.#paint(d?.levels);
    // No levels to draw: the next look for sound devices waits (poll() asks again once this returns).
    if (d?.missing || d?.supported === false) {
      await new Promise((done) => {
        const timer = setTimeout(done, LIST_EVERY - LEVELS_EVERY);
        this.#wake = () => { clearTimeout(timer); done(undefined); };
        this.life.addEventListener('abort', this.#wake, { once: true });
      });
      this.#wake = null;
    }
  }

  /** The bars at the levels now, without rendering. @param {unknown} levels */
  #paint(levels) {
    for (const bar of /** @type {NodeListOf<HTMLElement>} */ (this.querySelectorAll('.audio-level[data-level]'))) {
      const v = levelOf(levels, bar.dataset.level ?? null);
      /** @type {HTMLElement} */ (bar.firstElementChild).style.transform = `scaleX(${v.toFixed(3)})`;
      setAttr(bar, 'aria-valuenow', String(Math.round(v * 100)));
    }
  }

  updated() {
    this.#paint(this.devices?.levels);
    const open = this.#open();
    const key = open ? keyOf(open) : '';
    if (key !== this.#placed || this.#anchor) {
      this.#placed = key;
      this.#place(key);
    }
  }

  /** The fact or row of a device. @param {string} key @returns {HTMLElement | null} */
  #anchorEl(key) {
    return this.querySelector(`[data-anchor="${CSS.escape(key)}"]`);
  }

  /**
   * Opens a device's settings (closing those open), or closes them, by the
   * address; the fact or row clicked stays where it is in the window.
   * @param {ListedDevice} r
   */
  #toggle(r) {
    const key = keyOf(r);
    const el = this.#anchorEl(key);
    this.#anchor = el ? { key, top: el.getBoundingClientRect().top, at: performance.now() } : null;
    const open = this.#open();
    location.hash = open && keyOf(open) === key ? audioHref() : deviceHref(r.id);
  }

  /**
   * After settings opened or closed: the fact or row clicked stays where it
   * was in the window (settings open above it may have closed), and the
   * settings open show as much of themselves as fits, their row staying in
   * view. Settings opened by their address come into view.
   * @param {string} key  The device open ('' none).
   */
  #place(key) {
    const a = this.#anchor && performance.now() - this.#anchor.at < 4000 ? this.#anchor : null;
    this.#anchor = null;
    if (a) {
      const el = this.#anchorEl(a.key);
      if (el) window.scrollBy(0, el.getBoundingClientRect().top - a.top);
    }
    const row = key ? this.#anchorEl(key) : null;
    const panel = key ? this.querySelector('.au-panel') : null;
    if (!row || !panel) return;
    const r = row.getBoundingClientRect();
    const p = panel.getBoundingClientRect();
    const { top, bottom } = viewInsets();
    const margin = 16;
    if (!a) {
      if (r.top < top || r.top > innerHeight - bottom - 96) window.scrollBy(0, r.top - top - margin);
      return;
    }
    const over = p.bottom + margin - (innerHeight - bottom);
    if (over > 0) window.scrollBy({ top: Math.min(over, r.top - top - margin), behavior: smooth() });
  }

  /**
   * Scrolls to a row of Lighting and screens and marks it, once it is drawn as
   * it stays: after the sound settings and the devices answered (Listen to's
   * rows are drawn anew then, from "Looking for sound devices…").
   * @param {string} id
   */
  #reveal(id) {
    const turn = this.#turn;
    const find = () => /** @type {(HTMLElement & { highlight?: () => void }) | null} */ (this.audio && this.devices
      ? this.querySelector(`.audio-lighting #setting-${CSS.escape(id)}`)
      : null);
    const mark = (/** @type {HTMLElement & { highlight?: () => void }} */ el) => el.highlight?.();
    const now = find();
    if (now) {
      mark(now);
      return;
    }
    const watch = new MutationObserver(() => {
      const el = find();
      if (!el && turn === this.#turn) return;
      watch.disconnect();
      clearTimeout(stop);
      // Found again a frame later: the panel draws its body after the page,
      // so the row seen first may be the one it replaces.
      if (el && turn === this.#turn) requestAnimationFrame(() => mark(find() ?? el));
    });
    watch.observe(this, { childList: true, subtree: true });
    const stop = window.setTimeout(() => watch.disconnect(), 8000);
    this.life.addEventListener('abort', () => { watch.disconnect(); clearTimeout(stop); }, { once: true });
  }

  /**
   * A switch changed: saved at once, with Undo.
   * @param {typeof SWITCHES[number][0]} key @param {string} id @param {boolean} on @param {boolean} [undo]
   */
  async #set(key, id, on, undo = true) {
    const before = this.audio?.settings?.[key];
    this.#busy = true;
    if (this.audio) this.audio = { ...this.audio, settings: { ...this.audio.settings, [key]: on } };
    const ok = await save(id, async () => {
      const r = await api.patch('/api/audio', { [key]: on });
      if (this.audio && isObj(r?.settings)) this.audio = { ...this.audio, settings: r.settings };
    }, {
      done: t(`said.${key}.${on ? 'on' : 'off'}`),
      undo: undo ? () => this.#set(key, id, !on, false) : undefined,
    });
    this.#busy = false;
    if (!ok && this.audio) this.audio = { ...this.audio, settings: { ...this.audio.settings, [key]: before } };
  }

  /**
   * A source ticked or not: what the lights listen to, at once, with Undo.
   * @param {SourceRow} r @param {boolean} on @param {{ checked: boolean }} input  Ticked again when it can't be taken out.
   * @param {string} [row]  The row that says how it went.
   */
  async #toggleSource(r, on, input, row = 'sound-sources') {
    const chosen = chosenSources(this.audio?.settings);
    const next = toggleSource(chosen, r.ref, on);
    if (!next) {
      input.checked = true;
      toast(t('one'), { kind: 'warn', timeout: 3500 });
      return;
    }
    await this.#choose(next, chosen, true, row);
  }

  /** @param {any[]} next @param {any[]} before @param {boolean} undo @param {string} [id]  The row that says how it went. */
  async #choose(next, before, undo, id = 'sound-sources') {
    this.#busy = true;
    await save(id, async () => {
      const r = await api.patch('/api/audio', { sources: next });
      if (this.audio && isObj(r?.settings)) this.audio = { ...this.audio, settings: r.settings };
    }, {
      done: t('listeningTo', { what: sourcesSummary(next) }),
      undo: undo ? () => this.#choose(before, next, false, id) : undefined,
    });
    this.#busy = false;
    this.requestUpdate();
  }

  /** Shows the inputs' levels, or stops (measuring opens the microphones). */
  #toggleMeasure() {
    this.measure = !this.measure;
    if (!this.measure) {
      this.measureOne = '';
      this.#autoMeasure = false;
      if (this.#open()?.kind === 'input') this.#measureHidden = true;
    }
    this.#wake?.();
    this.#levels?.now();
  }

  /** Shows one microphone's level, or stops (opens that one only). @param {ListedDevice} r */
  #toggleOne(r) {
    const on = !this.#measuring(r);
    if (on) this.measureOne = r.id;
    else {
      this.measureOne = '';
      if (!r.bluetooth) this.measure = false;
      if (this.#open()?.id === r.id) this.#measureHidden = true;
    }
    this.#autoMeasure = false;
    this.#wake?.();
    this.#levels?.now();
  }

  /** Whether a microphone's level is measured. @param {ListedDevice} r */
  #measuring(r) {
    return this.measureOne === r.id || (this.measure && !r.bluetooth);
  }

  /**
   * A connected microphone's open settings show its level by themselves (from
   * this PC, unless Hide level was pressed); its levels stop again when they
   * close, unless Show levels turned them on.
   * @param {ListedDevice | null} dev  The device whose settings are open, or null.
   */
  #measureMicrophone(dev) {
    const wants = !!dev && dev.kind === 'input' && dev.connected && here() && !this.#measureHidden
      && !!this.devices && !this.devices.missing && this.devices.supported !== false;
    if (wants && !this.#measuring(/** @type {ListedDevice} */ (dev))) {
      this.measureOne = /** @type {ListedDevice} */ (dev).id;
      this.#autoMeasure = true;
      queueMicrotask(() => { this.#wake?.(); this.#levels?.now(); });
    } else if (this.#autoMeasure && (!wants || this.measureOne !== dev?.id)) {
      this.measureOne = '';
      this.#autoMeasure = false;
    }
  }

  /** Whether the microphones' levels can be asked for here. */
  #canMeasure() {
    const d = this.devices;
    return here() && !!d && !d.missing && d.supported !== false;
  }

  /* ─── The overview ─── */

  /**
   * Without the Audio effects module: one line over the page, with Turn on
   * (the effects and the stream mix both come with it). It is the only place
   * that says so. Not where the effects can't run.
   */
  #moduleLine() {
    const fx = this.effects.fx;
    if (this.effects.error || !fx || fx.missing || isInstalled(fx) || !moduleOffered(fx, store.status?.platform)) return nothing;
    return html`<div class="audio-module-line" data-role="afx-module">${icon('effects', 'audio-device-icon')}<span class="audio-module-text">${t('noModule')}</span>
      <cd-help label=${t('aboutModule')} text=${t('noModuleHelp')}></cd-help>
      <cd-button primary small icon="power" label=${t('turnOn')} full-label=${t('turnOnFull')} busy-label=${t('turningOn')}
        ?busy=${this.effects.turningOn} ?disabled=${!here()} title=${here() ? nothing : t('onlyHere')} data-role="afx-module-on" @click=${async () => { await this.effects.turnOn(); this.mixes.now(); }}></cd-button></div>`;
  }

  /** Whether a device's level shows: connected, and a microphone only while measured. @param {ListedDevice} r */
  #metered(r) {
    return r.connected && (r.kind === 'output' || this.#measuring(r));
  }

  /**
   * How the effects stand on a device, in words from their state: "Effects
   * on · Clean voice", "No effects", "Muted in Windows"; nothing without the
   * module. In a fact (`act`), on this PC, with the button that mends it where
   * one does: a microphone muted in Windows, Unmute; the plugin not on the
   * device, Use on this device; an older plugin, Renew (not in a narrow window,
   * where the device's settings have it).
   * @param {ListedDevice} r @param {boolean} [act]
   */
  #fxWords(r, act = false) {
    const st = effectsState(this.effects.fx, r.kind, r);
    if (!st) return nothing;
    const text = st.state === 'on'
      ? (st.preset ? t(st.byProfile ? 'fx.profile' : 'fx.preset', { preset: st.preset }) : t('fx.on'))
      : t(`fx.${st.state}`);
    const words = html`<span class=${`settings-state ${st.tone}`} data-role="afx-state" data-state=${st.state}>${text}</span>`;
    return act && r.connected && here() ? html`${words}${this.#fxAction(r, st.state)}` : words;
  }

  /**
   * The button beside a fact's effects words that mends what they say; nothing
   * where none does (the device's settings say more).
   * @param {ListedDevice} r @param {string} state
   */
  #fxAction(r, state) {
    const fx = this.effects;
    const busy = fx.acting !== '' || fx.fx?.host?.busy === true;
    if (state === 'muted') {
      return html`<cd-button small class="au-fx-act" label=${t('unmute')} full-label=${t('unmuteFull', { name: r.name })} data-role="au-unmute"
        ?busy=${fx.unmuting === r.id} @click=${() => fx.unmute(r.id, r.name)}></cd-button>`;
    }
    /** @type {'add' | 'renew' | ''} */
    const a = state === 'no_plugin' ? 'add' : state === 'outdated' ? 'renew' : '';
    if (!a) return nothing;
    return html`<cd-button small class="au-fx-act" label=${PLUGIN_ACTIONS[a].label} busy-label=${PLUGIN_ACTIONS[a].busy} data-role=${`au-plugin-${a}`}
      ?busy=${fx.acting === a} ?disabled=${busy && fx.acting !== a} @click=${() => fx.plugin(r.kind, r.id, a)}></cd-button>`;
  }

  /**
   * The button that opens or closes a device's settings: a button that says
   * whether they are open and which part of the page they are.
   * @param {ListedDevice} r @param {boolean} open @param {boolean} [labelled]  With its word (a fact), else its chevron alone (a row).
   */
  #opener(r, open, labelled = false) {
    const name = open ? t('closeOf', { name: r.name }) : t('settingsOf', { name: r.name });
    return html`<button type="button" class=${labelled ? 'btn ghost sm au-open' : 'icon-btn sm au-open'} aria-expanded=${open ? 'true' : 'false'}
      aria-controls=${panelId(r)} aria-label=${name} title=${labelled ? nothing : name} data-role="au-open"
      @click=${() => this.#toggle(r)}>${icon('chev')}${labelled ? html`<span>${open ? t('close') : t('settings')}</span>` : nothing}</button>`;
  }

  /**
   * A device's actions, for its fact's or row's right click: its settings
   * opened or closed, a microphone's levels shown or hidden, the Candela
   * device it belongs to opened.
   * @param {ListedDevice} r @param {boolean} open
   */
  #actions(r, open) {
    return {
      name: r.name,
      items: () => {
        const l = linkedDevice(this.devices, r.kind, r.id);
        return [
          { label: open ? t('menu.close') : t('menu.settings'), icon: 'sliders', run: () => this.#toggle(r) },
          ...(r.kind === 'input' && r.connected && this.#canMeasure()
            ? [{ label: this.measure ? t('hideLevels') : t('showLevels'), icon: 'mic', run: () => this.#toggleMeasure() }] : []),
          ...(l ? [{ label: t('menu.linked', { name: l.name }), icon: l.kind === 'headset' ? 'k-headset' : 'devices', href: linkedHref(l, true) }] : []),
        ];
      },
    };
  }

  /**
   * A click on a fact or a row that isn't on one of its controls or links
   * opens or closes its device's settings, as its button does.
   * @param {Event} e @param {ListedDevice} r
   */
  #clicked(e, r) {
    const target = /** @type {HTMLElement} */ (e.target);
    if (target.closest('a, button, input, select, cd-button, cd-select, cd-switch, cd-slider, cd-menu, cd-help, .au-panel')) return;
    this.#toggle(r);
  }

  /** Show level for one microphone: opens that one only. @param {ListedDevice} r */
  #measureOne(r) {
    const on = this.#measuring(r);
    return html`<cd-button class="au-measure-one" small ghost label=${on ? t('hideLevel') : t('showLevel')}
      full-label=${on ? t('hideLevel') : t('showLevelFull')} pressed=${on ? 'true' : 'false'}
      data-role="audio-measure-one" @click=${() => this.#toggleOne(r)}></cd-button>`;
  }

  /**
   * One of the two facts: the output you hear on, or the microphone that is
   * your voice; its name, Show level (a microphone's) and Settings, its level,
   * and in words how its effects stand (and whether it goes into the stream
   * mix, the headset it belongs to). The effects' words come after what stays
   * the same, as they change in length with what they say.
   * @param {'heard' | 'voice'} which @param {ListedDevice | null} r @param {boolean} open
   */
  #fact(which, r, open) {
    const key = which === 'heard' ? t('heard') : t('voice');
    if (!r) {
      return html`<article class=${`au-fact ${which} empty`} data-role=${`au-${which}`}><h2 class="au-fact-key">${key}</h2>
        <p class="settings-muted">${which === 'heard' ? t('noOutput') : t('noInput')}</p></article>`;
    }
    const measure = r.kind === 'input' && r.connected && this.#canMeasure() ? this.#measureOne(r) : nothing;
    const inStream = which === 'voice' && this.mixes.installed()
      ? html`<span class="au-fact-item" data-role="au-in-stream">${this.mixes.voiceId() === r.id ? t('inStream') : t('notInStream')}</span>` : nothing;
    const status = [r.default ? t('default') : '', r.connected ? '' : t('notConnected')].filter(Boolean).join(' · ');
    return html`<article class=${`au-fact ${which}${open ? ' open' : ''}`} data-role=${`au-${which}`} data-device=${r.id} data-kind=${r.kind}
      data-anchor=${keyOf(r)} @click=${(/** @type {Event} */ e) => this.#clicked(e, r)} ${actions(this.#actions(r, open))}>
      <h2 class="au-fact-key">${key}</h2>
      <div class="au-fact-head">
        ${icon(r.kind === 'output' ? 'volume' : 'mic', 'au-fact-icon')}
        <span class="au-fact-name" title=${r.name}>${r.name}</span>
        ${measure}
        ${this.#opener(r, open, true)}
      </div>
      <div class="au-fact-meter">${r.connected ? levelBar(r.level, r.name, this.#metered(r)) : html`<span class="audio-level off" aria-hidden="true"><span></span></span>`}</div>
      <div class="au-fact-line">
        ${status ? html`<span class="au-fact-item">${status}</span>` : nothing}
        ${inStream}
        ${this.#fxWords(r, true)}
        ${which === 'heard' ? this.extras.meOutput() : nothing}
      </div>
    </article>`;
  }

  /**
   * A microphone's sound as it arrives at the effects and its Clip lamp, at
   * the head of its effects: each in a place of its own width, so nothing
   * moves while sound comes in.
   * @param {ListedDevice} dev
   */
  #arrives(dev) {
    const fx = this.effects.fx;
    const raw = (Array.isArray(fx?.microphones) ? fx.microphones : []).find((/** @type {any} */ m) => m?.id === dev.id);
    const peak = raw ? inputPeakDb(fx, raw.plugin) : null;
    const clip = !!raw && raw.plugin?.processing === true && raw.plugin?.clipping === true;
    const round = peak === null ? 0 : Math.round(peak * 10) / 10;
    const said = peak === null ? '—' : `${round > 0 ? '+' : round < 0 ? '−' : ''}${formatNumber(Math.abs(round), { minimumFractionDigits: 1, maximumFractionDigits: 1 })} dB`;
    return html`<span class="audio-meter" data-role="audio-meter">
      <span class="audio-peak" data-role="audio-peak" title=${t('peakText')}><span class="audio-peak-key">${t('peak')}</span><span class="audio-peak-value">${said}</span></span>
      <span class=${`audio-clip${clip ? ' on' : ''}`} data-role="audio-clip" data-on=${clip ? 'true' : 'false'} role="status"
        title=${clippingText()}><span class="audio-clip-lamp" aria-hidden="true"></span><span aria-hidden="true">${t('clip')}</span><span class="vh">${clip ? t('clipOn', { why: clippingText() }) : t('clipOff')}</span></span>
      <cd-help label=${t('clip')} .text=${[t('peakText'), clippingText()]}></cd-help>
    </span>`;
  }

  /** Simple or Advanced, remembered in this browser; nothing saved changes. @param {'simple' | 'advanced'} mode */
  #setMode(mode) {
    this.mode = mode;
    storage.set('audio.effects-view', mode);
  }

  /**
   * Whether the lights listen to a device: its switch, as Listen to in
   * Lighting and screens ticks it. Only for a device that is connected.
   * @param {ListedDevice} dev
   */
  #listenCard(dev) {
    const d = this.devices;
    if (!d || d.missing || !dev.connected) return nothing;
    const chosen = chosenSources(this.audio?.settings);
    const rows = sourceRows(d, chosen);
    const r = (dev.kind === 'output' ? rows.outputs : rows.inputs).find((x) => x.key === keyOf(dev));
    if (!r) return nothing;
    const viaDefault = dev.default && chosen.some((c) => c.kind === `default_${dev.kind}`);
    return card(t('lights'), settingRow({
      id: 'audio-listen', heading: t('listen'), help: t('listenText'),
      description: viaDefault && !r.checked ? t(`listenDefault.${dev.kind}`) : '',
      content: html`<cd-switch label=${t('listen')} hide-label data-role="audio-listen" .checked=${r.checked} ?disabled=${!here()}
        @change=${(/** @type {Event} */ e) => {
          const sw = /** @type {any} */ (e.currentTarget);
          this.#toggleSource(r, sw.checked, sw, 'audio-listen');
        }}></cd-switch>`,
    }), { level: 3, id: 'set-audio-listen' });
  }

  /**
   * A device's settings, open in place: its effects (Simple or Advanced at
   * their head, with a microphone's level as it arrives and its Clip lamp),
   * then Set up by measuring (a microphone's, in Simple); beside them a
   * microphone's test recording and who hears it, Wave Link's card on a Wave
   * microphone (or on the default one where none is a Wave one), the headset
   * it belongs to and whether the lights listen to it.
   * @param {ListedDevice} dev
   */
  #panel(dev) {
    const g = deviceGroups(this.devices, this.effects.fx);
    const wave = dev.kind === 'input' && (isWaveMic(dev.name) || (dev.default && !g.recording.some((r) => isWaveMic(r.name))));
    const installed = isInstalled(this.effects.fx);
    const modes = [{ value: 'simple', label: t('simple') }, { value: 'advanced', label: t('advanced') }];
    const actions = html`${installed && dev.kind === 'input' && dev.connected ? this.#arrives(dev) : nothing}${installed ? html`<cd-segmented small class="audio-mode"
      label=${t('mode')} hide-label data-role="afx-mode" .options=${modes} .value=${this.mode} title=${t('modeText')}
      @change=${(/** @type {Event} */ e) => this.#setMode(/** @type {any} */ (e.currentTarget).value === 'advanced' ? 'advanced' : 'simple')}></cd-segmented>` : nothing}`;
    const side = [this.extras.testCard(dev), this.extras.whoCard(dev), wave ? this.wavelink.render() : nothing, this.extras.hardwareCard(dev), this.#listenCard(dev)]
      .filter((x) => x !== nothing);
    return html`<section class="au-panel" id=${panelId(dev)} aria-label=${t('settingsOf', { name: dev.name })} data-device=${dev.id} data-kind=${dev.kind}>
      <div class=${`au-panel-body${side.length ? ' with-side' : ''}`}>
        <div class="au-panel-main">
          ${moduleOffered(this.effects.fx, store.status?.platform) ? card(t('effects'), this.effects.pane(dev.kind, dev.id, dev.name, this.stage, (key) => { this.stage = key; }, this.mode),
            { level: 3, id: 'set-afx', actions }) : nothing}
          ${this.extras.measureCard(dev, this.mode)}
        </div>
        ${side.length ? html`<div class="au-panel-side">${side}</div>` : nothing}
      </div>
    </section>`;
  }

  /**
   * Another device, as a compact row: its name (with Default or Not
   * connected), its level, how its effects stand, and the button to its
   * settings, which open under it.
   * @param {ListedDevice} r @param {boolean} open
   */
  #deviceRow(r, open) {
    const sub = [r.default ? t('default') : '', r.connected ? '' : t('notConnected')].filter(Boolean).join(' · ');
    return html`<li class=${`au-row au-dev${open ? ' open' : ''}${r.connected ? '' : ' gone'}`} data-device=${r.id} data-kind=${r.kind}
        data-anchor=${keyOf(r)} @click=${(/** @type {Event} */ e) => this.#clicked(e, r)} ${actions(this.#actions(r, open))}>
        <div class="au-name">
          <span class="mx-avatar glyph" aria-hidden="true">${icon(r.kind === 'output' ? 'volume' : 'mic')}</span>
          <span class="au-text"><span class="au-title" title=${r.name}>${r.name}</span>${sub ? html`<small class="settings-muted">${sub}</small>` : nothing}</span>
        </div>
        <div class="au-level">${r.connected ? levelBar(r.level, r.name, this.#metered(r)) : nothing}</div>
        <div class="au-dev-state">${this.#fxWords(r)}</div>
        <div class="au-end">${r.kind === 'input' && r.bluetooth && this.measure && r.connected && this.#canMeasure() ? this.#measureOne(r) : nothing}${this.#opener(r, open)}</div>
      </li>
      ${open ? html`<li class="au-open-panel">${this.#panel(r)}</li>` : nothing}`;
  }

  /** A group of the other devices: its small heading and its rows. @param {string} key @param {string} heading @param {ListedDevice[]} rows @param {ListedDevice | null} open */
  #devGroup(key, heading, rows, open) {
    if (!rows.length) return nothing;
    return html`<li class="au-sub" data-group=${key}><h3>${heading}</h3></li>
      ${repeat(rows, (r) => keyOf(r), (r) => this.#deviceRow(r, !!open && keyOf(open) === keyOf(r)))}`;
  }

  /**
   * A section's head: its heading and its actions; then, for Programs, the
   * names of the rows' columns, in the rows' columns.
   * @param {string} id @param {string} heading @param {unknown} actions @param {boolean} [columns]
   */
  #head(id, heading, actions, columns = false) {
    return html`<div class="au-head">
      <h2 id=${id}>${heading}</h2>
      <div class="au-actions">${actions}</div>
    </div>
    ${columns ? html`<div class="au-cols" aria-hidden="true">
      <span class="au-col au-level">${t('level')}</span>
      <span class="au-col au-me me" title=${t('meText')}>${t('me')}</span>
      <span class="au-col au-stream stream" title=${t('streamText')}>${t('stream')}</span>
    </div>` : nothing}`;
  }

  /** Programs: ChatMix and Add channel in the head, the channels, then the programs only you hear. */
  #programs() {
    const mixes = this.mixes;
    const channels = mixes.channelPrograms();
    const add = mixes.installed() ? (/** @type {{ exe: string, name: string }} */ p) => { mixes.addProgram(p); } : null;
    const count = mixes.channels().length + this.extras.programs.rowCount(channels);
    const empty = !here() ? t('programsHere') : this.extras.programs.supported() && !count ? t('noPrograms') : '';
    return html`<section class="au-section" aria-labelledby="au-programs" data-role="au-programs">
      ${this.#head('au-programs', t('programs'), html`${this.extras.chatmixSwitch()}${mixes.addButton()}`, count > 0)}
      ${this.extras.chatmix()}
      ${count ? html`<ul class="au-list" role="list">${mixes.channelRows()}${this.extras.programRows(channels, add)}</ul>` : nothing}
      ${empty ? html`<p class="au-hint settings-muted" data-role="mx-empty">${empty}</p>` : nothing}
    </section>`;
  }

  /** Stream: the stream mix's row, with the module (or a note while it isn't known). */
  #stream() {
    const mx = this.mixes.mx;
    if (mx && !mx.missing && !this.mixes.installed()) return nothing;
    return html`<section class="au-section" aria-labelledby="au-stream" data-role="au-stream">
      ${this.#head('au-stream', t('stream'), nothing)}
      <ul class="au-list" role="list">${this.mixes.streamRow()}</ul>
      ${this.mixes.streamNotes()}
    </section>`;
  }

  /**
   * Other devices: Playback, Recording and Not connected without the two
   * facts' devices; Show levels (with recording devices) and Import (with the
   * module) in the head.
   * @param {{ playback: ListedDevice[], recording: ListedDevice[], gone: ListedDevice[] }} o @param {ListedDevice | null} open
   */
  #others(o, open) {
    const fx = this.effects.fx;
    const measure = this.#canMeasure() && o.recording.length
      ? html`<cd-button small ghost label=${this.measure ? t('hideLevels') : t('showLevels')} title=${this.measure ? t('inputsMeasuring') : t('inputsText')}
          data-role="audio-measure" @click=${() => this.#toggleMeasure()}></cd-button>` : nothing;
    // Other programs' equalisers become saved presets (docs/protocols/device-settings-import.md),
    // used from a device's effects: with the Audio effects module only.
    const importer = isInstalled(fx) ? html`<cd-button small ghost icon="download" label=${t('importOther')} full-label=${t('importOtherFull')} data-role="audio-import"
      ?disabled=${!here()} title=${here() ? t('importOtherText') : t('onlyHere')} @click=${() => openImport(() => this.effects.now())}></cd-button>` : nothing;
    const any = o.playback.length || o.recording.length || o.gone.length;
    return html`<section class="au-section" aria-labelledby="au-others" id="setting-audio-devices" data-role="au-others">
      ${this.#head('au-others', t('others'), html`${measure}${importer}`)}
      ${any ? html`<ul class="au-list compact" role="list">
        ${this.#devGroup('playback', t('playback'), o.playback, open)}
        ${this.#devGroup('recording', t('recording'), o.recording, open)}
        ${this.#devGroup('gone', t('gone'), o.gone, open)}
      </ul>` : html`<p class="au-hint settings-muted">${t('noOthers')}</p>`}
    </section>`;
  }

  #overview() {
    const d = this.devices;
    const fx = this.effects.fx;
    const g = deviceGroups(d, fx);
    const o = overviewDevices(g, this.mixes.voiceId());
    const open = this.#open();
    const isOpen = (/** @type {ListedDevice | null} */ r) => !!r && !!open && keyOf(open) === keyOf(r);
    const factOpen = isOpen(o.heard) ? 'heard' : isOpen(o.voice) ? 'voice' : '';
    const listed = g.playback.length || g.recording.length || g.gone.length;
    const why = typeof fx?.devices_error === 'string' && fx.devices_error ? ` ${sentence(fx.devices_error)}` : '';
    let devices;
    if (d?.missing) devices = olderNote(t('olderDevices'));
    else if (!listed) devices = html`<p class="au-hint settings-muted" data-role="au-no-devices">${!d ? t('looking') : `${t('noDevices')}${d.supported === false ? ` ${t('notHere')}` : why}`}</p>`;
    else {
      // The settings of a fact's device span both facts, under them; where the
      // facts stand one above the other, right under the one open.
      devices = html`<section class=${`au-facts${factOpen ? ` open-${factOpen}` : ''}`} aria-label=${t('facts')}>
        ${this.#fact('heard', o.heard, isOpen(o.heard))}
        ${this.#fact('voice', o.voice, isOpen(o.voice))}
        ${factOpen && open ? html`<div class="au-fact-panel">${this.#panel(open)}</div>` : nothing}
      </section>`;
    }
    return html`<div class="au-page">
      ${devices}
      ${this.#programs()}
      ${this.#stream()}
      ${listed ? this.#others(o, open) : nothing}
    </div>`;
  }

  /* ─── The side panels ─── */

  /** Game profiles, in their panel. */
  #profiles() {
    return this.extras.profilesShown() ? this.extras.profilesPanel()
      : this.extras.profilesPending() ? html`<p class="settings-loading" role="status">${t('loading')}</p>` : html`<cd-note text=${t('noProfiles')}></cd-note>`;
  }

  /** A side panel closed by its × or Escape: back to the overview, unless the address moved on meanwhile. @param {Event} e @param {AudioPanel} panel */
  #closed(e, panel) {
    // Closed as the page left (another page's address): that address stays.
    if (e.target !== e.currentTarget || !this.isConnected || !location.hash.startsWith(audioHref(panel))) return;
    if (audioView(this.route).panel === panel) location.hash = audioHref();
  }

  /** @param {SourceRow} r @param {{ metered?: boolean }} [opts] */
  #source(r, { metered = true } = {}) {
    const off = !here();
    return html`<li class=${`audio-source${r.gone ? ' gone' : ''}`}>
      <label class="kit-check"><input type="checkbox" .checked=${r.checked} ?disabled=${off}
        @change=${(/** @type {Event} */ e) => this.#toggleSource(r, /** @type {HTMLInputElement} */ (e.currentTarget).checked, /** @type {HTMLInputElement} */ (e.currentTarget))}>
        <span class="audio-source-text"><span>${r.name}</span>${r.detail ? html`<small class=${r.gone ? 'settings-warn' : 'settings-muted'}>${r.detail}</small>` : nothing}</span></label>
      ${levelBar(r.gone ? null : r.level, r.name, metered)}
    </li>`;
  }

  /** @param {SourceRow[]} rows @param {{ metered?: boolean }} [opts] */
  #list(rows, opts) {
    return html`<ul class="audio-sources" role="list">${repeat(rows, (r) => r.key, (r) => this.#source(r, opts))}</ul>`;
  }

  #sourcesCard() {
    const d = this.devices;
    const opts = { hint: t('hint'), help: t('sourcesText'), level: /** @type {const} */ (3) };
    if (d?.missing) return card(t('sources'), html`<div class="settings-in-card">${olderNote(t('olderDevices'))}</div>`, { level: 3 });
    if (!d) return card(t('sources'), settingRow({ id: 'sound-sources', heading: t('playback'), description: t('looking') }), opts);
    const rows = sourceRows(d, chosenSources(this.audio?.settings));
    const unsupported = d.supported === false;
    // Where nothing can be listened to at all, that, not "only the default output".
    const deaf = isObj(this.audio?.supported) && this.audio.supported.capture === false && store.status?.demo !== true;
    const note = deaf ? soundStatus(this.audio, {}).capture.text : unsupported ? t('defaultOnly', { why: d.error || t('cantList') }) : '';
    return card(t('sources'), html`
      ${note ? html`<cd-note class="settings-in-card" text=${note}></cd-note>` : nothing}
      ${settingRow({ id: 'sound-sources', heading: t('playback'), help: t('playbackText'), stack: true, below: this.#list(rows.outputs) })}
      ${settingRow({
        id: 'sound-inputs', heading: t('sourceInputs'), description: this.measure ? t('inputsMeasuring') : '', help: t('inputsText'), stack: true,
        content: here() && !unsupported ? html`<cd-button small label=${this.measure ? t('hideLevels') : t('showLevels')}
          @click=${() => this.#toggleMeasure()}></cd-button>` : nothing,
        below: this.#list(rows.inputs, { metered: this.measure }),
      })}
      ${d.app_capture === false ? nothing : settingRow({
        id: 'sound-app', heading: t('app'), help: t('appText'), stack: true,
        below: rows.apps.length ? this.#list(rows.apps) : html`<p class="settings-muted">${unsupported ? t('notHere') : t('noApp')}</p>`,
      })}`, opts);
  }

  /** Lighting and screens, in its panel: what was Settings › Sound. */
  #lighting() {
    if (this.error === 'missing') return olderNote(t('older'));
    if (!this.audio) {
      return this.error ? html`<cd-note tone="bad" text=${t('couldntAsk', { why: this.error })}></cd-note>` : html`<p class="settings-loading" role="status">${t('loading')}</p>`;
    }
    const s = isObj(this.audio.settings) ? this.audio.settings : {};
    const st = soundStatus(this.audio, { demo: store.status?.demo === true });
    const layers = layerLines(this.audio);
    const off = !here();
    return cards(html`
      ${card(t('sound'), html`${SWITCHES.filter(([key]) => key !== 'layer_inputs' || key in s).map(([key, id]) => settingRow({
        id, heading: t(`switch.${key}`), help: t(`switch.${key}Text`),
        content: html`<cd-switch label=${t(`switch.${key}`)} hide-label data-role=${`sound-${key}`} .checked=${key === 'layer_inputs' ? s[key] === true : s[key] !== false}
          ?disabled=${off || (key !== 'enabled' && s.enabled === false)}
          @change=${(/** @type {Event} */ e) => this.#set(key, id, /** @type {any} */ (e.currentTarget).checked)}></cd-switch>`,
      }))}`, { hint: t('hint'), help: t('lightingText'), level: 3 })}
      ${card(t('now'), html`
        ${settingRow({
          id: 'sound-listening', heading: t('listening'), anywhere: true,
          description: html`<span class="settings-lines">${line(st.capture)}${(st.capture.notes || []).map((n) => html`<span class="settings-warn">${n}</span>`)}</span>`,
        })}
        ${layers.length ? settingRow({ id: 'sound-layers', heading: t('layers'), anywhere: true, description: html`<span class="settings-lines">${layers.map(line)}</span>` }) : nothing}
        ${settingRow({ id: 'sound-playing', heading: t('playing'), anywhere: true, description: html`<span class="settings-lines">${line(st.media)}</span>` })}`, { level: 3 })}
      ${this.#sourcesCard()}`);
  }

  render() {
    const { panel } = audioView(this.route);
    const actions = html`<div class="au-header-actions">
      ${this.extras.profilesShown() || panel === 'profiles' ? html`<cd-button small icon="games" label=${t('panel.profiles')} href=${audioHref('profiles')}
        pressed=${panel === 'profiles' ? 'true' : 'false'} data-role="au-profiles"></cd-button>` : nothing}
      <cd-button small icon="lighting" label=${t('panel.lighting')} href=${audioHref('lighting')} data-role="au-lighting"></cd-button>
    </div>`;
    return html`<cd-page heading=${t('title')} .actions=${actions}>
      ${categoryNotes({ thisPcOnly: true })}
      ${this.#moduleLine()}
      ${this.#overview()}
      ${this.mixes.dialog()}
      <!-- live(): a sheet closes itself (×, Escape), so its own open is what's compared. -->
      <cd-sheet class="au-sheet" modal size="full" heading=${t('panel.profiles')} .open=${live(panel === 'profiles')}
        .body=${() => html`<div class="audio-profiles-panel au-sheet-body">${panel === 'profiles' ? this.#profiles() : nothing}</div>`}
        @close=${(/** @type {Event} */ e) => this.#closed(e, 'profiles')}></cd-sheet>
      <cd-sheet class="au-sheet" modal size="full" heading=${t('panel.lighting')} .open=${live(panel === 'lighting')}
        .body=${() => html`<div class="audio-lighting au-sheet-body">${panel === 'lighting' ? this.#lighting() : nothing}</div>`}
        @close=${(/** @type {Event} */ e) => this.#closed(e, 'lighting')}></cd-sheet>
    </cd-page>`;
  }
}
customElements.define('cd-audio', CdAudio);

PAGES.audio = litPage('cd-audio', { title: t('title'), key: () => 'audio' });
