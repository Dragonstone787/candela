// Performance page: GPU tuning (docs/develop/website.md, "The pages"). One graphics card
// at a time, its power limit, clock offsets and whatever else its driver offers,
// within the card's own limits:
//
// - With several cards, a chooser in the page's head (a menu of the cards, each
//   with its model, its state and its temperature and power); with one, none.
// - The card in two columns where the card is 820 px or wider:
//   1. On the left, sticky and scrolling on its own when it is taller than the
//      window, what the card does now (gpu-overview.js): its name and facts;
//      "On the card" with its state, each value that isn't stock beside its
//      stock value, where they came from, and GPU to stock; while changes wait,
//      what Apply would change; temperature, power and core clock with their
//      last minutes (kept in the page while it is open); the other readings;
//      the thermal map.
//   2. On the right, the notices that need an answer (stock clocks put back,
//      values made with another driver, a write-back the driver didn't take,
//      "Keep these values?" waiting, a crash with tuned values on, Apply at
//      start switched off, what the card took after the last change), then tabs:
//      Tune automatically (<cd-gpu-tune>, gpu-tune.js: the three goals with
//      their results, the search running, the stability test); Set by hand
//      (Revert, Reset to defaults and Apply over a panel per group, each value
//      saying what the card has, what Apply sets and how far that is from
//      stock); Presets (gpu-presets.js, with the running profile's and the
//      import from other programs; the card maker's modes); Benchmark
//      (<cd-gpu-bench>, gpu-bench.js: Candela's own and installed ones, and the
//      card's results side by side); Start and diagnostics (When Candela starts, for every card; the card's facts and
//      the driver's notes; its crash records; more readings; the PCIe link's
//      health; Power Detector+).
//   Narrower, the left side is a strip on top that stays in view (the name, the
//   three main readings with small lines, On the card and GPU to stock), and
//   "Readings" opens the rest of it in place.
//
// Addresses: `#/performance/<card id>/<tab>` (`tuning`, `manual`, `presets`,
// `bench`, `start`); `#/performance/<card id>` opens Tune automatically, or Set by hand
// while the tuning module is off (an unknown tab, such as the old
// `overview`, too); `#/performance` opens the card seen last (or the first, as
// the user ordered them on Monitor or in Settings). With two or more cards each
// says where it sits ("RTX 3090 · PCIEX16_1", the slot where the system names
// it, else the PCI address), in the chooser and the card's title; a card the
// user named has that name; two of one name without an address are numbered
// ("#1", "#2"). The card's facts list its slot and address. The on-screen
// display has a page of its own (osd.js); its old address `#/performance/osd`
// leads there. Candela writes nothing until the user applies a change, asks
// before a raise ("What raising a value risks"), and a change that isn't kept in
// time goes back by itself ("Keep these values?"). The page reads the cards only
// while it is open (the service closes the drivers two minutes after the last
// read), and the tuning's status (`GET /api/gpu-tune`, only while the module is
// installed) for every tab.
//
// The page, the live side, the readings and the settings are Lit; the presets,
// the PCIe link's health, Power Detector+, the card maker's modes and the
// dialogs are still built with h() (gpu-presets.js, gpu-readings.js) and kept
// per card, so a tab shown again finds them as they were.

import { CdElement, icon } from '../base/element.js';
import { litPage } from '../base/page.js';
import { html, live, nothing } from '../base/lit.js';
import { inSentence, language, messages } from '../lib/i18n.js';
import { enc, isObj, uid } from '../lib/util.js';
import { listText, numberSame } from '../lib/format.js';
import { placeName } from '../lib/reading-names.js';
import { cardPlace } from '../lib/sensor-parts.js';
import {
  BASE_SETTINGS, blockedBy, CONFIRM_S, fmtValue, fromSlider, GPU_GROUPS, nowOf, pendingChanges, raiseKinds,
  resultLines, revertFailure, sameSetting, secondsLeft, SETTING_HELP, SETTING_LABEL, sameValue, savedText, settingsOf, startBlocked, startGuard,
  stockBack, takesNoLimit, trialBody,
} from '../lib/gpu.js';
import { boardOf, CardHistory, compareHint, gpuMapOf, isStock, modeDraft, partTemps, plugOf, stockDiff } from '../lib/gpu-live.js';
import { gpuSaid } from '../lib/gpu-words.js';
import { api, apiMaybe, btn, busy, fill, guardUnsaved, h, PAGES, setTitle, storage, toast } from '../core.js';
import { openDialog } from '../kit/dialog.js';
import { confirmDialog, needsNewer, poll } from '../ui.js';
import { onThisPc } from '../shell.js';
import { adminButton } from './performance.js';
import { cardModeRow, frameRateText, moreReadings, nvidiaNoVoltage, pcieBlock, powerDetectorPanel } from './gpu-readings.js';
import { presetBar, presetDraft, setByProfile } from './gpu-presets.js';
import { GOING } from '../lib/gpu-tune.js';
import { tuneCardOf, tuneInstalled, tunePoll } from './gpu-tune.js';
import './gpu-bench.js';
import {
  cardState, chooserEntries, heatPanel, nowPanel, onCardPanel, plugPanel, resultOnCard, START_OFF, stripNumbers,
} from './gpu-overview.js';
import { watchSize } from '../kit/clock.js';
import '../kit/button.js';
import '../kit/display.js';
import '../kit/gpu-map.js';
import '../kit/help.js';
import '../kit/layout.js';
import '../kit/menu.js';
import '../kit/slider.js';
import '../kit/switch.js';
import '../kit/tabs.js';

/** The words it shows, in one place for translations. */
const t = messages('performance', {
  title: 'Performance',
  cards: 'Graphics cards',
  chooser: 'Graphics card: {name}, {state}. Choose another',
  allCards: 'All graphics cards',
  reading: 'Reading the graphics cards…',
  readFailed: 'Couldn’t read the graphics cards.',
  unsaved: 'the GPU values you haven’t applied',
  none: 'No graphics card to tune',
  noneText: 'Candela found no NVIDIA or AMD graphics card it can tune.',
  noneNotes: 'Candela found none it can tune. {notes}',
  missing: 'Graphics card not found',
  missingText: 'It may have been removed, or its driver didn’t answer this time.',
  notListed: 'Not listed: {notes}',
  tabTune: 'Tune automatically',
  tabManual: 'Set by hand',
  tabPresets: 'Presets',
  tabBench: 'Benchmark',
  tabStart: 'Diagnostics',
  notApplied: { one: '{n} change not applied', other: '{n} changes not applied' },
  proposalWaits: 'A proposal after a crash waits',
  runs: 'A search or a test runs',
  driver: 'Driver {version}',
  experimental: 'Experimental',
  experimentalTitle: 'Written from the vendor’s documentation, not yet tried on a real card',
  demo: 'Demo',
  demoTitle: 'A virtual card: changes stay in Candela’s memory',
  theCard: 'The card now',
  readings: 'Readings',
  readingsFull: 'Show the thermal map and every reading',
  less: 'Less',
  lessFull: 'Hide the thermal map and the readings',
  thermalMap: 'Thermal map',
  toStock: 'GPU to stock',
  toStockBusy: 'Putting stock back…',
  toStockTitle: 'Every graphics card’s clock offsets to 0 and clock limits off, now',
  onlyHere: 'Only on the PC Candela runs on',
  // Notices.
  revertFailed: 'The values from before couldn’t be put back.',
  tryAgain: 'Try again',
  trying: 'Trying…',
  leaveAsIs: 'Leave as it is',
  saving: 'Saving…',
  onTrial: 'On trial.',
  keep: 'Keep',
  keeping: 'Keeping…',
  goBack: 'Go back',
  goingBack: 'Going back…',
  crashed: 'The card crashed with tuned values on.',
  seeProposal: 'See the proposal',
  startOff: 'Apply at start was switched off.',
  done: 'Done',
  hideTook: 'Hide what the card took',
  applyAnyway: 'Apply anyway',
  applying: 'Applying…',
  reconfirm: 'Re-run the confirmation',
  starting: 'Starting…',
  keepStock: 'Keep stock',
  applyAgain: 'Apply again',
  resetCard: 'Reset the card',
  resetting: 'Resetting…',
  // What the card took.
  applied: 'Applied',
  presetApplied: '“{name}” applied',
  resetDone: 'Reset',
  defaultsWritten: 'Defaults written',
  backBefore: 'Back to the values from before',
  tookHeading: '{title}. What the card has now:',
  tookNothing: '{title}: nothing to change.',
  nothingWritten: 'Nothing was written.',
  nothingReset: 'Nothing was reset.',
  took: '{title}: {name}',
  seeTook: '{name}: see what the card took',
  cardSays: '{name}: {error}',
  hasAlready: '{what}: {name} has these values already',
  confirmRuns: '{name}: the confirmation runs',
  notKeptFailed: 'Not kept in time, and {name} didn’t take its values from before: see the Performance page',
  notKept: 'Not kept in time: {name} has the values from before again',
  kept: 'Kept: {name}',
  placesSaved: '{name}: sensor places saved',
  placesForgotten: '{name}: sensor places forgotten',
  // When Candela starts.
  whenStarts: 'When Candela starts',
  everyCard: 'For every graphics card.',
  applyAtStart: 'Apply at start',
  afterSleep: 'Apply again after sleep',
  startOnToast: 'Candela applies your values when it starts',
  startOffToast: 'Candela no longer applies values at start',
  startFailed: 'Couldn’t change Apply at start: {error}',
  sleepOnToast: 'Candela applies your values again after the PC wakes from sleep',
  sleepOffToast: 'After sleep Candela asks before it applies your values again',
  sleepFailed: 'Couldn’t change Apply again after sleep: {error}',
  startSwitchedOff: 'Apply at start was switched off',
  oneProgram: 'Let only one tuning program apply values at start.',
  aboutProgramsText: 'Other tuning programs, such as MSI Afterburner or AMD Software, may set their own values at start or later. The last one wins, and this page shows what the card has; don’t let two programs apply values at start.',
  // GPU to stock.
  notBack: 'Not back to stock: {cards}',
  allStock: 'Every graphics card has its stock clocks',
  stockFailed: 'Couldn’t put the cards back to stock: {error}',
  // Set by hand.
  revert: 'Revert',
  revertTitle: 'Put the sliders back to what the card has',
  resetDefaults: 'Reset to defaults',
  apply: 'Apply',
  moreFor: 'More for {name}',
  shortWarning: 'Raise values in small steps and test each in a demanding game.',
  aboutRaising: 'About raising values',
  openDevices: 'Open Modules',
  adminHeading: 'Changing these values needs administrator rights.',
  adminText: 'Run with administrator rights sets Candela up to start with them (Windows asks once) and restarts it now. Reading needs none.',
  notAvailable: 'Not available. {reason}',
  notOffered: 'This card or its driver doesn’t offer it.',
  nvidiaVoltage: 'NVIDIA documents no way to change it.',
  whyNot: 'Why {group} can’t be changed',
  backToDefault: '{label}: back to the default',
  noLimit: 'No limit',
  on: 'On',
  off: 'Off',
  // A value's line: what the card has, what Apply sets, how far from stock.
  now: 'Now {value}',
  nowStock: 'Now {value}, stock',
  nowByCandela: 'Set by Candela: {value}',
  fromStock: '{diff} from stock {stock}',
  stockIs: 'stock {stock}',
  sets: 'Apply sets {value}',
  setsStock: 'Apply sets {value}, stock',
  setsDiff: 'Apply sets {value}: {diff}',
  noDefault: 'the driver states no default',
  turnsOn: 'Apply turns it on',
  turnsOff: 'Apply turns it off',
  byCandela: 'set by Candela',
  byOther: 'set by another program or before Candela started',
  byTrial: 'on trial',
  byTuning: 'set by automatic tuning',
  notOfferedList: 'This card or its driver doesn’t offer: {list}.',
  noFps: 'No frame rate target here.',
  whyNoFps: 'Why there is no frame rate target',
  // Start and diagnostics.
  thisCard: 'This card',
  vendor: 'Vendor',
  vendorExperimental: '{vendor} (experimental support)',
  driverWord: 'Driver',
  pciAddress: 'PCI address',
  slot: 'Slot',
  driverNotes: 'The driver’s notes',
  moreReadings: 'More readings',
  noMore: 'This card’s driver reports nothing more.',
  'raise.power': 'the power limit',
  'raise.clocks': 'the clock offsets',
  'raise.voltage': 'the core voltage',
  'raise.cooling': 'the temperature and fan settings',
  'raise.up': 'Raise {what}?',
  'raise.change': 'Change {what}?',
  'risk.power': 'The card draws more power and runs hotter and louder. The power supply and its cables must be able to deliver it; a 12V-2x6 plug (RTX 4090, RTX 5090) must sit fully home.',
  'risk.clocks': 'Too much crashes games or the driver (the screen may go black for a moment). Go up in small steps and test in a demanding game.',
  'risk.clockLimits': 'Candela keeps values within the card’s own limits, but those limits are no promise that it runs stable. Memory offsets can count differently between tools: compare the memory clock that results, not the number.',
  'risk.voltage': 'Too little crashes games or the driver, often only after a while; more means more heat and wear. Go in steps of 10 to 25 mV and test each.',
  'risk.cooling': 'The card runs hotter and ages faster. Watch its temperature under load.',
  'raise.more': 'More power means more heat and noise, and offsets past what the card can hold crash games or the driver. Before a raise Candela asks, and a change you don’t keep in time goes back by itself.',
  'raise.nothingUntil': 'Nothing changes on the card until you apply.',
  'raise.last': 'Values last until the PC restarts or the driver reloads, unless Apply at start is on.',
  'raise.quiet': 'Don’t ask again in this browser',
  cancel: 'Cancel',
  applyTo: 'Apply to {name}',
  'applyPreset.title': 'Apply “{name}”?',
  'applyPreset.text': 'The changes you haven’t applied are dropped: the card gets the preset’s values.',
  'applyPreset.confirm': 'Apply “{name}”',
  'amdReset.menu': 'Reset all AMD tuning…',
  'amdReset.title': 'Reset all AMD tuning?',
  'amdReset.text': 'AMD’s own reset puts everything in AMD Software’s tuning of {name} back to the factory settings: the fan curve and voltage too, not only the values on this page.',
  'amdReset.confirm': 'Reset all AMD tuning',
  'reset.title': 'Reset {name}?',
  'reset.text': 'Candela writes the driver defaults: the default power limit, clock offsets of 0, no clock limit, and the stock voltage and fan settings where the card has them (a target temperature without a stated default stays as it is). It also forgets the values it applies at start for this card.',
  'reset.confirm': 'Reset',
  yourValues: 'Your values',
  'other.preset': 'Preset {preset} was made with another graphics driver or another card than this one has now.',
  'other.yours': 'Your values were made with another graphics driver or another card than this one has now.',
  'other.why': 'Values that were stable with one driver may not be with another, so Candela didn’t apply them by itself (neither Apply at start nor a profile).',
  'other.answer': 'Apply them anyway, run their confirmation again, or keep stock.',
  'other.answerModule': 'Apply them anyway, run their confirmation again (Tune automatically, when its module is on), or keep stock.',
  'back.asked': 'You asked for stock clocks (GPU to stock).',
  'back.restart': 'A driver install or a restart of the card puts the card’s own clocks back, and a clock limit can be gone while a clock offset stays, which would overclock it.',
  'back.limitGone': 'A clock limit can be gone then while a clock offset stays on the card, which would overclock it.',
  'back.failed': 'The card may still have your values: reset it to its defaults.',
  'back.voltage': 'Values Candela’s tuning found must never make the card use more voltage than at stock, so Candela put the stock clocks back by itself and won’t apply these values again by itself. Run the search again, or keep stock (Candela then forgets them for Apply at start).',
  'back.again': 'So Candela put the stock clocks back by itself and didn’t apply your values again: apply them again, or keep stock (Candela then forgets them for Apply at start).',
  'back.done': 'So Candela put the stock clocks back by itself and didn’t apply your values again.',
  goingBackIn: 'Going back to the values from before in {time}.',
  goingBackNow: 'Going back to the values from before…',
  keepThese: 'Keep these values?',
  changeWaits: 'A change to {name} waits to be kept.',
  justWait: 'If the screen goes black or a game crashes, just wait: the values go back by themselves. Only kept values are applied at start.',
  'start.help': 'Values you apply last until the PC restarts or the driver reloads (after a driver update or a crash). Turn this on to have Candela apply them again each time it starts, if they still fit the card and were made with the driver it has now. While it’s off, Candela doesn’t even open the graphics drivers until this page asks.',
  'start.wait': 'At start Candela waits {delay} s for the driver to settle before it applies them, and watches {window} s afterwards: a driver reset or a crash then switches Apply at start off. So does a second crash, freeze or power cut after values were applied at start.',
  'start.file': 'To start without any GPU values (also from Windows’ Safe Mode), create an empty file named no-gpu-apply here: {file}',
  'sleep.help': 'After the PC wakes from sleep Candela puts the stock clocks back on a card with tuned values, because the driver may have lost a part of them. While this is off, it then asks on this page before it applies them again. Turn it on to have Candela apply your saved values again by itself, with the same checks and the same watch as at start: trouble soon after switches this and Apply at start off.',
  'sleep.delay': 'It applies them {delay} s after the wake.',
  'start.offWhy': 'Candela switched it off because {why}.',
  'start.offCheck': 'Your values may not be stable: check them (or run the confirmation again) before you turn it on again.',
  'start.none': 'No GPU values are applied at this start: {why}.',
  'start.skipped': 'Not applied at this start: {why}.',
  'start.unclean': 'The PC went down without a clean end once after values were applied at start. One more time and Candela switches Apply at start off.',
  'start.gets': '{name} gets {saved} at each start.',
  'start.keeps': 'Nothing is saved for {name}: it keeps what it has at start.',
  'start.saved': 'Saved for {name}, applied once you turn this on: {saved}.',
  'start.nothing': 'Nothing is saved for {name}.',
  'start.admin': 'Without administrator rights Candela can’t apply the values of {cards} at start.',
  'stock.title': 'Put every graphics card back to stock?',
  'stock.text': 'Candela sets the clock offsets of every graphics card to 0 and removes their clock limits now, each read back; a search that runs stops. Power limits and fans stay. Nothing goes on again by itself until you answer on each card.',
  docTitle: '{tab} – Performance – Candela',
  docTitleOnly: 'Performance – Candela',
  gpuTuning: 'GPU tuning',
  mayHaveTried: 'The card may still have the values you tried.',
  triesAgain: { one: 'Candela tries again by itself (tried {n} time so far).', other: 'Candela tries again by itself (tried {n} times so far).' },
  gaveUp: { one: 'Tried {n} time. Try again, reset the card to its defaults, or leave it as it is (nothing is applied at start).', other: 'Tried {n} times. Try again, reset the card to its defaults, or leave it as it is (nothing is applied at start).' },
  trialLeft: 'These values go back by themselves in about {s} s unless they are kept.',
  trialOnlyHere: 'Only the PC Candela runs on can keep them.',
  tuningExperimental: 'This card’s tuning is experimental',
  percentOfOwn: 'In percent of the card’s own limit: 0 % is stock.',
  range: 'From {from} to {to}.',
  rangePct: 'From {from} to {to} ({lo} % to {hi} %).',
});

/** The card's tabs, by their address's last part; Start and diagnostics set apart. */
const TABS = /** @type {const} */ ([
  { value: 'tuning', word: 'tabTune', sep: false },
  { value: 'manual', word: 'tabManual', sep: false },
  { value: 'presets', word: 'tabPresets', sep: false },
  { value: 'bench', word: 'tabBench', sep: false },
  { value: 'start', word: 'tabStart', sep: true },
]);

/** What raising a value risks, shown before Candela writes a raise. */
const RAISE_WARNING = {
  power: { title: () => t('raise.power'), text: () => [t('risk.power')] },
  clocks: { title: () => t('raise.clocks'), text: () => [t('risk.clocks'), t('risk.clockLimits')] },
  voltage: { title: () => t('raise.voltage'), text: () => [t('risk.voltage')] },
  cooling: { title: () => t('raise.cooling'), text: () => [t('risk.cooling')] },
};
const VENDOR = { nvidia: 'NVIDIA', amd: 'AMD' };
/** @param {any} g */
const vendorOf = (g) => VENDOR[/** @type {keyof typeof VENDOR} */ (g?.vendor)] || g?.vendor || '';

/** Help longer than this goes behind "?" (as the kit's controls do). */
const LONG = 72;

/** The card seen last, in this browser: `#/performance` opens it again. */
const LAST_KEY = 'performance.last';

/** The service's reasons are phrases; on the page they are sentences. */
const sentence = (x) => { const s = String(x || '').trim(); return s ? `${s.charAt(0).toUpperCase()}${s.slice(1)}${/[.!?)]$/.test(s) ? '' : '.'}` : ''; };

/**
 * Why a card has nothing in one of the setting groups: a short line, and the
 * whole reason when it is longer (behind "?").
 * @param {any} g
 * @param {string} group
 * @returns {[string, string]}
 */
function groupMissing(g, group) {
  if (group === 'voltage' && g?.vendor === 'nvidia') return [t('nvidiaVoltage'), nvidiaNoVoltage()];
  const reason = sentence(gpuSaid((GPU_GROUPS.find((x) => x.key === group)?.settings || []).map((k) => g?.[k]?.reason).find((r) => typeof r === 'string' && r)));
  if (!reason) return [t('notOffered'), ''];
  return reason.length > LONG ? [t('notOffered'), reason] : [reason, ''];
}

class PerformancePage extends CdElement {
  static properties = {
    route: { attribute: false },
    data: { state: true },
    failed: { state: true },
    tune: { state: true },
  };

  /** When the readings in `data` were asked for (`performance.now()`). */
  #asked = 0;
  /** Each card's name, numbered when two have the same and no place, by GPU id. @type {Map<string, string>} */
  #names = new Map();
  /** With two or more cards, where each sits ("PCIEX16_1", "01:00.0"), by GPU id. @type {Map<string, string>} */
  #places = new Map();
  /** Values the user set and hasn't applied, by GPU id: {power_limit: 600, …}. @type {Map<string, Record<string, number | null>>} */
  #drafts = new Map();
  /** What the card took after the last change, or why nothing was written, by GPU id. @type {Map<string, any>} */
  #results = new Map();
  /** Buttons busy now: `<id>:apply`, `<id>:reset`, … @type {Set<string>} */
  #busy = new Set();
  /** "Keep these values?" open now, by GPU id (see `#askKeep`). @type {Map<string, { follow: (s: number | null, asked: number) => void }>} */
  #keeping = new Map();
  /** When this tab last closed one, by GPU id: readings asked for before don't open it again. @type {Map<string, number>} */
  #keptAt = new Map();
  /** GPUs a change is being applied to from this tab now. @type {Set<string>} */
  #applying = new Set();
  /** The parts of each card built with h(), kept while the page is open. @type {Map<string, any>} */
  #parts = new Map();
  /** Each card's thermal map, kept while it reads the same (the map draws anew when it changes). @type {Map<string, { key: string, map: any }>} */
  #maps = new Map();
  /** Each card's temperature, power and core clock over the last minutes, kept while the page is open. @type {Map<string, CardHistory>} */
  #hist = new Map();
  /** The readings of a WireView on a card's cable; followed only while there is one. @type {import('../state.js').Reading[]} */
  #meter = [];
  /** Whether a WireView was looked for: once, when the page opens. */
  #metered = false;
  /** In a narrow window: the strip opened to show the thermal map and every reading. */
  #readingsOpen = false;
  /** The live side whose height is watched. @type {HTMLElement | null} */
  #sideSeen = null;
  /** Apply at start is being saved, and to what. */
  #startSaving = false;
  #startWant = false;
  /** "Apply again after sleep" is being saved, and what it was switched to. */
  #sleepSaving = false;
  #sleepWant = false;
  /** "Needs a newer service", made once. @type {HTMLElement | null} */
  #old = null;

  constructor() {
    super();
    /** @type {string[]} */
    this.route = [];
    /** @type {any} `GET /api/gpu` */
    this.data = null;
    /** Why the cards couldn't be read ('old': the service has no GPU tuning). */
    this.failed = '';
    /** `GET /api/gpu-tune`: undefined until it answered, null while the module is off. @type {any} */
    this.tune = undefined;
    /** Asks the tuning's status again at once. */
    this.tuneNow = () => {};
  }

  connectedCallback() {
    super.connectedCallback();
    guardUnsaved((to) => (to !== 'performance' && [...this.#drafts.keys()].some((id) => this.#pending(id).length) ? t('unsaved') : null), this.life);
    poll(() => this.#refresh(), 1500, this.life);
    this.tuneNow = tunePoll((s) => { this.tune = s; }, this.life).now;
  }

  /* ─── Data ─── */

  /** @returns {any[]} */
  #gpus() {
    return Array.isArray(this.data?.gpus) ? this.data.gpus.filter((g) => isObj(g) && g.id) : [];
  }

  /** @param {string} id */
  #gpu(id) {
    return this.#gpus().find((g) => g.id === id) || null;
  }

  /** The card's name for sentences, with where it sits when there are several ("RTX 3090 · PCIEX16_1"). @param {string} id */
  #name(id) {
    const place = this.#places.get(id);
    const name = this.#names.get(id) || this.#gpu(id)?.name || id;
    return place ? `${name} · ${place}` : name;
  }

  /** The card's name alone, for a title beside its place. @param {string} id */
  #ownName(id) {
    return this.#names.get(id) || this.#gpu(id)?.name || id;
  }

  /** @param {string} id */
  #pending(id) {
    return pendingChanges(this.#gpu(id), this.#drafts.get(id) || {});
  }

  async #refresh() {
    const asked = performance.now();
    let d;
    try { d = await apiMaybe('/api/gpu'); } catch (e) {
      if (!this.data) this.failed = e.message || String(e);
      return;
    }
    if (this.life.aborted) return;
    if (d === null) { this.failed = 'old'; return; }
    this.failed = '';
    this.#setData(d, asked);
  }

  /**
   * A WireView on a card's cable measures its pins where the card doesn't
   * itself: looked for once in the readings, then asked again as the page is
   * while there is one. Nothing asks for the readings otherwise.
   */
  async #findMeter() {
    if (this.#metered || !this.#gpus().some((g) => g.part && !plugOf(g))) return;
    this.#metered = true;
    const ask = async () => {
      const d = await apiMaybe('/api/sensors').catch(() => null);
      const rows = Array.isArray(d?.readings) ? d.readings.filter((/** @type {any} */ r) => isObj(r) && isObj(r.part) && r.part.source === 'WireView') : [];
      if (this.life.aborted || (!rows.length && !this.#meter.length)) return;
      this.#meter = rows;
      this.requestUpdate();
    };
    await ask();
    if (this.#meter.length && !this.life.aborted) poll(ask, 1500, this.life);
  }

  /**
   * New readings, asked for at `asked`: the names, the parts built with h(),
   * and the changes on trial.
   * @param {any} d @param {number} asked
   */
  #setData(d, asked) {
    if (!isObj(d) || !Array.isArray(d.gpus)) return;
    this.data = d;
    this.#asked = asked;
    const gpus = this.#gpus();
    const placeOf = (/** @type {any} */ g) => (gpus.length > 1 && typeof g.place === 'string' ? placeName(g.place) : '');
    const numbered = numberSame(gpus.map((g) => g.name || g.id));
    this.#names = new Map(gpus.map((g, i) => [g.id, placeOf(g) ? g.name || g.id : numbered[i]]));
    this.#places = new Map(gpus.map((g) => [g.id, placeOf(g)]));
    for (const id of [...this.#drafts.keys()]) if (!gpus.some((g) => g.id === id)) this.#drafts.delete(id);
    // The link's health counts from when the page opened, on every card.
    for (const g of gpus) this.#partsOf(g.id).pcie.update(g);
    // Every card's history, so another card chosen has its own.
    const now = Date.now();
    for (const g of gpus) {
      let hist = this.#hist.get(g.id);
      if (!hist) { hist = new CardHistory(); this.#hist.set(g.id, hist); }
      hist.push(g.live, now, boardOf(g.power_detector?.state === 'ok' ? g.power_detector.board : null)?.sensors, partTemps(g));
    }
    this.#followTrials();
    this.#findMeter();
    this.requestUpdate();
  }

  /**
   * A card's parts built with h(): its presets row, the PCIe link's health,
   * Power Detector+ and the card maker's modes.
   * @param {string} id
   */
  #partsOf(id) {
    let p = this.#parts.get(id);
    if (p) return p;
    p = {
      presets: presetBar(id, {
        gpu: () => this.#gpu(id), data: () => this.data, drafts: () => this.#drafts.get(id) || {},
        apply: (preset, button) => this.#applyPreset(id, preset, button), reset: (button) => this.#reset(id, false, button),
        refresh: () => this.#refresh(), name: () => this.#name(id),
      }),
      pcie: pcieBlock(),
      pd: powerDetectorPanel(),
      modes: cardModeRow((modeId, button) => this.#applyMode(id, modeId, button)),
      /** "Run with administrator rights" and where its refusal shows, made once. */
      adminMsg: h('div'),
      admin: undefined,
    };
    p.presets.el.dataset.sec = 'presets';
    p.pcie.el.dataset.sec = 'pcie';
    p.pd.el.dataset.sec = 'power-detector';
    p.modes.el.dataset.sec = 'modes';
    this.#parts.set(id, p);
    return p;
  }

  /** The card's thermal map, the same object while it reads the same. @param {any} g */
  #mapOf(g) {
    const m = gpuMapOf(g);
    if (!m) return null;
    const key = JSON.stringify(m);
    const kept = this.#maps.get(g.id);
    if (kept?.key === key) return kept.map;
    this.#maps.set(g.id, { key, map: m });
    return m;
  }

  /**
   * Saves where the owner found the board's sensors on this card model (the
   * sensor finder of the thermal map); throws with the service's reason.
   * @param {string} id @param {string} model @param {Record<string, string>} placed
   */
  async #savePlacing(id, model, placed) {
    await api.put(`/api/gpu/board-sensors/${enc(model)}`, { placed });
    await this.#refresh();
    toast(t(Object.keys(placed).length ? 'placesSaved' : 'placesForgotten', { name: this.#name(id) }), { kind: 'ok' });
  }

  /* ─── Changes ─── */

  /** `v`: `null` is "no limit" (`takesNoLimit`). @param {string} id @param {string} key @param {number | null} v */
  #setDraft(id, key, v) {
    const c = this.#gpu(id)?.[key];
    const d = { ...(this.#drafts.get(id) || {}) };
    if (sameSetting(v, nowOf(c), c?.step)) delete d[key];
    else d[key] = v;
    if (Object.keys(d).length) this.#drafts.set(id, d); else this.#drafts.delete(id);
    this.#results.delete(id);
    this.requestUpdate();
  }

  /** @param {string} id */
  #revert(id) {
    this.#drafts.delete(id);
    this.requestUpdate();
  }

  /**
   * Runs `fn` with button `key` busy: a kit button through the page's state, an
   * h() button (a preset, a mode) through busy().
   * @param {string} key @param {HTMLButtonElement | null} button @param {string} label @param {() => Promise<void>} fn
   */
  async #run(key, button, label, fn) {
    this.#busy.add(key);
    this.requestUpdate();
    try {
      if (button) await busy(button, fn, label); else await fn();
    } finally {
      this.#busy.delete(key);
      this.requestUpdate();
    }
  }

  /** @param {string} id @param {HTMLButtonElement | null} [button] */
  async #apply(id, button = null) {
    const g = this.#gpu(id);
    const changes = this.#pending(id);
    if (!g || !changes.length) return;
    const kinds = raiseKinds(changes).filter((k) => !storage.get(`gpu.warned.${k}`, false));
    if (kinds.length && !(await this.#confirmRaise(g, changes, kinds))) return;
    await this.#run(`${id}:apply`, button, t('applying'), async () => {
      this.#results.delete(id);
      this.#applying.add(id);
      try {
        const r = await api.put(`/api/gpu/${enc(id)}`, trialBody(changes, this.data));
        this.#drafts.delete(id);
        this.#took(id, r, t('applied'));
        const left = secondsLeft(r?.trial);
        if (left !== null) this.#askKeep(id, left, r);
      } catch (e) {
        this.#results.set(id, { kind: 'bad', heading: t('nothingWritten'), text: e.message });
      } finally {
        this.#applying.delete(id);
      }
    });
  }

  /**
   * Applies one of the card maker's modes: its values become the changes (other
   * values not applied yet are dropped) and are applied like any change, with
   * the same checks and "Keep these values?" trial.
   * @param {string} id @param {string} modeId @param {HTMLButtonElement} button
   */
  async #applyMode(id, modeId, button) {
    const g = this.#gpu(id);
    const mode = Array.isArray(g?.card_modes) ? g.card_modes.find((m) => m?.id === modeId) : null;
    if (!g || !mode) return;
    await this.#applyValues(id, mode, button);
  }

  /**
   * Applies a mode's values (`{ name, values }` with the fields of
   * `PUT /api/gpu/{id}`): a card maker's mode, or a result of the automatic
   * tuning (<cd-gpu-tune>), with the same checks and trial as any change.
   * @param {string} id @param {{ name: string, values: Record<string, number | null> }} mode @param {HTMLButtonElement | null} [button]
   */
  async #applyValues(id, mode, button = null) {
    const g = this.#gpu(id);
    if (!g) return;
    this.#drafts.set(id, modeDraft(g, mode, settingsOf(g)));
    this.#results.delete(id);
    if (!this.#pending(id).length) {
      this.#drafts.delete(id);
      this.requestUpdate();
      toast(t('hasAlready', { what: mode.name, name: this.#name(id) }), { kind: 'ok' });
      return;
    }
    this.requestUpdate();
    await this.#apply(id, button);
  }

  /** Applies a saved preset: the same warnings, trial and answer as Apply. @param {string} id @param {any} p @param {HTMLButtonElement} button */
  async #applyPreset(id, p, button) {
    const g = this.#gpu(id);
    if (!g) return;
    if (this.#pending(id).length && !(await confirmDialog({
      title: t('applyPreset.title', { name: p.name }),
      message: t('applyPreset.text'),
      confirm: t('applyPreset.confirm', { name: p.name }), danger: false,
    }))) return;
    const changes = pendingChanges(g, presetDraft(g, p.values));
    const kinds = raiseKinds(changes).filter((k) => !storage.get(`gpu.warned.${k}`, false));
    if (kinds.length && !(await this.#confirmRaise(g, changes, kinds))) return;
    await this.#run(`${id}:preset`, button, t('applying'), async () => {
      this.#results.delete(id);
      this.#applying.add(id);
      try {
        const r = await api.post(`/api/gpu/${enc(id)}/presets/${enc(p.id)}/apply`, isObj(this.data?.trials) ? { confirm_s: CONFIRM_S } : undefined);
        this.#drafts.delete(id);
        this.#took(id, r, t('presetApplied', { name: p.name }));
        const left = secondsLeft(r?.trial);
        if (left !== null) this.#askKeep(id, left, r);
      } catch (e) {
        this.#results.set(id, { kind: 'bad', heading: t('nothingWritten'), text: e.message });
      } finally {
        this.#applying.delete(id);
      }
    });
  }

  /** @param {string} id @param {boolean} factory @param {HTMLButtonElement | null} [button] */
  async #reset(id, factory, button = null) {
    const g = this.#gpu(id);
    if (!g) return;
    const name = this.#name(id);
    const ok = await confirmDialog(factory ? {
      title: t('amdReset.title'),
      message: t('amdReset.text', { name }),
      confirm: t('amdReset.confirm'),
    } : {
      title: t('reset.title', { name }),
      message: t('reset.text'),
      confirm: t('reset.confirm'), danger: false,
    });
    if (!ok) return;
    await this.#run(`${id}:reset`, button, t('resetting'), async () => {
      this.#results.delete(id);
      try {
        const r = await api.post(`/api/gpu/${enc(id)}/reset`, factory ? { factory: true } : undefined);
        this.#drafts.delete(id);
        this.#took(id, r, factory ? t('resetDone') : t('defaultsWritten'));
      } catch (e) {
        this.#results.set(id, { kind: 'bad', heading: t('nothingReset'), text: e.message });
      }
    });
  }

  /** Tries the failed write-back again at once. @param {string} id */
  async #retryRevert(id) {
    await this.#run(`${id}:retry`, null, '', async () => {
      try {
        const r = await api.post(`/api/gpu/${enc(id)}/revert`);
        this.#took(id, r, t('backBefore'));
      } catch (e) {
        toast(t('cardSays', { name: this.#name(id), error: e.message }), { kind: 'error' });
      }
    });
    this.#refresh();
  }

  /** Stops trying: the card keeps what it has now, and nothing is saved for start. @param {string} id */
  async #leaveAsIs(id) {
    await this.#run(`${id}:leave`, null, '', async () => {
      try {
        const asked = performance.now();
        const d = await api.post(`/api/gpu/${enc(id)}/keep`);
        if (!this.life.aborted) this.#setData(d, asked);
      } catch (e) {
        toast(t('cardSays', { name: this.#name(id), error: e.message }), { kind: 'warn' });
        this.#refresh();
      }
    });
  }

  /** Keeps the stock clocks the service put back by itself: their saved values are forgotten. @param {string} id */
  async #keepStock(id) {
    await this.#run(`${id}:stock`, null, '', async () => {
      try {
        const asked = performance.now();
        const d = await api.post(`/api/gpu/${enc(id)}/keep-stock`);
        if (!this.life.aborted) this.#setData(d, asked);
      } catch (e) {
        toast(t('cardSays', { name: this.#name(id), error: e.message }), { kind: 'warn' });
        this.#refresh();
      }
    });
  }

  /**
   * Values made with another driver or card, answered "Apply anyway": the
   * driver now counts as theirs; the saved values then go on through the page's
   * change on trial (a profile's preset goes on by itself).
   * @param {string} id @param {NonNullable<ReturnType<typeof stockBack>>} n
   */
  async #acceptDriver(id, n) {
    await this.#run(`${id}:accept`, null, '', async () => {
      try {
        const asked = performance.now();
        const d = await api.post(`/api/gpu/${enc(id)}/accept-driver`);
        if (!this.life.aborted) this.#setData(d, asked);
      } catch (e) {
        toast(t('cardSays', { name: this.#name(id), error: e.message }), { kind: 'warn' });
        this.#refresh();
        return;
      }
      if (!n.preset && Object.keys(n.values).length) await this.#applyValues(id, { name: t('yourValues'), values: n.values });
    });
  }

  /**
   * "Re-run the confirmation": the tuning result that holds the values is
   * confirmed again with the driver now (Tune automatically shows it).
   * @param {string} id @param {{ record_id: string, goal: string }} c
   */
  async #reconfirm(id, c) {
    await this.#run(`${id}:reconfirm`, null, '', async () => {
      try {
        await api.post('/api/gpu-tune/start', { card: id, goal: c.goal, confirm: c.record_id });
        toast(t('confirmRuns', { name: this.#name(id) }), { kind: 'ok' });
      } catch (e) {
        toast(t('cardSays', { name: this.#name(id), error: e.message }), { kind: 'warn' });
      }
    });
  }

  /**
   * Values made with another driver or card: not applied by themselves. Apply
   * anyway, re-run the confirmation (when the tuning found them), or keep stock.
   * @param {string} id @param {NonNullable<ReturnType<typeof stockBack>>} n
   */
  #driverNote(id, n) {
    const text = [n.preset ? t('other.preset', { preset: n.preset }) : t('other.yours'), t('other.why'), n.confirm ? t('other.answer') : t('other.answerModule')].join(' ');
    return html`<cd-note tone="warn" live data-role="driver-changed" heading=${n.heading} text=${text}>
      <div class="gpu-note-actions">
        <cd-button small primary label=${t('applyAnyway')} data-role="accept-driver" busy-label=${t('applying')} ?busy=${this.#busy.has(`${id}:accept`)}
          @click=${() => this.#acceptDriver(id, n)}></cd-button>
        ${n.confirm ? html`<cd-button small label=${t('reconfirm')} data-role="reconfirm" busy-label=${t('starting')} ?busy=${this.#busy.has(`${id}:reconfirm`)}
          @click=${() => this.#reconfirm(id, /** @type {{ record_id: string, goal: string }} */ (n.confirm))}></cd-button>` : nothing}
        <cd-button small label=${t('keepStock')} data-role="keep-stock" busy-label=${t('saving')} ?busy=${this.#busy.has(`${id}:stock`)} @click=${() => this.#keepStock(id)}></cd-button>
      </div>
    </cd-note>`;
  }

  /**
   * Stock clocks put back by the service itself after a driver reset, a wake,
   * a lost card or an unclean end: why, and "Apply again" (through the page's
   * own warnings and "Keep these values?") or "Keep stock". After a voltage
   * above stock there is no "Apply again": the same values would do it again.
   * @param {string} id @param {NonNullable<ReturnType<typeof stockBack>>} n
   */
  #stockBackNote(id, n) {
    if (n.cause === 'driver_changed') return this.#driverNote(id, n);
    const voltage = n.cause === 'voltage_above';
    const again = n.restored && !voltage && Object.keys(n.values).length > 0;
    const why = n.cause === 'emergency' ? t('back.asked')
      : n.cause === 'driver_install' || n.cause === 'device_restart' ? t('back.restart') : t('back.limitGone');
    const text = [
      sentence(n.detail),
      ...(!n.restored ? [sentence(n.error), t('back.failed')] : voltage ? [t('back.voltage')] : [why, again ? t('back.again') : t('back.done')]),
    ].filter(Boolean).join(' ');
    return html`<cd-note tone=${n.restored ? 'warn' : 'bad'} live data-role="stock-back" heading=${n.heading} text=${text}>
      <div class="gpu-note-actions">
        ${again ? html`<cd-button small primary label=${t('applyAgain')} data-role="apply-again" busy-label=${t('applying')} ?busy=${this.#busy.has(`${id}:apply`)}
          @click=${() => this.#applyValues(id, { name: t('yourValues'), values: n.values })}></cd-button>` : nothing}
        ${n.restored
          ? html`<cd-button small label=${t('keepStock')} data-role="keep-stock" busy-label=${t('saving')} ?busy=${this.#busy.has(`${id}:stock`)} @click=${() => this.#keepStock(id)}></cd-button>`
          : html`<cd-button small icon="reset" label=${t('resetCard')} busy-label=${t('resetting')} ?busy=${this.#busy.has(`${id}:reset`)} @click=${() => this.#reset(id, false)}></cd-button>`}
      </div>
    </cd-note>`;
  }

  /**
   * Shows what the card took and the card as read afterwards.
   * @param {string} id @param {any} answer @param {string} title
   */
  #took(id, answer, title) {
    const lines = resultLines(answer);
    const kind = lines.some((l) => l.kind === 'bad') ? 'bad' : lines.some((l) => l.kind === 'warn') ? 'warn' : 'ok';
    this.#results.set(id, { kind, heading: lines.length ? t('tookHeading', { title }) : t('tookNothing', { title }), lines });
    if (isObj(answer?.gpu) && Array.isArray(this.data?.gpus)) {
      this.data = { ...this.data, gpus: this.data.gpus.map((x) => (x.id === id ? answer.gpu : x)) };
    }
    toast(kind === 'ok' ? t('took', { title, name: this.#name(id) }) : t('seeTook', { name: this.#name(id) }), { kind: kind === 'ok' ? 'ok' : 'warn' });
    this.requestUpdate();
  }

  /** Before the first raise of each kind (unless the user said not to ask again). */
  #confirmRaise(g, changes, kinds) {
    return new Promise((resolve) => {
      let answer = false;
      const quiet = h('input', { type: 'checkbox' });
      const raised = changes.filter((c) => c.raise);
      const cancel = btn(t('cancel'), () => dlg.close());
      cancel.autofocus = true;
      const what = listText(kinds.map((k) => RAISE_WARNING[k].title()));
      const up = kinds.every((k) => k === 'power' || k === 'clocks');
      const dlg = openDialog({
        // Power and clocks go up; the voltage and cooling may go either way.
        heading: up ? t('raise.up', { what }) : t('raise.change', { what }),
        body: h('div', { class: 'stack' },
          h('ul', { class: 'gpu-results' }, raised.map((c) => h('li', {}, `${c.label}: ${fmtValue(c.from, c.key, g[c.key])} → ${fmtValue(c.to, c.key, g[c.key])}`))),
          ...kinds.flatMap((k) => RAISE_WARNING[k].text().map((x) => h('p', { class: 'dlg-text' }, x))),
          h('p', { class: 'dlg-text' }, t('raise.last')),
          h('label', { class: 'gpu-quiet' }, quiet, h('span', {}, t('raise.quiet')))),
        footer: [cancel, btn(t('applyTo', { name: this.#name(g.id) }), () => { answer = true; dlg.close(); }, { primary: true })],
        onClose: () => {
          if (answer && quiet.checked) for (const k of kinds) storage.set(`gpu.warned.${k}`, true);
          resolve(answer);
        },
      });
    });
  }

  /* ─── Keep these values? ─── */

  /**
   * "Keep these values?" for the change on trial on GPU `id`. Unless it is kept in
   * time the service writes back the values from before by itself, like a display
   * resolution change nobody confirms, so values that black out the screen or
   * hang the PC undo themselves. Escape and × go back at once. The service keeps
   * the time: the dialog follows `trials` in the readings (see `#followTrials`),
   * so keeping or undoing the change in another tab closes it here too.
   * @param {string} id
   * @param {number} left  Seconds left.
   * @param {any} [answer]  The change's answer: what the card took.
   */
  #askKeep(id, left, answer) {
    const open = this.#keeping.get(id);
    if (open) { open.follow(left, performance.now()); return; }
    const name = () => this.#name(id);
    const opened = performance.now();
    let deadline = opened + left * 1000;
    let settled = false;
    let due = false;
    const lines = answer ? resultLines(answer) : [];
    const count = h('strong', {});
    const text = h('p', { class: 'dlg-text', id: uid('dlgt') });
    // The seconds left stand in an element of their own, which counts down.
    const [before, after] = t('goingBackIn', { time: '\n' }).split('\n');
    const counting = () => fill(text, before, count, after);
    const keepBtn = btn(t('keep'), () => settle(keepIt), { primary: true });
    const backBtn = btn(t('goBack'), () => settle(goBack));
    // Enter goes back, as Windows' own "Keep these display settings?" does.
    backBtn.autofocus = true;
    const dlg = openDialog({
      heading: t('keepThese'),
      body: h('div', { class: 'stack' },
        lines.length
          ? h('ul', { class: 'gpu-results' }, lines.map((l) => h('li', { class: l.kind }, l.text)))
          : h('p', { class: 'dlg-text' }, t('changeWaits', { name: name() })),
        text,
        h('p', { class: 'help' }, t('justWait'))),
      footer: [backBtn, keepBtn],
      onCancel: () => { settle(goBack); return false; },
      onClose: () => {
        clearInterval(timer);
        settled = true;
        this.#keeping.delete(id);
        this.#keptAt.set(id, performance.now());
      },
    });
    dlg.updateComplete.then(() => dlg.dialog?.setAttribute('aria-describedby', text.id));
    counting();
    const tick = () => {
      const s = Math.ceil((deadline - performance.now()) / 1000);
      if (s > 0) { count.textContent = `${s} s`; return; }
      if (due) return;
      // The service writes the values back now: the readings show when it's done.
      due = true;
      fill(text, t('goingBackNow'));
      this.#refresh();
    };
    const timer = setInterval(tick, 250);
    tick();

    /**
     * The readings, asked for at `asked`: the seconds left, or null once no change
     * waits (kept or undone in another tab, or undone when the time ran out).
     * @param {number | null} s
     * @param {number} asked
     */
    const follow = (s, asked) => {
      if (settled || asked < opened) return;
      if (s !== null) {
        deadline = asked + s * 1000;
        // Another change joined the trial: its time starts again.
        if (due && s > 1) { due = false; counting(); tick(); }
        return;
      }
      settled = true;
      if (revertFailure(this.data, id)) toast(t('notKeptFailed', { name: name() }), { kind: 'error' });
      else if (deadline - performance.now() < 1500) {
        toast(t('notKept', { name: name() }), { kind: 'warn' });
        // What the card took then is no longer what it has.
        this.#results.delete(id);
        this.requestUpdate();
      }
      dlg.close();
    };
    this.#keeping.set(id, { follow });

    /** @param {() => Promise<void>} fn */
    async function settle(fn) {
      if (settled) return;
      settled = true;
      keepBtn.disabled = true;
      backBtn.disabled = true;
      try { await fn(); } finally { dlg.close(); }
    }

    const keepIt = () => this.#keep(id);
    const goBack = () => this.#goBack(id);
  }

  /** Keeps the change on trial on GPU `id`: its values are saved. @param {string} id */
  async #keep(id) {
    try {
      const asked = performance.now();
      const d = await api.post(`/api/gpu/${enc(id)}/keep`);
      toast(t('kept', { name: this.#name(id) }), { kind: 'ok' });
      // The answer is the readings, with the values now saved.
      if (!this.life.aborted) this.#setData(d, asked);
    } catch (e) {
      // Undone meanwhile (the time ran out) or kept already, in another tab.
      toast(t('cardSays', { name: this.#name(id), error: e.message }), { kind: 'warn' });
      this.#refresh();
    }
  }

  /** Puts the values from before the change on trial back on GPU `id`. @param {string} id */
  async #goBack(id) {
    try {
      const r = await api.post(`/api/gpu/${enc(id)}/revert`);
      if (!this.life.aborted) this.#took(id, r, t('backBefore'));
    } catch (e) {
      toast(t('cardSays', { name: this.#name(id), error: e.message }), { kind: 'warn' });
      this.#refresh();
    }
  }

  /**
   * Follows the changes on trial in the readings: "Keep these values?" closes once
   * its change no longer waits, and opens for a change this tab didn't make (in
   * another tab, or before the page was reloaded), whichever card shows. Only on
   * this PC: other computers can't keep or undo a change.
   */
  #followTrials() {
    const data = this.data;
    for (const [id, k] of this.#keeping) k.follow(secondsLeft(data?.trials?.[id]), this.#asked);
    if (!isObj(data?.trials) || !onThisPc()) return;
    for (const [id, t] of Object.entries(data.trials)) {
      const left = secondsLeft(t);
      if (left === null || left < 1 || this.#keeping.has(id) || this.#applying.has(id) || !this.#gpu(id)) continue;
      if (this.#asked > (this.#keptAt.get(id) ?? -Infinity)) this.#askKeep(id, left);
    }
  }

  /* ─── Apply at start ─── */

  /** @param {boolean} on @param {any} sw  The switch. */
  async #setStart(on, sw) {
    // While it saves the switch takes no other change (it isn't disabled: a
    // disabled control drops the keyboard focus).
    if (this.#startSaving) { sw.checked = !on; return; }
    this.#startSaving = true;
    this.#startWant = on;
    try {
      const asked = performance.now();
      const d = await api.put('/api/gpu', { apply_at_start: on });
      toast(on ? t('startOnToast') : t('startOffToast'), { kind: 'ok' });
      this.#setData(d, asked);
    } catch (e) {
      sw.checked = !on;
      toast(t('startFailed', { error: e.message }), { kind: 'error' });
    } finally {
      this.#startSaving = false;
      this.requestUpdate();
    }
  }

  /** @param {boolean} on @param {any} sw  The switch of "Apply again after sleep". */
  async #setAfterSleep(on, sw) {
    if (this.#sleepSaving) { sw.checked = !on; return; }
    this.#sleepSaving = true;
    this.#sleepWant = on;
    try {
      const asked = performance.now();
      const d = await api.put('/api/gpu', { apply_after_sleep: on });
      toast(on ? t('sleepOnToast') : t('sleepOffToast'), { kind: 'ok' });
      this.#setData(d, asked);
    } catch (e) {
      sw.checked = !on;
      toast(t('sleepFailed', { error: e.message }), { kind: 'error' });
    } finally {
      this.#sleepSaving = false;
      this.requestUpdate();
    }
  }

  /** When Candela starts, for every card, with what card `g` gets then. @param {any} g */
  #startPanel(g) {
    const saved = savedText(g);
    const on = this.#startSaving ? this.#startWant : !!this.data?.apply_at_start;
    const names = startBlocked(this.data);
    const skipped = typeof this.data?.start_skipped === 'string' && this.data.start_skipped ? this.data.start_skipped : '';
    // A change Candela didn't see to its end (it was stopped during a trial): the values from before went back at this start.
    const restored = typeof this.data?.journal_restored === 'string' ? this.data.journal_restored : '';
    const sleepOn = this.#sleepSaving ? this.#sleepWant : !!this.data?.apply_after_sleep;
    // What "Apply again after sleep" did after the last wake.
    const afterSleep = typeof this.data?.after_sleep?.text === 'string' ? this.data.after_sleep : null;
    const guard = startGuard(this.data);
    const startHelp = [
      t('start.help'),
      guard.delayS !== null && guard.windowS !== null ? t('start.wait', { delay: guard.delayS, window: guard.windowS }) : '',
      guard.switchFile ? t('start.file', { file: guard.switchFile }) : '',
    ].filter(Boolean).join(' ');
    const sleepHelp = [t('sleep.help'), guard.delayS !== null ? t('sleep.delay', { delay: guard.delayS }) : ''].filter(Boolean).join(' ');
    return html`<cd-section class="gpu-start" data-sec="start" level="3" heading=${t('whenStarts')} description=${t('everyCard')}
      .help=${[t('oneProgram'), t('aboutProgramsText')]}>
      <cd-switch label=${t('applyAtStart')} .checked=${live(on)} aria-disabled=${this.#startSaving ? 'true' : nothing}
        help=${startHelp}
        @change=${(/** @type {any} */ e) => this.#setStart(e.target.checked, e.target)}></cd-switch>
      <cd-switch label=${t('afterSleep')} data-role="after-sleep" .checked=${live(sleepOn)} aria-disabled=${this.#sleepSaving ? 'true' : nothing}
        help=${sleepHelp}
        @change=${(/** @type {any} */ e) => this.#setAfterSleep(e.target.checked, e.target)}></cd-switch>
      ${afterSleep ? html`<cd-note tone=${afterSleep.applied ? 'ok' : 'warn'} data-role="after-sleep-note" text=${`${gpuSaid(afterSleep.text)}.`}></cd-note>` : nothing}
      ${guard.off && !on ? html`<cd-note tone="bad" data-role="start-off" heading=${t('startSwitchedOff')} text=${`${t('start.offWhy', { why: guard.off.reason })} ${t('start.offCheck')}`}></cd-note>` : nothing}
      ${guard.switchOn ? html`<cd-note tone="warn" data-role="start-switch" text=${t('start.none', { why: guard.switchOn })}></cd-note>`
        : skipped ? html`<cd-note tone="warn" text=${t('start.skipped', { why: gpuSaid(skipped) })}></cd-note>` : nothing}
      ${guard.unclean > 0 && on && !guard.off ? html`<cd-note tone="warn" data-role="start-unclean" text=${t('start.unclean')}></cd-note>` : nothing}
      ${restored ? html`<cd-note tone="warn" text=${gpuSaid(restored)}></cd-note>` : nothing}
      <p class="help" data-role="start-saved">${on
        ? saved ? t('start.gets', { name: this.#name(g.id), saved }) : t('start.keeps', { name: this.#name(g.id) })
        : saved ? t('start.saved', { name: this.#name(g.id), saved }) : t('start.nothing', { name: this.#name(g.id) })}</p>
      ${names.length ? html`<cd-note tone="warn" text=${t('start.admin', { cards: names.join(', ') })}></cd-note>` : nothing}
    </cd-section>`;
  }


  /* ─── GPU to stock ─── */

  /**
   * "GPU to stock": every card's clocks back to stock now (`POST /api/gpu/stock`),
   * after asking; what each card did, in a toast.
   * @param {any} button  The kit button.
   */
  async #toStock(button) {
    const ok = await confirmDialog({
      title: t('stock.title'),
      message: t('stock.text'),
      confirm: t('toStock'),
    });
    if (!ok) return;
    await button.run(async () => {
      try {
        const r = await api.post('/api/gpu/stock');
        const cards = Array.isArray(r?.cards) ? r.cards : [];
        const bad = cards.filter((/** @type {any} */ c) => !c?.ok);
        if (bad.length) toast(t('notBack', { cards: bad.map((/** @type {any} */ c) => `${c.name || c.id}${c.error ? ` (${gpuSaid(c.error)})` : ''}`).join(', ') }), { kind: 'error' });
        else toast(t('allStock'), { kind: 'ok' });
      } catch (e) {
        toast(t('stockFailed', { error: e.message }), { kind: 'error' });
      }
      this.tuneNow();
      await this.#refresh();
    });
  }

  /* ─── Addresses ─── */

  /** The card on show: its id, '' for none yet, null when the address names none there is. */
  #selected() {
    const gpus = this.#gpus();
    const id = this.route[0] || '';
    if (id) return gpus.some((g) => g.id === id) ? id : null;
    return gpus.length === 1 ? gpus[0].id : '';
  }

  /**
   * The tab on show: the address's second part; for anything else (the old
   * Overview's address too) Tune automatically, or Set by hand while the
   * tuning module is off.
   */
  #tab() {
    const tab = this.route[1] || '';
    if (TABS.some((x) => x.value === tab)) return tab;
    return this.tune === null || (this.tune === undefined && tuneInstalled() === false) ? 'manual' : 'tuning';
  }

  /** The address of card `id`'s tab `tab` (none: the card as it opens). @param {string} id @param {string} [tab] */
  #href(id, tab = '') {
    return `#/performance/${enc(id)}${tab ? `/${tab}` : ''}`;
  }

  willUpdate() {
    if (!this.data) return;
    const gpus = this.#gpus();
    const id = this.route[0] || '';
    // #/performance opens the card seen last.
    if (!id && gpus.length > 1) {
      const last = storage.get(LAST_KEY, '');
      const pick = gpus.some((g) => g.id === last) ? last : gpus[0].id;
      location.replace(`#/performance/${enc(pick)}`);
      return;
    }
    const sel = this.#selected();
    if (sel) {
      if (id) storage.set(LAST_KEY, sel);
      const g = this.#gpu(sel);
      const p = this.#partsOf(sel);
      const failed = revertFailure(this.data, sel);
      p.pd.update(g);
      p.modes.update(g, settingsOf(g), !!failed || this.#applying.has(sel) || ['power_limit', 'core_offset', 'mem_offset'].some((k) => g[k]?.supported && !g[k]?.writable));
      p.presets.update(g);
    }
  }

  updated() {
    const tab = TABS.find((x) => x.value === this.route[1]);
    setTitle(this.#selected() && tab ? t('docTitle', { tab: t(tab.word) }) : t('docTitleOnly'));
    // Its height, for where it stops as the page scrolls (gpu.css).
    const side = /** @type {HTMLElement | null} */ (this.querySelector('.gpu-side'));
    if (side && side !== this.#sideSeen) {
      this.#sideSeen = side;
      watchSize(side, () => side.style.setProperty('--gpu-side-h', `${side.offsetHeight}px`), this.life);
    }
  }

  /* ─── The page ─── */

  render() {
    const page = (/** @type {unknown} */ body, /** @type {unknown} */ actions = null) => html`<cd-page heading=${t('title')} .actions=${actions}>${body}</cd-page>`;
    if (this.failed === 'old') {
      this.#old ??= needsNewer(t('gpuTuning'));
      return page(this.#old);
    }
    if (!this.data) {
      return page(this.failed
        ? html`<cd-note tone="bad" heading=${t('readFailed')} text=${this.failed}></cd-note>`
        : html`<p class="help" role="status">${t('reading')}</p>`);
    }
    const gpus = this.#gpus();
    const notes = Array.isArray(this.data?.notes) ? this.data.notes.filter(Boolean).map((/** @type {any} */ n) => gpuSaid(n)) : [];
    if (!gpus.length) {
      return page(html`<cd-empty heading=${t('none')} text=${notes.length ? t('noneNotes', { notes: notes.join('; ') }) : t('noneText')}></cd-empty>`);
    }
    const sel = this.#selected();
    const g = sel ? this.#gpu(sel) : null;
    const notListed = notes.length ? html`<p class="help gpu-missing">${t('notListed', { notes: notes.join('; ') })}</p>` : nothing;
    const detail = g
      ? this.#card(g)
      : sel === null
        ? html`<cd-empty heading=${t('missing')} text=${t('missingText')}
            .actions=${html`<cd-button label=${t('allCards')} href="#/performance"></cd-button>`}></cd-empty>`
        : nothing;
    return page(html`<div class="gpu-solo">${detail}${notListed}</div>`, gpus.length > 1 ? this.#chooser(gpus, sel) : null);
  }

  /**
   * With several cards, the one on show is chosen in a menu in the page's head:
   * the button names it and its state; each card in the menu has its model,
   * "Demo" or its vendor, its state and its temperature and power, and leads
   * to it on the tab on show.
   * @param {any[]} gpus @param {string | null} sel
   */
  #chooser(gpus, sel) {
    const tab = TABS.some((x) => x.value === this.route[1]) ? this.route[1] : '';
    const entries = chooserEntries(gpus, this.data, this.tune, {
      name: (id) => this.#ownName(id), pending: (id) => this.#pending(id).length, vendor: vendorOf,
    });
    const on = entries.find((e) => e.id === sel);
    const onPlace = on ? this.#places.get(on.id) : '';
    /** @type {import('../kit/menu.js').MenuItem[]} */
    const items = [
      { group: t('cards') },
      ...entries.map((e) => ({
        label: e.short, detail: [this.#places.get(e.id), e.text, e.live].filter(Boolean).join(' · '), value: e.id, radio: true, checked: e.id === sel, href: this.#href(e.id, tab),
        dot: /** @type {'ok' | 'warn' | 'bad' | undefined} */ (e.state.tone === 'bad' ? 'bad' : e.state.tone === 'warn' || e.pending ? 'warn' : e.state.tone === 'ok' ? 'ok' : undefined),
      })),
    ];
    return html`<cd-menu class="gpu-chooser" label=${t('cards')} placement="bottom-end" .items=${items}>
      <button type="button" class="gpu-chooser-btn" data-role="chooser" data-state=${on?.state.key ?? nothing}
        aria-label=${on ? t('chooser', { name: onPlace ? `${on.name} · ${onPlace}` : on.name, state: on.text }) : t('cards')}>${icon('k-gpu', 'gpu-chooser-icon')}<span class="gpu-chooser-name">${on?.short ?? t('cards')}${onPlace
        ? html`<span class="gpu-chooser-place"> · ${onPlace}</span>` : nothing}</span><span
        class="gpu-chooser-state">${on?.text ?? ''}</span>${icon('down', 'gpu-chooser-caret')}</button>
    </cd-menu>`;
  }

  /**
   * One card: the live side on the left (a strip on top in a narrow window),
   * the notices that need an answer and the tabs on the right.
   * @param {any} g
   */
  #card(g) {
    const id = g.id;
    const tab = this.#tab();
    const key = id.replace(/[^\w-]/g, '_');
    const nameId = `gpu-name-${key}`;
    const panelId = `gpu-panel-${key}`;
    const pending = this.#pending(id).length;
    const tcard = tuneCardOf(this.tune, id);
    const running = this.tune?.live?.card_id === id && ['starting', 'running', 'cooling'].includes(this.tune?.live?.state);
    const items = TABS.map((x) => ({
      value: x.value,
      sep: x.sep,
      href: this.#href(id, x.value),
      label: x.value === 'manual' && pending ? html`${t(x.word)} <span class="gpu-tab-count" title=${t('notApplied', { n: pending })}>${pending}</span>`
        : x.value === 'tuning' && (running || tcard?.proposal) ? html`${t(x.word)} <span class="gpu-dot" data-state=${tcard?.proposal ? 'attention' : 'trial'}
          title=${tcard?.proposal ? t('proposalWaits') : t('runs')}></span>`
          : t(x.word),
    }));
    return html`<article class="gpu-card" data-gpu=${id} data-tab=${tab} aria-labelledby=${nameId}>
      <div class="gpu-two">
        ${this.#side(g, nameId, tab)}
        <div class="gpu-work">
          ${this.#notices(g, tab)}
          <cd-tabs class="gpu-tabs" look="line" panel=${panelId} label=${this.#name(id)} .items=${items} .value=${tab}></cd-tabs>
          <div class="gpu-panel" id=${panelId}>${tab === 'tuning' ? this.#tuningTab(g)
            : tab === 'presets' ? this.#presetsTab(g)
              : tab === 'bench' ? html`<cd-gpu-bench data-sec="bench" card=${id} ?busy=${!!this.tune?.live && GOING.has(this.tune.live.state)}></cd-gpu-bench>`
                : tab === 'start' ? this.#startTab(g)
                  : this.#manualTab(g)}</div>
        </div>
      </div>
    </article>`;
  }

  /* ─── The live side ─── */

  /**
   * What the card does now: its name and facts, what is on it (with GPU to
   * stock and what Apply would change), the main readings with their last
   * minutes, the temperatures with the thermal map, and the power plug's pins. In a narrow window the
   * name, the main readings small and "On the card" stay in view, and
   * "Readings" opens the rest.
   * @param {any} g @param {string} nameId @param {string} tab
   */
  #side(g, nameId, tab) {
    const id = g.id;
    const map = this.#mapOf(g);
    const hist = this.#hist.get(id);
    const now = Date.now();
    const open = this.#readingsOpen;
    const here = onThisPc();
    const moreId = `gpu-side-more-${id.replace(/[^\w-]/g, '_')}`;
    const stock = html`<cd-button class="gpu-stock" small icon="reset" data-role="gpu-stock" label=${t('toStock')} busy-label=${t('toStockBusy')}
      ?disabled=${!here} title=${here ? t('toStockTitle') : t('onlyHere')}
      @click=${(/** @type {Event} */ e) => this.#toStock(e.currentTarget)}></cd-button>`;
    return html`<aside class="gpu-side" data-sec="live" aria-label=${t('theCard')} ?data-open=${open}>
      <header class="gpu-head" data-sec="head">
        <div class="gpu-id">
          <h2 class="gpu-name" id=${nameId} title=${this.#name(id)}>${this.#ownName(id)}${this.#places.get(id)
            ? html`<span class="gpu-name-place"> · ${this.#places.get(id)}</span>` : nothing}</h2>
          <p class="gpu-meta"><span>${vendorOf(g) || 'GPU'}</span>${g.driver_version
            ? html`<span>${t('driver', { version: g.driver_version })}</span>` : nothing}${g.experimental
            ? html`<cd-badge tone="warn" title=${t('experimentalTitle')}>${t('experimental')}</cd-badge>` : nothing}${g.backend === 'demo'
            ? html`<cd-badge title=${t('demoTitle')}>${t('demo')}</cd-badge>` : nothing}</p>
        </div>
        ${stripNumbers(g, hist, now)}
        <cd-button class="gpu-strip-toggle" data-role="readings" small ghost icon=${open ? 'up' : 'down'} label=${open ? t('less') : t('readings')}
          full-label=${open ? t('lessFull') : t('readingsFull')} .pressed=${open} aria-controls=${moreId}
          @click=${() => { this.#readingsOpen = !this.#readingsOpen; this.requestUpdate(); }}></cd-button>
      </header>
      ${onCardPanel(g, this.data, this.tune, {
        changes: this.#pending(id), stock, startHref: this.#href(id, 'start'), manualHref: tab === 'manual' ? '' : this.#href(id, 'manual'),
      })}
      <div class="gpu-side-more" id=${moreId}>
        ${nowPanel(g, hist, now)}
        ${heatPanel(g, hist, now, map ? html`<div class="gpu-heat" data-sec="map" role="group" aria-label=${t('thermalMap')}><cd-gpu-map .map=${map} card=${g.power_detector?.card ?? g.name}
          .savePlacing=${map.boardLayout && map.model ? (/** @type {Record<string, string>} */ placed) => this.#savePlacing(id, /** @type {string} */ (map.model), placed) : null}></cd-gpu-map></div>` : nothing)}
        ${plugPanel(g, this.#meter)}
      </div>
    </aside>`;
  }

  /**
   * What needs an answer on this card, on every tab, most urgent first: a
   * write-back of a change on trial the driver didn't take, stock clocks the
   * service put back by itself (or values made with another driver), a change
   * on trial, a crash with tuned values on, Apply at start switched off; then
   * what the card took after the last change.
   * @param {any} g @param {string} tab
   */
  #notices(g, tab) {
    const id = g.id;
    /** @type {unknown[]} */
    const out = [];
    const back = stockBack(this.data, id);
    if (back) out.push(this.#stockBackNote(id, back));
    const failed = revertFailure(this.data, id);
    if (failed) {
      out.push(html`<cd-note tone="bad" live data-role="revert-failed" heading=${t('revertFailed')}
        text=${[t('mayHaveTried'), sentence(failed.error), failed.retryIn !== null ? t('triesAgain', { n: failed.tries }) : t('gaveUp', { n: failed.tries })].join(' ')}>
        <div class="gpu-note-actions">
          <cd-button small primary icon="reset" label=${t('tryAgain')} busy-label=${t('trying')} ?busy=${this.#busy.has(`${id}:retry`)} @click=${() => this.#retryRevert(id)}></cd-button>
          <cd-button small label=${t('leaveAsIs')} busy-label=${t('saving')} ?busy=${this.#busy.has(`${id}:leave`)} @click=${() => this.#leaveAsIs(id)}></cd-button>
        </div>
      </cd-note>`);
    }
    const left = secondsLeft(this.data?.trials?.[id]);
    if (left !== null && !failed) {
      const here = onThisPc();
      out.push(html`<cd-note tone="warn" data-role="trial" heading=${t('onTrial')}
        text=${[t('trialLeft', { s: Math.max(0, Math.ceil(left)) }), here ? '' : t('trialOnlyHere')].filter(Boolean).join(' ')}>
        ${here && !this.#keeping.has(id) ? html`<div class="gpu-note-actions">
          <cd-button small primary icon="check" label=${t('keep')} data-role="trial-keep" busy-label=${t('keeping')} ?busy=${this.#busy.has(`${id}:keep`)}
            @click=${() => this.#run(`${id}:keep`, null, '', () => this.#keep(id))}></cd-button>
          <cd-button small label=${t('goBack')} data-role="trial-back" busy-label=${t('goingBack')} ?busy=${this.#busy.has(`${id}:back`)}
            @click=${() => this.#run(`${id}:back`, null, '', () => this.#goBack(id))}></cd-button>
        </div>` : nothing}
      </cd-note>`);
    }
    const proposal = tuneCardOf(this.tune, id)?.proposal;
    if (proposal && tab !== 'tuning') {
      out.push(html`<cd-note tone="warn" data-role="crash-proposal" heading=${t('crashed')} text=${gpuSaid(proposal.text)}>
        <div class="gpu-note-actions"><cd-button small primary href=${this.#href(id, 'tuning')} label=${t('seeProposal')}></cd-button></div>
      </cd-note>`);
    }
    const guard = startGuard(this.data);
    if (guard.off && cardState(g, this.data, this.tune).why === START_OFF && tab !== 'start') {
      out.push(html`<cd-note tone="bad" data-role="start-off-head" heading=${t('startOff')}
        text=${t('start.offWhy', { why: guard.off.reason })}>
        <div class="gpu-note-actions"><cd-button small href=${this.#href(id, 'start')} label=${t('whenStarts')}></cd-button></div>
      </cd-note>`);
    }
    const r = this.#results.get(id);
    if (r) {
      out.push(html`<cd-note class="gpu-result" tone=${r.kind} live heading=${r.heading} text=${r.text || ''}>${r.lines?.length
        ? html`<ul class="gpu-results">${r.lines.map((/** @type {any} */ l) => html`<li class=${l.kind}>${l.text}</li>`)}</ul>` : nothing}
        <div class="gpu-note-actions"><cd-button small ghost label=${t('done')} full-label=${t('hideTook')} data-role="result-done"
          @click=${() => { this.#results.delete(id); this.requestUpdate(); }}></cd-button></div>
      </cd-note>`);
    }
    return out.length ? html`<div class="gpu-alerts" data-role="card-notices">${out}</div>` : nothing;
  }

  /* ─── Tune automatically ─── */

  /** The automatic tuning and the stability test (gpu-tune.js). @param {any} g */
  #tuningTab(g) {
    const rec = resultOnCard(g, tuneCardOf(this.tune, g.id));
    return html`<cd-gpu-tune data-sec="tuning" card=${g.id} .status=${this.tune} .ask=${this.tuneNow} .onCard=${rec ? String(rec.goal || '') : ''}
      .apply=${(/** @type {any} */ mode) => this.#applyValues(g.id, mode)}></cd-gpu-tune>`;
  }

  /* ─── Set by hand ─── */

  /**
   * The values by hand: Revert, Reset and Apply over the settings (at the top
   * as the settings scroll; at the bottom of the window in a narrow one, under
   * the strip); what blocks a change (administrator rights, experimental
   * drivers); what raising one risks.
   * @param {any} g
   */
  #manualTab(g) {
    const id = g.id;
    const draft = this.#drafts.get(id) || {};
    const changes = pendingChanges(g, draft);
    const failed = revertFailure(this.data, id);
    const keys = settingsOf(g);
    const writable = keys.some((k) => g[k]?.writable);
    const factory = g.factory_reset ? [{ label: t('amdReset.menu'), icon: 'reset', danger: true, disabled: !writable, run: () => this.#reset(id, true) }] : null;
    return html`<div class="gpu-tab gpu-manual">
      <div class="gpu-bar" data-sec="actions" ?data-pending=${changes.length > 0}>
        <span class="gpu-pending" role="status">${changes.length ? t('notApplied', { n: changes.length }) : ''}</span>
        <div class="gpu-act">
          <cd-button small ghost label=${t('revert')} data-role="revert" title=${t('revertTitle')} ?disabled=${!Object.keys(draft).length}
            @click=${() => this.#revert(id)}></cd-button>
          <cd-button small icon="reset" label=${t('resetDefaults')} data-role="reset" busy-label=${t('resetting')} ?busy=${this.#busy.has(`${id}:reset`)}
            ?disabled=${!writable || !keys.some((k) => g[k]?.writable && g[k]?.changed)} @click=${() => this.#reset(id, false)}></cd-button>
          ${factory ? html`<cd-menu label=${t('moreFor', { name: this.#name(id) })} placement="bottom-end" .items=${factory}><cd-button small ghost icon-only icon="more" label=${t('moreFor', { name: this.#name(id) })}></cd-button></cd-menu>` : nothing}
          <cd-button small primary icon="check" label=${t('apply')} data-role="apply" busy-label=${t('applying')} ?busy=${this.#busy.has(`${id}:apply`)}
            ?disabled=${!changes.length || !!failed} @click=${() => this.#apply(id)}></cd-button>
        </div>
      </div>
      ${this.#blocks(g)}
      <p class="help gpu-warn"><svg class="i" aria-hidden="true"><use href="#i-warn"></use></svg><span>${t('shortWarning')} <cd-help label=${t('aboutRaising')} .text=${[t('raise.more'), t('raise.nothingUntil')]}></cd-help></span></p>
      <cd-grid class="gpu-groups" pack min="300px" gap="l">${GPU_GROUPS.map((group) => this.#group(g, group, draft, keys))}</cd-grid>
      ${this.#footNotes(g, keys)}
    </div>`;
  }

  /** Why values can't be changed now: experimental drivers off, administrator rights. @param {any} g */
  #blocks(g) {
    const id = g.id;
    const keys = settingsOf(g);
    const kinds = new Set(keys.map((k) => blockedBy(g[k], g, this.data)));
    /** @type {unknown[]} */
    const out = [];
    if (kinds.has('experimental')) {
      const reason = keys.map((k) => g[k]?.reason).find(Boolean);
      out.push(html`<cd-note tone="warn" data-role="experimental" text=${sentence(gpuSaid(reason) || t('tuningExperimental'))}> <a href="#/modules/experimental">${t('openDevices')}</a></cd-note>`);
    }
    if (kinds.has('admin')) {
      const p = this.#partsOf(id);
      if (p.admin === undefined) p.admin = adminButton(p.adminMsg);
      const reason = keys.map((k) => (g[k]?.needs_admin ? g[k].reason : null)).find(Boolean);
      out.push(p.admin
        ? html`<cd-note data-role="admin" heading=${t('adminHeading')} text=${t('adminText')}><div class="gpu-note-actions">${p.admin}</div>${p.adminMsg}</cd-note>`
        : html`<cd-note data-role="admin" text=${gpuSaid(reason) || t('adminHeading')}></cd-note>`);
    }
    return out.length ? html`<div class="gpu-alerts">${out}</div>` : nothing;
  }

  /**
   * One group of settings as a panel; greyed out, with its reason, when the
   * card has nothing of it.
   * @param {any} g @param {{ key: string, label: string, settings: string[] }} group @param {Record<string, number | null>} draft @param {string[]} keys
   */
  #group(g, group, draft, keys) {
    const rows = group.settings.filter((k) => keys.includes(k)).map((k) => this.#setting(g, k, draft)).filter(Boolean);
    if (!rows.length) {
      const [short, long] = groupMissing(g, group.key);
      return html`<section class="gpu-group" data-group=${group.key} data-sec=${group.key} data-off="">
        <div class="kit-section-title gpu-group-head"><h3>${group.label}</h3>${long
          ? html`<cd-help label=${t('whyNot', { group: inSentence(group.label) })} .text=${long}></cd-help>` : nothing}</div>
        <p class="help">${short}</p>
      </section>`;
    }
    return html`<section class="gpu-group" data-group=${group.key} data-sec=${group.key}>
      <div class="kit-section-title gpu-group-head"><h3>${group.label}</h3></div>
      ${rows}
    </section>`;
  }

  /**
   * Who set a changed value on the card: a trial or the automatic tuning (as On
   * the card says), the running profile's preset, Candela, or another program;
   * null at stock or when the driver doesn't say.
   * @param {any} g @param {any} c
   */
  #setBy(g, c) {
    if (!c.changed || c.unreported) return null;
    if (secondsLeft(this.data?.trials?.[g.id]) !== null) return t('byTrial');
    const live = this.tune?.live;
    if (live?.tune && live.card_id === g.id && GOING.has(live.state)) return t('byTuning');
    return setByProfile(this.data, g.id, c) || (typeof c.saved === 'number' && sameValue(c.saved, c.current, c.step) ? t('byCandela') : t('byOther'));
  }

  /**
   * A value's line under its slider: what the card has, what Apply sets while
   * a change waits, and how far from stock that is; who set a value that isn't
   * stock. Each said once: the stock value only where the line has no "stock"
   * of its own.
   * @param {any} g @param {string} key @param {number | null} want  What Apply sets (or the card has). @param {boolean} has  A change waits.
   */
  #valueLine(g, key, want, has) {
    const c = g[key];
    const fmt = (/** @type {number | null | undefined} */ x) => fmtValue(x, key, c);
    const now = nowOf(c);
    const nowIsStock = isStock(key, c, now);
    const stock = typeof c.default === 'number' ? fmt(key === 'core_clock_max' && takesNoLimit(key, c) ? null : c.default) : '';
    const by = this.#setBy(g, c);
    // An offset's difference from a stock of 0 is the value itself: said once.
    const diffOf = (/** @type {number | null | undefined} */ x) => { const d = stockDiff(key, c, x); return d && d.text !== fmt(x) ? d.text : ''; };
    const parts = [];
    if (c.unreported && c.changed) parts.push(t('nowByCandela', { value: fmt(now) }));
    else if (nowIsStock === true) parts.push(t('nowStock', { value: fmt(now) }));
    else {
      parts.push(t('now', { value: fmt(now) }));
      if (!has && nowIsStock === false) parts.push(diffOf(now) ? t('fromStock', { diff: diffOf(now), stock }) : t('stockIs', { stock }));
    }
    if (has) {
      const d = diffOf(want);
      parts.push(isStock(key, c, want) === true ? t('setsStock', { value: fmt(want) })
        : !d ? t('sets', { value: fmt(want) })
          : t('setsDiff', { value: fmt(want), diff: nowIsStock === true ? d : t('fromStock', { diff: d, stock }) }));
    }
    if (nowIsStock === null) parts.push(t('noDefault'));
    if (by) parts.push(by);
    return parts.join(' · ');
  }

  /**
   * One setting: a slider (or a switch) with its line (`#valueLine`) under it,
   * and the range, how other tools count it and what it does behind "?". A
   * base setting the card lacks stays, greyed out. Where the setting takes "no
   * limit" (`takesNoLimit`), the slider's top position is it.
   * @param {any} g @param {string} key @param {Record<string, number | null>} draft
   */
  #setting(g, key, draft) {
    const id = g.id;
    const c = g[key];
    const label = SETTING_LABEL[key];
    if (!isObj(c) || !c.supported) {
      // The base three stay in place, greyed out; the others are named once under the panels.
      if (!BASE_SETTINGS.includes(key)) return null;
      return html`<div class="gpu-set gpu-set-off" data-key=${key}><span class="kit-label">${label}</span>
        <p class="help">${t('notAvailable', { reason: sentence(gpuSaid(c?.reason)) || t('notOffered') })}</p></div>`;
    }
    const why = blockedBy(c, g, this.data);
    const off = why !== null;
    const noLimit = takesNoLimit(key, c);
    const has = typeof draft[key] === 'number' || (noLimit && draft[key] === null);
    /** What the draft or the card has: `null` for no limit. */
    const want = has ? draft[key] : nowOf(c);
    // "No limit" sits at the slider's top.
    const v = want === null ? c.max : /** @type {number} */ (want);
    const whyText = why === 'other' ? gpuSaid(c.reason) : '';
    if (c.unit === 'toggle') {
      const on = v >= 0.5;
      const status = [
        has ? (on ? t('turnsOn') : t('turnsOff')) : '',
        typeof c.default === 'number' ? (sameSetting(nowOf(c), c.default, c.step) ? t('nowStock', { value: nowOf(c) >= 0.5 ? t('on') : t('off') }) : '') : t('noDefault'),
        this.#setBy(g, c) ?? '',
      ].filter(Boolean).join(' · ');
      return html`<div class="gpu-set" data-key=${key} ?data-changed=${has}>
        <cd-switch label=${label} .checked=${live(on)} ?disabled=${off} status=${status} help=${SETTING_HELP[key] || ''}
          @change=${(/** @type {any} */ e) => this.#setDraft(id, key, e.target.checked ? 1 : 0)}></cd-switch>
        ${whyText ? html`<p class="help gpu-why">${whyText}</p>` : nothing}
      </div>`;
    }
    const range = { from: fmtValue(c.min, key, { ...c, max: Infinity }), to: fmtValue(c.max, key, { ...c, max: Infinity }) };
    const pct = (/** @type {number} */ x) => (key === 'power_limit' && c.unit === 'W' && typeof c.default === 'number' && c.default > 0 ? Math.round((x / c.default) * 100) : null);
    const [lo, hi] = [pct(c.min), pct(c.max)];
    const help = [
      SETTING_HELP[key],
      key === 'power_limit' && c.unit === '%' ? t('percentOfOwn') : '',
      // How the value counts next to GPU Tweak III and MSI Afterburner (NVIDIA).
      compareHint(key, g, v),
      lo !== null && hi !== null ? t('rangePct', { ...range, lo, hi }) : t('range', range),
    ].filter(Boolean).join(' ');
    return html`<div class="gpu-set" data-key=${key} ?data-changed=${has}>
      <cd-slider label=${label} unit=${c.unit} .min=${c.min} .max=${c.max} .step=${c.step > 0 ? c.step : 1} .value=${live(v)} ?disabled=${off}
        top-text=${key === 'core_clock_max' && (noLimit || typeof c.max === 'number') ? t('noLimit') : nothing}
        status=${this.#valueLine(g, key, want, has)} help=${help} @input=${(/** @type {any} */ e) => this.#setDraft(id, key, fromSlider(key, c, e.target.value))}></cd-slider>
      <cd-button class="gpu-default" small ghost icon-only icon="reset" label=${t('backToDefault', { label })}
        ?disabled=${off || typeof c.default !== 'number'}
        @click=${(/** @type {any} */ e) => { this.#setDraft(id, key, noLimit ? null : c.default); e.currentTarget.closest('.gpu-set')?.querySelector('cd-slider')?.focus(); }}></cd-button>
      ${whyText ? html`<p class="help gpu-why">${whyText}</p>` : nothing}
    </div>`;
  }

  /**
   * Under the panels: what the card doesn't offer (named once) and why there is
   * no frame rate target.
   * @param {any} g @param {string[]} keys
   */
  #footNotes(g, keys) {
    const offers = (/** @type {string} */ k) => GPU_GROUPS.find((gr) => gr.settings.includes(k))?.settings.some((x) => keys.includes(x) && (g[x]?.supported || BASE_SETTINGS.includes(x)));
    const missing = keys.filter((k) => !BASE_SETTINGS.includes(k) && !g[k]?.supported && offers(k));
    const fps = frameRateText(g);
    return html`<div class="gpu-notes">
      ${missing.length ? html`<p class="help gpu-offered">${t('notOfferedList', { list: missing.map((k) => (language() === 'de' ? SETTING_LABEL[k] : SETTING_LABEL[k].charAt(0).toLowerCase() + SETTING_LABEL[k].slice(1))).join(', ') })}</p>` : nothing}
      <p class="help gpu-fps" data-sec="frame-rate">${t('noFps')} <cd-help label=${t('whyNoFps')} .text=${fps}></cd-help></p>
    </div>`;
  }

  /* ─── Presets ─── */

  /**
   * The card's presets, each with its values (gpu-presets.js), with the running
   * profile's preset and the import from other programs; the card maker's modes.
   * @param {any} g
   */
  #presetsTab(g) {
    const parts = this.#partsOf(g.id);
    return html`<div class="gpu-tab gpu-presets-tab">${parts.presets.el}<div class="gpu-second">${parts.modes.el}</div></div>`;
  }

  /* ─── Start and diagnostics ─── */

  /**
   * When Candela starts (for every card) and what this card applies then, the
   * card's facts and the driver's notes, the card's crash records, the other
   * readings, the PCIe link's health and Power Detector+.
   * @param {any} g
   */
  #startTab(g) {
    const parts = this.#partsOf(g.id);
    const more = moreReadings(g);
    const notes = Array.isArray(g.notes) ? g.notes.filter((/** @type {unknown} */ n) => typeof n === 'string' && n) : [];
    const pci = typeof g.pci === 'string' ? g.pci : isObj(g.pci) && typeof g.pci.address === 'string' ? g.pci.address : isObj(g.pci) && typeof g.pci.bus_id === 'string' ? g.pci.bus_id : '';
    const slot = typeof g.slot === 'string' && g.slot ? cardPlace({ slot: g.slot }) : '';
    const headId = `gpu-notes-${g.id.replace(/[^\w-]/g, '_')}`;
    const vendor = vendorOf(g) || 'GPU';
    return html`<div class="gpu-tab gpu-start-tab">
      ${this.#startPanel(g)}
      <section class="gpu-block" data-sec="notes" aria-labelledby=${headId}>
        <div class="gpu-block-head"><h3 id=${headId}>${t('thisCard')}</h3></div>
        <dl class="gpu-facts">
          <div><dt>${t('vendor')}</dt><dd>${g.experimental ? t('vendorExperimental', { vendor }) : vendor}</dd></div>
          ${g.driver_version ? html`<div><dt>${t('driverWord')}</dt><dd>${g.driver_version}</dd></div>` : nothing}
          ${slot ? html`<div><dt>${t('slot')}</dt><dd>${slot}</dd></div>` : nothing}
          ${pci ? html`<div><dt>${t('pciAddress')}</dt><dd>${pci}</dd></div>` : nothing}
          ${notes.length ? html`<div><dt>${t('driverNotes')}</dt><dd><ul data-role="driver-notes">${notes.map((/** @type {string} */ n) => html`<li>${gpuSaid(n)}</li>`)}</ul></dd></div>` : nothing}
        </dl>
      </section>
      <cd-gpu-crashes card=${g.id} ?watching=${!!this.data?.watching}></cd-gpu-crashes>
      <cd-grid class="gpu-second" pack min="340px" gap="l">
        <section class="gpu-more" data-sec="more" aria-label=${t('moreReadings')} data-off=${more === nothing ? '' : nothing}>
          <div class="kit-section-title gpu-group-head"><h3>${t('moreReadings')}</h3></div>${more === nothing
            ? html`<p class="help">${t('noMore')}</p>` : more}
        </section>
        ${parts.pcie.el}
      </cd-grid>
      <div class="gpu-second">${parts.pd.el}</div>
    </div>`;
  }
}
customElements.define('cd-performance-page', PerformancePage);

PAGES.performance = litPage('cd-performance-page', { title: t('title'), key: () => 'performance' });
