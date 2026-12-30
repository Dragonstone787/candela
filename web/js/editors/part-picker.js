// @ts-check
// <cd-part-picker>: the sheet beside the LED ports that adds a fan, strip or block
// to one of them: every part Candela knows, by brand, as equal tiles; and a
// universal part for the rest, described in a form, its LEDs counted by lighting
// them ("Find out"). It also edits a universal part that is on a port already.
//
// - `to`: what it adds to (null: closed), PickerFor below.
// - `cat`: the parts (lib/led-parts.js, catalogue()).
// - `pick` (an event) has the entry in `detail`; `close` when it closed.
//
// The light of "Find out" ends however the form is left: All lit, Cancel, another
// tab of the sheet, a search, the sheet closed, the page left or closed.

import { CdElement } from '../base/element.js';
import { html, live, nothing, repeat } from '../base/lit.js';
import { angleAt, byBrand, describe, findParts, ledCounter, newUniversal, universalLook, UNIVERSAL, usualLength, wrong } from '../lib/led-parts.js';
import { partArt } from './part-art.js';
import { adapterText, ledsText, nameOf, openText, partHelp, sizesText, t, wrongText } from './port-words.js';
import '../kit/button.js';
import '../kit/help.js';
import '../kit/layout.js';
import '../kit/input.js';
import '../kit/number.js';
import '../kit/segmented.js';
import '../kit/sheet.js';

/** @typedef {import('../lib/led-parts.js').Entry} Entry */
/** @typedef {import('../lib/led-parts.js').Family} Family */
/** @typedef {import('../lib/led-parts.js').Part} Part */
/** @typedef {import('../lib/led-parts.js').Unsupported} Unsupported */
/**
 * What the picker adds to. `used`, `entries`, `all`: the LEDs and entries of the
 * port and the LEDs of all ports, without the entry being edited (`edit`);
 * `before`: the LEDs on the wire before the new part. `light(n)` lights the first
 * `n` LEDs of the port and answers for how long, `dark()` ends it, `darkNow()` ends
 * it from a page that is closing.
 * @typedef {{ port: import('../lib/led-parts.js').Port, plug: string, adapters: Record<string, string | null>,
 *   used: number, entries: number, all: number, total: number | null, before: number, edit: Entry | null,
 *   light: (leds: number) => Promise<any>, dark: () => Promise<any>, darkNow: () => void }} PickerFor
 */

/** Beside the page where there is room for both; over it, and modal, elsewhere. */
const BESIDE = '(min-width: 1400px)';
/** A part's drawing in a tile. @type {[number, number]} */
const TILE = [108, 56];
/** The shape's own small drawing has this many LEDs. */
const SHAPE_LEDS = 12;

export class CdPartPicker extends CdElement {
  static properties = {
    to: { attribute: false },
    cat: { attribute: false },
    q: { state: true },
    kind: { state: true },
    brand: { state: true },
    family: { state: true },
    size: { state: true },
    leds: { state: true },
    number: { state: true },
    uni: { state: true },
    lit: { state: true },
    out: { state: true },
    litError: { state: true },
    modal: { state: true },
  };

  /** @type {ReturnType<typeof ledCounter> | null} */
  #counter = null;
  /** The light goes out by itself at the end of its time. */
  #outTimer = 0;

  constructor() {
    super();
    /** @type {PickerFor | null} */
    this.to = null;
    /** @type {import('../lib/led-parts.js').Catalogue | null} */
    this.cat = null;
    this.q = '';
    /** @type {string} */
    this.kind = 'fan';
    this.brand = '';
    /** The tile chosen. @type {Family | null} */
    this.family = null;
    /** Its size, and its LED count where it can have several (0: its usual one). */
    this.size = 0;
    this.leds = 0;
    this.number = 1;
    /** The universal part in the form. @type {Entry} */
    this.uni = newUniversal();
    /** The LEDs of the part lit while they are being counted, null while they aren't. @type {number | null} */
    this.lit = null;
    /** The light went out by itself. */
    this.out = false;
    this.litError = '';
    this.modal = false;
  }

  connectedCallback() {
    super.connectedCallback();
    window.addEventListener('pagehide', () => { if (this.#counter?.on) this.to?.darkNow(); }, { signal: this.life });
  }

  disconnectedCallback() {
    this.#endCount();
    super.disconnectedCallback();
  }

  /** @param {import('../base/lit.js').PropertyValues<this>} changed */
  willUpdate(changed) {
    if (!changed.has('to')) return;
    const before = /** @type {PickerFor | null} */ (changed.get('to'));
    // The same port with its LEDs counted again: the choice stays.
    if (this.to && before && before.port.port === this.to.port.port && before.edit === this.to.edit) return;
    this.#endCount();
    if (!this.to) return;
    this.modal = !matchMedia(BESIDE).matches;
    this.q = '';
    this.brand = '';
    this.family = null;
    this.number = 1;
    if (this.to.edit) {
      this.kind = 'any';
      this.uni = this.to.edit;
      this.number = this.to.edit.count ?? 1;
    } else if (this.kind === 'any' && before?.edit) this.uni = newUniversal();
  }

  /* ─── What is chosen ─── */

  /** The form of a universal part shows. */
  get #form() { return this.kind === 'any' && !this.q; }

  /** @returns {Part | null} */
  get #part() { return this.family ? this.family.parts.find((p) => p.size_mm === this.size) ?? this.family.parts[0] : null; }

  /** The entry it would add. @returns {Entry | null} */
  get entry() {
    if (this.#form) return { ...this.uni, leds: this.lit ?? this.uni.leds, count: this.number };
    const p = this.#part;
    if (!p) return null;
    return { component: p.id, count: this.number, leds: p.other_counts?.some((o) => o.leds === this.leds) ? this.leds : p.leds };
  }

  /** @param {Family} f */
  #choose(f) {
    this.family = f;
    if (!f.parts.some((p) => p.size_mm === this.size)) this.size = f.parts[0].size_mm;
    this.leds = 0;
  }

  /** @param {string} kind */
  #show(kind) {
    this.#endCount();
    this.kind = kind;
    this.brand = '';
    this.family = null;
    this.number = 1;
  }

  /** @param {string} q */
  #search(q) {
    if (q) this.#endCount();
    if (!!q !== !!this.q) this.family = null;
    this.q = q;
  }

  #done() {
    const e = this.entry;
    if (!e) return;
    this.#endCount();
    const tile = /** @type {HTMLElement | null} */ (this.querySelector('.pp-tile[aria-pressed="true"]'));
    this.dispatchEvent(new CustomEvent('pick', { detail: e }));
    if (this.#form) this.uni = { ...e, count: 1 };
    this.family = null;
    this.number = 1;
    // Add is disabled now: the focus goes back to the part.
    tile?.focus({ preventScroll: true });
  }

  /* ─── Counting the LEDs ─── */

  #startCount() {
    const to = this.to;
    if (!to) return;
    this.#counter = ledCounter({
      light: async (n) => {
        const r = await to.light(n);
        clearTimeout(this.#outTimer);
        const s = Number(r?.ends_in_s);
        if (s > 0) this.#outTimer = window.setTimeout(() => { if (this.lit != null) this.out = true; }, s * 1000);
      },
      dark: () => to.dark(),
      told: (e) => { this.litError = e ? e.message || String(e) : ''; },
    });
    this.litError = '';
    this.#light(1);
    this.#toNumber();
  }

  /** The button pressed is gone: the focus goes to the number beside it (the arrow keys light more). */
  async #toNumber() {
    await this.updateComplete;
    await /** @type {any} */ (this.querySelector('cd-sheet'))?.updateComplete;
    const number = /** @type {any} */ (this.querySelector('.pp-leds cd-number'));
    await number?.updateComplete;
    number?.querySelector('input')?.focus({ preventScroll: true });
  }

  /** Lights the part's first `n` LEDs, and all before it on the wire. @param {number} n */
  #light(n) {
    this.lit = n;
    this.out = false;
    this.#counter?.set((this.to?.before ?? 0) + n);
  }

  /** Ends it; with `keep` the LEDs lit are the part's. */
  #endCount(keep = false) {
    clearTimeout(this.#outTimer);
    this.#counter?.stop();
    this.#counter = null;
    if (this.lit != null && keep) this.#uni({ leds: this.lit });
    this.lit = null;
    this.out = false;
    this.litError = '';
  }

  /* ─── The sheet ─── */

  render() {
    const to = this.to;
    return html`<cd-sheet class="pp-sheet" ?modal=${this.modal} .open=${live(!!to)}
      heading=${to ? t(to.edit ? 'editOn' : 'addTo', { port: to.port.name }) : ''}
      .body=${to && this.cat ? this.#body() : nothing} .footer=${to && this.cat ? this.#foot() : null}
      @close=${() => { this.#endCount(); this.dispatchEvent(new Event('close')); }}></cd-sheet>`;
  }

  #body() {
    const to = /** @type {PickerFor} */ (this.to);
    if (to.edit) return html`<div class="pp">${this.#uniForm()}</div>`;
    return html`<div class="pp">
      <div class="pp-find">
        <cd-input type="search" label=${t('find')} hide-label placeholder=${t('find')} autofocus .value=${this.q}
          @input=${(/** @type {any} */ e) => this.#search(e.target.value.trim())}></cd-input>
        ${this.q ? nothing : html`<cd-segmented small hide-label label=${t('kind')} .value=${this.kind}
          .options=${[['fan', 'fans'], ['strip', 'strips'], ['block', 'blocks'], ['any', 'universal']].map(([value, key]) => ({ value, label: t(/** @type {any} */ (key)) }))}
          @change=${(/** @type {any} */ e) => this.#show(e.target.value)}></cd-segmented>`}
        ${this.q || this.kind === 'any' ? nothing : this.#brands()}
      </div>
      ${this.#form ? this.#uniForm() : this.#tiles()}</div>`;
  }

  #brands() {
    const cat = /** @type {import('../lib/led-parts.js').Catalogue} */ (this.cat);
    const here = byBrand(findParts(cat, { kind: this.kind }).found).map(([b]) => b);
    if (here.length < 2) return nothing;
    return html`<div class="pp-chips" role="group" aria-label=${t('brands')}>${['', ...here].map((b) => html`<button type="button" class="pp-chip"
      aria-pressed=${String(this.brand === b)} @click=${() => { this.brand = b; this.family = null; }}>${b ? this.#brandName(b) : t('all')}</button>`)}</div>`;
  }

  /** @param {string} b */
  #brandName(b) { return b === 'own' ? t('own') : b === 'Generic' ? t('generic') : b; }

  #tiles() {
    const cat = /** @type {import('../lib/led-parts.js').Catalogue} */ (this.cat);
    const { found, cant } = findParts(cat, this);
    if (!found.length && !cant.length) {
      return html`<div class="pp-none"><p>${t('noMatch')}</p><cd-button small label=${t('useUniversal')} @click=${() => { this.q = ''; this.#show('any'); }}></cd-button></div>`;
    }
    return html`${byBrand(found).map(([b, list]) => html`<section><h3>${this.#brandName(b)}</h3>
        <div class="pp-grid">${repeat(list, (f) => f.id, (f) => this.#tile(f))}</div></section>`)}
      ${cant.length ? html`<section><h3>${t('cant')}</h3><div class="pp-grid">${cant.map((u) => html`<div class="pp-tile off">
        <span class="pp-name" title=${`${u.brand} ${u.name}`}>${u.name}</span><span class="pp-sub">${u.brand}</span><span class="pp-why" title=${u.reason}>${u.reason}</span></div>`)}</div></section>` : nothing}`;
  }

  /** @param {Family} f */
  #tile(f) {
    const p = f.parts[0];
    return html`<button type="button" class="pp-tile" aria-pressed=${String(this.family === f)} title=${`${f.brand} ${f.name}`.trim()} @click=${() => this.#choose(f)}>
      <span class="pp-pic">${partArt({ kind: p.kind, box: p.box_mm, at: p.at, copies: p.copies }, { max: TILE, first: false })}</span>
      <span class="pp-name">${f.name}</span><span class="pp-sub">${ledsText(f.parts.map((x) => x.leds))}</span><span class="pp-sub">${sizesText(f.parts.map((x) => x.size_mm))}</span></button>`;
  }

  #foot() {
    const to = /** @type {PickerFor} */ (this.to);
    const cat = /** @type {import('../lib/led-parts.js').Catalogue} */ (this.cat);
    const e = this.entry;
    const s = e && describe(e, cat);
    const part = s?.part ?? null;
    const more = s ? s.leds * s.count : 0;
    const max = to.port.max_leds;
    const why = e && wrong(to.port, { used: to.used + more, entries: to.entries + 1, maxEntries: cat.maxEntries, all: to.all + more, total: to.total });
    const say = why ? wrongText(why) : part ? [adapterText(part.plug, to.plug, to.adapters), openText(part)].filter(Boolean).join(' · ') : '';
    const help = partHelp(part);
    const sizes = part && this.family ? this.family.parts : [];
    const counts = s?.counts ?? [];
    return html`<div class="pp-foot">
      <div class="pp-line"><span class="pp-name pp-chosen">${e && s ? nameOf(e, s) : t('noneChosen')}</span>${help.length && part
        ? html`<cd-help label=${t('aboutPart', { name: part.title })} .text=${help}></cd-help>` : nothing}<span class="pp-grow"></span>
        <span class=${`lp-meter${why && why.why !== 'few' ? ' over' : ''}`}><span class="tnum">${t('used', { n: to.used + more, max })}</span>${bar(to.used, more, max)}</span></div>
      <p class=${`pp-say${why ? ' warn' : ''}`} role="status" title=${say}>${say}</p>
      <div class="pp-line pp-do">
        ${sizes.length > 1 ? html`<cd-segmented small hide-label label=${t('size')} .value=${String(part?.size_mm)}
          .options=${sizes.map((p) => ({ value: String(p.size_mm), label: String(p.size_mm), title: p.title }))}
          @change=${(/** @type {any} */ ev) => { this.size = Number(ev.target.value); }}></cd-segmented>` : nothing}
        ${part && counts.length > 1 ? html`<cd-segmented small hide-label label=${t('ledCount')} .value=${String(s?.leds)}
          .options=${counts.map((n) => ({ value: String(n), label: String(n), title: t('leds', { n }) }))}
          @change=${(/** @type {any} */ ev) => { this.leds = Number(ev.target.value); }}></cd-segmented>` : nothing}
        <span class="pp-grow"></span>
        <cd-number class="lp-count" hide-label label=${t('number')} min="1" max=${cat.maxCount} .value=${this.number}
          @input=${(/** @type {any} */ ev) => { this.number = ev.target.value ?? 1; }}></cd-number>
        <cd-button primary label=${t(to.edit ? 'save' : 'add')} ?disabled=${!e || !!why || this.lit != null} @click=${() => this.#done()}></cd-button>
      </div></div>`;
  }

  /* ─── A universal part ─── */

  /** Changes the part in the form. @param {Partial<Entry>} change */
  #uni(change) { this.uni = { ...this.uni, ...change }; }

  /** @param {Partial<import('../lib/led-parts.js').Universal>} change */
  #is(change) { this.#uni({ universal: { ...this.uni.universal, ...change } }); }

  /** @param {'fan' | 'strip'} kind */
  #uniKind(kind) {
    this.#endCount();
    const { leds, universal } = this.uni;
    this.uni = { ...this.uni, component: UNIVERSAL, leds, universal: { ...newUniversal(kind).universal, ...(universal?.name ? { name: universal.name } : {}) } };
  }

  /** A click on the fan's drawing: the first LED sits there. @param {MouseEvent} e */
  #startAt(e) {
    const box = /** @type {HTMLElement} */ (e.currentTarget).querySelector('svg')?.getBoundingClientRect();
    if (box) this.#is({ start_deg: angleAt(e.clientX - box.left - box.width / 2, e.clientY - box.top - box.height / 2) });
  }

  #uniForm() {
    const to = /** @type {PickerFor} */ (this.to);
    const spec = /** @type {import('../lib/led-parts.js').Catalogue} */ (this.cat).universal ?? {};
    const u = this.uni.universal ?? {};
    const strip = u.kind === 'strip';
    const leds = this.lit ?? this.uni.leds ?? 1;
    const max = to.port.max_leds;
    // The light counts from the port on, so what is there already takes some of it.
    const room = Math.min(max, to.port.count?.max ?? 0) - to.before;
    const [shortest, longest] = spec.length_mm ?? [20, 5000];
    const pic = partArt(universalLook(u, leds, spec), { max: [strip ? 360 : 156, 156], turn: this.uni.turn, mirror: this.uni.mirror });
    return html`<div class="pp-uni">
      ${strip ? html`<div class="pp-uni-pic">${pic}</div>`
    : html`<div class="pp-uni-pic aim" @click=${(/** @type {MouseEvent} */ e) => { if (!this.uni.turn && !this.uni.mirror) this.#startAt(e); }}>${pic}</div>`}
      <cd-form>
        <cd-segmented small layout="row" label=${t('part')} .value=${strip ? 'strip' : 'fan'} .options=${[{ value: 'fan', label: t('aFan') }, { value: 'strip', label: t('aStrip') }]}
          @change=${(/** @type {any} */ e) => this.#uniKind(e.target.value)}></cd-segmented>
        ${strip ? html`<cd-number layout="row" label=${t('length')} unit="mm" min=${shortest} max=${longest} step="10" .value=${u.length_mm ?? usualLength(leds)}
            @input=${(/** @type {any} */ e) => this.#is({ length_mm: e.target.value })}></cd-number>`
    : html`<cd-segmented small layout="row" label=${t('size')} .value=${String(u.size_mm)} .options=${(spec.sizes_mm ?? [120]).map((/** @type {number} */ v) => ({ value: String(v), label: String(v), title: t('sizeMm', { a: v }) }))}
            @change=${(/** @type {any} */ e) => this.#is({ size_mm: Number(e.target.value) })}></cd-segmented>`}
      </cd-form>
      <div class="pp-leds" data-part="count">
        <span class="pp-label" aria-hidden="true">${t('ledNumber')}</span>
        ${this.lit == null ? html`<cd-number class="lp-count" hide-label label=${t('ledNumber')} min="1" max=${max} .value=${leds}
              @input=${(/** @type {any} */ e) => this.#uni({ leds: e.target.value ?? 1 })}></cd-number>
            ${to.port.count?.can && room >= 1 ? html`<cd-button small icon="identify" label=${t('findOut')} @click=${() => this.#startCount()}></cd-button>` : nothing}`
    : html`<cd-number class="lp-count" hide-label label=${t('ledsLit')} min="1" max=${room} .value=${this.lit}
              @input=${(/** @type {any} */ e) => this.#light(e.target.value ?? 1)}></cd-number>
            <cd-button small label=${t('allLit')} ?disabled=${!!this.litError} @click=${() => { this.#endCount(true); this.#toNumber(); }}></cd-button>
            <cd-button small ghost label=${t('cancel')} @click=${() => { this.#endCount(); this.#toNumber(); }}></cd-button>`}
      </div>
      <p class=${`pp-lit${this.litError ? ' warn' : ''}`} role="status">${this.lit == null ? nothing
    : this.litError ? t('cantLight', { why: this.litError })
      : this.out ? html`${t('litOut')} <cd-button small ghost label=${t('lightAgain')} @click=${() => { this.out = false; this.#counter?.again(); }}></cd-button>`
        : t(strip ? 'litStrip' : 'litFan', { n: this.lit })}</p>
      ${strip ? nothing : html`
        <div class="pp-shapes" role="radiogroup" aria-label=${t('shape')} @keydown=${(/** @type {KeyboardEvent} */ e) => this.#shapeKey(e)}>${(spec.shapes ?? ['frame']).map((/** @type {string} */ id) => html`<button type="button" role="radio"
          class="pp-shape" data-shape=${id} aria-checked=${String(u.shape === id)} tabindex=${u.shape === id ? 0 : -1} @click=${() => this.#is({ shape: id })}>
          ${partArt(universalLook({ ...u, size_mm: 120, shape: id }, SHAPE_LEDS, spec), { max: [44, 44] })}<span>${t(/** @type {any} */ (id))}</span></button>`)}</div>`}
      <cd-form>
        ${strip ? nothing : html`<cd-number layout="row" label=${t('start')} unit="°" min="0" max="359" step="5" help=${t('startHelp')} .value=${u.start_deg ?? 0}
            @input=${(/** @type {any} */ e) => this.#is({ start_deg: Math.round(e.target.value ?? 0) })}></cd-number>
          <cd-segmented small layout="row" label=${t('direction')} .value=${u.clockwise === false ? 'ccw' : 'cw'} .options=${[{ value: 'cw', label: t('clockwise') }, { value: 'ccw', label: t('anticlockwise') }]}
            @change=${(/** @type {any} */ e) => this.#is({ clockwise: e.target.value === 'cw' })}></cd-segmented>`}
        <cd-input layout="row" label=${t('name')} placeholder=${t('optional')} maxlength=${spec.max_name ?? 60} .value=${u.name ?? ''}
          @input=${(/** @type {any} */ e) => this.#is({ name: e.target.value.trim() || undefined })}></cd-input>
      </cd-form></div>`;
  }

  /** The arrow keys choose a shape, as in any group of radio buttons. @param {KeyboardEvent} e */
  #shapeKey(e) {
    const by = /** @type {Record<string, number>} */ ({ ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 })[e.key];
    if (!by) return;
    e.preventDefault();
    const all = /** @type {HTMLElement[]} */ ([.../** @type {HTMLElement} */ (e.currentTarget).children]);
    const at = all.findIndex((b) => b.getAttribute('aria-checked') === 'true');
    const next = all[(at + by + all.length) % all.length];
    next.click();
    next.focus();
  }
}
customElements.define('cd-part-picker', CdPartPicker);

/** A port's bar: what is on it, and what more would be. @param {number} used @param {number} more @param {number} max */
export function bar(used, more, max) {
  const w = (/** @type {number} */ v) => Math.min(100, (100 * v) / Math.max(1, max));
  return html`<svg class="lp-bar" viewBox="0 0 100 4" preserveAspectRatio="none" aria-hidden="true"><rect class="t" width="100" height="4"></rect><rect class="m" width=${w(used + more)} height="4"></rect><rect class="u" width=${w(used)} height="4"></rect></svg>`;
}
