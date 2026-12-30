// @ts-check
// Puts a theme's colour roles on the page (docs/design/ui-plan.md, 6.1 and 6.9):
// on <html> for the whole page, or on one element, such as a theme card's
// miniature, which then shows that theme inside it. The roles are custom
// properties set through the CSSOM (the content security policy allows it),
// over the ones css/tokens.css sets; taking them off shows Candela Light or Dark
// again.
//
// It also remembers the look in this browser (`candela.look`), and the density
// (`candela.density`), so the next start paints them before any module loads:
// index.html's first script reads them.

import { themeChanged } from '../core.js';
import { colorsChanged } from '../kit/clock.js';
import { PROPS } from './roles.js';

/**
 * What a role's value may hold: colours (`#…`, `rgb(…)`), mixes of roles
 * (`color-mix(in srgb, var(--ok) 35%, transparent)`) and shadows. Never a URL, a
 * string or an escape. index.html checks the remembered look the same way.
 */
export const VALUE = /^[#\w\s().,%/-]{1,200}$/;
const NOT = /url|image|src|expression|attr/i;
/** @param {unknown} v @returns {v is string} */
export const goodValue = (v) => typeof v === 'string' && VALUE.test(v) && !NOT.test(v);

/**
 * Sets the roles (role → CSS value, as the engine gives them) on `el`, and takes
 * off those it leaves out. A value that is already there is left alone, so
 * showing the same theme again changes nothing.
 * @param {Record<string, string>} roles
 * @param {HTMLElement} [el]
 */
export function setRoles(roles, el = document.documentElement) {
  for (const prop of PROPS) {
    const v = roles[prop.slice(2)];
    if (!goodValue(v)) el.style.removeProperty(prop);
    else if (el.style.getPropertyValue(prop) !== v) el.style.setProperty(prop, v);
  }
}

/** Takes every role off `el`. @param {HTMLElement} [el] */
export function clearRoles(el = document.documentElement) {
  for (const prop of PROPS) el.style.removeProperty(prop);
}

/** The colour of the browser's own frame (the address bar on phones), by scheme. */
function frameColour(/** @type {string | null} */ colour) {
  for (const m of /** @type {NodeListOf<HTMLMetaElement>} */ (document.querySelectorAll('meta[name="theme-color"]'))) {
    if (m.dataset.own === undefined) m.dataset.own = m.content;
    m.content = colour || m.dataset.own;
  }
}

/**
 * Shows a look on the whole page and tells everything that draws with the
 * theme's colours (canvases of the kit and of the older pages).
 *
 * - With `roles`: that theme, light or dark as `dark` says (the browser's own
 *   parts, such as scroll bars, follow it).
 * - With `roles` null: Candela's own, from css/tokens.css: `kind` "light" or
 *   "dark", or null to follow the system's light or dark mode; `graphite` makes
 *   the accent ink.
 * @param {Record<string, string> | null} roles
 * @param {{ dark?: boolean, kind?: 'light' | 'dark' | null, graphite?: boolean }} how
 */
export function showOnPage(roles, { dark = false, kind = null, graphite = false }) {
  const root = document.documentElement;
  const before = root.getAttribute('style');
  const beforeTheme = root.dataset.theme;
  const beforeAccent = root.dataset.accent;
  if (roles) {
    setRoles(roles, root);
    root.dataset.theme = dark ? 'dark' : 'light';
    delete root.dataset.accent;
    frameColour(goodValue(roles.nav) ? roles.nav : goodValue(roles.canvas) ? roles.canvas : null);
  } else {
    clearRoles(root);
    if (kind) root.dataset.theme = kind;
    else delete root.dataset.theme;
    if (graphite) root.dataset.accent = 'graphite';
    else delete root.dataset.accent;
    frameColour(null);
  }
  if (!root.getAttribute('style')) root.removeAttribute('style');
  if (root.getAttribute('style') === before && root.dataset.theme === beforeTheme && root.dataset.accent === beforeAccent) return;
  // The older pages' canvases (core.js), then the kit's: the kit's clock sees a
  // changed attribute on <html> by itself, but is told anyway, at no cost.
  themeChanged();
  colorsChanged();
}

/* ─── The look remembered in this browser ─── */

const LOOK = 'candela.look';

/**
 * What the next start paints first, for light and for dark: a theme's roles,
 * Candela's own with the graphite accent, or Candela's own (null). `sig` says
 * which settings gave it, so a stale one is made again; `stamp`, which theme and
 * build (appearance.js), so the next start can keep a theme's roles as they are.
 * @typedef {{ sig: string, roles?: Record<string, string>, dark?: boolean, graphite?: boolean, stamp?: string }} Remembered
 * @typedef {{ v: 1, mode: 'system' | 'light' | 'dark' | 'time', times?: [number, number], light: Remembered | null, dark: Remembered | null }} Look
 */
/**
 * The mode to remember: `system`, `light`, `dark`, or by time with when light
 * and dark start (minutes after midnight), which index.html reads from `times`.
 * @typedef {'system' | 'light' | 'dark' | { mode: 'time', light: number, dark: number }} LookMode
 */

/** @returns {Look | null} */
export function rememberedLook() {
  try {
    const look = JSON.parse(localStorage.getItem(LOOK) || 'null');
    return look && look.v === 1 ? look : null;
  } catch {
    return null;
  }
}

/**
 * Remembers the mode, and for light or dark what shows (`entry`; undefined
 * keeps what was remembered).
 * @param {LookMode} mode
 * @param {'light' | 'dark'} [kind] @param {Remembered | null} [entry]
 */
export function rememberLook(mode, kind, entry) {
  const name = typeof mode === 'string' ? mode : mode.mode;
  /** @type {Look} */
  const look = rememberedLook() || { v: 1, mode: name, light: null, dark: null };
  look.mode = name;
  if (typeof mode === 'string') delete look.times;
  else look.times = [mode.light, mode.dark];
  if (kind && entry !== undefined) look[kind] = entry;
  try {
    localStorage.setItem(LOOK, JSON.stringify(look));
  } catch { /* private mode: the next start paints Candela's own first */ }
}

/** Forgets the look (a reset): the next start paints Candela's own first. */
export function forgetLook() {
  try {
    localStorage.removeItem(LOOK);
  } catch { /* nothing kept */ }
}

/* ─── Density ─── */

const DENSITY = 'candela.density';

/**
 * Shows the density (css/tokens.css: compact sizes under data-density="compact"
 * on <html>, except on a touch screen) and remembers it for the next start,
 * apart from the look: safe mode and a reset keep it.
 * @param {'comfortable' | 'compact' | undefined} density
 */
export function showDensity(density) {
  const root = document.documentElement;
  const compact = density === 'compact';
  if (compact !== (root.dataset.density === 'compact')) {
    if (compact) root.dataset.density = 'compact';
    else delete root.dataset.density;
  }
  try {
    if (compact !== (localStorage.getItem(DENSITY) === 'compact')) {
      if (compact) localStorage.setItem(DENSITY, 'compact');
      else localStorage.removeItem(DENSITY);
    }
  } catch { /* private mode: the next start shows comfortable first */ }
}
