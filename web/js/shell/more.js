// @ts-check
// The phone's More sheet (docs/develop/website-frame.md, "The frame"): the pages that aren't in
// the tab bar, under their sections, Modules and Settings, and the Now block.
// Loaded the first time More is pressed.

import { html } from '../base/lit.js';
import { on } from '../core.js';
import '../kit/sheet.js';
import './now.js';
import { footList, navLists } from './app.js';
import { navNow } from './state.js';
import { t } from './words.js';

/** @type {(HTMLElement & { show(): void, hide(): void, open: boolean, heading: string, body: unknown, modal: boolean }) | null} */
let sheet = null;
/** @type {(open: boolean) => void} */
let told = () => {};

/**
 * Opens the More sheet (closes it when it is open); `onState` hears when it opens
 * and closes.
 * @param {HTMLElement} _button  More, which the focus goes back to.
 * @param {(open: boolean) => void} onState
 */
export function openMore(_button, onState) {
  told = onState;
  if (!sheet) {
    sheet = /** @type {any} */ (document.createElement('cd-sheet'));
    const s = /** @type {NonNullable<typeof sheet>} */ (sheet);
    s.classList.add('shell-more');
    s.modal = true;
    s.heading = t('nav.morePages');
    s.body = () => html`<nav class="shell-more-pages" aria-label=${t('nav.pages')}>${navLists(navNow.value, { which: (p) => !p.tabBar, id: 'shell-more' })}${footList(navNow.value)}</nav><cd-now></cd-now>`;
    s.addEventListener('open', () => told(true));
    s.addEventListener('close', () => told(false));
    document.body.append(s);
    // A page opened from it: it closes.
    on('route', () => s.hide());
  }
  if (sheet.open) sheet.hide();
  else sheet.show();
}
