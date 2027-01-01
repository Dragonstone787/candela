// @ts-check
// <cd-gauge>: a reading on a 240° arc, with ticks where it warns and where it
// reaches its limit.

import { html, nothing, svg } from '../base/lit.js';
import { CdReading, tileText, fmtNumber, tileHead } from './tile.js';
import { messages } from '../lib/i18n.js';
import { unitText } from '../lib/format.js';

/** The arc: 240°, from the lower left, over the top, to the lower right. */
const CX = 60, CY = 58, R = 46, FROM = 150, SWEEP = 240;
/** @param {number} deg @param {number} r */
const at = (deg, r) => [CX + r * Math.cos((deg * Math.PI) / 180), CY + r * Math.sin((deg * Math.PI) / 180)];
const [AX, AY] = at(FROM, R), [BX, BY] = at(FROM + SWEEP, R);
const ARC = `M${AX.toFixed(2)} ${AY.toFixed(2)}A${R} ${R} 0 1 1 ${BX.toFixed(2)} ${BY.toFixed(2)}`;

/** The gauge's words, in one place for translating. */
const t = messages('shell.kit.gauge', {
  warnAt: 'warns at {v}',
  limitAt: 'limit {v}',
});

/**
 * A reading on an arc from `min` to `max`, the value in the middle. `warn` and
 * `limit` put a tick on the arc where the warning and the limit are, and colour
 * the arc and the number from there. The rest is CdReading's (tile.js).
 *
 * Screen readers get a meter with the value, the unit and the thresholds when
 * they come to it; nothing is read out when the value changes. It is a size
 * container: in a dashboard card it fills it, elsewhere it is `rows` rows high.
 */
export class CdGauge extends CdReading {
  static properties = {
    min: { type: Number },
    max: { type: Number },
  };

  constructor() {
    super();
    this.min = 0;
    this.max = 100;
  }

  connectedCallback() {
    super.connectedCallback();
    this.dataset.part = 'gauge';
  }

  /** Where `v` is on the arc, from 0 to 1. @param {number} v */
  #share(v) {
    const span = this.max - this.min;
    return span > 0 ? Math.min(1, Math.max(0, (v - this.min) / span)) : 0;
  }

  /** @param {number | null} v @param {string} cls */
  #tick(v, cls) {
    if (typeof v !== 'number' || !Number.isFinite(v)) return nothing;
    const deg = FROM + SWEEP * this.#share(v);
    const [x1, y1] = at(deg, R + 6), [x2, y2] = at(deg, R + 12);
    return svg`<line class=${`kit-gauge-tick ${cls}`} x1=${x1.toFixed(2)} y1=${y1.toFixed(2)} x2=${x2.toFixed(2)} y2=${y2.toFixed(2)}></line>`;
  }

  #valueText() {
    const fmt = (/** @type {number} */ v) => `${fmtNumber(v, { digits: this.digits, unit: this.unit, kind: this.kind })}${this.unit ? ` ${unitText(this.unit)}` : ''}`;
    const parts = [this.spoken()];
    if (typeof this.warn === 'number' && Number.isFinite(this.warn)) parts.push(t('warnAt', { v: fmt(this.warn) }));
    if (typeof this.limit === 'number' && Number.isFinite(this.limit)) parts.push(t('limitAt', { v: fmt(this.limit) }));
    return parts.join(', ');
  }

  render() {
    const tone = this.state;
    const v = typeof this.value === 'number' && Number.isFinite(this.value) ? this.value : null;
    const fill = v === null || this.loading ? 0 : this.#share(v);
    const sub = this.subLine();
    return html`${tileHead({ label: this.label, icon: this.icon, href: this.href, tone })}
      <div class="kit-gauge-dial" role="meter" aria-label=${this.label || nothing}
        aria-valuemin=${this.min} aria-valuemax=${this.max} aria-valuenow=${v ?? nothing} aria-valuetext=${this.#valueText()}>
        <svg viewBox="0 0 120 104" aria-hidden="true">
          <path class="kit-gauge-track" d=${ARC}></path>
          ${fill > 0.002 ? svg`<path class="kit-gauge-value" d=${ARC} pathLength="1000" stroke-dasharray=${`${(fill * 1000).toFixed(1)} 1000`}></path>` : nothing}
          ${this.#tick(this.warn, 'warn')}${this.#tick(this.limit, 'bad')}
        </svg>
        <p class="kit-gauge-read" aria-hidden="true">${this.loading
          ? html`<span class="kit-skeleton kit-gauge-num"></span>`
          : html`<span class="kit-gauge-num" data-part="stat-value">${this.shown}</span>${this.unit
            ? html`<span class="kit-gauge-unit" data-part="stat-unit">${unitText(this.unit)}</span>` : nothing}`}</p>
      </div>
      ${sub ? html`<p class="kit-gauge-sub">${sub}</p>` : nothing}
      ${this.loading ? html`<span class="vh">${tileText('loading')}</span>` : nothing}`;
  }
}
customElements.define('cd-gauge', CdGauge);
