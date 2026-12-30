// @ts-check
// What the kit's form controls share: a label (above the control, or in the first
// column of a <cd-form>), help under the control or, when it is long, behind a
// "?" beside the label, an error, and the id of the native control inside.

import { CdElement } from '../base/element.js';
import { html, nothing } from '../base/lit.js';
import { uid } from '../lib/util.js';
import './help.js';
import { messages } from '../lib/i18n.js';

/** The words it shows, in one place for translations. */
const t = messages('shell.kit.control', {
  about: 'About {name}',
});

/** Help longer than this goes behind a "?" beside the label. */
export const LONG_HELP = 72;

/**
 * Scrolls `box` sideways, and nothing else, so `item` shows whole in it: the
 * chosen segment or tab in a line that scrolls when it doesn't fit, with
 * `room` px beside it (more where the line's edges fade).
 * @param {Element | null} box
 * @param {Element | null | undefined} item
 * @param {number} [room]
 */
export function revealSideways(box, item, room = 8) {
  if (!box || !item || box.scrollWidth <= box.clientWidth) return;
  const b = box.getBoundingClientRect();
  const r = item.getBoundingClientRect();
  if (r.left < b.left) box.scrollLeft -= b.left - r.left + room;
  else if (r.right > b.right) box.scrollLeft += r.right - b.right + room;
}

/**
 * `layout`: "" puts the label above the control; "row" makes the element two
 * cells of a <cd-form>: the label, and the control with its help. `hide-label`
 * shows no label; the control is still named by it for screen readers.
 */
export class CdControl extends CdElement {
  /** @type {import('../base/lit.js').PropertyDeclarations} */
  static properties = {
    label: {},
    hideLabel: { type: Boolean, attribute: 'hide-label' },
    layout: { reflect: true },
    help: {},
    status: {},
    error: {},
    disabled: { type: Boolean, reflect: true },
    controlId: { attribute: 'control-id' },
  };

  constructor() {
    super();
    /** What the control is. */
    this.label = '';
    this.hideLabel = false;
    /** @type {'' | 'row'} */
    this.layout = '';
    /** Short help shows under the control, long help behind "?". */
    this.help = '';
    /** A line under the control about its value now ("54 °C now"); it always shows. */
    this.status = '';
    /** What is wrong with the value; the control is marked invalid meanwhile. */
    this.error = '';
    this.disabled = false;
    /** The native control's id (a new one if not given). */
    this.controlId = uid('ctl');
  }

  /** The native control inside. @returns {HTMLElement | null} */
  get control() {
    return this.querySelector(`#${CSS.escape(this.controlId)}`);
  }

  /** @param {FocusOptions} [opts] */
  focus(opts) {
    this.control?.focus(opts);
  }

  /** Help that goes behind "?" (only beside a label that shows). */
  get longHelp() {
    return !this.hideLabel && !!this.label && this.help.length > LONG_HELP;
  }

  /** Ids of what describes the control (help and error), for aria-describedby. */
  describedBy() {
    const ids = [];
    if (this.status) ids.push(`${this.controlId}-status`);
    if (this.help && !this.longHelp) ids.push(`${this.controlId}-help`);
    if (this.error) ids.push(`${this.controlId}-error`);
    return ids.length ? ids.join(' ') : nothing;
  }

  /** The control's aria-label: its label, when no label element shows it. */
  nameAttr() {
    return this.hideLabel ? this.label || nothing : nothing;
  }

  /**
   * The label's text, with the "?" for long help kept on the line of its last
   * word. `labelFor` false: the text names a group (which takes `aria-label`),
   * so it is no <label>.
   * @param {boolean} [labelFor]
   */
  labelText(labelFor = true) {
    /** @param {string} t */
    const part = (t) => (labelFor ? html`<label for=${this.controlId}>${t}</label>` : html`<span>${t}</span>`);
    if (!this.longHelp) return part(this.label);
    // Two <label>s for one control are fine: its name is both, in order.
    const at = this.label.lastIndexOf(' ');
    const tip = html`<cd-help label=${t('about', { name: this.label })} .text=${this.help}></cd-help>`;
    return html`${at > 0 ? part(this.label.slice(0, at + 1)) : nothing}<span class="kit-last">${part(this.label.slice(at + 1))}${tip}</span>`;
  }

  /** The status, short help and the error, under the control. */
  under() {
    return html`${this.status ? html`<p class="kit-status" id=${`${this.controlId}-status`}>${this.status}</p>` : nothing}${this.help && !this.longHelp ? html`<p class="help" id=${`${this.controlId}-help`}>${this.help}</p>` : nothing}${this.error
      ? html`<p class="field-error" id=${`${this.controlId}-error`}>${this.error}</p>` : nothing}`;
  }

  /**
   * The control with its label, help and error around it.
   * @param {unknown} control
   * @param {{ labelFor?: boolean }} [opts]
   */
  frame(control, { labelFor = true } = {}) {
    const showLabel = !this.hideLabel && !!this.label;
    if (this.layout === 'row') {
      return html`<div class="lab">${showLabel ? this.labelText(labelFor) : nothing}</div><div class="ctl">${control}${this.under()}</div>`;
    }
    return html`${showLabel ? html`<span class="kit-label">${this.labelText(labelFor)}</span>` : nothing}${control}${this.under()}`;
  }

  /**
   * Tells listeners on the element: `input` while the value moves, `change` once it counts.
   * @param {'input' | 'change'} type
   */
  emit(type) {
    this.dispatchEvent(new Event(type, { bubbles: true }));
  }
}
