// @ts-check
// <cd-command-palette>: search and actions (docs/develop/website-frame.md, "Search"), loaded
// when search first opens (shell/search.js). A modal dialog with a field and the
// results under it in groups, the best result alone on top and chosen, then the
// groups where their best hit ranks: the field controls the list (a combo box), ↑ and
// ↓ move, Enter opens, Ctrl+Enter opens beside (a new window), Ctrl+C copies a
// reading's value (its row's Copy button too), Esc closes,
// Ctrl+F closes it for the browser's find in the page (shell/search.js). With
// nothing typed it shows the recent picks and the pages. On a phone it fills
// the screen.
//
// The page a result opens loads while it is the chosen one (core.js,
// preloadPage): the focus stays in the field, so pointing at links can't.

import { CdElement, icon } from '../base/element.js';
import { html, live, nothing, repeat } from '../base/lit.js';
import { preloadPage, storage, toast } from '../core.js';
import { uid } from '../lib/util.js';
import { find, remember } from '../lib/search.js';
import { arrange, collectItems, groupLabel, itemId } from './search.js';
import './providers.js';
import { t } from './words.js';

/** Results per group while something is typed, and the recent picks kept. */
const PER_GROUP = 8;
const RECENT = 'search.recent';

/** @typedef {import('./search.js').SearchItem} SearchItem */

/**
 * Scrolls the element with id `id` into view once the page shows it (within a
 * few seconds), and flashes it.
 * @param {string} id
 */
function reveal(id) {
  const until = Date.now() + 4000;
  const look = () => {
    const el = document.getElementById(id);
    if (!el) {
      if (Date.now() < until) setTimeout(look, 100);
      return;
    }
    el.scrollIntoView({ block: 'center', behavior: matchMedia('(prefers-reduced-motion: reduce)').matches ? 'auto' : 'smooth' });
    el.classList.remove('shell-flash');
    void el.offsetWidth;
    el.classList.add('shell-flash');
    setTimeout(() => el.classList.remove('shell-flash'), 1600);
  };
  look();
}

/** Copies `text`; whether it could. @param {string} text */
async function copy(text) {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    // No clipboard here (not https): the old way, from a hidden field.
    const ta = document.createElement('textarea');
    ta.value = text;
    ta.style.cssText = 'position:fixed;left:-9999px;opacity:0';
    document.body.append(ta);
    ta.select();
    let ok = false;
    try { ok = document.execCommand('copy'); } catch { /* not allowed */ }
    ta.remove();
    return ok;
  }
}

/** The recent picks, newest first (what they showed, to show them before their provider answers). @returns {SearchItem[]} */
function recentPicks() {
  const list = storage.get(RECENT, []);
  return Array.isArray(list) ? list.filter((i) => i && typeof i.title === 'string' && typeof i.id === 'string') : [];
}

export class CdCommandPalette extends CdElement {
  static properties = {
    query: { state: true },
    active: { state: true },
    items: { state: true },
  };

  #id = uid('cp');
  /** @type {Element | null} */
  #returnFocus = null;
  /** Counts the openings: a provider that answers late adds to its own only. */
  #round = 0;
  /** The results on show, in their groups, and in one list. */
  #groups = /** @type {{ group: string, label: string, items: SearchItem[] }[]} */ ([]);
  /** @type {SearchItem[]} */
  #flat = [];
  /** The page loaded ahead last, and the wait before the next (typing changes the first result often). */
  #ahead = '';
  #aheadTimer = 0;

  constructor() {
    super();
    this.query = '';
    this.active = 0;
    /** @type {SearchItem[]} */
    this.items = [];
  }

  connectedCallback() {
    super.connectedCallback();
    this.dataset.part = 'command-palette';
  }

  get #dialog() { return /** @type {HTMLDialogElement | null} */ (this.querySelector('dialog')); }
  get #field() { return /** @type {HTMLInputElement | null} */ (this.querySelector('input')); }

  /** Opens it, with `text` typed. @param {string} text */
  async open(text) {
    this.query = text;
    this.active = 0;
    const round = ++this.#round;
    this.items = collectItems((more) => {
      if (round === this.#round && more.length) this.items = [...this.items, ...more];
    });
    await this.updateComplete;
    const dlg = this.#dialog;
    if (!dlg || dlg.open) { this.#field?.focus(); return; }
    this.#returnFocus = document.activeElement;
    dlg.showModal();
    this.#field?.focus();
    this.#field?.select();
  }

  close() {
    const dlg = this.#dialog;
    if (dlg?.open) dlg.close();
  }

  /**
   * The focus goes back where it was, unless it already went somewhere else:
   * the close event comes a task after the dialog closed, by when a click or a
   * script may have focused something, which keeps it.
   */
  #closed() {
    const back = this.#returnFocus;
    this.#returnFocus = null;
    const now = document.activeElement;
    const lost = !now || now === document.body || this.contains(now);
    if (lost && back instanceof HTMLElement && back.isConnected && back !== now) back.focus({ preventScroll: true });
  }

  /** The results on show, in their groups. @returns {{ group: string, label: string, items: SearchItem[] }[]} */
  get groups() {
    const q = this.query.trim();
    if (!q) {
      const ids = new Set();
      const recent = recentPicks().map((r) => this.items.find((i) => itemId(i) === r.id) ?? (r.href ? r : null)).filter((i) => i && !ids.has(itemId(i)) && ids.add(itemId(i)));
      const pages = this.items.filter((i) => i.group === 'pages' && i.shortcut && !ids.has(itemId(i)));
      return [
        ...(recent.length ? [{ group: 'recent', label: t('search.recent'), items: /** @type {SearchItem[]} */ (recent) }] : []),
        { group: 'pages', label: groupLabel('pages'), items: pages },
      ].filter((g) => g.items.length);
    }
    return arrange(find(this.items, q, 200), PER_GROUP).map((g) => ({ ...g, label: groupLabel(g.group) }));
  }

  willUpdate() {
    this.#groups = this.groups;
    this.#flat = this.#groups.flatMap((g) => g.items);
    if (this.active >= this.#flat.length) this.active = Math.max(0, this.#flat.length - 1);
  }

  /** The chosen result's page loads ahead, a moment after it became the chosen one. */
  updated() {
    const href = this.#flat[this.active]?.href;
    clearTimeout(this.#aheadTimer);
    if (!href || href === this.#ahead) return;
    this.#aheadTimer = window.setTimeout(() => {
      this.#ahead = href;
      preloadPage(href);
    }, 120);
  }

  /** @param {number} i */
  #optionId(i) { return `${this.#id}-o${i}`; }

  /** The chosen result moves to `i`, into view (its page loads ahead: updated()). @param {number} i @param {SearchItem[]} flat */
  #move(i, flat) {
    if (!flat.length) return;
    this.active = (i + flat.length) % flat.length;
    this.updateComplete.then(() => this.querySelector(`#${CSS.escape(this.#optionId(this.active))}`)?.scrollIntoView({ block: 'nearest' }));
  }

  /** Opens or runs `item`. @param {SearchItem | undefined} item @param {boolean} beside */
  #pick(item, beside) {
    if (!item) return;
    if (item.href || item.run) {
      const keep = item.run ? { id: itemId(item), title: item.title } : { id: itemId(item), title: item.title, sub: item.sub, href: item.href, icon: item.icon, group: item.group };
      const recent = recentPicks();
      const ids = remember(recent.map((r) => r.id), keep.id);
      storage.set(RECENT, ids.map((id) => (id === keep.id ? keep : recent.find((r) => r.id === id))).filter(Boolean));
    }
    this.close();
    if (item.run) {
      item.run();
      return;
    }
    if (!item.href) return;
    if (beside) {
      window.open(new URL(item.href, location.href).href, '_blank', 'noopener');
      return;
    }
    if (location.hash !== item.href) location.hash = item.href;
    if (item.reveal) reveal(item.reveal);
  }

  /** Copies a result's value (a reading's), and says so. @param {SearchItem} item */
  async #copy(item) {
    if (!item.copy) return;
    const ok = await copy(item.copy);
    toast(ok ? t('search.copied', { value: item.copy }) : t('search.notCopied'), { kind: ok ? 'ok' : 'error', timeout: 1800 });
  }

  /** @param {KeyboardEvent} e @param {SearchItem[]} flat */
  #key(e, flat) {
    // Ctrl+C with nothing selected in the field: the chosen result's value.
    const field = /** @type {HTMLInputElement} */ (e.target);
    if ((e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey && e.key.toLowerCase() === 'c' && field.selectionStart === field.selectionEnd && flat[this.active]?.copy) {
      e.preventDefault();
      this.#copy(flat[this.active]);
      return;
    }
    const steps = /** @type {Record<string, number>} */ ({ ArrowDown: 1, ArrowUp: -1, PageDown: 5, PageUp: -5 });
    if (e.key in steps) {
      e.preventDefault();
      this.#move(this.active + steps[e.key], flat);
    } else if (e.key === 'Enter') {
      e.preventDefault();
      this.#pick(flat[this.active], e.ctrlKey || e.metaKey);
    }
  }

  render() {
    const groups = this.#groups;
    const flat = this.#flat;
    const listId = `${this.#id}-list`;
    const q = this.query.trim();
    let n = -1;
    return html`<dialog class="shell-palette" aria-label=${t('search.button')} @close=${() => this.#closed()}
      @click=${(/** @type {MouseEvent} */ e) => { if (e.target === e.currentTarget) this.close(); }}>
      <div class="shell-palette-box">
        <div class="shell-palette-field">${icon('search')}
          <input type="text" role="combobox" aria-expanded="true" aria-controls=${listId} aria-autocomplete="list"
            aria-activedescendant=${flat.length ? this.#optionId(this.active) : nothing} aria-label=${t('search.open')}
            placeholder=${t('search.placeholder')} autocomplete="off" spellcheck="false" .value=${live(this.query)}
            @input=${(/** @type {InputEvent} */ e) => { this.query = /** @type {HTMLInputElement} */ (e.target).value; this.active = 0; }}
            @keydown=${(/** @type {KeyboardEvent} */ e) => this.#key(e, flat)}>
          <button type="button" class="icon-btn shell-palette-close" aria-label=${t('nav.close')} @click=${() => this.close()}>${icon('x')}</button>
        </div>
        <div class="shell-palette-list" id=${listId} role="listbox" aria-label=${t('search.results')}>
          ${repeat(groups, (g) => g.group, (g) => html`<div role="group" aria-labelledby=${`${this.#id}-g-${g.group}`}>
            <div class="shell-palette-group" id=${`${this.#id}-g-${g.group}`}>${g.label}</div>
            ${g.items.map((item) => {
              const i = ++n;
              return html`<div class="shell-palette-item" role="option" id=${this.#optionId(i)} aria-selected=${String(i === this.active)}
                @click=${(/** @type {MouseEvent} */ e) => this.#pick(item, e.ctrlKey || e.metaKey)}
                @pointermove=${() => { if (this.active !== i) this.#move(i, flat); }}>
                ${icon(item.icon || (item.run ? 'bolt' : 'chev'))}
                <span class="shell-palette-text"><span class="shell-palette-title">${item.title}</span>${item.sub
                  ? html`<span class="shell-palette-sub">${item.sub}</span>` : nothing}</span>
                ${item.shortcut ? html`<kbd class="shell-palette-keys">${item.shortcut}</kbd>` : nothing}
                ${item.copy ? html`<button type="button" class="icon-btn sm shell-palette-copy" tabindex="-1" aria-label=${t('search.copyValue')} title=${t('search.copyValue')}
                  @click=${(/** @type {MouseEvent} */ e) => { e.stopPropagation(); this.#copy(item); }}>${icon('copy')}</button>` : nothing}
              </div>`;
            })}
          </div>`)}
        </div>
        ${q && !flat.length ? html`<p class="shell-palette-empty">${t('search.none', { text: q })}</p>` : nothing}
        <p class="vh" role="status">${q ? t('search.count', { n: flat.length }) : ''}</p>
        <div class="shell-palette-foot" aria-hidden="true">
          <span><kbd>↑</kbd><kbd>↓</kbd> ${t('search.keyMove')}</span>
          <span><kbd>${t('key.enter')}</kbd> ${t('search.keyOpen')}</span>
          <span><kbd>${t('key.ctrl')}</kbd><kbd>${t('key.enter')}</kbd> ${t('search.keyBeside')}</span>
          <span><kbd>${t('key.esc')}</kbd> ${t('search.keyClose')}</span>
          <span><kbd>${t('key.ctrl')}</kbd><kbd>F</kbd> ${t('search.keyFind')}</span>
          ${flat[this.active]?.copy ? html`<span><kbd>${t('key.ctrl')}</kbd><kbd>C</kbd> ${t('search.keyCopy')}</span>` : nothing}
        </div>
      </div>
    </dialog>`;
  }
}
customElements.define('cd-command-palette', CdCommandPalette);

/** @type {CdCommandPalette | null} */
let palette = null;

/** Opens the palette (one, in <body>), with `text` typed. @param {string} [text] */
export function openPalette(text = '') {
  if (!palette) {
    palette = /** @type {CdCommandPalette} */ (document.createElement('cd-command-palette'));
    document.body.append(palette);
  }
  return palette.open(text);
}

/** Closes the palette, if it is open. */
export function closePalette() {
  palette?.close();
}
