// The event picker of "Add a reaction": what can happen, in words and in groups
// (a game's events, the readings' signal events, other events), searchable, in
// a popover by the button. Resolves with the event picked (its name, or one of
// the groups' own values such as "__new_rule"), or null.

import { clamp } from '../lib/util.js';
import { h, icon } from '../core.js';
import { openPopover } from '../ui.js';
import { messages } from '../lib/i18n.js';

const tr = messages('lighting.event-picker', {
  whenThisHappens: 'When this happens',
  searchEvents: 'Search events',
  noEventMatchesAnEvent: 'No event matches. “An event by its name…” takes any name.',
});

/**
 * @typedef {{ value: string, label: string, detail?: string, icon?: string, ready?: boolean }} EventItem
 *   Items whose value starts with "__" stand for something to do and stay when
 *   searching, unless `ready` (a ready-made event such as "On the beat").
 * @typedef {{ label: string, items: EventItem[] }} EventGroup
 */

/**
 * @param {HTMLElement} anchor
 * @param {{ groups: EventGroup[], title?: string }} o
 * @returns {Promise<string | null>}
 */
export function openEventPicker(anchor, { groups, title = tr('whenThisHappens') }) {
  return new Promise((resolve) => {
    let result = null;
    const search = h('input', { type: 'search', placeholder: tr('searchEvents'), 'aria-label': tr('searchEvents'), autocomplete: 'off', spellcheck: 'false' });
    const list = h('div', { class: 'evp-list', role: 'listbox', 'aria-label': title });
    /** @type {{ el: HTMLButtonElement, text: string, group: HTMLElement }[]} */
    const items = [];
    for (const g of groups) {
      const head = h('div', { class: 'evp-group', role: 'presentation' }, g.label);
      list.append(head);
      for (const it of g.items) {
        const b = /** @type {HTMLButtonElement} */ (h('button', { type: 'button', class: 'evp-item', role: 'option', 'aria-selected': 'false', dataset: { value: it.value, ...(it.value.startsWith('__') && !it.ready ? { always: '' } : {}) }, onclick: () => { result = it.value; pop?.close(); } },
          it.icon ? icon(it.icon) : null,
          h('span', { class: 'evp-text' }, h('span', { class: 'evp-name' }, it.label), it.detail ? h('span', { class: 'evp-detail' }, it.detail) : null)));
        items.push({ el: b, text: `${it.label} ${it.detail || ''} ${g.label}`.toLowerCase(), group: head });
        list.append(b);
      }
    }
    const none = h('p', { class: 'help', hidden: true }, tr('noEventMatchesAnEvent'));
    search.addEventListener('input', () => {
      const q = search.value.trim().toLowerCase();
      for (const it of items) it.el.hidden = !!q && !it.text.includes(q) && it.el.dataset.always === undefined;
      for (const head of list.querySelectorAll('.evp-group')) {
        /** @type {HTMLElement} */ (head).hidden = !items.some((it) => it.group === head && !it.el.hidden);
      }
      none.hidden = items.some((it) => !it.el.hidden && it.el.dataset.always === undefined);
    });
    const shown = () => items.filter((it) => !it.el.hidden).map((it) => it.el);
    search.addEventListener('keydown', (e) => {
      if (e.key === 'ArrowDown') { e.preventDefault(); shown()[0]?.focus(); }
      if (e.key === 'Enter') { const first = shown()[0]; if (first) { e.preventDefault(); first.click(); } }
    });
    list.addEventListener('keydown', (e) => {
      const all = shown();
      const i = all.indexOf(/** @type {HTMLButtonElement} */ (document.activeElement));
      if (i < 0) return;
      const j = { ArrowDown: i + 1, ArrowUp: i - 1, Home: 0, End: all.length - 1 }[e.key];
      if (j === undefined) return;
      e.preventDefault();
      if (j < 0) { search.focus(); return; }
      all[clamp(j, 0, all.length - 1)]?.focus();
    });
    const body = h('div', { class: 'evp', 'data-part': 'event-picker' }, h('p', { class: 'evp-title' }, title), h('label', { class: 'search' }, icon('search'), search), list, none);
    const pop = openPopover(anchor, body, { cls: 'evp-pop', label: title, onClose: () => resolve(result) });
    if (!pop) resolve(null);
    else search.focus();
  });
}
