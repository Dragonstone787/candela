// @ts-check
// Settings › Appearance's themes (appearance.js), in the look of T3 Code's
// Appearance settings (T3 Code is MIT, © T3 Tools Inc.; only the look is
// recreated here, with Candela's kit and theme engine): <cd-theme-gallery>, a
// grid of tiles, one per theme or light and dark pair, each with a round swatch
// (an orb) per half drawn from that theme's own colours, its name and where it
// comes from, and its actions in a "…" menu and the context menu (Duplicate for
// every theme; Edit, Export and Delete for the user's own).
//
// The gallery is one stop for Tab: the arrow keys, Home and End move between
// the tiles; Tab then goes through the tile's own buttons (its halves and "…")
// and on out of the gallery. What a button does is the page's (appearance.js):
// the gallery sends `pick` ({ light?, dark? }: the ids to use) and `action`
// ({ action, family }) events.

import { CdElement, icon } from '../../base/element.js';
import { html, nothing, repeat } from '../../base/lit.js';
import { actions, menuItems } from '../../kit/menu.js';
import { messages } from '../../lib/i18n.js';

/** @typedef {import('../../theme/appearance.js').ThemeInfo} ThemeInfo */
/**
 * A card of the gallery: a light and dark pair, or one theme (`light` or `dark`
 * alone). `mine`: the user's own, which can be edited, exported and deleted.
 * @typedef {{ key: string, name: string, tag: string, light?: ThemeInfo, dark?: ThemeInfo, mine: boolean }} Family
 */
/** @typedef {'duplicate' | 'edit' | 'export' | 'delete'} Action */

/** The words they show, in one place for translations. */
const tr = messages('settings.appearance-gallery', {
  themes: 'Themes',
  forLight: '{name}, for light',
  forDark: '{name}, for dark',
  inUse: 'in use',
  showsNow: 'shows now',
  more: 'More for {name}',
  duplicate: 'Duplicate',
  edit: 'Edit colours',
  export: 'Export',
  delete: 'Delete',
});

/** The actions' icons. */
const ICON = { duplicate: 'dup', edit: 'edit', export: 'download', delete: 'trash' };

/* ─── Colours for the orbs ─── */

/** `#rgb`, `#rrggbb` or `#rrggbbaa` as numbers, or null. @param {unknown} v @returns {[number, number, number] | null} */
function rgb(v) {
  if (typeof v !== 'string') return null;
  const m = /^#([0-9a-f]{3}|[0-9a-f]{6}|[0-9a-f]{8})$/i.exec(v.trim());
  if (!m) return null;
  const h = m[1].length === 3 ? [...m[1]].map((x) => x + x).join('') : m[1].slice(0, 6);
  const [r, g, b] = [0, 2, 4].map((i) => Number.parseInt(h.slice(i, i + 2), 16));
  return [r, g, b];
}
/** `a` moved toward `b` by `t` (0 to 1), as `#rrggbb`. @param {[number, number, number]} a @param {[number, number, number]} b @param {number} t */
const mix = (a, b, t) => `#${a.map((x, i) => Math.round(x + (b[i] - x) * t).toString(16).padStart(2, '0')).join('')}`;
const WHITE = /** @type {[number, number, number]} */ ([255, 255, 255]);
const BLACK = /** @type {[number, number, number]} */ ([0, 0, 0]);
/** Counts the orbs drawn, for their gradients' ids. */
let orbs = 0;

/**
 * An orb: a sphere in a theme's own colours, lit from the top left. Its body is
 * the theme's page colour turned toward its accent, its foot glows in the
 * accent and in its second chart colour. An SVG with gradients, its colours in
 * attributes: the page's sheets take colours only from role tokens
 * (test/kit-rules.test.js), and these are the theme's, not the page's.
 * @param {Record<string, string> | null} roles
 */
function orb(roles) {
  const page = rgb(roles?.canvas);
  const accent = rgb(roles?.accent);
  if (!roles || !page || !accent) return html`<span class="ap-orb-art ap-orb-empty"></span>`;
  const second = rgb(roles['series-2']) ?? accent;
  const id = `ap-orb-${++orbs}`;
  return html`<svg class="ap-orb-art" viewBox="0 0 40 40" aria-hidden="true" focusable="false">
    <defs>
      <radialGradient id=${`${id}-body`} cx="0.36" cy="0.3" r="0.78">
        <stop offset="0" stop-color=${mix(page, WHITE, 0.55)}></stop>
        <stop offset="0.5" stop-color=${mix(page, accent, 0.28)}></stop>
        <stop offset="1" stop-color=${mix(page, BLACK, 0.5)}></stop>
      </radialGradient>
      <radialGradient id=${`${id}-glow`} cx="0.7" cy="0.8" r="0.58">
        <stop offset="0" stop-color=${mix(accent, WHITE, 0.08)} stop-opacity="0.95"></stop>
        <stop offset="1" stop-color=${mix(accent, WHITE, 0.08)} stop-opacity="0"></stop>
      </radialGradient>
      <radialGradient id=${`${id}-second`} cx="0.2" cy="0.82" r="0.5">
        <stop offset="0" stop-color=${mix(second, WHITE, 0.05)} stop-opacity="0.6"></stop>
        <stop offset="1" stop-color=${mix(second, WHITE, 0.05)} stop-opacity="0"></stop>
      </radialGradient>
      <radialGradient id=${`${id}-shine`} cx="0.34" cy="0.26" r="0.3">
        <stop offset="0" stop-color="#ffffff" stop-opacity="0.75"></stop>
        <stop offset="1" stop-color="#ffffff" stop-opacity="0"></stop>
      </radialGradient>
    </defs>
    <circle cx="20" cy="20" r="20" fill=${`url(#${id}-body)`}></circle>
    <circle cx="20" cy="20" r="20" fill=${`url(#${id}-second)`}></circle>
    <circle cx="20" cy="20" r="20" fill=${`url(#${id}-glow)`}></circle>
    <circle cx="20" cy="20" r="20" fill=${`url(#${id}-shine)`}></circle>
  </svg>`;
}

/* ─── Themes ─── */

/**
 * The themes, a tile each. `families` are the cards; `light` and `dark` the ids
 * in use; `shown` the kind on show; `views` each theme's roles by its id (until
 * they come, an orb is an empty ring); `disabled` on a screen that may not
 * change anything (Duplicate, Edit and Delete too; Export stays).
 */
export class CdThemeGallery extends CdElement {
  static properties = {
    families: { attribute: false },
    light: {},
    dark: {},
    shown: {},
    views: { attribute: false },
    disabled: { type: Boolean },
    label: {},
    active: { state: true },
  };

  constructor() {
    super();
    /** @type {Family[]} */
    this.families = [];
    this.light = '';
    this.dark = '';
    /** @type {'light' | 'dark'} */
    this.shown = 'light';
    /** @type {Map<string, Record<string, string>>} */
    this.views = new Map();
    this.disabled = false;
    this.label = tr('themes');
    /** The card Tab comes to, and whose buttons Tab goes through ('' for the one in use). */
    this.active = '';
  }

  connectedCallback() {
    super.connectedCallback();
    this.setAttribute('role', 'group');
    this.addEventListener('focusin', (e) => {
      const card = /** @type {HTMLElement} */ (e.target).closest?.('.ap-theme');
      const key = card instanceof HTMLElement ? card.dataset.key ?? '' : '';
      if (key && key !== this.active) this.active = key;
    });
  }

  willUpdate() {
    this.setAttribute('aria-label', this.label);
  }

  /** Whether a half is in use. @param {ThemeInfo | undefined} t @param {'light' | 'dark'} kind */
  #uses(t, kind) {
    return !!t && (kind === 'light' ? this.light : this.dark) === t.id;
  }

  /** The card Tab comes to: the one chosen with the arrows, else the one on show, else the first. */
  #activeKey() {
    const has = (/** @type {string} */ k) => this.families.some((f) => f.key === k);
    if (this.active && has(this.active)) return this.active;
    const on = this.families.find((f) => this.#uses(f[this.shown], this.shown))
      ?? this.families.find((f) => this.#uses(f.light, 'light') || this.#uses(f.dark, 'dark'));
    return on?.key ?? this.families[0]?.key ?? '';
  }

  /** @param {{ light?: string, dark?: string }} detail */
  #pick(detail) {
    this.dispatchEvent(new CustomEvent('pick', { detail }));
  }

  /** @param {Action} action @param {Family} family */
  #act(action, family) {
    this.dispatchEvent(new CustomEvent('action', { detail: { action, family } }));
  }

  /** The arrow keys, Home and End move between the cards' main buttons. @param {KeyboardEvent} e */
  #key(e) {
    const picks = /** @type {HTMLButtonElement[]} */ ([...this.querySelectorAll('.ap-theme-pick')]);
    const at = picks.indexOf(/** @type {HTMLButtonElement} */ (e.target));
    if (at < 0 || e.altKey || e.ctrlKey || e.metaKey) return;
    // A row is as many cards as start at the first one's height.
    const top = picks[0]?.closest('.ap-theme')?.getBoundingClientRect().top;
    const row = Math.max(1, picks.filter((p) => Math.abs((p.closest('.ap-theme')?.getBoundingClientRect().top ?? 0) - (top ?? 0)) < 2).length);
    const to = { ArrowRight: at + 1, ArrowLeft: at - 1, ArrowDown: at + row, ArrowUp: at - row, Home: 0, End: picks.length - 1 }[e.key];
    if (to === undefined) return;
    e.preventDefault();
    const next = picks[Math.max(0, Math.min(picks.length - 1, to))];
    const key = /** @type {HTMLElement | null} */ (next.closest('.ap-theme'))?.dataset.key ?? '';
    this.active = key;
    this.updateComplete.then(() => next.focus());
  }

  /** One half's orb: a button for a pair's half, a picture for a theme alone. @param {Family} f @param {'light' | 'dark'} kind @param {boolean} tab */
  #orb(f, kind, tab) {
    const t = f[kind];
    if (!t) return nothing;
    const on = this.#uses(t, kind);
    const art = orb(this.views.get(t.id) ?? null);
    const cls = `ap-orb${on ? ' on' : ''}`;
    if (!(f.light && f.dark)) return html`<span class=${cls} data-kind=${kind} aria-hidden="true">${art}</span>`;
    const name = tr(kind === 'dark' ? 'forDark' : 'forLight', { name: t.name });
    return html`<button type="button" class=${cls} data-kind=${kind} tabindex=${tab ? 0 : -1} aria-pressed=${on ? 'true' : 'false'}
      aria-label=${name} title=${name} ?disabled=${this.disabled} @click=${() => this.#pick({ [kind]: t.id })}>${art}</button>`;
  }

  /** @param {Family} f @param {boolean} tab */
  #card(f, tab) {
    const both = !!(f.light && f.dark);
    const onLight = this.#uses(f.light, 'light');
    const onDark = this.#uses(f.dark, 'dark');
    const on = both ? onLight && onDark : onLight || onDark;
    const some = onLight || onDark;
    const showing = this.#uses(f[this.shown], this.shown);
    // Said after the name: in use, and whether it shows now.
    const said = [f.name, f.tag, some ? tr('inUse') : '', showing ? tr('showsNow') : ''].filter(Boolean).join(', ');
    const own = /** @type {Action[]} */ (f.mine ? ['duplicate', 'edit', 'export', 'delete'] : ['duplicate']);
    const menu = {
      name: f.name,
      items: () => own.map((a) => ({ label: tr(a), icon: ICON[a], danger: a === 'delete', disabled: this.disabled && a !== 'export', run: () => this.#act(a, f) })),
    };
    const more = tr('more', { name: f.name });
    // The name first, so Tab comes to it; the grid draws the orbs above it.
    return html`<div class="ap-theme" data-part="theme-card" data-key=${f.key} ?data-used=${some} ${actions(menu)}>
      <button type="button" class="ap-theme-pick" tabindex=${tab ? 0 : -1} aria-pressed=${on ? 'true' : some ? 'mixed' : 'false'}
        aria-label=${said} ?disabled=${this.disabled}
        @click=${() => this.#pick({ ...(f.light ? { light: f.light.id } : {}), ...(f.dark ? { dark: f.dark.id } : {}) })}
        @keydown=${(/** @type {KeyboardEvent} */ e) => this.#key(e)}><span class="ap-theme-name" title=${f.name}>${f.name}</span>${f.tag
        ? html`<span class="ap-theme-tag">${f.tag}</span>` : nothing}</button>
      <div class=${`ap-orbs${both ? ' two' : ''}`}>${this.#orb(f, 'light', tab)}${this.#orb(f, 'dark', tab)}</div>
      <cd-menu class="ap-theme-more" placement="bottom-end" label=${more} .items=${menuItems(menu)}><button type="button" class="ap-icon-btn"
        tabindex=${tab ? 0 : -1} aria-label=${more} title=${more}>${icon('more')}</button></cd-menu>
    </div>`;
  }

  render() {
    const active = this.#activeKey();
    return html`${repeat(this.families, (f) => f.key, (f) => this.#card(f, f.key === active))}`;
  }
}
customElements.define('cd-theme-gallery', CdThemeGallery);
