// @ts-check
// A picture that keeps changing (what a screen shows, fetched many times a
// second), on a canvas that holds only the one on show. An <img> takes a new blob
// address for each, and the browser keeps every picture it decoded that way until
// its picture cache is full: hundreds of megabytes for a dashboard window.

import { h } from './core.js';

/** How long a canvas's size stands still before its picture is fitted to it again, in ms. */
const FIT_AFTER = 150;

/**
 * The canvas is `el`: place and style it as an image (`object-fit` works on it).
 * It is hidden while there is no picture, and sends a `picture` event with each
 * new one and when it is taken away.
 */
export class LivePicture {
  #ctx;
  /** The picture on show as it came, to fit it again to another size. @type {Blob | null} */
  #blob = null;
  /** Its own size, in pixels. */
  #width = 0;
  #height = 0;
  /** A picture is being decoded. */
  #busy = false;
  /** Goes up when the picture is taken away: one decoded for an earlier turn isn't shown. */
  #turn = 0;
  #timer = 0;

  /**
   * @param {{ class?: string, label?: string }} [opts]  `label`: what screen
   *   readers say it shows; without one they skip it.
   */
  constructor({ class: cls, label = '' } = {}) {
    /** @type {HTMLCanvasElement} */
    this.el = h('canvas', { class: cls, hidden: true });
    this.#ctx = /** @type {ImageBitmapRenderingContext} */ (this.el.getContext('bitmaprenderer'));
    this.label = label;
    const sizes = new ResizeObserver(() => this.#fitSoon());
    // Its size in the screen's own pixels, where the browser tells it: that also
    // changes with the pixel ratio (the browser's zoom, another monitor).
    try { sizes.observe(this.el, { box: 'device-pixel-content-box' }); } catch { sizes.observe(this.el); }
  }

  /** What screen readers say it shows ('': nothing worth a word). */
  get label() { return this.el.getAttribute('aria-label') || ''; }

  set label(text) {
    if (text) {
      this.el.setAttribute('role', 'img');
      this.el.setAttribute('aria-label', text);
      this.el.removeAttribute('aria-hidden');
    } else {
      this.el.removeAttribute('role');
      this.el.removeAttribute('aria-label');
      this.el.setAttribute('aria-hidden', 'true');
    }
  }

  /** The picture on show as it came, or null. */
  get blob() { return this.#blob; }

  /**
   * Shows a picture once it is decoded, so a new one never flickers. Returns
   * whether it is on show now: a broken one leaves the last one there, one that
   * comes while another is being decoded is skipped, and so is one overtaken by
   * `clear()`. (Forget its ETag then, or it is never fetched again.)
   * @param {Blob} blob
   */
  async show(blob) {
    if (!await this.#put(blob)) return false;
    this.el.dispatchEvent(new Event('picture'));
    return true;
  }

  /** Takes the picture away and frees it. */
  clear() {
    this.#turn += 1;
    if (!this.#blob) return;
    clearTimeout(this.#timer);
    this.#timer = 0;
    this.#blob = null;
    this.el.hidden = true;
    this.#ctx.transferFromImageBitmap(null);
    this.el.dispatchEvent(new Event('picture'));
  }

  /** @param {Blob} blob @returns {Promise<boolean>} */
  async #put(blob) {
    if (this.#busy) return false;
    this.#busy = true;
    const turn = this.#turn;
    /** @type {ImageBitmap | null} */
    let bitmap = null;
    try {
      bitmap = await createImageBitmap(blob);
      const { width, height } = bitmap;
      const [w, hh] = this.#sizeFor(width, height) || [width, height];
      if (w !== width || hh !== height) {
        const whole = bitmap;
        bitmap = null;
        try { bitmap = await createImageBitmap(whole, { resizeWidth: w, resizeHeight: hh, resizeQuality: 'medium' }); } finally { whole.close(); }
      }
      if (turn !== this.#turn) return false;
      const { el } = this;
      if (el.width !== w) el.width = w;
      if (el.height !== hh) el.height = hh;
      // The canvas takes the bitmap over and lets go of the one before.
      this.#ctx.transferFromImageBitmap(bitmap);
      bitmap = null;
      [this.#blob, this.#width, this.#height] = [blob, width, height];
      el.hidden = false;
      return true;
    } catch { return false; } finally {
      bitmap?.close();
      this.#busy = false;
    }
  }

  /**
   * The size to keep a picture of `width` × `height` pixels at: its own, or twice
   * what it takes on the page where that is less. A browser smooths an <img> it
   * shows at less than half its size, but leaves out pixels of a canvas (ragged
   * lines and text); halving it shows every pixel.
   * Null while it takes no place on the page.
   * @param {number} width @param {number} height @returns {[number, number] | null}
   */
  #sizeFor(width, height) {
    const { el } = this;
    const { hidden } = el;
    el.hidden = false;
    const ratio = window.devicePixelRatio || 1;
    const across = (el.clientWidth * ratio) / width, down = (el.clientHeight * ratio) / height;
    const whole = getComputedStyle(el).objectFit === 'contain';
    el.hidden = hidden;
    const k = 2 * (whole ? Math.min(across, down) : Math.max(across, down));
    if (!k) return null;
    return k < 1 ? [Math.max(1, Math.round(width * k)), Math.max(1, Math.round(height * k))] : [width, height];
  }

  /** Fits the picture on show to the canvas's new size, once that stands still (the next picture may be long in coming). */
  #fitSoon() {
    clearTimeout(this.#timer);
    this.#timer = 0;
    if (!this.#blob || this.el.hidden) return;
    this.#timer = window.setTimeout(() => {
      const size = this.#sizeFor(this.#width, this.#height);
      if (!this.#blob || !size || (size[0] === this.el.width && size[1] === this.el.height)) return;
      if (this.#busy) this.#fitSoon();
      else this.#put(this.#blob);
    }, FIT_AFTER);
  }
}
