// @ts-check
// What the Settings page's tabs are built of (docs/develop/website-frame.md, "The Settings page"):
// a board of cards of equal width, each with rows of one line (<cd-setting-row
// dense>), Apply and Cancel in a card's head while a change of its rows waits,
// and the controls such a row has: a switch, a value, a link that shows a state
// and opens its side sheet. A tab's modules give functions that draw their rows;
// the page's element draws them all (pages/settings.js), so what they read
// (store.js, source.js) draws them again.

import { icon } from '../../base/element.js';
import { html, nothing } from '../../base/lit.js';
import { jsonErrorText } from '../../lib/format.js';
import { maskPrivate } from '../../lib/private.js';
import { messages } from '../../lib/i18n.js';
import { toast } from '../../kit/toast.js';
import '../../kit/card.js';
import '../../kit/input.js';
import '../../kit/number.js';
import { blurred, privateText } from '../../kit/secret.js';
import '../../kit/setting-row.js';
import '../../kit/switch.js';
import '../../kit/button.js';
import {
  GROUPS, t as words, applying, apply, cancel, effectiveText, here, rowState, setSetting, stage, value, waiting, waitingGroup,
} from './store.js';

const t = messages('settings.board', {
  apply: 'Apply',
  applying: 'Applying…',
  cancel: 'Cancel',
  switchOn: '{heading}: on',
  switchOff: '{heading}: off',
  changed: '{heading} changed',
  asJson: '{heading}, as JSON',
  jsonError: '{heading}: {error}',
  opens: '{heading}: {text}',
});

/**
 * A card of rows.
 * @param {string} heading @param {unknown} rows
 * @param {{ id?: string, help?: string, actions?: unknown }} [o]
 */
export const boardCard = (heading, rows, { id = '', help = '', actions = null } = {}) => html`<cd-card flush level="2" data-part="card" id=${id || nothing}
  heading=${heading} help=${help} .actions=${actions === nothing ? null : actions}>${rows}</cd-card>`;

/**
 * Apply and Cancel in a card's head, while a change of its rows waits: what Apply
 * restarts stands beside them, so no row moves.
 * @param {string} text @param {boolean} busy @param {() => unknown} go @param {() => unknown} back
 */
export const headApply = (text, busy, go, back) => html`<span class="st-apply" data-role="apply"><span class="st-apply-text" role="status" title=${text}>${text}</span>
  <cd-button small primary label=${t('apply')} busy-label=${t('applying')} ?busy=${busy} @click=${go}></cd-button>
  <cd-button small ghost label=${t('cancel')} ?disabled=${busy} @click=${back}></cd-button></span>`;

/** The same for a group of /api/settings (store.js, GROUPS). @param {string} group */
export const groupApply = (group) => (waiting.value[group]
  ? headApply(GROUPS[group].restarts, applying.value === group, () => apply(group), () => cancel(group)) : nothing);

/**
 * A value in a row's control column, cut with an ellipsis (its title has it whole,
 * but for what is private in it: `secrets` names more than kit/secret.js finds).
 * @param {string} text @param {{ tone?: '' | 'ok' | 'warn' | 'bad', dim?: boolean, live?: boolean, secrets?: unknown[] }} [o]
 */
export const val = (text, { tone = '', dim = false, live = false, secrets } = {}) => html`<span class=${`st-val${dim ? ' dim' : ''}`} role=${live ? 'status' : nothing} data-tone=${tone || nothing} title=${maskPrivate(text, secrets)}>${privateText(text, secrets)}</span>`;

/** A path or a name in a row, in the code font, cut with an ellipsis. @param {string} text */
export const codeOf = (text) => html`<code class="settings-code st-cut" title=${maskPrivate(text)}>${privateText(text)}</code>`;

/** Set by a click on a row that opens a sheet: that row needn't be marked then. */
export const opened = { byClick: false };

/**
 * A row's control that shows its state and opens its side sheet (or a page).
 * @param {string} href @param {string} heading  The row's name, said before the state.
 * @param {string} text @param {{ tone?: '' | 'ok' | 'warn' | 'bad' | 'accent' }} [o]
 */
export const opener = (href, heading, text, { tone = '' } = {}) => html`<a class="st-open" href=${href} aria-label=${t('opens', { heading, text: maskPrivate(text) })} title=${maskPrivate(text)}
  @click=${() => { opened.byClick = true; }}>${tone ? html`<i class="st-dot" data-tone=${tone}></i>` : nothing}<span>${blurred(text)}</span>${icon('chev')}</a>`;

/**
 * @typedef {object} RowOptions
 * @property {string} id  The row's id in search-index.js; its element is `#setting-<id>`.
 * @property {string} heading  As it is in search-index.js.
 * @property {string} [help]  Longer help, behind "?".
 * @property {unknown} [content]  The control.
 * @property {string} [aside]  A short remark after the control, cut with a title.
 * @property {'' | 'ok' | 'warn' | 'bad'} [tone]  The remark's colour.
 * @property {unknown[]} [secrets]  What is private in the remark, besides what kit/secret.js finds.
 * @property {unknown} [below]  More under the row, the whole row wide.
 * @property {boolean} [stack]  The control under the name.
 * @property {boolean} [anywhere]  It can be changed from another computer too.
 * @property {boolean} [waits]  Its change waits for the Apply of a part with its own API (Home Assistant's).
 * @property {string} [restarts]  What that Apply restarts.
 */

/**
 * A setting's row: its name, its control, its state (saving, saved, not saved),
 * a dot while its change waits for Apply, and why it is disabled on another
 * computer.
 * @param {RowOptions} o
 */
export function row(o) {
  const st = rowState(o.id);
  const group = waitingGroup(o.id);
  const waits = !!o.waits || !!group;
  return html`<cd-setting-row ?dense=${!o.stack} ?stack=${!!o.stack} id=${`setting-${o.id}`} heading=${o.heading} help=${o.help ?? ''}
    .content=${html`${o.content ?? nothing}${o.aside ? html`<span class="st-aside" data-tone=${o.tone || nothing} title=${maskPrivate(o.aside, o.secrets)}>${privateText(o.aside, o.secrets)}</span>` : nothing}`}
    .below=${o.below ?? null} state=${st.state} message=${st.message}
    ?pending=${waits && !o.stack} restarts=${o.restarts ?? GROUPS[group]?.restarts ?? ''}
    locked=${o.anywhere || here() ? nothing : words('locked')}></cd-setting-row>`;
}

/**
 * A row with a switch for an on/off setting of /api/settings: saved at once with
 * Undo, or waiting for Apply when it is in a `group` (store.js, GROUPS).
 * @param {RowOptions & { path: string[], group?: string, said?: (on: boolean) => string, fallback?: boolean, after?: () => unknown }} o
 *   `after`: called once a change (or its Undo) is saved.
 */
export function switchRow(o) {
  const on = value(o.path) ?? o.fallback ?? false;
  const change = (/** @type {boolean} */ v) => (o.group
    ? stage(o.group, o.id, o.path, v)
    : setSetting(o.id, o.path, v, { said: o.said ?? ((x) => t(x ? 'switchOn' : 'switchOff', { heading: o.heading })), after: o.after }));
  return row({
    ...o,
    aside: o.aside || (o.path.length === 1 ? effectiveText(o.path[0]) : ''),
    content: html`<cd-switch label=${o.heading} hide-label .checked=${!!on} ?disabled=${!o.anywhere && !here()}
      @change=${(/** @type {Event} */ e) => change(/** @type {HTMLInputElement} */ (e.currentTarget).checked)}></cd-switch>${o.content ?? nothing}`,
  });
}

/**
 * A row for a setting this page doesn't know (from a newer service), by the type
 * of its value: a switch, a number, a text field, or its JSON. Saved at once, or
 * waiting for Apply in a `group`.
 * @param {{ id: string, heading: string, path: string[], group?: string }} o
 */
export function valueRow({ id, heading, path, group }) {
  const v = value(path);
  if (typeof v === 'boolean') return switchRow({ id, heading, path, group });
  const off = !here();
  const set = (/** @type {unknown} */ x) => (group ? stage(group, id, path, x) : setSetting(id, path, x, { said: () => t('changed', { heading }) }));
  if (typeof v === 'number') {
    return row({
      id, heading,
      content: html`<cd-number label=${heading} hide-label .value=${v} ?disabled=${off}
        @change=${(/** @type {Event} */ e) => set(/** @type {any} */ (e.currentTarget).value)}></cd-number>`,
    });
  }
  if (typeof v === 'string' || v == null) {
    return row({
      id, heading,
      content: html`<cd-input class="grow" label=${heading} hide-label nullable private="parts" .value=${v ?? ''} placeholder=${words('notSet')} ?disabled=${off}
        @change=${(/** @type {Event} */ e) => set(/** @type {any} */ (e.currentTarget).value)}></cd-input>`,
    });
  }
  const text = JSON.stringify(v, null, 2);
  return row({
    id, heading, stack: true,
    content: html`<textarea class="settings-json" rows="4" spellcheck="false" aria-label=${t('asJson', { heading })} .value=${text} ?disabled=${off}
      @change=${(/** @type {Event} */ e) => {
        const ta = /** @type {HTMLTextAreaElement} */ (e.currentTarget);
        try {
          const parsed = JSON.parse(ta.value);
          ta.removeAttribute('aria-invalid');
          set(parsed);
        } catch (err) {
          ta.setAttribute('aria-invalid', 'true');
          toast(t('jsonError', { heading, error: jsonErrorText(err, ta.value).text }), { kind: 'error' });
        }
      }}></textarea>`,
  });
}
