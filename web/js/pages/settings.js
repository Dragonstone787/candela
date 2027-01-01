// @ts-check
// Settings (docs/develop/website-frame.md, "The Settings page"): seven tabs in the page head, with
// a search beside them, and each tab a board of cards that fits one screen. A row is
// one line (kit/setting-row.js, `dense`); what is long (a list, a log, a theme's
// colours) opens in a side sheet over the page's end, and its row says how it
// stands.
//
// Addresses: `#/settings/<category>` opens a tab, `#/settings/<category>/<row>`
// also scrolls to a row and marks it, or opens the side sheet the row stands for or
// is in (search-index.js lists them all). Older addresses lead to where their row
// is now, also when that is another page.
//
// Each tab is a module of its own in settings/, loaded the first time it opens or
// when the pointer rests on its tab. General (what `#/settings` shows) loads
// with the page, and Appearance right after the page's first frame, so that a
// pointer resting on the page's link loads them too (plan 10.8). A tab asks the
// service only for what it shows, and a sheet only while it is open
// (settings/source.js). Changes apply at once, with Undo in a toast; a change that
// restarts part of the service waits for its card's Apply (settings/store.js).

import { PAGES } from '../core.js';
import { litPage } from '../base/page.js';
import { CdElement, icon } from '../base/element.js';
import { html, keyed, live, nothing } from '../base/lit.js';
import '../kit/layout.js';
import '../kit/input.js';
import '../kit/display.js';
import '../kit/sheet.js';
import '../kit/tabs.js';
import { status } from '../state.js';
import { newsText } from '../shell/state.js';
import { messages } from '../lib/i18n.js';
import { CATEGORIES, MADE_ROWS, OLD_CATEGORIES, OLD_ROWS, PLACES, SETTINGS, categoryOf, searchSettings, sheetOf } from './settings/search-index.js';
import { t as words, here, loadSettings, settings, settingsError } from './settings/store.js';
import { opened } from './settings/board.js';
import './settings/tab-general.js';

/**
 * What a tab or a sheet asks the service for while it shows: asked once, or on
 * and on as it changes (`source.live`).
 * @typedef {import('./settings/source.js').Source<any> | { source: import('./settings/source.js').Source<any>, live: true }} Uses
 */

/**
 * A side sheet: its heading and content, what it asks for, `opened` with the
 * signal of its life, `closed` after it, `wide` for a big one, and the `row` that
 * opens it when that isn't the one of the sheet's id.
 * @typedef {{ heading: () => string, body: () => unknown, uses?: Uses[], opened?: (life: AbortSignal) => void, closed?: () => void, wide?: boolean, row?: string }} Sheet
 */

/**
 * A tab: what it asks for, its cards, notes above them, its side sheets, and what
 * it forgets when the page is left.
 * @typedef {{ uses: Uses[], board: () => unknown, notes?: () => unknown, sheets: Record<string, Sheet>, left?: () => void }} Tab
 */

/** The words it shows, in one place for translations. */
const t = messages('settings', {
  title: 'Settings',
  search: 'Search settings',
  categories: 'Settings categories',
  results: 'Settings found',
  found: { one: '1 setting found', other: '{n} settings found' },
  none: 'No setting matches “{q}”.',
  loading: 'Loading…',
  notLoaded: 'Couldn’t load {what}: {why}',
});

/** Each tab's module; Appearance is an element of its own, with its own sheets. */
const MODULES = /** @type {Record<string, () => Promise<{ tab?: Tab }>>} */ ({
  general: () => import('./settings/tab-general.js'),
  appearance: () => import('./settings/appearance.js').then(() => ({})),
  pc: () => import('./settings/tab-pc.js'),
  connections: () => import('./settings/tab-connections.js'),
  updates: () => import('./settings/tab-updates.js'),
  expert: () => import('./settings/tab-expert.js'),
  about: () => import('./settings/tab-about.js'),
});

// Appearance's module loads with the page, once the next frame is drawn: a
// pointer resting on Settings' link loads it too, and the page's first frame
// doesn't wait for it (it doubles what the page loads).
requestAnimationFrame(() => setTimeout(() => MODULES.appearance().catch(() => {}), 0));

/**
 * Settings that are on other pages now, and where: a setting of another page's
 * (`#/settings/sound-sources`, the Audio page's; `#/settings/devices/experimental`,
 * the Modules page's), and the parts of Settings that became pages of their own.
 * @param {string[]} rest
 * @returns {string | null}
 */
function movedTo(rest) {
  const last = rest[rest.length - 1] ?? '';
  const elsewhere = SETTINGS.find((e) => e.id === last && !categoryOf(e.category));
  if (elsewhere) return elsewhere.link;
  // A graphics card's name.
  if (/^gpu-card-\d+$/.test(last)) return `#/monitor/cards/${last}`;
  if (rest[0] === 'library' && rest[1] === 'new') {
    // A new component for a fit (`41`, `link-12-0`), on the page of its module.
    const link = /^link-(\d{1,3})(?:-(\d{1,3}))?$/.exec(rest[2] ?? '');
    const corsair = !!link && Number(link[1]) <= 255 && (link[2] == null || Number(link[2]) <= 255);
    return `#/modules/${corsair ? 'corsair_icue_link' : 'lianli_wireless'}/new/${rest[2] ?? ''}`;
  }
  return { library: '#/modules', hardware: '#/modules', supported: '#/modules', chroma: '#/games' }[rest[0]] ?? null;
}

/**
 * What an address shows: the tab, and the row to mark. An older address (a
 * category that is a tab of another name now, a row that is in another tab, a
 * setting's own id) gives the address it has now in `canonical`.
 * @param {string[]} rest
 * @returns {{ category: string, row: string, canonical: string }}
 */
export function resolve(rest) {
  const [first = '', second = ''] = rest;
  if (!first) return { category: 'general', row: '', canonical: '' };
  const old = OLD_CATEGORIES[first];
  const at = (/** @type {string} */ category, /** @type {string} */ row) => {
    const link = `#/settings/${category}${row ? `/${row}` : ''}`;
    return { category, row, canonical: link === `#/settings/${rest.join('/')}` ? '' : link };
  };
  // A row's own id says where it is now, whatever category the address names.
  const named = second || (categoryOf(first) || old ? '' : first);
  const id = OLD_ROWS[named] ?? named;
  const entry = id ? SETTINGS.find((e) => e.id === id && categoryOf(e.category)) : undefined;
  if (entry) return at(entry.category, entry.id);
  const made = id && Object.entries(MADE_ROWS).find(([start]) => id.startsWith(start))?.[1];
  if (made) return at(made, id);
  if (categoryOf(first)) return at(first, id);
  if (old) return at(old.category, id || old.row || '');
  return { category: 'general', row: '', canonical: '#/settings/general' };
}

/** How long a card found by its address stays marked, in ms (a row does it itself, kit/setting-row.js). */
const MARK_MS = 2400;

/** The settings page: the tabs, the search, the tab's board and its side sheet. */
class CdSettings extends CdElement {
  static properties = {
    route: { attribute: false },
    query: { state: true },
    sheet: { state: true },
  };

  /** The tab on show; '' until its module has loaded. */
  #shown = '';
  /** The tab the address asks for. */
  #want = 'general';
  /** The row to mark once its tab shows. */
  #row = '';
  /** The tab's module once loaded, or why not. @type {{ tab?: Tab } | string | null} */
  #module = null;
  /** Counts the tabs asked for, so a late module never replaces a later one. */
  #turn = 0;
  /** Whether "Loading…" shows (a module that takes a while). */
  #slow = false;
  /** Ends what the tab on show, and its open sheet, ask the service for. */
  #tabLife = new AbortController();
  #sheetLife = new AbortController();
  /** The sheet whose data is asked for. @type {Sheet | null} */
  #held = null;
  /** The sheet's address was added to the history on its own tab (closing it goes Back). */
  #pushed = false;
  /** What opened the sheet, for the focus once it closes. @type {HTMLElement | null} */
  #opener = null;
  /** Closed with the focus on the page: it stays there. */
  #keepFocus = false;

  constructor() {
    super();
    /** @type {string[]} */
    this.route = [];
    this.query = '';
    /** The side sheet open, '' for none. */
    this.sheet = '';
  }

  connectedCallback() {
    super.connectedCallback();
    loadSettings();
    const o = { signal: this.life };
    // A press elsewhere closes the settings found.
    document.addEventListener('pointerdown', (e) => {
      if (this.query && !(e.target instanceof Element && e.target.closest('.st-search'))) this.query = '';
    }, o);
    // Escape closes the sheet from the page too.
    document.addEventListener('keydown', (e) => {
      if (e.key !== 'Escape' || e.defaultPrevented || !this.sheet) return;
      if (/** @type {Element} */ (e.target).closest?.('input, select, textarea, dialog, cd-menu, [popover]')) return;
      this.#keepFocus = true;
      this.closeSheet();
    }, o);
    this.addEventListener('click', (e) => this.#go(e), o);
  }

  disconnectedCallback() {
    super.disconnectedCallback();
    this.#tabLife.abort();
    this.#sheetLife.abort();
    this.#held?.closed?.();
    this.#held = null;
    if (typeof this.#module === 'object') this.#module?.tab?.left?.();
  }

  /** @param {import('../base/lit.js').PropertyValues<this>} changed */
  willUpdate(changed) {
    if (!changed.has('route')) return;
    const moved = movedTo(this.route);
    if (moved) {
      location.replace(moved);
      return;
    }
    const { category, row, canonical } = resolve(this.route);
    if (canonical) history.replaceState(history.state, '', canonical);
    const sheet = sheetOf(row);
    if (!sheet) this.#pushed = false;
    else if (!this.sheet && changed.get('route') !== undefined && category === this.#want) this.#pushed = true;
    // Opened from a menu: its button is what the focus goes back to.
    if (sheet && !this.sheet && !this.#opener) {
      const at = document.activeElement;
      this.#opener = at instanceof HTMLElement && this.contains(at) ? at : null;
    }
    this.sheet = sheet;
    this.query = '';
    const fresh = category !== this.#want;
    this.#want = category;
    // The row whose link opened its sheet needn't be marked.
    this.#row = opened.byClick ? '' : row;
    opened.byClick = false;
    if (fresh || !this.#shown) this.#open(category);
    else if (this.#row) this.updateComplete.then(() => this.#reveal(this.#row));
  }

  /** The tab's module, once it shows. @returns {Tab | undefined} */
  get #tab() {
    return this.#shown === this.#want && this.#module && typeof this.#module === 'object' ? this.#module.tab : undefined;
  }

  updated() {
    this.closest('.page')?.classList.toggle('st-sheet-open', !!this.sheet);
    // The open sheet's data is asked for while it is open.
    const now = this.#tab?.sheets[this.sheet] ?? null;
    if (now === this.#held) return;
    this.#sheetLife.abort();
    this.#held?.closed?.();
    this.#held = now;
    if (!now) return;
    this.#sheetLife = new AbortController();
    this.#use(now.uses ?? [], this.#sheetLife.signal);
    now.opened?.(this.#sheetLife.signal);
  }

  /** @param {Uses[]} uses @param {AbortSignal} life */
  #use(uses, life) {
    for (const u of uses) if ('source' in u) u.source.use(life, true); else u.use(life);
  }

  /**
   * Opens a tab: loads its module, then shows it in place of the one before
   * (which stays until then, so a quick load shows no "Loading…").
   * @param {string} id
   */
  async #open(id) {
    const turn = ++this.#turn;
    const slow = window.setTimeout(() => {
      if (turn !== this.#turn) return;
      this.#slow = true;
      this.requestUpdate();
    }, 150);
    /** @type {{ tab?: Tab } | string} */
    let module;
    try {
      module = await MODULES[id]();
    } catch (e) {
      module = e instanceof Error ? e.message : String(e);
    }
    clearTimeout(slow);
    if (turn !== this.#turn || !this.isConnected) return;
    const first = !this.#shown;
    this.#tabLife.abort();
    if (typeof this.#module === 'object') this.#module?.tab?.left?.();
    this.#slow = false;
    this.#shown = id;
    this.#module = module;
    if (typeof module === 'object' && module.tab) {
      this.#tabLife = new AbortController();
      this.#use(module.tab.uses, this.#tabLife.signal);
    }
    this.requestUpdate();
    await this.updateComplete;
    if (turn !== this.#turn) return;
    if (this.#row) this.#reveal(this.#row);
    else if (!first) window.scrollTo(0, 0);
  }

  /* ─── A row by its address ─── */

  /**
   * Scrolls to a row and marks it, once its tab has drawn it (rows that wait for
   * the service's answer come a moment later). A row in a sheet, or one that
   * stands for the open sheet: the sheet has the focus, and the row on the board
   * that opens it is marked under it.
   * @param {string} id
   */
  #reveal(id) {
    if (!this.sheet) {
      this.#mark(id, true);
      return;
    }
    const row = this.#tab?.sheets[this.sheet]?.row ?? this.sheet;
    this.#mark(row, false);
    if (id !== row && id !== this.sheet) this.#mark(id, true);
  }

  /** @param {string} id @param {boolean} focus  Whether it takes the focus. */
  #mark(id, focus) {
    const turn = this.#turn;
    const find = () => /** @type {(HTMLElement & { highlight?: () => void }) | null} */ (this.querySelector(`#setting-${CSS.escape(id)}`));
    const mark = (/** @type {(HTMLElement & { highlight?: () => void })} */ el) => {
      // The row that says "Loading…" gives way to the loaded one: that one is marked then.
      const swap = new MutationObserver(() => {
        if (el.isConnected) return;
        const next = turn === this.#turn ? find() : null;
        if (next || turn !== this.#turn) swap.disconnect();
        if (next) mark(next);
      });
      swap.observe(this, { childList: true, subtree: true });
      window.setTimeout(() => swap.disconnect(), MARK_MS);
      if (focus) this.#keepInView(el, turn);
      if (focus && el.highlight) {
        el.highlight();
        return;
      }
      // A whole card, or a row under a sheet: marked the way a row marks itself (settings.css).
      el.scrollIntoView({ block: focus ? 'center' : 'nearest' });
      if (focus) {
        el.tabIndex = -1;
        el.focus({ preventScroll: true });
      }
      el.removeAttribute('highlight');
      void el.offsetWidth;
      el.setAttribute('highlight', '');
      window.setTimeout(() => el.removeAttribute('highlight'), MARK_MS);
    };
    const now = find();
    if (now) {
      mark(now);
      return;
    }
    const watch = new MutationObserver(() => {
      const el = find();
      if (!el && turn === this.#turn) return;
      watch.disconnect();
      clearTimeout(stop);
      // Once more, after the frame: a row replaced meanwhile is found again.
      if (el && turn === this.#turn) requestAnimationFrame(() => mark(find() ?? el));
    });
    watch.observe(this, { childList: true, subtree: true });
    const stop = window.setTimeout(() => watch.disconnect(), 8000);
    this.life.addEventListener('abort', () => { watch.disconnect(); clearTimeout(stop); }, { once: true });
  }

  /**
   * Keeps a row just marked in view while what is above it still fills (a list
   * that arrives a moment later pushes it out of the window): for three seconds,
   * or until the user scrolls, types or clicks.
   * @param {HTMLElement} el @param {number} turn
   */
  #keepInView(el, turn) {
    const stop = new AbortController();
    let timer = 0;
    const watch = new ResizeObserver(() => {
      if (turn !== this.#turn || !el.isConnected) {
        done();
        return;
      }
      const r = el.getBoundingClientRect();
      if (r.top < 0 || r.bottom > window.innerHeight) el.scrollIntoView({ block: 'center' });
    });
    const done = () => {
      watch.disconnect();
      clearTimeout(timer);
      stop.abort();
    };
    watch.observe(el.closest('.st-board, .st-sheet-body') ?? this);
    timer = window.setTimeout(done, 3000);
    for (const type of ['wheel', 'touchmove', 'keydown', 'pointerdown']) window.addEventListener(type, done, { passive: true, signal: stop.signal });
    this.life.addEventListener('abort', done, { signal: stop.signal });
  }

  /* ─── The sheet ─── */

  /**
   * A link that opens a sheet is where the focus goes back to; with a sheet open
   * already its address takes that one's place, so Back closes it.
   * @param {MouseEvent} e
   */
  #go(e) {
    if (e.defaultPrevented || e.button !== 0 || e.ctrlKey || e.metaKey || e.shiftKey || e.altKey || !(e.target instanceof Element)) return;
    const link = /** @type {HTMLAnchorElement | null} */ (e.target.closest('a[href^="#/settings/"]'));
    if (!link) return;
    if (!link.closest('cd-sheet')) this.#opener = link;
    if (link.hash === location.hash) {
      // The row of the open sheet, clicked again: it closes.
      e.preventDefault();
      opened.byClick = false;
      this.#keepFocus = true;
      this.closeSheet();
    } else if (this.sheet) {
      e.preventDefault();
      location.replace(link.href);
    }
  }

  /** Closes the sheet: Back to the page it was opened on, else the tab's own address. */
  closeSheet() {
    if (!this.sheet) return;
    if (this.#pushed) {
      this.#pushed = false;
      history.back();
    } else location.replace(`#/settings/${this.#want}`);
  }

  /** The sheet closed: the focus goes to what opened it, else to the row that does. */
  #sheetClosed() {
    const row = this.#tab?.sheets[this.sheet]?.row ?? this.sheet;
    this.closeSheet();
    const to = this.#opener?.isConnected ? this.#opener
      : /** @type {HTMLElement | null} */ (row ? this.querySelector(`#setting-${CSS.escape(row)} :is(a[href], button:not(:disabled))`) : null);
    this.#opener = null;
    if (!this.#keepFocus) to?.focus({ preventScroll: true });
    this.#keepFocus = false;
  }

  /* ─── The search ─── */

  /** Enter opens the first setting found; ↓ goes to the list of them. @param {KeyboardEvent} e */
  #searchKey(e) {
    const first = /** @type {HTMLAnchorElement | null} */ (document.querySelector('.st-found a'));
    if (e.key === 'Enter' && first) {
      e.preventDefault();
      first.click();
    } else if (e.key === 'Escape' && this.query) {
      e.preventDefault();
      this.query = '';
    } else if (e.key === 'ArrowDown' && first) {
      e.preventDefault();
      first.focus();
    }
  }

  /** ↑ and ↓ move between the settings found; ↑ from the first goes back to the field, Escape closes them. @param {KeyboardEvent} e */
  #resultKey(e) {
    const field = /** @type {HTMLElement | null} */ (document.querySelector('.st-search input'));
    if (e.key === 'Escape') {
      e.preventDefault();
      this.query = '';
      field?.focus();
      return;
    }
    if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return;
    const links = /** @type {HTMLAnchorElement[]} */ ([...document.querySelectorAll('.st-found a')]);
    const at = links.indexOf(/** @type {HTMLAnchorElement} */ (e.target));
    if (at < 0) return;
    e.preventDefault();
    const next = links[at + (e.key === 'ArrowDown' ? 1 : -1)];
    if (next) next.focus();
    else if (e.key === 'ArrowUp') field?.focus();
  }

  /** A tab's module starts loading when the pointer or the focus comes to a link to it. @param {Event} e */
  #intent(e) {
    const link = e.target instanceof Element ? e.target.closest('a[href^="#/settings/"]') : null;
    const id = link?.getAttribute('href')?.split('/')[2] ?? '';
    MODULES[id]?.().catch(() => {});
  }

  /** @param {import('./settings/search-index.js').SettingsEntry} h */
  #found(h) {
    return html`<li><a class="settings-result" href=${h.link} @click=${() => {
      // Its row again, when the address is the one on show already.
      if (location.hash === h.link) this.#reveal(h.id);
      this.query = '';
    }}>${h.title}</a></li>`;
  }

  #results() {
    const hits = searchSettings(this.query, status.value?.platform);
    if (!hits.length) return html`<p class="settings-none">${t('none', { q: this.query.trim() })}</p>`;
    const groups = [...CATEGORIES, ...PLACES].map((c) => ({ c, list: hits.filter((h) => h.category === c.id) })).filter((g) => g.list.length);
    return html`<div class="settings-results" role="group" aria-label=${t('results')} @keydown=${(/** @type {KeyboardEvent} */ e) => this.#resultKey(e)}>
      ${groups.map(({ c, list }) => html`<p class="settings-result-cat" id=${`settings-found-${c.id}`}>${icon(c.icon)}<span>${c.title}</span></p>
        <ul role="list" aria-labelledby=${`settings-found-${c.id}`}>${list.map((h) => this.#found(h))}</ul>`)}
    </div>`;
  }

  #nav() {
    const searching = !!this.query.trim();
    const n = searching ? searchSettings(this.query).length : 0;
    // The dot the navigation's Settings has too.
    const news = newsText();
    const items = CATEGORIES.map((c) => ({
      value: c.id, href: c.link,
      label: c.id === 'updates' && news ? html`${c.title}<i class="st-news" role="img" aria-label=${news} title=${news}></i>` : c.title,
    }));
    return html`<div class="st-head" @pointerover=${(/** @type {Event} */ e) => this.#intent(e)} @focusin=${(/** @type {Event} */ e) => this.#intent(e)}>
      <cd-tabs label=${t('categories')} .items=${items} .value=${this.#want}></cd-tabs>
      <div class="st-search">
        <cd-input class="settings-search" type="search" label=${t('search')} hide-label placeholder=${t('search')} .value=${this.query}
          @input=${(/** @type {Event} */ e) => { this.query = String(/** @type {HTMLInputElement} */ (e.currentTarget).value ?? ''); }}
          @keydown=${(/** @type {KeyboardEvent} */ e) => this.#searchKey(e)}></cd-input>
        <p class="vh" role="status">${!searching ? '' : n ? t('found', { n }) : t('none', { q: this.query.trim() })}</p>
        ${searching ? html`<div class="st-found">${this.#results()}</div>` : nothing}
      </div></div>`;
  }

  #content() {
    const id = this.#shown;
    const m = this.#module;
    const failed = typeof m === 'string' ? m : id !== 'appearance' && !settings.value ? settingsError.value : '';
    if (failed) return html`<cd-note tone="bad" live text=${t('notLoaded', { what: categoryOf(id)?.title ?? id, why: failed })}></cd-note>`;
    if (!m || typeof m === 'string' || (m.tab && !settings.value)) return this.#slow ? html`<p class="settings-muted" role="status">${t('loading')}</p>` : nothing;
    if (!m.tab) {
      return html`<cd-appearance-settings .sheet=${id === this.#want ? this.sheet : ''} @sheetclosed=${() => this.#sheetClosed()}></cd-appearance-settings>`;
    }
    return html`${m.tab.notes?.() ?? nothing}<cd-grid pack min="520px" class="st-board">${m.tab.board()}</cd-grid>`;
  }

  render() {
    const sheet = settings.value ? this.#tab?.sheets[this.sheet] : undefined;
    return html`<cd-page heading=${t('title')} .nav=${this.#nav()}></cd-page>
      <div class="st-page">
        ${here() ? nothing : html`<cd-note text=${words('lockedNote')}></cd-note>`}
        ${this.#content()}
      </div>
      <cd-sheet class="st-sheet" heading=${sheet?.heading() ?? ''} size=${sheet?.wide ? 'full' : 'peek'} .open=${live(!!sheet)}
        .body=${() => (sheet ? html`<div class="st-sheet-body">${keyed(this.sheet, sheet.body())}</div>` : nothing)}
        @close=${() => this.#sheetClosed()}></cd-sheet>`;
  }
}
customElements.define('cd-settings', CdSettings);

PAGES.settings = litPage('cd-settings', { title: t('title'), key: () => 'settings' });
