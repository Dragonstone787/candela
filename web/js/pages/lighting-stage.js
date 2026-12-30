// The Lighting page's one stage (editors/stage.js's Stage), shared by its two
// modes: the page keeps a single stage in place and only tells it which mode
// is on, so its camera and its live colours stay as they are when the mode
// changes.
//
// Effects: the stage shows the lighting. Names show or hide (a class on the
// stage); the devices the selected layer draws on can stand out, the others
// dimmed; a click on a device says which. Arrange: each box is a button to move, resize
// and turn (pages/lighting-layout.js), the grid shows, nothing is dimmed. In
// both, devices that don't follow the linked lighting aren't on the canvas
// (Stage.modeOf).

import { rotatedBBox, Stage } from '../editors/stage.js';
import { messages } from '../lib/i18n.js';
import { deviceHref, store } from '../core.js';
import { findDevice } from '../data.js';
import { identifyDevice } from '../drawings.js';
import { setActions } from '../kit/menu.js';
import { stillOnly } from './devices/model.js';

const t = messages('lighting.stage', {
  label: 'Your devices, lit as the lighting is now',
  arrange: 'Your devices on the layout',
  // A device's right click on the stage.
  showLayers: 'Show its layers',
  openDevice: 'Open the device',
  identify: 'Identify',
});

export class LightingStage extends Stage {
  /** @param {{ onPick?: (id: string | null) => void }} [opts] */
  constructor({ onPick } = {}) {
    super({ names: true });
    /** @type {'effects' | 'arrange'} */
    this.mode = 'effects';
    this.el.classList.add('fx-stage');
    this.el.setAttribute('role', 'img');
    this.el.setAttribute('aria-label', t('label'));
    /** The devices the selected layer draws on (null: no layer selected, or all). @type {Set<string> | null} */
    this.focus = null;
    /** Whether the devices outside `focus` are dimmed. */
    this.showFocus = false;
    this.veil = '';
    /** What the stage says it shows in Effects, for screen readers (the page's words). */
    this.effectsLabel = t('label');
    this.overlay.addEventListener('click', (e) => {
      if (this.mode !== 'effects') return;
      const box = /** @type {HTMLElement | null} */ (/** @type {HTMLElement} */ (e.target).closest('.dev-box, .dev-label'));
      const d = box ? this.devices()[Number(box.dataset.i)] : null;
      onPick?.(d ? d.id : null);
    });
    // A device's right click: in Effects, the layers on it (as a click), then
    // in both modes its page and Identify. Elsewhere on the stage, nothing.
    /** The device under what was right-clicked. @param {Element | undefined} at */
    const deviceAt = (at) => {
      const box = /** @type {HTMLElement | null} */ (at?.closest('.dev-box, .dev-label') ?? null);
      return box ? this.devices()[Number(box.dataset.i)] ?? null : null;
    };
    setActions(this.overlay, {
      name: (at) => deviceAt(at)?.name ?? '',
      items: (at) => {
        const d = deviceAt(at);
        if (!d) return [];
        const dev = findDevice(d.id);
        return [
          ...(this.mode === 'effects' ? [{ label: t('showLayers'), icon: 'layers', run: () => onPick?.(d.id) }] : []),
          { label: t('openDevice'), icon: 'devices', href: deviceHref(d.id, 'lighting') },
          ...(stillOnly(dev) ? [] : [{ label: t('identify'), icon: 'identify', disabled: !dev?.enabled || store.features.highlight === false, run: () => { if (dev) identifyDevice(dev, null); } }]),
        ];
      },
    });
  }

  /**
   * Effects or Arrange. The camera, the drawings and the live colours stay;
   * the boxes become buttons (Arrange) or not, and the dimming is Effects' own.
   * @param {'effects' | 'arrange'} mode
   */
  setMode(mode) {
    if (mode === this.mode) return;
    this.mode = mode;
    const fx = mode === 'effects';
    this.el.classList.toggle('fx-stage', fx);
    // A picture for screen readers in Effects; in Arrange its boxes are the buttons to place.
    if (fx) {
      this.el.setAttribute('role', 'img');
      this.el.setAttribute('aria-label', this.effectsLabel);
    } else {
      this.el.setAttribute('role', 'group');
      this.el.setAttribute('aria-label', t('arrange'));
    }
    this.setEditable(!fx);
    for (const e of this.entries) this.markEntry(e);
    this.dirty = true;
    this.draw(this.lastFrame);
  }

  /** What the stage shows, in words (Effects). @param {string} text */
  describe(text) {
    this.effectsLabel = text;
    if (this.mode === 'effects') this.el.setAttribute('aria-label', text);
  }

  /** Shows or hides the devices' names. @param {boolean} on */
  setNames(on) {
    this.el.classList.toggle('names-off', !on);
  }

  /**
   * The devices the selected layer draws on, and whether the others are dimmed.
   * @param {Set<string> | null} ids
   * @param {boolean} show
   */
  setFocus(ids, show) {
    this.focus = ids;
    this.showFocus = show;
    for (const e of this.entries) this.markEntry(e);
    this.dirty = true;
    this.draw(this.lastFrame);
  }

  /** Whether device `id` is dimmed: in Effects, it lies outside the focus. */
  dimmed(id) {
    if (this.mode !== 'effects') return false;
    return !!(this.showFocus && this.focus && !this.focus.has(id));
  }

  markEntry(e) {
    const d = this.devices()[e.i];
    // Parts follow their device, but its rows and what is on its headers are items by themselves.
    if (!d || !this.isItem(e.i, e.k)) return;
    const inFocus = this.mode === 'effects' && !!(this.showFocus && this.focus?.has(d.id));
    e.box.classList.toggle('in-layer', inFocus);
    e.box.classList.toggle('dim', this.dimmed(d.id));
    e.label?.classList.toggle('in-layer', inFocus);
  }

  placeEntry(e) {
    super.placeEntry(e);
    if (e) this.markEntry(e);
  }

  draw(frame) {
    const before = this.lastAt;
    const theme = this.artDirty;
    super.draw(frame);
    if (this.lastAt === before || this.mode !== 'effects') return;
    // Dims what doesn't take the selected layer: a veil of the page's colour.
    if (theme || !this.veil) this.veil = getComputedStyle(this.el).getPropertyValue('--ill-plate').trim() || '#000000';
    const ctx = this.ctx;
    const z = this.cam.z;
    ctx.setTransform(this.dpr, 0, 0, this.dpr, 0, 0);
    ctx.fillStyle = this.veil;
    ctx.globalAlpha = 0.72;
    this.devices().forEach((d, i) => {
      if (!this.dimmed(d.id)) return;
      for (const r of this.shapesOf(i)) {
        const bb = rotatedBBox(r);
        const [x, y] = this.toScreen(bb.x, bb.y);
        ctx.fillRect(x - 4, y - 4, bb.w * z + 8, bb.h * z + 8);
      }
    });
    ctx.globalAlpha = 1;
  }
}
