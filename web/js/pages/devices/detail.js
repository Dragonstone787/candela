// @ts-check
// The open device, beside the list (docs/develop/website.md, "The pages"): its tabs
// (built by the page, devices.js) at the top of its column, sticking there while
// the tab under them scrolls, then the tab they chose. Why it isn't running when
// it isn't (turned off, handed back, not responding) comes before the tabs, so
// it is read first. No drawing here: the list beside it and the tabs' own cards
// show the device. The name, state, brightness, Identify and power are the
// page's header (devices.js), and under the name what deviceInfo() says: its
// facts in a line (maker · kind, connection, LEDs and zones, the same for every
// device) and its live readings as chips (coolant, pump, fans, battery, and how
// often its lighting is sent when Settings › Expert shows that). The memory
// sticks as one (`group`) have tabs of their own (group.js).

import { CdElement } from '../../base/element.js';
import { html, nothing } from '../../base/lit.js';
import { api, fill, loadDevices, LONG_TIMEOUT, reportError } from '../../core.js';
import { onThisPc, refreshStatus } from '../../shell.js';
import { handBackOf, handBackText } from '../../lib/devices.js';
import '../../kit/button.js';
import '../../kit/help.js';
import '../../kit/display.js';
import '../../kit/input.js';
import '../../kit/status-chips.js';
import { groupLayoutTab, groupLightingTab } from './group.js';
import { liveCtx } from './list.js';
import { reconnect } from './reconnect.js';
import { batteryOf, canReconnect, canUsbReset, headFacts, liveReadings, stateOf, usbPowerSavingOn } from './model.js';
import './key-test.js';
import './overview.js';
import './settings.js';
import { messages } from '../../lib/i18n.js';
import { isObj } from '../../lib/util.js';
import { asksReadAgain, readAgainWords, readLightAgain } from '../netlights.js';
import { audioTab, fansTab, headsetTab, layoutTab, lightingTab, mouseTab, renameDevice, screenTab } from './tabs.js';

const t = messages('devices.detail', {
  screen: 'Screen',
  battery: 'Battery',
  charging: 'Charging',
  live: 'Live readings',
  name: 'Name',
  save: 'Save',
  cancel: 'Cancel',
  reconnect: 'Reconnect',
  reconnecting: 'Reconnecting…',
  reconnectTitle: 'Close it and open it afresh, as a restart of Candela would',
  reconnectFailed: 'Reconnecting failed',
  onlyHere: 'Only on the PC Candela runs on',
  usbReset: 'Reset',
  usbResetting: 'Resetting…',
  usbResetTitle: 'Start its USB connection again',
  usbResetFailed: 'Resetting failed',
  usbPower: 'USB power saving',
  usbOn: 'On',
  usbTurnOff: 'Turn off',
  usbTurningOff: 'Turning off…',
  usbTurnOffFailed: 'Turning off USB power saving failed',
  usbRestart: 'Restart the PC or replug the hub to apply',
  usbAbout: 'About USB power saving',
  usbHelp: 'With Windows’ USB power saving on, this hub can stop taking lighting a minute or two after Candela starts. Turn off sets its power settings in the registry as Corsair’s iCUE does (Windows asks for administrator rights); they apply once the hub starts again.',
  off: 'Turned off: Candela sends it nothing, so it shows what it does by itself, or what another program sends it. Take it back to drive it again.',
});

/** The hubs whose USB power saving was turned off while this page was open: they need a restart or replug. */
const USB_RESTART = new Set();

/** The tabs built with h(), by key. */
const DOM_TABS = /** @type {Record<string, (d: any, el: HTMLElement, signal: AbortSignal, ctx: any) => any>} */ ({
  lighting: lightingTab,
  fans: (d, el, signal) => fansTab(d, el, signal),
  layout: layoutTab,
  mouse: mouseTab,
  headset: headsetTab,
  audio: audioTab,
});

/** The tabs of the memory sticks as one, by key. */
const GROUP_DOM_TABS = /** @type {Record<string, (el: HTMLElement, signal: AbortSignal, gid: string) => void>} */ ({
  lighting: groupLightingTab,
  layout: groupLayoutTab,
});

/**
 * What the page header says under a device's name: its facts in a line and
 * its live readings as chips (Settings › Expert › Rates on device pages adds
 * how often its lighting is sent; About › Facts says it in words). `lcd`: its
 * screen, or a screen of its own (`d` null).
 * @param {any} d @param {any} lcd
 */
export function deviceInfo(d, lcd) {
  const facts = d ? headFacts(d) : [lcd?.info?.vendor, t('screen'), lcd?.info?.width ? `${lcd.info.width} × ${lcd.info.height}` : ''].filter(Boolean);
  const ctx = d ? liveCtx(d) : null;
  const chips = d && ctx ? liveReadings(d, ctx).map((r) => ({ key: r.key, label: r.label, value: r.value, icon: r.key === 'pump' ? 'pump' : r.key === 'fans' ? 'fan' : r.key === 'coolant' ? 's-temperature' : 'lighting' })) : [];
  const b = d ? batteryOf(d) : null;
  if (b) chips.push({ key: 'battery', label: t('battery'), value: b.percent === null ? t('charging') : `${Math.round(b.percent)} %${b.charging ? ' ⚡' : ''}`, icon: 's-power' });
  return html`<p class="dv-facts-line" data-part="facts">${facts.map((f, i) => html`${i ? html`<span class="dv-sep" aria-hidden="true">·</span>` : nothing}<span>${f}</span>`)}</p>
    ${chips.length ? html`<cd-status-chips class="dv-live" label=${t('live')} .chips=${chips}></cd-status-chips>` : nothing}`;
}

/**
 * The open device (`device`, or `lcd` for a screen of its own, or the group
 * `group`) and its tab (`tab`). `renaming` shows the name as a field.
 */
export class CdDeviceDetail extends CdElement {
  static properties = {
    device: { attribute: false },
    lcd: { attribute: false },
    group: {},
    tab: {},
    tabsEl: { attribute: false },
    renaming: { type: Boolean },
    retrying: { state: true },
    rereading: { state: true },
    turningOff: { state: true },
    resetting: { state: true },
  };

  constructor() {
    super();
    /** @type {any} */
    this.device = null;
    /** @type {any} */
    this.lcd = null;
    this.group = '';
    this.tab = '';
    /** The device's tabs, from the page: shown between its facts and the tab. @type {unknown} */
    this.tabsEl = null;
    this.renaming = false;
    this.retrying = false;
    this.rereading = false;
    this.turningOff = false;
    this.resetting = false;
    /** What the tab built with h() was built for, and how to end it. @type {{ key: string, el: Element, ctrl: AbortController, refresh: (() => void) | null } | null} */
    this.mounted = null;
    /** The device and tab shown last, to tell when another opens. */
    this.shown = { id: '', tab: '' };
  }

  connectedCallback() {
    super.connectedCallback();
    this.dataset.part = 'device-detail';
  }

  disconnectedCallback() {
    this.mounted?.ctrl.abort();
    this.mounted = null;
    super.disconnectedCallback();
  }

  get id() { return this.device?.id || this.lcd?.id || ''; }

  /** The page, for the tabs built with h(): a reload, and what it shows of the device again (the header, the tabs' warnings). */
  get page() {
    const self = this;
    return {
      reload: () => loadDevices(true).catch(() => {}),
      updateSums: () => self.dispatchEvent(new Event('sums', { bubbles: true })),
      get device() { return self.device; },
      get lcd() { return self.lcd; },
    };
  }

  updated() {
    this.#mountTab();
    this.#anchor();
    if (this.renaming) {
      const f = /** @type {HTMLElement | null} */ (this.querySelector('.dv-rename cd-input'));
      if (f && !f.matches(':focus-within')) requestAnimationFrame(() => /** @type {any} */ (f).focus?.());
    }
  }

  /**
   * Builds the tab made with h() when the device, the tab or its power changed;
   * else it refreshes. This runs on every update of the page (each status
   * message, each fan reading), so a tab's refresh() only looks at what the
   * page already holds: it asks the service nothing and builds nothing again
   * that did not change.
   */
  #mountTab() {
    const el = this.querySelector('.dv-tab-dom');
    const d = this.device;
    const key = el ? `${this.group || this.id}/${this.tab}/${d ? `${d.enabled}/${d.in_engine}` : ''}` : '';
    if (this.mounted && (this.mounted.key !== key || this.mounted.el !== el)) {
      this.mounted.ctrl.abort();
      this.mounted = null;
    }
    if (!el) return;
    if (this.mounted) { this.mounted.refresh?.(); return; }
    const ctrl = new AbortController();
    this.life.addEventListener('abort', () => ctrl.abort(), { once: true });
    fill(/** @type {HTMLElement} */ (el));
    let res = null;
    if (this.group) GROUP_DOM_TABS[this.tab]?.(/** @type {HTMLElement} */ (el), ctrl.signal, this.group);
    else if (this.tab === 'screen') res = screenTab(this.lcd, /** @type {HTMLElement} */ (el), ctrl.signal, { retry: !!d, owner: d });
    else if (d && DOM_TABS[this.tab]) res = DOM_TABS[this.tab](d, /** @type {HTMLElement} */ (el), ctrl.signal, { page: this.page });
    this.mounted = { key, el, ctrl, refresh: res && typeof res.refresh === 'function' ? res.refresh : null };
  }

  /**
   * Another tab opens where the last one was scrolled to: when the tabs stick
   * to the top (the page scrolled into the tab), the page goes back up so the
   * new tab starts right under them, not somewhere in its middle. Another
   * device opens at the top of the page, under its name.
   */
  #anchor() {
    const id = this.group || this.id;
    const was = this.shown;
    this.shown = { id, tab: this.tab };
    if (!was.id || (was.id === id && was.tab === this.tab)) return;
    if (was.id !== id) {
      if (this.getBoundingClientRect().top < 0) window.scrollTo({ top: 0 });
      return;
    }
    const bar = this.querySelector('.dv-tabs-bar');
    const body = this.querySelector('.dv-tab-body');
    if (!bar || !body) return;
    const gap = parseFloat(getComputedStyle(this).rowGap) || 0;
    const by = body.getBoundingClientRect().top - bar.getBoundingClientRect().bottom - gap;
    if (by < -1) window.scrollBy({ top: by });
  }

  /** Reconnecting, given up or failing: closed and opened afresh, bus and all. */
  async #retry() {
    const d = this.device;
    if (!d) return;
    this.retrying = true;
    try { await reconnect(d); } finally { this.retrying = false; }
  }

  /** A network light read again, from its note (its Hue area or panels changed). */
  async #readAgain() {
    const d = this.device;
    if (!d) return;
    this.rereading = true;
    try {
      if (await readLightAgain(d)) {
        await loadDevices(true);
        refreshStatus();
      }
    } finally { this.rereading = false; }
  }

  /** A hung Corsair hub's USB connection started again (Windows may ask for administrator rights first). */
  async #usbReset() {
    const d = this.device;
    if (!d) return;
    this.resetting = true;
    try {
      await api.post(`/api/devices/${encodeURIComponent(d.id)}/usb-reset`, undefined, { timeout: LONG_TIMEOUT });
      await loadDevices(true);
      refreshStatus();
    } catch (e) { reportError(e, t('usbResetFailed')); } finally { this.resetting = false; }
  }

  /** A Corsair hub's USB power saving turned off (Windows may ask for administrator rights first). */
  async #usbOff() {
    const d = this.device;
    if (!d) return;
    this.turningOff = true;
    try {
      const r = await api.post(`/api/devices/${encodeURIComponent(d.id)}/usb-power-saving`, { off: true }, { timeout: LONG_TIMEOUT });
      if (isObj(r) && r.restart_needed) USB_RESTART.add(d.id);
      await loadDevices(true);
    } catch (e) { reportError(e, t('usbTurnOffFailed')); } finally { this.turningOff = false; }
  }

  /**
   * A Corsair hub's USB power saving while it is on, with Turn off; then what
   * applies the change.
   * @param {any} d @param {boolean} here
   */
  #usbPower(d, here) {
    if (USB_RESTART.has(d.id)) return html`<p class="dv-off-line" data-part="usb-power">${t('usbRestart')}</p>`;
    if (!usbPowerSavingOn(d)) return nothing;
    return html`<div class="dv-usb-power" data-part="usb-power">
      <span>${t('usbPower')}: <b>${t('usbOn')}</b></span>
      <cd-help label=${t('usbAbout')} text=${t('usbHelp')}></cd-help>
      <cd-button small label=${t('usbTurnOff')} ?disabled=${!here} ?busy=${this.turningOff} busy-label=${t('usbTurningOff')}
        title=${here ? '' : t('onlyHere')} @click=${() => this.#usbOff()}></cd-button>
    </div>`;
  }

  async #rename(/** @type {string} */ v) {
    const d = this.device;
    const name = v.trim();
    this.dispatchEvent(new Event('renamed', { bubbles: true }));
    if (!d || name === d.name) return;
    await renameDevice(d, name);
    this.requestUpdate();
  }

  /**
   * Over the tabs, only when there is something to say: the name as a field
   * (Rename), and why it isn't running (not responding, turned off, handed
   * back), which every tab depends on.
   */
  #state() {
    const d = this.device;
    const l = this.lcd;
    const st = d ? stateOf(d) : null;
    const bad = !!(d && st && d.enabled && (st.tone === 'bad' || st.tone === 'warn'));
    const here = onThisPc();
    // Handed back: its own lighting, or its maker's app's, until it is taken back.
    const handed = d ? (d.enabled ? handBackOf(d) : null) : l?.enabled ? handBackOf(l) : null;
    const renaming = this.renaming && !!d;
    const usb = d ? this.#usbPower(d, here) : nothing;
    if (!renaming && !bad && !(d && !d.enabled) && !handed && usb === nothing) return nothing;
    return html`<section class="dv-hero" data-part="hero">
      ${renaming && d ? html`<form class="dv-rename" @submit=${(/** @type {Event} */ e) => { e.preventDefault(); this.#rename(/** @type {any} */ (this.querySelector('.dv-rename cd-input'))?.value || ''); }}>
        <cd-input label=${t('name')} maxlength="80" .value=${d.name} placeholder=${d.info?.name || t('name')}
          @keydown=${(/** @type {KeyboardEvent} */ e) => { if (e.key === 'Escape') { e.preventDefault(); this.dispatchEvent(new Event('renamed', { bubbles: true })); } }}></cd-input>
        <cd-button small primary type="submit" label=${t('save')}></cd-button>
        <cd-button small ghost label=${t('cancel')} @click=${() => this.dispatchEvent(new Event('renamed', { bubbles: true }))}></cd-button>
      </form>` : nothing}
      ${bad && st ? html`<cd-note tone=${st.tone} heading=${st.label} text=${st.why && st.hint ? `${st.why}${/[.!?…]$/.test(st.why) ? '' : '.'} ${st.hint}` : st.why || st.hint}>
        ${d && asksReadAgain(d, st.why) ? html`<cd-button small icon="refresh" data-part="read-again" label=${readAgainWords().label} ?disabled=${!here} ?busy=${this.rereading}
          busy-label=${readAgainWords().busy} title=${here ? '' : t('onlyHere')} @click=${() => this.#readAgain()}></cd-button>`
        : d && canReconnect(d) ? html`<cd-button small icon="refresh" label=${t('reconnect')} ?disabled=${!here} ?busy=${this.retrying} busy-label=${t('reconnecting')}
          title=${here ? t('reconnectTitle') : t('onlyHere')} @click=${() => this.#retry()}></cd-button>` : nothing}
        ${d && (this.resetting || canUsbReset(d)) ? html`<cd-button small icon="refresh" data-part="usb-reset" label=${t('usbReset')} ?disabled=${!here} ?busy=${this.resetting} busy-label=${t('usbResetting')}
          title=${here ? t('usbResetTitle') : t('onlyHere')} @click=${() => this.#usbReset()}></cd-button>` : nothing}
      </cd-note>` : nothing}
      ${d && !d.enabled ? html`<p class="dv-off-line" data-part="off">${t('off')}</p>` : nothing}
      ${handed ? html`<p class="dv-off-line" data-part="handed">${handBackText(handed)}</p>` : nothing}
      ${usb}
    </section>`;
  }

  /** The tab's body: Overview, Key test, Settings and About are Lit; the others are built with h(). */
  #body() {
    if (this.group) return html`<div class="dv-tab-dom" data-tab=${this.tab}></div>`;
    if (this.tab === 'overview' && this.device) return html`<cd-device-overview class="dv-tab-lit" .device=${this.device}></cd-device-overview>`;
    if (this.tab === 'settings' && this.device) return html`<cd-device-settings class="dv-tab-lit" .device=${this.device}></cd-device-settings>`;
    if (this.tab === 'about') return html`<cd-device-about class="dv-tab-lit" .device=${this.device} .lcd=${this.lcd}></cd-device-about>`;
    if (this.tab === 'keytest' && this.device) return html`<cd-key-test class="dv-tab-lit" .device=${this.device}></cd-key-test>`;
    return html`<div class="dv-tab-dom" data-tab=${this.tab}></div>`;
  }

  render() {
    if (!this.device && !this.lcd && !this.group) return nothing;
    // The tab built with h() is built again for another device or tab (#mountTab).
    return html`${this.group ? nothing : this.#state()}
      ${!this.tabsEl ? nothing : html`<div class="dv-tabs-bar" data-part="tabs">${this.tabsEl}</div>`}
      <div class="dv-tab-body" id="dv-tab-body" data-tab=${this.tab}>${this.#body()}</div>`;
  }
}
customElements.define('cd-device-detail', CdDeviceDetail);
