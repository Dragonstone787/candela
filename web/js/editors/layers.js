// The layer editor, shared by the linked effects (Lighting › Effects), the
// effects of one device and of device groups.

import { clamp, clone, enc, isObj, num, uid } from '../lib/util.js';
import { fieldNum, humanize, jsonErrorText } from '../lib/format.js';
import {
  EDGE_COLORS, gradientCss, normHex, orderPalettes, paletteStops, PRESET_STOPS, sampleStops,
} from '../lib/color.js';
import { signalName, signalOptions } from '../lib/signals.js';
import { offCanvas, rowDevices, shownRects } from '../lib/space.js';
import { accentKey, shownEffect } from '../lib/accent.js';
import { profileWithPart, putBack, takeOut, undoTarget } from '../lib/scenes.js';
import { flashesTooFast, inferParam, layerFlashesTooFast, oneGaugeStep, otherMonitor, layerClipText, layersFor, parseLayerClip, testEventName } from '../lib/layers.js';
import {
  api, apiMaybe, append, btn, busy, closePopups, fill, guardUnsaved, h, icon, iconBtn, loadDevices, loadEffects,
  on, reducedMotion, reportError, setProps, storage, store, svg, toast, vh,
} from '../core.js';
import {
  badge, colorField, combobox, deviceFilter, emptyState, fader, formRow, note, numberInput,
  openMenu, openPopover, poll, saveStateText, segmented, selectInput, switchInput, textInput,
  zoneFilter,
} from '../ui.js';
import { effect as watch } from '../base/lit.js';
import { albumColours, ledAccent } from '../theme/appearance.js';
import { createSceneSaver, deviceLedCount, GROUP_KIND, GROUP_NAME, KIND_LABEL, setupDevices, deviceMode, findDevice, whenScenesChange } from '../data.js';
import { staticThumb } from './effects.js';
import { effectHead, libraryText, openEffectLibrary } from './effect-menu.js';
import { wordControl } from './param-controls.js';
import { openEventPicker } from './event-picker.js';
import { editHistory } from '../lib/edit-history.js';
import { askName } from './ask-name.js';
import {
  blendWord, colourName, DEFAULT_STYLE, effectWords, eventWords, layerLine, layerNameAfter, optionLabel, pickedEffect, reactionLine,
  ruleWords, shownName, styledEffect,
} from '../lib/effect-words.js';
import { effectText } from '../lib/effect-catalogue.js';
import { language, messages } from '../lib/i18n.js';
import { animationEffect, animationOf, isAnimation } from '../lib/animations.js';
import { isMakerId } from '../lib/maker-games.js';
import { effectLine } from '../pages/game-effects/words.js';
import './animation/preview.js';
import { zoneName } from '../lib/reading-names.js';
import { ledFilter } from './led-filter.js';
import '../kit/help.js';
import { bindingEditor } from './binding.js';
import { thresholdsEditor } from './thresholds.js';
import { eventMatches } from '../lib/bindings.js';
import { asSource, layerSourceOptions, sourceKey } from '../lib/audio-sources.js';
import {
  applyPack, eventText, FOLD_AT, gameRows, gameSummary, groupReactions, initials, lookFor, looksFor, PACKS, setOn, switchGame,
} from '../lib/game-library.js';
import { AGENTS_MODULE, AGENTS_SOURCE, agentsSource } from '../lib/agents.js';
import { flatStack, LINKED, sceneOfStack } from '../pages/devices/model.js';
import '../kit/swatches.js';
import '../kit/switch.js';
import { menuItems, setActions } from '../kit/menu.js';

/**
 * Ready-made signal events of the event picker, by its value: the beat and the
 * music starting after a quiet spell. A rule on a sound value fires at most 3
 * times a second.
 * @type {Record<string, { signal: string, above: number, hysteresis: number, event: string }>}
 */
const READY_EVENTS = {
  __beat: { signal: 'audio.beat', above: 0.5, hysteresis: 0.3, event: 'on_beat' },
  __music: { signal: 'audio.level', above: 0.15, hysteresis: 0.1, event: 'music_starts' },
};

const tr = messages('lighting.layers', {
  keptDevice: 'The device keeps running its last effects that worked.',
  keptScene: 'The lights keep running the last scene that worked.',
  keptUnreached: '{kept} Your change is kept here and saved as soon as Candela answers again.',
  keptWrong: '{kept} Fix the setting, or go back to what is running.',
  zones: { one: '{n} zone', other: '{n} zones' },
  leds: { one: '{n} LED', other: '{n} LEDs' },
  layer: 'layer',
  showLayer: 'Show {name}',
  addReactionTo: 'Add a reaction to {name}',
  addReactionToIt: 'Add a reaction to it',
  reactionsN: { one: '{n} reaction', other: '{n} reactions' },
  reactionsOn: { one: '{on} of {n} reaction on', other: '{on} of {n} reactions on' },
  ownMix: '{reactions} · Your own mix',
  notUsed: { one: '{n} signal event not used', other: '{n} signal events not used' },
  layersN: { one: '{n} layer', other: '{n} layers' },
  pastedN: { one: 'Pasted {n} layer', other: 'Pasted {n} layers' },
  sticksN: { one: '{n} stick', other: '{n} sticks' },
  devicesN: { one: '{n} device', other: '{n} devices' },
  inserted: { one: 'Inserted {n} range from {name}', other: 'Inserted {n} ranges from {name}' },
  copyOf: '{name} copy',
  deletedReaction: 'Deleted the reaction to {event}',
  deletedReactionTo: 'Deleted the reaction to an event',
  aboutThe: 'About {label}',
  itsSettings: 'its settings',
  editAnimation: 'Edit the animation',
  'edge.top': 'Top',
  'edge.right': 'Right',
  'edge.bottom': 'Bottom',
  'edge.left': 'Left',
  primary: 'primary',
  screenN: 'screen {n}',
  'side.top': 'top',
  'side.right': 'right side',
  'side.bottom': 'bottom',
  'side.left': 'left side',
  'way.right': 'left to right',
  'way.down': 'top to bottom',
  'way.left': 'right to left',
  'way.up': 'bottom to top',
  allAlong: 'all along',
  dragFirst: '{device}: first LED. Drag along the edge.',
  dragLast: '{device}: last LED. Drag along the edge.',
  loadFailed: 'Couldn’t load the effects: {error}. Trying again once Candela answers.',
  noAnswer: 'no answer',
  listLabel: 'Layers, top layer first',
  reactions: 'Reactions',
  addAbove: 'Add above',
  addLayer: 'Add layer',
  aboveTitle: 'A layer over the linked lighting',
  addBelow: 'Add below',
  belowTitle: 'A layer under the linked lighting, showing through where it lets it',
  addReaction: 'Add reaction',
  selectedItem: 'Selected item',
  layers: 'Layers',
  whenSomethingHappens: 'When something happens',
  loadingTheEffects: 'Loading the effects…',
  notSaved: 'Not saved: {message}',
  keepMine: 'Keep mine',
  useTheOther: 'Use the other',
  tryAgain: 'Try again',
  goBack: 'Go back to what is running',
  layersOn: 'Layers on {name}',
  showEveryLayer: 'Show every layer',
  emptyGroup: 'No layers, so these devices stay dark. Add an effect to light them up.',
  emptyDevice: 'No layers, so this device stays dark. Add an effect to light it up.',
  paste: 'Paste {name}',
  moreFor: 'More for {name}',
  aLayer: 'Layer',
  noneOn: 'No layer draws on {name}.',
  moveUp: 'Move up',
  moveDown: 'Move down',
  show: 'Show',
  hide: 'Hide',
  duplicate: 'Duplicate',
  copy: 'Copy',
  ctrlC: 'Ctrl+C',
  pasteAbove: 'Paste above',
  pasteKey: '{name}, Ctrl+V',
  nothingCopiedYet: 'Nothing copied yet',
  delete: 'Delete',
  linkedLighting: 'Linked lighting',
  moreLinked: 'More for the linked lighting',
  linkedStays: 'The linked lighting stays: it can’t be hidden or deleted here',
  linkedMoves: 'Alt + arrow keys move it; the layers around it change sides',
  linkedWhere: 'Where this device sits in the linked effects',
  sensors: 'Sensors',
  use: 'Use: {title}',
  tryNamed: 'Try it: {title}',
  tryIt: 'Try it',
  turnOn: 'Turn on',
  turnOff: 'Turn off',
  readingCrosses: 'A reading crosses a value',
  nothingPlays: 'Nothing plays yet · in every profile',
  off: 'Off',
  reactionsTo: 'Reactions to {name}',
  noReactionsYet: 'No reactions yet.',
  inEveryProfile: 'in every profile',
  noLonger: '{name} no longer moves the lights',
  undo: 'Undo',
  packPicked: '{name}: {label} reactions',
  onModules: '{name} on the Modules page',
  onGames: '{name} on the Games page',
  eventsOf: '{name} events',
  reactionsOf: '{name} reactions',
  pack: 'Pack',
  packFor: 'Pack for {name}',
  ownMixText: 'Your own mix: some reactions differ from every pack. A pack replaces them; Undo puts them back.',
  packsNeed: 'The packs need {name}’s events: they are known once its data source runs.',
  nothingHappens: 'Nothing happens',
  ownEffects: 'Own effects',
  ownEffectsOf: 'Own effects of {name}',
  ownEffectsN: { one: '{n} own effect', other: '{n} own effects' },
  makerLook: 'Candela’s own look',
  makerChanged: { one: '{n} changed', other: '{n} changed' },
  makerRest: 'Candela shows everything else it says in its own look.',
  nothingHereNow: 'Nothing here now.',
  backTo: 'Back to {name}',
  undoneIn: 'Undone in the {into} profile',
  undoFailedIn: 'Couldn’t undo that in the {into} profile',
  addBelowLinked: 'Add a layer below the linked lighting',
  addAboveLinked: 'Add a layer above the linked lighting',
  addTo: 'Add a layer to {name}',
  theGroup: 'the group',
  addToDevice: 'Add a layer to this device',
  addALayer: 'Add a layer',
  deletedLayer: 'Deleted the layer {name}',
  copiedLayer: 'Copied the layer {name}',
  nothingToPaste: 'Nothing to paste: copy a layer first, with Copy in its menu or Ctrl+C.',
  cantPaste: 'Can’t paste: this version of Candela doesn’t know the effect “{unknown}”.',
  pastedLayer: 'Pasted the layer {name}',
  canStay: '{value} · can stay on while it lasts',
  anyEventOf: 'Any {name} event',
  everyProfileStay: 'in every profile · can stay on while it lasts',
  newRule: 'A reading crosses a value…',
  newRuleExample: 'GPU over 80 °C, say',
  music: 'Music',
  threeASecond: 'At most 3 times a second',
  anyEvent: 'Any event',
  anyEventText: 'Whatever any game or tool sends',
  usedInThisProfile: 'Used in this profile',
  seenLately: 'Seen lately',
  byName: 'An event by its name…',
  byNameText: 'For a tool that sends its own events',
  other: 'Other',
  whenThis: 'When this happens',
  testFromTheWebsite: 'Test from the website',
  sent: 'Sent {name}',
  testFailed: 'Couldn\'t send the test event',
  nothingSelected: 'Nothing selected',
  pickLayer: 'Pick a layer to change it, or add a new one.',
  pickAny: 'Pick a layer or a reaction to change it, or add a new one.',
  theBaseLayer: 'The base layer',
  duplicateLayer: 'Duplicate layer',
  deleteLayer: 'Delete layer',
  theWholeDevice: 'The whole device',
  allTheSticks: 'All the sticks',
  allDevices: 'All devices',
  aboutLinked: 'About the linked lighting',
  aboutLinkedText: 'It always stays in this device’s stack: change the effect itself on the Lighting page.',
  profileLighting: 'The lighting of the profile',
  blend: 'Blend',
  blendLinked: 'Blend of the linked lighting',
  blendLinkedText: 'How the linked lighting mixes with the layers below it on this device',
  opacity: 'Opacity',
  opacityLinked: 'Opacity of the linked lighting',
  covered: 'The layers below don’t show yet: the linked lighting covers them. Pick Screen, Add or Lighten, or lower its opacity, to let them through.',
  editLinked: 'Edit the linked lighting',
  colours: 'Colours',
  motion: 'Motion',
  settings: 'Settings',
  moreSettings: 'More settings',
  nothingToSet: 'This effect has nothing to set.',
  unknownEffect: 'This version of the website doesn’t know the effect “{type}”. You can still edit it as JSON.',
  effect: 'Effect',
  appliesTo: 'Applies to',
  sticks: 'Sticks',
  all: 'All',
  onlySome: 'Only some',
  stickHelp: 'One layer on one stick, the rest on all of them.',
  zones2: 'Zones',
  zonesHelp: 'For example the pump head but not the fans.',
  ledsHelp: 'Single LEDs or keys, such as one keyboard row for a gauge of a game value.',
  devices: 'Devices',
  devicesHelp: 'Devices in This device only skip linked layers unless their own layers draw on top.',
  fromAReading: 'from a reading',
  nameAndMixing: 'Name and mixing',
  name: 'Name',
  layerName: 'Layer name',
  blendHelp: 'How this layer mixes with the layers below it',
  withSound: 'Lights up with the sound',
  audioPage: 'Audio page',
  lookingScreens: 'Looking for screens…',
  oneMonitor: 'Only one monitor at a time',
  withScreen: 'Matches the screen',
  screenSettings: 'Screen settings',
  soundFrom: 'Sound from',
  fromSetup: 'From this device’s monitor setup. ',
  changeInLayout: 'Change it in LED layout',
  noStripsYet: 'No strips sit on a monitor yet: set them up in LED layout.',
  ledMap: 'LED map',
  fillOrder: 'Fill order',
  orderOwn: 'The order is picked on one device’s own LEDs, with the Custom direction.',
  openThat: 'Open that device’s lighting',
  orderUsed: 'Used when Direction is Custom.',
  test: 'Test',
  testTitle: 'Send a test event now',
  duplicateReaction: 'Duplicate reaction',
  deleteReaction: 'Delete reaction',
  eventExample: 'wt.kill, wt.* or *',
  eventName: 'Event name',
  itsName: 'Its name',
  itsNameHelp: 'The name the event comes with: a prefix such as wt.* for every War Thunder event, or * for every event.',
  animation: 'Animation',
  when: 'When',
  sameEverywhere: 'A reading crossing a value, the same in every profile. ',
  changeTheValue: 'Change the value',
  strobeWarning: 'Flashing more than 3 times a second can trigger seizures in people with photosensitive epilepsy (WCAG 2.3.1).',
  oneStep: 'One step on this device',
  skippedDevices: 'Devices with game effects turned off in their settings are always skipped.',
  eventValue: 'Event value',
  scaleBy: 'Scale the strength by the event value',
  scaleByText: 'Scale the strength by the event’s value (0 to 1)',
  how: 'A flash or a steady colour stays lit, pulses and rings go round again; it ends when the state does. A test event plays it once.',
  lasts: 'Lasts',
  lastsHelp: 'For a state such as wt.overspeed: the animation keeps going while a signal is on (above 0.5). {how}',
  anotherLabel: 'Another signal it lasts for',
  stayOn: 'Stay on while it lasts',
  anotherSignal: 'Another signal',
  anotherHelp: 'Lasts while this signal is on (above 0.5) instead.',
  stateHelp: 'The animation keeps going as long as the event’s state does. {how}',
  holdSignal: 'The signal it lasts for',
  lastsSignal: 'Lasts while a signal is on',
  whileSignal: 'While a signal is on',
  colourN: 'Colour {i}',
  removeColour: 'Remove colour {i}',
  addColour: 'Add colour',
  noneRandom: 'None chosen: random colours.',
  addAtLeastOneColour: 'Add at least one colour.',
  theme: 'Theme',
  fromTheTheme: 'From the theme',
  yours: 'Yours',
  custom: 'Custom',
  palettes: 'Palettes',
  customDots: 'Custom…',
  stopsHelp: 'Click to add a colour stop; drag the dots to move them',
  stopAt: 'Stop {i} at {pos}%. Arrow keys move it.',
  stopPosition: 'Stop {i} position, 0 to 1',
  stopColour: 'Stop {i} colour',
  removeStop: 'Remove stop {i}',
  keepAsMyPalette: 'Keep as my palette',
  keepPaletteTitle: 'Offer these colours with the palettes, in every layer and profile',
  addStop: 'Add stop',
  paletteExample: 'Sunrise',
  keepIt: 'Keep it',
  keepPaletteText: 'It shows with the palettes of every layer, in every profile.',
  noSoundList: 'This service can’t list its sound devices; the defaults are offered.',
  appsHere: 'Apps are listed on the PC Candela runs on only.',
  checkingSound: 'Checking the sound…',
  turnSoundOn: 'Turn sound on',
  soundOnFailed: 'Couldn’t turn the sound on',
  soundOff: 'Sound is off in Candela’s settings, so this layer shows its background.',
  soundOnThere: 'It can be turned on from the PC Candela runs on.',
  noMics: 'Audio layers may not use microphones yet, so this layer shows its background. ',
  allowMics: 'Allow it on the Audio page',
  fourSources: 'Four audio layers already listen to sources of their own, so this one shows its background.',
  cantHear: 'Candela can’t hear this PC’s sound on this system (it can on Windows), so this layer shows its background.',
  listening: 'Listening',
  nothingPlaying: 'Nothing playing',
  soundLost: 'Sound lost, retrying',
  notListeningYet: 'Not listening yet',
  listensWhile: 'Candela listens while a layer like this one shows.',
  captureHidden: 'Off: this layer is hidden',
  captureOnly: 'Captures only while this layer is on',
  capturing: 'Capturing the screen',
  captureBlack: 'The picture is black (protected video?)',
  captureLost: 'Capture lost, trying again',
  captureNo: 'This system can’t capture the screen',
  screenIndex: 'Screen {index}',
  screenNumber: 'Screen number',
  screenNumberText: 'This service version can’t list screens. Enter the screen number; 0 is the first.',
  noScreensFound: 'No screens found.',
  monitor: 'Monitor',
  monitorAway: 'A monitor not connected now (showing {name})',
  monitorAwayText: 'The monitor picked for this layer isn’t connected, so it shows {name} until that monitor is back. Pick a monitor to follow that one instead.',
  mapLabel: 'Where each LED range sits around the monitor',
  aDevice: 'A device',
  takeAgain: 'Take {name}’s strips again',
  useAround: 'Use the {name} around your monitor',
  anotherDevicesSetup: 'Another device’s setup…',
  fromADevicesSetup: 'From a device’s setup…',
  'range.device': 'Range {n} device',
  'range.zone': 'Range {n} zone',
  zoneN: 'Zone {n}',
  'range.first': 'Range {n} first LED',
  'range.count': 'Range {n} LED count; empty for the rest of the zone',
  'range.edge': 'Range {n} edge',
  'range.start': 'Range {n} start, 0 to 1',
  'range.end': 'Range {n} end, 0 to 1',
  'range.remove': 'Remove range {n}',
  noLedRangesYet: 'No LED ranges yet.',
  noStripsYet2: 'No strips yet',
  details: 'Details',
  colour: 'Colour',
  device: 'Device',
  zone: 'Zone',
  first: 'First',
  count: 'Count',
  edge: 'Edge',
  start: 'Start',
  end: 'End',
  remove: 'Remove',
  addRange: 'Add range',
  edgesHelp: 'Edges as seen from in front of the monitor. Start and end place the first and last LED along the edge: 0 to 1 runs left to right on the top and bottom, top to bottom on the sides.',
  noSetup: '{name} has no monitor setup to take ranges from.',
  setupFailed: 'Couldn’t read {name}’s setup: {message}',
  setupEmpty: '{name}’s setup has no strips on a monitor.',
  originTitle: 'Click to set where the ring starts',
  originX: 'Origin x, 0 to 1',
  originY: 'Origin y, 0 to 1',
  startsFrom: 'Starts from',
  centre: 'Centre',
  aPoint: 'A point',
  asJson: '{label}, as JSON',
  runningFailed: 'Couldn\'t load what is running',
  notTaken: 'a lighting change Candela didn’t take',
  lastNotSaved: 'Your last change to the {from} profile wasn’t saved',
});

/* ═════════════════════════════ Effects ═════════════════════════════ */




/**
 * A row's actions (the kit's menu items, which its right click shows) in the
 * form openMenu takes, for its ⋯: the same items, without the lines.
 * @param {import('../kit/menu.js').MenuItem[]} items
 */
const asOpenMenu = (items) => items.flatMap((it) => ('separator' in it ? []
  : 'group' in it ? [{ group: it.group }]
    : [{ label: it.label, icon: it.icon, detail: it.detail, disabled: it.disabled, onSelect: () => it.run?.() }]));

const round3 = (v) => Math.round(v * 1000) / 1000;
const DEFAULT_BLENDS = ['normal', 'add', 'multiply', 'screen', 'lighten', 'darken'];
/** Settings that only count with some choices of the effect's others: hidden otherwise. */
const SHOWN_WHEN = {
  audio: { pulse: (e) => e.mode === 'pulse' },
};

/* ─── Copied layers ───
   What was copied last is held in this browser, so it can be pasted on another
   device, group or profile after switching (and after a reload); where the
   browser allows it, it goes to the system clipboard as text too (layerClipText). */
const CLIP_KEY = 'layers.copied';
/** The same, for when this browser keeps nothing (private windows). */
let heldText = null;
/** The layers copied last in this browser, or null. */
const heldClip = () => parseLayerClip(storage.get(CLIP_KEY, heldText));
/** @param {string} text */
function holdClip(text) {
  heldText = text;
  storage.set(CLIP_KEY, text);
}
/** Fields that take typing, where Ctrl+C and Ctrl+V keep their usual meaning. */
const takesText = (el) => el instanceof HTMLTextAreaElement || el instanceof HTMLSelectElement || el?.isContentEditable
  || (el instanceof HTMLInputElement && !['checkbox', 'radio', 'button', 'submit', 'reset', 'range', 'color', 'file'].includes(el.type));

/* ─── The layer editor ───
   One editor for both kinds of effects: the linked effects of the Effects page
   (canvas space, with reactions) and the effects of one device ("This device
   only": the device's own space, a Zones filter instead of Devices). The page
   places its panels and decides where scenes come from. */

/**
 * The editor. Besides where its scene comes from, a page may give:
 * - `onHistory({ canUndo, canRedo })`: undo and redo became (un)available;
 * - `onSelect(sel)`: something else is selected (`{ type, i, layer }`, or null);
 * - `onFail(err)`: the effects or the scene didn't load (it tries again once
 *   Candela answers; `retry()` tries at once), and `onLoaded()` once they did;
 * - `chooseEffect({ effects, current, title, extras })`: where an effect is
 *   chosen (editors/effect-menu.js's library; by default in a dialog, the
 *   Lighting page shows it over its stage): a promise of the choice, or null;
 * - `openSelected`: what is selected once the scene is in: `'top'` (the top
 *   layer, by default) or `'single'` (the layer when it is the only one, else
 *   nothing: the Lighting page, whose inspector shows only for a selection);
 * - `library`: own palettes and the theme's colours for the palette chips
 *   (`{ palettes(): {name, stops}[], savePalette(name, stops), themeColours(): string[] | null }`).
 */
export function sceneEditor({
  mode = 'linked', deviceId = null, groupId = null, signal, saveState, onSaved, deleteWhenEmpty = false, stack = false, extras = () => [],
  onHistory = null, onSelect = null, onFail = null, onLoaded = null, library = null,
  chooseEffect = openEffectLibrary, openSelected = 'top',
}) {
  // A group's shared effects (the memory sticks) work like a device's own, across its members.
  const group = mode === 'group';
  const device = mode === 'device' || group;
  // One device's stack around the linked lighting (`stack`): the layers below it,
  // the linked lighting as a fixed row (its blend and opacity), the layers above.
  // The editor keeps them as one list, bottom first, with a marker for the linked
  // lighting (devices/model.js, flatStack); a layer moved past the marker moves
  // from above to below. `extras()` adds layers made ready ("stats") to the gallery.
  stack = stack && mode === 'device';
  const isLinked = (l) => stack && isObj(l) && !!l[LINKED];
  /** The group's members (connected devices of its kind). */
  const groupMembers = () => (store.devices || []).filter((d) => group && d.info?.kind === GROUP_KIND[groupId]);
  const S = {
    catalog: null, scene: null, sel: null, signals: null, games: null, adapters: null,
    screens: undefined, screensP: null, audioDevices: undefined, audioDevicesP: null, live: new Set(),
    /** The device whose layers the list shows alone (a click on the stage), or null. */
    only: null,
    /** The games and data sources have answered (or failed): the reactions can be grouped by game. */
    sourcesKnown: false,
    /** The selection came from a link (selectReaction) before the list could show it: focus its row once it does. */
    focusSel: false,
    /**
     * What a game's switch turned off, to put back when it goes on again: by
     * profile and game, the reactions before, and the game's reactions after (it
     * only fits while they stay so).
     * @type {Map<string, { before: any[], after: string }>}
     */
    kept: new Map(),
  };
  const deviceInfo = () => (store.devices || []).find((d) => d.id === deviceId) || null;
  const layerList = h('ul', { class: 'list', 'aria-label': tr('listLabel') });
  const reactionList = h('ul', { class: 'list', 'aria-label': tr('reactions') });
  const addLayerBtn = btn(stack ? tr('addAbove') : tr('addLayer'), () => addLayer(), { sm: true, icon: 'plus', title: stack ? tr('aboveTitle') : null });
  addLayerBtn.setAttribute('aria-haspopup', 'dialog');
  addLayerBtn.dataset.role = 'add-above';
  const addBelowBtn = stack ? btn(tr('addBelow'), () => addLayer({ where: 'below' }), { sm: true, icon: 'plus', title: tr('belowTitle') }) : null;
  if (addBelowBtn) { addBelowBtn.setAttribute('aria-haspopup', 'dialog'); addBelowBtn.dataset.role = 'add-below'; }
  // A small + beside the heading: the reactions are a short section under the layers.
  const addReactionBtn = iconBtn('plus', tr('addReaction'), () => addReaction(), { size: 'sm' });
  addReactionBtn.dataset.role = 'add-reaction';
  const insp = h('section', { class: 'panel insp', 'aria-label': tr('selectedItem') });
  const errorSlot = h('div', { class: 'lay-unsaved', hidden: true });
  addReactionBtn.setAttribute('aria-haspopup', 'listbox');
  /** A filter of the layers to those that reach one device (a click on the stage). */
  const onlyBar = h('div', { class: 'only-bar', hidden: true });
  const layersPanel = h('section', { class: 'panel layers-panel', 'data-part': 'layers' }, h('div', { class: 'panel-head' }, h('h2', {}, tr('layers')), h('div', { class: 'tools' }, addLayerBtn, addBelowBtn)), onlyBar, layerList);
  const reactionsPanel = device ? null : h('section', { class: 'panel reactions-panel', 'data-part': 'reactions' }, h('div', { class: 'panel-head' }, h('h2', {}, tr('whenSomethingHappens')), h('div', { class: 'tools' }, addReactionBtn)), reactionList);
  /** Rows that stand for content still loading. */
  const skeleton = (n = 3) => Array.from({ length: n }, () => h('li', { class: 'skel-row', 'aria-hidden': 'true' }, h('span'), h('span')));
  layerList.setAttribute('aria-busy', 'true');
  layerList.append(...skeleton());
  reactionList.append(...skeleton(2));
  insp.append(h('div', { class: 'insp-body', 'aria-busy': 'true' }, h('span', { class: 'vh', role: 'status' }, tr('loadingTheEffects')), h('div', { class: 'skel-block' }), h('div', { class: 'skel-block short' }), h('div', { class: 'skel-block' })));
  // Signal events fire the events reactions play; they are the service's, the same in every profile.
  const signalEvents = device ? null : thresholdsEditor({
    signal, saveState,
    items: () => signalItems(),
    values: () => (isObj(S.signals?.signals) ? S.signals.signals : {}),
    head: (title, tools) => inspHead(title, tools),
    isSel: (i) => isSel('threshold', i),
    select: (i) => select('threshold', i),
    reactionsFor: (event) => (S.scene?.reactions || []).map((reaction, i) => ({ i, reaction, name: reactionInfo(reaction.effect?.type)?.name || humanize(reaction.effect?.type || 'reaction') }))
      .filter(({ reaction }) => eventMatches(reaction.event, event)),
    addReaction: (event) => addReaction(event),
    selectReaction: (i) => select('reaction', i),
    onChange: () => { if (S.scene) renderReactions(); },
  });

  const url = group ? `/api/groups/${enc(groupId)}/scene` : device ? `/api/devices/${enc(deviceId)}/scene` : '/api/scene';
  /** Where this editor's layers live, as profileWithPart and copied layers name it. */
  const place = group ? { group: groupId } : device ? { device: deviceId } : {};
  /**
   * The profile whose scene this editor shows. The endpoints above change the
   * running profile; when another one has started meanwhile (an automatic rule,
   * another window), edits still go into this one.
   */
  let profile = null;
  /** The profile running now (the status names it before the profile list has arrived). */
  const running = () => store.profile.active || store.status?.active_profile || null;
  /** The tag of the effects these edits go on from (createSceneSaver). @type {{ tag: string | null }} */
  const base = { tag: null };
  const saver = createSceneSaver({
    url,
    signal,
    base,
    getBody: () => sceneBody(),
    method: () => methodFor(S.scene),
    elsewhere: () => (profile && store.profile.active && store.profile.active !== profile ? (body, m) => saveIntoProfile(profile, body, m) : null),
    onState: (state, err) => {
      if (saveState) saveStateText(saveState, state);
      if (state === 'error') {
        // Something else set these effects meanwhile (another window, a phone).
        if (err?.status === 412) {
          errorSlot.hidden = false;
          fill(errorSlot, note([
            h('strong', {}, tr('notSaved', { message: err.message })),
            h('div', { class: 'inline' },
              btn(tr('keepMine'), () => saver.overwrite(), { sm: true, icon: 'check' }),
              btn(tr('useTheOther'), () => revert(), { sm: true, icon: 'undo' })),
          ], 'bad'));
          return;
        }
        // No answer (the service is away or busy): the same edit can still save.
        const unreached = !err?.status || err.status >= 500;
        const kept = device ? tr('keptDevice') : tr('keptScene');
        errorSlot.hidden = false;
        fill(errorSlot, note([
          h('strong', {}, tr('notSaved', { message: err.message })),
          h('span', {}, unreached
            ? tr('keptUnreached', { kept })
            : tr('keptWrong', { kept })),
          h('div', { class: 'inline' },
            unreached ? btn(tr('tryAgain'), () => saver.retry(), { sm: true, icon: 'refresh' }) : null,
            btn(tr('goBack'), () => revert(), { sm: true, icon: 'undo' })),
        ], 'bad'));
      } else if (state === 'saved') {
        errorSlot.hidden = true;
        onSaved?.();
      }
    },
  });
  /** Saves into profile `name`, which no longer runs: its other effects stay as they are. */
  async function saveIntoProfile(name, body, m) {
    const spec = await api.get(`/api/profiles/${enc(name)}`);
    await api.put(`/api/profiles/${enc(name)}`, profileWithPart(spec, place, m === 'DELETE' ? null : body));
  }
  /** What goes to the service: the linked scene never carries per-device scenes back. */
  function sceneBody(scene = S.scene) {
    if (stack) return sceneOfStack(scene.layers) || { layers: [], over_linked: true };
    if (device) return { layers: scene.layers, over_linked: !!scene.over_linked };
    // Device and group effects have editors of their own: never sent back from here.
    const { devices, groups, ...rest } = scene;
    return rest;
  }
  /** Layers on top of the linked lighting go when the last one does. */
  const methodFor = (scene) => (stack ? (sceneOfStack(scene.layers) ? 'PUT' : 'DELETE')
    : device && !group && deleteWhenEmpty && !scene.layers.length ? 'DELETE' : 'PUT');
  /** Shows or hides the open reaction's warning about fast flashing (reactionInspector). */
  let syncFlashWarning = () => {};
  const changed = ({ list = false } = {}) => {
    syncFlashWarning();
    if (list) renderLists();
    saver.schedule();
    record();
  };

  /* ── Undo and redo: snapshots of the scene after each change ── */

  const hist = /** @type {ReturnType<typeof editHistory<any>>} */ (editHistory({ limit: 100, mergeMs: 800 }));
  let lastHist = '';
  const tellHistory = () => {
    const now = `${hist.canUndo}/${hist.canRedo}`;
    if (now === lastHist) return;
    lastHist = now;
    onHistory?.({ canUndo: hist.canUndo, canRedo: hist.canRedo });
  };
  function record() {
    if (!S.scene) return;
    hist.record(JSON.stringify(S.scene), S.sel && { ...S.sel });
    tellHistory();
  }
  function resetHistory() {
    hist.reset(JSON.stringify(S.scene), S.sel && { ...S.sel });
    tellHistory();
  }
  /** Shows a step of the history: its scene, and what was selected then. */
  function showStep(step) {
    if (!step) return false;
    S.scene = normalizeScene(JSON.parse(step.state));
    const sel = step.extra;
    const list = sel?.type === 'layer' ? S.scene.layers : sel?.type === 'reaction' ? S.scene.reactions : sel?.type === 'threshold' ? signalEvents?.rules : null;
    S.sel = sel && (sel.type === 'group' || list?.[sel.i]) ? { type: sel.type, i: sel.i } : (S.scene.layers.length ? { type: 'layer', i: S.scene.layers.length - 1 } : null);
    renderLists();
    renderInspector();
    saver.schedule();
    tellHistory();
    return true;
  }
  const undo = () => (S.scene ? showStep(hist.undo()) : false);
  const redo = () => (S.scene ? showStep(hist.redo()) : false);
  // A slider dragged, a stop moved: one step however long the pointer is held.
  for (const el of [insp, layerList]) el.addEventListener('pointerdown', () => hist.hold(true), { signal });
  document.addEventListener('pointerup', () => hist.hold(false), { signal });
  document.addEventListener('pointercancel', () => hist.hold(false), { signal });

  function normalizeScene(s) {
    if (stack) {
      const given = isObj(s) ? s : {};
      const flat = Array.isArray(given.layers) && given.layers.some(isLinked) ? given.layers : flatStack(given);
      return { layers: flat.filter(isObj), over_linked: true };
    }
    const scene = isObj(s) ? s : {};
    scene.layers = Array.isArray(scene.layers) ? scene.layers.filter(isObj) : [];
    if (!device) scene.reactions = Array.isArray(scene.reactions) ? scene.reactions.filter(isObj) : [];
    return scene;
  }
  const effectInfo = (type) => S.catalog?.effects?.find((e) => e.kind === type) || null;
  const reactionInfo = (type) => S.catalog?.reactions?.find((r) => r.kind === type) || null;
  const isSel = (type, i) => S.sel?.type === type && S.sel.i === i;

  /** A layer's effect as its pictures show it: in the accent colour, or the song's, when the layer is. */
  const shown = (layer) => shownEffect(layer, ledAccent.value, albumColours.value);
  /** The picture in the inspector's head (its show(effect)), while a layer is selected. */
  let headPicture = null;
  // The accent changed (a theme, the profile's lighting), or the song: the pictures of the layers in it follow.
  signal.addEventListener('abort', watch(() => {
    const album = albumColours.value;
    if (!(ledAccent.value && S.scene?.layers.some((l) => l.accent)) && !(album && S.scene?.layers.some((l) => l.album))) return;
    keepFocus(layerList, S.scene.layers, renderLayerList);
    const layer = S.sel?.type === 'layer' ? S.scene.layers[S.sel.i] : null;
    if (layer?.accent || layer?.album) headPicture?.show(shown(layer));
  }), { once: true });

  /* ── Lists ── */

  /** Re-renders a list and puts focus back on the same control of the same item. */
  function keepFocus(listEl, items, render) {
    const a = document.activeElement;
    let ref = null;
    let role = null;
    if (a && listEl.contains(a)) {
      const li = a.closest('li[data-i]');
      role = a.dataset.role || null;
      if (li && !li.classList.contains('orphan')) ref = items[Number(li.dataset.i)];
    }
    render();
    if (!ref) return;
    const li = listEl.querySelector(`li[data-i="${items.indexOf(ref)}"]:not(.orphan)`);
    const target = (role && li?.querySelector(`[data-role="${role}"]:not(:disabled)`)) || li?.querySelector('[data-role="main"]');
    target?.focus();
  }

  /** Draws the reactions' list again, the focus staying on the same control of the same row (a reaction, a signal event or a group). */
  function renderReactions() {
    const a = /** @type {HTMLElement | null} */ (document.activeElement);
    const key = a && reactionList.contains(a) ? a.closest('li')?.dataset.key : null;
    if (!key) { keepFocus(reactionList, S.scene.reactions, renderReactionList); return; }
    const role = a?.dataset.role || null;
    renderReactionList();
    const row = reactionList.querySelector(`li[data-key="${CSS.escape(key)}"]`);
    /** @type {HTMLElement | null} */ ((role && row?.querySelector(`[data-role="${role}"]:not(:disabled)`)) || row?.querySelector('[data-role="main"]'))?.focus();
  }

  function renderLists() {
    keepFocus(layerList, S.scene.layers, renderLayerList);
    if (!device) renderReactions();
    if (signalEvents?.supported) keepFocus(signalEvents.listEl, signalEvents.rules, signalEvents.renderList);
  }

  function select(type, i, focusList = false) {
    S.sel = i == null ? null : { type, i };
    renderLists();
    renderInspector();
    if (focusList) {
      const listEl = type === 'layer' ? layerList : type === 'threshold' ? signalEvents.listEl : reactionList;
      /** @type {HTMLElement | null} */ (listEl.querySelector('.item.sel .item-main'))?.focus();
    }
    // In the one-column layout the editor sits below the lists: bring it into view
    // (not where it is a panel docked over the page, which scrolls by itself).
    const box = insp.closest('.lt-right');
    if (S.sel && innerWidth <= 960 && !(box && getComputedStyle(box).position === 'absolute')) {
      const r = insp.getBoundingClientRect();
      if (r.top > innerHeight * 0.6 || r.top < 0) {
        insp.scrollIntoView({ behavior: reducedMotion() ? 'auto' : 'smooth', block: 'start' });
      }
    }
  }

  /** Devices that have LEDs (a motherboard with only a screen has none to light). */
  const lightingDevices = () => (store.devices || []).filter((d) => deviceLedCount(d) > 0 || (Array.isArray(d.zones) && d.zones.some((z) => num(z.led_count) > 0)));
  const deviceName = (id) => (store.devices || []).find((d) => d.id === id)?.name || id;

  function layerSub(layer, info) {
    if (device && !group) {
      const ledCount = Array.isArray(layer.leds) ? layer.leds.reduce((sum, r) => sum + (Array.isArray(r) ? Math.max(0, num(r[1]) - num(r[0]) + 1) : 0), 0) : null;
      const scope = [Array.isArray(layer.zones) ? tr('zones', { n: layer.zones.length }) : null, ledCount != null ? tr('leds', { n: ledCount }) : null].filter(Boolean).join(', ');
      return [layerLine({ ...layer, devices: undefined }, { effectName: effectWords(layer.effect, info) }), scope].filter(Boolean).join(' · ');
    }
    return layerLine(layer, { effectName: effectWords(layer.effect, info), deviceName, total: group ? groupMembers().length : lightingDevices().length, what: group ? 'stick' : 'device' });
  }

  /** Whether a layer draws on device `id` (the stage's click filter). */
  const reaches = (layer, id) => !Array.isArray(layer.devices) || layer.devices.includes(id);
  /** Shows only the layers that reach device `id` (null: all of them). */
  function showOnly(id) {
    S.only = id && !device ? id : null;
    fill(onlyBar);
    onlyBar.hidden = !S.only;
    if (S.only) {
      onlyBar.append(h('span', {}, tr('layersOn', { name: deviceName(S.only) })), iconBtn('x', tr('showEveryLayer'), () => showOnly(null), { size: 'sm' }));
    }
    if (S.scene) renderLists();
  }

  function renderLayerList() {
    const L = S.scene.layers;
    fill(layerList);
    layerList.removeAttribute('aria-busy');
    if (!L.length) {
      const clip = heldClip();
      // The linked lighting with no layers: the way to the first one, straight into the library.
      const first = device ? null : btn(libraryText('addFirst'), () => addLayer(), { sm: true, primary: true, icon: 'plus' });
      if (first) { first.setAttribute('aria-haspopup', 'dialog'); first.dataset.role = 'add-first'; }
      layerList.append(h('li', { class: 'list-empty' }, group ? tr('emptyGroup') : device ? tr('emptyDevice') : libraryText('emptyLinked'),
        first || clip ? h('div', { class: 'list-empty-tools' }, first, clip ? btn(tr('paste', { name: clipName(clip) }), () => pasteLayers(null, heldClip()), { sm: true, icon: 'paste' }) : null) : null));
      return;
    }
    let hiddenByOnly = 0;
    for (let i = L.length - 1; i >= 0; i--) {
      const layer = L[i];
      if (isLinked(layer)) { layerList.append(linkedRow(layer, i)); continue; }
      if (S.only && !reaches(layer, S.only)) { hiddenByOnly++; continue; }
      const info = effectInfo(layer.effect?.type);
      const li = h('li', { class: ['item', isSel('layer', i) && 'sel', layer.enabled === false && 'disabled', stack && (i < markerAt() ? 'below' : 'above')], draggable: 'true', dataset: { i: String(i) } });
      const sw = switchInput({
        checked: layer.enabled !== false, label: tr('showLayer', { name: shownName(layer.name, info) || info?.name || tr('layer') }),
        onChange: (v) => { layer.enabled = v; li.classList.toggle('disabled', !v); changed(); if (isSel('layer', i)) renderInspector(); },
      });
      sw.dataset.role = 'switch';
      const name = shownName(layer.name, info) || info?.name || tr('layer');
      const actions = { name, items: () => layerItems(i, sw) };
      setActions(li, actions);
      const more = iconBtn('more', tr('moreFor', { name }), (e) => openMenu(/** @type {HTMLElement} */ (e.currentTarget), asOpenMenu(menuItems(actions)), { align: 'end' }));
      more.setAttribute('aria-haspopup', 'menu');
      more.setAttribute('aria-expanded', 'false');
      more.dataset.role = 'more';
      li.append(h('span', { class: 'grip', 'aria-hidden': 'true' }, icon('grip')), sw,
        h('button', { type: 'button', class: 'item-main', dataset: { role: 'main' }, 'aria-current': isSel('layer', i) ? 'true' : null, onclick: () => select('layer', i), 'aria-keyshortcuts': 'Alt+ArrowUp Alt+ArrowDown Control+C Control+V' },
          staticThumb(shown(layer), 40, 24),
          h('span', { class: 'item-text' }, h('span', { class: 'item-title' }, layer.name || info?.name || tr('aLayer')), h('span', { class: 'item-sub' }, layerSub(layer, info)))),
        h('span', { class: 'item-tools' }, more));
      reorderable(li, i);
      layerList.append(li);
    }
    if (hiddenByOnly && !layerList.querySelector('li.item')) layerList.append(h('li', { class: 'list-empty' }, tr('noneOn', { name: deviceName(S.only) })));
  }

  /**
   * A layer's actions, for its ⋯ and its right click alike: move it, hide or
   * show it (its switch, `sw`), duplicate, copy, paste above, then Delete.
   * @returns {import('../kit/menu.js').MenuItem[]}
   */
  function layerItems(i, sw) {
    const L = S.scene.layers;
    const clip = heldClip();
    return [
      { label: tr('moveUp'), icon: 'up', disabled: i === L.length - 1, run: () => moveLayer(i, 1, true) },
      { label: tr('moveDown'), icon: 'down', disabled: i === 0, run: () => moveLayer(i, -1, true) },
      { label: L[i]?.enabled === false ? tr('show') : tr('hide'), icon: L[i]?.enabled === false ? 'eye' : 'eye-off', run: () => sw.click() },
      { label: tr('duplicate'), icon: 'dup', run: () => duplicateLayer(i) },
      { label: tr('copy'), icon: 'copy', detail: tr('ctrlC'), run: () => copyLayer(i) },
      { label: tr('pasteAbove'), icon: 'paste', detail: clip ? tr('pasteKey', { name: clipName(clip) }) : tr('nothingCopiedYet'), disabled: !clip, run: () => pasteLayers(i, clip) },
      { separator: true },
      { label: tr('delete'), icon: 'trash', danger: true, run: () => deleteLayer(i) },
    ];
  }

  /** Where the linked lighting is in a stack (-1 without one). */
  const markerAt = () => (stack && S.scene ? S.scene.layers.findIndex(isLinked) : -1);

  /**
   * The linked lighting's row in a device's stack: it can't be hidden or deleted;
   * it moves (the layers around it change sides) and has its blend and opacity.
   */
  function linkedRow(layer, i) {
    const li = h('li', { class: ['item', 'linked-row', isSel('layer', i) && 'sel'], draggable: 'true', dataset: { i: String(i), role: 'linked' } });
    const L = S.scene.layers;
    const actions = {
      name: tr('linkedLighting'),
      items: () => [
        { label: tr('moveUp'), icon: 'up', disabled: i === L.length - 1, run: () => moveLayer(i, 1, true) },
        { label: tr('moveDown'), icon: 'down', disabled: i === 0, run: () => moveLayer(i, -1, true) },
      ],
    };
    setActions(li, actions);
    const more = iconBtn('more', tr('moreLinked'), (e) => openMenu(/** @type {HTMLElement} */ (e.currentTarget), asOpenMenu(menuItems(actions)), { align: 'end' }));
    more.setAttribute('aria-haspopup', 'menu');
    more.dataset.role = 'more';
    li.append(h('span', { class: 'grip', 'aria-hidden': 'true' }, icon('grip')),
      h('span', { class: 'linked-lock', title: tr('linkedStays') }, icon('link')),
      h('button', { type: 'button', class: 'item-main', dataset: { role: 'main' }, 'aria-current': isSel('layer', i) ? 'true' : null, onclick: () => select('layer', i), title: tr('linkedMoves') },
        h('span', { class: 'item-text' }, h('span', { class: 'item-title' }, tr('linkedLighting')), h('span', { class: 'item-sub' }, linkedSub(layer)))),
      h('span', { class: 'item-tools' }, more));
    reorderable(li, i);
    return li;
  }
  /** "Rainbow wave from the Default profile; screen, 60 %". */
  function linkedSub(layer) {
    const mix = [layer.blend && layer.blend !== 'normal' ? blendWord(layer.blend) : null, num(layer.opacity, 1) < 1 ? `${Math.round(num(layer.opacity, 1) * 100)} %` : null].filter(Boolean).join(', ');
    return [linkedText || tr('linkedWhere'), mix].filter(Boolean).join(' · ');
  }
  /** What the linked lighting is now (the page says: its effect and profile). */
  let linkedText = '';

  /** Alt+arrows and dragging move a layer's row. */
  function reorderable(li, i) {
      li.addEventListener('keydown', (e) => {
        if (e.altKey && (e.key === 'ArrowUp' || e.key === 'ArrowDown')) {
          e.preventDefault();
          moveLayer(i, e.key === 'ArrowUp' ? 1 : -1, true);
        }
      });
      // Drag to reorder (mouse); the arrow buttons and Alt+arrows do the same from the keyboard.
      li.addEventListener('dragstart', (e) => {
        e.dataTransfer.setData('text/plain', String(i));
        e.dataTransfer.effectAllowed = 'move';
        li.classList.add('dragging');
      });
      li.addEventListener('dragend', () => li.classList.remove('dragging'));
      li.addEventListener('dragover', (e) => {
        e.preventDefault();
        const r = li.getBoundingClientRect();
        const before = e.clientY < r.top + r.height / 2;
        li.classList.toggle('drop-before', before);
        li.classList.toggle('drop-after', !before);
      });
      li.addEventListener('dragleave', () => li.classList.remove('drop-before', 'drop-after'));
      li.addEventListener('drop', (e) => {
        e.preventDefault();
        const before = li.classList.contains('drop-before');
        li.classList.remove('drop-before', 'drop-after');
        const from = Number(e.dataTransfer.getData('text/plain'));
        if (!Number.isInteger(from) || from === i) return;
        // The list shows the top layer first: dropping "before" an item puts it above (a higher index).
        let to = before ? i + 1 : i;
        if (from < to) to--;
        moveLayerTo(from, to);
      });
  }

  /** What the words of events need: the games and adapters, the signal events, the readings' names. */
  function eventContext() {
    const sources = [];
    for (const g of S.games?.games || []) sources.push({ id: g.id, name: g.name || g.id, events: g.events || [] });
    for (const a of S.adapters?.adapters || []) {
      const ex = sources.find((x) => x.id === a.id);
      if (ex) { if (!ex.events.length) ex.events = a.events || []; } else sources.push({ id: a.id, name: a.name || a.id, events: a.events || [] });
    }
    if (store.status?.optional_modules?.includes(AGENTS_MODULE)) sources.push(agentsSource());
    const items = signalItems();
    return {
      sources,
      rules: signalEvents?.rules || [],
      signalName: (n) => { const it = items.find((x) => x.value === n); return it ? signalName(it) : n; },
      unitOf: (n) => items.find((x) => x.value === n)?.unit || '',
    };
  }

  /* ── When something happens: the reactions, one row per game ──
     The list shows a row for each game (its reactions, how many are on, the
     pack they are, a switch for all of them); a click opens the game in the
     inspector: its pack, a row for each of its events, and from a row the
     reaction's own settings, with a way back. Reactions to signal events (the
     sensors') and the rest (other) fold into a row the same way from FOLD_AT
     rows; fewer stay rows of their own. Only the view groups them: the profile
     keeps one flat list of reactions. */

  /**
   * The signal that lasts while event `event`'s state does, or null: a game's or
   * adapter's event that says it has a state (`state` in `GET /api/games` and
   * `/api/adapters`), or a signal event's (its reading past its value; the
   * service looks that up by the event's name).
   * @param {string} event @param {ReturnType<typeof eventContext>} [ctx]
   * @returns {string | null}
   */
  function stateOf(event, ctx = eventContext()) {
    if (!event || event.includes('*')) return null;
    for (const src of ctx.sources) {
      for (const ev of src.events || []) {
        const name = String(ev.name).includes('.') ? ev.name : `${src.id}.${ev.name}`;
        if (name === event && typeof ev.state === 'string' && ev.state) return ev.state;
      }
    }
    return (signalEvents?.supported ? signalEvents.rules : []).some((r) => r.event === event) ? event : null;
  }

  /**
   * The reactions in groups (lib/game-library.js), the signal events nothing
   * plays yet with the sensors', and whether each group is one row (`folded`).
   */
  function reactionGroups() {
    const ctx = eventContext();
    const R = S.scene.reactions;
    const rules = signalEvents?.supported ? signalEvents.rules : [];
    const groups = /** @type {any[]} */ (groupReactions(R, { sources: ctx.sources, ruleEvents: rules.map((r) => r.event).filter(Boolean) }));
    const orphans = rules.map((r, i) => ({ r, i })).filter(({ r }) => !r.event || !R.some((x) => eventMatches(x.event, r.event)));
    if (orphans.length) {
      let g = groups.find((x) => x.kind === 'sensors');
      if (!g) {
        g = { key: 'sensors', kind: 'sensors', id: 'sensors', name: tr('sensors'), events: [], items: [] };
        const at = groups.findIndex((x) => x.kind === 'other');
        groups.splice(at < 0 ? groups.length : at, 0, g);
      }
      g.orphans = orphans;
    }
    // A game with own effects and no events known yet still has its row.
    for (const id of new Set(gameEffects().map((e) => e.game))) {
      if (typeof id !== 'string' || groups.some((g) => g.key === `game:${id}`)) continue;
      const src = ctx.sources.find((x) => x.id === id);
      const at = groups.findIndex((x) => x.kind !== 'game');
      groups.splice(at < 0 ? groups.length : at, 0, { key: `game:${id}`, kind: 'game', id, name: src?.name || id, events: [], items: [] });
    }
    for (const g of groups) {
      g.orphans ||= [];
      g.folded = g.kind === 'game' || g.items.length + g.orphans.length >= FOLD_AT;
    }
    return { groups, ctx };
  }

  /** The scene's game effects (pages/game-effects/). */
  function gameEffects() {
    return Array.isArray(S.scene?.game_effects) ? S.scene.game_effects.filter(isObj) : [];
  }

  /** A game's own effects, each with its switch and a link to its page; null without any. @param {any} g */
  function effectRows(g) {
    const mine = gameEffects().filter((e) => e.game === g.id);
    if (!mine.length) return null;
    const src = /** @type {any} */ (eventContext().sources.find((x) => x.id === g.id));
    const ctx = { signals: Array.isArray(src?.signals) ? src.signals : [], events: g.events, game: g.id, values: null };
    const list = h('ul', { class: 'list rx-rows', 'aria-label': tr('ownEffectsOf', { name: g.name }) });
    for (const e of mine) {
      const title = String(e.name || e.id);
      const li = h('li', { class: ['item', 'rx-item', e.enabled === false && 'disabled'], dataset: { row: `f${e.id}`, effect: String(e.id) } });
      li.append(
        setProps(switchInput({
          checked: e.enabled !== false, label: tr('use', { title }),
          onChange: (v) => { e.enabled = v; li.classList.toggle('disabled', !v); changed({ list: true }); },
        }), { dataset: { role: 'switch' } }),
        h('a', { class: 'item-main', href: `#/games/${enc(g.id)}/effect/${enc(e.id)}`, dataset: { role: 'main' } },
          h('span', { class: 'item-text' }, h('span', { class: 'item-title' }, title), h('span', { class: 'item-sub' }, effectLine(e, ctx)))),
        h('span', { class: 'item-tools' }));
      list.append(li);
    }
    return [h('h3', { class: 'rx-sub-head' }, tr('ownEffects')), list];
  }

  /** The folded group the selection is in (a game's, or the sensors' or other ones as one row), or null. */
  function selGroup(groups) {
    const sel = S.sel;
    if (!sel) return null;
    if (sel.type === 'group') return groups.find((g) => g.key === sel.i) || null;
    if (sel.type === 'reaction') return groups.find((g) => g.folded && g.items.some((it) => it.i === sel.i)) || null;
    if (sel.type === 'threshold') return groups.find((g) => g.folded && g.kind === 'sensors') || null;
    return null;
  }

  /** A reaction's look as a small LED plate that plays (kit/swatches.js). */
  function lookSwatch(r) {
    const sw = /** @type {any} */ (h('cd-reaction-swatch'));
    sw.effect = r?.effect || null;
    sw.off = !!r && r.enabled === false;
    return sw;
  }

  /** What a reaction's lights do: "Ripple, amber", "Flash, red · while it lasts" (held on its own event's signal). */
  function lookLine(r) {
    return reactionLine(r, reactionInfo(r.effect?.type)?.name, stateOf(r.event));
  }

  /**
   * A row of reaction `i`: its switch, its look, what happens and what the
   * lights do, Try it. `onOpen` opens it (the default selects it); `onToggle`
   * follows its switch (the default saves).
   */
  function reactionRow(i, { title, sub, onOpen = null, onToggle = null }) {
    const r = S.scene.reactions[i];
    const sw = lookSwatch(r);
    const li = h('li', { class: ['item', 'rx-item', isSel('reaction', i) && 'sel', r.enabled === false && 'disabled'], dataset: { i: String(i), kind: 'reaction' } });
    li.append(
      setProps(switchInput({
        checked: r.enabled !== false, label: tr('use', { title }),
        onChange: (v) => {
          r.enabled = v;
          sw.off = !v;
          li.classList.toggle('disabled', !v);
          if (v) sw.play();
          if (onToggle) onToggle(v);
          else { changed(); if (isSel('reaction', i)) renderInspector(); }
        },
      }), { dataset: { role: 'switch' } }),
      h('button', { type: 'button', class: 'item-main', dataset: { role: 'main' }, 'aria-current': isSel('reaction', i) ? 'true' : null, onclick: () => (onOpen ? onOpen() : select('reaction', i)) },
        sw, h('span', { class: 'item-text' }, h('span', { class: 'item-title' }, title), sub ? h('span', { class: 'item-sub' }, sub) : null)),
      h('span', { class: 'item-tools' }, setProps(iconBtn('bolt', tr('tryNamed', { title }), () => { sw.play(); testReaction(r); }), { dataset: { role: 'test' } })));
    li.addEventListener('pointerenter', () => sw.play());
    const onOff = /** @type {HTMLInputElement} */ (li.querySelector('[data-role="switch"]'));
    // Its right click: try it, turn it off or on (its switch), duplicate, delete.
    setActions(li, {
      name: title,
      items: () => [
        { label: tr('tryIt'), icon: 'bolt', run: () => { sw.play(); testReaction(r); } },
        { label: r.enabled === false ? tr('turnOn') : tr('turnOff'), icon: 'power', run: () => onOff.click() },
        { label: tr('duplicate'), icon: 'dup', run: () => { S.scene.reactions.splice(i + 1, 0, clone(r)); select('reaction', i + 1); changed({ list: true }); } },
        { separator: true },
        { label: tr('delete'), icon: 'trash', danger: true, run: () => deleteReaction(i) },
      ],
    });
    return li;
  }

  /** A signal event nothing in this profile plays yet: it opens in the inspector, + adds a reaction to it. */
  function orphanRow({ r, i }, ctx) {
    const li = h('li', { class: ['item', 'orphan', isSel('threshold', i) && 'sel', r.enabled === false && 'disabled'], dataset: { i: String(i), kind: 'threshold' } });
    li.append(h('span', { class: 'th-glyph', 'aria-hidden': 'true' }, icon('sensors')),
      h('button', { type: 'button', class: 'item-main', dataset: { role: 'main' }, 'aria-current': isSel('threshold', i) ? 'true' : null, onclick: () => select('threshold', i) },
        h('span', { class: 'item-text' }, h('span', { class: 'item-title' }, r.signal ? ruleWords(r, ctx) : tr('readingCrosses')),
          h('span', { class: 'item-sub' }, tr('nothingPlays')))),
      h('span', { class: 'item-tools' }, r.event ? setProps(iconBtn('plus', r.signal ? tr('addReactionTo', { name: ruleWords(r, ctx) }) : tr('addReactionToIt'), () => addReaction(r.event)), { dataset: { role: 'add' } }) : null));
    return li;
  }

  /**
   * What a game's row says: "9 reactions · Recommended", "8 of 10 reactions on ·
   * Your own mix", "Off". A pack's count is of what it lights (reactions another
   * pack turned off are left out); the user's own mix says how many are on.
   */
  function gameLine(sum) {
    if (sum.pack === 'off') return tr('off');
    if (sum.pack) return `${tr('reactionsN', { n: sum.on })} · ${PACKS.find((p) => p.id === sum.pack)?.label}`;
    return tr('ownMix', { reactions: onOf(sum.on, sum.total) });
  }

  /** "9 reactions", or "8 of 10 reactions on". @param {number} on @param {number} total */
  const onOf = (on, total) => (on === total ? tr('reactionsN', { n: total }) : tr('reactionsOn', { on, n: total }));

  /** The looks of a group's reactions as a short LED strip: one light each, in its colour, dark when off. */
  function lookStrip(items) {
    const max = 16;
    const strip = h('span', { class: 'rx-strip', 'aria-hidden': 'true' });
    for (const { r } of items.slice(0, max)) {
      const on = r.enabled !== false;
      const c = on ? normHex(r.effect?.color || '') : '';
      strip.append(h('i', { class: c ? 'lit' : null, style: c ? { '--rx-c': c } : null }));
    }
    if (items.length > max) strip.append(h('span', { class: 'rx-strip-more' }, `+${items.length - max}`));
    return strip;
  }

  /** A group as one row: a game's switch (or the sensors' or other glyph), its name, what it does, its strip of looks. */
  function groupRow(g) {
    const inside = selGroup([g])?.key === g.key;
    const li = h('li', { class: ['item', 'rx-group', inside && 'sel'], dataset: { key: g.key, kind: g.kind } });
    let lead;
    let line;
    const fx = gameEffects().filter((e) => e.game === g.id).length;
    if (g.kind === 'game' && isMakerId(g.id)) {
      // Candela shows such a game in its own look until a rule changes it: no switch for all of it, and no packs.
      const sum = gameSummary(S.scene.reactions, g.id, g.events);
      line = [sum.total ? tr('makerChanged', { n: sum.total }) : tr('makerLook'), fx ? tr('ownEffectsN', { n: fx }) : ''].filter(Boolean).join(' · ');
      lead = h('span', { class: 'th-glyph', 'aria-hidden': 'true' }, icon('games'));
    } else if (g.kind === 'game') {
      const sum = gameSummary(S.scene.reactions, g.id, g.events);
      line = [g.id === AGENTS_SOURCE && sum.on ? onOf(sum.on, sum.total) : gameLine(sum), fx ? tr('ownEffectsN', { n: fx }) : ''].filter(Boolean).join(' · ');
      lead = setProps(switchInput({ checked: sum.on > 0, label: tr('reactionsTo', { name: g.name }), onChange: (v) => setGame(g, v) }), { dataset: { role: 'switch' } });
      if (!sum.on) li.classList.add('disabled');
    } else {
      const on = g.items.filter((it) => it.r.enabled !== false).length;
      const n = g.items.length;
      line = [n ? onOf(on, n) : '', g.orphans.length ? tr('notUsed', { n: g.orphans.length }) : '']
        .filter(Boolean).join(' · ');
      lead = h('span', { class: 'th-glyph', 'aria-hidden': 'true' }, icon(g.kind === 'sensors' ? 'sensors' : 'bolt'));
    }
    li.append(lead,
      h('button', { type: 'button', class: 'item-main', dataset: { role: 'main' }, 'aria-current': inside ? 'true' : null, onclick: () => openGroup(g.key) },
        g.kind === 'game' ? h('span', { class: 'rx-badge', 'aria-hidden': 'true' }, initials(g.name)) : null,
        h('span', { class: 'item-text' }, h('span', { class: 'item-title' }, g.name), h('span', { class: 'item-sub' }, line),
          g.items.length ? lookStrip(g.items) : null)),
      h('span', { class: 'item-tools' }));
    return li;
  }

  /**
   * The list: a row per game, then the sensors' and the other reactions (one
   * row each from FOLD_AT, else a row per reaction and per signal event nothing
   * plays yet, in words: "GPU temperature over 80 °C" · "Flash, red · in every
   * profile"). Until the games are known it waits, so rows don't jump.
   */
  function renderReactionList() {
    fill(reactionList);
    reactionsPanel?.classList.remove('is-empty');
    if (!S.sourcesKnown) { reactionList.append(...skeleton(2)); return; }
    const { groups, ctx } = reactionGroups();
    // None: the section is its heading and its +, one line.
    reactionsPanel?.classList.toggle('is-empty', !groups.length);
    if (!groups.length) {
      reactionList.append(h('li', { class: 'list-empty' }, tr('noReactionsYet')));
      return;
    }
    for (const g of groups) {
      if (g.folded) { reactionList.append(groupRow(g)); continue; }
      for (const { r, i } of g.items) {
        const ev = eventWords(r.event, ctx);
        reactionList.append(reactionRow(i, { title: ev.text, sub: [reactionLine(r, reactionInfo(r.effect?.type)?.name, stateOf(r.event, ctx)), ev.kind === 'sensor' ? tr('inEveryProfile') : ''].filter(Boolean).join(' · ') }));
      }
      for (const o of g.orphans) reactionList.append(orphanRow(o, ctx));
    }
  }

  /** Puts the focus back on the same control of the same row of the inspector's list, after it is drawn again. */
  function keepInspFocus(draw) {
    const a = /** @type {HTMLElement | null} */ (document.activeElement);
    const li = a && insp.contains(a) ? a.closest('li[data-row]') : null;
    const row = /** @type {HTMLElement | null} */ (li)?.dataset.row;
    const role = a?.dataset.role;
    draw();
    if (!row) return;
    const at = insp.querySelector(`li[data-row="${CSS.escape(row)}"]`);
    /** @type {HTMLElement | null} */ ((role && at?.querySelector(`[data-role="${role}"]:not(:disabled)`)) || at?.querySelector('[data-role="main"]'))?.focus();
  }

  /** The reactions changed as a whole (a pack, a game's switch): one step to undo, the lists and the inspector drawn again. */
  function reactionsChanged(next) {
    // The step before keeps what is selected now (the game), so Undo comes back to it.
    record();
    S.scene.reactions = next;
    hist.cut();
    changed({ list: true });
    hist.cut();
    if (S.sel && S.sel.type !== 'layer') keepInspFocus(renderInspector);
  }

  /** Game `g`'s reactions in `list`, to compare. */
  const gameJson = (g, list) => JSON.stringify(list.filter((r) => isObj(r) && typeof r.event === 'string' && r.event.startsWith(`${g.id}.`)));
  /** Game `g` went off (its switch, or the Off pack): what it was, for its switch to put back. */
  const keepGame = (g, before, next) => S.kept.set(`${profile}|${g.id}`, { before, after: gameJson(g, next) });

  /** Turns game `g`'s reactions off or on (lib/game-library.js, switchGame); on puts back what off took, while nothing changed since. */
  function setGame(g, on) {
    const memo = `${profile}|${g.id}`;
    const before = S.scene.reactions;
    let kept = null;
    if (on) {
      const k = S.kept.get(memo);
      if (k && k.after === gameJson(g, before)) kept = k.before;
      S.kept.delete(memo);
    }
    const next = switchGame(before, g.id, g.events, on, kept);
    if (!on) keepGame(g, before, next);
    reactionsChanged(next);
    if (!on) toast(tr('noLonger', { name: g.name }), { timeout: 6000, action: { label: tr('undo'), run: () => undo() } });
  }

  /** Gives game `g` pack `pack` (lib/game-library.js, as the Games page does), with Undo. */
  function pickPack(g, pack) {
    const before = S.scene.reactions;
    const next = applyPack(before, g.id, g.events, pack);
    if (JSON.stringify(next) === JSON.stringify(before)) return;
    if (pack === 'off' && gameSummary(before, g.id, g.events).on) keepGame(g, before, next);
    reactionsChanged(next);
    for (const sw of insp.querySelectorAll('.rx-item:not(.disabled) cd-reaction-swatch')) /** @type {any} */ (sw).play();
    const label = PACKS.find((p) => p.id === pack)?.label || pack;
    toast(pack === 'off' ? tr('noLonger', { name: g.name }) : tr('packPicked', { name: g.name, label }), { timeout: 6000, action: { label: tr('undo'), run: () => undo() } });
  }

  /** The look an event of game `id` gets when switched on without one: Recommended's, else Intense's, else the first offered. */
  const defaultLook = (id, ev) => lookFor(id, ev, 'recommended') || lookFor(id, ev, 'intense') || looksFor(id, ev)[0];

  /** The inspector's column starts at its top again (a group opened, or one of its reactions). */
  const inspTop = () => { const box = insp.closest('.lt-right'); if (box) box.scrollTop = 0; };

  /** Opens group `key` in the inspector, from its top. */
  function openGroup(key) {
    select('group', key);
    inspTop();
  }

  /** Opens reaction `i` from a group's view; the focus goes to the way back. */
  function openFromGroup(i) {
    select('reaction', i);
    inspTop();
    /** @type {HTMLElement | null} */ (insp.querySelector('[data-role="back"]'))?.focus();
  }

  /**
   * A group in the inspector. A game: its pack (Off, Subtle, Recommended,
   * Intense; "Your own mix" when edited by hand), then a row for each of its
   * events (a reaction to it, or none: "Nothing happens", its switch adds the
   * look Recommended gives), and Add for its events. The sensors' and other
   * ones: their rows, and Add.
   */
  function groupInspector(key) {
    const { groups, ctx } = reactionGroups();
    const g = groups.find((x) => x.key === key);
    if (!g) { S.sel = null; renderInspector(); return; }
    const add = btn(g.kind === 'game' ? tr('addReactionTo', { name: g.name }) : tr('addReaction'), () => addReaction(null, { only: g.key, anchor: add }), { sm: true, ghost: true, icon: 'plus', class: 'rx-add' });
    add.setAttribute('aria-haspopup', 'listbox');
    add.dataset.role = 'add-reaction';
    const agents = g.id === AGENTS_SOURCE;
    inspHead(g.name, agents ? [h('a', { class: 'icon-btn sm', href: `#/modules/${AGENTS_MODULE}`, 'aria-label': tr('onModules', { name: g.name }), title: tr('onModules', { name: g.name }) }, icon('modules'))] : g.kind === 'game'
      ? [h('a', { class: 'icon-btn sm', href: `#/games/${enc(g.id)}`, 'aria-label': tr('onGames', { name: g.name }), title: tr('onGames', { name: g.name }) }, icon('games'))] : []);
    const body = h('div', { class: 'insp-body rx-view', dataset: { part: 'reaction-group', key: g.key } }, errorSlot);
    insp.append(body);
    const list = h('ul', { class: 'list rx-rows', 'aria-label': g.kind === 'game' ? tr('eventsOf', { name: g.name }) : tr('reactionsOf', { name: g.name }) });
    const after = () => { changed({ list: true }); keepInspFocus(renderInspector); };
    if (g.kind === 'game') {
      const sum = gameSummary(S.scene.reactions, g.id, g.events);
      const maker = isMakerId(g.id);
      if (agents || maker) { /* No packs: they are a game's own, and a maker's game has Candela's look. */ } else if (g.events.length) {
        const label = h('span', { class: 'rx-pack-label', id: `rx-pack-${g.id}` }, tr('pack'));
        const seg = segmented({ label: tr('packFor', { name: g.name }), value: sum.pack, cls: 'rx-packs', options: PACKS.map((p) => ({ value: p.id, label: p.label, title: p.text })), onChange: (p) => pickPack(g, p) });
        const said = sum.pack === '' ? tr('ownMixText') : PACKS.find((p) => p.id === sum.pack)?.text;
        body.append(h('div', { class: 'rx-pack' }, label, seg, h('p', { class: ['rx-pack-said', sum.pack === '' && 'mix'], role: 'status' }, said)));
      } else body.append(h('p', { class: 'help' }, tr('packsNeed', { name: g.name })));
      for (const row of gameRows(S.scene.reactions, g.id, g.events)) {
        const title = row.ev ? eventText(row.ev, g.id).title : eventWords(row.event, ctx).text.replace(`${g.name}: `, '');
        if (row.r) {
          const li = reactionRow(row.i, { title, sub: lookLine(row.r), onOpen: () => openFromGroup(row.i), onToggle: after });
          li.dataset.row = `r${row.i}`;
          list.append(li);
          continue;
        }
        // A maker's name without a rule shows Candela's look (said once below).
        if (maker) continue;
        const ev = row.ev;
        const li = h('li', { class: ['item', 'rx-item', 'is-none'], dataset: { row: `e${ev.name}`, event: ev.name } });
        li.append(
          setProps(switchInput({
            checked: false, label: tr('use', { title }),
            onChange: () => {
              record();
              S.scene.reactions = setOn(S.scene.reactions, ev.name, true, defaultLook(g.id, ev));
              const i = S.scene.reactions.length - 1;
              after();
              /** @type {any} */ (insp.querySelector(`li[data-row="r${i}"] cd-reaction-swatch`))?.play();
              /** @type {HTMLElement | null} */ (insp.querySelector(`li[data-row="r${i}"] [data-role="switch"]`))?.focus();
            },
          }), { dataset: { role: 'switch' } }),
          h('span', { class: 'item-main' }, lookSwatch(null), h('span', { class: 'item-text' }, h('span', { class: 'item-title' }, title), h('span', { class: 'item-sub' }, tr('nothingHappens')))),
          h('span', { class: 'item-tools' }));
        list.append(li);
      }
    } else {
      for (const { r, i } of g.items) {
        const ev = eventWords(r.event, ctx);
        const li = reactionRow(i, { title: ev.text, sub: [lookLine(r), ev.kind === 'sensor' ? tr('inEveryProfile') : ''].filter(Boolean).join(' · '), onOpen: () => openFromGroup(i), onToggle: after });
        li.dataset.row = `r${i}`;
        list.append(li);
      }
      for (const o of g.orphans) {
        const li = orphanRow(o, ctx);
        li.classList.add('rx-item');
        li.dataset.row = `t${o.i}`;
        list.append(li);
      }
    }
    const fx = g.kind === 'game' ? effectRows(g) : null;
    const maker = g.kind === 'game' && isMakerId(g.id);
    if (!list.children.length && !fx && !maker) list.append(h('li', { class: 'list-empty' }, tr('nothingHereNow')));
    body.append(...(list.children.length ? [list] : []), ...(maker ? [h('p', { class: 'help' }, tr('makerRest'))] : []), ...(fx ?? []), h('div', { class: 'rx-foot' }, add));
  }

  /** The way back from a reaction or signal event to the group it is in, or null. */
  function backBar() {
    const from = S.sel;
    const g = selGroup(reactionGroups().groups);
    if (!g || !from || from.type === 'group') return null;
    const b = h('button', {
      type: 'button', class: 'insp-back', dataset: { role: 'back' },
      onclick: () => {
        openGroup(g.key);
        /** @type {HTMLElement | null} */ (insp.querySelector(`li[data-kind="${from.type}"][data-i="${from.i}"] [data-role="main"]`))?.focus();
      },
    }, icon('back'), h('span', {}, tr('backTo', { name: g.name })));
    return h('div', { class: 'insp-back-bar' }, b);
  }

  /* ── Undo ── */

  /**
   * The toast that offers to undo a change to the scene. `undo(scene)` takes the
   * change back in a scene and says what to select then (false: nothing was there
   * to undo). It acts on the scene and profile the change was made in: here while
   * this editor edits that profile, else (another profile runs now and this editor
   * shows it) straight in that profile. It closes when the editor goes.
   * @param {string} message
   * @param {(scene: any) => ({ type: string, i: number } | null | false)} undo
   * @param {'info' | 'ok'} [kind]
   */
  function undoToast(message, undo, kind = 'info') {
    const made = { scene: S.scene, profile };
    // The change is the last step of the history: Undo there is the header's Undo.
    const step = { depth: hist.depth, state: JSON.stringify(S.scene) };
    const close = toast(message, { kind, action: { label: tr('undo'), run: () => { runUndo(); } } });
    signal.addEventListener('abort', close, { once: true });
    async function runUndo() {
      if (signal.aborted) return;
      if (made.scene === S.scene && hist.depth === step.depth && JSON.stringify(S.scene) === step.state && hist.canUndo) { showStep(hist.undo()); return; }
      const { scene, into } = undoTarget(made, { scene: S.scene, profile });
      const sel = undo(scene);
      if (sel === false) return;
      if (!into) {
        if (sel) select(sel.type, sel.i, true);
        else { S.sel = null; renderLists(); renderInspector(); }
        changed({ list: true });
        return;
      }
      try {
        await saveIntoProfile(into, sceneBody(scene), methodFor(scene));
        toast(tr('undoneIn', { into }), { kind: 'ok', timeout: 2400 });
      } catch (e) { reportError(e, tr('undoFailedIn', { into })); }
    }
  }

  /* ── Layer operations ── */

  function moveLayer(i, dir, focus = false) {
    const L = S.scene.layers;
    const j = i + dir;
    if (j < 0 || j >= L.length) return;
    [L[i], L[j]] = [L[j], L[i]];
    if (S.sel?.type === 'layer') {
      if (S.sel.i === i) S.sel.i = j;
      else if (S.sel.i === j) S.sel.i = i;
    }
    changed({ list: true });
    renderInspector();
    if (focus && !layerList.contains(document.activeElement)) layerList.querySelector(`li[data-i="${j}"] .item-main`)?.focus();
  }
  function moveLayerTo(from, to) {
    const L = S.scene.layers;
    const [layer] = L.splice(from, 1);
    L.splice(to, 0, layer);
    S.sel = { type: 'layer', i: to };
    changed({ list: true });
    renderInspector();
  }
  /** A new layer of effect `e` of the catalogue, in a style of it (the picker's). */
  function newLayer(e, style = DEFAULT_STYLE) {
    const layer = { name: layerNameAfter('', null, e, style), enabled: true, effect: pinMonitors(styledEffect(e, style), e), blend: 'normal', opacity: 1 };
    if (device && !group) layer.zones = null; else layer.devices = null;
    return layer;
  }
  /**
   * Adds a layer from the gallery (or `ready`, a layer made already). In a
   * device's stack `where` says on which side of the linked lighting: above goes
   * on top of the stack, below at its bottom.
   * @param {{ where?: 'above' | 'below', ready?: any }} [opts]
   */
  async function addLayer({ where = 'above', ready = null } = {}) {
    const effects = S.catalog?.effects || [];
    const more = stack ? extras() : [];
    let layer = ready ? clone(ready) : null;
    if (!layer) {
      const title = stack ? (where === 'below' ? tr('addBelowLinked') : tr('addAboveLinked'))
        : group ? tr('addTo', { name: GROUP_NAME[groupId] || tr('theGroup') }) : device ? tr('addToDevice') : tr('addALayer');
      const choice = await chooseEffect({ effects, title, extras: more });
      if (!choice || signal.aborted) return;
      if ('extra' in choice) {
        const extra = more.find((x) => x.id === choice.extra);
        if (!extra) return;
        layer = clone(extra.layer);
      } else {
        const e = effectInfo(choice.kind);
        if (!e) return;
        layer = newLayer(e, choice.style);
      }
    }
    const at = stack && where === 'below' ? 0 : S.scene.layers.length;
    S.scene.layers.splice(at, 0, layer);
    select('layer', at);
    changed({ list: true });
  }
  function duplicateLayer(i) {
    if (isLinked(S.scene.layers[i])) return;
    const copy = clone(S.scene.layers[i]);
    copy.name = tr('copyOf', { name: layerName(copy) });
    S.scene.layers.splice(i + 1, 0, copy);
    select('layer', i + 1);
    changed({ list: true });
  }
  function deleteLayer(i) {
    if (isLinked(S.scene.layers[i])) return;
    const [gone] = S.scene.layers.splice(i, 1);
    const n = S.scene.layers.length;
    S.sel = n ? { type: 'layer', i: clamp(i - 1, 0, n - 1) } : null;
    changed({ list: true });
    renderInspector();
    undoToast(tr('deletedLayer', { name: gone.name || '' }).trim(), (scene) => ({ type: 'layer', i: putBack(scene.layers, i, gone) }));
  }

  /* ── Copy and paste ── */

  const layerName = (layer) => { const info = effectInfo(layer.effect?.type); return shownName(layer.name, info) || info?.name || tr('aLayer'); };
  /** What copied layers are called in the menu: the layer's name, or how many. */
  const clipName = (clip) => (clip.layers.length === 1 ? layerName(clip.layers[0]) : tr('layersN', { n: clip.layers.length }));
  const selLayer = () => (S.sel?.type === 'layer' ? S.sel.i : null);

  /**
   * Copies layer `i`: held in this browser for pasting, and on the system
   * clipboard where the browser allows it (`e`: the copy event of Ctrl+C, which
   * may always set it).
   * @param {number} i
   * @param {ClipboardEvent | null} [e]
   */
  function copyLayer(i, e = null) {
    const layer = S.scene?.layers[i];
    if (!layer || isLinked(layer)) return;
    const text = layerClipText([layer], place);
    holdClip(text);
    if (e?.clipboardData) {
      e.clipboardData.setData('text/plain', text);
      e.preventDefault();
    } else navigator.clipboard?.writeText(text).catch(() => { /* held here all the same */ });
    toast(tr('copiedLayer', { name: layerName(layer) }), { kind: 'ok', timeout: 2400 });
  }

  /**
   * Pastes copied layers above layer `i` (on top when null): `clip` from the
   * system clipboard (Ctrl+V), else what this browser holds. They are made fit
   * for this editor (see layersFor), and the Undo takes them out again.
   * @param {number | null} i
   * @param {import('../lib/layers.js').LayerClip | null} [clip]
   */
  function pasteLayers(i, clip = heldClip()) {
    if (!S.scene) return;
    if (!clip) { toast(tr('nothingToPaste')); return; }
    const unknown = S.catalog ? clip.layers.map((l) => l.effect.type).find((type) => !effectInfo(type)) : null;
    if (unknown) { toast(tr('cantPaste', { unknown }), { kind: 'warn' }); return; }
    const layers = layersFor(clip.layers, clip.from, place);
    const L = S.scene.layers;
    const at = i == null ? L.length : clamp(i + 1, 0, L.length);
    L.splice(at, 0, ...layers);
    select('layer', at + layers.length - 1, true);
    changed({ list: true });
    undoToast(layers.length === 1 ? tr('pastedLayer', { name: layerName(layers[0]) }) : tr('pastedN', { n: layers.length }), (scene) => {
      const was = takeOut(scene.layers, layers);
      if (was < 0) return false;
      const n = scene.layers.length;
      return n ? { type: 'layer', i: clamp(was - 1, 0, n - 1) } : null;
    }, 'ok');
  }

  /** The layer whose row holds the keyboard focus, or null. */
  function focusedLayer() {
    const li = document.activeElement?.closest('li[data-i]');
    return li instanceof HTMLElement && layerList.contains(li) ? Number(li.dataset.i) : null;
  }
  /** Whether the keyboard is on the layers, outside anything that takes typing. */
  const onLayers = () => !!document.activeElement && layersPanel.contains(document.activeElement) && !takesText(document.activeElement);
  // Ctrl+C on a layer copies it, Ctrl+V pastes above the layer the focus is on. The
  // browser's copy and paste events reach the system clipboard without asking for
  // permission; they go to the page (not to the focused button), and only fire
  // without a text selection when their "before" event is cancelled.
  document.addEventListener('beforecopy', (e) => { if (onLayers() && focusedLayer() != null) e.preventDefault(); }, { signal });
  document.addEventListener('beforepaste', (e) => { if (onLayers()) e.preventDefault(); }, { signal });
  document.addEventListener('copy', (e) => {
    const i = onLayers() ? focusedLayer() : null;
    if (i != null) copyLayer(i, e);
  }, { signal });
  document.addEventListener('paste', (e) => {
    if (!onLayers()) return;
    e.preventDefault();
    pasteLayers(focusedLayer() ?? selLayer(), parseLayerClip(e.clipboardData?.getData('text/plain')) || heldClip());
  }, { signal });

  /* ── Reaction operations ── */

  /**
   * The events a reaction can play on, in words and in groups (the event
   * picker): the games' and adapters' events, the signal events (and a new one,
   * on a reading crossing a value), and patterns, events seen lately and a name
   * of one's own.
   */
  function eventGroups() {
    const ctx = eventContext();
    const groups = [];
    const seen = new Set();
    const item = (value, extra = {}) => ({ value, label: eventWords(value, ctx).text, ...extra });
    for (const src of ctx.sources) {
      const items = (src.events || []).map((ev) => {
        const value = String(ev.name).includes('.') ? ev.name : `${src.id}.${ev.name}`;
        seen.add(value);
        return item(value, { detail: typeof ev.state === 'string' && ev.state ? tr('canStay', { value }) : value });
      });
      if (items.length) groups.push({ key: `game:${src.id}`, label: src.name, items: [...items, { value: `${src.id}.*`, label: tr('anyEventOf', { name: src.name }), detail: `${src.id}.*` }] });
    }
    const sensors = (signalEvents?.supported ? signalEvents.rules : []).filter((r) => r.event).map((r) => { seen.add(r.event); return item(r.event, { detail: tr('everyProfileStay') }); });
    if (signalEvents?.supported) sensors.push({ value: '__new_rule', label: tr('newRule'), detail: tr('newRuleExample'), icon: 'plus' });
    if (sensors.length) groups.push({ key: 'sensors', label: tr('sensors'), items: sensors });
    if (signalEvents?.supported) {
      const music = Object.entries(READY_EVENTS).filter(([, r]) => !seen.has(r.event)).map(([value, r]) => ({ value, label: ruleWords(r), detail: tr('threeASecond'), icon: 'music', ready: true }));
      if (music.length) groups.push({ key: 'music', label: tr('music'), items: music });
    }
    const other = [{ value: '*', label: tr('anyEvent'), detail: tr('anyEventText') }];
    for (const r of S.scene.reactions || []) if (r.event && !seen.has(r.event) && r.event !== '*') { seen.add(r.event); other.push(item(r.event, { detail: tr('usedInThisProfile') })); }
    for (const e of store.events) { const n = e.event?.name; if (n && !seen.has(n)) { seen.add(n); other.push(item(n, { detail: tr('seenLately') })); } }
    other.push({ value: '__name', label: tr('byName'), detail: tr('byNameText'), icon: 'edit' });
    groups.push({ key: 'other', label: tr('other'), items: other });
    return groups;
  }
  /** The signal event a ready-made pick of the event picker stands for, made if need be. @param {string} picked */
  function readyRule(picked) {
    return signalEvents?.addReady(READY_EVENTS[picked]) ?? null;
  }
  /** The events the "When" field's suggestions offer (its details: any name). */
  function knownEvents() {
    return eventGroups().flatMap((g) => g.items.filter((it) => !it.value.startsWith('__')).map((it) => ({ value: it.value, label: it.label, group: g.label })));
  }
  /**
   * A new reaction: to `event`, or (from the button) to an event picked in
   * words. A new signal event is made for "A reading crosses a value…". `only`
   * limits the picker to one group's events (a game's view: that game's), and
   * `anchor` is the button it opens from.
   */
  async function addReaction(event = null, { only = null, anchor = addReactionBtn } = {}) {
    let name = event;
    let named = false;
    if (name == null) {
      const all = eventGroups();
      const mine = only ? all.filter((g) => g.key === only) : all;
      const picked = await openEventPicker(anchor, { groups: mine.length ? mine : all, title: tr('whenThis') });
      if (!picked || signal.aborted) return;
      if (picked === '__new_rule' || READY_EVENTS[picked]) {
        const rule = READY_EVENTS[picked] ? readyRule(picked) : signalEvents?.addQuiet();
        if (!rule) return;
        name = rule.event;
      } else if (picked === '__name') { name = ''; named = true; } else name = picked;
    }
    const kinds = S.catalog?.reactions || [];
    const first = kinds.find((k) => k.kind === 'flash') || kinds[0];
    const r = { enabled: true, event: name, effect: clone(first?.example) || { type: 'flash', color: '#ffffff', duration_ms: 450 }, devices: null, scale_by_value: false };
    S.scene.reactions.push(r);
    select('reaction', S.scene.reactions.length - 1);
    changed({ list: true });
    if (named) insp.querySelector('details.ev-details')?.setAttribute('open', '');
    if (named) /** @type {HTMLInputElement | null} */ (insp.querySelector('.ev-name'))?.focus();
  }
  function deleteReaction(i) {
    const from = selGroup(reactionGroups().groups);
    const [gone] = S.scene.reactions.splice(i, 1);
    const n = S.scene.reactions.length;
    // Deleted inside a game (or a group of them): back to its view, while it is one.
    const back = from && reactionGroups().groups.find((g) => g.key === from.key && g.folded);
    S.sel = back ? { type: 'group', i: back.key }
      : n ? { type: 'reaction', i: clamp(i, 0, n - 1) } : (S.scene.layers.length ? { type: 'layer', i: S.scene.layers.length - 1 } : null);
    changed({ list: true });
    renderInspector();
    undoToast(gone.event ? tr('deletedReaction', { event: gone.event }) : tr('deletedReactionTo'), (scene) => (Array.isArray(scene.reactions) ? { type: 'reaction', i: putBack(scene.reactions, i, gone) } : false));
  }
  async function testReaction(r) {
    const name = testEventName(r.event);
    try {
      await saver.flush();
      await api.post('/api/events', { name, value: 1, text: tr('testFromTheWebsite') });
      toast(tr('sent', { name }), { kind: 'ok', timeout: 1800 });
    } catch (e) { reportError(e, tr('testFailed')); }
  }

  /* ── Inspector ── */

  function renderInspector() {
    S.live.clear();
    closePopups();
    fill(insp);
    // What wasn't saved shows in the inspector, or over the layers while that is closed.
    layerList.before(errorSlot);
    onSelect?.(S.sel ? { ...S.sel, layer: S.sel.type === 'layer' ? S.scene.layers[S.sel.i] : null } : null);
    if (!S.sel) {
      insp.append(h('div', { class: 'insp-body' }, openSelected === 'single' ? null : errorSlot, emptyState(tr('nothingSelected'), device ? tr('pickLayer') : tr('pickAny'))));
      return;
    }
    if (S.sel.type === 'layer') layerInspector(S.sel.i);
    else if (S.sel.type === 'threshold') thresholdInspector(S.sel.i);
    else if (S.sel.type === 'group') groupInspector(S.sel.i);
    else reactionInspector(S.sel.i);
  }

  function thresholdInspector(i) {
    const back = backBar();
    if (back) insp.append(back);
    const body = h('div', { class: 'insp-body' });
    if (!signalEvents?.inspector(body, i)) { S.sel = null; renderInspector(); return; }
    insp.append(body);
  }

  function inspHead(title, tools) {
    const t = h('h2', {}, title);
    insp.append(h('div', { class: 'panel-head' }, t, h('div', { class: 'tools' }, tools)));
    return t;
  }

  /**
   * The effect library for the layer's effect (its Choose effect): picking an
   * effect or a style changes it, as a step of its own to undo; picking the one
   * in use, Close and Escape change nothing. The focus comes back to Choose effect.
   */
  async function pickEffect(layer) {
    const c = await chooseEffect({ effects: S.catalog?.effects || [], current: layer.effect, tint: (effect) => shown({ ...layer, effect }) });
    if (signal.aborted || !S.scene) return;
    // Only for the layer the library was opened for, if it is still the one selected.
    const still = S.sel?.type === 'layer' && S.scene.layers[S.sel.i] === layer;
    if (c && 'kind' in c && still) changeEffect(layer, c.kind, c.style);
    if (!still) return;
    renderInspector();
    /** @type {HTMLElement | null} */ (insp.querySelector('.insp-effect'))?.focus();
  }

  /**
   * The layer's head: first its effect (its moving picture, its name and style,
   * and Choose effect, the way into the library), then the layer's name and
   * where it draws.
   */
  function layerHead(layer, info, i) {
    const name = h('h2', { class: 'insp-title' }, layerName(layer));
    const words = info ? effectWords(layer.effect, info) : humanize(layer.effect?.type || 'unknown');
    const change = headPicture = effectHead({ effect: shown(layer), words, onChoose: () => pickEffect(layer) });
    const sub = h('p', { class: 'insp-sub-line' }, i === 0 && S.scene.layers.length > 1 && !stack ? tr('theBaseLayer') : layerScope(layer));
    const head = h('div', { class: 'insp-head' }, change,
      h('div', { class: 'insp-name-row' }, h('div', { class: 'insp-names' }, name, sub),
        h('div', { class: 'tools' },
          iconBtn('dup', tr('duplicateLayer'), () => duplicateLayer(i)),
          iconBtn('trash', tr('deleteLayer'), () => deleteLayer(i), { class: 'danger' }))));
    insp.append(head);
    return name;
  }
  /** Where a layer draws, in words. */
  function layerScope(layer) {
    if (device && !group) return Array.isArray(layer.zones) ? tr('zones', { n: layer.zones.length }) : tr('theWholeDevice');
    if (!Array.isArray(layer.devices)) return group ? tr('allTheSticks') : tr('allDevices');
    return layer.devices.length === 1 ? deviceName(layer.devices[0]) : group ? tr('sticksN', { n: layer.devices.length }) : tr('devicesN', { n: layer.devices.length });
  }

  /** The linked lighting in a device's stack: how it mixes onto the layers below it. */
  function linkedInspector(layer) {
    inspHead(tr('linkedLighting'), []);
    const body = h('div', { class: 'insp-body' }, errorSlot);
    insp.append(body);
    const blends = Array.isArray(S.catalog?.blend_modes) && S.catalog.blend_modes.length ? S.catalog.blend_modes : DEFAULT_BLENDS;
    const below = markerAt();
    // One line: what it is; why it can't go, behind the "?".
    const why = /** @type {any} */ (document.createElement('cd-help'));
    why.label = tr('aboutLinked');
    why.text = tr('aboutLinkedText');
    append(body, [h('p', { class: 'help linked-what' }, h('span', {}, linkedText || tr('profileLighting')), why),
      h('div', { class: 'form' },
        formRow(tr('blend'), selectInput({ label: tr('blendLinked'), options: blends.map((b) => ({ value: b, label: blendWord(b) })), value: layer.blend || 'normal', onChange: (v) => { layer.blend = v; changed({ list: true }); renderInspector(); } }),
          tr('blendLinkedText')),
        formRow(tr('opacity'), fader({ value: num(layer.opacity, 1), percent: true, label: tr('opacityLinked'), onInput: (v) => { layer.opacity = round3(v); changed({ list: true }); } }).el)),
      below > 0 && (layer.blend || 'normal') === 'normal' && num(layer.opacity, 1) >= 1
        ? note(tr('covered'), 'info')
        : null,
      h('div', { class: 'inline' }, h('a', { class: 'btn sm', href: '#/lighting' }, icon('lighting'), h('span', {}, tr('editLinked'))))]);
  }

  function layerInspector(i) {
    const layer = S.scene.layers[i];
    if (!layer) { S.sel = null; renderInspector(); return; }
    if (isLinked(layer)) { linkedInspector(layer); return; }
    const info = effectInfo(layer.effect?.type);
    const title = layerHead(layer, info, i);
    const picture = headPicture;
    const body = h('div', { class: 'insp-body' }, errorSlot);
    insp.append(body);
    const blends = Array.isArray(S.catalog?.blend_modes) && S.catalog.blend_modes.length ? S.catalog.blend_modes : DEFAULT_BLENDS;
    const dev = deviceInfo();
    const section = (name, rows, { open = true, collapsible = false, summary = '' } = {}) => {
      const form = h('div', { class: 'form' });
      append(form, rows);
      if (collapsible) return h('details', { class: 'more insp-sec', open }, h('summary', {}, icon('chev'), h('span', { class: 'insp-sec-name' }, name), summary ? h('span', { class: 'insp-sec-sum' }, summary) : null), form);
      return h('section', { class: 'insp-sec' }, h('h3', { class: 'insp-sec-h' }, name), form);
    };
    const syncNote = syncCard(layer);
    if (syncNote) body.append(syncNote);
    if (info) {
      const params = Array.isArray(info.params) ? info.params : [];
      const colourParams = params.filter((p) => ['color', 'colors', 'palette'].includes(p.kind));
      const motion = params.filter((p) => !colourParams.includes(p) && !p.advanced && (p.show === 'speed' || p.show === 'direction' || p.key === 'bounce'));
      const advanced = params.filter((p) => !colourParams.includes(p) && p.advanced);
      const otherParams = params.filter((p) => !colourParams.includes(p) && !motion.includes(p) && !advanced.includes(p));
      // Rows that only count with some choices of the others show and hide as those change.
      const deps = [];
      const syncDeps = () => {
        const e = { ...info.example, ...layer.effect };
        for (const d of deps) for (const el of d.els) el.hidden = !d.when(e);
        picture?.show(shown(layer));
      };
      // The setting the accent colour stands in for gives way to it.
      const accented = accentKey(layer.effect);
      const row = (p) => {
        const els = paramRow(p, layer.effect, info.example, syncDeps, deps);
        const si = p.shown_if;
        const when = SHOWN_WHEN[layer.effect?.type]?.[p.key]
          || (si && typeof si.key === 'string' && Array.isArray(si.values) ? (e) => si.values.includes(e[si.key]) : null);
        if (p.key === accented) deps.push({ els: [els].flat(), when: (e) => !layer.accent && (!when || when(e)) });
        else if (when) deps.push({ els: [els].flat(), when });
        // A gauge filled across a device's LEDs that lie in a row has one step: it shows the colour at the value.
        if (device && layer.effect?.type === 'gauge' && p.key === 'direction') {
          const one = h('p', { class: 'help full' }, tr('oneStep'));
          deps.push({ els: [one], when: (e) => (e.mode ?? 'fill') === 'fill' && oneGaugeStep(store.layout, deviceId, e.direction) });
          return [...[els].flat(), one];
        }
        return els;
      };
      if (colourParams.length) body.append(section(tr('colours'), [...(accented ? [colourSwitch(layer, 'accent', syncDeps), colourSwitch(layer, 'album', syncDeps)] : []), ...colourParams.map(row)]));
      if (motion.length) body.append(section(tr('motion'), motion.map(row)));
      // An audio pulse without its flash limit warns as a strobe does.
      const flashWarn = h('div', { class: 'full' }, note(tr('strobeWarning'), 'warn'));
      deps.push({ els: [flashWarn], when: layerFlashesTooFast });
      if (otherParams.length) body.append(section(tr('settings'), [...otherParams.map(row), flashWarn]));
      if (advanced.length) body.append(section(tr('moreSettings'), advanced.map(row), { collapsible: true, open: false }));
      if (!params.length) body.append(h('p', { class: 'help' }, tr('nothingToSet')));
      syncDeps();
    } else {
      body.append(section(tr('settings'), [h('div', { class: 'full stack' },
        note(tr('unknownEffect', { type: layer.effect?.type }), 'warn'),
        jsonEditor(layer.effect, (v) => { if (isObj(v)) { layer.effect = v; changed({ list: true }); } }, tr('effect')))]));
    }
    const refreshHead = () => { const sub = insp.querySelector('.insp-sub-line'); if (sub) sub.textContent = layerScope(layer); };
    body.append(group
      ? section(tr('appliesTo'), [formRow(tr('sticks'), deviceFilter({ value: layer.devices ?? null, devices: groupMembers(), label: tr('sticks'), allLabel: tr('all'), someLabel: tr('onlySome'), onChange: (v) => { layer.devices = v; changed({ list: true }); refreshHead(); } }), tr('stickHelp'))])
      : device
      ? section(tr('appliesTo'), [
        (dev?.zones || []).length > 1 || Array.isArray(layer.zones) ? formRow(tr('zones2'), zoneFilter({ value: layer.zones ?? null, zones: dev?.zones || [], onChange: (v) => { layer.zones = v; changed({ list: true }); refreshHead(); } }), tr('zonesHelp')) : null,
        ...(() => {
          const leds = ledFilter({ value: layer.leds ?? null, device: dev, onChange: (v) => { if (v) layer.leds = v; else delete layer.leds; changed({ list: true }); } });
          return [formRow('LEDs', leds.control, tr('ledsHelp')), h('div', { class: 'full' }, leds.body)];
        })(),
      ].filter(Boolean))
      : section(tr('appliesTo'), [formRow(tr('devices'), deviceFilter({ value: layer.devices, devices: lightingDevices(), onChange: (v) => { layer.devices = v; changed({ list: true }); refreshHead(); onSelect?.({ ...S.sel, layer }); } }),
        (store.devices || []).some((d) => d.linked === false) ? tr('devicesHelp') : null)]));
    const mixSum = [blendWord(layer.blend || 'normal'), typeof layer.opacity === 'number' ? `${Math.round(layer.opacity * 100)} %` : isObj(layer.opacity) ? tr('fromAReading') : '100 %'].join(', ');
    body.append(section(tr('nameAndMixing'), [
      formRow(tr('name'), textInput({ value: shownName(layer.name, info), live: true, placeholder: info?.name || tr('layerName'), label: tr('layerName'), onChange: (v) => { layer.name = v; title.textContent = layerName(layer); changed({ list: true }); } })),
      formRow(tr('blend'), selectInput({ label: tr('blend'), options: blends.map((b) => ({ value: b, label: blendWord(b) })), value: layer.blend || 'normal', onChange: (v) => { layer.blend = v; changed({ list: true }); } }), tr('blendHelp')),
      formRow(tr('opacity'), bindableEditor({ key: 'opacity', label: tr('opacity'), min: 0, max: 1, percent: true }, () => layer.opacity ?? 1, (v) => { layer.opacity = v; changed({ list: true }); })),
    ], { collapsible: true, summary: mixSum, open: layer.blend && layer.blend !== 'normal' || (typeof layer.opacity === 'number' && layer.opacity < 1) || isObj(layer.opacity) }));
  }

  /** Accent colour or Album cover, first among a layer's colours: on, the effect takes those in their place. @param {any} layer @param {'accent' | 'album'} key @param {() => void} onSet */
  function colourSwitch(layer, key, onSet) {
    const sw = /** @type {any} */ (h('cd-switch', { class: 'full', label: libraryText(key), help: libraryText(`${key}Help`), dataset: { role: key } }));
    sw.checked = layer[key] === true;
    sw.addEventListener('change', () => {
      if (sw.checked) layer[key] = true; else delete layer[key];
      changed({ list: true });
      onSet();
    });
    return sw;
  }

  /**
   * Sound and screen in one place: for an Audio or a Screen ambience layer,
   * what it follows now and where its settings are (the Audio page, Settings ›
   * This PC).
   */
  function syncCard(layer) {
    const type = layer.effect?.type;
    if (type === 'audio') {
      return h('section', { class: 'insp-sync', 'data-part': 'sync' }, h('div', { class: 'insp-sync-head' }, icon('music'), h('b', {}, tr('withSound')),
        h('a', { class: 'btn sm ghost', href: '#/audio/lighting' }, tr('audioPage'))), soundStatus(() => layer.effect));
    }
    if (type === 'screen_ambience') {
      const state = h('div', { class: 'stack' });
      const show = () => fill(state, isObj(S.screens?.capture) ? captureLine(S.screens.capture, layer) : h('p', { class: 'help' }, tr('lookingScreens')));
      show();
      ensureScreens().then(() => { if (state.isConnected) show(); });
      return h('section', { class: 'insp-sync', 'data-part': 'sync' }, h('div', { class: 'insp-sync-head' }, icon('image'), h('b', {}, tr('withScreen')),
        h('a', { class: 'btn sm ghost', href: '#/settings/pc/capture' }, tr('screenSettings'))), state);
    }
    return null;
  }

  /**
   * Changes the layer's effect to `kind` in `style` (lib/effect-words.js,
   * pickedEffect): nothing when it has that effect and style already.
   */
  function changeEffect(layer, kind, style = DEFAULT_STYLE) {
    const info = effectInfo(kind);
    if (!info) return false;
    const oldInfo = effectInfo(layer.effect?.type);
    const next = pickedEffect(layer.effect || {}, oldInfo, info, style);
    if (!next) return false;
    pinMonitors(next, info);
    layer.name = layerNameAfter(layer.name, oldInfo, info, style);
    layer.effect = next;
    // A step of its own to undo: not merged with an edit just before or after it.
    hist.cut();
    changed({ list: true });
    hist.cut();
    return true;
  }

  /**
   * A setting's row. onSet() runs after each change, and `deps` gets the parts that
   * only count with some choices of the others ({els, when(effect)}).
   */
  function paramRow(p, target, example, onSet = null, deps = null) {
    const get = () => (target[p.key] !== undefined ? target[p.key] : clone(example?.[p.key]));
    const set = (v) => { target[p.key] = v; changed({ list: ['color', 'colors', 'palette'].includes(p.kind) }); onSet?.(); };
    if (p.kind === 'led_order') return ledOrderRow(p, target, get, set, deps);
    if (p.kind === 'monitor') return formRow(here(p.label || humanize(p.key)), monitorEditor(target, p.key, () => changed()), p.help ? here(p.help) : null);
    if (p.kind === 'edge_map' && ownMonitorSetup()) return ownSetupMapRow(p, target);
    if (p.kind === 'audio_source') return formRow(p.label || tr('soundFrom'), audioSourceEditor(target, p.key, () => changed()), p.help || null);
    const label = here(p.label || humanize(p.key));
    if (p.kind === 'bool') {
      const sw = /** @type {any} */ (h('cd-switch', { class: 'full', label, help: p.help ? here(p.help) : '' }));
      sw.checked = !!get();
      sw.addEventListener('change', () => set(sw.checked));
      return sw;
    }
    const rows = twoLineRow(formRow(label, paramEditor(p, get, set)), label, p.help ? here(p.help) : null);
    if (p.show) rows[0].dataset.show = p.show;
    return rows;
  }

  /**
   * A setting in two lines: its name, with "?" for its help and its value in
   * words at the end ("One wave", "Calm"), then the control. The words are the
   * control's own (a marked fader's, a speed's), copied up as they change, so a
   * control made again (a value bound to a reading and back) keeps them.
   * @param {HTMLElement[]} rows @param {string} label @param {string | null} help
   */
  function twoLineRow(rows, label, help) {
    const [lab, ctl] = rows;
    lab.classList.add('lab-two');
    if (help) lab.append(h('cd-help', { label: tr('aboutThe', { label: language() === 'en' && /^[A-Z][a-z]/.test(label) ? label[0].toLowerCase() + label.slice(1) : label }), text: help }));
    const word = h('span', { class: 'lab-word', 'aria-hidden': 'true' });
    const copy = () => { word.textContent = ctl.querySelector('.fader-words, .pc-word')?.textContent || ''; };
    new MutationObserver(copy).observe(ctl, { subtree: true, childList: true, characterData: true });
    copy();
    lab.append(word);
    return rows;
  }

  /** The device's own lighting, on a device with a monitor setup of its own (an LS100): its LEDs' places on the monitor come from there. */
  function ownMonitorSetup() {
    if (mode !== 'device' || !deviceId) return false;
    return (store.devices || []).some((x) => x.id === deviceId && x.setup === 'monitor_backlight');
  }

  /**
   * The LED map of a screen ambience layer on such a device: no second monitor
   * setup to fill in. The map is taken from the device's own setup (LED layout
   * tab), again each time the layer is shown, so it follows changes made there.
   */
  function ownSetupMapRow(p, target) {
    const note = h('p', { class: 'help' }, tr('fromSetup'),
      h('a', { href: `#/devices/${enc(deviceId)}/layout` }, tr('changeInLayout')));
    api.get(`/api/devices/${enc(deviceId)}/edge_map`).then((r) => {
      const list = (Array.isArray(r) ? r : Array.isArray(r?.map) ? r.map : []).filter(isObj).map((x) => ({ ...x, device: x.device || deviceId }));
      if (!list.length) { note.textContent = tr('noStripsYet'); return; }
      if (JSON.stringify(target[p.key] || []) === JSON.stringify(list)) return;
      target[p.key] = list;
      changed();
    }).catch(() => {});
    return formRow(p.label || tr('ledMap'), note);
  }

  /** A gauge's fill order: picked on the device's own LEDs (only a device's own effects have one device). */
  function ledOrderRow(p, target, get, set, deps) {
    const label = p.label || tr('fillOrder');
    const dev = group ? null : deviceInfo();
    if (!dev) {
      // On a device's own lighting: its LEDs to click in order.
      const devs = lightingDevices();
      const hint = h('p', { class: 'help' }, tr('orderOwn'),
        devs.length ? h('span', {}, ' ', h('a', { href: `#/devices/${encodeURIComponent((Array.isArray(S.scene?.layers?.[S.sel?.i]?.devices) && S.scene.layers[S.sel.i].devices[0]) || devs[0].id)}/lighting` }, tr('openThat'))) : null);
      const row = formRow(label, hint);
      deps?.push({ els: row, when: (e) => e.direction === 'custom' });
      return row;
    }
    const picker = ledFilter({ value: get() ?? [], device: dev, ordered: true, onChange: (v) => set(v) });
    const help = h('span', { class: 'help' }, p.help ? here(p.help) : '');
    const hint = h('p', { class: 'help' }, tr('orderUsed'));
    // The order counts with the Custom direction only; the hint says so until it is chosen.
    deps?.push({ els: [hint], when: (e) => e.direction !== 'custom' });
    deps?.push({ els: [help], when: (e) => e.direction === 'custom' });
    return h('div', { class: 'full stack' }, formRow(label, h('div', { class: 'stack' }, hint, help)), picker.body);
  }

  /** In a device's own effects, "the canvas" is the device itself (a group's: its devices). */
  function here(text) {
    if (!device || typeof text !== 'string') return text;
    if (language() !== 'en') return text;
    const it = group ? 'all the sticks' : 'this device'; // i18n-ignore
    return text.replace(/(every device on )?the canvas/gi, it).replace(/across canvas/gi, `across ${it}`);
  }

  function reactionInspector(i) {
    const r = S.scene.reactions[i];
    if (!r) { S.sel = null; renderInspector(); return; }
    if (!isObj(r.effect)) r.effect = { type: 'flash', color: '#ffffff' };
    const kinds = S.catalog?.reactions || [];
    const ctx = eventContext();
    const back = backBar();
    if (back) insp.append(back);
    const title = inspHead(eventWords(r.event, ctx).text, [
      btn(tr('test'), () => testReaction(r), { sm: true, icon: 'bolt', title: tr('testTitle') }),
      iconBtn('dup', tr('duplicateReaction'), () => {
        S.scene.reactions.splice(i + 1, 0, clone(r));
        select('reaction', i + 1);
        changed({ list: true });
      }),
      iconBtn('trash', tr('deleteReaction'), () => deleteReaction(i), { class: 'danger' }),
    ]);
    const body = h('div', { class: 'insp-body' }, errorSlot);
    insp.append(body);
    const evInput = h('input', { type: 'text', class: 'ev-name', value: r.event || '', placeholder: tr('eventExample'), 'aria-label': tr('eventName') });
    const sayEvent = () => { const w = eventWords(r.event, eventContext()).text; title.textContent = w; whenBtnText.textContent = w; };
    combobox(evInput, knownEvents, { onPick: (it) => { r.event = it.value; sayEvent(); changed({ list: true }); } });
    evInput.addEventListener('input', () => { r.event = evInput.value.trim(); sayEvent(); changed({ list: true }); });
    // What happens, in words; the button picks another event, the details show its name.
    const whenBtnText = h('span', { class: 'when-pick-text' }, eventWords(r.event, ctx).text);
    const whenBtn = h('button', { type: 'button', class: 'btn when-pick', 'aria-haspopup': 'listbox', 'aria-expanded': 'false' }, whenBtnText, icon('down'));
    whenBtn.addEventListener('click', async () => {
      const picked = await openEventPicker(whenBtn, { groups: eventGroups(), title: tr('whenThis') });
      if (!picked || signal.aborted) return;
      if (picked === '__name') { evDetails.open = true; evInput.focus(); return; }
      if (picked === '__new_rule' || READY_EVENTS[picked]) {
        const rule = READY_EVENTS[picked] ? readyRule(picked) : signalEvents?.addQuiet();
        if (!rule) return;
        r.event = rule.event;
      } else r.event = picked;
      evInput.value = r.event;
      changed({ list: true });
      renderInspector();
    });
    const evDetails = /** @type {HTMLDetailsElement} */ (h('details', { class: 'ev-details' }, h('summary', {}, tr('itsName')), h('div', { class: 'stack' }, evInput,
      h('p', { class: 'help' }, tr('itsNameHelp')))));
    const kindCtl = kinds.length ? segmented({
      label: tr('animation'), value: r.effect.type,
      options: kinds.map((k) => ({ value: k.kind, label: k.name, title: k.description })),
      onChange: (kind) => {
        // An animation starts as the look it had (lib/animations.js).
        if (kind === 'animation') { r.effect = animationEffect(animationOf(r)); changed({ list: true }); renderInspector(); return; }
        const info = reactionInfo(kind);
        const color = r.effect.color;
        r.effect = clone(info?.example) || { type: kind };
        r.effect.type = kind;
        if (color && 'color' in r.effect) r.effect.color = color;
        changed({ list: true });
        renderInspector();
      },
    }) : h('span', { class: 'help' }, humanize(r.effect.type));
    const kindInfo = reactionInfo(r.effect.type);
    const form = h('div', { class: 'form' });
    // A signal event of that name says when it fires.
    const fired = signalEvents?.find(r.event);
    append(form, [
      formRow(tr('when'), h('div', { class: 'stack' }, whenBtn,
        fired ? h('p', { class: 'help' }, tr('sameEverywhere'), h('button', { type: 'button', class: 'link', onclick: () => select('threshold', fired.i) }, tr('changeTheValue'))) : null,
        evDetails)),
      formRow(tr('animation'), kindCtl, kindInfo?.description),
    ]);
    body.append(form);
    if (isAnimation(r.effect)) { body.append(animationPart(r)); return; }
    body.append(h('div', { class: 'insp-sub' }, h('h3', {}, `${kindInfo?.name || humanize(r.effect.type)}, ${colourName(r.effect.color || '') || tr('itsSettings')}`)));
    const pf = h('div', { class: 'form' });
    let params;
    if (Array.isArray(kindInfo?.params) && kindInfo.params.length) params = kindInfo.params;
    else {
      const example = kindInfo?.example || {};
      const keys = [...new Set([...Object.keys(example), ...Object.keys(r.effect)])].filter((k) => k !== 'type');
      params = keys.map((k) => inferParam(k, r.effect[k] ?? example[k]));
    }
    // Flashing everything more than 3 times a second can set off seizures (WCAG 2.3.1):
    // a strobe, fast pulses, a short flash held while a state lasts.
    const strobeWarn = h('div', { class: 'full' }, note(tr('strobeWarning'), 'warn'));
    const syncStrobe = () => { strobeWarn.hidden = !flashesTooFast(r); };
    syncFlashWarning = syncStrobe;
    for (const p of params) append(pf, [paramRow(p, r.effect, kindInfo?.example, syncStrobe)]);
    syncStrobe();
    append(pf, [
      strobeWarn,
      formRow(tr('devices'), deviceFilter({ value: r.devices, devices: store.devices || [], onChange: (v) => { r.devices = v; changed(); } }),
        (store.devices || []).some((d) => d.reactions === false) ? tr('skippedDevices') : undefined),
      formRow(tr('eventValue'), h('label', { class: 'switch-row' }, switchInput({ checked: !!r.scale_by_value, label: tr('scaleBy'), onChange: (v) => { r.scale_by_value = v; changed({ list: true }); } }), h('span', {}, tr('scaleByText')))),
      holdRow(r),
    ]);
    body.append(pf);
  }

  /**
   * An animation reaction: its look playing on the user's devices, and Edit, which opens
   * it in the animation editor (`#/games/<game>/event/<event>`); who sees it and how long
   * it lasts stay here.
   */
  function animationPart(r) {
    const preview = /** @type {any} */ (h('cd-anim-preview', { class: 'insp-anim' }));
    Object.assign(preview, { animation: animationOf(r.effect), playing: true, loop: true, label: eventWords(r.event, eventContext()).text });
    const game = String(r.event || '').split('.')[0];
    const edit = h('a', { class: 'btn', href: `#/games/${enc(game)}/event/${enc(r.event || '')}` }, icon('edit'), tr('editAnimation'));
    const pf = h('div', { class: 'form' });
    append(pf, [
      formRow(tr('devices'), deviceFilter({ value: r.devices, devices: store.devices || [], onChange: (v) => { r.devices = v; changed(); } })),
      holdRow(r),
    ]);
    return h('div', { class: 'stack' }, h('div', { class: 'anim-stage' }, preview), r.event && !String(r.event).includes('*') ? edit : null, pf);
  }

  /**
   * How long reaction `r` lasts. For an event with a state (too fast, a reading
   * past its value): "Stay on while it lasts", which holds for that state; any
   * other signal under "Another signal". For other events: while a signal of
   * one's own choosing is on.
   */
  function holdRow(r) {
    const state = stateOf(r.event);
    const how = tr('how');
    if (!state) {
      return formRow(tr('lasts'), holdEditor(r), tr('lastsHelp', { how }));
    }
    const held = typeof r.hold === 'string' ? r.hold : null;
    const other = held !== null && held !== state;
    const name = h('input', { type: 'text', class: 'hold-name', value: other ? held : '', placeholder: 'game.signal', 'aria-label': tr('anotherLabel'), spellcheck: 'false', autocomplete: 'off' });
    const setOther = (v) => {
      if (v) r.hold = v; else if (r.hold !== state) delete r.hold;
      sw.checked = r.hold === state;
      changed({ list: true });
    };
    combobox(name, signalItems, { onPick: (it) => { name.value = it.value; setOther(it.value); } });
    name.addEventListener('input', () => setOther(name.value.trim()));
    const sw = switchInput({
      checked: held === state, label: tr('stayOn'),
      onChange: (on) => {
        if (on) { r.hold = state; name.value = ''; } else if (r.hold === state) delete r.hold;
        changed({ list: true });
      },
    });
    const details = h('details', { class: 'hold-other', open: other },
      h('summary', {}, tr('anotherSignal')),
      h('div', { class: 'stack' }, name, h('p', { class: 'help' }, tr('anotherHelp'))));
    return formRow(tr('lasts'), h('div', { class: 'stack' },
      setProps(h('label', { class: 'switch-row' }, sw, h('span', {}, tr('stayOn'))), { dataset: { role: 'hold-state' } }),
      details), tr('stateHelp', { how }));
  }

  /** Whether reaction `r` lasts while a signal is on (`hold`), and which signal. */
  function holdEditor(r) {
    const name = h('input', { type: 'text', class: 'hold-name', value: r.hold || '', placeholder: 'wt.overspeed', 'aria-label': tr('holdSignal'), spellcheck: 'false', autocomplete: 'off' });
    combobox(name, signalItems, { onPick: (it) => { r.hold = it.value; changed({ list: true }); } });
    name.addEventListener('input', () => { r.hold = name.value.trim(); changed({ list: true }); });
    const box = h('div', { hidden: typeof r.hold !== 'string' }, name);
    const sw = switchInput({
      checked: typeof r.hold === 'string', label: tr('lastsSignal'),
      onChange: (on) => {
        if (on) {
          // A game's state is usually a signal of the event's own name (wt.overspeed).
          r.hold = r.hold || (r.event && !r.event.includes('*') ? r.event : '');
          name.value = r.hold;
        } else delete r.hold;
        box.hidden = !on;
        changed({ list: true });
        if (on && !r.hold) name.focus();
      },
    });
    return h('div', { class: 'stack' }, h('label', { class: 'switch-row' }, sw, h('span', {}, tr('whileSignal'))), box);
  }

  /* ── Parameter editors ── */

  function paramEditor(p, get, set) {
    const label = p.label || humanize(p.key);
    switch (p.kind) {
      case 'color': return colorField(get(), set, { label });
      case 'colors': return colorsEditor(get(), set, p);
      case 'number': {
        const v = get();
        const words = wordControl(p, num(v, num(p.min)), (x) => set(p.int ? Math.round(x) : x), label);
        if (words) return words;
        if (typeof p.min === 'number' && typeof p.max === 'number') {
          return fader({ value: num(v, p.min), min: p.min, max: p.max, step: p.step ?? (p.int ? 1 : undefined), unit: p.unit || '', label, onInput: (x) => set(p.int ? Math.round(x) : x) }).el;
        }
        return numberInput({ value: v, step: p.step || 'any', label, onChange: set });
      }
      case 'bindable': return bindableEditor(p, get, set);
      case 'palette': return paletteEditor(get(), set, Array.isArray(S.catalog?.palettes) ? S.catalog.palettes : Object.keys(PRESET_STOPS));
      case 'choice': {
        const opts = (p.options || []).map((o) => ({ value: o, label: optionLabel(p, o) }));
        if (opts.length && opts.length <= 4 && opts.every((o) => o.label.length <= 14)) return segmented({ options: opts, value: get(), label, onChange: set });
        return selectInput({ options: opts, value: get(), label, onChange: set });
      }
      case 'bool': return h('label', { class: 'switch-row' }, switchInput({ checked: !!get(), label, onChange: set }), h('span', {}, label));
      case 'edge_map': return edgeMapEditor(get(), set);
      case 'origin': return originEditor(get(), set);
      case 'string': case 'text': return textInput({ value: get() ?? '', label, onChange: set });
      default: return jsonEditor(get(), set, label);
    }
  }

  function colorsEditor(value, set, p) {
    const list = (Array.isArray(value) ? value : []).map((c) => normHex(c) || '#ffffff');
    const wrap = h('div', { class: 'colors' });
    const randomOk = /random|empty/i.test(`${p.en ?? p.label}`);
    const render = (focusAdd = false) => {
      fill(wrap);
      list.forEach((c, i) => wrap.append(h('span', { class: 'color-item' },
        colorField(c, (v) => { list[i] = v; set([...list]); }, { label: tr('colourN', { i: i + 1 }), compact: true }),
        iconBtn('x', tr('removeColour', { i: i + 1 }), () => { list.splice(i, 1); set([...list]); render(true); }))));
      const add = btn(tr('addColour'), () => { list.push(list.at(-1) || '#ffffff'); set([...list]); render(true); }, { sm: true, icon: 'plus' });
      wrap.append(add);
      if (!list.length) wrap.append(h('span', { class: 'help' }, randomOk ? tr('noneRandom') : tr('addAtLeastOneColour')));
      if (focusAdd) add.focus();
    };
    render();
    return wrap;
  }

  const signalItems = () => {
    asked = performance.now();
    if (asked - read > 1000) readSignals?.now();
    return signalOptions(S.signals, S.games);
  };

  /** A number, or (⚡) bound to a signal: see editors/binding.js. */
  const bindableEditor = (p, get, set) => bindingEditor(p, get, set, {
    signals: () => S.signals, items: signalItems, live: S.live,
    constant: p.show || (Array.isArray(p.marks) && p.marks.length) ? (value, onInput) => wordControl(p, value, onInput, p.label || humanize(p.key)) : null,
  });

  function paletteEditor(value, set, presets) {
    let preset = typeof value === 'string' ? value : null;
    let stops = Array.isArray(value) ? value.filter(isObj).map((s) => ({ pos: clamp(num(Number(s.pos)), 0, 1), color: normHex(s.color) || '#000000' })) : null;
    let mode = stops ? 'custom' : 'preset';
    const content = h('div', { class: 'stack' });
    const emitValue = () => set(mode === 'preset' ? preset : stops.map((s) => ({ pos: round3(s.pos), color: s.color })));
    const stopsOf = (list) => list.map((c, k) => ({ pos: list.length > 1 ? round3(k / (list.length - 1)) : 0, color: c }));
    const sameStops = (a, b) => Array.isArray(a) && Array.isArray(b) && a.length === b.length && a.every((x, k) => Math.abs(x.pos - b[k].pos) < 0.002 && normHex(x.color) === normHex(b[k].color));
    /** The palettes made of stops the list offers besides the presets: the theme's colours and your own. */
    function stopPalettes() {
      /** @type {{ name: string, note: string, stops: { pos: number, color: string }[] }[]} */
      const out = [];
      const theme = library?.themeColours?.() || null;
      if (theme?.length >= 2) out.push({ name: tr('theme'), note: tr('fromTheTheme'), stops: stopsOf(theme) });
      for (const o of library?.palettes?.() || []) {
        const os = (Array.isArray(o.stops) ? o.stops : []).filter(isObj).map((x) => ({ pos: clamp(num(Number(x.pos)), 0, 1), color: normHex(x.color) || '#000000' }));
        if (os.length >= 2) out.push({ name: o.name, note: tr('yours'), stops: os });
      }
      return out;
    }
    // One picker: a chip with the palette opens the list of every palette (calm
    // presets first, then the theme's colours and your own) and Custom.
    const chipBar = h('span', { class: 'pal-swatch' });
    const chipName = h('span', { class: 'pal-name' });
    const chip = h('button', { type: 'button', class: 'pal-chip', 'aria-haspopup': 'listbox', 'aria-expanded': 'false' }, chipBar, chipName, icon('down'));
    const syncChip = () => {
      chipBar.style.background = mode === 'preset' ? gradientCss(paletteStops(preset)) : gradientCss(stops.map((x) => [x.pos, x.color]));
      chipName.textContent = mode === 'preset' ? effectText(humanize(preset || 'palette')) : stopPalettes().find((x) => sameStops(stops, x.stops))?.name || tr('custom');
    };
    chip.addEventListener('click', () => {
      const names = orderPalettes(presets);
      if (preset && !names.includes(preset)) names.push(preset);
      const list = h('div', { class: 'pal-list', role: 'listbox', 'aria-label': tr('palettes') });
      const mine = stopPalettes();
      const custom = mode === 'custom' && !mine.some((x) => sameStops(stops, x.stops));
      const done = () => {
        emitValue();
        syncChip();
        render();
        pop?.close();
        chip.focus();
      };
      const pick = (v) => {
        if (v === '__custom') {
          mode = 'custom';
          if (!stops) stops = (paletteStops(preset) || [[0, '#000000'], [1, '#ffffff']]).map(([pos, color]) => ({ pos, color }));
        } else { mode = 'preset'; preset = v; }
        done();
      };
      for (const name of names) {
        list.append(h('button', { type: 'button', role: 'option', class: 'pal-opt', 'aria-selected': String(mode === 'preset' && name === preset), onclick: () => pick(name) },
          h('span', { class: 'pal-swatch', style: { background: gradientCss(paletteStops(name)) } }), h('span', {}, effectText(humanize(name)))));
      }
      for (const x of mine) {
        list.append(h('button', { type: 'button', role: 'option', class: 'pal-opt', title: `${x.name} (${x.note.toLowerCase()})`, 'aria-selected': String(mode === 'custom' && sameStops(stops, x.stops)),
          onclick: () => { mode = 'custom'; stops = x.stops.map((st) => ({ ...st })); done(); } },
        h('span', { class: 'pal-swatch', style: { background: gradientCss(x.stops.map((st) => [st.pos, st.color])) } }), h('span', {}, x.name)));
      }
      list.append(h('button', { type: 'button', role: 'option', class: 'pal-opt custom', 'aria-selected': String(custom), onclick: () => pick('__custom') },
        h('span', { class: 'pal-swatch custom' }, icon('edit')), h('span', {}, tr('customDots'))));
      const pop = openPopover(chip, list, { cls: 'pal-pop', label: tr('palettes') });
      const opts = [...list.querySelectorAll('button')];
      (opts.find((o) => o.getAttribute('aria-selected') === 'true') || opts[0])?.focus();
      list.addEventListener('keydown', (e) => {
        const i = opts.indexOf(document.activeElement);
        if (e.key === 'ArrowDown') { e.preventDefault(); opts[(i + 1) % opts.length]?.focus(); }
        else if (e.key === 'ArrowUp') { e.preventDefault(); opts[(i - 1 + opts.length) % opts.length]?.focus(); }
      });
    });
    const seg = h('div', { class: 'pal-more' }, chip);
    function render() {
      syncChip();
      fill(content, mode === 'custom' ? stopsEditor() : null);
      // Empty, it would still add a gap under the chip.
      content.hidden = mode !== 'custom';
    }
    function stopsEditor() {
      const bar = h('div', { class: 'grad-bar', title: tr('stopsHelp') });
      const list = h('div', { class: 'stops' });
      let active = -1;
      const paint = () => { bar.style.background = gradientCss(stops.map((s) => [s.pos, s.color])); syncChip(); };
      const marks = () => {
        for (const m of bar.querySelectorAll('.stop-mark')) m.remove();
        stops.forEach((s, i) => bar.append(h('button', {
          type: 'button', class: ['stop-mark', i === active && 'active'], dataset: { i: String(i) },
          style: { left: `${s.pos * 100}%`, background: s.color },
          'aria-label': tr('stopAt', { i: i + 1, pos: Math.round(s.pos * 100) }),
        })));
      };
      const rows = () => {
        fill(list, ...stops.map((s, i) => h('div', { class: 'stop' },
          numberInput({ value: round3(s.pos), min: 0, max: 1, step: 0.01, label: tr('stopPosition', { i: i + 1 }), onChange: (v) => { s.pos = v; refresh(); } }),
          colorField(s.color, (c) => { s.color = c; paint(); marks(); emitValue(); }, { label: tr('stopColour', { i: i + 1 }) }),
          iconBtn('trash', tr('removeStop', { i: i + 1 }), () => { stops.splice(i, 1); active = -1; refresh(); }, { disabled: stops.length <= 2 }))));
      };
      const refresh = (send = true) => {
        const act = stops[active];
        stops.sort((a, b) => a.pos - b.pos);
        active = act ? stops.indexOf(act) : -1;
        paint(); marks(); rows();
        if (send) emitValue();
      };
      bar.addEventListener('pointerdown', (e) => {
        const rect = bar.getBoundingClientRect();
        const posAt = (ev) => clamp((ev.clientX - rect.left) / rect.width, 0, 1);
        const mark = e.target.closest('.stop-mark');
        if (!mark) {
          const pos = round3(posAt(e));
          stops.push({ pos, color: sampleStops(stops.map((s) => [s.pos, s.color]), pos) });
          active = stops.length - 1;
          refresh();
          return;
        }
        e.preventDefault();
        const i = Number(mark.dataset.i);
        active = i;
        mark.classList.add('active');
        mark.setPointerCapture(e.pointerId);
        const move = (ev) => { stops[i].pos = round3(posAt(ev)); paint(); mark.style.left = `${stops[i].pos * 100}%`; };
        const up = () => {
          mark.removeEventListener('pointermove', move);
          mark.removeEventListener('pointerup', up);
          refresh();
          bar.querySelector(`[data-i="${active}"]`)?.focus();
        };
        mark.addEventListener('pointermove', move);
        mark.addEventListener('pointerup', up);
      });
      bar.addEventListener('keydown', (e) => {
        const mark = e.target.closest('.stop-mark');
        if (!mark) return;
        const i = Number(mark.dataset.i);
        const d = e.key === 'ArrowLeft' || e.key === 'ArrowDown' ? -1 : e.key === 'ArrowRight' || e.key === 'ArrowUp' ? 1 : 0;
        if ((e.key === 'Delete' || e.key === 'Backspace') && stops.length > 2) {
          e.preventDefault();
          stops.splice(i, 1);
          active = -1;
          refresh();
          return;
        }
        if (!d) return;
        e.preventDefault();
        stops[i].pos = round3(clamp(stops[i].pos + d * (e.shiftKey ? 0.1 : 0.01), 0, 1));
        active = i;
        refresh();
        bar.querySelector(`[data-i="${active}"]`)?.focus();
      });
      refresh(false);
      const save = library?.savePalette ? btn(tr('keepAsMyPalette'), () => askPaletteName((name) => library.savePalette(name, stops.map((x) => ({ pos: round3(x.pos), color: x.color }))).then(() => syncChip())), { sm: true, icon: 'download', title: tr('keepPaletteTitle') }) : null;
      return h('div', { class: 'stack' }, bar, list, h('div', { class: 'inline' }, btn(tr('addStop'), () => {
        const pos = 0.5;
        stops.push({ pos, color: sampleStops(stops.map((s) => [s.pos, s.color]), pos) });
        refresh();
      }, { sm: true, icon: 'plus' }), save));
    }
    render();
    return h('div', { class: 'stack' }, seg, content);
  }

  /** Asks for a palette's name, then runs `done(name)`. */
  function askPaletteName(done) {
    const taken = (library?.palettes?.() || []).map((x) => x.name);
    askName({ title: tr('keepAsMyPalette'), placeholder: tr('paletteExample'), confirm: tr('keepIt'), taken, help: tr('keepPaletteText') }).then((n) => { if (n) done(n); });
  }

  /**
   * An audio layer's source: the global choice (the Audio page's Listen to, the
   * key left out) or a device or app of its own, from `GET /api/audio/devices`.
   */
  function audioSourceEditor(target, key, changed) {
    const wrap = h('div', { class: 'stack' });
    const render = () => {
      const current = asSource(target[key]);
      const opts = layerSourceOptions(S.audioDevices || null, current);
      fill(wrap, selectInput({
        label: tr('soundFrom'),
        value: current ? sourceKey(current) : '',
        options: opts.map((o) => ({ value: o.value, label: o.label })),
        onChange: (v) => {
          const o = opts.find((x) => x.value === v);
          if (!o?.ref) delete target[key]; else target[key] = clone(o.ref);
          changed();
          render();
        },
      }));
      if (S.audioDevices === null) wrap.append(h('p', { class: 'help' }, tr('noSoundList')));
      else if (S.audioDevices && S.audioDevices.this_pc === false) wrap.append(h('p', { class: 'help' }, tr('appsHere')));
    };
    if (S.audioDevices === undefined) {
      S.audioDevicesP ||= apiMaybe('/api/audio/devices').catch(() => null).then((v) => { S.audioDevices = v; return v; });
      S.audioDevicesP.then(() => { if (wrap.isConnected) render(); });
    }
    render();
    return wrap;
  }

  function ensureScreens() {
    if (!S.screensP) {
      S.screensP = apiMaybe('/api/screens').catch(() => null).then((v) => { S.screens = v; return v; });
    }
    return S.screensP;
  }

  /**
   * What an audio layer hears (`GET /api/audio`, asked every 3 s while the layer is
   * shown): listening and to what, nothing playing, or why it hears nothing, and
   * how to change that.
   */
  function soundStatus(effect) {
    const wrap = h('div', { class: 'stack' });
    let ticks = 0;
    const show = (a) => {
      fill(wrap);
      if (a === undefined) { wrap.append(h('p', { class: 'help' }, tr('checkingSound'))); return; }
      if (!isObj(a)) return;
      // A layer with a source of its own hears that source's capture.
      const own = asSource(effect()?.source);
      const ownKey = own ? sourceKey(own) : null;
      const pick = (list) => (Array.isArray(list) ? list : []).find((l) => isObj(l) && asSource(l.source) && sourceKey(asSource(l.source)) === ownKey);
      const ownRun = own ? pick(a.layer_sources) : null;
      const ownSkip = own ? pick(a.layer_sources_skipped) : null;
      const cap = own ? (isObj(ownRun?.capture) ? ownRun.capture : { state: 'idle' }) : isObj(a.capture) ? a.capture : {};
      if (a.settings?.enabled === false) {
        const on = btn(tr('turnSoundOn'), () => busy(on, async () => {
          try { await api.patch('/api/audio', { enabled: true }); show(await apiMaybe('/api/audio')); } catch (e) { reportError(e, tr('soundOnFailed')); }
        }), { sm: true });
        wrap.append(note([h('span', {}, tr('soundOff')),
          store.status?.this_pc === false ? h('span', {}, tr('soundOnThere')) : h('div', {}, on)], 'warn'));
        return;
      }
      if (ownSkip) {
        wrap.append(note(ownSkip.reason === 'inputs_off'
          ? [h('span', {}, tr('noMics')), h('a', { href: '#/audio/lighting/sound-layer-inputs' }, tr('allowMics'))]
          : tr('fourSources'), 'warn'));
        return;
      }
      if (cap.state === 'unsupported') {
        wrap.append(note(tr('cantHear'), 'warn'));
        return;
      }
      const [text, kind] = { ok: [tr('listening'), 'ok'], silent: [tr('nothingPlaying'), ''], lost: [tr('soundLost'), 'bad'], idle: [tr('notListeningYet'), ''] }[cap.state] || [humanize(cap.state || 'unknown'), ''];
      wrap.append(h('div', { class: 'inline' }, badge(text, kind), cap.device ? h('span', { class: 'help' }, cap.device) : null, cap.error ? h('span', { class: 'field-error' }, cap.error) : null));
      if (cap.state === 'idle') wrap.append(h('p', { class: 'help' }, tr('listensWhile')));
    };
    const check = () => apiMaybe('/api/audio').then((a) => { if (!signal.aborted && wrap.isConnected) show(a); }).catch(() => {});
    show(undefined);
    check();
    S.live.add(() => { if (++ticks % 3 === 0 && wrap.isConnected) check(); });
    return wrap;
  }

  function captureLine(cap, layer = null) {
    const idle = layer && layer.enabled === false ? tr('captureHidden') : tr('captureOnly');
    const map = { idle: [idle, ''], ok: [tr('capturing'), 'ok'], black: [tr('captureBlack'), 'warn'], lost: [tr('captureLost'), 'bad'], unsupported: [tr('captureNo'), 'bad'] };
    const [text, kind] = map[cap.state] || [humanize(cap.state || 'unknown'), ''];
    const parts = [cap.backend, typeof cap.fps === 'number' && cap.state === 'ok' ? `${cap.fps.toFixed(0)} fps` : null].filter(Boolean).join(', ');
    return h('div', { class: 'inline' }, badge(text, kind), parts ? h('span', { class: 'help' }, parts) : null, cap.error ? h('span', { class: 'field-error' }, cap.error) : null);
  }

  /** A screen's name in the monitor picker: "DELL U2723QE, 3840×2160, primary". */
  const screenLabel = (sc) => [sc.name || tr('screenIndex', { index: num(sc.index) + 1 }), `${sc.width}×${sc.height}`, sc.primary ? tr('primary') : '', sc.hdr ? 'HDR' : ''].filter(Boolean).join(', ');

  /**
   * The monitor a layer follows (screen ambience): its place in the list (`screen`)
   * and its stable id (`screen_id`, the key and "_id"). The service follows the id
   * while that monitor is connected, so plugging in another one doesn't switch the
   * picture; a pick sets both, or an older id would win over the new choice.
   */
  function monitorEditor(target, key, changed) {
    const idKey = `${key}_id`;
    const wrap = h('div', { class: 'stack' });
    const pick = (sc) => {
      target[key] = num(sc.index);
      if (typeof sc.id === 'string' && sc.id) target[idKey] = sc.id; else delete target[idKey];
      changed();
      render();
    };
    const render = () => {
      fill(wrap);
      const index = num(target[key]);
      if (S.screens === undefined) { wrap.append(h('p', { class: 'help' }, tr('lookingScreens'))); return; }
      if (S.screens === null) {
        wrap.append(numberInput({ value: index, min: 0, step: 1, int: true, label: tr('screenNumber'), onChange: (v) => { target[key] = v; delete target[idKey]; changed(); } }),
          h('p', { class: 'help' }, tr('screenNumberText')));
        return;
      }
      const screens = Array.isArray(S.screens.screens) ? S.screens.screens : [];
      const id = typeof target[idKey] === 'string' && target[idKey] ? target[idKey] : null;
      const byId = id ? screens.find((sc) => sc.id === id) : null;
      // A monitor picked before that isn't connected now: the service shows the one at its place meanwhile.
      const away = !!id && !byId;
      const stand = screens.find((sc) => num(sc.index) === index);
      if (!screens.length) wrap.append(h('p', { class: 'help warn-text' }, tr('noScreensFound')));
      else {
        wrap.append(selectInput({
          label: tr('monitor'), value: away ? '__away' : byId ? num(byId.index) : index,
          options: [
            ...(away ? [{ value: '__away', label: tr('monitorAway', { name: stand?.name || tr('screenN', { n: index + 1 }) }) }] : []),
            ...screens.map((sc) => ({ value: num(sc.index), label: screenLabel(sc) })),
          ],
          onChange: (v) => { const sc = screens.find((x) => String(num(x.index)) === v); if (sc) pick(sc); },
        }));
        if (away) wrap.append(h('p', { class: 'help warn-text' }, tr('monitorAwayText', { name: stand?.name || tr('screenN', { n: index + 1 }) })));
      }
      if (isObj(S.screens.capture)) wrap.append(capLine = captureLine(S.screens.capture), oneLine = oneMonitorLine(S.screens));
    };
    /** "Only one monitor at a time" while another layer's monitor is the one captured (in the profile running). */
    const oneMonitorLine = (s) => h('p', { class: 'help warn-text', hidden: !(key === 'screen' && (!profile || profile === running()) && otherMonitor(target, s.capture, Array.isArray(s.screens) ? s.screens : [])) }, tr('oneMonitor'));
    let capLine = null;
    let oneLine = null;
    let ticks = 0;
    render();
    ensureScreens().then(() => { if (!signal.aborted) render(); });
    // The live set runs once a second while this editor is shown; refresh every 3 s.
    S.live.add(async () => {
      if (++ticks % 3 || !S.screens) return;
      try {
        const fresh = await apiMaybe('/api/screens');
        if (!fresh || !capLine?.isConnected) return;
        const listChanged = JSON.stringify(fresh.screens) !== JSON.stringify(S.screens.screens);
        S.screens = fresh;
        if (listChanged && !wrap.contains(document.activeElement)) { render(); return; }
        const next = captureLine(fresh.capture || {});
        capLine.replaceWith(next);
        capLine = next;
        const one = oneMonitorLine(fresh);
        oneLine?.replaceWith(one);
        oneLine = one;
      } catch { /* keep the last state */ }
    });
    return wrap;
  }

  /**
   * Gives an effect's monitor choices their monitor's stable id (see monitorEditor),
   * for a new layer: plugging in another monitor later then doesn't switch it.
   */
  function pinMonitors(effect, info) {
    const screens = Array.isArray(S.screens?.screens) ? S.screens.screens : [];
    for (const p of info?.params || []) {
      if (p.kind !== 'monitor' || effect[`${p.key}_id`]) continue;
      const sc = screens.find((x) => num(x.index) === num(effect[p.key]));
      if (typeof sc?.id === 'string' && sc.id) effect[`${p.key}_id`] = sc.id;
    }
    return effect;
  }

  /**
   * Where the LEDs sit around the monitor: first a drawing of the screen whose
   * strips can be dragged along their edges, with one-click buttons for monitor
   * backlights whose setup knows the strips ("Use the LS100 around your monitor");
   * the numbers are under Details.
   */
  function edgeMapEditor(value, set) {
    const rows = (Array.isArray(value) ? value : []).filter(isObj).map((r) => ({ ...r }));
    const devices = () => store.devices || [];
    const pid = uid('edge');
    const tbody = h('tbody');
    const preview = svg('svg', { class: 'edge-preview', viewBox: '0 0 220 140', role: 'img', 'aria-label': tr('mapLabel') });
    const clean = (r) => ({ ...r, device: r.device ?? '', zone: num(r.zone), first: num(r.first), count: r.count == null || r.count === '' ? null : num(r.count), edge: r.edge || 'top', start: num(r.start), end: num(r.end, 1) });
    const send = () => { set(rows.map(clean)); draw(); legend(); };
    const quick = h('div', { class: 'edge-quick' });
    const legendEl = h('ul', { class: 'edge-legend' });
    const details = h('details', { class: 'edge-details' });
    const nameOfDev = (id) => devices().find((d) => d.id === id)?.name || tr('aDevice');
    const EDGE_WORD = { top: tr('side.top'), right: tr('side.right'), bottom: tr('side.bottom'), left: tr('side.left') };
    /** "Q6 strip: top, left to right": each range in words, with its colour. */
    function legend() {
      fill(legendEl);
      rows.forEach((r, i) => {
        const s = clamp(num(r.start), 0, 1), e = clamp(num(r.end, 1), 0, 1);
        const horiz = r.edge === 'top' || r.edge === 'bottom' || !r.edge;
        const way = s <= e ? (horiz ? tr('way.right') : tr('way.down')) : (horiz ? tr('way.left') : tr('way.up'));
        const part = Math.abs(e - s) >= 0.98 ? tr('allAlong') : `${Math.round(Math.min(s, e) * 100)}–${Math.round(Math.max(s, e) * 100)} %`;
        const dot = h('span', { class: 'edge-dot' });
        dot.style.setProperty('--c', EDGE_COLORS[i % EDGE_COLORS.length]);
        legendEl.append(h('li', {}, dot, `${nameOfDev(r.device)}: ${EDGE_WORD[r.edge] || EDGE_WORD.top}, ${part}, ${way}`));
      });
      legendEl.hidden = !rows.length;
    }
    /** The buttons for monitor backlights whose setup knows their strips. */
    function renderQuick() {
      fill(quick);
      const run = insertFromSetupFor(rows, send, renderRows);
      const backlit = devices().filter((d) => d.setup || setupDevices.has(d.id));
      for (const d of backlit) {
        const used = rows.some((r) => r.device === d.id);
        quick.append(btn(used ? tr('takeAgain', { name: d.name }) : tr('useAround', { name: d.name }), () => run(d), { sm: true, icon: 'layout', primary: !used && !rows.length }));
      }
      const others = h('button', { type: 'button', class: 'link' }, backlit.length ? tr('anotherDevicesSetup') : tr('fromADevicesSetup'));
      others.addEventListener('click', () => {
        const cands = devices().filter((d) => ['led_strip', 'controller', 'display', 'other'].includes(d.info?.kind) || setupDevices.has(d.id));
        openMenu(others, (cands.length ? cands : devices()).map((d) => ({ label: d.name, detail: KIND_LABEL[d.info?.kind] || '', onSelect: () => run(d) })));
      });
      others.setAttribute('aria-haspopup', 'menu');
      others.setAttribute('aria-expanded', 'false');
      quick.append(others);
    }
    function renderRows() {
      fill(tbody);
      rows.forEach((r, i) => {
        const n = i + 1;
        const dev = devices().find((d) => d.id === r.device);
        const zones = Array.isArray(dev?.zones) ? dev.zones : [];
        const dot = h('span', { class: 'edge-dot' });
        dot.style.setProperty('--c', EDGE_COLORS[i % EDGE_COLORS.length]);
        tbody.append(h('tr', {},
          h('td', {}, dot),
          h('td', {}, selectInput({ label: tr('range.device', { n }), value: r.device, options: devices().map((d) => ({ value: d.id, label: d.name })), onChange: (v) => { r.device = v; r.zone = 0; send(); renderRows(); } })),
          h('td', {}, selectInput({ label: tr('range.zone', { n }), value: num(r.zone), options: zones.length ? zones.map((z, zi) => ({ value: zi, label: `${zoneName(z.name) || tr('zoneN', { n: zi + 1 })} (${z.led_count})` })) : [{ value: num(r.zone), label: tr('zoneN', { n: num(r.zone) + 1 }) }], onChange: (v) => { r.zone = Number(v); send(); } })),
          h('td', {}, numberInput({ value: num(r.first), min: 0, step: 1, int: true, label: tr('range.first', { n }), onChange: (v) => { r.first = v; send(); } })),
          h('td', {}, numberInput({ value: r.count ?? '', min: 1, step: 1, int: true, nullable: true, placeholder: 'rest', label: tr('range.count', { n }), onChange: (v) => { r.count = v; send(); } })),
          h('td', {}, selectInput({ label: tr('range.edge', { n }), value: r.edge || 'top', options: ['top', 'right', 'bottom', 'left'].map((e) => ({ value: e, label: tr(/** @type {any} */ (`edge.${e}`)) })), onChange: (v) => { r.edge = v; send(); } })),
          h('td', {}, numberInput({ value: num(r.start), min: 0, max: 1, step: 0.01, label: tr('range.start', { n }), onChange: (v) => { r.start = v; send(); } })),
          h('td', {}, numberInput({ value: num(r.end, 1), min: 0, max: 1, step: 0.01, label: tr('range.end', { n }), onChange: (v) => { r.end = v; send(); } })),
          h('td', {}, iconBtn('trash', tr('range.remove', { n }), () => { rows.splice(i, 1); send(); renderRows(); }))));
      });
      if (!rows.length) tbody.append(h('tr', {}, h('td', { colspan: '9', class: 'help' }, tr('noLedRangesYet'))));
      renderQuick();
      legend();
    }
    // The monitor's edges in the drawing, as [x1, y1, x2, y2] for a range's offset.
    const edgeLine = (edge, off) => (edge === 'right' ? [190 + off, 20, 190 + off, 120] : edge === 'bottom' ? [30, 120 + off, 190, 120 + off] : edge === 'left' ? [30 - off, 20, 30 - off, 120] : [30, 20 - off, 190, 20 - off]);
    function draw() {
      const defs = svg('defs', {}, EDGE_COLORS.map((c, i) => svg('marker', { id: `${pid}-${i}`, viewBox: '0 0 10 10', refX: '5', refY: '5', markerWidth: '4', markerHeight: '4', orient: 'auto' }, svg('path', { d: 'M0 0 10 5 0 10z', fill: c }))));
      fill(preview, defs, svg('rect', { class: 'mon', x: 30, y: 20, width: 160, height: 100, rx: 4 }));
      if (!rows.length) preview.append(svg('text', { x: 110, y: 74, 'text-anchor': 'middle', class: 'edge-hint' }, tr('noStripsYet2')));
      rows.forEach((r, i) => {
        const c = EDGE_COLORS[i % EDGE_COLORS.length];
        const s = clamp(num(r.start), 0, 1), e = clamp(num(r.end, 1), 0, 1);
        const [ax, ay, bx, by] = edgeLine(r.edge, 7 + (i % 3) * 5);
        const at = (t) => [ax + (bx - ax) * t, ay + (by - ay) * t];
        const [x1, y1] = at(s), [x2, y2] = at(e);
        preview.append(svg('line', { x1, y1, x2, y2, stroke: c, 'stroke-width': 3, 'stroke-linecap': 'round', 'marker-end': `url(#${pid}-${i % EDGE_COLORS.length})` }));
        // The ends drag along the edge: the dot is the first LED, the arrow's end the last.
        for (const [key, x, y] of [['start', x1, y1], ['end', x2, y2]]) {
          const knob = svg('circle', { cx: x, cy: y, r: key === 'start' ? 4.5 : 3.5, fill: key === 'start' ? c : 'var(--surface-1)', stroke: c, 'stroke-width': 1.5, class: 'edge-knob', 'data-range': i, 'data-end': key });
          knob.append(svg('title', {}, tr(key === 'start' ? 'dragFirst' : 'dragLast', { device: nameOfDev(r.device) })));
          knob.addEventListener('pointerdown', (ev) => {
            ev.preventDefault();
            const box = preview.getBoundingClientRect();
            const toT = (pe) => {
              const px = ((pe.clientX - box.left) / box.width) * 220, py = ((pe.clientY - box.top) / box.height) * 140;
              const t = ax === bx ? (py - ay) / (by - ay) : (px - ax) / (bx - ax);
              return Math.round(clamp(t, 0, 1) * 100) / 100;
            };
            hist.hold(true);
            const move = (pe) => { r[key] = toT(pe); send(); };
            const up = () => { window.removeEventListener('pointermove', move); window.removeEventListener('pointerup', up); hist.hold(false); renderRows(); };
            window.addEventListener('pointermove', move);
            window.addEventListener('pointerup', up);
          });
          preview.append(knob);
        }
      });
    }
    renderRows();
    draw();
    if (!store.devices) loadDevices().then(() => { if (!signal.aborted) renderRows(); }).catch(() => {});
    details.append(h('summary', {}, tr('details')),
      h('div', { class: 'table-wrap' }, h('table', { class: 'table edge-table' },
        h('thead', {}, h('tr', {}, h('th', {}, vh(tr('colour'))), h('th', {}, tr('device')), h('th', {}, tr('zone')), h('th', {}, tr('first')), h('th', {}, tr('count')), h('th', {}, tr('edge')), h('th', {}, tr('start')), h('th', {}, tr('end')), h('th', {}, vh(tr('remove'))))),
        tbody)),
      h('div', { class: 'inline' },
        btn(tr('addRange'), () => { rows.push({ device: devices()[0]?.id || '', zone: 0, first: 0, count: null, edge: 'top', start: 0, end: 1 }); send(); renderRows(); details.open = true; }, { sm: true, icon: 'plus' })),
      h('p', { class: 'help' }, tr('edgesHelp')));
    return h('div', { class: 'edge-wrap' },
      h('div', { class: 'edge-draw' }, preview, legendEl),
      quick,
      details);
  }

  /** Fills in the ranges of a monitor backlight (LS100) from its LED layout setup. */
  function insertFromSetupFor(rows, send, renderRows) {
    return async (dev) => {
      let r;
      try { r = await api.get(`/api/devices/${enc(dev.id)}/edge_map`); } catch (e) {
        toast(e.missing || e.status === 404 ? tr('noSetup', { name: dev.name }) : tr('setupFailed', { name: dev.name, message: e.message }), { kind: e.missing ? 'info' : 'error' });
        return;
      }
      const list = Array.isArray(r) ? r : Array.isArray(r?.map) ? r.map : Array.isArray(r?.entries) ? r.entries : Array.isArray(r?.edge_map) ? r.edge_map : [];
      if (!list.length) { toast(tr('setupEmpty', { name: dev.name })); return; }
      const keep = rows.filter((x) => x.device !== dev.id);
      rows.splice(0, rows.length, ...keep, ...list.filter(isObj).map((x) => ({ ...x, device: x.device || dev.id })));
      send();
      renderRows();
      toast(tr('inserted', { n: list.length, name: dev.name }), { kind: 'ok', timeout: 2000 });
    };
  }

  function originEditor(value, set) {
    let cur = Array.isArray(value) ? [clamp(num(value[0], 0.5), 0, 1), clamp(num(value[1], 0.5), 0, 1)] : null;
    const pad = h('div', { class: 'origin-pad', title: tr('originTitle') });
    if (store.layout?.devices) {
      const [W, H] = Array.isArray(store.layout.canvas) ? store.layout.canvas : [100, 100];
      // Placed by its class: the page's security policy refuses style attributes.
      pad.append(svg('svg', { viewBox: `0 0 ${W} ${H}`, width: '100%', height: '100%', 'aria-hidden': 'true', class: 'origin-map' },
        // As on the stage: a hub is its rows, a board's headers have boxes of their own, and what doesn't follow isn't there.
        (() => {
          const asRows = rowDevices(store.layout);
          const { hidden, bases } = offCanvas(store.layout, (id) => deviceMode(findDevice(id)));
          return store.layout.devices.flatMap((d, i) => hidden.has(i) ? [] : bases.has(i) ? [d.placement].filter(isObj) : shownRects(d, asRows.has(i))).map((p) =>
            svg('rect', { x: p.x, y: p.y, width: p.w, height: p.h, fill: 'none', stroke: 'rgba(255,255,255,0.3)', 'stroke-width': 0.6, transform: p.rotation ? `rotate(${p.rotation} ${p.x + p.w / 2} ${p.y + p.h / 2})` : null }));
        })()));
    }
    const x = numberInput({ value: cur ? cur[0] : 0.5, min: 0, max: 1, step: 0.01, label: tr('originX'), onChange: (v) => { cur = [v, cur ? cur[1] : 0.5]; set([...cur]); update(); } });
    const y = numberInput({ value: cur ? cur[1] : 0.5, min: 0, max: 1, step: 0.01, label: tr('originY'), onChange: (v) => { cur = [cur ? cur[0] : 0.5, v]; set([...cur]); update(); } });
    const fields = h('div', { class: 'pair' }, h('span', { class: 'to' }, 'X'), x, h('span', { class: 'to' }, 'Y'), y);
    const where = h('div', { class: 'inline', style: { alignItems: 'flex-start' } }, pad, fields);
    const update = () => {
      where.hidden = !cur;
      if (cur) {
        pad.style.setProperty('--x', `${cur[0] * 100}%`);
        pad.style.setProperty('--y', `${cur[1] * 100}%`);
        if (document.activeElement !== x) x.value = fieldNum(cur[0], 3);
        if (document.activeElement !== y) y.value = fieldNum(cur[1], 3);
      }
    };
    const seg = segmented({
      label: tr('startsFrom'), value: cur ? 'point' : 'centre',
      options: [{ value: 'centre', label: tr('centre') }, { value: 'point', label: tr('aPoint') }],
      onChange: (v) => { cur = v === 'point' ? (cur || [0.5, 0.5]) : null; set(cur ? [...cur] : null); update(); },
    });
    pad.addEventListener('pointerdown', (e) => {
      const r = pad.getBoundingClientRect();
      const at = (ev) => {
        cur = [round3(clamp((ev.clientX - r.left) / r.width, 0, 1)), round3(clamp((ev.clientY - r.top) / r.height, 0, 1))];
        update();
        set([...cur]);
      };
      at(e);
      pad.setPointerCapture(e.pointerId);
      const mv = (ev) => at(ev);
      pad.addEventListener('pointermove', mv);
      pad.addEventListener('pointerup', () => pad.removeEventListener('pointermove', mv), { once: true });
    });
    update();
    return h('div', { class: 'stack' }, seg, where);
  }

  function jsonEditor(value, set, label) {
    const text = JSON.stringify(value ?? null, null, 2);
    const ta = h('textarea', { rows: String(clamp(text.split('\n').length, 3, 14)), 'aria-label': tr('asJson', { label }), spellcheck: 'false' });
    ta.value = text;
    const err = h('p', { class: 'field-error', hidden: true, 'aria-live': 'polite' });
    ta.addEventListener('input', () => {
      try {
        const v = JSON.parse(ta.value);
        ta.classList.remove('invalid');
        err.hidden = true;
        set(v);
      } catch (e) {
        ta.classList.add('invalid');
        err.hidden = false;
        err.textContent = jsonErrorText(e, ta.value).text;
      }
    });
    return h('div', { class: 'json-field stack' }, ta, err);
  }

  /* ── Loading and live data ── */

  /** Shows `scene` (the one that runs now) and picks something to edit; `keepHistory`: as a step that Undo takes back. */
  function setScene(scene, { keepSel = false, keepHistory = false } = {}) {
    S.scene = normalizeScene(scene);
    errorSlot.hidden = true;
    if (keepSel && S.sel && (S.sel.type === 'group' || (S.sel.type === 'layer' ? S.scene.layers : S.sel.type === 'threshold' ? signalEvents?.rules || [] : S.scene.reactions || [])[S.sel.i])) { /* keep */ }
    // The Lighting page: the only layer, else nothing (its inspector shows for a selection).
    else if (openSelected === 'single') S.sel = S.scene.layers.length === 1 ? { type: 'layer', i: 0 } : null;
    else if (S.scene.layers.length) S.sel = { type: 'layer', i: S.scene.layers.length - 1 };
    else if (!device && S.scene.reactions.length) S.sel = { type: 'reaction', i: 0 };
    else S.sel = null;
    // A stack starts on its top layer of its own, else on the linked lighting (its blend and opacity).
    if (stack && !keepSel && S.scene.layers.length > 1) S.sel = { type: 'layer', i: S.scene.layers.findLastIndex((l) => !isLinked(l)) };
    renderLists();
    renderInspector();
    if (keepHistory) {
      hist.cut();
      record();
      hist.cut();
    } else resetHistory();
  }

  /** The effects the service runs now, with their tag. @returns {Promise<{ scene: any, tag: string | null }>} */
  async function fetchScene() {
    let tag = null;
    const r = await api.get(url, { onTag: (t) => { tag = t; } });
    if (!device) return { scene: r, tag };
    if (stack) return { scene: r?.scene && r.scene.over_linked ? r.scene : { layers: [], over_linked: true }, tag };
    return { scene: r?.scene || { layers: [], over_linked: false }, tag };
  }

  /** Whether something is being edited here: not saved yet, a pointer held down, a dialog or a picker open. */
  const editing = () => saver.busy() || saver.failed() || hist.holding
    || !!document.querySelector('dialog[open], .popover:not([hidden]), .kit-pop:not(.kit-tip):popover-open');

  // The linked effects set somewhere else (another window, a phone, the MCP server)
  // show here too. A device's own: its tab looks, as its mode can change with them.
  if (!device) {
    whenScenesChange(async () => {
      if (!S.scene) return;
      if (editing()) return false;
      const now = await fetchScene();
      // Another profile runs now: followProfile shows it.
      if (signal.aborted || !now.tag || now.tag === base.tag || profile !== running()) return;
      if (editing()) return false;
      base.tag = now.tag;
      setScene(now.scene, { keepSel: true, keepHistory: true });
    }, signal);
  }

  async function revert() {
    try {
      saver.cancel();
      const now = running();
      const { scene, tag } = await fetchScene();
      base.tag = tag;
      setScene(scene, { keepSel: true });
      profile = now;
      if (saveState) saveStateText(saveState, 'saved');
    } catch (e) { reportError(e, tr('runningFailed')); }
  }

  // Every reading of the PC with its value (about 50 KB): each second while
  // something here shows one (a bound value, a signal event, an open picker), else
  // every 10 s, so that what opens next starts from recent values.
  /** @type {{ now(): void } | null} */
  let readSignals = null;
  /** When the readings were read, and when a picker asked for them last (performance.now()). */
  let read = -Infinity;
  let asked = -Infinity;
  async function refreshSignals() {
    const now = performance.now();
    if (!S.live.size && !signalEvents?.rules.length && now - asked > 3000 && now - read < 9500) return;
    try {
      read = now;
      S.signals = await api.get('/api/signals');
      for (const fn of S.live) fn();
    } catch { /* shown as "no value right now" */ }
  }

  /** Whether a start that failed waits for the service to come back. */
  let startAgain = false;
  /** What the start that failed was given, for Try again. */
  let lastStart = null;
  /**
   * Loads the catalog and starts editing what the service runs now.
   * When that fails, it starts again once the connection is back, and `onRestart`
   * (if given) hears whether that worked.
   */
  async function start({ onRestart } = {}) {
    try {
      const now = running();
      const [catalog, { scene, tag }] = await Promise.all([loadEffects(), fetchScene()]);
      S.catalog = catalog;
      if (signal.aborted) return false;
      profile = now;
      base.tag = tag;
      setScene(scene);
    } catch (e) {
      if (signal.aborted) return false;
      // The page says so (with Try again) where it can; else the inspector does.
      if (onFail) onFail(e);
      else fill(insp, h('div', { class: 'insp-body' }, note(tr('loadFailed', { error: String(e.message || tr('noAnswer')).replace(/[.\s]+$/, '') }), 'bad')));
      lastStart = { onRestart };
      if (!startAgain) {
        startAgain = true;
        on('reconnected', () => {
          if (!startAgain || signal.aborted) return;
          startAgain = false;
          start({ onRestart }).then((ok) => onRestart?.(ok));
        }, signal);
      }
      return false;
    }
    startAgain = false;
    onLoaded?.();
    readSignals = poll(refreshSignals, 1000, signal);
    loadDevices().then(() => { if (!signal.aborted && !saver.busy()) renderInspector(); }).catch(() => {});
    if (!device) {
      // The events' words need the games, the adapters and the signal events;
      // the reactions are grouped by game once the games and adapters answered.
      const words = () => {
        if (signal.aborted || !S.scene) return;
        renderLists();
        if ((S.sel?.type === 'reaction' || S.sel?.type === 'group') && !saver.busy() && !insp.contains(document.activeElement)) renderInspector();
      };
      Promise.allSettled([
        api.get('/api/games').then((g) => { S.games = g; }),
        apiMaybe('/api/adapters').then((a) => { S.adapters = a; }),
      ]).then(() => {
        S.sourcesKnown = true;
        words();
        const sel = /** @type {HTMLElement | null} */ (reactionList.querySelector('.item.sel'));
        sel?.scrollIntoView({ block: 'nearest' });
        if (S.focusSel && !signal.aborted) /** @type {HTMLElement | null} */ (sel?.querySelector('[data-role="main"]'))?.focus();
        S.focusSel = false;
      });
      signalEvents.start().then(() => { words(); if (!signal.aborted && S.sel?.type === 'reaction') renderInspector(); });
    } else api.get('/api/games').then((g) => { S.games = g; }).catch(() => {});
    if (S.catalog?.effects?.some((e) => e.params?.some((p) => p.kind === 'monitor' || p.kind === 'edge_map'))) ensureScreens();
    return true;
  }

  window.addEventListener('pagehide', () => saver.beacon(), { signal });
  // A change the service didn't take is lost with the page: leaving asks first.
  guardUnsaved(() => (saver.failed() ? tr('notTaken') : null), signal);

  return {
    layersPanel, reactionsPanel, insp,
    thresholdsPanel: signalEvents?.panel || null,
    start, revert, setScene,
    /** Tries the start that failed again, now. */
    retry() { startAgain = false; return start({ onRestart: lastStart?.onRestart }); },
    undo, redo,
    get canUndo() { return hist.canUndo; },
    get canRedo() { return hist.canRedo; },
    /** The next change is a step of its own (a toolbar action). */
    cutHistory: () => hist.cut(),
    get catalog() { return S.catalog; },
    get selected() { return S.sel ? { ...S.sel } : null; },
    /** Shows only the layers that reach device `id` (null: every layer). */
    showOnly,
    /**
     * Selects the reaction to `event` (the first one on, else the first), with
     * the focus on it in the list; false when the scene has none.
     */
    selectReaction(event) {
      const R = S.scene?.reactions || [];
      const i = R.findIndex((r) => r.event === event && r.enabled !== false);
      const at = i >= 0 ? i : R.findIndex((r) => r.event === event);
      if (at < 0) return false;
      select('reaction', at, true);
      reactionList.querySelector('.item.sel')?.scrollIntoView({ block: 'nearest' });
      // Before the games are known the list waits: the focus goes to its row (its game's) once it is drawn.
      if (!S.sourcesKnown) S.focusSel = true;
      return true;
    },
    /** A new layer of effect `kind` (its example, with `effect` on top), selected; the layer, or null. */
    addLayerOf(kind, effect = {}, { name = null, at = null, accent = false } = {}) {
      const e = effectInfo(kind);
      if (!e || !S.scene) return null;
      const layer = newLayer(e);
      Object.assign(layer.effect, effect);
      if (name) layer.name = name;
      if (accent) layer.accent = true;
      const where = at == null ? S.scene.layers.length : clamp(at, 0, S.scene.layers.length);
      S.scene.layers.splice(where, 0, layer);
      hist.cut();
      select('layer', where);
      changed({ list: true });
      return layer;
    },
    /** Replaces the scene's layers and reactions (a saved look), as one step to undo. */
    applyScene(scene) {
      if (!S.scene || !isObj(scene)) return;
      S.scene.layers = clone(Array.isArray(scene.layers) ? scene.layers : []).filter(isObj);
      if (!device) S.scene.reactions = clone(Array.isArray(scene.reactions) ? scene.reactions : []).filter(isObj);
      S.sel = S.scene.layers.length ? { type: 'layer', i: S.scene.layers.length - 1 } : null;
      hist.cut();
      changed({ list: true });
      renderInspector();
    },
    /** Sets the bottom layer to `layer` and hides the others (One colour), as one step to undo. */
    setBase(layer, { hideOthers = true } = {}) {
      if (!S.scene) return;
      const L = S.scene.layers;
      if (!L.length) L.push(layer); else L[0] = layer;
      if (hideOthers) for (let k = 1; k < L.length; k++) L[k].enabled = false;
      S.sel = { type: 'layer', i: 0 };
      hist.cut();
      changed({ list: true });
      renderInspector();
    },
    /** What would be saved: the scene without the per-device effects. */
    body: () => (S.scene ? clone(sceneBody()) : null),
    /** The effects of the catalogue. */
    effectInfo,
    /** Opens the effect library to add a layer. */
    openAdd: () => addLayer(),
    /** Nothing selected: the inspector empties (the Lighting page closes it). */
    clearSelection() { if (S.sel) select(null, null); },
    /** Selects layer `i`. */
    selectLayer(i) { if (S.scene?.layers[i]) select('layer', i); },
    /** Draws the lists again (the devices changed). */
    refresh() { if (S.scene) { renderLists(); } },
    get scene() { return S.scene; },
    flush: () => saver.flush(),
    busy: () => saver.busy(),
    editing,
    /** The tag of the effects as last read or saved here (null: not read yet). */
    get tag() { return base.tag; },
    /** Saves what is pending (into this editor's profile) and waits; gives the error of a failed save. */
    settle: () => saver.settle(),
    /**
     * Another profile runs now: what this editor still had is saved into its own
     * profile first, then it shows the running one. Gives the error of a failed save.
     */
    async followProfile() {
      const from = profile;
      const failed = await saver.settle();
      if (failed) reportError(failed, tr('lastNotSaved', { from }));
      await revert();
    },
    /**
     * Replaces the layers (device scenes: "Start from linked lighting") and saves.
     * With `undoMessage` a toast offers to put the layers from before back, in the
     * scene and profile they were in, and closes when the editor goes.
     */
    replaceLayers(layers, undoMessage) {
      const old = clone(S.scene.layers);
      S.scene.layers = layers;
      S.sel = layers.length ? { type: 'layer', i: layers.length - 1 } : null;
      changed({ list: true });
      renderInspector();
      if (undoMessage) undoToast(undoMessage, (scene) => { scene.layers = old; return old.length ? { type: 'layer', i: 0 } : null; }, 'ok');
    },
    setOverLinked(v) { S.scene.over_linked = !!v; changed(); },
    /** Adds a layer (a device's stack: above or below the linked lighting). */
    addLayer,
    /** What the linked lighting is now, for its row ("Rainbow wave from the Default profile"). */
    setLinkedText(text) { if (text === linkedText) return; linkedText = text; if (S.scene) { renderLists(); if (S.sel?.type === 'layer' && isLinked(S.scene.layers[S.sel.i])) renderInspector(); } },
    /** The layers above and below the linked lighting, for the page's words. */
    counts() {
      const at = markerAt();
      return at < 0 ? { above: S.scene?.layers.length || 0, below: 0 } : { above: S.scene.layers.length - at - 1, below: at };
    },
    destroy() { saver.flush(); },
  };
}
