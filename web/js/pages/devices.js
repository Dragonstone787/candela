// @ts-check
// Devices (`#/devices`, `#/devices/<id>/<tab>`, `#/devices/group:memory`):
// the list of devices beside the open one (docs/develop/website.md, "The pages"), in the
// kit's <cd-split> as Cooling's and Performance's. Where there is room (a page
// of 768 px or more: a window of 900 px) the list stays on the left and the
// device takes the rest, up to a largest width; narrower, the list alone, and a
// device on a page of its own. `#/devices` opens the device seen last, unless
// the list shows as a grid of drawings (its head's view switch, kept in this
// browser): the grid is the whole page then, and a device opened from it has
// the page to itself too, with a way back to the grid and no list beside it.
//
// The shell's header carries the open device: its name, a badge only when its
// state isn't the usual one (turned off, handed back, paused for a game, not
// answering…; the list's dot says it runs), and three controls: its brightness
// (when Candela lights it; Take back in its place while it is handed back), the
// power switch and a ⋯ menu (Identify, Hand back or Take back, Rename); under
// the name its facts and live readings. The memory sticks as one (`group:memory`) have the same header,
// its actions acting on every stick, and tabs of their own. Its tabs, only
// those it has (devices/model.js, tabsOf), head the device's column, at the
// same place for every device, over the tab they show and sticking to the top
// while it scrolls: tabs with links (kit/tabs.js), so each has an address
// (`#/devices/<id>/<tab>`) and the arrow keys go through them. An address
// without a tab opens the one open on that device last (in this browser), else
// its first, and then names it. The page key stays the same for every device,
// so opening another keeps the list where it was.
//
// Parts: devices/list.js (the list and the grid), devices/detail.js (the
// device: facts, live readings, the tabs and the tab), devices/tabs.js (the
// tabs built with h()), devices/settings.js (Settings and About),
// devices/group.js (the memory sticks as one), devices/notices.js (other
// programs, modules, PawnIO), devices/unopened.js (what couldn't be opened), devices/handback.js (Hand back and Take back),
// devices/model.js (the words, no DOM).

import { CdElement, icon } from '../base/element.js';
import { litPage } from '../base/page.js';
import { html, nothing, render } from '../base/lit.js';
import {
  api, deviceHref, loadDevices, loadLayout, LONG_TIMEOUT, on, PAGES, reportError, setTitle, storage, store,
} from '../core.js';
import { fanChannelsOf, findDevice, GROUP_KIND, GROUP_NAME, lcdFor, loadFans, loadLcds, loadScene, optionsIn, patchDevice } from '../data.js';
import { cachedDrawing, getDrawing, identifyDevice } from '../drawings.js';
import { canDetect } from '../editors/detect.js';
import { claimHeader, releaseHeader } from '../shell/header.js';
import { onThisPc, refreshStatus } from '../shell.js';
import { isObj, mod } from '../lib/util.js';
import { handBackOf, handBackText, screenCanHandBack, screenTries } from '../lib/devices.js';
import '../kit/button.js';
import '../kit/card.js';
import '../kit/layout.js';
import '../kit/display.js';
import '../kit/menu.js';
import '../kit/slider.js';
import '../kit/steps.js';
import '../kit/switch.js';
import '../kit/tabs.js';
import { GROUP_TABS, groupBrightness, groupFacts, groupHandBack, groupMembersOf, groupState, groupTakeBack, loadGroups, setGroupEnabled } from './devices/group.js';
import { addDashboardWindow, listOrder } from './devices/list.js';
import './devices/unopened.js';
import { mountNotices } from './devices/notices.js';
import { mayReconnect, reconnect, reconnectLabel } from './devices/reconnect.js';
import { isLit, openingTab, screenTrouble, setupStart, stateOf, stillOnly, TABS, tabsOf, usualState } from './devices/model.js';
import { layoutWarning, screenOwner, setEnabled, standaloneLcds } from './devices/tabs.js';
import { handBack, takeBack } from './devices/handback.js';
import { deviceInfo } from './devices/detail.js';
import { messages } from '../lib/i18n.js';

/** The page's words, in one place. */
const tr = messages('devices', {
  title: 'Devices',
  missing: 'Device not found',
  missingText: 'It may be unplugged, turned off, or held by another program.',
  lookAgain: 'Look again',
  all: 'All devices',
  loadFailed: 'Couldn’t load the devices',
  tryAgain: 'Try again',
  ledWarn: 'The LED counts of the drawing and the driver differ',
  checkIt: ' (check it)',
  brightFailed: 'Couldn\'t change the brightness of {name}',
  takeBackOffDetail: 'Turn it on, and drive it again',
  takeBackDetail: 'Drive it again',
  handBackDetail: 'Until you take it back',
  takeBackWhy: 'Candela opens it again and drives it, with what went with it',
  takeBack: 'Take back',
  handBack: 'Hand back',
  takingBack: 'Taking back…',
  onlyHere: 'Only on the PC Candela runs on',
  rescanFailed: 'Rescan failed',
  brightness: '{name} brightness',
  brightOff: 'Candela doesn’t light it now',
  brightTitle: 'Its brightness, on top of the overall brightness',
  use: 'Use {name}',
  on: 'On',
  off: 'Off',
  turnOff: 'Turn it off: Candela sends it nothing, so its own lighting or another program has it, until you turn it on again. Saved, like Hand back always',
  turnOn: 'Turn it on',
  identify: 'Identify',
  identifySticks: 'Blink every stick white a few times',
  takeBackSticks: 'Drive the sticks again',
  handBackSticks: 'Until you take them back',
  handedBack: 'Handed back',
  running: 'Running',
  notRunning: 'Not running',
  turnedOff: 'Turned off',
  rename: 'Rename',
  identifyTitle: 'Blink it white a few times, to find it',
  more: 'More for {name}',
  'first.programs': 'Close other lighting programs',
  'first.programsHeld': 'They hold your devices: see the note above.',
  'first.programsNone': 'None is running.',
  'first.modules': 'Turn on the modules for your hardware',
  'first.modulesText': 'Each kind of hardware is a module: search for your device there.',
  'first.scan': 'Look for devices',
  'first.scanText': 'Rescan once the modules are on.',
  'first.place': 'Place them on the layout, and pick an effect',
  'first.placeText': 'So effects know where each device is.',
  'first.heading': 'No devices yet',
  'first.text': 'Candela found no lighting, fans or screens it can drive on this PC. Four steps to the first one:',
  'first.steps': 'Getting started',
  openModules: 'Open Modules',
  rescan: 'Rescan',
  rescanning: 'Rescanning…',
  addWindow: 'Add a dashboard window',
  addWindowTitle: 'A dashboard full screen on a monitor',
  demo: 'Demo devices and OpenRGB',
  loading: 'Loading the devices…',
  looking: 'Looking…',
  lookAgainTitle: 'Look for devices again',
});

/** This browser's choices: the view of the list, the device seen last, the tab open last on each device. */
const VIEW_KEY = 'devices.view';
const LAST_KEY = 'devices.last';
const TABS_KEY = 'devices.tabs';
/** The devices whose tab is kept: the most recent. */
const TABS_KEPT = 64;

/** The tab open last on a device, in this browser. @param {string} id */
function lastTab(id) {
  const all = storage.get(TABS_KEY, null);
  return isObj(all) && typeof all[id] === 'string' ? all[id] : '';
}

/** Keeps the tab open on a device, for the next time it opens without one. @param {string} id @param {string} tab */
function keepTab(id, tab) {
  const got = storage.get(TABS_KEY, null);
  /** @type {Record<string, string>} */
  const all = isObj(got) ? got : {};
  if (all[id] === tab) return;
  // The newest last, so the oldest go first.
  delete all[id];
  all[id] = tab;
  const ids = Object.keys(all);
  for (const old of ids.slice(0, Math.max(0, ids.length - TABS_KEPT))) delete all[old];
  storage.set(TABS_KEY, all);
}

/** A window this wide or wider shows the list beside the device (a page of 768 px). */
const SPLIT = '(min-width: 900px)';

class DevicesPage extends CdElement {
  static properties = {
    route: { attribute: false },
    wide: { state: true },
    grid: { state: true },
    failed: { state: true },
    renaming: { state: true },
    scanning: { state: true },
    identifying: { state: true },
    handing: { state: true },
  };

  constructor() {
    super();
    /** @type {string[]} */
    this.route = [];
    this.mq = matchMedia(SPLIT);
    this.wide = this.mq.matches;
    this.grid = storage.get(VIEW_KEY, 'list') === 'grid';
    /** @type {Error | null} */
    this.failed = null;
    this.renaming = false;
    this.scanning = false;
    this.identifying = false;
    /** Hand back or Take back is on its way. */
    this.handing = false;
    /** The notes above the page (devices/notices.js): one element, which stays while what is under it changes. */
    this.notes = document.createElement('div');
    this.notes.className = 'dv-notes';
    this.notesOn = false;
    /** Everything the tabs depend on has loaded (screens, fans): a wrong tab can be told. */
    this.ready = false;
    /** The device's facts and live readings under its name in the header: one element, filled anew. */
    this.info = document.createElement('div');
    this.info.className = 'shell-description dv-head-info';
    this.info.dataset.part = 'device-info';
    /** The device whose drawing was asked for: its product's name goes in the header, its LEDs are checked on LED layout. */
    this.drawn = '';
  }

  connectedCallback() {
    super.connectedCallback();
    const again = () => this.requestUpdate();
    for (const ev of ['devices', 'devstatus', 'fans', 'fans-live', 'lcds', 'layout', 'drawing', 'groups', 'profile', 'status', 'features', 'device-mode', 'handback']) on(ev, again, this.life);
    this.mq.addEventListener('change', () => { this.wide = this.mq.matches; }, { signal: this.life });
    this.addEventListener('sums', again, { signal: this.life });
    this.addEventListener('renamed', () => { this.renaming = false; }, { signal: this.life });
    // Rename from an entry's menu: the device opens, its name a field in the header.
    this.addEventListener('rename', (e) => {
      const id = /** @type {CustomEvent} */ (e).detail;
      if (this.route[0] !== id) location.hash = deviceHref(id);
      this.renaming = true;
    }, { signal: this.life });
    this.addEventListener('view', (e) => this.#setView(/** @type {CustomEvent} */ (e).detail), { signal: this.life });
    // [ and ] step through the devices, in the list's order.
    document.addEventListener('keydown', (e) => this.#step(e), { signal: this.life });
    on('profile-switched', () => { loadScene(true).catch(() => {}); }, this.life);
    this.load();
    const timer = setInterval(() => { if (!document.hidden) this.#quiet(); }, 10000);
    this.life.addEventListener('abort', () => clearInterval(timer), { once: true });
  }

  disconnectedCallback() {
    super.disconnectedCallback();
    releaseHeader(this);
  }

  /** Loads what the page shows; a failure of the devices themselves shows Try again. */
  async load() {
    this.failed = null;
    try {
      await Promise.all([
        loadDevices(true), loadLcds(true).catch(() => null), loadScene(true).catch(() => null),
        store.layout ? null : loadLayout().catch(() => null), loadFans(false).catch(() => null),
        loadGroups().catch(() => null),
      ]);
    } catch (e) {
      this.failed = /** @type {Error} */ (e);
    }
    this.ready = true;
    this.requestUpdate();
  }

  async #quiet() {
    try { await Promise.all([loadDevices(true), loadLcds(true).catch(() => null)]); } catch { /* the page keeps what it has */ }
  }

  /** @param {string} v */
  #setView(v) {
    this.grid = v === 'grid';
    storage.set(VIEW_KEY, this.grid ? 'grid' : 'list');
    if (this.grid && this.route[0]) location.hash = '#/devices';
    else if (!this.grid && !this.route[0]) this.requestUpdate();
  }

  /** @param {KeyboardEvent} e */
  #step(e) {
    // The place of the key: [ and ] on a US keyboard, Ü and + on a German one, one key each.
    if (e.code !== 'BracketLeft' && e.code !== 'BracketRight') return;
    const t = /** @type {HTMLElement} */ (e.target);
    if (e.ctrlKey || e.metaKey || e.altKey || t?.closest?.('input, textarea, select, [contenteditable]') || document.querySelector('dialog[open]')) return;
    const ids = listOrder();
    const at = ids.indexOf(this.route[0] || '');
    if (ids.length < 2) return;
    const next = ids[mod((at < 0 ? -1 : at) + (e.code === 'BracketRight' ? 1 : -1), ids.length)];
    e.preventDefault();
    // Each device opens on its own tab (the one open on it last).
    location.hash = next.startsWith('group:') ? `#/devices/${next}` : deviceHref(next);
  }

  /** What the address opens: a device, a screen of its own, a group, or nothing. */
  #target() {
    const id = this.route[0] || '';
    if (!id) return { kind: 'none' };
    if (id.startsWith('group:') && GROUP_KIND[id.slice(6)]) return { kind: 'group', gid: id.slice(6) };
    const d = findDevice(id);
    const lcd = d ? lcdFor(d, cachedDrawing(id)) : (Array.isArray(store.lcds) ? store.lcds : []).find((l) => l.id === id) || null;
    if (d || lcd) return { kind: 'device', d, lcd };
    return { kind: 'missing', id };
  }

  /** The tabs the open device has. @param {any} d @param {any} lcd */
  #tabs(d, lcd) {
    return tabsOf(d, {
      screen: !!lcd,
      fans: !!d && store.features.fans !== false && ((Array.isArray(d.fan_channels) && d.fan_channels.length > 0) || fanChannelsOf(d.id).length > 0),
      detect: !!d && canDetect(d),
      here: onThisPc(),
      groups: (x, g) => (g === 'mode' ? false : optionsIn(x, g).length > 0),
    });
  }

  willUpdate() {
    const loaded = Array.isArray(store.devices);
    let t = this.#target();
    // A screen built into a device is on that device's Screen tab, not on its
    // own: its own address (an old `#/screens/<id>` link, a bookmark) goes there.
    const owner = t.kind === 'device' && !t.d && t.lcd ? screenOwner(t.lcd) : null;
    if (owner) {
      this.route = [owner.id, 'screen'];
      location.replace(deviceHref(owner.id, 'screen'));
      t = this.#target();
    }
    // Wide, the list beside a device: #/devices opens the one seen last (or the first that needs attention).
    if (loaded && t.kind === 'none' && this.wide && !this.grid) {
      const ids = listOrder();
      const last = storage.get(LAST_KEY, '');
      const pick = ids.includes(last) ? last : ids[0];
      if (pick) {
        location.replace(pick.startsWith('group:') ? `#/devices/${pick}` : deviceHref(pick));
        return;
      }
    }
    // The sticks are one entry of the list only while there are two or more: an
    // address of the group otherwise opens the stick (or the list).
    if (loaded && t.kind === 'group' && (store.groups === null || groupMembersOf(t.gid).length < 2)) {
      const one = store.groups === null ? null : groupMembersOf(t.gid)[0];
      location.replace(one ? deviceHref(one.id) : '#/devices');
      return;
    }
    if (t.kind === 'device' || t.kind === 'group') storage.set(LAST_KEY, this.route[0]);
    if (t.kind === 'device' && this.route[0] !== this.drawn) {
      const id = this.drawn = this.route[0];
      getDrawing(id).then(() => { if (this.route[0] === id) this.requestUpdate(); }, () => {});
    }
    // The address names the tab shown (none asked, or one the device doesn't
    // have), so it can be copied, kept and opened again; the tab is kept for
    // the next time the device opens without one.
    if ((t.kind === 'device' || t.kind === 'group') && this.ready) {
      const tab = t.kind === 'group' ? this.#groupTab() : this.#tab(t);
      if (tab !== this.route[1]) {
        history.replaceState(history.state, '', deviceHref(this.route[0], tab));
        this.route = [this.route[0], tab];
      }
      keepTab(this.route[0], tab);
    }
  }

  /** The tab the open device shows: the address's, else the one open on it last, else its first. @param {{ d?: any, lcd?: any }} t */
  #tab(t) {
    return openingTab(this.route[1], lastTab(this.route[0] || ''), this.#tabs(t.d, t.lcd));
  }

  /** The tab the group shows, as a device's: the address's, else the one open on it last, else its first. */
  #groupTab() {
    return openingTab(this.route[1], lastTab(this.route[0] || ''), [...GROUP_TABS]);
  }

  /**
   * A tab's label: its name, short, and a warning where it needs a look (the
   * LED counts of the drawing and the driver differ). No counts: the header
   * says how many LEDs and fans, and a number beside a name reads as part of it.
   * @param {string} k @param {any} d
   */
  #tabLabel(k, d) {
    const name = TABS[/** @type {keyof typeof TABS} */ (k)];
    const warn = k === 'layout' && !!d && layoutWarning(d);
    return html`<span class="dv-tab-name">${name}</span>${warn ? html`<span class="dv-tab-warn" title=${tr('ledWarn')}>${icon('warn')}<span class="dv-sr">${tr('checkIt')}</span></span>` : nothing}`;
  }

  async #identify(/** @type {any} */ d) {
    this.identifying = true;
    try { await identifyDevice(d, null); } finally { this.identifying = false; }
  }

  /** Identify for every stick at once. @param {any[]} members */
  async #identifyAll(members) {
    this.identifying = true;
    try { await Promise.all(members.filter((d) => d.enabled && !stillOnly(d)).map((d) => identifyDevice(d, null))); } finally { this.identifying = false; }
  }

  /** The device's own brightness (its calibration, as on its Settings tab). @param {any} d @param {number} v @param {any} [slider]  the slider it was set with */
  async #brightness(d, v, slider) {
    const cal = { brightness: v, balance: Array.isArray(d.calibration?.balance) ? d.calibration.balance : [1, 1, 1] };
    try {
      await patchDevice(d.id, { calibration: cal });
      d.calibration = cal;
    } catch (e) {
      reportError(e, tr('brightFailed', { name: d.name }));
      // Not saved: the slider goes back to the brightness the device has.
      if (slider) slider.value = typeof d.calibration?.brightness === 'number' ? d.calibration.brightness : 1;
    }
  }

  async #power(/** @type {any} */ d, /** @type {boolean} */ v) {
    await setEnabled(d, v);
    this.requestUpdate();
  }

  /**
   * Hand back (until taken back, or always) or, once handed back, Take back, as
   * an item of the header's ⋯: for a device, and for a screen of its own but not
   * a dashboard window (no hardware). A device turned off (handed back always,
   * or with the power switch) has Take back too: it turns it on again, with what
   * is turned off on its hardware. Nothing when there is neither.
   * @param {import('./devices/handback.js').HandBackTarget} t
   * @param {any} handed  its hand-back, or null
   * @param {boolean} can  it can be handed back now (on, and hardware)
   * @param {boolean} [off]  it is turned off
   * @returns {import('../kit/menu.js').MenuItem[]}
   */
  #handBackItem(t, handed, can, off = false) {
    if (!handed && !can && !off) return [];
    const here = onThisPc();
    const busy = (/** @type {boolean} */ on) => { this.handing = on; };
    const back = !!handed || off;
    return [{
      label: back ? tr('takeBack') : tr('handBack'), icon: back ? 'link' : 'unlink', value: back ? 'take-back' : 'hand-back',
      detail: here ? (back ? (off ? tr('takeBackOffDetail') : tr('takeBackDetail')) : tr('handBackDetail')) : tr('onlyHere'),
      disabled: !here || this.handing, run: () => (back ? takeBack(t, busy) : handBack(t, busy)),
    }];
  }

  /**
   * Take back, as a button beside the badge of a device handed back: the way
   * out of that state, where its brightness would be (which does nothing then).
   * @param {() => unknown} run
   */
  #takeBackButton(run) {
    const here = onThisPc();
    return html`<cd-button small icon="link" label=${tr('takeBack')} busy-label=${tr('takingBack')} data-role="take-back"
      title=${here ? tr('takeBackWhy') : tr('onlyHere')}
      ?disabled=${!here} ?busy=${this.handing} @click=${async () => {
        await run();
        // The button goes with the state: the focus to the ⋯ in its row, not lost.
        await this.updateComplete;
        requestAnimationFrame(() => {
          if (document.activeElement && document.activeElement !== document.body) return;
          /** @type {HTMLElement | null} */ (document.querySelector('cd-page-header [data-role="more"]'))?.focus();
        });
      }}></cd-button>`;
  }

  /** The header's ⋯ menu. @param {string} name @param {import('../kit/menu.js').MenuItem[]} items */
  #moreMenu(name, items) {
    return html`<cd-menu label=${tr('more', { name })} placement="bottom-end" .items=${items}><cd-button small ghost icon-only icon="more" label=${tr('more', { name })} data-role="more"></cd-button></cd-menu>`;
  }

  /** The state's badge beside the name: none while it runs as usual (the list's dot says so). @param {{ label: string, tone: string, why?: string }} st */
  #badge(st) {
    if (usualState(st)) return nothing;
    return html`<cd-badge class="dv-state-badge" tone=${st.tone || nothing} title=${st.why || nothing}>${st.label}</cd-badge>`;
  }

  /** Rescan, from the missing device's page and the first run. */
  async rescan() {
    this.scanning = true;
    try {
      await api.post('/api/devices/rescan', undefined, { timeout: LONG_TIMEOUT });
      await Promise.all([loadDevices(true), loadLcds(true).catch(() => null)]);
      loadLayout(true).catch(() => {});
      refreshStatus();
    } catch (e) { reportError(e, tr('rescanFailed')); } finally { this.scanning = false; }
  }

  /**
   * The open device's tabs, only those it has: tabs over its tab (the panel),
   * each a link to its address, what it does first and then, after a thin line,
   * how it is set up. In the device's column, not in the page header, so they
   * sit over what they switch and not over the list.
   * @param {any} d @param {any} lcd @param {string} tab
   */
  #tabsEl(d, lcd, tab, tabs = this.#tabs(d, lcd)) {
    const sep = setupStart(tabs);
    const items = tabs.map((k) => ({ value: k, label: this.#tabLabel(k, d), href: deviceHref(this.route[0], k), sep: k === sep }));
    return html`<cd-tabs class="dv-tabs" look="line" panel="dv-tab-body" label=${d?.name || lcd?.name || ''} .items=${items} .value=${tab}></cd-tabs>`;
  }

  /** The brightness slider of the header: a device's, or every stick's at once. @param {string} name @param {number} value @param {boolean} off @param {(v: number, slider: any) => void} set */
  #brightSlider(name, value, off, set) {
    return html`<cd-slider class="dv-head-bright" data-role="brightness" label=${tr('brightness', { name })} hide-label percent
      title=${off ? tr('brightOff') : tr('brightTitle')} ?disabled=${off}
      .value=${value} @change=${(/** @type {any} */ e) => set(e.target.value, e.target)}></cd-slider>`;
  }

  /** The power switch of the header. @param {string} name @param {boolean} on @param {(v: boolean) => void} set */
  #powerSwitch(name, on, set) {
    const here = onThisPc();
    return html`<cd-switch class="dv-power" data-role="enable" label=${tr('use', { name })} hide-label text=${on ? tr('on') : tr('off')} ?checked=${on}
      ?disabled=${!here} title=${here ? (on ? tr('turnOff') : tr('turnOn')) : tr('onlyHere')}
      @change=${(/** @type {any} */ e) => set(e.target.checked)}></cd-switch>`;
  }

  /**
   * The header of the memory sticks as one: what a device's has, each acting
   * on every stick; its ⋯ without Rename, as the group's name is its own.
   * @param {string} gid
   */
  #groupHeader(gid) {
    const members = groupMembersOf(gid);
    const lit = members.filter(isLit);
    const st = groupState(gid);
    const anyOn = members.some((d) => d.enabled);
    const handed = members.some((d) => d.enabled && handBackOf(d));
    const name = GROUP_NAME[gid];
    const busy = (/** @type {boolean} */ on) => { this.handing = on; };
    const here = onThisPc();
    const back = handed || !anyOn;
    const first = lit[0];
    /** @type {import('../kit/menu.js').MenuItem[]} */
    const more = [];
    if (!members.every(stillOnly)) {
      more.push({ label: tr('identify'), icon: 'identify', value: 'identify', detail: tr('identifySticks'),
        disabled: !anyOn || store.features.highlight === false || this.identifying, run: () => { this.#identifyAll(members); } });
    }
    if (anyOn) {
      more.push({
        label: back ? tr('takeBack') : tr('handBack'), icon: back ? 'link' : 'unlink', value: back ? 'take-back' : 'hand-back',
        detail: here ? (back ? tr('takeBackSticks') : tr('handBackSticks')) : tr('onlyHere'),
        disabled: !here || this.handing, run: () => (back ? groupTakeBack(gid, busy) : groupHandBack(gid, busy)),
      });
    }
    return {
      status: this.#badge(st),
      actions: html`<div class="dv-head-actions">
        ${handed ? this.#takeBackButton(() => groupTakeBack(gid, busy))
          : first ? this.#brightSlider(name, typeof first.calibration?.brightness === 'number' ? first.calibration.brightness : 1,
            !anyOn, async (v, slider) => {
              // A stick that didn't take it: the slider shows the first stick's brightness again.
              if (!(await groupBrightness(gid, v))) slider.value = typeof first.calibration?.brightness === 'number' ? first.calibration.brightness : 1;
            }) : nothing}
        ${this.#powerSwitch(name, anyOn, async (v) => { await setGroupEnabled(gid, v); this.requestUpdate(); })}
        ${this.#moreMenu(name, more)}
      </div>`,
    };
  }

  /** What the header shows: the open device, or the page. */
  #header() {
    const t = this.#target();
    const crumbs = [{ label: tr('title'), href: '#/devices' }];
    if (t.kind === 'group') {
      // Its facts where a device's are, so the page under them stays put from one to the other.
      render(html`<p class="dv-facts-line" data-part="facts">${groupFacts(t.gid)}</p>`, this.info);
      return { title: GROUP_NAME[t.gid], description: this.info, crumbs, ...this.#groupHeader(t.gid) };
    }
    if (t.kind === 'missing') return { title: tr('missing'), crumbs };
    if (t.kind !== 'device') return { title: tr('title') };
    const { d, lcd } = t;
    const busy = (/** @type {boolean} */ on) => { this.handing = on; };
    if (!d) {
      const on1 = !!lcd?.enabled && !lcd?.device_off;
      const handed = lcd?.enabled ? handBackOf(lcd) : null;
      const target = /** @type {const} */ ({ kind: 'screen', id: lcd.id, name: lcd.name });
      const items = this.#handBackItem(target, handed, on1 && screenCanHandBack(lcd));
      render(deviceInfo(null, lcd), this.info);
      const st = screenTrouble(lcd) || (handed ? { label: tr('handedBack'), tone: '', why: handBackText(handed) }
        : on1 && lcd.status?.state === 'running' && !screenTries(lcd) ? { label: tr('running'), tone: 'ok' } : { label: on1 ? tr('notRunning') : tr('turnedOff'), tone: '' });
      return {
        title: lcd.name, crumbs, description: this.info, status: this.#badge(st),
        actions: html`<div class="dv-head-actions">
          ${handed ? this.#takeBackButton(() => takeBack(target, busy)) : nothing}
          ${items.length && !handed ? this.#moreMenu(lcd.name, items) : nothing}
        </div>`,
      };
    }
    const own = stateOf(d);
    const st = (own.tone === 'ok' && screenTrouble(lcd)) || own;
    const handed = d.enabled ? handBackOf(d) : null;
    const target = /** @type {const} */ ({ kind: 'device', id: d.id, name: d.name });
    /** @type {import('../kit/menu.js').MenuItem[]} */
    const more = [
      ...(stillOnly(d) ? [] : [{ label: tr('identify'), icon: 'identify', value: 'identify', detail: tr('identifyTitle'),
        disabled: !d.enabled || !!handed || store.features.highlight === false || this.identifying, run: () => { this.#identify(d); } }]),
      ...this.#handBackItem(target, handed, !!d.enabled, !d.enabled),
      ...(mayReconnect(d) ? [{ label: reconnectLabel(), icon: 'refresh', value: 'reconnect', disabled: !onThisPc(), run: () => { reconnect(d); } }] : []),
      { separator: true },
      { label: tr('rename'), icon: 'edit', value: 'rename', run: () => { this.renaming = true; } },
    ];
    render(deviceInfo(d, lcd), this.info);
    return {
      title: d.name, crumbs, description: this.info, status: this.#badge(st),
      actions: html`<div class="dv-head-actions">
        ${handed ? this.#takeBackButton(() => takeBack(target, busy))
          : isLit(d) ? this.#brightSlider(d.name, typeof d.calibration?.brightness === 'number' ? d.calibration.brightness : 1,
            !d.enabled || d.in_engine === false, (v, slider) => { this.#brightness(d, v, slider); }) : nothing}
        ${this.#powerSwitch(d.name, !!d.enabled, (v) => this.#power(d, v))}
        ${this.#moreMenu(d.name, more)}
      </div>`,
    };
  }

  updated() {
    claimHeader(this, this.#header());
    const t = this.#target();
    setTitle(`${t.kind === 'device' ? t.d?.name || t.lcd?.name : t.kind === 'group' ? GROUP_NAME[t.gid] : t.kind === 'missing' ? tr('missing') : tr('title')} – Candela`);
    if (!this.notesOn) {
      this.notesOn = true;
      mountNotices(this.notes, this.life);
    }
  }

  /** The first run: no device yet, and the way to the first one. */
  #first() {
    const here = onThisPc();
    const conflicts = Array.isArray(store.status?.conflicts) && store.status.conflicts.length > 0;
    const steps = [
      { key: 'programs', label: tr('first.programs'), state: conflicts ? 'now' : 'done', detail: conflicts ? tr('first.programsHeld') : tr('first.programsNone') },
      { key: 'modules', label: tr('first.modules'), state: conflicts ? 'next' : 'now', detail: tr('first.modulesText') },
      { key: 'scan', label: tr('first.scan'), state: 'next', detail: tr('first.scanText') },
      { key: 'place', label: tr('first.place'), state: 'next', detail: tr('first.placeText') },
    ];
    return html`<section class="dv-first" data-part="first-run">
      <cd-unopened-devices ?scanning=${this.scanning} @again=${() => this.rescan()}></cd-unopened-devices>
      <cd-empty heading=${tr('first.heading')} text=${tr('first.text')}></cd-empty>
      <cd-steps label=${tr('first.steps')} .steps=${steps}></cd-steps>
      <div class="dv-first-actions">
        <cd-button primary icon="modules" label=${tr('openModules')} href="#/modules"></cd-button>
        <cd-button icon="refresh" label=${tr('rescan')} ?disabled=${!here} ?busy=${this.scanning} busy-label=${tr('rescanning')} @click=${() => this.rescan()}></cd-button>
        <cd-button ghost icon="k-display" label=${tr('addWindow')} ?disabled=${!here} title=${here ? tr('addWindowTitle') : tr('onlyHere')}
          @click=${addDashboardWindow}></cd-button>
        <cd-button ghost label=${tr('demo')} href="#/settings/pc/demo"></cd-button>
      </div>
    </section>`;
  }

  /** Rows and a device that are still loading. */
  #skeleton() {
    return html`<div class="dv-frame${this.wide ? ' split' : ''}" aria-busy="true">
      <div class="dv-list dv-skel-list" role="status"><span class="dv-sr">${tr('loading')}</span>${[0, 1, 2, 3, 4].map(() => html`<div class="dv-skel-row"><span></span><span></span></div>`)}</div>
      ${this.wide ? html`<div class="dv-detail dv-skel-detail"><div class="dv-skel-hero"></div><div class="dv-skel-card"></div></div>` : nothing}
    </div>`;
  }

  render() {
    const notes = this.notes;
    if (this.failed && !Array.isArray(store.devices)) {
      return html`${notes}<cd-empty class="dv-failed" heading=${tr('loadFailed')} text=${this.failed.message || ''}
        .actions=${html`<cd-button primary icon="refresh" label=${tr('tryAgain')} @click=${() => this.load()}></cd-button>`}></cd-empty>`;
    }
    const t = this.#target();
    // Not found yet may be a screen (they load beside the devices): the page waits for both.
    if (!Array.isArray(store.devices) || (t.kind === 'missing' && !this.ready)) return html`${notes}${this.#skeleton()}`;
    const none = !store.devices.length && !standaloneLcds().length;
    if (none && t.kind === 'none') return html`${notes}${this.#first()}`;
    const open = t.kind !== 'none';
    const tab = t.kind === 'device' ? this.#tab(t) : t.kind === 'group' ? this.#groupTab() : '';
    /** @type {unknown} */
    let detail = nothing;
    if (t.kind === 'missing') {
      const here = onThisPc();
      detail = html`<div class="dv-detail" data-part="device-detail"><cd-empty class="dv-missing" heading=${tr('missing')} text=${tr('missingText')}
        .actions=${html`<cd-button primary icon="refresh" label=${tr('lookAgain')} ?disabled=${!here} ?busy=${this.scanning} busy-label=${tr('looking')}
          title=${here ? tr('lookAgainTitle') : tr('onlyHere')} @click=${() => this.rescan()}></cd-button>
          <cd-button label=${tr('all')} href="#/devices"></cd-button>`}></cd-empty></div>`;
    } else if (open) {
      const tabsEl = t.kind === 'device' ? this.#tabsEl(t.d, t.lcd, tab)
        : t.kind === 'group' ? this.#tabsEl(null, { name: GROUP_NAME[t.gid] }, tab, [...GROUP_TABS]) : null;
      detail = html`<cd-device-detail class="dv-detail" .device=${t.kind === 'device' ? t.d : null} .lcd=${t.kind === 'device' ? t.lcd : null}
        group=${t.kind === 'group' ? t.gid : ''} tab=${tab} .tabsEl=${tabsEl} ?renaming=${this.renaming}></cd-device-detail>`;
    }
    // The grid of drawings, with no device open: the whole page.
    if (this.grid && !open) return html`${notes}<cd-device-list class="dv-list" grid></cd-device-list>`;
    // The grid, with a device open: the device alone, under a way back to the
    // grid. The grid is the list then, so no second list stands beside it.
    if (this.grid) {
      return html`${notes}<div class="dv-solo" data-part="device-solo">
        <div class="dv-solo-back"><cd-button ghost icon="chev" label=${tr('all')} href="#/devices"></cd-button></div>
        ${detail}
      </div>`;
    }
    // The kit's list and detail (as Cooling's and Performance's): side by side
    // from a page of 768 px, else the list or the device, with a way back.
    return html`${notes}<cd-split class="dv-split" list="300px" detail="480px" showing=${open ? 'detail' : 'list'} back-label=${tr('all')}
      @back=${(/** @type {Event} */ e) => { e.preventDefault(); location.hash = '#/devices'; }}>
      <cd-device-list class="dv-list" selected=${this.route[0] || ''} ?compact=${this.wide}></cd-device-list>
      ${open ? detail : html`<div class="dv-detail" hidden></div>`}
    </cd-split>`;
  }
}
customElements.define('cd-devices-page', DevicesPage);

PAGES.devices = litPage('cd-devices-page', { title: tr('title'), key: () => 'devices' });
