// @ts-check
// <cd-progress>: how far something is: a download, an install, an update. A bar
// that fills; without a value, a bar that moves, for "working, not known how far".
//
//   <cd-progress label="Download" .value=${0.42} detail="12 of 29 MB"></cd-progress>
//
// API
// - `value`: from 0 to `max` (1 by default); null while it isn't known.
// - `label`: what it is, above the bar with the percentage at its end
//   (`hide-label`: only screen readers hear it).
// - `detail`: a line under the bar ("12 of 29 MB", "About a minute left").
// - `tone`: "ok" (done), "warn" or "bad" (failed): the colour of the bar.
//
// Screen readers hear a progress bar with its name and "42 %". It carries
// data-part="progress".

import { CdElement } from '../base/element.js';
import { html, nothing } from '../base/lit.js';
import { uid } from '../lib/util.js';
import { messages } from '../lib/i18n.js';

/** The words it says, in one place for translations. */
const t = messages('shell.kit.progress', {
  percent: '{p} %',
  unknown: 'Working…',
});

export class CdProgress extends CdElement {
  static properties = {
    value: { type: Number },
    max: { type: Number },
    label: {},
    hideLabel: { type: Boolean, attribute: 'hide-label' },
    detail: {},
    tone: { reflect: true },
  };

  #id = uid('progress');

  constructor() {
    super();
    /** @type {number | null} */
    this.value = null;
    this.max = 1;
    this.label = '';
    this.hideLabel = false;
    this.detail = '';
    /** @type {'' | 'ok' | 'warn' | 'bad'} */
    this.tone = '';
  }

  /** How far, from 0 to 1, or null when it isn't known. */
  get fraction() {
    const v = this.value;
    if (typeof v !== 'number' || !Number.isFinite(v) || !(this.max > 0)) return null;
    return Math.min(1, Math.max(0, v / this.max));
  }

  render() {
    const f = this.fraction;
    const pct = f == null ? null : Math.round(f * 100);
    const said = pct == null ? t('unknown') : t('percent', { p: pct });
    const head = !this.hideLabel && this.label;
    return html`${head ? html`<div class="kit-progress-head"><span id=${`${this.#id}-label`}>${this.label}</span><span class="kit-progress-pct" aria-hidden="true">${pct == null ? '' : said}</span></div>` : nothing}<div
        class=${f == null ? 'kit-progress-track kit-progress-unknown' : 'kit-progress-track'} role="progressbar" data-part="progress"
        aria-labelledby=${head ? `${this.#id}-label` : nothing} aria-label=${head ? nothing : this.label || nothing}
        aria-valuemin="0" aria-valuemax="100" aria-valuenow=${pct ?? nothing} aria-valuetext=${said}
        aria-describedby=${this.detail ? `${this.#id}-detail` : nothing}><div class="kit-progress-bar" .style=${`--progress: ${f ?? 0}`}></div></div>${this.detail
      ? html`<p class="kit-progress-detail" id=${`${this.#id}-detail`}>${this.detail}</p>` : nothing}`;
  }
}
customElements.define('cd-progress', CdProgress);
