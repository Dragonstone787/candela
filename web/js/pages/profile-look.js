// @ts-check
// A profile's look (pages/profiles.js, docs/develop/website.md, "The pages"): its layers
// as bands of their colours (a tile's swatch, the strip of a profile that
// doesn't run), and while it runs, the devices on the layout lit as they are now
// (the Lighting page's stage).

import { CdElement } from '../base/element.js';
import { html, nothing } from '../base/lit.js';
import { loadLayout, on, store } from '../core.js';
import { shownEffect } from '../lib/accent.js';
import { effectSwatch } from '../lib/color.js';
import { humanize } from '../lib/format.js';
import { messages } from '../lib/i18n.js';
import { isObj } from '../lib/util.js';
import { albumColours, ledAccent } from '../theme/appearance.js';
import { LightingStage } from './lighting-stage.js';

/** The words it shows, in one place for translations. */
const t = messages('profiles.look', {
  notPlaced: 'No device is on the layout yet.',
  place: 'Place them',
});

/** A background that hints at a layer's colours (lib/color.js, effectSwatch): the accent's or the song's for one in them. @param {any} layer */
export const layerSwatch = (layer) => effectSwatch(shownEffect(layer, ledAccent.value, albumColours.value));

/**
 * Layers as bands, each with its swatch as the background, in the order given.
 * @param {any[]} layers  `{ name, effect }` each
 * @returns {{ name: string, swatch: string }[]}
 */
export function layerBands(layers) {
  return layers.filter((l) => isObj(l) && l.enabled !== false)
    .map((l) => ({ name: String(l.name || humanize(l.effect?.type || 'layer')), swatch: layerSwatch(l) }));
}

/**
 * Sets each `[data-swatch]` element's `--swatch` from its attribute, through the
 * CSSOM (the content security policy blocks style attributes).
 * @param {ParentNode} root
 */
export function paintSwatches(root) {
  for (const el of /** @type {NodeListOf<HTMLElement>} */ (root.querySelectorAll('[data-swatch]'))) {
    const v = el.dataset.swatch || 'transparent';
    if (el.style.getPropertyValue('--swatch') !== v) el.style.setProperty('--swatch', v);
  }
}

/**
 * A profile's layers as bands of their colours, top layer first: a tile's
 * swatch, and the strip of a profile that doesn't run.
 * @param {{ name: string, swatch: string }[]} bands
 * @param {string} cls
 */
export function bandsOf(bands, cls) {
  return html`<span class=${cls} aria-hidden="true">${bands.length
    ? bands.map((b) => html`<span class="pf-band" data-swatch=${b.swatch}></span>`)
    : html`<span class="pf-band pf-band-none"></span>`}</span>`;
}

/**
 * The running profile's look, at the top of its sheet: the devices where they
 * sit on the layout, their LEDs lit as they are now, drawn by the Lighting page's
 * stage (lighting-stage.js). Only the running profile can be shown so: the LEDs
 * show what runs. The stage exists only while the element is in the page; it
 * draws nothing out of view or while the window is hidden.
 */
class CdProfileStage extends CdElement {
  static properties = {
    label: {},
    placed: { state: true },
  };

  /** @type {LightingStage | null} */
  #stage = null;

  constructor() {
    super();
    this.label = '';
    /** Whether any device is placed on the layout (null: not known yet). @type {boolean | null} */
    this.placed = null;
  }

  connectedCallback() {
    super.connectedCallback();
    on('layout', (/** @type {any} */ l) => this.#setLayout(l), this.life);
  }

  disconnectedCallback() {
    super.disconnectedCallback();
    this.#stage?.destroy();
    this.#stage = null;
  }

  /** @param {any} l */
  #setLayout(l) {
    this.placed = Array.isArray(l?.devices) && l.devices.some((/** @type {any} */ d) => isObj(d?.placement) || (Array.isArray(d?.parts) && d.parts.length));
    this.#stage?.setLayout(l);
  }

  /** @param {import('../base/lit.js').PropertyValues<this>} changed */
  updated(changed) {
    const box = this.querySelector('.pf-stage-box');
    if (!box) return;
    if (!this.#stage) {
      const stage = new LightingStage();
      stage.el.classList.add('pf-stage');
      stage.setNames(false);
      this.#stage = stage;
      if (store.layout) this.#setLayout(store.layout);
      else loadLayout().catch(() => {});
    }
    const stage = this.#stage;
    if (stage.el.parentElement !== box) box.prepend(stage.el);
    if (changed.has('label')) stage.el.setAttribute('aria-label', this.label);
  }

  render() {
    return html`<div class="pf-stage-box" data-part="pf-stage">
      ${this.placed === false ? html`<p class="pf-stage-empty">${t('notPlaced')} <a href="#/lighting/layout">${t('place')}</a></p>` : nothing}
    </div>`;
  }
}
customElements.define('cd-profile-stage', CdProfileStage);
