// @ts-check
// Search (docs/develop/website-frame.md, "Search"): Ctrl+F, Ctrl+K or the search button opens the
// command palette (shell/palette.js, loaded then, or ahead when the search
// button is pointed at). What it finds comes from search providers, each
// giving the items it already has; the shell gives the pages (and their tabs),
// the devices, the sensors, Settings' categories and settings (from its index,
// pages/settings/search-index.js) and a few actions (shell/providers.js,
// loaded with the palette). A page adds its own, or replaces the shell's by
// registering the same id:
//
//   registerSearchProvider({
//     id: 'cooling',
//     group: 'devices',
//     items: () => fans.map((f) => ({ title: f.name, sub: 'Cooling', href: '#/cooling', reveal: `fan-${f.id}` })),
//   });
//
// `items` is a list, or a function that gives one (or a promise of one), called
// each time the palette opens, so it can read what is current; a function's
// module loads only then. An item (SearchItem below) opens an address (`href`),
// optionally scrolling an element of the page into view and flashing it
// (`reveal`: its id), or runs something (`run`). `copy`: a value its Copy
// button (and Ctrl+C while it is the chosen one) copies, a reading's.
//
// `G` then a letter opens a page (shell/pages.js: `G C` is Cooling), and `?` lists the
// window's shortcuts (shell/shortcuts.js), outside text fields. Ctrl+F is search's
// while search is closed, outside a text area or editable text; pressed again it
// closes search and the browser finds in the page, as it does with Shift held
// (opensSearch).

import { isObj } from '../lib/util.js';
import { NAV, navHref } from './pages.js';
import { t } from './words.js';

/**
 * What search finds. `id` (for the recent picks) defaults to its address or
 * title; `group` comes from its provider.
 * @typedef {{ id?: string, title: string, sub?: string, keywords?: string[], icon?: string, href?: string,
 *   reveal?: string, run?: () => unknown, shortcut?: string, group?: string, copy?: string }} SearchItem
 */
/**
 * @typedef {{ id: string, group: string, label?: string,
 *   items: SearchItem[] | (() => SearchItem[] | Promise<SearchItem[]>) }} SearchProvider
 */

/** The groups results come in; a provider may add another (`label`). */
export const GROUPS = ['pages', 'devices', 'sensors', 'settings', 'actions', 'best'];

/** @type {Map<string, SearchProvider>} */
const providers = new Map();
/** The shell's own providers (shell/providers.js), for ids no page gives. @type {Map<string, SearchProvider>} */
const fallbacks = new Map();
/** Labels of the groups providers added. @type {Map<string, string>} */
const groupLabels = new Map();

/**
 * Adds a search provider, or replaces the one with its id. Returns what removes it.
 * The shell's own providers are `fallback`s: a page's provider with the same id
 * is used instead, for as long as it is there.
 * @param {SearchProvider} provider
 * @param {{ fallback?: boolean }} [opts]
 * @returns {() => void}
 */
export function registerSearchProvider(provider, { fallback = false } = {}) {
  const table = fallback ? fallbacks : providers;
  table.set(provider.id, provider);
  if (provider.label) groupLabels.set(provider.group, provider.label);
  return () => { if (table.get(provider.id) === provider) table.delete(provider.id); };
}

/** A group's name. @param {string} group */
export const groupLabel = (group) => groupLabels.get(group) ?? (GROUPS.includes(group) ? t(/** @type {any} */ (`search.group.${group}`)) : group);

/** An item's id for the recent picks. @param {SearchItem} item */
export const itemId = (item) => item.id ?? `${item.group}:${item.href ?? item.title}`;

/**
 * Every provider's items. Lists come at once; `more` is called with each list
 * that comes later (a provider that asks the service), and a provider that
 * fails is left out.
 * @param {(items: SearchItem[]) => void} more
 * @returns {SearchItem[]}
 */
export function collectItems(more) {
  /** @type {SearchItem[]} */
  const now = [];
  const all = new Map(fallbacks);
  for (const [id, p] of providers) all.set(id, p);
  for (const p of all.values()) {
    const tag = (/** @type {unknown} */ list) => (Array.isArray(list) ? list.filter((i) => isObj(i) && i.title).map((i) => ({ ...i, group: i.group ?? p.group })) : []);
    let got;
    try { got = typeof p.items === 'function' ? p.items() : p.items; } catch (e) { console.warn(`Candela: search provider ${p.id} failed`, e); continue; }
    if (got instanceof Promise) {
      got.then((list) => more(tag(list)), (e) => console.warn(`Candela: search provider ${p.id} failed`, e));
    } else now.push(...tag(got));
  }
  return now;
}

/**
 * Results as they show, from the hits best first (lib/search.js find): the best
 * one alone on top ("Best result", chosen at first), then the groups, each where
 * its best hit ranks, at most `per` in each.
 * @param {SearchItem[]} hits
 * @param {number} [per]
 * @returns {{ group: string, items: SearchItem[] }[]}
 */
export function arrange(hits, per = 8) {
  if (!hits.length) return [];
  const [best, ...rest] = hits;
  const order = [...new Set(rest.map((i) => i.group ?? ''))];
  return [{ group: 'best', items: [best] }, ...order.map((group) => ({ group, items: rest.filter((i) => (i.group ?? '') === group).slice(0, per) }))];
}

/* ─── Opening it ─── */

const palette = () => import('./palette.js');

/** Loads the palette ahead (the search button is pointed at). */
export function preloadSearch() {
  palette().catch(() => {});
}

/** Opens the palette, with `text` typed in it. @param {string} [text] */
export async function openSearch(text = '') {
  const { openPalette } = await palette();
  openPalette(text);
}

/** Whether keys go to a text field, not to the shortcuts. @param {EventTarget | null} el */
const typing = (el) => el instanceof HTMLElement && (el.isContentEditable || el.matches('input:not([type="checkbox"], [type="radio"], [type="range"], [type="button"], [type="submit"]), textarea, select'));

/**
 * Whether keys open search: Ctrl+K (Cmd+K) always; Ctrl+F (Cmd+F) unless search
 * is open already (the second press is the browser's find in the page) or the
 * focus is in a text area or editable text (the browser's find in the text
 * matters more there). With Shift or Alt, neither.
 * @param {{ key: string, ctrlKey: boolean, metaKey: boolean, altKey: boolean, shiftKey: boolean }} e
 * @param {{ open?: boolean, inText?: boolean }} [where]
 * @returns {'k' | 'f' | null}  The key that opens it, or null.
 */
export function opensSearch(e, { open = false, inText = false } = {}) {
  if (!(e.ctrlKey || e.metaKey) || e.altKey || e.shiftKey) return null;
  const key = e.key.toLowerCase();
  if (key === 'k') return 'k';
  return key === 'f' && !open && !inText ? 'f' : null;
}

/** Whether search is open. */
const searchOpen = () => !!document.querySelector('cd-command-palette dialog[open]');

/** Whether the focus is in a text area or editable text, where the browser finds in the text. @param {EventTarget | null} el */
const inTextArea = (el) => el instanceof HTMLElement && (el.isContentEditable || el.matches('textarea'));

/** How long `G` waits for its letter, in ms. */
const G_WAIT = 1500;

/** Ctrl+F and Ctrl+K open search, `G` and a letter open a page, `?` lists the shortcuts. Call once. */
export function initSearchKeys() {
  let gAt = 0;
  document.addEventListener('keydown', (e) => {
    if (e.defaultPrevented || e.isComposing) return;
    const open = searchOpen();
    if (opensSearch(e, { open, inText: inTextArea(e.target) })) {
      e.preventDefault();
      openSearch();
      return;
    }
    // Ctrl+F again: search closes, and the browser finds in the page.
    if (open && opensSearch(e) === 'f') {
      import('./palette.js').then(({ closePalette }) => closePalette()).catch(() => {});
      return;
    }
    if (e.ctrlKey || e.metaKey || e.altKey || typing(e.target) || document.querySelector('dialog[open], :popover-open:not([data-part="safety"])')) {
      gAt = 0;
      return;
    }
    const key = e.key.toLowerCase();
    if (key === '?') {
      e.preventDefault();
      gAt = 0;
      import('./shortcuts.js').then((m) => m.showShortcuts(), () => {});
      return;
    }
    if (gAt && Date.now() - gAt < G_WAIT) {
      gAt = 0;
      const page = NAV.find((p) => p.key && p.key === key);
      if (page) {
        e.preventDefault();
        location.hash = navHref(page.name);
      }
      return;
    }
    gAt = key === 'g' && !e.shiftKey && !e.repeat ? Date.now() : 0;
  });
}

