// @ts-check
// <cd-qr>: a QR code for a phone's camera: the pairing link, so a phone opens
// Candela without anyone typing the address. Dark modules on a light plate in
// both themes, since that is what every reader takes, and a caption under it.
//
//   <cd-qr label="Pairing link" value="http://192.168.1.20:7777/pair?code=7KQM-4XRT-9WPC-H2NB-6DFA"
//     caption="Point the phone’s camera at it."></cd-qr>
//
// API
// - `value`: the text the code holds. Empty: a blank of the same size, in the
//   page's colours, while the text loads.
// - `label`: what the code holds, for screen readers: "QR code: Pairing link".
// - `caption`: a line under the code.
// - `level`: how much of the code may be lost and still read: "L", "M" (the
//   default), "Q" or "H".
// - `size`: "s" (128 px), "m" (192 px, the default) or "l" (256 px); never
//   wider than its container. Each module is a whole number of pixels.
//
// The code is an <svg role="img"> with data-part="qr", drawn by lib/qr.js. Too
// long a text (over 2,331 bytes at M) shows a message in its place. The plate
// takes the light theme's colours (data-theme="light") and keeps them when
// Windows forces its own colours.

import { CdElement } from '../base/element.js';
import { html, nothing, svg } from '../base/lit.js';
import { qrCode, qrPath } from '../lib/qr.js';
import { messages } from '../lib/i18n.js';

/** The words it says, in one place for translations. */
const t = messages('shell.kit.qr', {
  name: 'QR code',
  nameOf: 'QR code: {label}',
  tooLong: 'Too long for a QR code.',
});

/** The light margin around a code, in modules, as the standard asks. */
const QUIET = 4;

export class CdQr extends CdElement {
  static properties = {
    value: {},
    label: {},
    caption: {},
    level: {},
    size: { reflect: true },
  };

  /** The drawn code: its path and width in modules, or why there is none. */
  #drawn = { d: '', modules: 33 + 2 * QUIET, problem: '' };

  constructor() {
    super();
    this.value = '';
    this.label = '';
    this.caption = '';
    /** @type {'L' | 'M' | 'Q' | 'H'} */
    this.level = 'M';
    /** @type {'s' | 'm' | 'l'} */
    this.size = 'm';
  }

  /** @param {Map<string, unknown>} changed */
  willUpdate(changed) {
    if (!changed.has('value') && !changed.has('level')) return;
    const text = String(this.value ?? '');
    const level = /** @type {const} */ (['L', 'M', 'Q', 'H']).find((l) => l === String(this.level).toUpperCase()) ?? 'M';
    if (!text) {
      this.#drawn = { d: '', modules: this.#drawn.modules, problem: '' };
      return;
    }
    try {
      const code = qrCode(text, { ecl: level });
      this.#drawn = { d: qrPath(code, QUIET), modules: code.size + 2 * QUIET, problem: '' };
    } catch (e) {
      if (!(e instanceof RangeError)) throw e;
      this.#drawn = { d: '', modules: this.#drawn.modules, problem: t('tooLong') };
    }
    // The sheet sizes the host from it (setProperty: a packed <cd-grid> sets the host's span in its style too).
    this.style.setProperty('--kit-qr-modules', String(this.#drawn.modules));
  }

  render() {
    const { d, modules, problem } = this.#drawn;
    const code = problem
      ? html`<p class="kit-qr-code kit-qr-problem">${problem}</p>`
      : html`<svg class=${d ? 'kit-qr-code' : 'kit-qr-code kit-qr-blank'} data-part="qr" data-theme=${d ? 'light' : nothing} viewBox=${`0 0 ${modules} ${modules}`}
          role=${d ? 'img' : nothing} aria-label=${d ? (this.label ? t('nameOf', { label: this.label }) : t('name')) : nothing} aria-hidden=${d ? nothing : 'true'}
          >${d ? svg`<path d=${d}></path>` : nothing}</svg>`;
    return html`${code}${this.caption ? html`<p class="kit-qr-caption">${this.caption}</p>` : nothing}`;
  }
}
customElements.define('cd-qr', CdQr);
