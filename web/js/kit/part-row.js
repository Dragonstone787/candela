// @ts-check
// <cd-part-row>: one colour of a theme in the parts editor (docs/design/ui-plan.md,
// 6.8): its swatch, which opens the kit's colour picker (the theme's palette
// first, then any colour), what it colours, where the theme's colour came from,
// and whether it was made readable or changed.
//
//   <cd-part-row label="Cards" value="#343746" original="#343746" from="editorWidget.background"
//     .palette=${asPalette(resolved.palette.all)} contrast-with="#f8f8f2" contrast-as="background"
//     contrast-label="with the text" @input=${(e) => preview(e.target.value)}
//     @change=${(e) => save(e.target.value)} @reset=${() => useTheThemesOwn()}></cd-part-row>
//
// API
// - `label` names the colour ("Cards"). `value` is the colour, "#rrggbb", or with
//   `alpha` "#rrggbbaa" (a see-through colour: hover, the chart grid).
// - `from`: where the theme's colour came from (a VS Code key, "palette #44475a…").
// - `original`: the theme's own colour, which the picker offers to go back to.
// - `nudge` (`{ from, to }`, contrasts) marks a colour moved so that it reads.
// - `changed` marks a colour the user changed: the row says so, with a button
//   back to the theme's own; `reset` (bubbling) asks for it.
// - `palette`, `contrast-with`, `contrast-need`, `contrast-label`, `contrast-as`
//   and `disabled` go to the colour control (<cd-colour>, colour.js).
// - Events: `input` (bubbling) while the colour moves and `change` once it
//   counts, as the kit's controls send them; `value` is then the new colour.

import { CdElement } from '../base/element.js';
import { html, nothing } from '../base/lit.js';
import './colour.js';
import './display.js';
import './button.js';
import { fmtFixed } from '../lib/format.js';
import { messages } from '../lib/i18n.js';

/** The words it shows, in one place for translations. */
const t = messages('shell.kit.part-row', {
  // A see-through colour: "#ffffff at 6 %".
  seeThrough: '{hex} at {pct} %',
  moved: 'Moved from {from} to {to} so that it reads.',
  changed: 'Changed by you',
  madeReadable: 'Made readable',
  useOwn: 'Use the theme’s own',
});

/** A contrast as people read it: "4.52 : 1". @param {number} r */
const ratio = (r) => `${fmtFixed(r, r >= 10 ? 1 : 2)} : 1`;

/** A colour in words: "#343746", or "#ffffff at 6 %" when it is see-through. @param {string} hex */
function inWords(hex) {
  const m = /^#([0-9a-f]{6})([0-9a-f]{2})?$/i.exec(hex || '');
  if (!m) return hex || '';
  const a = m[2] ? Number.parseInt(m[2], 16) / 255 : 1;
  return a >= 0.999 ? `#${m[1]}` : t('seeThrough', { hex: `#${m[1]}`, pct: Math.round(a * 100) });
}

export class CdPartRow extends CdElement {
  static properties = {
    label: {},
    value: {},
    alpha: { type: Boolean },
    from: {},
    original: {},
    nudge: { attribute: false },
    changed: { type: Boolean, reflect: true },
    disabled: { type: Boolean },
    palette: { attribute: false },
    contrastWith: { attribute: 'contrast-with' },
    contrastNeed: { type: Number, attribute: 'contrast-need' },
    contrastLabel: { attribute: 'contrast-label' },
    contrastAs: { attribute: 'contrast-as' },
  };

  constructor() {
    super();
    this.label = '';
    this.value = '';
    this.alpha = false;
    this.from = '';
    this.original = '';
    /** @type {{ from: number, to: number } | null} */
    this.nudge = null;
    this.changed = false;
    this.disabled = false;
    /** @type {import('./swatches.js').SwatchColour[]} */
    this.palette = [];
    this.contrastWith = '';
    this.contrastNeed = 4.5;
    this.contrastLabel = '';
    /** @type {'text' | 'background'} */
    this.contrastAs = 'text';
  }

  connectedCallback() {
    super.connectedCallback();
    this.dataset.part = 'part-row';
  }

  /** The colour control's events stop here; the row sends its own. @param {Event} e @param {'input' | 'change'} type */
  #moved(e, type) {
    e.stopPropagation();
    this.value = /** @type {import('./colour.js').CdColour} */ (e.target).value;
    this.dispatchEvent(new Event(type, { bubbles: true }));
  }

  render() {
    const moved = this.nudge ? t('moved', { from: ratio(this.nudge.from), to: ratio(this.nudge.to) }) : '';
    // The swatch is named by the label and described by its colour; the row's own
    // words for them are for the eye.
    return html`<div class="kit-part-row">
      <cd-colour compact hide-label label=${this.label} .value=${this.value} ?alpha=${this.alpha} .palette=${this.palette}
        original=${this.original} contrast-with=${this.contrastWith} contrast-need=${this.contrastNeed}
        contrast-label=${this.contrastLabel} contrast-as=${this.contrastAs} ?disabled=${this.disabled}
        @input=${(/** @type {Event} */ e) => this.#moved(e, 'input')} @change=${(/** @type {Event} */ e) => this.#moved(e, 'change')}></cd-colour>
      <span class="kit-part-text">
        <span class="kit-part-name" aria-hidden="true">${this.label}</span>
        <span class="kit-part-from">${this.changed ? t('changed') : this.from}</span>
      </span>
      <span class="kit-part-value" aria-hidden="true">${inWords(this.value)}</span>
      <span class="kit-part-marks">${this.nudge ? html`<cd-badge tone="warn" title=${moved}>${t('madeReadable')}</cd-badge><span class="vh">${moved}</span>` : nothing}${this.changed
        ? html`<cd-button small ghost icon="undo" label=${t('useOwn')} ?disabled=${this.disabled}
          @click=${() => this.dispatchEvent(new Event('reset', { bubbles: true }))}></cd-button>` : nothing}</span>
    </div>`;
  }
}
customElements.define('cd-part-row', CdPartRow);
