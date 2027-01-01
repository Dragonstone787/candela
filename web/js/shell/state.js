// @ts-check
// What the shell's parts share, as signals (base/element.js re-renders an
// element that read one when it changes).

import { computed, signal } from '../base/lit.js';
import { storage } from '../core.js';
import { formatList } from '../lib/i18n.js';
import { navOf } from './pages.js';
import { t } from './words.js';

/**
 * The window's width classes (docs/develop/website-kit.md, "Layout") and where each
 * starts, in CSS pixels. css/shell.css has the same numbers in its media queries.
 * @type {readonly (readonly [WidthClass, number])[]}
 */
export const WIDTHS = Object.freeze([['xs', 0], ['s', 600], ['m', 1100], ['l', 1600], ['xl', 2400], ['xxl', 3200]]);
/** @typedef {'xs' | 's' | 'm' | 'l' | 'xl' | 'xxl'} WidthClass */

/** The width class of a window `px` wide. @param {number} px @returns {WidthClass} */
export function widthClassOf(px) {
  let cls = WIDTHS[0][0];
  for (const [name, from] of WIDTHS) if (px >= from) cls = name;
  return cls;
}

/** The window's width class now: 'xs' (phone), 's' (rail), 'm' and up (side nav). */
export const widthClass = signal(widthClassOf(window.innerWidth));
for (const [, from] of WIDTHS.slice(1)) {
  matchMedia(`(min-width: ${from}px)`).addEventListener('change', () => { widthClass.value = widthClassOf(window.innerWidth); });
}

/** Which of the shell's layouts a width class has. @param {WidthClass} cls */
export const layoutOf = (cls) => (cls === 'xs' ? 'phone' : cls === 's' ? 'rail' : 'side');

/**
 * The page on show: the router's name for it, its address (redirects done) and
 * the parts of its address after the page's.
 */
export const shown = signal({ name: '', hash: '', rest: /** @type {string[]} */ ([]) });

/**
 * The optional pages the navigation lists now (shell/pages.js, `extraPages`):
 * Device capture while its module is on. shell.js sets it from each
 * status, so the item comes and goes at once, without a reload.
 */
export const navExtras = signal(/** @type {ReadonlySet<string>} */ (new Set()));

/**
 * The navigation item the page on show belongs to (shell/pages.js, navOf):
 * Device capture's page is its own item while that is listed, Modules' else.
 * Before the first page shows, the address says which it will be.
 */
export const navNow = computed(() => navOf(shown.value.name ? shown.value.hash : location.hash, navExtras.value));

/** How many alerts are on now (Monitor's count in the navigation). */
export const alertsOn = signal(0);

/** The version an update would install, while one is ready; '' when none is. */
export const updateReady = signal('');

/** Manufacturers' packages with a newer version, `Example Lighting 1.4.0`. */
export const packagesReady = signal(/** @type {string[]} */ ([]));

/** What the dot on Settings and on its Updates tab says; '' without anything newer. */
export function newsText() {
  const said = [];
  if (updateReady.value) said.push(t('nav.update', { version: updateReady.value }));
  if (packagesReady.value.length) said.push(t('nav.packages', { names: formatList(packagesReady.value) }));
  return said.join(' · ');
}

/**
 * Whether the side nav (1100 px and wider) is folded to the slim rail of
 * icons. It opens in full until the user folds it; this browser keeps the
 * choice (`candela.nav.slim`).
 */
export const navSlim = signal(storage.get('nav.slim', false) === true);

/** Folds the side nav to the slim rail, or opens it in full, and keeps the choice. @param {boolean} slim */
export function setNavSlim(slim) {
  navSlim.value = slim;
  if (slim) storage.set('nav.slim', true);
  else storage.remove('nav.slim');
}
