// @ts-check
// <cd-pins>: the current on each pin of a 12V-2x6 (12VHPWR) connector, from a
// meter between the card and its cable (Thermal Grizzly's WireView Pro II):
// a pin that carries too much is the first sign of a connector about to melt.

import { html, nothing } from '../base/lit.js';
import { CdReading, tileText, fmtNumber, tileHead, toneOf } from './tile.js';
import { messages } from '../lib/i18n.js';

/** The pins' words, in one place for translating. */
const t = messages('shell.kit.pins', {
  label: '12V-2x6',
  pin: 'Pin {n}',
  watts: '{watts} W',
  total: '{amps} A · ±{spread} A between pins',
  group: '{label}, warns from {amps} A',
});

/** The current a 12V-2x6 pin is rated for, and where Candela warns. */
const RATED = 9.5;

/**
 * The current of each pin (`pins`, A, six for a 12V-2x6), side by side as bars
 * up to `max` A (11), with a line at `warn` (9.5 A, the pins' rating): a pin
 * from there is in the warning's colour, from `limit` in trouble's. The head
 * gives the total current and power (`volts` × amperes); the line under it the
 * spread between the pins.
 *
 * Each pin is a meter for screen readers, read when they come to it. The rest
 * (name, states, height) is CdReading's (tile.js).
 */
export class CdPins extends CdReading {
  static properties = {
    pins: { attribute: false },
    volts: { type: Number },
    max: { type: Number },
  };

  constructor() {
    super();
    /** @type {(number | null)[]} */
    this.pins = [];
    /** @type {number | null} */
    this.volts = null;
    this.max = 11;
    this.label = t('label');
    this.icon = 's-current';
    this.kind = 'power';
    this.unit = 'A';
    this.warn = RATED;
  }

  connectedCallback() {
    super.connectedCallback();
    this.dataset.part = 'pins';
  }

  /** The highest pin's tone. */
  get state() {
    if (this.loading || this.stale) return '';
    const hottest = Math.max(-Infinity, ...this.pins.map((a) => (typeof a === 'number' && Number.isFinite(a) ? a : -Infinity)));
    return toneOf(this.tone, Number.isFinite(hottest) ? hottest : null, this.warn, this.limit);
  }

  render() {
    const tone = this.state;
    const amps = this.pins.map((a) => (typeof a === 'number' && Number.isFinite(a) ? a : null));
    const known = /** @type {number[]} */ (amps.filter((a) => a !== null));
    const total = known.reduce((s, a) => s + a, 0);
    const watts = typeof this.volts === 'number' && Number.isFinite(this.volts) && known.length ? total * this.volts : null;
    const end = watts === null ? '' : t('watts', { watts: fmtNumber(watts, { digits: 0 }) });
    const max = this.max > 0 ? this.max : 11;
    const at = (/** @type {number} */ a) => Math.min(1, Math.max(0, a / max));
    const warn = typeof this.warn === 'number' && Number.isFinite(this.warn) ? this.warn : null;
    const spread = known.length > 1 ? (Math.max(...known) - Math.min(...known)) / 2 : 0;
    const sub = this.stale ? this.subLine() : this.sub || (known.length ? t('total', { amps: fmtNumber(total, { digits: 1 }), spread: fmtNumber(spread, { digits: 2 }) }) : '');
    const name = warn === null ? this.label : t('group', { label: this.label, amps: fmtNumber(warn, { digits: 1 }) });
    return html`${tileHead({ label: this.label, icon: this.icon, href: this.href, end, tone })}
      <div class="kit-pins" role="group" aria-label=${name}>
        ${warn !== null && !this.loading ? html`<i class="kit-pins-warn" aria-hidden="true" .style=${`--v: ${at(warn)}`}></i>` : nothing}
        ${this.loading ? html`<span class="kit-skeleton kit-pins-skeleton"></span><span class="vh">${tileText('loading')}</span>` : amps.map((a, i) => {
          const pinTone = this.stale ? '' : toneOf('', a, this.warn, this.limit);
          const text = a === null ? tileText('noValue') : `${fmtNumber(a, { digits: 1 })} A`;
          const words = pinTone === 'bad' ? tileText('bad') : pinTone === 'warn' ? tileText('warn') : '';
          return html`<div class="kit-pin" role="meter" aria-label=${t('pin', { n: i + 1 })} aria-valuemin="0" aria-valuemax=${max}
            aria-valuenow=${a ?? nothing} aria-valuetext=${`${text}${words ? `, ${words}` : ''}`} data-tone=${pinTone || nothing}>
            <span class="kit-pin-bar" aria-hidden="true"><i .style=${`--v: ${a === null ? 0 : at(a)}`}></i></span>
            <span class="kit-pin-amps" aria-hidden="true">${a === null ? tileText('noValue') : fmtNumber(a, { digits: 1 })}</span>
            <span class="kit-pin-n" aria-hidden="true">${i + 1}</span>
          </div>`;
        })}
      </div>
      ${sub ? html`<p class="kit-pins-sub">${sub}</p>` : nothing}`;
  }
}
customElements.define('cd-pins', CdPins);
