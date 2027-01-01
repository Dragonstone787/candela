// @ts-check
// Settings › Appearance (docs/develop/themes.md): three cards on the
// Settings page's board.
//
// - Look: the colour scheme (like the system, light, dark, or by time with its two
//   times), density and the accent;
// - the theme on show, by its name: its colours, whether everyone can read it (a
//   side sheet each), lighting from the theme and its custom CSS;
// - Themes (./appearance-gallery.js), as wide as the page: a tile for each theme or
//   light and dark pair (GET /api/themes names the pair). A tile sets both halves,
//   an orb one; a pair's halves can go with halves of other pairs. Its "…" has
//   Duplicate, and for the user's own Edit, Export and Delete. Create theme (the
//   two-colour editor), Add theme (a file or Open VSX, ./theme-import.js, in a side
//   sheet) and Reset are in the card's head.
//
// A change shows at once and can be undone. The page loads this right after its
// first frame (../settings.js), so the theme engine loads with it and not at the
// start; the page's address says which side sheet is open (`sheet`), and
// `sheetclosed` tells the page that it was closed.

import { CdElement } from '../../base/element.js';
import { html, live, nothing } from '../../base/lit.js';
import { api } from '../../lib/api.js';
import { enc } from '../../lib/util.js';
import { toast } from '../../kit/toast.js';
import '../../kit/card.js';
import '../../kit/layout.js';
import '../../kit/segmented.js';
import '../../kit/select.js';
import '../../kit/switch.js';
import '../../kit/button.js';
import '../../kit/display.js';
import '../../kit/input.js';
import '../../kit/menu.js';
import '../../kit/contrast-report.js';
import '../../kit/sheet.js';
import './theme-import.js';
import { exportTheme, freeId, makeOwn } from './theme-parts.js';
import './appearance-gallery.js';
import { status } from '../../state.js';
import { boardCard, opener, row } from './board.js';
import {
  appearance, changeAppearance, clockDark, DEFAULTS, loadTheme, loadThemes, minutesOf, resetAppearance, resolveFor, safeMode, shownKind,
  themeCss, themeCssOf, themeList, timesOf,
} from '../../theme/appearance.js';
import { messages } from '../../lib/i18n.js';

/** @typedef {import('../../theme/appearance.js').Appearance} Appearance */
/** @typedef {import('../../theme/appearance.js').ThemeInfo} ThemeInfo */
/** @typedef {import('../../theme/engine.js').Resolved} Resolved */
/** @typedef {import('../../kit/contrast-report.js').ContrastRow} ContrastRow */
/** @typedef {'light' | 'dark'} Kind */
/**
 * A theme as GET /api/themes lists it, with the theme it goes with (`pair`, its
 * id) and their name together (`family`) when it has one.
 * @typedef {ThemeInfo & { pair?: unknown, family?: unknown }} Listed
 */
/**
 * A light and a dark theme that go together, shown as one card.
 * @typedef {{ value: string, name: string, tag: string, light: ThemeInfo, dark: ThemeInfo }} Pair
 */
/** @typedef {import('./appearance-gallery.js').Family} Family */
/** @typedef {import('../../theme/appearance.js').Mode} Mode */

/** The words it shows, in one place for translations. */
const tr = messages('settings.appearance', {
  loading: 'Loading the appearance settings…',
  safeMode: 'Safe mode.',
  safeModeText: 'This window shows Candela’s own look, without the theme or its CSS. Changes are saved, and show once you {link}.',
  safeModeLink: 'leave safe mode',
  notSaved: 'Not saved: {why}',
  notReset: 'Not reset: {why}',
  resetDone: 'Back to Candela Light and Dark, like the system.',
  scheme: 'Colour scheme',
  schemeDeviceLight: 'Follows this device’s light or dark mode (light now).',
  schemeDeviceDark: 'Follows this device’s light or dark mode (dark now).',
  schemeLight: 'Always the theme for light.',
  schemeDark: 'Always the theme for dark.',
  schemeTimeLight: 'Light and dark by the clock of the device you’re looking from (light now).',
  schemeTimeDark: 'Light and dark by the clock of the device you’re looking from (dark now).',
  system: 'System',
  byTime: 'By time',
  look: 'Look',
  lightHours: 'Light hours',
  until: 'to',
  lightFrom: 'Light from',
  darkFrom: 'Dark from',
  timesNowDark: 'Dark now, light from {next}.',
  timesNowLight: 'Light now, dark from {next}.',
  sameTime: 'Light and dark can’t start at the same time.',
  setSystem: 'Like the system: light or dark as the device is.',
  setLight: 'Light, whatever the time or the system.',
  setDark: 'Dark, whatever the time or the system.',
  setTime: 'By time: light from {light} until {dark}, dark the rest of the day.',
  timesSet: 'Light from {light} until {dark}, dark the rest of the day.',
  theme: 'Themes',
  themeText: 'Two orbs: a light and dark pair. The card picks both, an orb one half.',
  themeHelp: 'Candela’s own, T3 Code’s and VS Code colour themes. A theme you pick shows at once; Undo in the message that follows takes it back. The colour scheme says whether the theme for light or for dark shows. To share one of yours, export it: whoever gets the file adds it with Add theme.',
  createTheme: 'Create theme',
  addTheme: 'Add theme',
  openFile: 'Open a theme file…',
  searchOpenVsx: 'Search Open VSX…',
  cantShow: 'The themes can\'t be shown.',
  loadingThemes: 'Loading the themes…',
  badFiles: { one: 'A theme file can’t be used.', other: '{n} theme files can’t be used.' },
  light: 'Light',
  dark: 'Dark',
  pairSystemLight: 'Now showing {shown}, and {other} when the system is light.',
  pairSystemDark: 'Now showing {shown}, and {other} when the system is dark.',
  pairTimeLight: 'Now showing {shown}, and {other} in the light hours.',
  pairTimeDark: 'Now showing {shown}, and {other} in the dark hours.',
  pairForLight: 'Now showing {shown}, with {other} for light.',
  pairForDark: 'Now showing {shown}, with {other} for dark.',
  nowShowing: 'Now showing {name}.',
  showsLightHours: '{name} shows in the light hours.',
  showsDarkHours: '{name} shows in the dark hours.',
  showsSystemLight: '{name} shows when the system is light.',
  showsSystemDark: '{name} shows when the system is dark.',
  bothNames: '{light} and {dark}',
  copyName: '{name} copy',
  duplicated: 'Added {name}.',
  deleted: 'Deleted {name}.',
  notDeleted: 'Not deleted: {why}',
  notBack: 'Not brought back: {why}',
  myTheme: 'My theme',
  colours: 'Colours',
  coloursChanged: { one: '{n} changed', other: '{n} changed' },
  coloursOwn: 'As the theme has them',
  read: 'Contrast',
  readAll: 'Everyone can read it',
  readLow: { one: '{n} hard to read', other: '{n} hard to read' },
  readHelp: 'Candela never refuses a theme. When a colour is too faint to read, only that colour is moved lighter or darker until it passes: 4.5 : 1 for text, 3 : 1 for lines, focus and controls (WCAG AA), 7 : 1 for text in high-contrast themes.',
  checking: 'Checking…',
  exact: 'Use {name}\'s exact colours',
  exactHelp: 'Colours are no longer moved to read well, except warnings and text on the accent.',
  cssWhat: 'Only Candela-format themes bring CSS. It can restyle anything but warnings, and it can’t load files.',
  cssApplied: '{name}’s own CSS is applied.',
  cssOff: '{name} brings CSS of its own, not applied while this is off.',
  cssSafe: 'Safe mode leaves it out in this window.',
  cssNone: '{name} has no CSS of its own.',
  cssProblem: '{name}’s CSS isn’t applied.',
  accentSafe: 'Safe mode shows Candela’s own accent in this window.',
  accentLighting: 'Now from your lighting: {colour}.',
  accentNoLighting: 'Your lighting has no main colour now, so the theme’s accent shows.',
  density: 'Density',
  densityText: 'Compact fits more on a screen. A touch screen keeps the comfortable sizes.',
  accent: 'Accent colour',
  accentText: 'For buttons, selections, switches and focus, made readable on every theme. My lighting takes the main colour of the running effect, and changes when the effect or the profile does.',
  themeLighting: 'Colours for lighting',
  themeLightingText: 'The Lighting page’s palette picker offers “From the theme”: the theme’s main colours, made bright for LEDs.',
  customCss: 'Custom CSS',
  cssNotApplied: 'Not applied',
  cssNoneShort: 'This theme has none',
  reset: 'Reset appearance',
  resetText: 'Goes back to Candela Light and Dark, like the system, with the theme’s own accent, and turns custom CSS off. Your themes stay.',
  resetHelp: 'When this page can’t be used: Ctrl+Shift+Alt+R in the window, Reset theme in the tray menu, candela theme reset in a terminal, or ?safe at the end of the address.',
  tagYours: 'Yours',
  accentTheme: 'The theme’s',
  accentWindows: 'Windows’',
  accentWindowsUnknown: 'Windows’ (not known here)',
  accentPc: 'This PC’s (Windows)',
  accentPcUnknown: 'This PC’s (Windows, not known)',
  accentGraphite: 'Graphite',
  accentMine: 'My lighting',
  comfortable: 'Comfortable',
  compact: 'Compact',
  roleText: 'Text',
  roleText2: 'Secondary text',
  roleText3: 'Faint text',
  roleLinks: 'Links',
  roleOnAccent: 'Text on the accent',
  roleBad: 'Problems',
  roleWarn: 'Warnings',
  roleOk: 'OK',
  roleAccent: 'Accent',
  roleFocus: 'Focus ring',
  roleLine: 'Lines',
  roleLineStrong: 'Field borders',
  roleSeries: 'Chart lines',
  roleTile: 'Kinds of reading',
  roleCanvasMoved: 'Background, moved so that OK, warnings and problems look different',
});

const ORIGIN = { builtin: 0, bundled: 1, user: 2 };
const TAG = { builtin: 'Candela', bundled: 'VS Code', user: tr('tagYours') };
/** T3 Code's themes come with Candela too; their source is T3 Code's repository. @param {ThemeInfo} t */
const fromT3 = (t) => t.origin === 'bundled' && t.source?.extension === 't3code';
/** Where a theme comes from, as its card's tag says. @param {ThemeInfo} t */
const tagOf = (t) => (fromT3(t) ? 'T3 Code' : TAG[t.origin] || '');
/** A theme's group in the galleries: Candela's own, T3 Code's, the VS Code themes, the user's. @param {ThemeInfo} t */
const groupOf = (t) => (fromT3(t) ? 0.5 : ORIGIN[t.origin] ?? 3);
/**
 * The accents, as the list names them. Windows' is the PC's (the service reads
 * it there), so another computer or a phone calls it the PC's.
 */
const ACCENTS = {
  theme: tr('accentTheme'), windows: tr('accentWindows'), windowsUnknown: tr('accentWindowsUnknown'),
  pc: tr('accentPc'), pcUnknown: tr('accentPcUnknown'), graphite: tr('accentGraphite'), lighting: tr('accentMine'),
};
const SCHEMES = [{ value: 'system', label: tr('system') }, { value: 'light', label: tr('light') }, { value: 'dark', label: tr('dark') }, { value: 'time', label: tr('byTime') }];
const DENSITIES = [{ value: 'comfortable', label: tr('comfortable') }, { value: 'compact', label: tr('compact') }];
/** The lines of the contrast report: a role (or a family of roles) and what it is. */
const REPORT = [
  ['canvas', tr('roleCanvasMoved')], ['text', tr('roleText')], ['text-2', tr('roleText2')], ['text-3', tr('roleText3')], ['accent-text', tr('roleLinks')],
  ['on-accent', tr('roleOnAccent')], ['bad', tr('roleBad')], ['warn', tr('roleWarn')], ['ok', tr('roleOk')],
  ['accent', tr('roleAccent')], ['focus', tr('roleFocus')], ['line', tr('roleLine')], ['line-strong', tr('roleLineStrong')],
  ['series', tr('roleSeries')], ['tile', tr('roleTile')],
];

/** A copy's name, as Duplicate makes it. @param {string} name */
const copyName = (name) => tr('copyName', { name }).slice(0, 48);
/** What the colour scheme does, as its description says. @param {Mode} mode @param {boolean} dark */
const schemeText = (mode, dark) => tr(/** @type {const} */ ({
  system: dark ? 'schemeDeviceDark' : 'schemeDeviceLight', light: 'schemeLight', dark: 'schemeDark', time: dark ? 'schemeTimeDark' : 'schemeTimeLight',
})[mode]);
/** Safe mode's note, with the way out as a link. @param {string} href */
function safeModeText(href) {
  const [before, after = ''] = tr('safeModeText').split('{link}');
  return html`${before}<a href=${href}>${tr('safeModeLink')}</a>${after}`;
}

/** Whether a theme is dark (or high contrast on dark). @param {ThemeInfo} t */
const isDark = (t) => t.type === 'dark' || t.type === 'hc';
/**
 * Its name as the gallery shows it; from its id ("candela-light": "Candela Light")
 * while the list isn't there yet. @param {ThemeInfo | undefined} t @param {string} id
 */
const nameOf = (t, id) => t?.name || id.split(/[-_]+/).map((w) => w.charAt(0).toUpperCase() + w.slice(1)).join(' ');
/**
 * The galleries' order: Candela's own first and T3 Code's (as the service lists
 * them), then the VS Code themes that come with Candela, then the user's, by name.
 * @param {ThemeInfo} x @param {ThemeInfo} y @param {string} [xName] @param {string} [yName]
 */
const order = (x, y, xName = x.name, yName = y.name) => groupOf(x) - groupOf(y)
  || (x.origin === 'builtin' || fromT3(x) ? 0 : xName.localeCompare(yName));

/**
 * The light and dark pairs among the themes: a theme and the one it names as
 * its pair, when that one is of the other kind and names no other. A theme
 * whose pair is missing, or of its own kind, stays on its own.
 * @param {ThemeInfo[]} themes @returns {Pair[]}
 */
function pairsOf(themes) {
  const byId = new Map(themes.map((t) => [t.id, /** @type {Listed} */ (t)]));
  const used = new Set();
  /** @type {Pair[]} */
  const pairs = [];
  for (const t of byId.values()) {
    const o = typeof t.pair === 'string' ? byId.get(t.pair) : undefined;
    if (!o || isDark(o) === isDark(t) || used.has(t.id) || used.has(o.id) || (typeof o.pair === 'string' && o.pair !== t.id)) continue;
    used.add(t.id).add(o.id);
    const [light, dark] = isDark(t) ? [o, t] : [t, o];
    const name = familyOf(light, dark);
    const tag = tagOf(light);
    pairs.push({ value: `${light.id}+${dark.id}`, name, tag: tag === name ? '' : tag, light, dark });
  }
  return pairs.sort((p, q) => order(p.light, q.light, p.name, q.name));
}

/**
 * A pair's name: their family, else the words both names start with
 * (Solarized, for Solarized Light and Solarized Dark), else both names.
 * @param {Listed} light @param {Listed} dark
 */
function familyOf(light, dark) {
  const family = [light.family, dark.family].find((f) => typeof f === 'string' && f.trim());
  if (typeof family === 'string') return family.trim();
  const a = light.name.split(' ');
  const b = dark.name.split(' ');
  let n = 0;
  while (n < Math.min(a.length, b.length) && a[n] === b[n]) n++;
  return n ? a.slice(0, n).join(' ') : tr('bothNames', { light: light.name, dark: dark.name });
}

/**
 * The gallery's cards: each light and dark pair as one, the other themes alone,
 * in the galleries' order (Candela's own first).
 * @param {ThemeInfo[]} themes @returns {Family[]}
 */
function familiesOf(themes) {
  const pairs = pairsOf(themes);
  const paired = new Set(pairs.flatMap((p) => [p.light.id, p.dark.id]));
  /** @type {(Family & { first: ThemeInfo })[]} */
  const all = [
    ...pairs.map((p) => ({
      key: p.value, name: p.name, tag: p.tag, light: p.light, dark: p.dark, mine: p.light.origin === 'user' && p.dark.origin === 'user',
      first: p.light,
    })),
    ...themes.filter((t) => !paired.has(t.id)).map((t) => ({
      key: t.id, name: t.name, tag: tagOf(t), [isDark(t) ? 'dark' : 'light']: t, mine: t.origin === 'user', first: t,
    })),
  ];
  return all.sort((x, y) => order(x.first, y.first, x.name, y.name)).map(({ first, ...f }) => f);
}

/** When light or dark starts in the By time scheme, as `HH:MM`. @param {Partial<Appearance>} a @param {Kind} kind */
function timeText(a, kind) {
  const m = timesOf(a)[kind];
  return `${String(Math.floor(m / 60)).padStart(2, '0')}:${String(m % 60).padStart(2, '0')}`;
}

/**
 * The report's lines from the engine's pairs: for each role the pair that reads
 * worst against its target, and the chart and tile colours as one line each.
 * @param {Resolved} r @returns {ContrastRow[]}
 */
function reportRows(r) {
  /** @type {Map<string, import('../../theme/engine.js').Pair>} */
  const worst = new Map();
  for (const p of r.pairs) {
    const key = p.moved ? p.moved : p.fg.startsWith('series-') ? 'series' : p.fg.startsWith('tile-') ? 'tile' : p.fg;
    const w = worst.get(key);
    if (!w || p.ratio / p.target < w.ratio / w.target) worst.set(key, p);
  }
  return REPORT.filter(([k]) => worst.has(k)).map(([k, label]) => {
    const p = /** @type {import('../../theme/engine.js').Pair} */ (worst.get(k));
    return { label, fg: r.roles[p.fg], bg: r.roles[p.bg], ratio: p.ratio, target: p.target, ...(p.was !== undefined ? { was: p.was } : {}) };
  });
}

export class CdAppearanceSettings extends CdElement {
  static properties = {
    sheet: {},
    error: { state: true },
    report: { state: true },
    views: { state: true },
    edited: { state: true },
  };

  constructor() {
    super();
    /** The side sheet open, from the page's address: `theme-parts`, `contrast`, `theme-import`, '' for none. */
    this.sheet = '';
    /** Why the themes couldn't be loaded. @type {string | null} */
    this.error = null;
    /** The theme on show (its id), resolved for the report and the parts, and the settings it was made for. @type {{ for: string, id: string, r: Resolved } | null} */
    this.report = null;
    /** The gallery's miniatures: each theme's roles, by theme and settings. @type {Map<string, Record<string, string>>} */
    this.views = new Map();
    /** The list the miniatures were made from. @type {unknown} */
    this.viewsOf = null;
    this.drawing = false;
    /** The settings the report on its way is for. */
    this.reportFor = '';
    /** The theme whose parts Edit opened ('' for the one on show), and it resolved. */
    this.editId = '';
    /** @type {{ for: string, id: string, r: Resolved } | null} */
    this.edited = null;
    this.editedFor = '';
    /** A time being typed is saved a moment after it stops changing. */
    this.timeTimer = 0;
    /** What Add theme's menu chose, done once its sheet is open. @type {'' | 'file' | 'search'} */
    this.adding = '';
  }

  connectedCallback() {
    super.connectedCallback();
    // Every opening shows the themes as they are now.
    loadThemes().then(() => { this.error = null; }, (e) => { this.error = e?.message || String(e); });
  }

  /** Whether this screen may change the settings (only the PC Candela runs on). */
  get here() {
    return status.value?.this_pc !== false;
  }

  /* ─── The gallery's miniatures and the report, made with the engine ─── */

  /** What decides a miniature's look. @param {Appearance} a @param {string} id */
  viewKey(a, id) {
    return JSON.stringify([id, a.parts?.[id] ?? null, !!a.exact?.includes(id)]);
  }

  /** @param {import('../../base/lit.js').PropertyValues<this>} changed */
  willUpdate(changed) {
    // Edit's theme is the sheet's: opened from the row, it is the one on show.
    if (changed.has('sheet') && changed.get('sheet') === 'theme-parts') this.editId = '';
  }

  /** @param {import('../../base/lit.js').PropertyValues<this>} changed */
  updated(changed) {
    super.updated(changed);
    const a = appearance.peek();
    const list = themeList.peek();
    if (!a || !list) return;
    if (this.viewsOf !== list) {
      // New themes (or changed ones): every miniature is made again.
      this.viewsOf = list;
      this.views = new Map();
    }
    this.drawMissing(a, list.themes);
    this.makeReport(a);
    this.makeEdited(a);
  }

  /**
   * Makes the miniatures that are missing between frames, so opening the page
   * never waits for all of them: the first four, then as many as about 8 ms of a
   * frame allows (one takes well under a millisecond once the themes are here).
   * @param {Appearance} a @param {ThemeInfo[]} all
   */
  async drawMissing(a, all) {
    if (this.drawing) return;
    const missing = all.filter((t) => !this.views.has(this.viewKey(a, t.id)));
    if (!missing.length) return;
    this.drawing = true;
    const of = this.viewsOf;
    const make = (/** @type {ThemeInfo} */ t) => resolveFor(a, t.id, { ownAccent: true })
      .then((r) => /** @type {const} */ ([this.viewKey(a, t.id), r.roles]), () => null);
    try {
      for (let first = true; missing.length; first = false) {
        const until = performance.now() + 8;
        const made = [];
        do made.push(...await Promise.all(missing.splice(0, 4).map(make)));
        while (!first && missing.length && performance.now() < until);
        if (this.life.aborted) return;
        // Themes that changed meanwhile: these were made from the old ones.
        if (this.viewsOf !== of) break;
        // Made for settings that changed meanwhile, they are still right for their keys.
        const next = new Map(this.views);
        for (const m of made) if (m) next.set(m[0], m[1]);
        this.views = next;
        if (appearance.peek() !== a) break;
        // On after that frame is painted, so these show first.
        await new Promise((r) => requestAnimationFrame(() => setTimeout(r)));
      }
    } finally {
      this.drawing = false;
    }
    // Settings or themes that changed meanwhile get their miniatures too.
    const now = appearance.peek();
    const list = themeList.peek();
    if (!this.life.aborted && now && list) this.drawMissing(now, list.themes);
  }

  /** The report on the theme on show, as it shows. @param {Appearance} a */
  async makeReport(a) {
    const kind = shownKind.peek();
    const key = JSON.stringify([a.mode, kind, a[kind], a.parts?.[a[kind]] ?? null, a.exact, a.accent, a.system?.accent ?? null]);
    if (this.report?.for === key || this.reportFor === key) return;
    this.reportFor = key;
    const id = a[kind];
    const r = await resolveFor(a, id).catch(() => null);
    if (this.life.aborted || this.reportFor !== key || !r) return;
    this.report = { for: key, id, r };
  }

  /**
   * The theme whose parts are being edited, when it isn't the one on show (Edit
   * on a theme's card), resolved as it would show.
   * @param {Appearance} a
   */
  async makeEdited(a) {
    const id = this.editId;
    if (!id || id === this.report?.id) {
      if (this.edited) this.edited = null;
      return;
    }
    const key = JSON.stringify([id, a.parts?.[id] ?? null, a.exact, a.accent, a.system?.accent ?? null]);
    if (this.edited?.for === key || this.editedFor === key) return;
    this.editedFor = key;
    const r = await resolveFor(a, id).catch(() => null);
    if (this.life.aborted || this.editedFor !== key) return;
    this.edited = r ? { for: key, id, r } : null;
  }

  /* ─── Changes ─── */

  /**
   * Saves a change; on failure says why. Returns whether it was saved.
   * @param {Partial<Appearance>} patch
   */
  async change(patch) {
    try {
      await changeAppearance(patch);
      return true;
    } catch (e) {
      toast(tr('notSaved', { why: e?.message || e }), { kind: 'error' });
      return false;
    }
  }

  /**
   * Saves a change and says so with `said`, with Undo putting back what the
   * change replaced.
   * @param {Partial<Appearance>} patch @param {(a: Appearance) => string} said  from the settings saved
   */
  async changeUndoable(patch, said) {
    const a = appearance.peek();
    if (!a) return;
    const before = /** @type {Partial<Appearance>} */ (Object.fromEntries(Object.keys(patch).map((k) => [k, a[/** @type {keyof Appearance} */ (k)]])));
    if (!await this.change(patch)) return;
    const now = appearance.peek() ?? a;
    toast(said(now), { kind: 'ok', undo: () => { this.change(before); } });
  }

  /** The colour scheme picked. @param {Mode} mode */
  setMode(mode) {
    const a = appearance.peek();
    if (!a || a.mode === mode) return;
    this.changeUndoable({ mode }, (n) => (mode === 'time'
      ? tr('setTime', { light: timeText(n, 'light'), dark: timeText(n, 'dark') })
      : tr(mode === 'light' ? 'setLight' : mode === 'dark' ? 'setDark' : 'setSystem')));
  }

  /**
   * A time of the By time scheme, typed: saved once it stops changing for a
   * moment (a time field changes with each digit).
   * @param {Kind} kind @param {string} value
   */
  setTime(kind, value) {
    clearTimeout(this.timeTimer);
    this.timeTimer = window.setTimeout(() => {
      const a = appearance.peek();
      const m = minutesOf(value);
      if (!a || m === null) return;
      const other = timesOf(a)[kind === 'light' ? 'dark' : 'light'];
      if (m === other) {
        toast(tr('sameTime'), { kind: 'error' });
        this.requestUpdate();
        return;
      }
      const key = kind === 'light' ? 'light_from' : 'dark_from';
      if (minutesOf(a[key]) === m) return;
      this.changeUndoable({ [key]: value }, (n) => tr('timesSet', { light: timeText(n, 'light'), dark: timeText(n, 'dark') }));
    }, 600);
  }

  /**
   * A card or an orb of the gallery: the ids to use for light, for dark or both.
   * One half alone becomes the theme for its kind; in the Light or Dark scheme a
   * theme of the other kind switches the scheme, so it shows. Both halves leave
   * the scheme, so Like the system and By time switch between them.
   * @param {{ light?: string, dark?: string }} ids
   */
  async pick(ids) {
    const a = appearance.peek();
    const themes = themeList.peek()?.themes ?? [];
    const find = (/** @type {string | undefined} */ id) => (id ? themes.find((t) => t.id === id) : undefined);
    const light = find(ids.light);
    const dark = find(ids.dark);
    if (!a || (!light && !dark)) return;
    this.editId = '';
    if (light && dark) {
      if (a.light === light.id && a.dark === dark.id) return;
      const before = { light: a.light, dark: a.dark };
      if (!await this.change({ light: light.id, dark: dark.id })) return;
      const kind = shownKind.peek();
      const other = kind === 'light' ? 'dark' : 'light';
      const pair = { light, dark };
      const said = a.mode === 'system' ? (other === 'light' ? 'pairSystemLight' : 'pairSystemDark')
        : a.mode === 'time' ? (other === 'light' ? 'pairTimeLight' : 'pairTimeDark')
          : other === 'light' ? 'pairForLight' : 'pairForDark';
      toast(tr(said, { shown: pair[kind].name, other: pair[other].name }), { kind: 'ok', undo: () => { this.change(before); } });
      return;
    }
    const kind = light ? 'light' : 'dark';
    const t = /** @type {ThemeInfo} */ (light ?? dark);
    if (a[kind] === t.id) return;
    const before = { mode: a.mode, light: a.light, dark: a.dark };
    /** @type {Partial<Appearance>} */
    const patch = { [kind]: t.id };
    if ((a.mode === 'light' || a.mode === 'dark') && a.mode !== kind) patch.mode = kind;
    if (!await this.change(patch)) return;
    const shows = shownKind.peek() === kind;
    toast(shows ? tr('nowShowing', { name: t.name }) : tr(a.mode === 'time' ? (kind === 'light' ? 'showsLightHours' : 'showsDarkHours')
      : kind === 'light' ? 'showsSystemLight' : 'showsSystemDark', { name: t.name }), { kind: 'ok', undo: () => { this.change(before); } });
  }

  /** What a card's action does. @param {{ action: string, family: Family }} detail */
  act({ action, family }) {
    const halves = /** @type {ThemeInfo[]} */ ([family.light, family.dark].filter(Boolean));
    if (action === 'duplicate') this.duplicate(family);
    else if (action === 'export') for (const t of halves) exportTheme(t.id);
    else if (action === 'delete') this.deleteTheme(family);
    else if (action === 'edit') {
      // The half on show, else the one of the kind on show, else the only one.
      const a = appearance.peek();
      const kind = shownKind.peek();
      const t = halves.find((x) => a?.[kind] === x.id) ?? family[kind] ?? halves[0];
      this.editId = t.id;
      this.requestUpdate();
      location.hash = '#/settings/appearance/theme-parts';
    }
  }

  /**
   * A theme as the file `PUT /api/themes/{id}` takes, with the colours changed in
   * Settings and its custom CSS.
   * @param {ThemeInfo} t @param {{ name?: string, family?: string, pair?: string | null }} [o]
   */
  async fileOf(t, o = {}) {
    const full = /** @type {ThemeInfo & { family?: string, pair?: string }} */ (await loadTheme(t.id));
    const parts = appearance.peek()?.parts?.[t.id] ?? {};
    /** @type {Record<string, unknown>} */
    const file = { name: o.name ?? full.name, type: full.type, colors: { ...full.colors, ...parts } };
    for (const k of /** @type {const} */ (['palette', 'licence', 'copyright', 'source'])) if (full[k]) file[k] = full[k];
    const family = o.family ?? full.family;
    if (family) file.family = family;
    const pair = o.pair === undefined ? full.pair : o.pair;
    if (pair) file.pair = pair;
    if (full.css) file.candela = { css: await themeCssOf(t.id) };
    return file;
  }

  /** Duplicate: a copy of the theme (both halves of a pair, still a pair) as the user's own. @param {Family} f */
  async duplicate(f) {
    const taken = new Set((themeList.peek()?.themes ?? []).map((t) => t.id));
    const halves = /** @type {ThemeInfo[]} */ ([f.light, f.dark].filter(Boolean));
    const ids = halves.map((t) => {
      const id = freeId(copyName(t.name), taken);
      taken.add(id);
      return id;
    });
    const name = copyName(f.name);
    try {
      const files = await Promise.all(halves.map((t, i) => this.fileOf(t, {
        name: copyName(t.name),
        family: halves.length === 2 ? name : undefined,
        pair: halves.length === 2 ? ids[1 - i] : null,
      })));
      for (const [i, file] of files.entries()) await api.put(`/api/themes/${enc(ids[i])}`, file);
    } catch (e) {
      toast(tr('notSaved', { why: e?.message || e }), { kind: 'error' });
      return;
    }
    await loadThemes().catch(() => {});
    toast(tr('duplicated', { name }), {
      kind: 'ok',
      undo: async () => {
        for (const id of ids) await api.del(`/api/themes/${enc(id)}`).catch(() => {});
        loadThemes().catch(() => {});
      },
    });
  }

  /**
   * Delete one of the user's themes (both halves of a pair). Where it was in use,
   * the service puts Candela Light or Dark in its place; Undo saves it again
   * and puts it back.
   * @param {Family} f
   */
  async deleteTheme(f) {
    const a = appearance.peek();
    if (!a || !f.mine) return;
    const halves = /** @type {ThemeInfo[]} */ ([f.light, f.dark].filter(Boolean));
    /** @type {Record<string, unknown>[]} */
    let files;
    try {
      files = await Promise.all(halves.map((t) => this.fileOf(t)));
      for (const t of halves) await api.del(`/api/themes/${enc(t.id)}`);
    } catch (e) {
      toast(tr('notDeleted', { why: e?.message || e }), { kind: 'error' });
      return;
    }
    if (halves.some((t) => t.id === this.editId)) this.editId = '';
    const before = { light: a.light, dark: a.dark, parts: Object.fromEntries(halves.filter((t) => a.parts?.[t.id]).map((t) => [t.id, a.parts[t.id]])) };
    await loadThemes().catch(() => {});
    toast(tr('deleted', { name: f.name }), {
      kind: 'ok',
      undo: async () => {
        try {
          for (const [i, t] of halves.entries()) await api.put(`/api/themes/${enc(t.id)}`, files[i]);
          await loadThemes();
          await changeAppearance(before);
        } catch (e) {
          toast(tr('notBack', { why: e?.message || e }), { kind: 'error' });
        }
      },
    });
  }

  async reset() {
    const a = appearance.peek();
    if (!a) return;
    const before = {
      mode: a.mode, light: a.light, dark: a.dark, accent: a.accent, custom_css: a.custom_css, exact: a.exact,
      parts: { [DEFAULTS.light]: a.parts?.[DEFAULTS.light] ?? null, [DEFAULTS.dark]: a.parts?.[DEFAULTS.dark] ?? null },
    };
    try {
      await resetAppearance();
    } catch (e) {
      toast(tr('notReset', { why: e?.message || e }), { kind: 'error' });
      return;
    }
    toast(tr('resetDone'), { kind: 'ok', undo: () => { this.change(before); } });
  }

  /* ─── The page ─── */

  /** Each theme's roles for the gallery, by its id, as the settings have it. @param {Appearance} a @param {ThemeInfo[]} themes */
  rolesById(a, themes) {
    /** @type {Map<string, Record<string, string>>} */
    const out = new Map();
    for (const t of themes) {
      const r = this.views.get(this.viewKey(a, t.id));
      if (r) out.set(t.id, r);
    }
    return out;
  }

  /** The colour scheme and its two times (always there, off unless By time), density and the accent. @param {Appearance} a */
  lookCard(a) {
    const off = !this.here;
    const windows = a.system?.accent;
    // A list, as Windows' own accent setting is: four choices side by side don't fit a row.
    const accents = [
      { value: 'theme', label: ACCENTS.theme },
      { value: 'windows', label: this.here ? (windows ? ACCENTS.windows : ACCENTS.windowsUnknown) : windows ? ACCENTS.pc : ACCENTS.pcUnknown, disabled: !windows },
      { value: 'graphite', label: ACCENTS.graphite },
      { value: 'lighting', label: ACCENTS.lighting },
    ];
    const time = (/** @type {Kind} */ kind) => html`<cd-input class="time" type="time" label=${tr(kind === 'light' ? 'lightFrom' : 'darkFrom')} hide-label
      .value=${timeText(a, kind)} ?disabled=${off || a.mode !== 'time'}
      @change=${(/** @type {Event} */ e) => this.setTime(kind, String(/** @type {any} */ (e.target).value ?? ''))}></cd-input>`;
    return boardCard(tr('look'), html`
      ${row({
        id: 'scheme', heading: tr('scheme'), help: schemeText(a.mode, shownKind.value === 'dark'),
        content: html`<cd-segmented small label=${tr('scheme')} hide-label .options=${SCHEMES} .value=${a.mode} ?disabled=${off}
          @change=${(/** @type {Event} */ e) => this.setMode(/** @type {any} */ (e.target).value)}></cd-segmented>`,
      })}
      ${row({
        id: 'scheme-times', heading: tr('lightHours'),
        help: a.mode === 'time' ? tr(clockDark.value ? 'timesNowDark' : 'timesNowLight', { next: timeText(a, clockDark.value ? 'light' : 'dark') }) : '',
        content: html`${time('light')}<span class="settings-muted">${tr('until')}</span>${time('dark')}`,
      })}
      ${row({
        id: 'density', heading: tr('density'), help: tr('densityText'),
        content: html`<cd-segmented small label=${tr('density')} hide-label .options=${DENSITIES} .value=${a.density === 'compact' ? 'compact' : 'comfortable'} ?disabled=${off}
          @change=${(/** @type {Event} */ e) => this.change({ density: /** @type {any} */ (e.target).value })}></cd-segmented>`,
      })}
      ${row({
        id: 'accent', heading: tr('accent'), help: `${tr('accentText')} ${this.accentStatus(a)}`.trim(),
        content: html`<cd-select class="grow" label=${tr('accent')} hide-label .options=${accents} .value=${a.accent} ?disabled=${off}
          @change=${(/** @type {Event} */ e) => this.change({ accent: /** @type {any} */ (e.target).value })}></cd-select>`,
      })}`);
  }

  /** The theme on show: its colours and its contrast (side sheets), and what it may do. @param {Appearance} a @param {ThemeInfo[]} themes */
  shownCard(a, themes) {
    const off = !this.here;
    const id = a[shownKind.value];
    const changed = Object.keys(a.parts?.[id] ?? {}).length;
    const rows = this.report ? reportRows(this.report.r) : null;
    const low = rows?.filter((r) => r.ratio < r.target).length ?? 0;
    const css = themeCss.value?.id === id ? themeCss.value : null;
    const problem = css?.state === 'problem';
    const name = nameOf(themes.find((t) => t.id === id), id);
    return boardCard(name, html`
      ${row({
        id: 'theme-parts', heading: tr('colours'), anywhere: true,
        content: opener('#/settings/appearance/theme-parts', tr('colours'), changed ? tr('coloursChanged', { n: changed }) : tr('coloursOwn')),
      })}
      ${row({
        id: 'contrast', heading: tr('read'), help: tr('readHelp'), anywhere: true,
        content: opener('#/settings/appearance/contrast', tr('read'), !rows ? tr('checking') : low ? tr('readLow', { n: low }) : tr('readAll'),
          { tone: !rows ? '' : low ? 'warn' : 'ok' }),
      })}
      ${row({
        id: 'theme-lighting', heading: tr('themeLighting'), help: tr('themeLightingText'),
        content: html`<cd-switch label=${tr('themeLighting')} hide-label .checked=${a.lighting_from_theme} ?disabled=${off}
          @change=${(/** @type {Event} */ e) => this.change({ lighting_from_theme: /** @type {any} */ (e.target).checked })}></cd-switch>`,
      })}
      ${row({
        id: 'custom-css', heading: tr('customCss'),
        help: [tr('cssWhat'), problem ? `${tr('cssProblem', { name })} ${css?.why || ''}`.trim() : this.cssHelp(a, themes)].filter(Boolean).join(' '),
        aside: problem ? `${tr('cssNotApplied')}${css?.why ? `: ${css.why}` : ''}` : css?.state === 'none' ? tr('cssNoneShort') : '', tone: problem ? 'warn' : '',
        content: html`<cd-switch label=${tr('customCss')} hide-label .checked=${a.custom_css} ?disabled=${off}
          @change=${(/** @type {Event} */ e) => this.change({ custom_css: /** @type {any} */ (e.target).checked })}></cd-switch>`,
      })}`);
  }

  /** Add theme's menu: the sheet for more themes, then its file dialog or its search. @param {'file' | 'search'} how */
  #openAdd(how) {
    this.adding = how;
    if (this.sheet === 'theme-import') this.#add();
    else location.hash = '#/settings/appearance/theme-import';
  }

  /** What the menu chose, once the sheet has drawn its content. */
  async #add() {
    const how = this.adding;
    this.adding = '';
    const importer = /** @type {import('./theme-import.js').CdThemeImport | null} */ (this.querySelector('cd-theme-import'));
    // The file's place draws its field a moment after the importer.
    await importer?.updateComplete;
    await /** @type {import('../../base/element.js').CdElement | null | undefined} */ (importer?.querySelector('cd-file-drop'))?.updateComplete;
    if (how === 'file') importer?.openFile();
    else importer?.focusSearch();
  }

  /** The themes: a tile each, Reset, Create theme and Add theme. @param {Appearance} a @param {ThemeInfo[]} themes */
  themesCard(a, themes) {
    const problems = themeList.value?.problems || [];
    const actions = html`<cd-button small ghost icon="reset" id="setting-reset" label=${tr('reset')} title=${`${tr('resetText')} ${tr('resetHelp')}`}
        ?disabled=${!this.here} @click=${() => this.reset()}></cd-button>
      <cd-button small icon="palette" label=${tr('createTheme')} ?disabled=${!this.here}
        @click=${() => this.create()}></cd-button>
      <cd-menu id="setting-theme-import" placement="bottom-end" label=${tr('addTheme')} .items=${[
        { label: tr('openFile'), icon: 'folder', disabled: !this.here, run: () => this.#openAdd('file') },
        { label: tr('searchOpenVsx'), icon: 'search', disabled: !this.here, run: () => this.#openAdd('search') },
      ]}><cd-button small icon="plus" label=${tr('addTheme')} ?disabled=${!this.here}></cd-button></cd-menu>`;
    return html`<cd-card level="2" data-part="card" class="st-wide" id="setting-theme" heading=${tr('theme')}
      help=${`${tr('themeText')} ${tr('themeHelp')} ${tr('resetText')} ${tr('resetHelp')}`} .actions=${actions}>
      ${this.error ? html`<cd-note tone="bad" heading=${tr('cantShow')} text=${this.error}></cd-note>` : nothing}
      ${themes.length ? html`<cd-theme-gallery label=${tr('theme')} .families=${familiesOf(themes)} light=${a.light} dark=${a.dark}
          shown=${shownKind.value} .views=${this.rolesById(a, themes)} ?disabled=${!this.here}
          @pick=${(/** @type {CustomEvent} */ e) => this.pick(e.detail)} @action=${(/** @type {CustomEvent} */ e) => this.act(e.detail)}></cd-theme-gallery>`
        : this.error ? nothing : html`<p class="settings-muted" role="status">${tr('loadingThemes')}</p>`}
      ${problems.length ? html`<cd-note tone="warn" heading=${tr('badFiles', { n: problems.length })}
        text=${problems.slice(0, 5).map((p) => `${p.file}: ${p.why}`).join('. ')}></cd-note>` : nothing}
    </cd-card>`;
  }

  /** Create theme: the two-colour editor, from the colours on show. */
  create() {
    const roles = this.report?.r.roles;
    const hex = (/** @type {string | undefined} */ v, /** @type {string} */ or) => (typeof v === 'string' && /^#[0-9a-f]{6}/i.test(v) ? v.slice(0, 7) : or);
    makeOwn({ name: tr('myTheme'), background: hex(roles?.canvas, '#16181d'), accent: hex(roles?.accent, '#7c6cff') });
  }

  /** Whether everyone can read the theme on show, and the switch for its exact colours. @param {Appearance} a @param {ThemeInfo[]} themes */
  readBody(a, themes) {
    const id = a[shownKind.value];
    const name = nameOf(themes.find((t) => t.id === id), id);
    const r = this.report?.r;
    return html`${r ? html`<cd-contrast-report .rows=${reportRows(r)}></cd-contrast-report>` : html`<p class="settings-muted" role="status">${tr('checking')}</p>`}
      <cd-switch label=${tr('exact', { name })} help=${tr('exactHelp')} .checked=${!!a.exact?.includes(id)}
        ?disabled=${!this.here} @change=${(/** @type {Event} */ e) => this.change({
          exact: /** @type {any} */ (e.target).checked ? [...(a.exact || []).filter((x) => x !== id), id] : (a.exact || []).filter((x) => x !== id),
        })}></cd-switch>`;
  }

  /** The side sheet's content: a theme's colours, its contrast, or more themes. @param {Appearance} a @param {ThemeInfo[]} themes */
  sheetBody(a, themes) {
    if (this.sheet === 'theme-parts') {
      // The theme being edited, else the one on show.
      const parts = this.editId && this.edited?.id === this.editId ? this.edited : this.report;
      return html`<cd-theme-parts .here=${this.here} .themeId=${parts?.id || ''} .resolved=${parts?.r || null}></cd-theme-parts>`;
    }
    if (this.sheet === 'contrast') return this.readBody(a, themes);
    return this.sheet === 'theme-import' ? html`<cd-theme-import .here=${this.here}></cd-theme-import>` : nothing;
  }

  /**
   * What the custom CSS switch says about the theme on show (what custom CSS
   * is, `cssWhat`, is behind its "?").
   * @param {Appearance} a @param {ThemeInfo[]} themes
   */
  cssHelp(a, themes) {
    const id = a[shownKind.value];
    const name = nameOf(themes.find((t) => t.id === id), id);
    const s = themeCss.value?.id === id ? themeCss.value : null;
    if (!s) return '';
    if (s.state === 'applied') return tr('cssApplied', { name });
    if (s.state === 'off') return tr('cssOff', { name });
    if (s.state === 'safe') return tr('cssSafe');
    if (s.state === 'none') return tr('cssNone', { name });
    return '';
  }

  /** What the accent shows now, when it follows the lighting. @param {Appearance} a */
  accentStatus(a) {
    if (a.accent !== 'lighting') return '';
    if (safeMode) return tr('accentSafe');
    return a.lighting ? tr('accentLighting', { colour: a.lighting }) : tr('accentNoLighting');
  }

  render() {
    const a = appearance.value;
    if (!a) return html`<p class="settings-muted" role="status">${tr('loading')}</p>`;
    const themes = [...(themeList.value?.themes || [])].sort((x, y) => order(x, y));
    const id = this.editId || a[shownKind.value];
    const heading = { 'theme-parts': nameOf(themes.find((t) => t.id === id), id), contrast: tr('read'), 'theme-import': tr('addTheme') }[this.sheet] ?? '';
    return html`${safeMode ? html`<cd-note tone="warn" heading=${tr('safeMode')} .text=${safeModeText(location.pathname + location.hash)}></cd-note>` : nothing}
      <cd-grid pack min="520px" class="st-board">${this.lookCard(a)}${this.shownCard(a, themes)}${this.themesCard(a, themes)}</cd-grid>
      <cd-sheet class="st-sheet" heading=${heading} .open=${live(!!heading)}
        .body=${() => html`<div class="st-sheet-body st-bare">${this.sheetBody(a, themes)}</div>`}
        @open=${() => { if (this.adding) this.#add(); }}
        @close=${(/** @type {Event} */ e) => { if (e.target === e.currentTarget) this.dispatchEvent(new Event('sheetclosed')); }}></cd-sheet>`;
  }
}
customElements.define('cd-appearance-settings', CdAppearanceSettings);
