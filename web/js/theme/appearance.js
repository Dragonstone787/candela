// @ts-check
// How the website looks (Settings → Appearance; docs/design/ui-plan.md, 6.7–6.9):
// the settings the service keeps (GET /api/appearance), and the theme on show,
// put on the page.
//
// At start only the settings and the theme on show are fetched. Candela Light and
// Dark with their own accent (or graphite) need neither the engine nor a role on
// <html>: css/tokens.css draws them. Any other look loads the engine
// (js/theme/engine.js, about 55 KB, only then) and puts the theme's roles on
// <html> (apply.js), and this browser remembers them so the next start paints them
// before anything loads (index.html). When the settings, the theme and the
// website's build are the same at the next start, the look it painted stays: the
// engine loads only when Appearance or "Lighting from the theme" asks for it.
//
// "Like the system" follows the light or dark mode of the device showing the
// page: Windows on this PC, the phone's own on a phone, and the moment it changes
// (Windows' Settings, or an app that switches it by the time of day). "By time"
// follows this device's clock: light from `light_from` until `dark_from`, dark
// the rest of the day. A timer waits for the next of the two times, and the
// page looks at the clock again whenever it is shown or gets the focus, as a
// computer that slept may have missed it.
//
// A Candela-format theme's own CSS is applied after its roles, when the settings
// allow it (js/theme/css.js, loaded only then). The ways back (docs/guide/appearance.md):
// `?safe` in the address shows Candela's own look without the theme or its CSS,
// and Ctrl+Shift+Alt+R, handled in index.html before anything loads, resets the
// appearance; this module follows both.

import { api } from '../lib/api.js';
import { on, store, themeChanged, toast } from '../core.js';
import { computed, signal } from '../base/lit.js';
import { messages } from '../lib/i18n.js';
import { isObj } from '../lib/util.js';
import { forgetLook, rememberLook, rememberedLook, showDensity, showOnPage } from './apply.js';

const tr = messages('shell.look', {
  notFetched: 'It can’t be fetched: {why}',
  reset: 'Back to Candela Light and Dark, like the system (Ctrl+Shift+Alt+R).',
  safe: 'Safe mode: this window shows Candela’s own look, without the theme or its CSS.',
});

/** Candela's own themes for light and for dark, which css/tokens.css draws. */
export const DEFAULTS = /** @type {const} */ ({ light: 'candela-light', dark: 'candela-dark' });

/** @typedef {'system' | 'light' | 'dark' | 'time'} Mode */
/** @typedef {'theme' | 'windows' | 'graphite' | 'lighting'} Accent */
/**
 * The appearance settings (docs/develop/api/themes.md, "Appearance").
 * @typedef {object} Appearance
 * @property {Mode} mode
 * @property {string} [light_from]  with the `time` mode, when light starts: `HH:MM`
 * @property {string} [dark_from]  with the `time` mode, when dark starts: `HH:MM`
 * @property {string} light  the theme for light
 * @property {string} dark  the theme for dark
 * @property {Accent} accent
 * @property {string[]} exact  themes shown with their own colours
 * @property {boolean} custom_css
 * @property {boolean} lighting_from_theme
 * @property {'comfortable' | 'compact'} density
 * @property {string} [language]  the website's language: a tag, or '' for the browser's (language.js)
 * @property {Record<string, Record<string, string>>} parts  changed colours, by theme
 * @property {{ dark: boolean | null, accent: string | null, high_contrast: boolean | null } | null} [system]
 * @property {string | null} [lighting]  the main colour of the running lighting, `#rrggbb`, or null when it has none
 * @property {string} [led_accent]  the accent as the lighting shows it, `#rrggbb` (docs/develop/api/themes.md, "Appearance")
 */
/**
 * A theme as the service sends it (docs/develop/api/themes.md, GET /api/themes).
 * @typedef {object} ThemeInfo
 * @property {string} id
 * @property {'builtin' | 'bundled' | 'user'} origin
 * @property {string} name
 * @property {string} type
 * @property {Record<string, string>} colors
 * @property {{ hex: string, count?: number, syntax?: boolean }[]} [palette]
 * @property {boolean} [css]
 * @property {string} [licence]
 * @property {string} [copyright]
 * @property {Record<string, string>} [source]
 */
/** @typedef {import('./engine.js').Resolved} Resolved */

/** The settings, null until the service first answered. */
export const appearance = signal(/** @type {Appearance | null} */ (null));
/** The accent as the lighting shows it, `#rrggbb`: made for LEDs, not the page's own. Null until the service said. */
export const ledAccent = computed(() => appearance.value?.led_accent || null);
/** The colours of the album cover of the song playing, the main one first: what layers with Album cover on show. */
export const albumColours = signal(/** @type {string[]} */ ([]));
on('status-live', (/** @type {any} */ s) => {
  if (Array.isArray(s?.album) && String(s.album) !== String(albumColours.peek())) albumColours.value = s.album;
});
const darkQuery = matchMedia('(prefers-color-scheme: dark)');
/** Whether this device is in its dark mode now. */
export const systemDark = signal(darkQuery.matches);

/* ─── By time ─── */

/** The times of the `time` mode when the settings have none (docs/develop/api/themes.md). */
export const TIMES = /** @type {const} */ ({ light: '07:00', dark: '19:00' });
/** Minutes after midnight of `HH:MM`, or null. @param {unknown} t */
export function minutesOf(t) {
  const m = typeof t === 'string' ? /^(\d{1,2}):(\d{2})$/.exec(t) : null;
  if (!m || Number(m[1]) > 23 || Number(m[2]) > 59) return null;
  return Number(m[1]) * 60 + Number(m[2]);
}
/**
 * The two times of the `time` mode, in minutes after midnight: when light
 * starts and when dark starts. The defaults where the settings have none or
 * wrong ones.
 * @param {Partial<Appearance> | null | undefined} a
 */
export function timesOf(a) {
  const light = minutesOf(a?.light_from);
  const dark = minutesOf(a?.dark_from);
  return light === null || dark === null || light === dark
    ? { light: /** @type {number} */ (minutesOf(TIMES.light)), dark: /** @type {number} */ (minutesOf(TIMES.dark)) }
    : { light, dark };
}
/**
 * Whether it is dark by the clock at `now`, with light from `light` until
 * `dark` (minutes after midnight; light may run over midnight).
 * @param {{ light: number, dark: number }} times @param {Date} now
 */
export function darkAt({ light, dark }, now) {
  const m = now.getHours() * 60 + now.getMinutes();
  return light < dark ? !(m >= light && m < dark) : m >= dark && m < light;
}
/**
 * When the clock next passes one of the two times after `now`: a Date. Counted
 * in the device's own time, so a day of 23 or 25 hours (summer time) still
 * changes at the time the settings say.
 * @param {{ light: number, dark: number }} times @param {Date} now
 */
export function nextChange({ light, dark }, now) {
  const at = (/** @type {number} */ minutes, /** @type {number} */ days) => new Date(now.getFullYear(), now.getMonth(), now.getDate() + days, Math.floor(minutes / 60), minutes % 60);
  return [light, dark].flatMap((m) => [at(m, 0), at(m, 1)]).filter((d) => d > now).sort((x, y) => +x - +y)[0];
}

/** Whether it is dark by the clock now, in the `time` mode (false in the others). */
export const clockDark = signal(false);
/** The timer that waits for the next change by the clock. */
let clockTimer = 0;
/**
 * Looks at the clock: sets `clockDark`, and waits for the next change with one
 * timer (not a tick every second). Nothing while the mode isn't `time`.
 */
function checkClock() {
  clearTimeout(clockTimer);
  clockTimer = 0;
  const a = appearance.peek();
  if (a?.mode !== 'time') {
    if (clockDark.peek()) clockDark.value = false;
    return;
  }
  const times = timesOf(a);
  const now = new Date();
  const dark = darkAt(times, now);
  if (dark !== clockDark.peek()) clockDark.value = dark;
  // A timer that comes a moment early looks again and waits the rest.
  clockTimer = window.setTimeout(showByClock, Math.max(0, +nextChange(times, now) - +now));
}
/** Looks at the clock and shows the theme for it. */
function showByClock() {
  const was = clockDark.peek();
  checkClock();
  show();
  if (clockDark.peek() !== was) turned();
}

/** Which kind shows now: from the mode, with "Like the system" from the device, by time from the clock. */
export const shownKind = computed(() => {
  const mode = appearance.value?.mode ?? 'system';
  return mode === 'dark' || (mode === 'system' && systemDark.value) || (mode === 'time' && clockDark.value) ? 'dark' : 'light';
});
/** The theme on show, resolved: its roles, where each came from and the contrast report. */
export const resolved = signal(/** @type {Resolved | null} */ (null));
/** Every theme there is (GET /api/themes), once the Appearance page asked for them. */
export const themeList = signal(/** @type {{ themes: ThemeInfo[], problems: { file: string, why: string }[] } | null} */ (null));

/**
 * What shows on the page: the theme's id, the kind on show, whether the theme is
 * dark, and its LED colours once known.
 * @typedef {{ id: string, kind: 'light' | 'dark', dark: boolean, lighting: string[] | null }} OnShow
 */
const onShow = signal(/** @type {OnShow | null} */ (null));
/** Counts changes to the page's colours that `onShow` doesn't tell: a theme's CSS. */
const repainted = signal(0);
const SERIES = ['--series-1', '--series-2', '--series-3', '--series-4', '--series-5', '--series-6', '--series-7', '--series-8'];
/** Whether `theme.lighting` was asked for (wantThemeLighting()). */
let ledsWanted = false;

/**
 * The theme on show, for the rest of the website (docs/develop/website-kit.md, "The
 * theme on show"). Null until the settings came; read it in an effect or a computed
 * to follow it.
 * - `id`, `kind` (light or dark, as the mode and the device have it) and `dark`
 *   (whether the theme's page is dark);
 * - `series`: the eight chart colours as the page has them (--series-1 to -8);
 * - `lighting`: the theme's main colours made bright for LEDs, round the colour
 *   wheel, for "Lighting from the theme"; null until wantThemeLighting() asks
 *   for them, as Candela Light and Dark, and a look kept from the last start,
 *   show without the engine that finds them.
 */
export const theme = computed(() => {
  const s = onShow.value;
  repainted.value;
  if (!s) return null;
  const css = getComputedStyle(document.documentElement);
  return { ...s, series: SERIES.map((p) => css.getPropertyValue(p).trim()) };
});

/**
 * The website's build, from the address this module came from (`/v/<build>/`,
 * docs/develop/api/README.md, "Website files"), or '' when the files come by their own paths,
 * as with `--web-dir`.
 */
const BUILD = /\/v\/([0-9a-f]{16})\//.exec(new URL(import.meta.url).pathname)?.[1] ?? '';

/**
 * What a theme's look depends on besides the settings: the theme as the service
 * sends it, and the engine of this build. '' without a build, as the engine may
 * have changed: the look is then worked out every time.
 * @param {ThemeInfo} t
 */
function stampOf(t) {
  if (!BUILD) return '';
  const text = JSON.stringify(t);
  let h = 2166136261;
  for (let i = 0; i < text.length; i++) h = Math.imul(h ^ text.charCodeAt(i), 16777619);
  return `${BUILD} ${(h >>> 0).toString(16)}`;
}

/** The engine, loaded the first time a look needs it. @type {Promise<typeof import('./engine.js')> | null} */
let enginePromise = null;
export const engine = () => (enginePromise ||= import('./engine.js'));

/**
 * `?safe` in the address: Candela Light or Dark as they ship, without the theme, its
 * parts or its CSS, and nothing remembered for the next start (index.html ignores
 * what was). The settings can still be changed; they show without it.
 */
export const safeMode = new URLSearchParams(location.search).has('safe');

/**
 * The custom CSS of the theme on show: applied, none, turned off in the settings,
 * left out in safe mode, or not applied and why.
 * @typedef {{ id: string, state: 'applied' | 'none' | 'off' | 'safe' | 'problem', why?: string }} CssState
 */
export const themeCss = signal(/** @type {CssState | null} */ (null));
/** css.js, loaded the first time a theme brings CSS. @type {Promise<typeof import('./css.js')> | null} */
let cssPromise = null;

/* ─── Themes ─── */

/** The service's count of theme changes, from the list and from live updates. */
let themesGen = -1;
/** Themes fetched one at a time, by id. @type {Map<string, Promise<ThemeInfo>>} */
const themes = new Map();

/**
 * A theme by its id, fetched once (until the themes change).
 * @param {string} id @returns {Promise<ThemeInfo>}
 */
export function loadTheme(id) {
  const listed = themeList.peek()?.themes.find((t) => t.id === id);
  if (listed) return Promise.resolve(listed);
  let p = themes.get(id);
  if (!p) {
    p = api.get(`/api/themes/${encodeURIComponent(id)}`);
    themes.set(id, p);
    p.catch(() => themes.delete(id));
  }
  return p;
}

/** Fetches every theme for the Appearance page; again after they changed. */
export async function loadThemes() {
  const list = await api.get('/api/themes');
  if (!isObj(list) || !Array.isArray(list.themes)) throw new Error('The service sent no themes.');
  if (typeof list.gen === 'number') themesGen = list.gen;
  const themes = /** @type {ThemeInfo[]} */ (list.themes.filter((t) => isObj(t) && typeof t.id === 'string' && isObj(t.colors)));
  const problems = /** @type {{ file: string, why: string }[]} */ (Array.isArray(list.problems) ? list.problems.filter(isObj) : []);
  themeList.value = { themes, problems };
  return themeList.value;
}

/**
 * A theme as it shows with these settings: its changed parts, the accent, and
 * nudged to read well unless it is shown exactly.
 * @param {Appearance} a @param {string} id
 * @param {{ ownAccent?: boolean }} [o]  ownAccent: the theme's own accent whatever the setting (gallery cards)
 * @returns {Promise<Resolved>}
 */
export async function resolveFor(a, id, { ownAccent = false } = {}) {
  const [E, t] = await Promise.all([engine(), loadTheme(id)]);
  const parts = a.parts?.[id];
  const theme = isObj(parts) && Object.keys(parts).length ? { ...t, colors: { ...t.colors, ...parts } } : t;
  /** @type {{ nudges: boolean, accent?: string, accentFrom?: string }} */
  const opts = { nudges: !a.exact?.includes(id) };
  if (!ownAccent) {
    if (a.accent === 'graphite') opts.accent = 'graphite';
    else if (a.accent === 'windows' && a.system?.accent) Object.assign(opts, { accent: a.system.accent, accentFrom: 'Windows' });
    else if (a.accent === 'lighting' && a.lighting) Object.assign(opts, { accent: a.lighting, accentFrom: 'your lighting' });
  }
  return E.resolve(theme, opts);
}

/**
 * Whether Candela's own CSS shows this kind as it is: Candela Light or Dark,
 * nothing changed, with its own accent or graphite (an accent from Windows or
 * the lighting that isn't known, or the lighting with no main colour, is its own).
 * @param {Appearance} a @param {'light' | 'dark'} kind
 */
export function plainLook(a, kind) {
  const id = a[kind];
  if (id !== DEFAULTS[kind]) return false;
  if (isObj(a.parts?.[id]) && Object.keys(a.parts[id]).length) return false;
  if (a.exact?.includes(id)) return false;
  return a.accent === 'theme' || a.accent === 'graphite' || (a.accent === 'windows' && !a.system?.accent) || (a.accent === 'lighting' && !a.lighting);
}

/** What decides how a kind looks, as text: the same text, the same look. @param {Appearance} a @param {'light' | 'dark'} kind */
function signature(a, kind) {
  const id = a[kind];
  const outside = a.accent === 'windows' ? a.system?.accent : a.accent === 'lighting' ? a.lighting : null;
  return JSON.stringify([id, a.parts?.[id] ?? null, a.exact?.includes(id), a.accent, outside ?? null]);
}

/* ─── Showing it ─── */

/**
 * The mode as this browser remembers it for the next start (apply.js): with
 * `time`, its two times too, so index.html can tell light from dark by the clock.
 * @param {Appearance} a @returns {import('./apply.js').LookMode}
 */
function lookMode(a) {
  if (a.mode !== 'time') return a.mode;
  const { light, dark } = timesOf(a);
  return { mode: 'time', light, dark };
}

/** Counts the looks asked for, so a slow one never replaces a later one. */
let asked = 0;
/** What shows now, and what is on its way, as the mode, the kind and `signature()`. */
let shownSig = '';
let wantedSig = '';

/** Shows the theme the settings and the device's mode call for. */
async function show() {
  const a = appearance.peek();
  if (!a) return;
  const kind = shownKind.peek();
  const sig = `${a.mode} ${kind} ${a.custom_css} ${signature(a, kind)}`;
  if (sig === shownSig || sig === wantedSig) return;
  const mine = ++asked;
  wantedSig = '';
  if (safeMode || plainLook(a, kind)) {
    shownSig = sig;
    const graphite = !safeMode && a.accent === 'graphite';
    showOnPage(null, { kind: a.mode === 'system' ? null : kind, graphite });
    resolved.value = null;
    onShow.value = { id: DEFAULTS[kind], kind, dark: kind === 'dark', lighting: null };
    if (ledsWanted) fillLighting();
    // Candela Light and Dark have no CSS of their own.
    showCss(a[kind], safeMode ? 'safe' : 'none', mine);
    if (safeMode) return;
    rememberLook(lookMode(a), kind, { sig: signature(a, kind), graphite });
    rememberOther(a, kind);
    return;
  }
  wantedSig = sig;
  // The look this browser kept for these settings, if the theme and the build are
  // the same too: index.html painted it, so the engine isn't needed.
  const kept = rememberedLook()?.[kind];
  const mayKeep = !!BUILD && !!kept?.roles && kept.sig === signature(a, kind) && !!kept.stamp;
  if (!mayKeep) engine().catch(() => {});
  let id = a[kind];
  const t = await loadTheme(id).catch(() => null);
  if (mine !== asked) return;
  if (mayKeep && t && kept?.roles && kept.stamp === stampOf(t)) {
    wantedSig = '';
    shownSig = sig;
    showOnPage(kept.roles, { dark: !!kept.dark });
    resolved.value = null;
    onShow.value = { id, kind, dark: !!kept.dark, lighting: null };
    if (ledsWanted) fillLighting();
    rememberLook(lookMode(a));
    rememberOther(a, kind);
    showCss(id, !t.css ? 'none' : a.custom_css ? 'applied' : 'off', mine);
    return;
  }
  // A theme that is gone, or a service that can't be reached: Candela's own meanwhile.
  const r = await resolveFor(a, id).catch(() => resolveFor(a, (id = DEFAULTS[kind])).catch(() => null));
  if (mine !== asked) return;
  wantedSig = '';
  if (!r) return;
  shownSig = sig;
  showOnPage(r.roles, { dark: r.dark });
  resolved.value = r;
  onShow.value = { id, kind, dark: r.dark, lighting: r.lighting };
  rememberLook(lookMode(a), kind, { sig: signature(a, kind), roles: r.roles, dark: r.dark, stamp: id === a[kind] && t ? stampOf(t) : '' });
  rememberOther(a, kind);
  showCss(a[kind], !t?.css ? 'none' : a.custom_css ? 'applied' : 'off', mine);
}

/**
 * Theme `id`'s custom CSS, as the service sends it: text, which `api` would read
 * as JSON where it can.
 * @param {string} id
 */
export async function themeCssOf(id) {
  const res = await fetch(`/api/themes/${encodeURIComponent(id)}/css`, { cache: 'no-store', signal: AbortSignal.timeout(10_000) });
  const text = await res.text();
  if (res.ok) return text;
  let why = text;
  try { why = JSON.parse(text).error || text; } catch { /* the text itself */ }
  throw new Error(String(why).slice(0, 400) || `the service answered ${res.status}`);
}

/**
 * Applies the custom CSS of theme `id` (`want` "applied"), or takes off what was
 * applied, and says how it stands. css.js loads only once a theme has CSS.
 * @param {string} id @param {CssState['state']} want @param {number} mine  show()'s count
 */
async function showCss(id, want, mine) {
  /** @type {CssState} */
  let state = { id, state: want };
  let text = '';
  if (want === 'applied') {
    try {
      text = await themeCssOf(id);
    } catch (e) {
      state = { id, state: 'problem', why: tr('notFetched', { why: e instanceof Error ? e.message : String(e) }) };
    }
  }
  if (mine !== asked) return;
  if (text || cssPromise) {
    const { applyThemeCss } = await (cssPromise ||= import('./css.js'));
    if (mine !== asked) return;
    try {
      applyThemeCss(text);
    } catch (e) {
      state = { id, state: 'problem', why: e instanceof Error ? e.message : String(e) };
    }
    repainted.value++;
  }
  themeCss.value = state;
}

/**
 * Asks for the LED colours of the theme on show (`theme.value.lighting`), for
 * "Lighting from the theme": with Candela Light and Dark, which show without the
 * engine, that loads it once.
 */
export function wantThemeLighting() {
  ledsWanted = true;
  fillLighting();
}

/** Finds the LED colours of a look shown without the engine, once they're wanted. */
async function fillLighting() {
  const s = onShow.peek();
  const a = appearance.peek();
  if (!ledsWanted || !s || s.lighting || !a) return;
  // In safe mode, Candela's own as it ships.
  const r = await resolveFor(safeMode ? { ...a, parts: {}, exact: [], accent: 'theme' } : a, s.id).catch(() => null);
  if (r && onShow.peek() === s) onShow.value = { ...s, lighting: r.lighting };
}

/**
 * Makes sure this browser also remembers the other kind as the settings have
 * it, so the next start in that mode paints it at once. Done when the browser
 * has nothing else to do.
 * @param {Appearance} a @param {'light' | 'dark'} kind  the kind on show
 */
function rememberOther(a, kind) {
  const other = kind === 'dark' ? 'light' : 'dark';
  const sig = signature(a, other);
  if (rememberedLook()?.[other]?.sig === sig) return;
  if (plainLook(a, other)) {
    rememberLook(lookMode(a), other, { sig, graphite: a.accent === 'graphite' });
    return;
  }
  const later = window.requestIdleCallback || ((/** @type {() => void} */ f) => setTimeout(f, 200));
  later(() => {
    Promise.all([resolveFor(a, a[other]), loadTheme(a[other])])
      .then(([r, t]) => { if (appearance.peek() === a) rememberLook(lookMode(a), other, { sig, roles: r.roles, dark: r.dark, stamp: stampOf(t) }); })
      .catch(() => {});
  });
}

/* ─── Changing it ─── */

/** Changes sent and not answered yet: live updates wait for them. */
let pending = 0;
/** Counts the changes sent, so only the last answer counts. */
let sent = 0;
/**
 * When a change was last shown without being saved (previewAppearance), or 0
 * once it is saved: until then, what the service says about older changes
 * doesn't replace it. A preview not saved within PREVIEW_HOLD stops holding.
 */
let previewed = 0;
const PREVIEW_HOLD = 5000;
const previewing = () => previewed > 0 && performance.now() - previewed < PREVIEW_HOLD;

/** @param {Appearance} a */
function take(a) {
  appearance.value = a;
  showDensity(a.density);
  checkClock();
  show();
}

/**
 * The settings with a change made, as the service makes it: `parts` by theme,
 * where null clears a theme's.
 * @param {Appearance} a @param {Partial<Appearance>} patch @returns {Appearance}
 */
function changed(a, patch) {
  const next = { ...a, ...patch };
  if (isObj(patch.parts)) {
    /** @type {Record<string, Record<string, string>>} */
    const parts = { ...a.parts };
    for (const [id, p] of Object.entries(patch.parts)) {
      if (isObj(p)) parts[id] = p;
      else delete parts[id];
    }
    next.parts = parts;
  }
  return next;
}

/**
 * Shows a change without saving it: a colour still being chosen. The next
 * change saved replaces it; answers to changes sent before it, and live
 * updates, wait for that save (or for PREVIEW_HOLD).
 * @param {Partial<Appearance>} patch
 */
export function previewAppearance(patch) {
  const before = appearance.peek();
  if (!before) return;
  sent++;
  previewed = performance.now();
  take(changed(before, patch));
}

/**
 * Changes the settings: they show at once and are saved; the service's answer
 * then counts. If saving fails, the settings come back as the service has them
 * and the error goes to the caller.
 * @param {Partial<Appearance>} patch
 * @returns {Promise<Appearance>}
 */
export async function changeAppearance(patch) {
  const before = appearance.peek();
  if (before) take(changed(before, patch));
  previewed = 0;
  pending++;
  const mine = ++sent;
  try {
    const saved = await api.put('/api/appearance', patch);
    if (mine === sent && isObj(saved)) take(/** @type {Appearance} */ (saved));
    return /** @type {Appearance} */ (saved);
  } catch (e) {
    if (mine === sent) {
      try {
        take(await api.get('/api/appearance'));
      } catch {
        if (before) take(before);
      }
    }
    throw e;
  } finally {
    pending--;
  }
}

/**
 * Back to settings that can't hide anything (POST /api/appearance/reset): like
 * Windows, Candela Light and Dark as they come, the theme's own accent, custom
 * CSS off.
 * @returns {Promise<Appearance>}
 */
export async function resetAppearance() {
  previewed = 0;
  pending++;
  const mine = ++sent;
  try {
    const saved = await api.post('/api/appearance/reset');
    forgetLook();
    if (mine === sent && isObj(saved)) take(/** @type {Appearance} */ (saved));
    return /** @type {Appearance} */ (saved);
  } finally {
    pending--;
  }
}

/* ─── Start ─── */

/**
 * Light turned to dark or back, by the device or the clock: the accent for the
 * lighting is the other theme's now. The service says so by itself only while the
 * lighting shows it.
 */
async function turned() {
  const a = await api.get('/api/appearance').catch(() => null);
  if (isObj(a) && !pending && !previewing()) take(/** @type {Appearance} */ (a));
}

let loading = false;
let started = false;

async function load() {
  if (loading) return;
  loading = true;
  try {
    const a = await api.get('/api/appearance');
    if (isObj(a)) {
      take(/** @type {Appearance} */ (a));
      moveOldSettings(/** @type {Appearance} */ (a));
    }
  } catch {
    // Not reachable yet, or not paired: the next status tries again.
  } finally {
    loading = false;
  }
}

/**
 * The mode and the accent that versions before themes kept in this browser go to
 * the service once, if it still has its defaults and this is the PC Candela runs
 * on; then this browser forgets them.
 * @param {Appearance} a
 */
function moveOldSettings(a) {
  /** @type {unknown} */
  let mode;
  let graphite;
  try {
    mode = JSON.parse(localStorage.getItem('candela.theme') || 'null');
    graphite = JSON.parse(localStorage.getItem('candela.accent2') || 'null') === 'graphite';
    localStorage.removeItem('candela.theme');
    localStorage.removeItem('candela.accent2');
  } catch {
    return;
  }
  /** @type {Partial<Appearance>} */
  const patch = {};
  if (mode === 'light' || mode === 'dark') patch.mode = mode;
  if (graphite) patch.accent = 'graphite';
  const untouched = a.mode === 'system' && a.accent === 'theme' && a.light === DEFAULTS.light && a.dark === DEFAULTS.dark;
  if (Object.keys(patch).length && untouched && store.status?.this_pc !== false) changeAppearance(patch).catch(() => {});
}

/**
 * Shows the look this browser remembers until the service answers, then the
 * service's, and follows its changes (live updates) and the device's light or
 * dark mode.
 */
export function startAppearance() {
  if (started) return;
  started = true;
  darkQuery.addEventListener('change', () => {
    systemDark.value = darkQuery.matches;
    // Following the system, css/tokens.css changed the colours by itself: the
    // canvases of the older pages read them again.
    if ((appearance.peek()?.mode ?? 'system') === 'system') themeChanged();
    show();
    if (appearance.peek()?.mode === 'system') turned();
  });
  // By time: a computer that slept, or a page in the background, may have
  // missed the timer; the clock is read again when the page shows or gets the focus.
  const again = () => {
    if (appearance.peek()?.mode === 'time') showByClock();
  };
  document.addEventListener('visibilitychange', () => { if (document.visibilityState === 'visible') again(); });
  addEventListener('focus', again);
  addEventListener('pageshow', again);
  // Ctrl+Shift+Alt+R (index.html took the look off and asked the service to reset).
  addEventListener('candela-reset-look', () => {
    shownSig = wantedSig = '';
    asked++;
    clearTimeout(clockTimer);
    const kind = systemDark.peek() ? 'dark' : 'light';
    onShow.value = { id: DEFAULTS[kind], kind, dark: kind === 'dark', lighting: null };
    if (ledsWanted) fillLighting();
    if (cssPromise) cssPromise.then(({ applyThemeCss }) => applyThemeCss(''));
    themeCss.value = null;
    toast(tr('reset'), { kind: 'ok' });
  });
  if (safeMode) toast(tr('safe'), { kind: 'info' });
  on('live-appearance', (/** @type {{ appearance?: unknown }} */ m) => {
    if (!pending && !previewing() && isObj(m.appearance)) take(/** @type {Appearance} */ (m.appearance));
  });
  on('live-themes', (/** @type {{ gen?: unknown }} */ m) => {
    if (typeof m.gen !== 'number' || m.gen === themesGen) return;
    themesGen = m.gen;
    themes.clear();
    shownSig = wantedSig = '';
    if (themeList.peek()) loadThemes().catch(() => {}).finally(show);
    else show();
  });
  // A connection that was lost, or paused while the page was hidden, may have
  // missed changes: the look, and the themes when their list is on show.
  on('reconnected', () => {
    turned();
    if (!themeList.peek()) return;
    const was = themesGen;
    loadThemes().then(() => {
      if (themesGen === was) return;
      themes.clear();
      shownSig = wantedSig = '';
      show();
    }, () => {});
  });
  // The first status means the service answers and this screen may read it.
  on('status', () => { if (!appearance.peek()) load(); });
  if (store.status) load();
}
