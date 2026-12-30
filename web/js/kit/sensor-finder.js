// @ts-check
// <cd-sensor-finder>: finds which of Power Detector+'s eight board words is
// which sensor chip on the board, by warming one spot at a time. Opened from
// <cd-gpu-map> on a board Candela knows (the ROG Astral RTX 5090).
//
// The owner picks a spot (from the list, or its ring on the map: `choose`),
// records the words as they are, warms that spot gently, and Candela shows the
// word that rose most, large, with the others ranked small below and the
// seconds since the start; the owner places it there. The placing is saved per card model
// (`save`, the service's config) and can be copied as text to share. Candela
// only reads the card: nothing is written to it.

import { CdElement } from '../base/element.js';
import { html, nothing } from '../base/lit.js';
import { copyText } from '../ui.js';
import { confirmDialog } from './dialog.js';
import { CLEAR_RISE, allPlaced, placeWord, placingText, risesOf, verdictOf, wordAt } from '../lib/board-sensors.js';
import './button.js';
import './select.js';
import { fmtFixed } from '../lib/format.js';
import { messages } from '../lib/i18n.js';

/** The finder's words, in one place for translating. */
const t = messages('shell.kit.sensor-finder', {
  heading: 'Find which sensor is which',
  close: 'Close the sensor finder',
  intro: 'Warm one spot at a time and see which word rises. Candela only reads the card: nothing is written to it.',
  spot: 'Spot to warm',
  spotOption: '{name}: {place}',
  // {w}: the number of a word of Power Detector+ ("w3").
  spotOptionPlaced: '{name}: {place} (w{w} placed)',
  idle: 'Leave the card idle for a few minutes: no game, the fans steady.',
  record: 'Record the starting values.',
  warm: 'Then warm only {name} ({place}; ringed on the map) with a hair dryer on its low setting, from 20–30 cm away, for about 20 seconds. Never use a heat gun, and never touch the board.',
  orRing: 'Or choose a ring on the board.',
  has: 'w{w} placed here',
  loadHead: 'No hair dryer?',
  load: 'Instead of the dryer, load the GPU for about 30 seconds (a game or the stability test): the VRM words rise first. That tells the VRM pairs from the others, but not which spot of a pair is which.',
  start: 'Record starting values',
  watching: 'Warm {name} ({place}) now. The board’s values update every 5 seconds.',
  rises: 'Rise since the start',
  others: 'The other words’ rise',
  since: 'Recorded {s} s ago.',
  none: 'No word has risen by {rise} °C yet. Keep warming for a few more seconds.',
  top: 'w{w} rose most: {rise} °C.',
  // After top, when another word rose too.
  topNext: 'w{w} rose most: {rise} °C. Next, w{next}: {nextRise} °C.',
  close2: 'w{a} and w{b} rose about the same. Warm a smaller area, or let the board cool and start again.',
  place: 'Place w{w} at {spot}',
  placeInstead: 'Place w{w} at {spot} (instead of w{was})',
  saving: 'Saving…',
  again: 'Start again',
  other: 'Choose another spot',
  placed: 'w{w} placed at {spot}. Let the board cool for a few minutes before the next spot.',
  done: 'All eight placed: the map now shows them where you found them.',
  count: '{n} of 8 placed by you',
  copy: 'Copy as text',
  copied: 'Copied',
  notCopied: 'Couldn’t copy: the browser refused',
  forget: 'Forget my placing',
  forgetHeading: 'Forget your placing?',
  forgetText: 'The map goes back to the order Candela assumes. Nothing on the card changes.',
  failed: 'Not saved: {msg}',
});

/** A rise with its sign, to a tenth: "+6.2". @param {number} r */
function fmtRise(r) {
  return `${r > 0 ? '+' : r < 0 ? '−' : '±'}${fmtFixed(Math.abs(r))}`;
}

/** @param {number} c */
const fmtC = (c) => fmtFixed(c);

let ids = 0;

export class CdSensorFinder extends CdElement {
  static properties = {
    map: { attribute: false },
    save: { attribute: false },
    card: {},
    step: { state: true },
    spot: { state: true },
    start: { state: true },
    note: { state: true },
    error: { state: true },
    copied: { state: true },
    busy: { state: true },
    now: { state: true },
  };

  constructor() {
    super();
    /** @type {import('../lib/gpu-live.js').GpuMap | null} */
    this.map = null;
    /** Saves the placing; resolves once the service has it. @type {((placed: Record<string, string>) => Promise<unknown>) | null} */
    this.save = null;
    this.card = '';
    /** `pick` a spot, or `watch` the words rise. */
    this.step = 'pick';
    /** The spot to warm. @type {string} */
    this.spot = '';
    /** The words when the owner recorded them, °C by word. @type {Record<number, number> | null} */
    this.start = null;
    /** What just happened, said once. */
    this.note = '';
    this.error = '';
    /** @type {'' | 'yes' | 'no'} */
    this.copied = '';
    this.busy = false;
    /** When the starting values were recorded, and the clock that counts since (ms). */
    this.since = 0;
    this.now = 0;
    /** @type {ReturnType<typeof setInterval> | undefined} */
    this.tick = undefined;
    this.headId = `finder${++ids}`;
  }

  connectedCallback() {
    super.connectedCallback();
    this.dataset.part = 'sensor-finder';
  }

  get #layout() {
    return this.map?.boardLayout ?? null;
  }

  get #placed() {
    return this.map?.placed ?? {};
  }

  get #sensors() {
    return this.map?.sensors ?? [];
  }

  /** @param {Map<string, unknown>} changed */
  willUpdate(changed) {
    const spots = this.#layout?.spots ?? [];
    if (!this.spot || !spots.some((s) => s.name === this.spot)) {
      // The first spot without a word, else the first.
      this.spot = (spots.find((s) => wordAt(this.#placed, s.name) === null) ?? spots[0])?.name ?? '';
    }
    super.willUpdate(changed);
  }

  /** @param {Map<string, unknown>} changed */
  updated(changed) {
    if (changed.has('spot')) this.dispatchEvent(new CustomEvent('spot', { detail: this.spot || null }));
    // While watching, a clock of the seconds since the start: the dryer wants about 20.
    const watching = this.step === 'watch' && !!this.start;
    if (watching && this.tick === undefined) this.tick = setInterval(() => { this.now = Date.now(); }, 1000);
    if (!watching && this.tick !== undefined) { clearInterval(this.tick); this.tick = undefined; }
  }

  disconnectedCallback() {
    super.disconnectedCallback();
    clearInterval(this.tick);
    this.dispatchEvent(new CustomEvent('spot', { detail: null }));
  }

  #record() {
    /** @type {Record<number, number>} */
    const start = {};
    for (const x of this.#sensors) start[x.word] = x.c;
    this.start = start;
    this.since = Date.now();
    this.now = this.since;
    this.step = 'watch';
    this.note = '';
    this.error = '';
  }

  /** Places `word` at the spot being warmed and saves the placing. @param {number} word */
  async #place(word) {
    if (!this.save) return;
    const spot = this.spot;
    const next = placeWord(this.#placed, word, spot);
    this.busy = true;
    this.error = '';
    try {
      await this.save(next);
      this.step = 'pick';
      this.start = null;
      this.note = allPlaced(next) ? t('done') : t('placed', { w: word, spot });
      // On to the next spot without a word.
      const free = this.#layout?.spots.find((s) => s.name !== spot && wordAt(next, s.name) === null);
      if (free) this.spot = free.name;
    } catch (e) {
      this.error = t('failed', { msg: /** @type {Error} */ (e)?.message ?? String(e) });
    } finally {
      this.busy = false;
    }
  }

  async #copy() {
    const layout = this.#layout;
    if (!layout) return;
    const ok = await copyText(placingText({ card: this.card || layout.name, model: this.map?.model ?? null, layout, sensors: this.#sensors, placed: this.#placed }));
    this.copied = ok ? 'yes' : 'no';
    setTimeout(() => { this.copied = ''; }, 2500);
  }

  async #forget() {
    if (!this.save) return;
    if (!(await confirmDialog({ heading: t('forgetHeading'), message: t('forgetText'), confirm: t('forget'), danger: true }))) return;
    this.busy = true;
    this.error = '';
    try {
      await this.save({});
      this.note = '';
      this.step = 'pick';
      this.start = null;
    } catch (e) {
      this.error = t('failed', { msg: /** @type {Error} */ (e)?.message ?? String(e) });
    } finally {
      this.busy = false;
    }
  }

  /**
   * Makes `name` the spot to warm (a ring clicked on the board); while
   * watching another spot, back to its steps.
   * @param {string} name
   */
  choose(name) {
    if (name === this.spot) return;
    this.spot = name;
    this.step = 'pick';
    this.start = null;
    this.note = '';
  }

  /** The spot being warmed, named large with its place. */
  #target() {
    const s = this.#layout?.spots.find((x) => x.name === this.spot);
    if (!s) return nothing;
    const w = wordAt(this.#placed, s.name);
    return html`<p class="kit-finder-target" data-role="finder-target">
      <span class="kit-finder-su">${s.name}</span>
      <span class="kit-finder-place">${s.place}${w === null ? '' : html` · <span class="kit-finder-had">${t('has', { w })}</span>`}</span>
    </p>`;
  }

  #pick() {
    const layout = /** @type {import('../lib/gpu-live.js').BoardLayout} */ (this.#layout);
    const s = layout.spots.find((x) => x.name === this.spot);
    return html`<p class="kit-finder-intro">${t('intro')}</p>
      <div class="kit-finder-choose">
        <cd-select small label=${t('spot')} data-role="finder-spot" .value=${this.spot}
          .options=${layout.spots.map((x) => ({ value: x.name, label: wordAt(this.#placed, x.name) === null ? t('spotOption', { name: x.name, place: x.place })
            : t('spotOptionPlaced', { name: x.name, place: x.place, w: wordAt(this.#placed, x.name) }) }))}
          @change=${(/** @type {Event} */ e) => { e.stopPropagation(); this.spot = /** @type {any} */ (e.currentTarget).value; this.note = ''; }}></cd-select>
        <p class="kit-finder-hint">${t('orRing')}</p>
      </div>
      <ol class="kit-finder-steps">
        <li>${t('idle')}</li>
        <li>${t('record')}</li>
        <li>${s ? t('warm', { place: s.place, name: s.name }) : nothing}</li>
      </ol>
      <div class="kit-finder-act">
        <cd-button primary small icon="target" label=${t('start')} data-role="finder-start" ?disabled=${!this.#sensors.length} @click=${() => this.#record()}></cd-button>
      </div>
      <details class="kit-finder-alt"><summary>${t('loadHead')}</summary><p class="help">${t('load')}</p></details>`;
  }

  #watch() {
    const layout = /** @type {import('../lib/gpu-live.js').BoardLayout} */ (this.#layout);
    const s = layout.spots.find((x) => x.name === this.spot);
    const rises = risesOf(this.start ?? {}, this.#sensors);
    const v = verdictOf(rises);
    const risen = !!v.top && v.top.rise >= CLEAR_RISE;
    const scale = Math.max(3, v.top?.rise ?? 0);
    const lead = /** @type {any} */ (v.top);
    const said = !risen ? t('none', { rise: CLEAR_RISE })
      : v.close && v.next ? t('close2', { a: lead.word, b: v.next.word })
        : v.next && v.next.rise > 0 ? t('topNext', { w: lead.word, rise: fmtRise(lead.rise), next: v.next.word, nextRise: fmtRise(v.next.rise) })
          : t('top', { w: lead.word, rise: fmtRise(lead.rise) });
    const was = wordAt(this.#placed, this.spot);
    const top = risen ? v.top : null;
    const rest = top ? rises.slice(1) : rises;
    const secs = this.since ? Math.max(0, Math.round((this.now - this.since) / 1000)) : 0;
    return html`${this.#target()}
      <p class="kit-finder-intro">${s ? t('watching', { place: s.place, name: s.name }) : nothing} <span class="kit-finder-time" data-role="finder-time">${t('since', { s: secs })}</span></p>
      ${top ? html`<div class="kit-finder-lead" data-role="finder-lead" data-word=${top.word} data-state=${v.close ? 'close' : 'clear'}>
        <span class="kit-finder-lead-w">w${top.word}</span>
        <span class="kit-finder-lead-d">${fmtRise(top.rise)} °C</span>
        <span class="kit-finder-lead-n">${top.name} · ${fmtC(top.from)} → ${fmtC(top.now)} °C</span>
      </div>` : nothing}
      <p class="kit-finder-verdict" role="status" data-role="finder-verdict" data-state=${v.clear ? 'clear' : v.close ? 'close' : 'none'}>${said}</p>
      <div class="kit-finder-act">
        <cd-button primary small icon="check" data-role="finder-place" busy-label=${t('saving')} ?busy=${this.busy}
          label=${v.top && was !== null && was !== v.top.word ? t('placeInstead', { w: v.top.word, spot: this.spot, was }) : t('place', { w: v.top ? v.top.word : 0, spot: this.spot })}
          ?disabled=${!risen} @click=${() => v.top && this.#place(v.top.word)}></cd-button>
        <cd-button small icon="refresh" label=${t('again')} data-role="finder-again" @click=${() => this.#record()}></cd-button>
        <cd-button small ghost label=${t('other')} data-role="finder-other" @click=${() => { this.step = 'pick'; this.start = null; }}></cd-button>
      </div>
      <ol class="kit-finder-rises" aria-label=${top ? t('others') : t('rises')} data-role="finder-rises">
        ${rest.map((r) => html`<li data-word=${r.word} title=${`${r.name}: ${fmtC(r.from)} → ${fmtC(r.now)} °C`}>
          <span class="kit-finder-w">w${r.word}</span>
          <span class="kit-finder-d">${fmtRise(r.rise)} °C</span>
          <span class="kit-finder-bar" aria-hidden="true"><i .style=${`--v: ${Math.max(0, Math.min(1, r.rise / scale))}`}></i></span>
        </li>`)}
      </ol>`;
  }

  render() {
    if (!this.#layout) return nothing;
    const n = Object.keys(this.#placed).length;
    return html`<section class="kit-finder" aria-labelledby=${this.headId} data-step=${this.step}>
      <div class="kit-finder-head">
        <h4 id=${this.headId}>${t('heading')}</h4>
        <cd-button small ghost icon-only icon="x" label=${t('close')} data-role="finder-close" @click=${() => this.dispatchEvent(new CustomEvent('close'))}></cd-button>
      </div>
      ${this.note ? html`<p class="kit-finder-note" role="status" data-role="finder-note">${this.note}</p>` : nothing}
      ${this.step === 'watch' && this.start ? this.#watch() : this.#pick()}
      ${this.error ? html`<p class="kit-finder-error" role="alert">${this.error}</p>` : nothing}
      <div class="kit-finder-foot">
        <span class="kit-finder-count" data-role="finder-count">${t('count', { n })}</span>
        <span class="kit-finder-copied" role="status">${this.copied === 'yes' ? t('copied') : this.copied === 'no' ? t('notCopied') : ''}</span>
        <cd-button small ghost icon="copy" label=${t('copy')} data-role="finder-copy" @click=${() => this.#copy()}></cd-button>
        <cd-button small ghost icon="trash" label=${t('forget')} data-role="finder-forget" ?disabled=${!n || this.busy} @click=${() => this.#forget()}></cd-button>
      </div>
    </section>`;
  }
}
customElements.define('cd-sensor-finder', CdSensorFinder);
