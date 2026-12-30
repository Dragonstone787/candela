// @ts-check
// <cd-help>: a "?" button that shows longer help in a popover, so help text stays
// out of the way until someone asks for it.

import { CdElement } from '../base/element.js';
import { html, render } from '../base/lit.js';
import { uid } from '../lib/util.js';
import { openPopover } from '../ui.js';
import { messages } from '../lib/i18n.js';

/** The words it shows, in one place for translations. */
const t = messages('shell.kit.help', {
  label: 'More information',
});

/**
 * The popover behaves like every popover of the website (ui.js, openPopover): it
 * takes the focus and is described by the text, so screen readers read it; Tab
 * stays inside; Escape or a click outside closes it and the focus goes back to
 * the button.
 *
 * `text` is a string or a list of paragraphs; `content` (a property) takes a
 * template instead. `label` names the button ("About limits").
 */
export class CdHelp extends CdElement {
  static properties = {
    label: {},
    text: {},
    content: { attribute: false },
  };

  constructor() {
    super();
    this.label = t('label');
    /** @type {string | string[]} */
    this.text = '';
    /** @type {unknown} */
    this.content = null;
    /** @type {(() => void) | null} */
    this.close = null;
  }

  disconnectedCallback() {
    super.disconnectedCallback();
    this.close?.();
  }

  /** Opens the popover, or closes it if it is open. */
  toggle() {
    const button = /** @type {HTMLButtonElement} */ (this.querySelector(':scope > button'));
    const body = document.createElement('div');
    body.className = 'tip-body';
    body.id = uid('tip');
    const paragraphs = Array.isArray(this.text) ? this.text : [this.text];
    render(this.content ?? paragraphs.map((t) => html`<p>${t}</p>`), body);
    const opened = openPopover(button, body, { cls: 'tip', label: this.label, onClose: () => { this.close = null; } });
    if (!opened) return;
    opened.pop.setAttribute('aria-describedby', body.id);
    this.close = opened.close;
  }

  render() {
    return html`<button type="button" class="help-btn" aria-label=${this.label} title=${this.label}
      aria-haspopup="dialog" aria-expanded="false" @click=${() => this.toggle()}>?</button>`;
  }
}
customElements.define('cd-help', CdHelp);
