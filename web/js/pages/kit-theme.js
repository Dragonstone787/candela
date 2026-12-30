// @ts-check
// The kit page's theme components (#/kit): theme cards with their miniatures, the
// contrast report, a palette and the parts editor's rows, in each of their
// states. The engine makes the cards' colours from two colours each when the kit
// page opens, so the samples need nothing from the service, and no other page
// loads the engine for them.

import { html, repeat } from '../base/lit.js';
import { asPalette } from '../kit/harvest.js';

/** Made-up themes, each from a background and an accent. */
const SAMPLES = [
  { value: 'ember', heading: 'Ember', background: '#1c1815', accent: '#ff7a1a' },
  { value: 'fjord', heading: 'Fjord', background: '#eef3f6', accent: '#1f6f9a' },
  { value: 'moss', heading: 'Moss', background: '#151b16', accent: '#7ccf6a' },
];

/** @typedef {{ value: string, heading: string, roles: Record<string, string> }} ThemeSample */

/** The samples with the roles the engine gives them. @returns {Promise<ThemeSample[]>} */
export async function themeSamples() {
  const { fromTwo, resolve } = await import('../theme/engine.js');
  return SAMPLES.map(({ value, heading, background, accent }) => ({ value, heading, roles: resolve(fromTwo(heading, background, accent)).roles }));
}

/**
 * A line in each state: passes (AA, and AAA where 7 : 1 is needed), a colour
 * that was moved so that it reads, and one that reads poorly. The contrasts are
 * those of the colours shown.
 * @type {import('../kit/contrast-report.js').ContrastRow[]}
 */
const REPORT = [
  { label: 'Text', fg: '#1d1f23', bg: '#ffffff', ratio: 16.5, target: 4.5 },
  { label: 'Text, high contrast', fg: '#000000', bg: '#ffffff', ratio: 21, target: 7 },
  { label: 'Warnings', fg: '#9a6a00', bg: '#ffffff', ratio: 4.73, target: 4.5, was: 2.19 },
  { label: 'Field borders', fg: '#c9cdd3', bg: '#ffffff', ratio: 1.6, target: 3 },
];

/** A palette as the engine harvests one: by how much the theme uses each colour, some in code. */
const PALETTE = [
  { hex: '#1c1815', family: 'neutral', count: 40 }, { hex: '#2a241f', family: 'neutral', count: 22 },
  { hex: '#f3ebe4', family: 'neutral', count: 30 }, { hex: '#9c8f83', family: 'neutral', count: 12 },
  { hex: '#ff7a1a', family: 'orange', count: 18 }, { hex: '#e0a84a', family: 'yellow', count: 6, syntax: true },
  { hex: '#e05252', family: 'red', count: 5 }, { hex: '#7ccf6a', family: 'green', count: 4, syntax: true },
  { hex: '#5aa9e6', family: 'blue', count: 7, syntax: true }, { hex: '#b48ee8', family: 'purple', count: 3, syntax: true },
];
const PICK = asPalette(PALETTE);

/**
 * The parts editor's rows: a colour as the theme has it, one made readable, one
 * changed (too faint now: the swatch says so), a see-through one, and one that
 * can't be changed (on another computer).
 */
function partRows() {
  return html`<div>
    <cd-part-row label="Cards" value="#2a241f" original="#2a241f" from="editorWidget.background" .palette=${PICK}
      contrast-with="#f3ebe4" contrast-as="background" contrast-label="with text"></cd-part-row>
    <cd-part-row label="Faint text" value="#9c8f83" original="#9c8f83" from="input.placeholderForeground" .nudge=${{ from: 2.51, to: 4.87 }}
      .palette=${PICK} contrast-with="#2a241f" contrast-label="on cards"></cd-part-row>
    <cd-part-row label="Secondary text" value="#4a403a" original="#c9bcb0" changed .palette=${PICK}
      contrast-with="#2a241f" contrast-label="on cards"></cd-part-row>
    <cd-part-row label="Hover" value="#f3ebe40f" alpha original="#f3ebe40f" from="list.hoverBackground" .palette=${PICK}></cd-part-row>
    <cd-part-row label="Focus ring" value="#ff7a1a" original="#ff7a1a" from="focusBorder" disabled .palette=${PICK}
      contrast-with="#1c1815" contrast-need="3" contrast-label="on the page"></cd-part-row>
  </div>`;
}

/**
 * Theme cards as a gallery shows them (one picked, one that can't be picked,
 * one whose colours haven't come yet, a light and dark pair), a contrast report, a palette (whole, and
 * flat beside words) and the parts editor's rows.
 * @param {ThemeSample[] | null} samples null until the engine has made them
 * @param {'light' | 'dark'} pane the pane it is in: each pane's cards are a choice of their own
 */
export function themesCard(samples, pane) {
  const name = `kit-theme-${pane}`;
  /** @type {{ value: string, heading: string, roles: Record<string, string> | null }[]} */
  const cards = samples ?? SAMPLES.map(({ value, heading }) => ({ value, heading, roles: null }));
  return html`<cd-card heading="Themes">
    <cd-stack>
      <cd-grid min="132px" gap="s" role="radiogroup" aria-label=${`Sample themes, ${pane}`}>
        ${repeat(cards, (s) => s.value, (s, i) => html`<cd-theme-card name=${name} value=${s.value} heading=${s.heading}
          tag="Yours" note=${i === 0 ? 'Shows now' : ''} ?checked=${i === 0} ?disabled=${i === 2} .roles=${s.roles}></cd-theme-card>`)}
        <cd-theme-card name=${name} value="coming" heading="Still loading" tag="VS Code"></cd-theme-card>
        <cd-theme-card pair name=${name} value="pair" heading="Fjord and Moss" tag="Yours" .roles=${cards[1].roles} .darkRoles=${cards[2].roles}></cd-theme-card>
      </cd-grid>
      <cd-contrast-report .rows=${REPORT}></cd-contrast-report>
      <cd-harvest label="Ember’s palette" .swatches=${PALETTE}></cd-harvest>
      <cd-list label="Parts"><cd-item heading="Text" description="3 colours · 1 made readable"
        .end=${html`<cd-harvest flat .swatches=${[{ hex: '#f3ebe4' }, { hex: '#c9bcb0' }, { hex: '#9c8f83' }]}></cd-harvest>`}></cd-item></cd-list>
      ${partRows()}
    </cd-stack>
  </cd-card>`;
}
