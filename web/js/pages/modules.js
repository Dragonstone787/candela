// @ts-check
// Modules (docs/develop/website-frame.md, "The Modules page"): the hardware on this
// PC as equal cells, the features (games, audio, tools) as cells with a switch each,
// then one grid of equal brand tiles, all of them or one kind of hardware's.
// lib/brands.js and lib/hardware.js hold the logic (which brand a module is under,
// the cells of This PC, the hardware search, the addresses); this module draws and
// switches.
//
// - `#/modules`: the page.
// - `#/modules/brand/<slug>`: the side sheet with a brand's modules, each with its
//   switch. A brand with one module opens that module at once.
// - `#/modules/<id>`: a module's sheet: On or Off, its devices here, its custom
//   hardware (pages/module-custom.js) and every device it supports. After it:
//   `/new/<fit>` and `/rule/<usb id>` open an editor (closing it drops that part),
//   `/custom` scrolls to the custom hardware.
// - `#/modules/maker/<id>` and `#/modules/add`: a manufacturer's own package, and
//   adding one (pages/module-makers.js).
// - `#/modules/experimental`: the page, with the switch for the experimental drivers
//   marked (it is in the head line of This PC; it was a row of Settings › Drivers).
// - The tabs and the library that were (`#/modules/devices/found`,
//   `#/modules/library` …) open the page.
//
// Back closes a sheet, a reload keeps it, another tile takes its place in the
// history, an unknown name goes back to `#/modules` (as on Games and Profiles).
//
// The search (in the page header) answers with brands, modules and hardware in
// one list, in place of the page.
//
// Another maker's software (`kind: "external"`, VB-Audio's VB-CABLE) has no
// switch: Candela only finds it, and looks again when the window gets the focus.

import { CdElement, icon } from '../base/element.js';
import { litPage } from '../base/page.js';
import { html, keyed, live, nothing, repeat } from '../base/lit.js';
import {
  api, deviceHref, emit, loadDevices, loadSupported, LONG_TIMEOUT, on, PAGES, reportError, store,
} from '../core.js';
import { onThisPc, refreshStatus } from '../shell.js';
import { enc } from '../lib/util.js';
import { formatList, messages } from '../lib/i18n.js';
import { sayModules } from '../lib/module-words.js';
import { drivesHardware, EXPERIMENTAL, hardwareSearch, modulesHref, parseModulesRoute, parseUsbId, searchHit, usbId } from '../lib/hardware.js';
import {
  ANY, brandList, brandsOf, devicesOf, modelCount, features, isExternal, isFeature, isWaiting, namesOf, OWN, pageOf, shortName, thisPc,
} from '../lib/brands.js';
import { fitFromLink } from '../editors/components.js';
import { problems, takesCustom } from './module-custom.js';
import { addButton, addTitle, makerHits, makerOf, makers, makersSection, makerState } from './module-makers.js';
import { AGENTS_MODULE } from '../lib/agents.js';
import './agents.js';
import './module-switches.js';
import { addNetLightDialog, NET_LIGHT_KINDS } from './netlights.js';
import { effectiveText, loadSettings, rowState, setSetting, settings } from './settings/store.js';
import { confirmDialog } from '../kit/dialog.js';
import { toast } from '../kit/toast.js';
import { actions } from '../kit/menu.js';
import '../kit/button.js';
import '../kit/display.js';
import '../kit/help.js';
import '../kit/select.js';
import '../kit/layout.js';
import '../kit/sheet.js';
import '../kit/switch.js';

/** The words it shows, in one place for translations. */
const t = messages('modules', {
  title: 'Modules',
  titleOf: '{name} – Modules',
  loading: 'Loading…',
  tooOld: 'This version of the Candela service has no modules.',
  loadFailed: 'Couldn’t load the modules: {error}',
  tryAgain: 'Try again',
  onlyHere: 'Only on the PC Candela runs on',
  // The header.
  search: 'Find a device, brand, module or USB id',
  searchShort: 'Device, brand or USB id',
  // This PC.
  thisPc: 'This PC',
  thisPcAbout: 'About this PC',
  thisPcHelp: 'The hardware Candela found here, whatever waits for you first. Off: turn its module on to use it.',
  thisPcHelpTested: 'Not tested: its driver was written from the protocol and opens only with experimental drivers on. Set up goes to that switch.',
  thisPcHelpMemory: 'Memory and graphics cards show once their module has opened them.',
  driversOff: 'Native drivers are off',
  nothingFound: 'Nothing found',
  count: '{name} × {n}',
  off: 'Off',
  on: 'On',
  notTested: 'Not tested',
  notOpen: 'Not open',
  oneEndMissing: 'One end missing',
  inUse: 'In use',
  idle: 'On, nothing connected',
  idleMore: { one: '{n} more module is on, with nothing connected', other: '{n} more modules are on, with nothing connected' },
  idleOnly: { one: '{n} module is on, with nothing connected', other: '{n} modules are on, with nothing connected' },
  found: 'Found',
  foundOff: 'Found, off',
  notFound: 'Not found',
  turnOn: 'Turn on',
  turnOff: 'Turn off',
  turnOffMore: 'Turn off…',
  open: 'Open',
  setUp: 'Set up',
  setUpFull: 'Set up {name}: experimental drivers',
  devices: 'Devices',
  actionOf: '{action} {name}',
  // Switching.
  isOn: '{name} is on',
  isOnFound: '{name} is on: {names} found',
  isOff: '{name} is off',
  onFailed: 'Couldn’t turn on {name}',
  offFailed: 'Couldn’t turn off {name}',
  offTitle: 'Turn off {name}?',
  offLighting: { one: '{names} goes back to its own lighting.', other: '{names} go back to their own lighting.' },
  offScreen: { one: '{names} goes back to its own picture.', other: '{names} go back to their own pictures.' },
  offFans: { one: '{names} goes back to its own fan control.', other: '{names} go back to their own fan control.' },
  offSettings: { one: '{names} goes back to its own settings.', other: '{names} go back to their own settings.' },
  offReadings: { one: 'Candela stops reading {names}.', other: 'Candela stops reading {names}.' },
  offAfter: 'Candela stops looking for this module’s devices until you turn it on again.',
  // Brands.
  brands: 'Brands',
  brandsAbout: 'About brands',
  brandsHelp: 'A tile shows the kinds of hardware a brand’s modules cover, how many devices they support and how many of its modules are on. Brands with something on this PC come first.',
  brandsHelpMany: 'A module for several brands is under each of them; one for any maker’s hardware is under Any brand.',
  anyBrand: 'Any brand',
  onCount: '{n} on',
  allKinds: 'All kinds',
  kindOf: 'Kind of hardware',
  onOfLong: '{on} of {n} on',
  waiting: 'Something found is off',
  deviceCount: { one: '{n} device', other: '{n} devices' },
  manyDevices: 'Many devices',
  features: 'Features',
  featuresAbout: 'About features',
  featuresHelp: 'What Candela can do besides driving hardware. Off, nothing of it runs and its page is hidden.',
  software: 'Software',
  tileName: '{name}, {on}, {what}',
  kindFans: 'Fans and coolers',
  kindStrips: 'LED strips and controllers',
  kindBoards: 'Motherboards',
  kindGpus: 'Graphics cards',
  kindMemory: 'Memory',
  kindScreens: 'Screens',
  kindKeyboards: 'Keyboards and mice',
  kindHeadsets: 'Headsets',
  kindPads: 'Game controllers',
  kindMics: 'Microphones and audio interfaces',
  kindSensors: 'Sensors',
  kindGames: 'Games',
  kindAudio: 'Audio',
  kindTools: 'Tools',
  // The search.
  results: { one: '{n} result', other: '{n} results', none: 'No match' },
  resultsAbout: 'About the verdicts',
  helpSupported: 'Supported: tested on real hardware.',
  helpPossible: 'Possibly supported: written from the protocol and not tested yet (it opens with experimental drivers on), or a new version of a known device, which a device rule may open.',
  helpLeftOut: 'Left out: Candela leaves it alone on purpose, for the reason given, and no device rule can open it.',
  helpUnknown: 'Unknown: no module knows it. Try the brand, the model alone or the USB id (on Windows: Device Manager → the device → Details → Hardware Ids). It may still work through an OpenRGB server (Settings › Connections).',
  supported: 'Supported',
  possible: 'Possibly supported',
  leftOut: 'Left out',
  unknown: 'Unknown',
  isBrand: 'Brand',
  isModule: 'Module',
  isPackage: 'Package',
  isDevice: 'Device',
  isSensor: 'Sensor',
  isUsb: 'USB id',
  isNetLight: 'Network light',
  netLightOf: '{name}: a light on the network',
  onNetwork: 'On the network',
  addLight: 'Add',
  addLightFull: 'Add a light: {name}',
  onThisPc: 'On this PC',
  makeRule: 'Make a device rule',
  showAll: 'Show all {n}',
  // A module's sheet.
  backTo: 'Back to {name}',
  aboutOf: 'About {name}',
  helpTool: 'On, it adds its page to Candela.',
  helpGame: 'Off, nothing of it runs. On, Candela follows the game while it runs, and it shows on the Games page.',
  helpAudio: 'Off, nothing of it runs. On, its controls are on the Audio page.',
  helpSensor: 'On, its readings show in Monitor and its switch in Settings › This PC.',
  helpExternal: 'Another maker’s software: Candela never downloads, installs or updates it, and finds it by itself once it is there.',
  makersPage: '{vendor}’s page',
  getFrom: 'Get it from {vendor}',
  otherCables: 'Other virtual cables',
  noneFound: 'None found',
  fansAndStrips: 'Fans and strips',
  supportedDevices: 'Supported devices',
  findDevice: 'Find a device of {name}',
  findDeviceShort: 'Name or USB id',
  tested: 'Tested',
  testedHelp: 'Tested on real hardware.',
  untested: 'Not tested',
  untestedHelp: 'Written from the protocol, not tested yet: these open with experimental drivers on. Yours isn’t listed but is a version of one of them? A device rule may open it.',
  viaRules: 'Through device rules',
  viaRulesHelp: 'Opened as one of the devices above under another USB id; experimental too.',
  experimentalLink: 'Experimental drivers',
  experimentalRisk: 'Untested: a device may misbehave until its power is cut',
  experimentalHelp: 'Also opens devices whose drivers were written from the protocol and have not been tested on real hardware yet. Only turn this on to help test a driver. Candela looks for your devices again at once; nothing restarts.',
  experimentalOn: 'Experimental drivers: on',
  experimentalOff: 'Experimental drivers: off',
  noneMatch: 'None matches',
});

/** A kind of hardware or software (a module's `category`): its glyph and its name. @type {Record<string, [string, Parameters<typeof t>[0]]>} */
const KIND = {
  'Fans and coolers': ['k-cooler', 'kindFans'], 'LED strips and controllers': ['k-strip', 'kindStrips'], Motherboards: ['k-board', 'kindBoards'],
  'Graphics cards': ['k-gpu', 'kindGpus'], Memory: ['k-memory', 'kindMemory'], Screens: ['k-display', 'kindScreens'],
  'Keyboards and mice': ['k-keyboard', 'kindKeyboards'], Headsets: ['k-headset', 'kindHeadsets'], 'Game controllers': ['k-gamepad', 'kindPads'],
  'Microphones and audio interfaces': ['mic', 'kindMics'], Sensors: ['sensors', 'kindSensors'], Games: ['games', 'kindGames'],
  Audio: ['audio', 'kindAudio'], Tools: ['adapters', 'kindTools'],
};
const KINDS = Object.keys(KIND);
/** A category's name; one the table lacks, as the service gives it. @param {string} c */
const kindName = (c) => (Object.hasOwn(KIND, c) ? t(KIND[c][1]) : c);
/** The modules with a glyph of their own. @type {Record<string, string>} */
const OWN_GLYPH = { capture: 'capture', keyboard_layouts: 'k-keyboard' };
/** @param {any} m */
const glyphOf = (m) => OWN_GLYPH[m?.id] ?? (KIND[m?.category]?.[0] || 'chip');

/** The states of "This PC" in words, and their colour. @type {Record<import('../lib/brands.js').HereState, [Parameters<typeof t>[0], string]>} */
const STATE = {
  off: ['off', 'warn'], experimental: ['notTested', 'warn'], not_open: ['notOpen', ''], incomplete: ['oneEndMissing', 'warn'], in_use: ['inUse', 'ok'], on: ['on', 'ok'],
};
/** @type {Record<string, [Parameters<typeof t>[0], string]>} */
const VERDICT = { supported: ['supported', 'ok'], possible: ['possible', 'maybe'], unknown: ['unknown', ''], left_out: ['leftOut', ''] };
/** What turning a module on brings, by kind. @type {Record<string, Parameters<typeof t>[0]>} */
const KIND_HELP = { tool: 'helpTool', game: 'helpGame', mic_effect: 'helpAudio', sensor: 'helpSensor', external: 'helpExternal' };
/** What its devices go back to when a module in use is turned off, by kind. @type {Record<string, Parameters<typeof t>[0]>} */
const OFF_TEXT = { screen: 'offScreen', fans: 'offFans', settings: 'offSettings', readings: 'offReadings', sensor: 'offReadings' };

/** Most results shown at once. */
const SEARCH_MAX = 60;
/** More devices than this have a search. */
const LONG_LIST = 8;

const EXPERIMENTAL_HREF = `#/modules/${EXPERIMENTAL}`;
/** Its name in `/api/settings`. */
const EXPERIMENTAL_KEY = 'experimental_drivers';
/** @param {any} m @param {string[]} [more] */
const modHref = (m, more = []) => modulesHref({ module: m.id, more });
/** A brand's name: "Any brand" is a word, the others are names. @param {string} name */
const brandName = (name) => (name === ANY ? t('anyBrand') : name);
/** A device's page: a screen's its Screen tab, a sensor source's readings in Monitor. @param {any} d */
const devHref = (d) => (d.kind === 'sensor' ? '#/monitor' : d.kind === 'lcd' ? deviceHref(d.id, 'screen') : deviceHref(d.id));
/** A state in words with its dot. @param {string} text @param {string} [tone] */
const state = (text, tone = '') => html`<span class=${`mb-state ${tone}`}>${text}</span>`;
/** @param {any} m */
const makerUrl = (m) => (isExternal(m) && /^https:\/\//.test(String(m.external?.url || '')) ? String(m.external.url) : '');

class ModulesPage extends CdElement {
  static properties = {
    route: { attribute: false },
    data: { state: true },
    failed: { state: true },
    rules: { state: true },
    refused: { state: true },
    query: { state: true },
    showAll: { state: true },
    showIdle: { state: true },
    kind: { state: true },
    devQuery: { state: true },
    pending: { state: true },
  };

  constructor() {
    super();
    /** @type {string[]} */
    this.route = [];
    /** `GET /api/modules`; null until read. @type {any} */
    this.data = null;
    /** Why it couldn't be read: `old` for a service without modules, else the error. @type {{ old: boolean, error: string } | null} */
    this.failed = null;
    /** The device rules on this PC. @type {any[]} */
    this.rules = [];
    /** Its rule files that can't be used, each in the module of the device it names. @type {any[]} */
    this.refused = [];
    this.query = '';
    this.showAll = false;
    /** The modules that are on with nothing connected are shown too. */
    this.showIdle = false;
    /** The kind of hardware whose brands are shown; '' for all. */
    this.kind = '';
    /** The search in a module's supported devices. */
    this.devQuery = '';
    /** A device the search found: its module's list starts at it. */
    this.pick = '';
    /** Modules being switched, by id: the state asked for. @type {Record<string, boolean>} */
    this.pending = {};
    /** What the sheet shows. @type {import('../lib/hardware.js').ModulesSheet | null} */
    this.sheet = null;
    /** The brand's sheet a module was opened from (its slug). */
    this.from = '';
    /** The sheet's address was added to the history here (closing it goes Back). */
    this.pushed = false;
    /** What opened the sheet, for the focus once it closes. @type {HTMLElement | null} */
    this.opener = null;
    /** Closed with the focus on the page: it stays there. */
    this.keepFocus = false;
    /** After the next render: the sheet opened, or shows something else. @type {'' | 'opened' | 'changed'} */
    this.moved = '';
    this.scrollCustom = false;
    /** The address is the experimental drivers' switch: marked once it is there. */
    this.toSwitch = false;
  }

  connectedCallback() {
    super.connectedCallback();
    this.#load();
    this.#loadRules();
    makers.use(this.life);
    loadSettings();
    // Again when devices come or go (not on every refresh of their state).
    const ids = () => (store.devices || []).map((/** @type {any} */ d) => d.id).sort().join('|');
    let seen = ids();
    on('devices', () => { if (ids() !== seen) { seen = ids(); this.#load(); makers.refresh(); } }, this.life);
    // Back from installing another maker's software (VB-CABLE): look again.
    window.addEventListener('focus', () => { if (this.mods.some((m) => isExternal(m) && !m.installed)) this.#load(); }, { signal: this.life });
    // Escape closes the sheet from the page too.
    document.addEventListener('keydown', (e) => {
      if (e.key !== 'Escape' || e.defaultPrevented || !this.sheet) return;
      if (/** @type {Element} */ (e.target).closest?.('input, select, textarea, dialog, cd-menu, [popover]')) return;
      this.keepFocus = true;
      this.#close();
    }, { signal: this.life });
  }

  /* ─── Data ─── */

  async #load() {
    try {
      this.data = sayModules(await api.get('/api/modules'));
      this.failed = null;
    } catch (e) {
      const err = /** @type {any} */ (e);
      if (!this.data) this.failed = { old: err?.status === 404, error: err?.message || String(e) };
    }
  }

  async #loadRules() {
    try {
      const r = await api.get('/api/device-rules');
      this.rules = Array.isArray(r?.rules) ? r.rules : [];
      this.refused = Array.isArray(r?.refused) ? r.refused : [];
    } catch { this.rules = []; this.refused = []; }
  }

  /** @returns {any[]} */
  get mods() { return Array.isArray(this.data?.modules) ? this.data.modules : []; }
  /** @returns {any[]} */
  get found() { return Array.isArray(this.data?.found) ? this.data.found : []; }

  /* ─── The experimental drivers' switch ─── */

  /** Its address: the page without a search or a sheet, and the switch marked. */
  #toExperimental() {
    this.toSwitch = true;
    this.keepFocus = true;
    this.query = '';
    const field = /** @type {HTMLInputElement | null} */ (document.querySelector('.mb-search input'));
    if (field) field.value = '';
    this.requestUpdate();
  }

  /** Marks the switch and gives it the focus. */
  #markExperimental() {
    const el = /** @type {HTMLElement | null} */ (this.querySelector(`#setting-${EXPERIMENTAL}`));
    if (this.sheet) return;
    this.toSwitch = false;
    this.keepFocus = false;
    if (!el) return;
    el.removeAttribute('highlight');
    void el.offsetWidth;
    el.setAttribute('highlight', '');
    window.setTimeout(() => el.removeAttribute('highlight'), 2400);
    requestAnimationFrame(() => {
      el.scrollIntoView({ block: 'nearest' });
      /** @type {HTMLElement | null} */ (el.querySelector('input:not(:disabled), button:not(:disabled)'))?.focus({ preventScroll: true });
    });
  }

  /** The switch, with its risk beside it; nothing from a service without the setting. */
  #experimental() {
    const s = settings.value;
    if (!s || !(EXPERIMENTAL_KEY in s)) return nothing;
    const here = onThisPc();
    const { state: how, message } = rowState(EXPERIMENTAL);
    const text = message || effectiveText(EXPERIMENTAL_KEY) || t('experimentalRisk');
    return html`<div class="mb-exp" id=${`setting-${EXPERIMENTAL}`}>
      <span class=${how === 'failed' ? 'mb-exp-text bad' : 'mb-exp-text'} title=${text} role=${message ? 'status' : nothing}>${text}</span>
      <cd-switch label=${t('experimentalLink')} .checked=${live(!!s[EXPERIMENTAL_KEY])} ?disabled=${!here} title=${here ? nothing : t('onlyHere')}
        @change=${(/** @type {Event} */ e) => this.#setExperimental(/** @type {any} */ (e.currentTarget).checked)}></cd-switch>
      <cd-help label=${t('aboutOf', { name: t('experimentalLink') })} .text=${t('experimentalHelp')}></cd-help>
    </div>`;
  }

  /** @param {boolean} on */
  async #setExperimental(on) {
    await setSetting(EXPERIMENTAL, [EXPERIMENTAL_KEY], on, { said: (v) => t(v ? 'experimentalOn' : 'experimentalOff') });
    makers.refresh();
    await this.#load();
  }

  /* ─── The sheet's address ─── */

  /** @param {Map<string, unknown>} changed */
  willUpdate(changed) {
    if (changed.has('route')) {
      const { sheet, old, row } = parseModulesRoute(this.route);
      if (old) history.replaceState(history.state, '', row ? EXPERIMENTAL_HREF : modulesHref(sheet));
      const before = this.sheet;
      if (row) this.#toExperimental();
      if (!sheet) this.pushed = false;
      else if (!before && changed.get('route') !== undefined) this.pushed = true;
      const id = (/** @type {typeof sheet} */ s) => (s && 'module' in s ? s.module : '');
      if (sheet && JSON.stringify(sheet) !== JSON.stringify(before)) this.moved = before ? 'changed' : 'opened';
      if (id(sheet) !== id(before) || this.pick) this.devQuery = this.pick;
      this.pick = '';
      if (before && 'brand' in before) this.from = before.brand;
      else if (!before) this.from = '';
      if (sheet && 'module' in sheet && sheet.more[0] === 'custom') this.scrollCustom = true;
      this.sheet = sheet;
    }
    if (changed.has('query')) this.showAll = false;
    document.title = `${this.sheetName ? t('titleOf', { name: this.sheetName }) : t('title')} – Candela`;
  }

  updated() {
    this.closest('.page')?.classList.toggle('mb-sheet-open', !!this.sheet);
    if (!this.data) return;
    if (this.toSwitch && settings.value) this.#markExperimental();
    // An address naming no brand or module (a wrong link): back to the page.
    if (this.sheet && !this.sheetName && !('maker' in this.sheet && !makers.value && !makers.failed.value)) {
      this.pushed = false;
      location.replace('#/modules');
      return;
    }
    const sheet = /** @type {any} */ (this.querySelector('cd-sheet'));
    if (this.moved) {
      const moved = this.moved;
      this.moved = '';
      sheet.updateComplete.then(() => {
        const body = this.querySelector('.kit-sheet-body');
        if (body && !this.scrollCustom) body.scrollTop = 0;
        // What had the focus went with what the sheet showed before.
        if (moved === 'changed' && (!document.activeElement || document.activeElement === document.body)) {
          /** @type {HTMLElement | null} */ (this.querySelector('.kit-sheet-body :is(a[href], button:not(:disabled), input:not(:disabled))'))?.focus({ preventScroll: true });
        }
      });
      // The page narrows beside the sheet and its tiles regroup: the open one stays in view.
      if (moved === 'opened') requestAnimationFrame(() => this.#openTile()?.scrollIntoView({ block: 'nearest' }));
    }
  }

  /** What the page shows of the open sheet: the tile or cell it came from, else its brand's tile. @returns {HTMLElement | null} */
  #openTile() {
    if (this.opener?.isConnected) return this.opener.closest('.mb-here, .mb-tile, .mb-result') ?? this.opener;
    return this.querySelector('.mb-tile.is-open');
  }

  /**
   * A link that opens a sheet: with one open it takes its place in the history, so
   * Back closes it. (An arrow: the sheet and the page header render it as theirs.)
   * @param {MouseEvent} e
   */
  #go = (e) => {
    if (e.button !== 0 || e.ctrlKey || e.metaKey || e.shiftKey || e.altKey) return;
    const link = /** @type {HTMLAnchorElement} */ (e.currentTarget);
    if (!link.closest('cd-sheet')) this.opener = link;
    if (!this.sheet) return;
    e.preventDefault();
    location.replace(link.href);
  };

  #close() {
    if (this.pushed) { this.pushed = false; history.back(); } else location.replace('#/modules');
  }

  /** The sheet closed: the focus goes to what opened it last. */
  #closed() {
    if (this.sheet) this.#close();
    const to = this.opener?.isConnected ? this.opener : /** @type {HTMLElement | null} */ (this.querySelector('.mb-tile.is-open'));
    this.opener = null;
    if (!this.keepFocus) to?.focus({ preventScroll: true });
    this.keepFocus = false;
  }

  /** The brand of the sheet, or of the module in it. @returns {import('../lib/brands.js').Brand | null} */
  get brand() {
    const s = this.sheet;
    if (!s) return null;
    // Candela's own features have their section on the page, no brand's sheet.
    const list = brandList(this.mods).filter((b) => b.name !== OWN);
    if ('brand' in s) return list.find((b) => b.slug === s.brand) ?? null;
    if (!('module' in s)) return null;
    const own = list.filter((b) => b.modules.some((m) => m.id === s.module));
    return own.find((b) => b.slug === this.from) ?? own[0] ?? null;
  }

  /** The module the sheet shows (a brand's only one too). @returns {any} */
  get module() {
    const s = this.sheet;
    if (!s) return null;
    if ('module' in s) return this.mods.find((m) => m.id === s.module) ?? null;
    const b = this.brand;
    return b?.modules.length === 1 ? b.modules[0] : null;
  }

  /** The sheet's heading, '' without one (or for a name that is none). */
  get sheetName() {
    const s = this.sheet;
    if (!s) return '';
    if ('add' in s) return addTitle();
    if ('maker' in s) return String(makerOf(s.maker)?.name ?? '');
    if (this.module) return String(this.module.name || this.module.id);
    return 'brand' in s && this.brand ? brandName(this.brand.name) : '';
  }

  /* ─── Switching ─── */

  /** Turns a module on or off; one in use asks first. @param {any} m @param {boolean} wanted */
  async #turn(m, wanted) {
    if (m.id in this.pending) return;
    this.pending = { ...this.pending, [m.id]: wanted };
    try {
      if (!wanted && m.connected.length) {
        const n = m.connected.length;
        const names = formatList(m.connected.map((/** @type {any} */ d) => String(d.name || d.id)));
        const ok = await confirmDialog({
          heading: t('offTitle', { name: m.name }), message: `${t(OFF_TEXT[m.kind] ?? 'offLighting', { n, names })} ${t('offAfter')}`, confirm: t('turnOff'),
        });
        if (!ok) return;
      }
      const r = await api.put(`/api/modules/${enc(m.id)}`, { installed: wanted }, { timeout: LONG_TIMEOUT });
      const notes = (Array.isArray(r?.notes) ? r.notes : []).filter(Boolean);
      const names = wanted && Array.isArray(r?.module?.connected) ? r.module.connected.map((/** @type {any} */ d) => d.name) : [];
      const page = wanted ? pageOf({ ...m, installed: true }) : null;
      const said = !wanted ? t('isOff', { name: m.name }) : names.length ? t('isOnFound', { name: m.name, names: formatList(names) }) : t('isOn', { name: m.name });
      toast([said, ...notes.slice(0, 1)].join('. '), {
        kind: 'ok', timeout: notes.length ? 7000 : 3200, action: page ? { label: t('open'), run: () => { location.hash = page; } } : undefined,
      });
      // Pages of tools come and go with their module.
      emit('modules-changed', { id: m.id, installed: wanted });
      loadDevices(true).catch(() => {});
      refreshStatus().catch(() => {});
      await this.#load();
    } catch (e) {
      reportError(e, t(wanted ? 'onFailed' : 'offFailed', { name: m.name }));
    } finally {
      const { [m.id]: _, ...rest } = this.pending;
      this.pending = rest;
    }
    // A cell's button goes with the state it was for: its name takes the focus.
    await this.updateComplete;
    if (!document.activeElement || document.activeElement === document.body) {
      /** @type {HTMLElement | null} */ (this.querySelector(`.mb-here[data-module="${CSS.escape(m.id)}"] a`))?.focus({ preventScroll: true });
    }
  }

  /** A module's switch. @param {any} m @param {boolean} [text]  with On or Off beside it */
  #switch(m, text = false) {
    const is = this.pending[m.id] ?? !!m.installed;
    const here = onThisPc();
    return html`<cd-switch hide-label label=${m.name} .text=${text ? t(is ? 'on' : 'off') : ''} .checked=${live(is)} ?disabled=${!here} title=${here ? nothing : t('onlyHere')}
      @change=${(/** @type {Event} */ e) => { this.#turn(m, /** @type {any} */ (e.currentTarget).checked); this.requestUpdate(); }}></cd-switch>`;
  }

  /** A button that turns a module on or off. @param {any} m @param {boolean} wanted @param {boolean} [ghost] */
  #turnButton(m, wanted, ghost = false) {
    const here = onThisPc();
    const label = t(wanted ? 'turnOn' : 'turnOff');
    return html`<cd-button small ?ghost=${ghost} label=${label} full-label=${t('actionOf', { action: label, name: m.name })} ?busy=${m.id in this.pending}
      ?disabled=${!here} title=${here ? nothing : t('onlyHere')} @click=${() => this.#turn(m, wanted)}></cd-button>`;
  }

  /** A module's context menu, `rest` before its switch. @param {any} m @param {any[]} [first] */
  #menuOf(m, first = []) {
    const page = pageOf(m);
    const maker = makerUrl(m);
    const here = onThisPc();
    return [
      ...first,
      { label: t('aboutOf', { name: m.name }), icon: glyphOf(m), href: modHref(m) },
      ...(page ? [{ label: t('actionOf', { action: t('open'), name: m.name }), icon: 'browse', href: page }] : []),
      ...(maker ? [{ label: t('makersPage', { vendor: m.vendor }), icon: 'external', run: () => { window.open(maker, '_blank', 'noopener,noreferrer'); } }] : []),
      ...(isExternal(m) ? [] : [{ separator: /** @type {const} */ (true) }, m.installed
        ? { label: m.connected.length ? t('turnOffMore') : t('turnOff'), icon: 'power', disabled: !here, run: () => { this.#turn(m, false); } }
        : { label: t('turnOn'), icon: 'power', disabled: !here, run: () => { this.#turn(m, true); } }]),
    ];
  }

  /* ─── This PC ─── */

  /** @param {import('../lib/brands.js').Here} x */
  #hereAction(x) {
    const m = x.module;
    /** @param {string} href @param {Parameters<typeof t>[0]} [label] */
    const link = (href, label = 'open') => html`<cd-button small ghost label=${t(label)} full-label=${t('actionOf', { action: t(label), name: x.name })} href=${href}></cd-button>`;
    switch (x.state) {
      case 'off': return m ? this.#turnButton(m, true) : nothing;
      case 'experimental': return html`<cd-button small label=${t('setUp')} full-label=${t('setUpFull', { name: x.name })} href=${EXPERIMENTAL_HREF} @click=${() => this.#toExperimental()}></cd-button>`;
      case 'not_open': return html`<cd-button small ghost label=${t('devices')} href="#/devices"></cd-button>`;
      case 'in_use': return x.device ? link(devHref(x.device)) : nothing;
      default: {
        const page = x.idle ? null : pageOf(m);
        return page ? link(page) : isExternal(m) ? nothing : this.#turnButton(m, false, true);
      }
    }
  }

  /** @param {import('../lib/brands.js').Here} x */
  #cell(x) {
    const m = x.module;
    const [word, tone] = STATE[x.state];
    const name = x.count > 1 ? t('count', { name: x.name, n: x.count }) : x.name;
    const title = x.vendor && x.vendor !== 'Any maker' && !x.name.includes(x.vendor) ? `${x.vendor} ${x.name}` : x.name;
    const open = !!m && this.sheet !== null && 'module' in this.sheet && this.sheet.module === m.id;
    const device = x.state === 'in_use' && x.device ? [{ label: t('actionOf', { action: t('open'), name: x.name }), icon: 'devices', href: devHref(x.device) }] : [];
    return html`<div class=${open ? 'mb-here is-open' : 'mb-here'} role="listitem" data-state=${x.state} data-module=${m?.id ?? nothing} ${actions({ name: x.name, items: () => (m ? this.#menuOf(m, device) : device) })}>
      <span class="mb-glyph" aria-hidden="true">${icon(m ? glyphOf(m) : 'devices')}</span>
      <span class="mb-text">
        ${m ? html`<a class="mb-name" href=${modHref(m)} title=${title} aria-current=${open ? 'true' : nothing} @click=${this.#go}>${name}</a>` : html`<span class="mb-name" title=${title}>${name}</span>`}
        ${x.idle ? state(t('idle')) : x.state === 'on' && isExternal(m) ? state(t('found'), 'ok') : state(t(word), tone)}
      </span>
      <span class="mb-act">${this.#hereAction(x)}</span>
    </div>`;
  }

  #thisPc() {
    const all = thisPc(this.mods, this.found).filter((x) => !x.module || !isFeature(x.module));
    const list = all.filter((x) => !x.idle);
    const idle = all.filter((x) => x.idle);
    const off = this.data?.search === false;
    return html`<section class="mb-sec" data-part="this-pc" aria-label=${t('thisPc')}>
      <div class="mb-sec-head"><h2>${t('thisPc')}</h2>
        <cd-help label=${t('thisPcAbout')} .text=${[t('thisPcHelp'), t('thisPcHelpTested'), t('thisPcHelpMemory')]}></cd-help>
        ${off ? html`<a class="mb-aside" href="#/settings/pc/hid">${t('driversOff')}</a>` : nothing}
        ${this.#experimental()}
      </div>
      ${list.length || idle.length ? html`<div class="mb-panel">
        ${list.length ? html`<div class="mb-here-grid" role="list">${repeat(list, (x) => x.key, (x) => this.#cell(x))}</div>` : nothing}
        ${idle.length ? html`<button type="button" class="mb-more" aria-expanded=${this.showIdle ? 'true' : 'false'} @click=${() => { this.showIdle = !this.showIdle; }}>
          ${icon('chev')}<span>${t(list.length ? 'idleMore' : 'idleOnly', { n: idle.length })}</span></button>` : nothing}
        ${idle.length && this.showIdle ? html`<div class="mb-here-grid" role="list" aria-label=${t('idle')}>${repeat(idle, (x) => x.key, (x) => this.#cell(x))}</div>` : nothing}
      </div>` : html`<p class="mb-empty">${t('nothingFound')}</p>`}
    </section>`;
  }

  /* ─── Features ─── */

  /** A feature: its name, its kind (or what it waits for), Open while it is on, and its switch. @param {any} m */
  #feature(m) {
    const page = pageOf(m);
    const open = this.sheet !== null && 'module' in this.sheet && this.sheet.module === m.id;
    return html`<div class=${open ? 'mb-here is-open' : 'mb-here'} role="listitem" data-module=${m.id} ${actions({ name: m.name, items: () => this.#menuOf(m) })}>
      <span class="mb-glyph" aria-hidden="true">${icon(glyphOf(m))}</span>
      <span class="mb-text">
        <a class="mb-name" href=${modHref(m)} title=${m.name} aria-current=${open ? 'true' : nothing} @click=${this.#go}>${m.name}</a>
        ${isExternal(m) || isWaiting(m) ? this.#moduleState(m) : html`<span class="mb-sub">${kindName(String(m.category || ''))}</span>`}
      </span>
      <span class="mb-act">${page ? html`<cd-button small ghost label=${t('open')} full-label=${t('actionOf', { action: t('open'), name: m.name })} href=${page}></cd-button>` : nothing}${isExternal(m) ? nothing : this.#switch(m)}</span>
    </div>`;
  }

  #features() {
    const list = features(this.mods, KINDS);
    if (!list.length) return nothing;
    return html`<section class="mb-sec" data-part="features" aria-label=${t('features')}>
      <div class="mb-sec-head"><h2>${t('features')}</h2><cd-help label=${t('featuresAbout')} .text=${t('featuresHelp')}></cd-help></div>
      <div class="mb-panel"><div class="mb-here-grid" role="list">${repeat(list, (m) => m.id, (m) => this.#feature(m))}</div></div>
    </section>`;
  }

  /* ─── Brands ─── */

  /** @param {import('../lib/brands.js').Brand} b */
  #brandHref(b) { return b.modules.length === 1 ? modHref(b.modules[0]) : modulesHref({ brand: b.slug }); }

  /** What a brand's tile says of its size. @param {import('../lib/brands.js').Brand} b */
  #sizeOf(b) { return b.many ? t('manyDevices') : b.devices ? t('deviceCount', { n: b.devices }) : t('software'); }

  /** What a module's row says of its size: its models, or Many for a whole family. @param {any[]} devices */
  #countOf(devices) {
    const c = modelCount(devices);
    return c.many ? t('manyDevices') : t('deviceCount', { n: c.n });
  }

  /** @param {import('../lib/brands.js').Brand} b @param {boolean} open */
  #tile(b, open) {
    const name = brandName(b.name);
    const kinds = b.kinds.filter(Boolean).sort((x, y) => (KINDS.indexOf(x) + 1 || 99) - (KINDS.indexOf(y) + 1 || 99));
    const label = [t('tileName', { name, on: t('onOfLong', { on: b.on, n: b.modules.length }), what: this.#sizeOf(b) }), ...kinds.map(kindName), ...(b.waiting ? [t('waiting')] : [])].join(', ');
    return html`<div role="listitem"><a class=${open ? 'mb-tile is-open' : 'mb-tile'} href=${this.#brandHref(b)} data-brand=${b.slug} aria-current=${open ? 'true' : nothing} aria-label=${label}
        @click=${(/** @type {MouseEvent} */ e) => {
          if (open && e.button === 0 && !(e.ctrlKey || e.metaKey || e.shiftKey || e.altKey)) { e.preventDefault(); this.keepFocus = true; this.#close(); } else this.#go(e);
        }} ${actions({ name, items: () => (b.modules.length === 1 ? this.#menuOf(b.modules[0]) : b.modules.map((m) => ({ label: shortName(m, b.name), icon: glyphOf(m), href: modHref(m) }))) })}>
      <span class="mb-line"><span class="mb-brand" title=${name}>${name}</span>
      ${b.waiting ? html`<span class="mb-on">${state(t('foundOff'), 'warn')}</span>` : b.on ? html`<span class="mb-on">${t('onCount', { n: b.on })}</span>` : nothing}</span>
      <span class="mb-line"><span class="mb-kinds">${kinds.map((k) => html`<span title=${kindName(k)}>${icon(KIND[k]?.[0] || 'chip')}</span>`)}</span>
      <span class="mb-num">${this.#sizeOf(b)}</span></span>
    </a></div>`;
  }

  /** The button that adds a light on the network of `k`'s kind. @param {{ id: string, name: string }} k */
  #addLight(k) {
    const here = onThisPc();
    return html`<cd-button small label=${t('addLight')} full-label=${t('addLightFull', { name: k.name })} ?disabled=${!here} title=${here ? nothing : t('onlyHere')}
      data-netlight=${k.id} @click=${() => this.#openLight(k.id)}></cd-button>`;
  }

  /** @param {string} kind */
  #openLight(kind) {
    addNetLightDialog({ kind, onAdded: () => { loadDevices(true).catch(() => {}); refreshStatus().catch(() => {}); this.#load(); } });
  }

  /** A tile of a kind of light on the network: it opens the dialog that adds one. @param {{ id: string, name: string }} k */
  #lightTile(k) {
    const here = onThisPc();
    return html`<div role="listitem"><button type="button" class="mb-tile mb-tile-net" data-netlight=${k.id} aria-label=${t('netLightOf', { name: k.name })}
        ?disabled=${!here} title=${here ? nothing : t('onlyHere')} @click=${() => this.#openLight(k.id)}>
      <span class="mb-line"><span class="mb-brand" title=${k.name}>${k.name}</span></span>
      <span class="mb-line"><span class="mb-kinds"><span title=${t('onNetwork')}>${icon('link')}</span></span><span class="mb-num">${t('onNetwork')}</span></span>
    </button></div>`;
  }

  /** The brands' tiles, with the kinds of network light that have no tile of their own in the order of the names. @param {import('../lib/brands.js').Brand[]} list @param {string | undefined} open */
  #tiles(list, open) {
    const names = new Set(list.map((b) => b.name.toLowerCase()));
    const lights = this.kind ? [] : NET_LIGHT_KINDS.filter((k) => !names.has(k.name.toLowerCase())).sort((a, b) => a.name.localeCompare(b.name));
    /** @type {unknown[]} */
    const out = [];
    for (const b of list) {
      if (!b.here && b.name !== ANY) while (lights.length && lights[0].name.localeCompare(b.name) < 0) out.push(this.#lightTile(/** @type {any} */ (lights.shift())));
      if (b.name === ANY) while (lights.length) out.push(this.#lightTile(/** @type {any} */ (lights.shift())));
      out.push(this.#tile(b, b.slug === open));
    }
    for (const k of lights) out.push(this.#lightTile(k));
    return out;
  }

  #brands() {
    // One kind of hardware: its modules alone, so a tile counts and opens only those.
    const list = brandList(this.kind ? this.mods.filter((m) => m.category === this.kind) : this.mods).filter((b) => b.name !== OWN);
    const open = this.brand?.slug;
    // The kinds of hardware there are, in one order; what is only software has its place in Features.
    const kinds = KINDS.filter((k) => this.mods.some((m) => m.category === k && !isFeature(m)));
    return html`<section class="mb-sec" data-part="brands" aria-label=${t('brands')}>
      <div class="mb-sec-head"><h2>${t('brands')}</h2><cd-help label=${t('brandsAbout')} .text=${[t('brandsHelp'), t('brandsHelpMany')]}></cd-help>
        ${kinds.length > 1 ? html`<cd-select class="mb-kind" small label=${t('kindOf')} hide-label .options=${[{ value: '', label: t('allKinds') }, ...kinds.map((k) => ({ value: k, label: kindName(k) }))]} .value=${this.kind}
          @change=${(/** @type {Event} */ e) => { this.kind = String(/** @type {any} */ (e.currentTarget).value); }}></cd-select>` : nothing}</div>
      <div class="mb-grid" role="list">${this.#tiles(list, open)}</div>
    </section>`;
  }

  /* ─── The search ─── */

  /** @param {string} q */
  #search(q) {
    this.query = q;
    if (q.length < 2) return;
    loadSupported().then(() => this.requestUpdate(), () => {});
  }

  /** What a search finds: brands, modules and hardware. @param {string} q */
  #hits(q) {
    const brands = brandList(this.mods).filter((b) => b.name !== OWN && searchHit(q, b.name, brandName(b.name)));
    // A brand's only module is the brand's row.
    const single = new Set(brands.filter((b) => b.modules.length === 1).map((b) => b.modules[0].id));
    const mods = this.mods.filter((m) => !single.has(m.id) && searchHit(q, m.name, m.english, m.vendor, m.category, kindName(m.category)));
    const sensors = (Array.isArray(store.supported) ? store.supported : []).filter((/** @type {any} */ x) => x.type === 'sensor');
    /** @type {any[]} */
    const hw = hardwareSearch(q, { modules: this.mods, rules: this.rules, sensors, leftOut: Array.isArray(this.data?.left_out) ? this.data.left_out : [] });
    const lights = NET_LIGHT_KINDS.filter((k) => searchHit(q, k.name, k.id));
    return { brands, mods, hw, lights, own: makerHits((texts) => searchHit(q, ...texts)) };
  }

  /** @param {any} x @param {number} i */
  #hardwareRow(x, i) {
    const m = x.module;
    const [word, tone] = VERDICT[x.verdict];
    const name = x.family ? x.usb : `${x.vendor && !x.name.startsWith(x.vendor) ? `${x.vendor} ` : ''}${x.name}`;
    // Left out on purpose: why, and no rule to offer (the service would refuse it).
    const why = x.verdict === 'left_out' && x.why ? `${x.why[0].toUpperCase()}${x.why.slice(1)}.`.replace(/\.\.$/, '.') : '';
    const here = onThisPc();
    const verdict = state(t(word), tone);
    const rule = x.family && x.rule && m;
    return {
      key: `d:${i}:${x.name}:${x.usb}`, glyph: m ? glyphOf(m) : 'sensors', name, kind: t(x.sensor ? 'isSensor' : x.family ? 'isUsb' : 'isDevice'),
      why: !!why, info: why || (x.family ? m?.name ?? '' : x.usb ? html`<code>${x.usb}</code>` : x.connection || ''),
      href: x.sensor ? '#/settings/pc' : m ? modHref(m) : '',
      side: rule ? html`${verdict}<cd-button small label=${t('makeRule')} ?disabled=${!here} title=${here ? nothing : t('onlyHere')}
          href=${here ? modHref(m, ['rule', x.usb]) : ''}></cd-button>` : html`${x.here ? state(t('onThisPc'), 'ok') : nothing}${verdict}`,
      pick: x.family || x.sensor || (m?.devices || []).length <= LONG_LIST ? '' : x.name,
    };
  }

  #results() {
    const q = this.query;
    const { brands, mods, hw, lights, own } = this.#hits(q);
    /** @type {{ key: string, glyph: string, name: string, kind: string, info: unknown, href: string, side: unknown, pick?: string, why?: boolean }[]} */
    const rows = [
      ...brands.map((b) => ({ key: `b:${b.slug}`, glyph: 'modules', name: brandName(b.name), kind: t('isBrand'), info: this.#sizeOf(b), href: this.#brandHref(b), side: html`<span class="mb-r-on">${t('onOfLong', { on: b.on, n: b.modules.length })}</span>` })),
      ...lights.map((k) => ({ key: `n:${k.id}`, glyph: 'link', name: k.name, kind: t('isNetLight'), info: t('netLightOf', { name: k.name }), href: '', side: this.#addLight(k) })),
      ...own.map((m) => ({ key: `p:${m.id}`, glyph: 'modules', name: String(m.name), kind: t('isPackage'), info: t('deviceCount', { n: m.products.length }), href: modulesHref({ maker: m.id }), side: makerState(m) })),
      ...mods.map((m) => ({
        key: `m:${m.id}`, glyph: glyphOf(m), name: String(m.name), kind: t('isModule'), info: drivesHardware(m) ? this.#countOf(m.devices) : brandsOf(m).map(brandName).join(', '), href: modHref(m), side: this.#moduleState(m),
      })),
      ...hw.map((x, i) => this.#hardwareRow(x, i)),
    ];
    const n = this.showAll ? rows.length : SEARCH_MAX;
    return html`<section class="mb-sec" data-part="results" aria-label=${t('results', { n: rows.length })}>
      <div class="mb-sec-head"><h2 role="status">${t('results', { n: rows.length })}</h2>
        <cd-help label=${t('resultsAbout')} .text=${[t('helpSupported'), t('helpPossible'), t('helpLeftOut'), t('helpUnknown')]}></cd-help></div>
      <ul class="mb-results">
        ${repeat(rows.slice(0, n), (r) => r.key, (r) => html`<li class=${r.why ? 'mb-result why' : 'mb-result'}>
          <span class="mb-glyph" aria-hidden="true">${icon(r.glyph)}</span>
          ${r.href ? html`<a class="mb-name" href=${r.href} title=${r.name} @click=${(/** @type {MouseEvent} */ e) => { this.pick = r.pick ?? ''; this.#go(e); }}>${r.name}</a>` : html`<span class="mb-name" title=${r.name}>${r.name}</span>`}
          <span class="mb-r-kind">${r.kind}</span>
          <span class="mb-r-info" title=${typeof r.info === 'string' ? r.info : nothing}>${r.info}</span>
          <span class="mb-r-side">${r.side}</span>
        </li>`)}
        ${rows.length ? nothing : html`<li class="mb-result"><span class="mb-glyph" aria-hidden="true">${icon('search')}</span><span class="mb-name">${q}</span>
          <span class="mb-r-kind">${t(parseUsbId(q) ? 'isUsb' : 'isDevice')}</span><span class="mb-r-info"></span><span class="mb-r-side">${state(t('unknown'))}</span></li>`}
      </ul>
      ${rows.length > n ? html`<div><cd-button small label=${t('showAll', { n: rows.length })} @click=${() => { this.showAll = true; }}></cd-button></div>` : nothing}
    </section>`;
  }

  /* ─── The sheet: a brand ─── */

  /** Whether a module is on, in words. @param {any} m */
  #moduleState(m) {
    if (isExternal(m)) return m.installed ? (m.external?.state === 'incomplete' ? state(t('oneEndMissing'), 'warn') : state(t('found'), 'ok')) : state(t('notFound'));
    if (m.connected.length) return state(t('inUse'), 'ok');
    if (isWaiting(m)) return state(t('foundOff'), 'warn');
    return m.installed ? state(t('on'), 'ok') : state(t('off'));
  }

  /** Under a module's name in its brand's sheet: what matters most about it. @param {any} m @param {string} brand */
  #moduleSub(m, brand) {
    if (isExternal(m) || m.connected.length || isWaiting(m)) return this.#moduleState(m);
    const f = m.installed ? this.found.find((x) => x.module === m.id) : null;
    if (f?.state === 'experimental') return state(t('notTested'), 'warn');
    if (f?.state === 'not_open') return state(t('notOpen'));
    return html`<span>${drivesHardware(m) ? this.#countOf(devicesOf(m, brand)) : kindName(String(m.category || ''))}</span>`;
  }

  /** @param {import('../lib/brands.js').Brand} b */
  #brandBody(b) {
    return html`<ul class="mb-mods">${repeat(b.modules, (m) => m.id, (m) => html`<li class="mb-mod" data-module=${m.id} ${actions({ name: m.name, items: () => this.#menuOf(m) })}>
      <span class="mb-glyph" aria-hidden="true">${icon(glyphOf(m))}</span>
      <span class="mb-text">
        <a class="mb-name" href=${modHref(m)} title=${m.name} @click=${this.#go}>${shortName(m, b.name)}</a>
        <span class="mb-sub">${this.#moduleSub(m, b.name)}</span>
      </span>
      ${isExternal(m) ? html`<span></span>` : this.#switch(m)}
      <span class="mb-chev" aria-hidden="true">${icon('chev')}</span>
    </li>`)}</ul>`;
  }

  /* ─── The sheet: a module ─── */

  /** @param {any} m */
  #moduleBody(m) {
    const b = this.brand;
    const back = b && b.modules.length > 1 ? b : null;
    const page = pageOf(m);
    const maker = makerUrl(m);
    const s = /** @type {any} */ (this.sheet);
    const [what, which] = s?.more ?? [];
    const fits = what === 'new' ? fitFromLink(which) : null;
    const start = fits ? { fits } : what === 'rule' ? { usb: which || '' } : null;
    return html`<div class="mbs">
      ${back ? html`<a class="mbs-back" href=${modulesHref({ brand: back.slug })} aria-label=${t('backTo', { name: brandName(back.name) })} @click=${this.#go}>${icon('chev')}<span>${brandName(back.name)}</span></a>` : nothing}
      <div class="mbs-top">
        ${isExternal(m) ? this.#moduleState(m) : this.#switch(m, true)}
        <cd-help label=${t('aboutOf', { name: m.name })} .text=${[m.about, m.kind in KIND_HELP && t(KIND_HELP[m.kind])].filter(Boolean)}></cd-help>
        <span class="mbs-grow"></span>
        ${maker ? html`<a class="btn sm" href=${maker} target="_blank" rel="noopener noreferrer" data-role="module-maker">${icon('external')}<span>${t(m.installed ? 'makersPage' : 'getFrom', { vendor: m.vendor })}</span></a>` : nothing}
        ${page ? html`<cd-button small label=${t('open')} full-label=${t('actionOf', { action: t('open'), name: m.name })} href=${page}></cd-button>` : nothing}
      </div>
      ${isExternal(m) ? this.#external(m) : nothing}
      ${m.id === AGENTS_MODULE && m.installed ? html`<cd-agents></cd-agents>` : nothing}
      ${drivesHardware(m) ? this.#hereOf(m) : nothing}
      ${m.installed && m.switches?.length ? html`<cd-module-switches .module=${m} .here=${onThisPc()} @changed=${() => this.#load()}></cd-module-switches>` : nothing}
      ${takesCustom(m) || this.refused.some((r) => r.module === m.id) ? keyed(m.id, html`<cd-module-custom .module=${m} .here=${onThisPc()} .start=${start}
        @changed=${() => { this.#loadRules(); this.#load(); }} @editor-closed=${() => this.#editorClosed(m)} ${this.#whenCustom()}></cd-module-custom>`) : nothing}
      ${drivesHardware(m) || m.devices.length ? this.#devicesOf(m) : nothing}
    </div>`;
  }

  /** `/custom`: to the custom hardware, once it is there. */
  #whenCustom() {
    if (!this.scrollCustom) return nothing;
    this.scrollCustom = false;
    let left = 40;
    const go = () => {
      const part = this.querySelector('[data-part="custom"]');
      if (part) part.scrollIntoView({ block: 'start' }); else if (left-- > 0 && this.isConnected) setTimeout(go, 50);
    };
    setTimeout(go, 0);
    return nothing;
  }

  /** The address of an editor is done with once it closes. @param {any} m */
  #editorClosed(m) {
    const s = this.sheet;
    if (!s || !('module' in s) || !['new', 'rule'].includes(s.more[0])) return;
    this.sheet = { module: m.id, more: [] };
    this.route = [m.id];
    history.replaceState(history.state, '', modHref(m));
  }

  /** What was found of another maker's software: a virtual cable's two ends, and other cables. @param {any} m */
  #external(m) {
    const x = m.external || {};
    const ends = x.cable ? [x.cable.playback?.name, x.cable.recording?.name].filter(Boolean).join(' · ') : '';
    const others = Array.isArray(x.others) ? x.others : [];
    if (!x.cable && !others.length && !x.error) return nothing;
    return html`${problems([x.error])}
      ${x.cable ? html`<ul class="mb-items" data-role="module-external-found"><li class="mb-item"><span class="mb-item-name">${x.cable.name}</span><span class="mb-item-sub" title=${ends}>${ends}</span></li></ul>` : nothing}
      ${others.length ? html`<section class="mbs-part" data-role="module-external-others" aria-label=${t('otherCables')}><h3>${t('otherCables')}</h3>
        <ul class="mb-items">${others.map((/** @type {any} */ c) => html`<li class="mb-item is-single"><span class="mb-item-name">${c.name}</span></li>`)}</ul></section>` : nothing}`;
  }

  /** A module's devices on this PC. @param {any} m */
  #hereOf(m) {
    /** @type {import('../lib/brands.js').Here[]} */
    const list = thisPc([m], this.found.filter((f) => f.module === m.id)).filter((x) => x.state !== 'on' && !(x.state === 'off' && !this.found.some((f) => f.module === m.id)));
    return html`<section class="mbs-part" data-part="here" aria-label=${t('onThisPc')}>
      <h3>${t('onThisPc')}</h3>
      ${list.length ? html`<ul class="mb-items">${repeat(list, (x) => x.key, (x) => html`<li class="mb-item">
        <span class="mb-item-name" title=${x.name}>${x.count > 1 ? t('count', { name: x.name, n: x.count }) : x.name}</span>
        <span class="mb-item-sub">${x.state === 'off' ? state(t('found'), 'warn') : state(t(STATE[x.state][0]), STATE[x.state][1])}</span>
        <span class="mb-item-act">${x.state === 'off' ? nothing : html`${x.device && x.device.kind !== 'lcd' && m.adds.includes('channels') ? html`<cd-button small ghost label=${t('fansAndStrips')} href=${deviceHref(x.device.id, 'layout')}></cd-button>` : nothing}${this.#hereAction(x)}`}</span>
      </li>`)}</ul>` : html`<p class="mbs-none">${t('noneFound')}</p>`}
    </section>`;
  }

  /** Every device a module supports: tested ones, those that should work, and those of device rules. @param {any} m */
  #devicesOf(m) {
    const all = [
      ...m.devices,
      ...this.rules.filter((r) => r.module === m.id).map((r) => ({ name: r.name, vendor: r.vendor, vid: String(r.usb).split(':')[0], pid: String(r.usb).split(':')[1], rule: true })),
    ];
    const long = all.length > LONG_LIST;
    const q = long ? this.devQuery.trim() : '';
    const brands = brandsOf(m);
    const shown = all.filter((d) => !q || searchHit(q, d.name, d.vendor, usbId(d), d.features, d.connection))
      .sort((a, b) => Number(!!b.found) - Number(!!a.found) || Number(!!a.via) - Number(!!b.via));
    const groups = /** @type {const} */ ([
      ['tested', 'testedHelp', shown.filter((d) => d.tested)],
      ['untested', 'untestedHelp', shown.filter((d) => !d.tested && !d.rule)],
      ['viaRules', 'viaRulesHelp', shown.filter((d) => d.rule)],
    ]);
    /** The brand in front where the heading doesn't say it. @param {any} d */
    const nameOf = (d) => (d.vendor && (brands.length > 1 || (d.vendor !== m.vendor && !brands.includes(d.vendor))) && !namesOf(d.vendor).some((n) => d.name.startsWith(n)) ? `${d.vendor} ${d.name}` : d.name);
    return html`<section class="mbs-part" data-part="devices" aria-label=${t('supportedDevices')}>
      <div class="mbs-head"><h3>${t('supportedDevices')}</h3><span class="mbs-n">${all.length}</span></div>
      ${long ? html`<label class="mod-search-box mbs-find">${icon('search')}<input type="search" placeholder=${t('findDeviceShort')} aria-label=${t('findDevice', { name: m.name })} autocomplete="off"
        .value=${live(this.devQuery)} @input=${(/** @type {Event} */ e) => { this.devQuery = /** @type {HTMLInputElement} */ (e.currentTarget).value; }}></label>` : nothing}
      ${shown.length ? groups.map(([word, help, list]) => (list.length ? html`
        <div class="mbs-sub" data-group=${word}><h4>${t(word)}</h4><span class="mbs-n">${list.length}</span><cd-help label=${t(word)} .text=${t(help)}></cd-help>
          ${word === 'untested' && m.installed && !this.data.experimental_drivers ? html`<a class="mb-aside" href=${EXPERIMENTAL_HREF} @click=${() => this.#toExperimental()}>${t('experimentalLink')}</a>` : nothing}</div>
        <ul class="mbs-devs">${list.map((d) => html`<li><span class="mbs-dev" title=${[nameOf(d), d.connection, (d.features || []).join(', ')].filter(Boolean).join('\n')}>${nameOf(d)}</span>
          ${d.found ? state(t('onThisPc'), 'ok') : html`<span></span>`}
          ${usbId(d) ? html`<code>${usbId(d)}</code>` : html`<span class="mbs-via" title=${d.connection || nothing}>${d.connection || ''}</span>`}</li>`)}</ul>` : nothing))
    : html`<p class="mbs-none">${t('noneMatch')}</p>`}
    </section>`;
  }

  /* ─── The page ─── */

  #sheetBody() {
    const s = this.sheet;
    if (!s || !this.data) return nothing;
    if ('add' in s) return html`<cd-maker-add .repository=${s.add} @added=${(/** @type {CustomEvent} */ e) => location.replace(modulesHref({ maker: e.detail }))}></cd-maker-add>`;
    if ('maker' in s) return keyed(s.maker, html`<cd-maker .maker=${makerOf(s.maker)}></cd-maker>`);
    if (this.module) return this.#moduleBody(this.module);
    return this.brand ? this.#brandBody(this.brand) : nothing;
  }

  #page() {
    if (this.failed) {
      return html`<cd-empty heading=${this.failed.old ? t('tooOld') : t('loadFailed', { error: this.failed.error })}
        .actions=${this.failed.old ? null : html`<cd-button label=${t('tryAgain')} icon="refresh" @click=${() => this.#load()}></cd-button>`}></cd-empty>`;
    }
    if (!this.data) return html`<p class="mbs-none" role="status">${t('loading')}</p>`;
    // Rule files like no device Candela knows belong to no module: listed here, once.
    const lost = this.refused.some((r) => !r.module)
      ? html`<cd-module-custom .lost=${true} .here=${onThisPc()} @changed=${() => { this.#loadRules(); this.#load(); }}></cd-module-custom>`
      : nothing;
    return this.query.length >= 2 ? this.#results() : html`${this.#thisPc()}${lost}${makersSection(this.sheet && 'maker' in this.sheet ? this.sheet.maker : '', this.#go)}${this.#features()}${this.#brands()}`;
  }

  render() {
    const open = !!this.data && !!this.sheetName;
    return html`<cd-page heading=${t('title')} .actions=${html`${addButton(this.#go)}<label class="mod-search-box mb-search">${icon('search')}<input type="search" class="mod-search" placeholder=${t('searchShort')} aria-label=${t('search')} autocomplete="off"
          @input=${(/** @type {Event} */ e) => this.#search(/** @type {HTMLInputElement} */ (e.currentTarget).value.trim())}></label>`}>
      ${this.#page()}
      <cd-sheet class="mb-sheet" heading=${this.sheetName} .open=${live(open)} .body=${() => this.#sheetBody()} @close=${() => this.#closed()}></cd-sheet>
    </cd-page>`;
  }
}
customElements.define('cd-modules-page', ModulesPage);

PAGES.modules = litPage('cd-modules-page', { title: t('title'), key: () => 'modules' });
