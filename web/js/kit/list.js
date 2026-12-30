// @ts-check
// <cd-list> and <cd-item>: rows of things (calculated sensors, alerts, devices),
// each a glyph, a name with a line about it, a value and its state. A long list of
// short rows (a game's hundreds of actions) is `<cd-list dense>`: each row one line,
// the height of a row of the density in use (--row-h: 36 px, 30 px compact); on a
// touch screen a row keeps 44 px, a finger's target. Its items then have no
// `description` or `status`: what they would say goes into `end` (a badge).

import { CdElement, icon, setAttr } from '../base/element.js';
import { html, live, nothing } from '../base/lit.js';

/** Rows in one frame, with a line between them. Its children are <cd-item>s. */
export class CdList extends CdElement {
  static properties = {
    label: {},
    dense: { type: Boolean, reflect: true },
  };

  constructor() {
    super();
    /** Names the list for screen readers. */
    this.label = '';
    /** Rows of one line, as low as the density's (see the file's head). */
    this.dense = false;
  }

  willUpdate() {
    setAttr(this, 'role', 'list');
    setAttr(this, 'aria-label', this.label || null);
  }

  render() {
    return nothing;
  }
}
customElements.define('cd-list', CdList);

/**
 * One row. `heading` is its name and `description` the line under it; `status`
 * is a third line, for what is going on now; `icon` draws a glyph first; `value`
 * stands at the end. `start` (a template, such as a switch) comes before the
 * rest and `end` (badges) after the value; `graphic` (a template, a small
 * drawing such as a curve's shape) stands where the glyph would; with `thumb`
 * it sits in a small plate, a thumbnail (a device's drawing). `after` (a
 * template) comes after the row's link or button, outside it: a button that
 * acts on the row (Take back). A heading cut short shows in full as its
 * tooltip; `full-heading`, the whole name where `heading` is a short form of
 * it, is the heading's tooltip always. With `open`
 * the row is a button that sends `open` and shows a chevron; with `href` it is
 * a link to that address (an item of a list beside its detail); then `end` may
 * hold nothing that can be clicked. `selected` marks the item on show: the
 * link is the current page, the button says so too. With `toggle` as well as
 * `open` the button has no chevron and is pressed while `selected`: it shows
 * something of the row elsewhere on the page (a game's action on the keyboard).
 *
 * `tone`: "bad" marks the row (an alert that fired) and colours its status,
 * "warn" colours the status only. `dim` greys the name out (a thing that is
 * off). `value-tone`: "faint" greys the value, "bad" colours it.
 */
export class CdItem extends CdElement {
  static properties = {
    heading: {},
    fullHeading: { attribute: 'full-heading' },
    description: {},
    status: {},
    icon: {},
    value: {},
    valueTone: { attribute: 'value-tone' },
    tone: { reflect: true },
    dim: { type: Boolean, reflect: true },
    open: { type: Boolean },
    toggle: { type: Boolean, reflect: true },
    href: {},
    selected: { type: Boolean, reflect: true },
    start: { attribute: false },
    end: { attribute: false },
    graphic: { attribute: false },
    thumb: { type: Boolean, reflect: true },
    after: { attribute: false },
  };

  constructor() {
    super();
    this.heading = '';
    this.fullHeading = '';
    this.description = '';
    this.status = '';
    this.icon = '';
    this.value = '';
    /** @type {'' | 'faint' | 'bad'} */
    this.valueTone = '';
    /** @type {'' | 'warn' | 'bad'} */
    this.tone = '';
    this.dim = false;
    this.open = false;
    this.toggle = false;
    this.href = '';
    this.selected = false;
    /** @type {unknown} */
    this.start = null;
    /** @type {unknown} */
    this.end = null;
    /** @type {unknown} */
    this.graphic = null;
    this.thumb = false;
    /** @type {any} Any, since every element has an `after()` of its own, which this takes the place of. */
    this.after = null;
  }

  willUpdate() {
    setAttr(this, 'role', 'listitem');
  }

  render() {
    const body = html`${this.graphic ? html`<span class="kit-item-graphic" aria-hidden=${this.thumb ? 'true' : nothing}>${this.graphic}</span>`
      : this.icon ? html`<span class="kit-item-glyph">${icon(this.icon)}</span>` : nothing}
      <span class="kit-item-text"><span class="kit-item-heading" @pointerenter=${this.#fullName}>${this.heading}</span>${this.description
        ? html`<span class="kit-item-desc">${this.description}</span>` : nothing}${this.status
        ? html`<span class="kit-item-status">${this.status}</span>` : nothing}</span>
      ${this.value !== '' ? html`<span class=${this.valueTone ? `kit-item-value ${this.valueTone}` : 'kit-item-value'}>${this.value}</span>` : nothing}
      ${this.end ? html`<span class="kit-item-end">${this.end}</span>` : nothing}
      ${this.open && !this.toggle ? icon('chev', 'kit-item-chev') : nothing}`;
    const start = this.start ? html`<span class="kit-item-start">${this.start}</span>` : nothing;
    const after = this.after ? html`<span class="kit-item-after">${this.after}</span>` : nothing;
    if (this.href) return html`${start}<a class="kit-item-main" href=${this.href} aria-current=${this.selected ? 'page' : nothing}>${body}</a>${after}`;
    return html`${start}${this.open
      ? html`<button type="button" class="kit-item-main" aria-current=${this.selected && !this.toggle ? 'true' : nothing}
          aria-pressed=${this.toggle ? String(this.selected) : nothing} @click=${() => this.dispatchEvent(new Event('open'))}>${body}</button>`
      : html`<div class="kit-item-main">${body}</div>`}${after}`;
  }

  /** A heading cut short ("…"), or a short form of `full-heading`, shows in full as its tooltip. @param {PointerEvent} e */
  #fullName = (e) => {
    const el = /** @type {HTMLElement} */ (e.currentTarget);
    const full = String(this.fullHeading || this.heading);
    if (el.scrollWidth > el.clientWidth || full !== String(this.heading)) el.title = full;
    else el.removeAttribute('title');
  };

  /** @param {FocusOptions} [opts] */
  focus(opts) {
    /** @type {HTMLElement | null} */ (this.querySelector('.kit-item-main:is(button, a)'))?.focus(opts);
  }
}
customElements.define('cd-item', CdItem);

/**
 * A thing to choose in a dialog's list: a check box or a radio button, its name
 * with a line about it, and what stands at the end. The whole row is its label.
 * Rows go in <ul class="kit-picks">, one frame with a line between them.
 * @param {{ type?: 'checkbox' | 'radio', name?: string, value?: string, checked: boolean, disabled?: boolean, heading: unknown,
 *   description?: unknown, graphic?: unknown, end?: unknown, autofocus?: boolean, onChange: (checked: boolean) => void }} o
 */
export function pickRow({ type = 'checkbox', name = '', value = '', checked, disabled = false, heading, description = null, graphic = null, end = null, autofocus = false, onChange }) {
  return html`<li><label class="kit-pick">
    <input type=${type} name=${name || nothing} value=${value || nothing} .checked=${live(checked)} ?disabled=${disabled} ?autofocus=${autofocus}
      @change=${(/** @type {Event} */ e) => onChange(/** @type {HTMLInputElement} */ (e.target).checked)}>
    ${graphic ? html`<span class="kit-pick-graphic" aria-hidden="true">${graphic}</span>` : nothing}
    <span class="kit-pick-text"><span class="kit-pick-name">${heading}</span>${description ? html`<span class="kit-pick-sub">${description}</span>` : nothing}</span>
    ${end ? html`<span class="kit-pick-end">${end}</span>` : nothing}
  </label></li>`;
}
