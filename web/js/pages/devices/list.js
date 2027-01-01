// @ts-check
// The Devices page's list (docs/develop/website.md, "The pages"): the devices in groups
// (needs attention, cooling, components…), each a row of the kit's list
// (<cd-list>, <cd-item>, as Cooling's and Performance's): its drawing in its
// live colours, its name on one line, one useful fact under it, a live value
// and its state's dot; Take back on one handed back; a filter. The same items
// can show as a grid of larger drawings (`grid`), when no device is open, with
// Identify and brightness on each. The head has the count, the view, Rescan
// (devices and screens) and Add a device (a dashboard window, and the screens
// Candela drives, among them).
//
// The drawings draw only while in view and while the page is open
// (kit/device-art.js), so rows out of view cost next to nothing.

import { CdElement, icon } from '../../base/element.js';
import { html, nothing, repeat } from '../../base/lit.js';
import { deviceHref, h, loadDevices, loadLayout, on, reportError, store, toast } from '../../core.js';
import { deviceMode, fanChannelsOf, GROUP_NAME, lcdFor, loadLcds, patchDevice } from '../../data.js';
import { cachedDrawing, getDrawing, identifyDevice, liveLeds } from '../../drawings.js';
import { onThisPc, refreshStatus } from '../../shell.js';
import { messages } from '../../lib/i18n.js';
import { keyLayout, keySign } from '../../lib/key-signs.js';
import { handBackOf, handBackText, screenCanHandBack } from '../../lib/devices.js';
import { lcdModeLabel, supportedScreensDialog } from '../screens.js';
import { addNetLightDialog } from '../netlights.js';
import { addWindowDialog } from '../../editors/lcd-windows.js';
import '../../kit/button.js';
import '../../kit/device-art.js';
import '../../kit/input.js';
import '../../kit/list.js';
import { actions } from '../../kit/menu.js';
import '../../kit/segmented.js';
import '../../kit/slider.js';
import { groupFacts, groupMembersOf } from './group.js';
import { mayReconnect, reconnect, reconnectLabel } from './reconnect.js';
import { groupOf, GROUPS, isLit, matches, needsAttention, rowFact, rowValue, screenTrouble, stateOf, stillOnly } from './model.js';
import { setEnabled, standaloneLcds } from './tabs.js';
import './unopened.js';
import { handBack, takeBack } from './handback.js';

const tr = messages('devices.list', {
  stepKeys: '{before} and {after} open the device before and after',
  devices: { one: '{n} device', other: '{n} devices' },
  attention: { one: '{n} needs attention', other: '{n} need attention' },
  found: 'Rescan found {devices} and {screens}.',
  foundDevices: { one: '{n} device', other: '{n} devices' },
  foundScreens: { one: '{n} screen', other: '{n} screens' },
  rescanDone: 'Rescan done.',
  brightFailed: 'Couldn\'t change the brightness of {name}',
  rescanFailed: 'Rescan failed',
  onlyHere: 'Only on the PC Candela runs on',
  'add.network': 'A light on the network',
  'add.window': 'A dashboard window',
  'add.windowText': 'A dashboard full screen on a monitor',
  'add.screen': 'A screen',
  'add.screenText': 'The screens Candela drives',
  'add.openrgb': 'An OpenRGB server',
  'add.openrgbText': 'Settings › Connections',
  'add.modules': 'Hardware modules',
  'add.modulesText': 'Drivers for more devices',
  rescan: 'Rescan',
  lookAgain: 'Look for devices again',
  rescanning: 'Rescanning…',
  add: 'Add a device',
  list: 'List',
  view: 'View',
  listTitle: 'The list beside the open device',
  grid: 'Grid',
  gridTitle: 'A grid of drawings with their live colours',
  filter: 'Filter devices',
  needsAttention: 'Needs attention',
  running: 'Running',
  handedBack: 'Handed back',
  screenMode: 'Screen · {mode}',
  turnedOff: 'Turned off',
  takeBackName: 'Take back {name}',
  takeBack: 'Take back',
  takingBack: 'Taking back…',
  takeBackTitle: 'Candela opens it again and drives it, with what went with it',
  identify: 'Identify {name}',
  brightness: '{name} brightness',
  noMatch: 'No device matches “{query}”.',
  // An entry's menu (its right click).
  open: 'Open',
  openWindow: 'Open in a new window',
  identifyItem: 'Identify',
  handBack: 'Hand back',
  turnOn: 'Turn on',
  turnOff: 'Turn off',
  rename: 'Rename…',
});

/**
 * An entry of the list: a device, the memory sticks as one group, or a screen
 * that belongs to no lighting device.
 * @typedef {{ key: string, kind: 'device', d: any } | { key: string, kind: 'group', gid: string, members: any[] } | { key: string, kind: 'screen', l: any }} Item
 */

/** The screen built into a device, if any. @param {any} d */
const screenOf = (d) => lcdFor(d, cachedDrawing(d.id));

/** Where each device's LEDs start in the live frames (`GET /api/layout`). @param {string} id */
export const startOf = (id) => {
  const e = (store.layout?.devices || []).find((/** @type {any} */ x) => x.id === id);
  return e && typeof e.led_start === 'number' ? e.led_start : -1;
};

/** The live values a device's row and header read. @param {any} d */
export function liveCtx(d) {
  const lcd = lcdFor(d, cachedDrawing(d.id));
  return {
    chans: fanChannelsOf(d.id),
    live: (/** @type {string} */ k) => store.fanLive.get(k),
    readings: lcd?.status?.readings && typeof lcd.status.readings === 'object' ? lcd.status.readings : {},
    screen: lcd && lcd.enabled ? lcdModeLabel(lcd, lcd.settings?.mode) : '',
  };
}

/** The list's entries, in groups, as the page shows them. @returns {[string, string, Item[]][]} */
export function listGroups() {
  const devs = Array.isArray(store.devices) ? store.devices : [];
  /** @type {Map<string, Item[]>} */
  const by = new Map(GROUPS.map(([k]) => [k, []]));
  // The memory sticks share one entry (like iCUE), once there are two or more.
  const sticks = store.groups !== null ? groupMembersOf('memory') : [];
  const grouped = sticks.length >= 2 ? new Set(sticks.map((d) => d.id)) : new Set();
  for (const d of devs) {
    if (grouped.has(d.id)) {
      if (d.id === sticks[0].id) by.get(groupOf(d))?.push({ key: 'group:memory', kind: 'group', gid: 'memory', members: sticks });
      continue;
    }
    by.get(groupOf(d, screenOf(d)))?.push({ key: d.id, kind: 'device', d });
  }
  for (const l of standaloneLcds()) by.get(screenTrouble(l) ? 'attention' : 'screens')?.push({ key: l.id, kind: 'screen', l });
  return GROUPS.map(([k, label]) => /** @type {[string, string, Item[]]} */ ([k, label, by.get(k) || []])).filter(([, , items]) => items.length);
}

/** The ids of every entry, in the list's order (for [ and ]). */
export const listOrder = () => listGroups().flatMap(([, , items]) => items.map((i) => i.key));

/** "9 devices · 1 needs attention" */
export function countLine() {
  const devs = Array.isArray(store.devices) ? store.devices : [];
  const screens = standaloneLcds();
  const n = devs.length + screens.length;
  const att = devs.filter((d) => needsAttention(d, screenOf(d))).length + screens.filter(screenTrouble).length;
  return [tr('devices', { n }), att ? tr('attention', { n: att }) : ''].filter(Boolean).join(' · ');
}

/** "Add a dashboard window" (editors/lcd-windows.js): once added, it opens, a screen of its own. */
export const addDashboardWindow = () => addWindowDialog({
  onAdded: (/** @type {any} */ w) => loadLcds(true).catch(() => null).then(() => { location.hash = deviceHref(w.id, 'screen'); }),
});

/**
 * What a rescan found, as a toast: how many devices and screens, and what kept
 * any closed (the service's notes, such as a driver turned off), which stays longer.
 * @param {any} r  `POST /api/devices/rescan`'s answer.
 */
function rescanToast(r) {
  const notes = Array.isArray(r?.notes) ? r.notes.filter((/** @type {unknown} */ n) => typeof n === 'string' && n) : [];
  const found = typeof r?.devices === 'number' && typeof r?.lcds === 'number'
    ? tr('found', { devices: tr('foundDevices', { n: r.devices }), screens: tr('foundScreens', { n: r.lcds }) }) : tr('rescanDone');
  if (!notes.length) { toast(found, { kind: 'ok' }); return; }
  toast([found, h('ul', { class: 'rescan-notes' }, notes.map((/** @type {string} */ n) => h('li', {}, n)))], { kind: 'warn', timeout: 15000 });
}

/**
 * The list (or grid) of devices. `selected`: the entry that is open. Each entry
 * links to its device without a tab, so it opens on the tab open on it last
 * (devices.js).
 */
export class CdDeviceList extends CdElement {
  static properties = {
    selected: {},
    grid: { type: Boolean, reflect: true },
    /** Beside a device: the head's buttons as icons, so it keeps to one line. */
    compact: { type: Boolean, reflect: true },
    query: { state: true },
    identifying: { state: true },
    scanning: { state: true },
    taking: { state: true },
  };

  /** The drawings asked for: each once. */
  #asked = new Set();

  constructor() {
    super();
    this.selected = '';
    this.grid = false;
    this.compact = false;
    this.query = '';
    this.identifying = '';
    this.scanning = false;
    /** The entry being taken back. */
    this.taking = '';
  }

  connectedCallback() {
    super.connectedCallback();
    this.dataset.part = 'device-list';
    // A hand-back or take-back (here, on the capture page or elsewhere) changes
    // the rows of what went with it, screens included.
    on('handback', () => this.requestUpdate(), this.life);
    // A screen that stopped, or runs again.
    on('lcds', () => this.requestUpdate(), this.life);
    // The rows' tooltip names the keys as they stand on this keyboard.
    keyLayout().then((m) => { if (m) this.requestUpdate(); });
  }

  /** An entry's drawing, once it has loaded (it asks for it once). @param {string} id */
  #drawing(id) {
    const dr = cachedDrawing(id);
    if (!dr && !this.#asked.has(id)) {
      this.#asked.add(id);
      getDrawing(id).then(() => this.requestUpdate(), () => {});
    }
    return dr;
  }

  /**
   * An entry's drawing in its live colours, as the grid's tiles show it: the
   * lighting it shows (dark with Lights off), none on one turned off or handed back.
   * @param {Item} it @param {string} id @param {boolean} handed @param {{ name: string, off: boolean }} w @param {number} pad
   */
  #art(it, id, handed, w, pad) {
    const d = it.kind === 'device' ? it.d : null;
    const state = handed ? '' : w.off ? 'disconnected' : d && deviceMode(d) === 'off' ? 'off' : '';
    return html`<cd-device-art fill pad=${pad} label=${w.name} .drawing=${this.#drawing(id)} .feed=${liveLeds}
      .start=${!handed && !w.off ? startOf(id) : -1} state=${(pad < 8 && state === 'disconnected' ? '' : state) || nothing}
      note=${handed && pad >= 8 ? tr('handedBack') : nothing}></cd-device-art>`;
  }

  /** @param {any} d */
  async #identify(d) {
    if (this.identifying) return;
    this.identifying = d.id;
    try { await identifyDevice(d, null); } finally { this.identifying = ''; }
  }

  /** @param {any} d @param {number} v @param {any} slider  the slider it was set with */
  async #brightness(d, v, slider) {
    const cal = { brightness: v, balance: Array.isArray(d.calibration?.balance) ? d.calibration.balance : [1, 1, 1] };
    try {
      await patchDevice(d.id, { calibration: cal });
      d.calibration = cal;
    } catch (e) {
      reportError(e, tr('brightFailed', { name: d.name }));
      // Not saved: the slider goes back to the brightness the device has.
      slider.value = typeof d.calibration?.brightness === 'number' ? d.calibration.brightness : 1;
    }
  }

  /**
   * Rescan: Candela looks for devices and screens again (this PC only), and
   * says what it found and what kept any closed, unless `quiet` (the caller
   * says it). Answers the service's answer, or null.
   * @param {{ quiet?: boolean }} [opts]
   * @returns {Promise<any>}
   */
  async rescan({ quiet = false } = {}) {
    if (this.scanning) return null;
    this.scanning = true;
    try {
      const { api, LONG_TIMEOUT } = await import('../../core.js');
      const r = await api.post('/api/devices/rescan', undefined, { timeout: LONG_TIMEOUT });
      this.dispatchEvent(new CustomEvent('rescanned', { detail: r, bubbles: true }));
      await Promise.all([loadDevices(true), loadLcds(true).catch(() => null)]);
      loadLayout(true).catch(() => {});
      refreshStatus();
      if (!quiet) rescanToast(r);
      return r;
    } catch (e) { reportError(e, tr('rescanFailed')); return null; } finally { this.scanning = false; }
  }

  /** The head: count, filter, view, Rescan and Add a device. */
  #head() {
    const here = onThisPc();
    const why = here ? '' : tr('onlyHere');
    const add = [
      { label: tr('add.network'), icon: 'link', detail: 'WLED, Govee, Nanoleaf, Philips Hue, Elgato, LIFX, Twinkly, Yeelight, WiZ', disabled: !here, run: () => addNetLightDialog({ onAdded: () => { loadDevices(true).catch(() => {}); loadLayout(true).catch(() => {}); refreshStatus(); } }) },
      { label: tr('add.window'), icon: 'k-display', detail: tr('add.windowText'), disabled: !here, run: addDashboardWindow },
      // The small screens Candela drives, and what keeps them closed here; found, each is on its device's Screen tab.
      { label: tr('add.screen'), icon: 'lcd', detail: tr('add.screenText'), run: () => supportedScreensDialog({ rescan: () => this.rescan({ quiet: true }) }) },
      { label: tr('add.openrgb'), icon: 'system', detail: tr('add.openrgbText'), href: '#/settings/connections/openrgb' },
      { label: tr('add.modules'), icon: 'modules', detail: tr('add.modulesText'), href: '#/modules' },
    ];
    return html`<div class="dv-list-head">
      <p class="dv-count" role="status">${countLine()}</p>
      <div class="dv-list-tools">
        <cd-button small icon="refresh" label=${tr('rescan')} ?icon-only=${this.compact} title=${why || tr('lookAgain')} ?disabled=${!here} ?busy=${this.scanning} busy-label=${tr('rescanning')}
          data-role="rescan" @click=${() => this.rescan()}></cd-button>
        <cd-menu label=${tr('add')} placement="bottom-end" .items=${add}><cd-button small icon="plus" label=${tr('add')} ?icon-only=${this.compact} data-role="add"></cd-button></cd-menu>
        <cd-segmented small hide-label label=${tr('view')} class="dv-view" data-role="view" .options=${[
          { value: 'list', label: tr('list'), icon: 'row-v', title: tr('listTitle') },
          { value: 'grid', label: tr('grid'), icon: 'devices', title: tr('gridTitle') },
        ]} .value=${this.grid ? 'grid' : 'list'} @change=${(/** @type {any} */ e) => this.dispatchEvent(new CustomEvent('view', { detail: e.target.value, bubbles: true }))}></cd-segmented>
      </div>
      <cd-input class="dv-filter" type="search" label=${tr('filter')} hide-label placeholder=${tr('filter')} .value=${this.query}
        @input=${(/** @type {any} */ e) => { this.query = e.target.value || ''; }}></cd-input>
    </div>`;
  }

  /** @param {Item} it */
  #href(it) {
    if (it.kind === 'group') return `#/devices/group:${it.gid}`;
    return deviceHref(it.kind === 'screen' ? it.l.id : it.d.id);
  }

  /** @param {Item} it */
  #matches(it) {
    if (!this.query) return true;
    if (it.kind === 'device') return matches(it.d, this.query);
    if (it.kind === 'group') return it.members.some((d) => matches(d, this.query)) || matches({ name: GROUP_NAME[it.gid] }, this.query);
    return matches({ name: it.l.name, info: { kind: 'display' } }, this.query);
  }

  /** What an entry says: its name, fact, value and state. @param {Item} it */
  #words(it) {
    if (it.kind === 'group') {
      const bad = it.members.some((d) => needsAttention(d));
      const held = !bad && it.members.find((d) => d.held && stateOf(d).tone === '' && d.enabled);
      if (held) return { name: GROUP_NAME[it.gid], fact: stateOf(held).label, value: '', state: stateOf(held), off: false };
      return { name: GROUP_NAME[it.gid], fact: groupFacts(it.gid), value: '', state: { label: bad ? tr('needsAttention') : tr('running'), tone: bad ? 'warn' : 'ok', why: '' }, off: false };
    }
    if (it.kind === 'screen') {
      const l = it.l;
      const handed = l.enabled ? handBackOf(l) : null;
      if (handed) return { name: l.name, fact: tr('handedBack'), value: '', state: { label: tr('handedBack'), tone: '', why: handBackText(handed) }, off: false };
      const trouble = screenTrouble(l);
      if (trouble) return { name: l.name, fact: trouble.why, value: '', state: trouble, off: false };
      return { name: l.name, fact: l.enabled ? tr('screenMode', { mode: lcdModeLabel(l, l.settings?.mode) }) : tr('turnedOff'), value: '', state: { label: l.enabled ? tr('running') : tr('turnedOff'), tone: l.enabled ? 'ok' : '', why: '' }, off: !l.enabled };
    }
    const d = it.d;
    const ctx = liveCtx(d);
    const lcd = screenOf(d);
    const state = stateOf(d);
    return {
      name: d.name,
      fact: rowFact(d, { mode: deviceMode(d), chans: ctx.chans, lcd }),
      value: rowValue(d, ctx),
      state: (state.tone === 'ok' && screenTrouble(lcd)) || state,
      off: !d.enabled,
    };
  }

  /**
   * What is handed back of an entry, to take back: a device or a screen of its own.
   * @param {Item} it
   * @returns {import('./handback.js').HandBackTarget | null}
   */
  #handed(it) {
    const x = it.kind === 'device' ? it.d : it.kind === 'screen' ? it.l : null;
    if (!x?.enabled || !handBackOf(x)) return null;
    return { kind: it.kind === 'screen' ? 'screen' : 'device', id: x.id, name: x.name };
  }

  /** Take back, for an entry handed back. @param {import('./handback.js').HandBackTarget} t @param {boolean} [short] */
  #takeBackButton(t, short = false) {
    const here = onThisPc();
    return html`<cd-button small icon="link" label=${short ? tr('takeBackName', { name: t.name }) : tr('takeBack')} ?icon-only=${short} busy-label=${tr('takingBack')}
      title=${here ? tr('takeBackTitle') : tr('onlyHere')}
      ?disabled=${!here} ?busy=${this.taking === t.id} data-role="take-back" @click=${() => this.#takeBack(t)}></cd-button>`;
  }

  /** Takes an entry back; its button gone, the focus goes to its name. @param {import('./handback.js').HandBackTarget} t */
  async #takeBack(t) {
    await takeBack(t, (on) => { this.taking = on ? t.id : ''; });
    await this.updateComplete;
    if (document.activeElement && document.activeElement !== document.body) return;
    const entry = [...this.querySelectorAll('[data-device]')].find((el) => /** @type {HTMLElement} */ (el).dataset.device === t.id);
    /** @type {HTMLElement | null | undefined} */ (entry?.querySelector('a.kit-item-main, a.dv-tile-name'))?.focus({ preventScroll: true });
  }

  /**
   * One row of the list: the drawing, the name (cut with "…", whole as its
   * tooltip), its fact, the live value and the state's dot; Take back after it
   * when handed back. Identify is in the open device's ⋯ (and on the grid's tiles).
   * @param {Item} it
   */
  #row(it) {
    const w = this.#words(it);
    const on = it.key === this.selected;
    const id = it.kind === 'device' ? it.d.id : it.kind === 'screen' ? it.l.id : it.members[0]?.id;
    const tone = w.state.tone || (w.off ? 'off' : '');
    const handed = this.#handed(it);
    const dot = html`<span class=${`dv-dot ${tone}`} title=${w.state.why || w.state.label}><span class="dv-sr">${w.state.label}</span></span>`;
    const keys = tr('stepKeys', { before: keySign('BracketLeft', '['), after: keySign('BracketRight', ']') });
    return html`<cd-item class="dv-row" ${actions(this.#actions(it, w.name))} data-device=${it.key} title=${keys} thumb ?dim=${w.off} ?selected=${on} href=${this.#href(it)}
      heading=${w.name} description=${w.fact} value=${w.value} value-tone="faint"
      .graphic=${id ? this.#art(it, id, !!handed, w, 2) : null} .end=${dot}
      .after=${handed ? this.#takeBackButton(handed, this.compact) : null}></cd-item>`;
  }

  /**
   * An entry's actions, for its right click (the row and the tile alike): open
   * it, here or in a new window; for a device, Identify (as the tile's button),
   * Take back when handed back, Turn on when off, else Hand back and Turn off,
   * then Rename (as the open device's ⋯, which renames in its header); for a
   * screen of its own, Hand back or Take back.
   * @param {Item} it @param {string} name
   * @returns {import('../../kit/menu.js').Actions}
   */
  #actions(it, name) {
    return {
      name,
      items: () => {
        const href = this.#href(it);
        const here = onThisPc();
        /** @type {import('../../kit/menu.js').MenuItem[]} */
        const items = [
          { label: tr('open'), icon: 'devices', href },
          { label: tr('openWindow'), icon: 'external', run: () => { window.open(new URL(href, location.href).href, '_blank', 'noopener'); } },
        ];
        const handed = this.#handed(it);
        const busy = (/** @type {boolean} */ on) => { this.taking = on && handed ? handed.id : ''; };
        if (it.kind === 'device') {
          const d = it.d;
          if (!stillOnly(d)) {
            items.push({ label: tr('identifyItem'), icon: 'identify', disabled: !d.enabled || !!handed || store.features.highlight === false || !!this.identifying,
              run: () => { this.#identify(d); } });
          }
          const target = /** @type {const} */ ({ kind: 'device', id: d.id, name: d.name });
          if (handed) items.push({ label: tr('takeBack'), icon: 'link', disabled: !here, run: () => { takeBack(target, busy); } });
          else if (!d.enabled) items.push({ label: tr('turnOn'), icon: 'power', disabled: !here, run: () => { setEnabled(d, true); } });
          else {
            items.push({ label: tr('handBack'), icon: 'unlink', disabled: !here, run: () => { handBack(target, busy); } },
              { label: tr('turnOff'), icon: 'power', disabled: !here, run: () => { setEnabled(d, false); } });
          }
          if (mayReconnect(d)) items.push({ label: reconnectLabel(), icon: 'refresh', disabled: !here, run: () => { reconnect(d); } });
          items.push({ separator: true }, { label: tr('rename'), icon: 'edit', run: () => this.#rename(d.id) });
        } else if (it.kind === 'screen') {
          const l = it.l;
          const target = /** @type {const} */ ({ kind: 'screen', id: l.id, name: l.name });
          if (handed) items.push({ label: tr('takeBack'), icon: 'link', disabled: !here, run: () => { takeBack(target, busy); } });
          else if (l.enabled && !l.device_off && screenCanHandBack(l)) items.push({ label: tr('handBack'), icon: 'unlink', disabled: !here, run: () => { handBack(target, busy); } });
        }
        return items;
      },
    };
  }

  /** Opens a device with its name as a field in the header (the page's `rename` event). @param {string} id */
  #rename(id) {
    this.dispatchEvent(new CustomEvent('rename', { detail: id, bubbles: true }));
  }

  /** One tile of the grid: the drawing with live colours. @param {Item} it */
  #tile(it) {
    const w = this.#words(it);
    const d = it.kind === 'device' ? it.d : null;
    const id = it.kind === 'device' ? it.d.id : it.kind === 'screen' ? it.l.id : it.members[0]?.id;
    const handed = this.#handed(it);
    const canLight = d && d.enabled && !handed && store.features.highlight !== false;
    return html`<li class=${`dv-tile${w.off ? ' off' : ''}`} ${actions(this.#actions(it, w.name))} data-device=${it.key}>
      <a class="dv-tile-art" href=${this.#href(it)} tabindex="-1" aria-hidden="true">
        ${id ? this.#art(it, id, !!handed, w, 12) : nothing}
      </a>
      <div class="dv-tile-body">
        <a class="dv-tile-name" href=${this.#href(it)}>${w.name}</a>
        <span class="dv-row-fact">${w.fact}</span>
        <span class="dv-tile-foot">
          <span class=${`dv-state ${w.state.tone || ''}`} title=${w.state.why || nothing}><span class=${`dv-dot ${w.state.tone || (w.off ? 'off' : '')}`} aria-hidden="true"></span>${w.state.label}</span>
          ${w.value ? html`<span class="dv-row-value tnum">${w.value}</span>` : nothing}
          ${handed ? this.#takeBackButton(handed) : d && !stillOnly(d) ? html`<cd-button small ghost icon-only icon="identify" label=${tr('identify', { name: d.name })} ?disabled=${!canLight} ?busy=${this.identifying === d.id}
            data-role="identify" @click=${() => this.#identify(d)}></cd-button>` : nothing}
        </span>
        ${d && isLit(d) ? html`<cd-slider class="dv-tile-bright" label=${tr('brightness', { name: d.name })} hide-label percent
          ?disabled=${!d.enabled || !!handed || d.in_engine === false} .value=${typeof d.calibration?.brightness === 'number' ? d.calibration.brightness : 1}
          @change=${(/** @type {any} */ e) => this.#brightness(d, e.target.value, e.target)}></cd-slider>` : nothing}
      </div>
    </li>`;
  }

  render() {
    const groups = listGroups().map(([k, label, items]) => /** @type {[string, string, Item[]]} */ ([k, label, items.filter((i) => this.#matches(i))])).filter(([, , items]) => items.length);
    const none = !groups.length && this.query;
    return html`${this.#head()}
      <div class="dv-groups">
        ${this.query ? nothing : html`<cd-unopened-devices ?scanning=${this.scanning} @again=${() => this.rescan()}></cd-unopened-devices>`}
        ${repeat(groups, ([k]) => k, ([k, label, items]) => html`<section class=${`dv-group-sec ${k}`} aria-labelledby=${`dv-g-${k}`}>
          <h2 class="dv-group-title" id=${`dv-g-${k}`}>${k === 'attention' ? icon('warn') : nothing}${label}<span class="dv-group-count">${items.length}</span></h2>
          ${this.grid ? html`<ul class="dv-tiles" role="list">${repeat(items, (i) => i.key, (i) => this.#tile(i))}</ul>`
            : html`<cd-list class="dv-rows" label=${label}>${repeat(items, (i) => i.key, (i) => this.#row(i))}</cd-list>`}
        </section>`)}
        ${none ? html`<p class="dv-none" role="status">${tr('noMatch', { query: this.query })}</p>` : nothing}
      </div>`;
  }
}
customElements.define('cd-device-list', CdDeviceList);
