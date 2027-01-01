// @ts-check
// <cd-stat>: one reading as a big number, the dashboard's most common card.

import { html, nothing } from '../base/lit.js';
import { CdReading, tileHead, tileText } from './tile.js';
import './sparkline.js';
import { unitText } from '../lib/format.js';

/**
 * A reading's name, its value big with the unit beside it, a line under it, and
 * a line of its recent values (`trend`, a Trend or a Series) when the card is
 * tall enough. The number grows with the card, from 28 to 56 px. See CdReading
 * (tile.js) for the value, the tone and the states; `end` is a note at the end
 * of the head, `span` how much of a Series the line shows (ms).
 *
 * It is a size container: placed in a dashboard card it fills it; elsewhere it
 * is as high as `rows` dashboard rows (2 by default).
 */
export class CdStat extends CdReading {
  static properties = {
    end: {},
    trend: { attribute: false },
    span: { type: Number },
  };

  constructor() {
    super();
    this.end = '';
    /** @type {import('./sparkline.js').TrendLike | import('../lib/series.js').Series | null} */
    this.trend = null;
    this.span = 0;
  }

  connectedCallback() {
    super.connectedCallback();
    this.dataset.part = 'stat';
  }

  updated() {
    // A Trend changes in place: the line looks at it again with every update.
    /** @type {import('./sparkline.js').CdSparkline | null} */ (this.querySelector('cd-sparkline'))?.refresh();
  }

  render() {
    const tone = this.state;
    const sub = this.subLine();
    return html`${tileHead({ label: this.label, icon: this.icon, href: this.href, end: this.end, tone })}
      <p class="kit-stat-value" data-part="stat-value">${this.loading
        ? html`<span class="kit-skeleton kit-stat-num"><span class="vh">${tileText('loading')}</span></span>`
        : html`${this.stale ? html`<span class="vh">${tileText('stale')}: </span>` : nothing}<span class="kit-stat-num">${this.shown}</span>${this.unit
          ? html`<span class="kit-stat-unit" data-part="stat-unit">${unitText(this.unit)}</span>` : nothing}`}</p>
      ${sub ? html`<p class="kit-stat-sub">${sub}</p>` : nothing}
      ${this.trend ? html`<cd-sparkline class="kit-stat-spark" area .data=${this.trend} .span=${this.span} kind=${this.kind || nothing}
        tone=${tone || nothing}></cd-sparkline>` : nothing}`;
  }
}
customElements.define('cd-stat', CdStat);
