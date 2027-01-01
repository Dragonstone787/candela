// @ts-check
// The pages in the navigation (docs/develop/website-frame.md, "The frame"): the side nav and
// its slim rail, the rail, the phone's tab bar and its More sheet, the page header's breadcrumbs,
// search and the `G` shortcuts all come from this list. A page whose address is
// under another one's (lib/route.js, MOUNTS: `#/modules/extensions/capture`)
// belongs to that one's item, unless it is in the list itself: Device capture
// is, while its module is on (an `optional` page, shown by `navShows`),
// and then its address is its own item's, not Modules'. This module is pure (no
// DOM, no signals): the shell hands it which optional pages show
// (shell/state.js, `navExtras`). Screens have no page of their own: each is on its
// device's Screen tab in Devices, and the on-screen display is a page here.

import { MOUNTS } from '../lib/route.js';
import { t } from './words.js';

/**
 * A page in the navigation: its address (`#/<name>`), its icon in the sprite of
 * index.html, the key after `G` that opens it, the section it is listed under
 * (Home has none and comes first), whether it is in the phone's tab bar, and
 * whether the navigation puts it at its foot, under the Now row (`foot`:
 * Modules and Settings; the More sheet lists them last). `key` is '' for a
 * page without a `G` shortcut. `optional`: listed only while the shell says so
 * (Device capture, while its module is on and this is the PC Candela
 * runs on: `extraPages`).
 * @typedef {{ name: string, icon: string, key: string, section?: Section, tabBar?: boolean, foot?: boolean, optional?: boolean }} NavPage
 */
/**
 * The navigation's sections (plan 3.1), in their order: the hardware, what the
 * system does, and what runs by itself.
 * @typedef {'hardware' | 'system' | 'automation'} Section
 */

/** @type {readonly NavPage[]} */
export const NAV = Object.freeze([
  { name: 'home', icon: 'home', key: 'h', tabBar: true },
  { name: 'devices', icon: 'devices', key: 'd', section: 'hardware', tabBar: true },
  { name: 'lighting', icon: 'lighting', key: 'l', section: 'hardware', tabBar: true },
  { name: 'cooling', icon: 'fan', key: 'c', section: 'hardware', tabBar: true },
  { name: 'audio', icon: 'audio', key: 'a', section: 'hardware' },
  { name: 'keyboard', icon: 'k-keyboard', key: 'k', section: 'hardware' },
  { name: 'performance', icon: 'performance', key: 'p', section: 'system' },
  { name: 'monitor', icon: 'pulse', key: 'm', section: 'system' },
  { name: 'osd', icon: 'osd', key: 's', section: 'system' },
  { name: 'capture', icon: 'capture', key: '', section: 'system', optional: true },
  { name: 'games', icon: 'games', key: 'g', section: 'automation' },
  { name: 'profiles', icon: 'profiles', key: 'r', section: 'automation' },
  { name: 'modules', icon: 'modules', key: 'o', foot: true },
  { name: 'settings', icon: 'settings', key: ',', foot: true },
]);

/** @type {readonly Section[]} */
const SECTIONS = ['hardware', 'system', 'automation'];

/** The optional pages' modules (`optional_modules` of `GET /api/status`), by page. */
const OPTIONAL = /** @type {Readonly<Record<string, string>>} */ ({ capture: 'capture' });

/**
 * The optional pages the navigation shows, from `GET /api/status`: Device
 * capture while its module is on, on the PC Candela runs on only (it
 * captures that PC's USB; elsewhere its page could do nothing).
 * @param {Record<string, any> | null | undefined} status
 * @returns {ReadonlySet<string>}
 */
export function extraPages(status) {
  const mods = Array.isArray(status?.optional_modules) ? status.optional_modules : [];
  if (status?.this_pc === false) return new Set();
  return new Set(Object.entries(OPTIONAL).filter(([, mod]) => mods.includes(mod)).map(([page]) => page));
}

/** Whether page `p` is in the navigation, with the optional pages `extras` shown. @param {NavPage} p @param {ReadonlySet<string>} extras */
export const navShows = (p, extras) => !p.optional || extras.has(p.name);

/**
 * The pages `which` keeps, by section, in order: those without one first
 * (Home, as `section: ''`), then each section that keeps a page. The foot's
 * pages are in none: each navigation lists them at its own foot.
 * @param {(p: NavPage) => boolean} [which]
 * @returns {{ section: Section | '', pages: NavPage[] }[]}
 */
export function navSections(which = (/** @type {NavPage} */ p) => !p.optional) {
  const kept = NAV.filter((p) => !p.foot && which(p));
  return /** @type {(Section | '')[]} */ (['', ...SECTIONS])
    .map((section) => ({ section, pages: kept.filter((p) => (p.section ?? '') === section) }))
    .filter((s) => s.pages.length);
}

/** A section's name, over its pages. @param {Section} section */
export const sectionLabel = (section) => t(/** @type {any} */ (`section.${section}`));

/** A page's name in the navigation. @param {string} name */
export const navLabel = (name) => t(/** @type {any} */ (`page.${name}`));

/** A page's address: its own, or where it is mounted (`#/modules/extensions/capture`). @param {string} name */
export const navHref = (name) => {
  const mount = Object.keys(MOUNTS).find((k) => MOUNTS[k] === name);
  return `#/${mount ?? name}`;
};

/**
 * The navigation item an address belongs to: an optional page shown in
 * `extras` whose address it is or is under (`#/modules/extensions/capture/…` is
 * Device capture while that shows), else its first part, when that is a page in
 * the navigation (`#/modules/extensions/capture` is Modules while Device capture
 * isn't listed); '' for none (the kit's page). An address without one is Home.
 * @param {string} hash  An address as the router shows it (redirects done).
 * @param {ReadonlySet<string>} [extras]  The optional pages shown.
 */
export function navOf(hash, extras = new Set()) {
  const own = NAV.find((p) => p.optional && extras.has(p.name) && (hash === navHref(p.name) || hash.startsWith(`${navHref(p.name)}/`)));
  if (own) return own.name;
  const first = /^#\/([\w-]+)/.exec(hash)?.[1];
  if (!first) return 'home';
  return NAV.some((p) => p.name === first && !p.optional) ? first : '';
}

/**
 * The breadcrumbs above a page whose address is under another page's: its
 * parents, each a link (`#/modules/extensions/capture` has Modules: Extensions was a
 * tab, and no page now). Other
 * pages say their own, if any (the page header's `crumbs`). An optional page
 * the navigation lists (`extras`) has none: its own item says where it is.
 * @param {string} name  The router's page name (lib/route.js).
 * @param {ReadonlySet<string>} [extras]  The optional pages shown.
 * @returns {{ label: string, href: string }[]}
 */
export function mountCrumbs(name, extras = new Set()) {
  const path = Object.keys(MOUNTS).find((k) => MOUNTS[k] === name);
  if (!path || extras.has(name)) return [];
  const parent = path.split('/')[0];
  return [{ label: navLabel(parent), href: navHref(parent) }];
}
