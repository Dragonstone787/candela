// @ts-check
// Cards and rows of settings as the Audio page draws them (docs/develop/website-kit.md, "Layout",
// "Settings form"): cards flowing into columns, a row for each setting with its state, the notes
// such a page starts with; and what the Settings page uses too: a copy button, a link out and the
// note about the translation. Settings' own rows and cards are board.js's.

import { html, nothing } from '../../base/lit.js';
import { catalogue, messages } from '../../lib/i18n.js';
import { toast } from '../../kit/toast.js';
import '../../kit/card.js';
import '../../kit/input.js';
import '../../kit/number.js';
import '../../kit/display.js';
import '../../kit/layout.js';
import '../../kit/setting-row.js';
import '../../kit/switch.js';
import '../../kit/button.js';
import { t as words, here, rowState, settings, settingsError } from './store.js';

/** Where corrections to a translation go. */
const TRANSLATION_ISSUES = 'https://github.com/Dragonstone787/candela/issues';

const t = messages('settings.translation', {
  note: 'This translation was made with AI and may contain mistakes. Corrections are welcome.',
  link: 'Suggest a correction',
});

/**
 * That the language on show was translated with AI, in it and in English (for
 * one who reads the translation's mistakes better in English), with where
 * corrections go. At the top of Settings and under the language setting, while
 * such a language shows.
 */
export function translationNote() {
  const english = catalogue()['settings.translation'].note;
  const note = t('note');
  return html`<cd-note class="settings-translation" icon="info" title=${english}
    .text=${html`${note} <a href=${TRANSLATION_ISSUES} target="_blank" rel="noopener noreferrer">${t('link')}</a>${note === english
      ? nothing : html`<span class="settings-translation-en" lang="en">${english}</span>`}`}></cd-note>`;
}

/**
 * The cards of a category, flowing into columns at least 520 px wide and packed
 * so cards of different heights leave no holes; one column stops at 880 px.
 * @param {unknown} content  <cd-card>s; one marked `wide` spans every column.
 */
export const cards = (content) => html`<cd-grid pack min="520px" class="settings-cards">${content}</cd-grid>`;

/**
 * A card of setting rows: no padding, the rows draw their own. Its heading is
 * level 3, under a category's; `level: 2` on a page whose cards stand under its
 * title (the Audio page's tabs).
 * @param {string} heading @param {unknown} rows
 * @param {{ hint?: string, help?: string, actions?: unknown, wide?: boolean, id?: string, level?: 2 | 3 }} [opts]
 */
export const card = (heading, rows, { hint = '', help = '', actions = null, wide = false, id = '', level = 3 } = {}) => html`<cd-card flush level=${level} data-part="card"
  class=${wide ? 'settings-wide' : nothing} id=${id || nothing} heading=${heading} hint=${hint} help=${help} .actions=${actions}>${rows}</cd-card>`;

/**
 * @typedef {object} RowOptions
 * @property {string} id  The row's id in search-index.js; its element is `#setting-<id>`.
 * @property {string} heading
 * @property {unknown} [description]  Text or a template.
 * @property {string} [help]  Longer help, behind "?".
 * @property {unknown} [content]  The control.
 * @property {unknown} [below]  More under the row, the whole row wide.
 * @property {boolean} [stack]  The control under the text at any width.
 * @property {boolean} [anywhere]  It can be changed from another computer too.
 */

/**
 * A setting's row, with its state (saving, saved, not saved) and why it is
 * disabled on another computer.
 * @param {RowOptions} o
 */
export function settingRow(o) {
  const st = rowState(o.id);
  return html`<cd-setting-row id=${`setting-${o.id}`} heading=${o.heading} .description=${o.description ?? ''} help=${o.help ?? ''}
    .content=${o.content ?? nothing} .below=${o.below ?? null} ?stack=${!!o.stack}
    state=${st.state} message=${st.message} locked=${o.anywhere || here() ? nothing : words('locked')}></cd-setting-row>`;
}

/**
 * What a category shows before its cards: why the settings didn't load, and on
 * another computer why most of them are disabled.
 * @param {{ thisPcOnly?: boolean }} [opts]
 */
export function categoryNotes({ thisPcOnly = true } = {}) {
  const error = settingsError.value;
  return html`${error && !settings.value ? html`<cd-note tone="bad" live heading=${words('couldntLoad')} text=${error}></cd-note>` : nothing}${thisPcOnly && !here()
    ? html`<cd-note text=${words('lockedNote')}></cd-note>` : nothing}`;
}

/** A note for a part the service is too old for. @param {string} what */
export const olderNote = (what) => html`<cd-note text=${words('older', { what })}></cd-note>`;

/**
 * Copies `text`, and says so in a toast.
 * @param {string} text @param {string} done
 */
export async function copy(text, done) {
  let ok;
  try {
    await navigator.clipboard.writeText(text);
    ok = true;
  } catch {
    // Without the clipboard API (a page from another computer over http).
    const ta = document.createElement('textarea');
    ta.value = text;
    ta.style.position = 'fixed';
    ta.style.opacity = '0';
    document.body.append(ta);
    ta.select();
    try { ok = document.execCommand('copy'); } catch { ok = false; }
    ta.remove();
  }
  toast(ok ? done : words('couldntCopy'), { kind: ok ? 'ok' : 'error', timeout: ok ? 1600 : undefined });
}

/** A small Copy button. @param {string} text @param {string} done @param {string} [label] */
export const copyButton = (text, done, label = words('copy')) => html`<cd-button small icon="copy" label=${label}
  ?disabled=${!text} @click=${() => copy(text, done)}></cd-button>`;

/**
 * A small button to a page outside Candela (a maker's download page), opened in
 * a tab of its own.
 * @param {string} url @param {string} label @param {{ ghost?: boolean }} [opts]
 */
export const outsideLink = (url, label, { ghost = true } = {}) => html`<cd-button small ?ghost=${ghost} icon="external" label=${label} href=${url}
  @click=${(/** @type {Event} */ e) => { e.preventDefault(); window.open(url, '_blank', 'noopener,noreferrer'); }}></cd-button>`;
