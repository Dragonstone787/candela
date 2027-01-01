// @ts-check
// The website's language (Settings › General › Language; docs/develop/translations.md,
// "How it works"): which one shows, and loading its words.
//
// The setting is the service's (`language` of GET /api/appearance): a language
// tag, or '' for the browser's language when the website has it, else English.
// This browser remembers it, so the next start shows the language before the
// service answers; when the service's setting differs (changed on another
// screen), the page loads again in it.
//
// The translations are modules per language and area (js/i18n/<language>/<area>.js,
// lib/i18n.js): the shell's area loads before the shell draws, and a page's
// areas load before the page's module (core.js, loadPage), so a page may call
// t() as its module loads. English needs nothing loaded.

import { addMessages, language, pickLanguage, setLanguage, setMakersWords } from './lib/i18n.js';

/** The areas that have translations: a file js/i18n/<language>/<area>.js for each language but English. */
export const AREAS = /** @type {const} */ (['shell', 'home', 'devices', 'lighting', 'cooling', 'audio', 'keyboard', 'games', 'profiles', 'modules', 'performance', 'monitor', 'osd', 'screens', 'sessions', 'settings', 'effects', 'service', 'readings', 'catalogue', 'guides', 'system', 'drivers']);

/**
 * The areas a page needs, by the page's name, when not only its own: the
 * modules it imports from other pages bring their words.
 * @type {Record<string, readonly string[]>}
 */
export const PAGE_AREAS = {
  // What a graphics card did has its words with Performance.
  home: ['home', 'devices', 'cooling', 'readings', 'service', 'performance'],
  // Why a graphics card's fans can't be set (its Cooling tab) has its words with Performance.
  // A keyboard's key test draws it with the Keybinds page's controls.
  devices: ['devices', 'screens', 'cooling', 'lighting', 'readings', 'drivers', 'performance', 'service', 'keyboard'],
  // Why a graphics card's fans can't be set has its words with Performance.
  cooling: ['cooling', 'readings', 'service', 'performance'],
  // What happened has its words on Home; the names of the graphics cards are rows like those of Settings.
  monitor: ['monitor', 'readings', 'home', 'sessions', 'settings', 'service', 'performance'],
  osd: ['osd', 'readings'],
  screens: ['screens', 'readings', 'drivers'],
  // What the import of audio settings says about the other programs is with the service's texts.
  audio: ['audio', 'settings', 'service'],
  // A game's last sessions are on its page, all of them in the Monitor. Its own
  // effects and events open the animation editor, whose words are with Lighting.
  games: ['games', 'service', 'readings', 'sessions', 'guides', 'lighting'],
  lighting: ['lighting', 'service', 'readings'],
  // A profile's hotkey is set in the Keybinds page's dialog.
  // The settings of mice a profile can change have their words with the drivers; the
  // running profile's picture, its menu and name, with Lighting.
  profiles: ['profiles', 'cooling', 'keyboard', 'service', 'settings', 'readings', 'drivers', 'lighting'],
  modules: ['modules', 'settings', 'catalogue'],
  // Updates lists the manufacturers' packages, whose words are with Modules.
  settings: ['settings', 'readings', 'system', 'modules'],
  performance: ['performance', 'service', 'monitor', 'readings'],
  'gpu-test': ['performance', 'service'],
  capture: ['devices'],
};

const KEY = 'candela.language';

/** The setting as this browser remembers it: a tag, or '' for the browser's language. */
function remembered() {
  try { return localStorage.getItem(KEY) ?? ''; } catch { return ''; }
}

/** @param {string} choice */
function remember(choice) {
  try {
    if (choice) localStorage.setItem(KEY, choice);
    else localStorage.removeItem(KEY);
  } catch { /* private mode */ }
}

/** The language to show for a setting. @param {string} choice */
const shownFor = (choice) => pickLanguage(choice, globalThis.navigator?.languages ?? [globalThis.navigator?.language ?? 'en']);

/** Areas loading or loaded, by name. @type {Map<string, Promise<void>>} */
const loads = new Map();

/**
 * Loads the words of `area` in the language on show, once; resolves at once for
 * English or an area without translations, and with English when its file can't
 * be loaded.
 * @param {string} area
 * @returns {Promise<void>}
 */
export function loadArea(area) {
  const lang = language();
  if (lang === 'en' || !(/** @type {readonly string[]} */ (AREAS)).includes(area)) return Promise.resolve();
  let load = loads.get(area);
  if (!load) {
    load = import(`./i18n/${lang}/${area}.js`).then(
      (m) => addMessages(m.default),
      (e) => console.warn(`Couldn't load the ${lang} words of ${area}:`, e),
    );
    loads.set(area, load);
  }
  return load;
}

/** The devices the packages' words were asked for (makersWordsFor). */
let makersFor = '';
/**
 * Asks what the manufacturers' packages say in the language on show, when `devices` are
 * others than the last time: a package's words count only for its own connected devices.
 * @param {any[]} devices  as GET /api/devices answers
 * @returns {Promise<void>}
 */
export async function makersWordsFor(devices) {
  const theirs = language() !== 'en' && Array.isArray(devices) && devices.some((d) => String(d?.info?.driver ?? d?.driver ?? '').startsWith('maker_'));
  const now = theirs ? JSON.stringify(devices.map((d) => [d.id, d.enabled, d.zones?.map((/** @type {any} */ z) => z.name), d.options?.map((/** @type {any} */ o) => o.label)])) : '';
  if (now === makersFor) return;
  makersFor = now;
  try {
    const r = now ? await fetch(`/api/makers/texts/${language()}`) : null;
    if (makersFor === now) setMakersWords(r?.ok ? await r.json() : {});
  } catch { makersFor = ''; }
}

/** Has the packages' words asked for again with the devices: a package was added, updated or removed. */
export const forgetMakersWords = () => { makersFor = '?'; };

/** Loads the words page `name` shows: its own area's and those of PAGE_AREAS. @param {string} name */
export function loadPageWords(name) {
  return Promise.all((PAGE_AREAS[name] ?? [name]).map(loadArea)).then(() => {});
}

/**
 * Sets the language from what this browser remembers, puts it on <html lang>,
 * and loads the shell's words. Before the shell draws.
 */
export function startLanguage() {
  const lang = shownFor(remembered());
  setLanguage(lang);
  document.documentElement.lang = lang;
  return loadArea('shell');
}

/** The setting this browser follows: a tag, or '' for the browser's language. */
export const languageChoice = () => remembered();

/**
 * Follows the service's setting (GET /api/appearance, `language`): when it
 * shows another language than the page does, the page loads again in it.
 * @param {unknown} choice
 */
export function followLanguage(choice) {
  if (typeof choice !== 'string') return;
  const before = remembered();
  if (choice === before) return;
  remember(choice);
  // A browser that keeps nothing (its storage is blocked) would load the page again
  // and again: it stays in the browser's language.
  if (remembered() === choice && shownFor(choice) !== language()) location.reload();
}
