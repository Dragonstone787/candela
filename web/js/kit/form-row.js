// @ts-check
// <cd-form-row>: a row of a <cd-form> for a control that is no kit control.

import { CdControl } from './control.js';

/**
 * `content` (a template or a node) goes in the second column, the label in the
 * first. Give `control-id` the id of the field inside, so the label names it
 * and a click on it focuses the field. With `group` the content is a group of
 * controls: the label is no <label>, and names the group instead.
 */
export class CdFormRow extends CdControl {
  static properties = {
    content: { attribute: false },
    group: { type: Boolean },
  };

  constructor() {
    super();
    this.layout = /** @type {const} */ ('row');
    /** @type {unknown} */
    this.content = null;
    this.group = false;
  }

  updated() {
    if (!this.group) return;
    const el = this.querySelector(':scope > .ctl > :first-child');
    if (!el || el.matches('.help, .field-error')) return;
    if (!el.hasAttribute('role')) el.setAttribute('role', 'group');
    if (this.label) el.setAttribute('aria-label', this.label);
  }

  render() {
    return this.frame(this.content, { labelFor: !this.group });
  }
}
customElements.define('cd-form-row', CdFormRow);
