// @ts-check
// <cd-steps>: the steps of a job and where it stands: an install's download,
// check, the Windows prompt and the install itself. A step that failed says
// what went wrong.
//
//   <cd-steps label="Install steps" .steps=${[
//     { key: 'download', label: 'Download', state: 'done' },
//     { key: 'check', label: 'Check', state: 'failed', detail: 'The signature doesn’t match.' },
//     { key: 'install', label: 'Install', state: 'next' },
//   ]}></cd-steps>
//
// API
// - `steps`: `{ key, label, state, detail? }`. `state`: "done", "now", "next" or
//   "failed"; `detail`: a line under the step (how far it is, what went wrong).
//   lib/installs.js's jobSteps() gives an install's.
// - `label`: what the list is, for screen readers ("Install steps").
// - In a row when there is room, one under the other when it is narrow.
//
// Screen readers hear an ordered list; the step on now is aria-current="step",
// and a step done or failed says so after its name.

import { CdElement, icon } from '../base/element.js';
import { html, nothing, repeat } from '../base/lit.js';
import { messages } from '../lib/i18n.js';

/** The words it says, in one place for translations. */
const t = messages('shell.kit.steps', {
  label: 'Steps',
  done: 'done',
  failed: 'failed',
});

/** @typedef {{ key: string, label: string, state: 'done' | 'now' | 'next' | 'failed', detail?: string }} Step */

export class CdSteps extends CdElement {
  static properties = {
    steps: { attribute: false },
    label: {},
  };

  constructor() {
    super();
    /** @type {Step[]} */
    this.steps = [];
    this.label = t('label');
  }

  /** @param {Step} s @param {number} n */
  #mark(s, n) {
    if (s.state === 'done') return icon('check');
    if (s.state === 'failed') return icon('x');
    return html`<span aria-hidden="true">${s.state === 'now' ? '' : n}</span>`;
  }

  render() {
    return html`<ol class="kit-steps" aria-label=${this.label || t('label')}>${repeat(this.steps ?? [], (s) => s.key, (s, i) => {
      const said = s.state === 'done' ? t('done') : s.state === 'failed' ? t('failed') : '';
      return html`<li class="kit-step" data-state=${s.state} aria-current=${s.state === 'now' ? 'step' : nothing}>
        <span class="kit-step-mark">${this.#mark(s, i + 1)}</span>
        <span class="kit-step-text"><span class="kit-step-label">${s.label}${said && s.state !== 'now' ? html`<span class="vh">, ${said}</span>` : nothing}</span>${s.detail
          ? html`<span class="kit-step-detail">${s.detail}</span>` : nothing}</span>
      </li>`;
    })}</ol>`;
  }
}
customElements.define('cd-steps', CdSteps);
