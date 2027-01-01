// @ts-check
// Home's Lighting cards (docs/develop/website.md, "Home"): a device drawn as itself
// with its live LEDs and the switch of its lights, and the running effect's
// colours as a strip. Loaded after Home's first frame (the drawings and the
// device art aren't part of the start).

import { CdElement } from '../../base/element.js';
import { html, live as liveValue, nothing } from '../../base/lit.js';
import { api, loadDevices, on, reportError, storage, store, toast } from '../../core.js';
import { builtinState, deviceLedCount, deviceMode, groupLightsOff, groupOf, isCandelaChoice, isOffChoice, loadScene, MODE_LABEL, patchDevice, STATE_BADGE } from '../../data.js';
import { getDrawing, liveLeds } from '../../drawings.js';
import { cancelFrame, entrySize, fitCanvas, frame, watchSize, watchView } from '../../kit/clock.js';
import '../../kit/device-art.js';
import '../../kit/switch.js';
import { enc, isObj } from '../../lib/util.js';
import { formatNumber, messages } from '../../lib/i18n.js';

const t = messages('home.lighting', {
  leds: { one: '1 LED', other: '{count} LEDs' },
  lightsOf: 'Lights on {device}',
  off: '{device}: lights off',
  on: '{device}: lights on',
  failed: 'Couldn’t change {device}’s lights',
  strip: 'The colours the lighting shows now',
});

/** Where a website before the off mark kept a device's own effects while its lights were off (pages/devices/tabs.js, `stashKey`). @param {string} id */
const stashKey = (id) => `devscene.${store.profile.active || ''}.${id}`;

/** Whether a device's lights are on: any mode but Off. @param {any} d */
export const lightsOn = (d) => deviceMode(d, store.scene) !== 'off';

/**
 * Turns a device's lights off or back on, as Devices' Off mode does, in the
 * profile that runs when it is pressed: off is its own Off setting where it has
 * one, else a mark in its effects (`PATCH .../scene`), which the service draws
 * black and keeps them under; on takes the mark away, which brings them back or
 * links it again.
 * @param {any} d @param {boolean} on
 */
export async function setLights(d, on) {
  const b = builtinState(d);
  const url = `/api/devices/${enc(d.id)}/scene`;
  const choices = b ? (b.mo.options || []) : [];
  if (!on) {
    const off = choices.find(isOffChoice);
    if (off) await patchDevice(d.id, { options: { [b.mo.key]: off } });
    else await api.patch(url, { off: true });
  } else {
    if (b && b.kind === 'off') {
      const candela = choices.find(isCandelaChoice);
      if (candela) await patchDevice(d.id, { options: { [b.mo.key]: candela } });
    }
    // Dark the old way (no layer, no mark): what an older website kept here comes back once.
    const r = await api.get(url).catch(() => null);
    const own = r?.linked === false && isObj(r.scene) ? r.scene : null;
    const empty = (/** @type {any} */ s) => !(Array.isArray(s?.layers) && s.layers.length) && !(Array.isArray(s?.below) && s.below.length);
    const stash = storage.get(stashKey(d.id), null);
    if (own && !own.off && !own.over_linked && empty(own) && isObj(stash) && (!empty(stash) || stash.over_linked)) {
      await api.put(url, stash);
      storage.remove(stashKey(d.id));
    } else if (own) await api.patch(url, { off: false });
    // A memory stick dark with its group: the group's lights come on.
    const gid = groupOf(d);
    if (gid && groupLightsOff(d, await api.get('/api/scene').catch(() => null))) await api.patch(`/api/groups/${enc(gid)}/scene`, { off: false });
  }
  await Promise.all([loadScene(true).catch(() => {}), loadDevices(true).catch(() => {})]);
}

/** Where each device's LEDs start in the live frames (`GET /api/layout`). @param {string} id */
const startOf = (id) => {
  const e = (store.layout?.devices || []).find((/** @type {any} */ x) => x.id === id);
  return e && typeof e.led_start === 'number' ? e.led_start : -1;
};

/** A device's line under its name: its mode and LEDs, or what is wrong. @param {any} d */
export function deviceLine(d) {
  const state = d.status?.state;
  if (state && state !== 'running' && STATE_BADGE[state]) return STATE_BADGE[state][0];
  const n = deviceLedCount(d);
  const mode = deviceMode(d, store.scene);
  return [mode ? MODE_LABEL[mode] : '', n ? t('leds', { n, count: formatNumber(n) }) : ''].filter(Boolean).join(' · ');
}

/** A device card: its drawing with live LEDs, its name, its line, and the switch of its lights. */
export class HomeDevice extends CdElement {
  static properties = {
    device: { attribute: false },
    dark: { type: Boolean },
    drawing: { state: true },
    busy: { state: true },
  };

  constructor() {
    super();
    /** @type {any} */
    this.device = null;
    /** The master brightness is 0: every device is dark. */
    this.dark = false;
    /** @type {any} */
    this.drawing = null;
    this.busy = false;
    this.asked = '';
  }

  connectedCallback() {
    super.connectedCallback();
    this.dataset.part = 'device-tile';
    // Its mode is the running scene's: another profile, or a change elsewhere.
    on('scene', () => this.requestUpdate(), this.life);
  }

  willUpdate() {
    const id = this.device?.id;
    if (id && id !== this.asked) {
      this.asked = id;
      getDrawing(id).then((dr) => { if (this.device?.id === id) this.drawing = dr; });
    }
  }

  async #toggle(/** @type {Event} */ e) {
    const d = this.device;
    const want = /** @type {any} */ (e.currentTarget).checked;
    if (!d || this.busy) return;
    this.busy = true;
    try {
      await setLights(d, want);
      toast(t(want ? 'on' : 'off', { device: d.name }), { kind: 'ok' });
    } catch (err) {
      reportError(err, t('failed', { device: d.name }));
    } finally {
      this.busy = false;
    }
  }

  render() {
    const d = this.device;
    if (!d) return nothing;
    const on = lightsOn(d);
    const gone = d.status?.state === 'error' || d.enabled === false;
    const state = gone ? 'disconnected' : !on || this.dark ? 'off' : '';
    return html`<cd-device-art class="home-art" fill label=${d.name} .drawing=${this.drawing} .feed=${liveLeds} .start=${startOf(d.id)} state=${state}></cd-device-art>
      <div class="home-dev-foot">
        <a class="home-dev-name" href=${`#/devices/${enc(d.id)}`}><b>${d.name}</b><small>${deviceLine(d)}</small></a>
        <cd-switch label=${t('lightsOf', { device: d.name })} hide-label .checked=${liveValue(on)} ?disabled=${gone}
          aria-busy=${this.busy ? 'true' : nothing} @change=${(/** @type {Event} */ e) => this.#toggle(e)}></cd-switch>
      </div>`;
  }
}
customElements.define('cd-home-device', HomeDevice);

/** How many bands the strip has at most. */
const BANDS = 96;

/**
 * The colours every LED shows now, in the layout's order, as a strip: the
 * effect at a glance. It draws on the kit's clock, at most ten times a second,
 * only while it shows.
 */
export class HomeStrip extends CdElement {
  #visible = false;
  /** @type {{ w: number, h: number, dpr: number } | null} */
  #size = null;
  /** @type {(() => void) | null} */
  #unwatch = null;
  #at = 0;
  #timer = 0;

  connectedCallback() {
    super.connectedCallback();
    this.dataset.part = 'led-strip';
  }

  disconnectedCallback() {
    super.disconnectedCallback();
    this.#unwatch?.();
    this.#unwatch = null;
    clearTimeout(this.#timer);
    cancelFrame(this);
  }

  firstUpdated() {
    const canvas = this.querySelector('canvas');
    if (!canvas) return;
    watchSize(canvas, (e) => { this.#size = entrySize(e); frame(this); }, this.life, { devicePixels: true });
    watchView(this, (v) => {
      this.#visible = v;
      this.#unwatch?.();
      this.#unwatch = v ? liveLeds.watch(() => this.#soon()) : null;
      if (v) frame(this);
    }, this.life);
  }

  #soon() {
    if (this.#timer) return;
    const wait = Math.max(0, 100 - (performance.now() - this.#at));
    this.#timer = window.setTimeout(() => { this.#timer = 0; frame(this); }, wait);
  }

  draw() {
    const canvas = this.querySelector('canvas');
    const z = this.#size;
    if (!canvas || !z || !this.#visible) return;
    this.#at = performance.now();
    const ctx = fitCanvas(canvas, z.w, z.h, z.dpr);
    ctx.clearRect(0, 0, z.w, z.h);
    const f = liveLeds.frame;
    const n = f ? Math.floor((f.length - 5) / 3) : 0;
    if (!f || n < 1) return;
    const bands = Math.min(BANDS, n);
    const w = z.w / bands;
    for (let b = 0; b < bands; b++) {
      const k = 5 + 3 * Math.floor(((b + 0.5) / bands) * n);
      ctx.fillStyle = `rgb(${f[k]},${f[k + 1]},${f[k + 2]})`;
      ctx.fillRect(b * w, 0, w + 0.5, z.h);
    }
  }

  render() {
    return html`<canvas class="home-strip" role="img" aria-label=${t('strip')}></canvas>`;
  }
}
customElements.define('cd-home-strip', HomeStrip);
