// @ts-check
// <cd-signal-field>: the name of a signal (`cpu.temp`, `sensor:calc/1`), typed
// with suggestions or picked in the signal browser.

import { CdControl } from './control.js';
import { signalField } from '../editors/signal-browser.js';
import { messages } from '../lib/i18n.js';

/** The words it shows, in one place for translations. */
const t = messages('shell.kit.signal-field', {
  placeholder: 'Choose or type a signal',
});

/**
 * The website's signal field (editors/signal-browser.js) as a kit control: typing
 * suggests signals, the button beside it opens the signal browser. `items` (a
 * property) are the signals: a list, or a function that returns it (read again
 * while the browser is open, for live values). `input` tells listeners while the
 * name changes, `change` once it counts (a pick, or leaving the field); `value`
 * is the name.
 */
export class CdSignalField extends CdControl {
  static properties = {
    value: {},
    items: { attribute: false },
    placeholder: {},
  };

  /** @type {HTMLInputElement | null} */
  #input = null;
  /** @type {HTMLElement | null} */
  #field = null;

  constructor() {
    super();
    this.value = '';
    /** @type {import('../editors/signal-browser.js').SignalItem[] | (() => import('../editors/signal-browser.js').SignalItem[])} */
    this.items = [];
    this.placeholder = t('placeholder');
  }

  /** The field, made once: it keeps its own suggestions and browser. */
  #make() {
    if (this.#field) return this.#field;
    const input = document.createElement('input');
    input.type = 'text';
    input.spellcheck = false;
    input.autocomplete = 'off';
    input.value = this.value;
    input.addEventListener('input', (e) => {
      e.stopPropagation();
      this.value = input.value;
      this.emit('input');
    });
    input.addEventListener('change', (e) => {
      e.stopPropagation();
      this.value = input.value;
      this.emit('change');
    });
    const items = () => (typeof this.items === 'function' ? this.items() : this.items) || [];
    const field = signalField(input, items, {
      onPick: () => {
        this.value = input.value;
        this.emit('input');
        this.emit('change');
      },
    });
    this.#input = input;
    this.#field = field.el;
    return this.#field;
  }

  updated() {
    const input = this.#input;
    if (!input) return;
    input.id = this.controlId;
    input.placeholder = this.placeholder;
    input.disabled = this.disabled;
    const set = (/** @type {string} */ name, /** @type {unknown} */ v) => (typeof v === 'string' && v ? input.setAttribute(name, v) : input.removeAttribute(name));
    set('aria-label', this.nameAttr());
    set('aria-describedby', this.describedBy());
    set('aria-invalid', this.error ? 'true' : '');
    if (input.value !== this.value && document.activeElement !== input) input.value = this.value;
  }

  render() {
    return this.frame(this.#make());
  }
}
customElements.define('cd-signal-field', CdSignalField);
