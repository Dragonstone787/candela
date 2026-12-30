// @ts-check
// <cd-harvest>: a theme's palette, the colours it uses grouped by family
// (docs/design/ui-plan.md, 6.4 and 6.8).
//
//   <cd-harvest label="Dracula's palette" .swatches=${resolved.palette.all}></cd-harvest>
//   <cd-harvest flat .swatches=${[{ hex: '#282a36' }, { hex: '#bd93f9' }]}></cd-harvest>
//
// API
// - `swatches`: the palette, each `{ hex, family, count, syntax }` (the theme
//   engine's `resolve().palette.all`), in the theme's order; a family's colours
//   stand together under its name (Greys, Reds … Pinks). Each swatch is named for
//   screen readers: its hex, how often the theme uses it, and whether in code.
// - `label` names the palette for screen readers.
// - `flat`: one row of small swatches and nothing else, hidden from screen
//   readers: a glance at a few colours beside words that say what they are (each
//   part's colours in the parts list).
//
// Picking a colour is <cd-colour>'s: asPalette() gives it the same palette.

import { CdElement } from '../base/element.js';
import { html, nothing } from '../base/lit.js';
import { messages } from '../lib/i18n.js';

/** The words it shows, in one place for translations. */
const t = messages('shell.kit.harvest', {
  // The colour families.
  neutral: 'Greys',
  red: 'Reds',
  orange: 'Oranges',
  yellow: 'Yellows',
  green: 'Greens',
  cyan: 'Cyans',
  blue: 'Blues',
  purple: 'Purples',
  pink: 'Pinks',
  // A swatch in words: "#6272a4, used 19 times, in code".
  used: { one: 'used {n} time', other: 'used {n} times' },
  inCode: 'in code',
  palette: 'Palette',
});

/** The families in the order they show, and their names. */
const FAMILIES = /** @type {const} */ (['neutral', 'red', 'orange', 'yellow', 'green', 'cyan', 'blue', 'purple', 'pink']);

/** @typedef {{ hex: string, family?: string, count?: number, syntax?: boolean }} HarvestSwatch */

/** A swatch in words: "#6272a4, used 19 times, in code". @param {HarvestSwatch} s */
const describe = (s) => [s.hex, s.count ? t('used', { n: s.count }) : '', s.syntax ? t('inCode') : ''].filter(Boolean).join(', ');

/** @param {HarvestSwatch[]} swatches */
function byFamily(swatches) {
  return FAMILIES.map((f) => /** @type {const} */ ([f, swatches.filter((s) => (s.family || 'neutral') === f)])).filter(([, list]) => list.length);
}

/**
 * A harvested palette as <cd-colour> and <cd-swatches> take one: by family, each
 * colour named and in its family's group.
 * @param {HarvestSwatch[]} swatches
 * @returns {{ hex: string, name: string, group: string }[]}
 */
export function asPalette(swatches) {
  return byFamily(swatches || []).flatMap(([f, list]) => list.map((s) => ({ hex: s.hex.slice(0, 7).toLowerCase(), name: describe(s), group: t(f) })));
}

export class CdHarvest extends CdElement {
  static properties = {
    swatches: { attribute: false },
    label: {},
    flat: { type: Boolean, reflect: true },
  };

  constructor() {
    super();
    /** @type {HarvestSwatch[]} */
    this.swatches = [];
    this.label = '';
    this.flat = false;
  }

  connectedCallback() {
    super.connectedCallback();
    this.dataset.part = 'harvest';
  }

  updated() {
    // Each swatch in its colour, through the CSSOM.
    for (const el of /** @type {NodeListOf<HTMLElement>} */ (this.querySelectorAll('.kit-harvest-swatch'))) {
      el.style.setProperty('--swatch', el.dataset.hex || 'transparent');
    }
  }

  render() {
    if (this.flat) {
      return html`<span class="kit-harvest-strip" aria-hidden="true">${(this.swatches || []).map((s) => html`<span class="kit-harvest-swatch" data-hex=${s.hex}></span>`)}</span>`;
    }
    const groups = byFamily(this.swatches || []);
    if (!groups.length) return nothing;
    return html`<div class="kit-harvest" role="group" aria-label=${this.label || t('palette')}>${groups.map(([f, list]) => html`<div class="kit-harvest-row">
      <span class="kit-harvest-family">${t(f)}</span>
      <span class="kit-harvest-swatches">${list.map((s) => html`<span class="kit-harvest-swatch" role="img" aria-label=${describe(s)} title=${describe(s)} data-hex=${s.hex}></span>`)}</span>
    </div>`)}</div>`;
  }
}
customElements.define('cd-harvest', CdHarvest);
