// @ts-check
// <cd-reading-picker>: choosing a reading by clicking the device it comes from. The
// devices of this PC as equal tiles; a click shows a device's main readings with
// their values, and the rest in two closed groups; a search over everything stays
// on top (lib/reading-devices.js says what is main, more and detail).
//
//   <cd-reading-picker .signals=${signals} .games=${games} value="gpu.temp"
//     @pick=${(e) => use(e.detail)}></cd-reading-picker>
//   <cd-reading-picker multiple limit="8" .signals=${signals} .value=${names}
//     @change=${(e) => set(e.detail)}></cd-reading-picker>
//
// API
// - `signals`, `games`: `GET /api/signals` and `GET /api/games`. Set `signals` again for
//   live values: only the numbers change. `items` instead: a picker's own list
//   (signalOptions(), with items of its own), or a function that gives it, read
//   again each second while the picker is in the page.
// - `value`: the chosen name, or a list of names with `multiple`. With one name the
//   picker opens at its device.
// - `multiple`: readings are ticked, at most `limit` (0: any number).
// - `device`: the key of the device to open at (readingDevices()[n].key).
// - `only`: what a reading must measure: "temperature", "fan", "power", "load"…,
//   several with spaces between.
// - `unlisted`: what the search says besides when nothing matches ({q}: what was typed).
// - Events (not bubbling): `pick`, detail: the item (its `value` is the name);
//   with `multiple` `change` instead, detail: the names, in the order they were ticked.
//
// Keys: the arrows go through the tiles and the readings, from the search too;
// Enter in the search takes the first reading found.

import { CdElement, icon } from '../base/element.js';
import { html, nothing, repeat } from '../base/lit.js';
import { storage } from '../core.js';
import { findDevice } from '../data.js';
import { cachedDrawing, getDrawing } from '../drawings.js';
import { messages } from '../lib/i18n.js';
import { partDrawing } from '../lib/part-drawings.js';
import { deviceKindName, measures, onlyReadings, readingIndex, searchReadings, withChosen } from '../lib/reading-devices.js';
import { rememberSignal, signalOptions } from '../lib/signals.js';
import './button.js';
import './device-art.js';
import './input.js';

/** @typedef {import('../lib/reading-devices.js').Item} Item */
/** @typedef {import('../lib/reading-devices.js').ReadingDevice} ReadingDevice */

const t = messages('shell.kit.reading-picker', {
  search: 'Search all readings',
  placeholder: 'Search all readings',
  devices: 'Devices',
  recent: 'Recently used',
  back: 'All devices',
  more: 'More readings',
  detail: 'Single pins and cores',
  detailOther: 'Details',
  readings: { one: '{n} reading', other: '{n} readings' },
  found: { one: '{n} found', other: '{n} found', none: 'Nothing found' },
  noMatch: 'Nothing matches “{q}”.',
  empty: 'No readings yet.',
  notListed: 'Not listed now',
  inUse: 'In use',
  chosen: '{n} chosen',
  chosenOf: '{n} of {max} chosen',
});

const RECENT_KEY = 'signals.recent';
/** How often the values of `items` are read again. */
const VALUES_MS = 1000;
/** How many of the readings used lately show above the devices. */
const RECENT_MAX = 4;
/** The most readings a search shows. */
const FOUND_MAX = 200;

/** The signals used lately, newest first. @returns {string[]} */
export function recentSignals() {
  const list = storage.get(RECENT_KEY, []);
  return Array.isArray(list) ? list.filter((x) => typeof x === 'string') : [];
}

/** Notes that a signal was chosen (for "Recently used"). @param {string} name */
export function noteSignalUse(name) {
  if (name) storage.set(RECENT_KEY, rememberSignal(storage.get(RECENT_KEY, []), name));
}

/**
 * The name of a device's closed group. @param {{ kind: string }} d @param {'more' | 'detail'} g
 */
export const groupName = (d, g) => (g === 'more' ? t('more') : t(['processor', 'graphics_card', 'power'].includes(d.kind) ? 'detail' : 'detailOther'));

/**
 * A device's name for a tile: a graphics card's without its maker's words, and where
 * it sits apart ("RTX 5090", "PCIEX16_2"), so two of one model can be told apart.
 * @param {ReadingDevice} d
 */
function shortName(d) {
  if (d.kind !== 'graphics_card') return { name: d.name, place: '' };
  const [name, place = ''] = d.name.split(' · ');
  return { name: name.replace(/^(nvidia|amd|intel)(\(r\))?\s+/i, '').replace(/^(geforce|radeon)(\(tm\))?\s+(?=\S)/i, ''), place };
}

export class CdReadingPicker extends CdElement {
  static properties = {
    signals: { attribute: false },
    games: { attribute: false },
    items: { attribute: false },
    value: {},
    multiple: { type: Boolean },
    limit: { type: Number },
    device: {},
    only: {},
    unlisted: {},
    at: { state: true },
    query: { state: true },
    opened: { state: true },
  };

  /** @type {{ devices: ReadingDevice[], all: Item[] }} */
  #index = { devices: [], all: [] };
  /** What was used lately, as it was when the picker came up: ticking moves nothing. @type {string[]} */
  #recent = [];
  /** It has opened at the chosen reading's device, or shown that there is none. */
  #placed = false;
  /** Drawings asked for. @type {Set<string>} */
  #asked = new Set();
  /** Where the focus goes after the next update: into a device, or back to its tile. @type {{ into: string } | { from: string } | null} */
  #go = null;
  /** The devices' scroll position, for Back. */
  #scroll = 0;

  constructor() {
    super();
    /** @type {any} */
    this.signals = null;
    /** @type {any} */
    this.games = null;
    /** @type {any[] | (() => any[]) | null} */
    this.items = null;
    /** @type {string | string[]} */
    this.value = '';
    this.multiple = false;
    this.limit = 0;
    this.device = '';
    this.only = '';
    this.unlisted = '';
    /** The key of the device that is open, or ''. */
    this.at = '';
    this.query = '';
    /** The groups that are open. @type {Record<string, boolean>} */
    this.opened = {};
  }

  connectedCallback() {
    super.connectedCallback();
    this.dataset.part = 'reading-picker';
    this.#recent = recentSignals();
    const timer = setInterval(() => { if (typeof this.items === 'function') this.requestUpdate('items'); }, VALUES_MS);
    this.life.addEventListener('abort', () => clearInterval(timer));
  }

  /** The names chosen. @returns {string[]} */
  get chosen() {
    return Array.isArray(this.value) ? this.value : this.value ? [this.value] : [];
  }

  /** @param {import('../base/lit.js').PropertyValues<this>} changed */
  willUpdate(changed) {
    if (['signals', 'games', 'items', 'only'].some((k) => changed.has(/** @type {any} */ (k)))) {
      const list = typeof this.items === 'function' ? this.items() : this.items;
      const index = readingIndex(list ?? signalOptions(this.signals, this.games));
      this.#index = { devices: onlyReadings(index.devices, this.only), all: index.all.filter((it) => measures(it, this.only)) };
    }
    if (changed.has('device') && this.device) {
      this.at = this.device;
      this.#placed = true;
    }
    if (!this.#placed && this.#index.all.length) {
      this.#placed = true;
      const it = this.multiple ? undefined : this.#index.all.find((x) => x.value === this.value);
      const d = it && this.#index.devices.find((x) => x.key === it.device);
      if (d) {
        this.at = d.key;
        const shown = withChosen([d], this.chosen)[0];
        for (const g of /** @type {const} */ (['more', 'detail'])) if (shown[g].some((x) => x.value === this.value)) this.opened = { ...this.opened, [`${d.key}/${g}`]: true };
        this.updateComplete.then(() => this.querySelector('.kit-rp-row[data-on]')?.scrollIntoView({ block: 'nearest' }));
      }
    }
  }

  updated() {
    const go = this.#go;
    if (!go) return;
    this.#go = null;
    const body = this.querySelector('.kit-rp-body');
    if ('into' in go) {
      if (body) body.scrollTop = 0;
      /** @type {HTMLElement | null} */ (this.querySelector('.kit-rp-row:not([disabled])') ?? this.querySelector('.kit-rp-group > summary') ?? this.querySelector('.kit-rp-back button'))?.focus({ preventScroll: true });
    } else {
      if (body) body.scrollTop = this.#scroll;
      /** @type {HTMLElement | null} */ (this.querySelector(`.kit-rp-tile[data-key="${CSS.escape(go.from)}"]`))?.focus({ preventScroll: true });
    }
  }

  /** @param {FocusOptions} [opts] */
  focus(opts) {
    /** @type {HTMLElement | null} */ (this.querySelector('.kit-rp-find'))?.focus(opts);
  }

  /** @param {ReadingDevice} d */
  #open(d) {
    this.#scroll = this.querySelector('.kit-rp-body')?.scrollTop ?? 0;
    this.at = d.key;
    this.#go = { into: d.key };
  }

  #back() {
    this.#go = { from: this.at };
    this.at = '';
  }

  /** @param {Item} it */
  #take(it) {
    if (!this.multiple) {
      noteSignalUse(it.value);
      this.dispatchEvent(new CustomEvent('pick', { detail: it }));
      return;
    }
    const names = this.chosen;
    const on = names.includes(it.value);
    if (!on && this.#full()) return;
    if (!on) noteSignalUse(it.value);
    this.value = on ? names.filter((n) => n !== it.value) : [...names, it.value];
    this.dispatchEvent(new CustomEvent('change', { detail: [...this.value] }));
  }

  #full() {
    return this.multiple && this.limit > 0 && this.chosen.length >= this.limit;
  }

  /** The arrows through the tiles and the readings, by where they stand. @param {KeyboardEvent} e */
  #keys(e) {
    const from = /** @type {HTMLElement} */ (e.target);
    const inSearch = !!from.closest('.kit-rp-find');
    if (inSearch && e.key === 'Enter') {
      if (!this.query.trim()) return;
      e.preventDefault();
      /** @type {HTMLElement | null} */ (this.querySelector('.kit-rp-row:not([disabled])'))?.click();
      return;
    }
    const dir = { ArrowDown: [0, 1], ArrowUp: [0, -1], ArrowRight: [1, 0], ArrowLeft: [-1, 0] }[e.key];
    if (!dir || e.altKey || e.ctrlKey || e.metaKey || e.shiftKey || (inSearch && !dir[1])) return;
    const all = /** @type {HTMLElement[]} */ ([...this.querySelectorAll('.kit-rp-tile, .kit-rp-row:not([disabled]), .kit-rp-group > summary, .kit-rp-back button')]);
    const here = from.getBoundingClientRect();
    if (inSearch) {
      if (dir[1] < 0) return;
      e.preventDefault();
      (all.find((x) => !x.closest('.kit-rp-back')) ?? all[0])?.focus();
      return;
    }
    if (!all.includes(from)) return;
    e.preventDefault();
    let best = null, least = Infinity;
    for (const x of all) {
      if (x === from) continue;
      const r = x.getBoundingClientRect();
      const dx = r.left - here.left, dy = r.top - here.top;
      const ahead = dir[0] ? (Math.abs(dy) < 4 ? dx * dir[0] : 0) : dy * dir[1];
      if (ahead < 4) continue;
      const cost = dir[0] ? ahead : ahead * 4 + Math.abs(dx);
      if (cost < least) { least = cost; best = x; }
    }
    if (best) best.focus();
    else if (dir[1] < 0) this.focus();
  }

  /** The picture of a device: its own drawing where Candela drives it, else its kind's. @param {ReadingDevice} d */
  #drawing(d) {
    const id = d.key.startsWith('dev:') ? d.key.slice(4) : '';
    if (id && findDevice(id)) {
      const own = cachedDrawing(id);
      if (own) return own;
      if (!this.#asked.has(id)) {
        this.#asked.add(id);
        getDrawing(id).then(() => this.requestUpdate(), () => {});
      }
    }
    return partDrawing(d.kind === 'power' && /wireview/i.test(`${d.key} ${d.name}`) ? 'meter' : d.kind);
  }

  /** @param {ReadingDevice} d */
  #art(d) {
    return html`<span class="kit-rp-art" aria-hidden="true"><cd-device-art fill pad="1" .drawing=${this.#drawing(d)}></cd-device-art></span>`;
  }

  /** @param {ReadingDevice} d */
  #tile(d) {
    const all = [...d.main, ...d.more, ...d.detail];
    const n = all.filter((it) => this.chosen.includes(it.value)).length;
    const first = d.main[0];
    const { name, place: at } = shortName(d);
    // Where the card sits tells several cards apart; one alone shows what its number is.
    const place = this.#index.devices.filter((x) => x.kind === 'graphics_card').length > 1 ? at : '';
    const line = first?.detail ? html`<span class="kit-rp-what">${place ? `${place} · ${first.name}` : first.name}</span><span class="kit-rp-num">${first.detail}</span>`
      : html`<span class="kit-rp-what">${place || t('readings', { n: all.length })}</span>`;
    return html`<button type="button" class="kit-rp-tile" data-key=${d.key} ?data-on=${n > 0} title=${d.name} @click=${() => this.#open(d)}>
      ${this.#art(d)}
      <span class="kit-rp-text"><span class="kit-rp-name">${name}</span><span class="kit-rp-line kit-rp-main">${line}</span></span>
      ${n ? html`<span class="kit-rp-n">${this.multiple ? html`<span aria-hidden="true">${n}</span><span class="vh">${t('chosen', { n })}</span>` : html`${icon('check')}<span class="vh">${t('inUse')}</span>`}</span>` : nothing}
    </button>`;
  }

  /** A reading. @param {Item} it @param {boolean} [where] With its device's name (a search, what was used lately). */
  #row(it, where = false) {
    const on = this.chosen.includes(it.value);
    const mark = html`<span class="kit-rp-mark" aria-hidden="true">${on ? icon('check') : nothing}</span>`;
    return html`<button type="button" class="kit-rp-row" data-value=${it.value} title=${it.name === it.value ? it.value : `${it.name}\n${it.value}`} ?data-on=${on}
      role=${this.multiple ? 'checkbox' : nothing} aria-checked=${this.multiple ? String(on) : nothing} aria-current=${!this.multiple && on ? 'true' : nothing}
      ?disabled=${!on && this.#full()} @click=${() => this.#take(it)}>
      ${mark}
      <span class="kit-rp-text"><span class="kit-rp-name">${it.name}</span>${where ? html`<span class="kit-rp-line">${it.deviceName || it.group || ''}</span>` : nothing}</span>
      <span class="kit-rp-num">${it.detail || ''}</span>
    </button>`;
  }

  /** @param {Item[]} list @param {boolean} [where] */
  #rows(list, where = false) {
    return html`<div class="kit-rp-rows" ?data-where=${where}>${repeat(list, (it) => it.value, (it) => this.#row(it, where))}</div>`;
  }

  /** A closed group of a device. @param {ReadingDevice} d @param {'more' | 'detail'} g */
  #group(d, g) {
    const list = d[g];
    if (!list.length) return nothing;
    const key = `${d.key}/${g}`;
    // A device with nothing before the group shows it open.
    const open = this.opened[key] ?? (!d.main.length && (g === 'more' || !d.more.length));
    return html`<details class="kit-rp-group" data-group=${g} .open=${open}
      @toggle=${(/** @type {Event} */ e) => { const now = /** @type {HTMLDetailsElement} */ (e.currentTarget).open; if (now !== open) this.opened = { ...this.opened, [key]: now }; }}>
      <summary>${icon('chev')}<span>${groupName(d, g)}</span><span class="kit-rp-count">${list.length}</span></summary>
      ${open ? this.#rows(list) : nothing}
    </details>`;
  }

  /** @param {ReadingDevice} d */
  #one(d) {
    const kind = deviceKindName(d.kind);
    return html`<section class="kit-rp-device" aria-label=${d.name}>
      <div class="kit-rp-top">
        <cd-button class="kit-rp-back" small ghost icon="back" label=${t('back')} @click=${() => this.#back()}></cd-button>
        ${this.#art(d)}
        <span class="kit-rp-text"><span class="kit-rp-name" title=${d.name}>${d.name}</span>${kind !== d.name ? html`<span class="kit-rp-line">${kind}</span>` : nothing}</span>
      </div>
      ${d.main.length ? this.#rows(d.main) : nothing}
      ${this.#group(d, 'more')}
      ${this.#group(d, 'detail')}
    </section>`;
  }

  #found() {
    const q = this.query.trim();
    const list = searchReadings(this.#index.all, q);
    return html`${list.length ? this.#rows(list.slice(0, FOUND_MAX), true)
      : html`<p class="kit-rp-empty">${t('noMatch', { q })}${this.unlisted ? ` ${this.unlisted.replace('{q}', q)}` : ''}</p>`}
      <span class="vh" role="status">${t('found', { n: list.length })}</span>`;
  }

  /** @param {ReadingDevice[]} devices */
  #all(devices) {
    if (!devices.length) return html`<p class="kit-rp-empty">${t('empty')}</p>`;
    /** @type {Map<string, Item>} */
    const by = new Map(this.#index.all.map((it) => [it.value, it]));
    // With `only`, a name that isn't listed may measure something else.
    const recent = this.#recent.flatMap(/** @returns {Item | Item[]} */ (name) => by.get(name) ?? (this.only ? [] : [{ value: name, name, group: t('notListed') }]));
    return html`${recent.length ? html`<section class="kit-rp-recent" aria-label=${t('recent')}><h3>${t('recent')}</h3>${this.#rows(recent.slice(0, RECENT_MAX), true)}</section>` : nothing}
      <section aria-label=${t('devices')}><div class="kit-rp-tiles">${repeat(devices, (d) => d.key, (d) => this.#tile(d))}</div></section>`;
  }

  render() {
    const devices = withChosen(this.#index.devices, this.chosen);
    const d = devices.find((x) => x.key === this.at);
    const n = this.chosen.length;
    return html`<div class="kit-rp" @keydown=${(/** @type {KeyboardEvent} */ e) => this.#keys(e)}>
      <cd-input class="kit-rp-find" type="search" label=${t('search')} hide-label placeholder=${t('placeholder')} .value=${this.query}
        @input=${(/** @type {Event} */ e) => { e.stopPropagation(); this.query = String(/** @type {any} */ (e.currentTarget).value ?? ''); }}
        @change=${(/** @type {Event} */ e) => e.stopPropagation()}></cd-input>
      <div class="kit-rp-body">${this.query.trim() ? this.#found() : d ? this.#one(d) : this.#all(devices)}</div>
      ${this.multiple ? html`<div class="kit-rp-foot" role="status">${this.limit > 0 ? t('chosenOf', { n, max: this.limit }) : t('chosen', { n })}</div>` : nothing}
    </div>`;
  }
}
customElements.define('cd-reading-picker', CdReadingPicker);
