// @ts-check
// <cd-contrast-report>: whether everyone can read a theme (docs/design/ui-plan.md,
// 6.6): each pair of colours that matters, as a sample, its contrast and whether
// it passes, or how far a colour was moved so that it does.

import { CdElement } from '../base/element.js';
import { html, nothing, repeat } from '../base/lit.js';
import './display.js';
import { fmtFixed } from '../lib/format.js';
import { messages } from '../lib/i18n.js';

/** The words it shows, in one place for translations. */
const t = messages('shell.kit.contrast-report', {
  low: 'Low',
  movedFrom: 'Moved from {ratio} so that it reads',
  // Before the colour was moved: "was 3.10".
  was: 'was {ratio}',
  needs: 'needs {ratio}',
});

/**
 * One line of the report: what it is, the text colour and its background (CSS
 * colours, for the sample), the contrast, the contrast it needs, and what it was
 * before the colour was moved, if it was.
 * @typedef {{ label: string, fg: string, bg: string, ratio: number, target: number, was?: number }} ContrastRow
 */

/** A contrast as people read it: "4.52 : 1". @param {number} r */
export const ratioText = (r) => `${fmtFixed(r, r >= 10 ? 1 : 2)} : 1`;

/**
 * `rows` are the lines. Each passes (AA; AAA from 7 : 1), was moved (its old
 * contrast), or reads poorly ("Low", when the theme is shown as it is).
 */
export class CdContrastReport extends CdElement {
  static properties = {
    rows: { attribute: false },
  };

  constructor() {
    super();
    /** @type {ContrastRow[]} */
    this.rows = [];
  }

  connectedCallback() {
    super.connectedCallback();
    this.dataset.part = 'contrast-report';
  }

  updated() {
    // Each sample in its own two colours, through the CSSOM.
    const samples = this.querySelectorAll('.kit-cr-sample');
    this.rows.forEach((r, i) => {
      const s = /** @type {HTMLElement | undefined} */ (samples[i]);
      s?.style.setProperty('--pair-fg', r.fg);
      s?.style.setProperty('--pair-bg', r.bg);
    });
  }

  /** @param {ContrastRow} r */
  #verdict(r) {
    if (r.ratio + 0.005 < r.target) return html`<cd-badge tone="bad" icon="warn">${t('low')}</cd-badge>`;
    if (r.was !== undefined) return html`<cd-badge tone="warn" title=${t('movedFrom', { ratio: ratioText(r.was) })}>${t('was', { ratio: ratioText(r.was).replace(' : 1', '') })}</cd-badge>`;
    return html`<cd-badge tone="ok" icon="check">${r.target >= 7 ? 'AAA' : 'AA'}</cd-badge>`;
  }

  render() {
    return html`<ul class="kit-cr">${repeat(this.rows, (r) => r.label, /* i18n-ignore: “Aa” is a sample */ (r) => html`<li class="kit-cr-row">
      <span class="kit-cr-sample" aria-hidden="true">Aa</span>
      <span class="kit-cr-label">${r.label}</span>
      <span class="kit-cr-ratio">${ratioText(r.ratio)}${r.target ? html`<span class="vh">, ${t('needs', { ratio: ratioText(r.target) })}</span>` : nothing}</span>
      ${this.#verdict(r)}
    </li>`)}</ul>`;
  }
}
customElements.define('cd-contrast-report', CdContrastReport);
