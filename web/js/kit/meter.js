// @ts-check
// <cd-meter>: how much of something is used: memory, graphics memory, a disk.

import { html, nothing } from '../base/lit.js';
import { CdReading, fmtNumber, tileHead, tileText } from './tile.js';

/**
 * `value` used of `total` (in `unit`): "21.4 of 64 GB", the share in per cent,
 * and a bar. `warn` and `limit` (in the same unit) colour it from there. The
 * rest is CdReading's (tile.js). Screen readers get a meter with the amount and
 * the share when they come to it.
 *
 * One dashboard row high unless `rows` or `fill` says otherwise (tile.js);
 * wider cards only make the bar longer.
 */
export class CdMeter extends CdReading {
  static properties = {
    total: { type: Number },
  };

  constructor() {
    super();
    /** @type {number | null} */
    this.total = null;
  }

  connectedCallback() {
    super.connectedCallback();
    this.dataset.part = 'meter';
  }

  get #share() {
    const v = this.value, t = this.total;
    return typeof v === 'number' && Number.isFinite(v) && typeof t === 'number' && t > 0 ? Math.min(1, Math.max(0, v / t)) : null;
  }

  render() {
    const tone = this.state;
    const share = this.#share;
    const pct = share === null ? tileText('noValue') : `${Math.round(share * 100)} %`;
    // A round total reads best without decimals: "1.96 of 2 TB".
    const t = this.total;
    const total = fmtNumber(t, { digits: typeof t === 'number' && Number.isInteger(t) ? 0 : this.digits, unit: this.unit, kind: this.kind });
    const used = this.text || tileText('of', { used: this.shown, total: `${total}${this.unit ? ` ${this.unit}` : ''}` });
    const sub = this.subLine();
    const v = typeof this.value === 'number' && Number.isFinite(this.value) ? this.value : null;
    return html`${tileHead({ label: this.label, icon: this.icon, href: this.href, tone })}
      <div class="kit-meter-body" role="meter" aria-label=${this.label || nothing} aria-valuemin="0"
        aria-valuemax=${this.total ?? nothing} aria-valuenow=${v ?? nothing}
        aria-valuetext=${this.loading ? tileText('loading') : `${used}, ${pct}${tone ? `, ${tone === 'bad' ? tileText('bad') : tileText('warn')}` : ''}`}>
        <p class="kit-meter-line" aria-hidden="true">${this.loading
          ? html`<span class="kit-skeleton"></span>`
          : html`<span class="kit-meter-used">${used}</span><span class="kit-meter-pct" data-part="stat-value">${pct}</span>`}</p>
        <div class="kit-meter-bar" aria-hidden="true"><i class="kit-meter-fill" .style=${`--v: ${share ?? 0}`}></i></div>
      </div>
      ${sub ? html`<p class="kit-meter-sub">${sub}</p>` : nothing}`;
  }
}
customElements.define('cd-meter', CdMeter);
