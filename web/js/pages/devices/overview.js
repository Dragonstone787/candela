// @ts-check
// A device's Overview tab: the page its manufacturer's package describes for it
// (docs/makers/package.md, "The device's own page"; `Page` in
// crates/candela-core/src/page.rs): the product as it shines now, then its sections,
// each a card of settings, readings, fans, buttons, pictures, texts, links and drawing
// areas, all drawn with Candela's own controls. What the device doesn't have now (a
// setting it didn't describe, a reading it didn't report) is left out.
//
// The page is in the device's view (`page` of GET /api/devices); its readings come from
// GET /api/devices/{id}/page, its fans from GET /api/fans and the live connection.

import { CdElement, icon } from '../../base/element.js';
import { html, nothing } from '../../base/lit.js';
import { api, deviceHref, loadDevices, reportError, store } from '../../core.js';
import { fanChannelsOf, loadFans, patchDevice } from '../../data.js';
import { cachedDrawing, getDrawing, liveLeds } from '../../drawings.js';
import { optionRows } from '../../editors/options.js';
import { languageMark } from '../../lib/format.js';
import { getHistory } from '../../lib/history.js';
import { messages, packageText } from '../../lib/i18n.js';
import { channelName, sensorName } from '../../lib/reading-names.js';
import { Series } from '../../lib/series.js';
import { clamp, enc, isObj, num } from '../../lib/util.js';
import { onThisPc, thisPcOnly } from '../../shell.js';
import { poll } from '../../ui.js';
import { confirmDialog } from '../../kit/dialog.js';
import { startOf } from './list.js';
import '../../kit/button.js';
import '../../kit/card.js';
import '../../kit/device-art.js';
import '../../kit/help.js';
import '../../kit/layout.js';
import '../../kit/sensor-row.js';
import '../../kit/shape-area.js';
import '../../kit/sparkline.js';

const t = messages('devices.overview', {
  live: '{name}, live colours',
  about: 'About {name}',
  pressFailed: '“{name}” didn’t work',
  onlyHere: 'Only on the PC Candela runs on',
});

/** How much of a reading its graph shows, in ms, and how often it is read. */
const SPAN = 10 * 60 * 1000;
const EVERY = 2000;
/** How often its screen's picture is looked at, in ms. */
const LOOK = 1000;

/** @typedef {{ show: string, [key: string]: any }} Item */
/** @typedef {{ label: string, kind: string, value: number, unit: string }} Reading */

export class CdDeviceOverview extends CdElement {
  static properties = {
    device: { attribute: false },
    readings: { state: true },
    pressing: { state: true },
    shot: { state: true },
  };

  /** The last minutes of what the page graphs, by its id in the history. @type {Map<string, Series>} */
  #recent = new Map();
  /** The option rows, built with h(): made again only when what they show changes. @type {Map<string, { key: string, el: unknown }>} */
  #rows = new Map();
  #forId = '';
  /** @type {AbortSignal | null} */
  #polls = null;
  /** Which picture of its screen `shot` is, as the service calls it. */
  #etag = '';

  constructor() {
    super();
    /** @type {any} */
    this.device = null;
    /** @type {Record<string, Reading>} */
    this.readings = {};
    /** The button at work. */
    this.pressing = '';
    /** What its screen shows, as the address of a picture; '': nothing, or it has none. */
    this.shot = '';
  }

  disconnectedCallback() {
    super.disconnectedCallback();
    this.#show('', '');
  }

  /** A text of the package, in the language on show when it has it. @param {unknown} text */
  #own(text) { return packageText(String(this.device?.info?.driver ?? '').replace(/^maker_/, ''), String(text ?? '')); }

  /** A text its module drew: a number in it gets the decimal mark of the language ("1.8 A"). @param {string} text */
  #drawn(text) { return this.#own(text).replace(/(?<![\w.])(\d+)\.(\d+)(?![\w.]*\.?\d)/g, `$1${languageMark()}$2`); }

  willUpdate() {
    const id = this.device?.id ?? '';
    if (id === this.#forId) return;
    this.#forId = id;
    this.readings = {};
    this.#recent.clear();
    this.#rows.clear();
    this.#show('', '');
    getDrawing(id).then(() => { if (this.#forId === id) this.requestUpdate(); }, () => {});
    this.#seed();
  }

  updated() {
    if (this.#polls === this.life) return;
    this.#polls = this.life;
    poll(() => this.#read(), EVERY, this.life);
    poll(() => this.#look(), LOOK, this.life);
  }

  /** Fetches what its screen shows, when that changed. */
  async #look() {
    const id = this.#forId;
    const lcd = cachedDrawing(id)?.picture ? cachedDrawing(id)?.screen?.lcd : '';
    if (!lcd) return;
    const res = await fetch(`/api/lcds/${enc(lcd)}/preview`, { cache: 'no-store', headers: this.#etag ? { 'If-None-Match': this.#etag } : {} }).catch(() => null);
    if (res?.status === 304) return;
    const url = res?.status === 200 ? URL.createObjectURL(await res.blob()) : '';
    // Decoded first, so that it doesn't flicker.
    const good = !!url && await Object.assign(new Image(), { src: url }).decode().then(() => true, () => false);
    if (good && id === this.#forId && this.isConnected) this.#show(url, res?.headers.get('ETag') ?? '');
    else {
      URL.revokeObjectURL(url);
      if (id === this.#forId) this.#show('', '');
    }
  }

  /** @param {string} url @param {string} etag */
  #show(url, etag) {
    if (this.shot) URL.revokeObjectURL(this.shot);
    [this.shot, this.#etag] = [url, etag];
  }

  /** @returns {Item[]} */
  get #items() { return (this.device?.page?.sections ?? []).flatMap((/** @type {any} */ s) => s.items ?? []); }

  /** The name a reading of the page has in the history: a fan's, else a sensor's. @param {string} of */
  #logged(of) {
    const id = this.device.id;
    return fanChannelsOf(id).some((c) => c.channel === of) ? `fan:${id}/${of}` : `sensor:${id}/${of}`;
  }

  /** The last minutes of its graphs, from the history. */
  async #seed() {
    const id = this.#forId;
    const graphs = this.#items.filter((i) => i.show === 'reading' && i.as === 'graph');
    if (!graphs.length) return;
    await loadFans().catch(() => null);
    const names = graphs.map((i) => this.#logged(i.of));
    try {
      const a = await getHistory({ readings: names, from: `-${SPAN / 60000}m`, step: 2 });
      if (id !== this.#forId || !Array.isArray(a?.t)) return;
      for (const r of a.readings ?? []) {
        const values = r.v ?? r.avg;
        const of = graphs[names.indexOf(r.name)]?.of;
        if (!of || !Array.isArray(values)) continue;
        const old = this.#series(of);
        const s = new Series(400);
        for (let k = 0; k < Math.min(a.t.length, values.length); k++) s.add(values[k], a.t[k]);
        // The live values taken meanwhile come after.
        for (let k = 0; k < old.count; k++) if (old.time(k) > (a.latest_ms ?? 0)) s.add(old.at(k), old.time(k));
        s.version++;
        this.#recent.set(of, s);
      }
      this.requestUpdate();
    } catch { /* no history: the live values only */ }
  }

  /** @param {string} of */
  #series(of) {
    let s = this.#recent.get(of);
    if (!s) this.#recent.set(of, s = new Series(400));
    return s;
  }

  async #read() {
    const id = this.#forId;
    const shows = (/** @type {string[]} */ ...what) => this.#items.some((i) => what.includes(i.show));
    if (!id || !shows('reading', 'fan')) return;
    const [r] = await Promise.all([api.get(`/api/devices/${enc(id)}/page`).catch(() => null), loadFans(true).catch(() => null)]);
    if (id !== this.#forId) return;
    this.readings = isObj(r?.readings) ? r.readings : {};
    for (const i of this.#items) if (i.show === 'reading' && i.as === 'graph') this.#series(i.of).push(this.#value(i.of)?.value ?? null);
    this.requestUpdate();
  }

  /** What a reading of the page is now: a sensor's, or a fan's speed. @param {string} of @returns {Reading | null} */
  #value(of) {
    const r = this.readings[of];
    if (r) return { ...r, label: sensorName(r.label) };
    const c = fanChannelsOf(this.device.id).find((x) => x.channel === of);
    if (!c) return null;
    const rpm = store.fanLive.get(`${c.device}/${c.channel}`)?.rpm ?? c.rpm;
    return typeof rpm === 'number' ? { label: channelName(c), kind: c.kind === 'pump' ? 'pump' : 'fan', value: rpm, unit: 'rpm' } : null;
  }

  /** @param {Item} i */
  #reading(i) {
    const r = this.#value(i.of);
    if (!r) return nothing;
    const row = html`<cd-sensor-row .reading=${{ key: i.of, ...r }}></cd-sensor-row>`;
    if (i.as === 'graph') {
      return html`<div class="ov-graph">${row}<cd-sparkline area kind=${r.kind} span=${SPAN} .data=${this.#series(i.of)}
        .min=${i.min ?? null} .max=${i.max ?? null}></cd-sparkline></div>`;
    }
    if (i.as === 'bar') {
      const [min, max] = [num(i.min, 0), num(i.max, 100)];
      return html`<div class="ov-bar">${row}<div class="ov-track" aria-hidden="true"><svg viewBox="0 0 100 1" preserveAspectRatio="none"><rect
        width=${clamp(((r.value - min) / Math.max(1e-6, max - min)) * 100, 0, 100)} height="1"></rect></svg></div></div>`;
    }
    return row;
  }

  /** @param {Item} i */
  #fan(i) {
    const c = fanChannelsOf(this.device.id).find((x) => x.channel === i.id);
    if (!c) return nothing;
    const live = store.fanLive.get(`${c.device}/${c.channel}`);
    const rpm = live?.rpm ?? c.rpm;
    const duty = live?.duty ?? c.duty;
    return html`<div class="ov-fan"><cd-sensor-row href=${deviceHref(this.device.id, 'fans')} .reading=${{
      key: i.id, label: channelName(c), kind: c.kind === 'pump' ? 'pump' : 'fan', unit: 'rpm', value: rpm, stopped: rpm === 0 && num(duty) > 0,
    }}></cd-sensor-row>${typeof duty === 'number' ? html`<span class="ov-duty tnum">${Math.round(duty)} %</span>` : nothing}</div>`;
  }

  /** @param {Item} i */
  #option(i) {
    const d = this.device;
    const o = (Array.isArray(d.options) ? d.options : []).find((/** @type {any} */ x) => x.key === i.key);
    if (!o) return nothing;
    const key = JSON.stringify([o, onThisPc()]);
    let row = this.#rows.get(i.key);
    if (row?.key !== key) {
      const box = document.createElement('div');
      box.className = 'set-list';
      box.append(...optionRows(d, [{ ...o }], () => { loadDevices(true).catch(() => {}); }, patchDevice, { cards: true }));
      this.#rows.set(i.key, row = { key, el: onThisPc() ? box : thisPcOnly(box) });
    }
    return row?.el;
  }

  /** @param {Item} i */
  async #press(i) {
    const name = this.#own(i.label);
    if (i.confirm && !(await confirmDialog({ heading: name, message: this.#own(i.confirm), confirm: name, danger: false }))) return;
    this.pressing = i.key;
    try {
      await api.post(`/api/devices/${enc(this.device.id)}/page/press`, { button: i.key });
      await loadDevices(true);
    } catch (e) { reportError(e, t('pressFailed', { name })); } finally { this.pressing = ''; }
  }

  /** @param {Item} i */
  #button(i) {
    const name = this.#own(i.label);
    const here = onThisPc();
    return html`<span class="ov-button"><cd-button label=${name} ?disabled=${!here || !this.device.enabled} ?busy=${this.pressing === i.key}
      title=${here ? nothing : t('onlyHere')} data-button=${i.key} @click=${() => this.#press(i)}></cd-button>${i.help
      ? html`<cd-help label=${t('about', { name })} text=${this.#own(i.help)}></cd-help>` : nothing}</span>`;
  }

  /** @param {Item} i */
  #area(i) {
    const at = `/api/devices/${enc(this.device.id)}/page/areas/${enc(i.id)}`;
    /** @type {any} */
    let last = Promise.resolve();
    // One after the other: a click's end never overtakes its beginning.
    const touch = (/** @type {string} */ what, /** @type {number} */ x, /** @type {number} */ y) => {
      last = last.then(() => api.post(at, { what, x, y })).then(() => (what === 'up' ? loadDevices(true) : null)).catch((/** @type {any} */ e) => { if (what === 'up') reportError(e, this.#own(i.label)); });
    };
    let el = this.#rows.get(`area/${i.id}`);
    if (!el) {
      const area = /** @type {import('../../kit/shape-area.js').CdShapeArea} */ (document.createElement('cd-shape-area'));
      Object.assign(area, { width: i.width, height: i.height, fps: i.fps, load: () => api.get(at).then((/** @type {any} */ r) => r.shapes), say: (/** @type {string} */ text) => this.#drawn(text) });
      this.#rows.set(`area/${i.id}`, el = { key: '', el: area });
      if (i.touch) area.dataset.may = '';
    }
    const area = /** @type {any} */ (el.el);
    area.label = this.#own(i.label);
    if (i.touch && !area.sends) area.sends = touch;
    area.touch = i.touch && onThisPc() && this.device.enabled ? area.sends : null;
    return area;
  }

  /** @param {Item} i */
  #item(i) {
    if (i.show === 'option') return this.#option(i);
    if (i.show === 'reading') return this.#reading(i);
    if (i.show === 'fan') return this.#fan(i);
    if (i.show === 'area') return this.#area(i);
    if (i.show === 'picture') return html`<img class="ov-picture" src=${i.file} alt=${this.#own(i.label)} loading="lazy">`;
    if (i.show === 'text') return html`<p class="ov-text">${this.#own(i.text)}</p>`;
    if (i.show === 'link') return html`<a class="ov-link" href=${i.url} target="_blank" rel="noopener noreferrer" title=${i.url}>${this.#own(i.label)}${icon('external')}</a>`;
    return nothing;
  }

  /** A section's items: buttons (and links) that follow each other share a line. @param {any} s */
  #section(s) {
    /** @type {unknown[]} */
    const out = [];
    /** @type {unknown[]} */
    let line = [];
    const end = () => { if (line.length) out.push(html`<div class="ov-actions">${line}</div>`); line = []; };
    for (const i of s.items ?? []) {
      if (i.show === 'button') line.push(this.#button(i));
      else if (i.show === 'link') line.push(this.#item(i));
      else {
        end();
        const shown = this.#item(i);
        if (shown !== nothing) out.push(shown);
      }
    }
    end();
    // Nothing of it is there now.
    if (!out.length) return nothing;
    return html`<cd-card level="3" heading=${this.#own(s.title)} help=${s.help ? this.#own(s.help) : ''} data-part="page-section"><div class="ov-items">${out}</div></cd-card>`;
  }

  render() {
    const d = this.device;
    if (!d?.page) return nothing;
    const drawing = cachedDrawing(d.id);
    // With a photo of the product: it, lit by its LEDs as they are now.
    const hero = drawing?.picture ? html`<cd-device-art class="ov-art" label=${t('live', { name: d.name })} .drawing=${drawing} .feed=${liveLeds}
        .start=${startOf(d.id)} state=${d.enabled ? nothing : 'off'} picture=${d.enabled ? this.shot : ''}></cd-device-art>`
      : d.page.picture ? html`<img class="ov-photo" src=${d.page.picture} alt=${d.info?.name || d.name}>` : nothing;
    return html`${hero === nothing ? nothing : html`<div class="ov-hero" data-part="product">${hero}</div>`}
      <cd-grid pack min="400px" class="dv-cards">${(d.page.sections ?? []).map((/** @type {any} */ s) => this.#section(s))}</cd-grid>`;
  }
}
customElements.define('cd-device-overview', CdDeviceOverview);
