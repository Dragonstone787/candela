// The pretend service and the helpers of the Appearance tests (appearance.test.js
// and appearance-parts.test.js): Candela's own and the bundled themes (T3 Code's
// and the VS Code ones) as the real service lists them, with their pairs, the
// theme files of the import tests, and appearance settings kept and changed as
// the real one does.
import { readFileSync, readdirSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { reply, until } from './harness.js';
import { resolve } from '../../js/theme/engine.js';

const THEMES_DIR = new URL('../../../crates/candela-daemon/src/themes/', import.meta.url);

/**
 * Candela's own and the bundled themes as GET /api/themes lists them. Their
 * files name their pairs, which the service sends as they are, since both
 * halves of each are there.
 * @param {'builtin' | 't3' | 'bundled'} dir
 */
function themesFrom(dir) {
  const at = new URL(`${dir}/`, THEMES_DIR);
  const origin = dir === 'builtin' ? 'builtin' : 'bundled';
  return readdirSync(at).filter((f) => f.endsWith('.json')).sort().map((f) => {
    const t = JSON.parse(readFileSync(new URL(f, at), 'utf8'));
    delete t.$schema;
    return { id: f.replace(/\.json$/, ''), origin, css: false, ...t };
  });
}
/** @param {any[]} themes @param {string[]} ids */
const inOrder = (themes, ids) => ids.map((id) => /** @type {any} */ (themes.find((t) => t.id === id)));
/** T3 Code's themes in the service's order, that of `FILES` in themes/t3.rs. */
const T3_ORDER = [...readFileSync(new URL('t3.rs', THEMES_DIR), 'utf8').matchAll(/include_str!\("t3\/([a-z0-9-]+)\.json"\)/g)].map((m) => m[1]);
export const THEMES = [
  ...inOrder(themesFrom('builtin'), ['candela-light', 'candela-dark', 'candela-hc']),
  ...inOrder(themesFrom('t3'), T3_ORDER),
  ...themesFrom('bundled'),
];
export const LIGHT = THEMES.filter((t) => t.type === 'light' || t.type === 'hcLight').map((t) => t.id);
export const DARK = THEMES.filter((t) => t.type === 'dark' || t.type === 'hc').map((t) => t.id);
/**
 * The pairs the theme files name, as the page lists them: Candela's first, T3
 * Code's in the service's order, then the others by name. Every light theme
 * that ships is in one, so the page has no gallery of light themes alone.
 */
export const PAIRS = [
  'candela-light+candela-dark', 't3-code-light+t3-code-dark', 't3-chat-light+t3-chat-dark', 't3-grove-light+t3-grove-dark',
  't3-ocean-light+t3-ocean-dark', 't3-ember-light+t3-ember-dark', 't3-iris-light+t3-iris-dark', 'catppuccin-latte+catppuccin-mocha',
  'github-light+github-dark', 'gruvbox-light+gruvbox-dark', 'rose-pine-dawn+rose-pine', 'solarized-light+solarized-dark',
];
/** The dark themes without a pair, in their gallery's order. */
export const LONE_DARK = ['candela-hc', 'dracula', 'nord', 'one-dark-pro', 'tokyo-night'];

/**
 * The theme files the import tests open, and what the service answers for each
 * (expected.json, which a test of the service checks against its own answers).
 */
export const FIXTURES = new URL('../fixtures/theme-import/', import.meta.url);
export const fixture = (/** @type {string} */ name) => fileURLToPath(new URL(name, FIXTURES));
export const EXPECTED = JSON.parse(readFileSync(fixture('expected.json'), 'utf8'));
/** A light theme of the user's without a pair: Twins Light, added on its own. */
export const LONE_LIGHT = (() => {
  const t = structuredClone(EXPECTED['twins.vsix'].themes.find((/** @type {any} */ x) => x.name === 'Twins Light'));
  delete t.index;
  delete t.pair;
  delete t.family;
  return { id: 'twins-light', ...t };
})();
export const byId = (/** @type {string} */ id) => [...THEMES, LONE_LIGHT].find((t) => t.id === id);
/** A theme's canvas as the engine makes it, as the page sets it on <html>. */
export const canvasOf = (/** @type {string} */ id) => resolve(byId(id)).roles.canvas;
export const TOKENS = /** @type {Record<string, string>} */ ({ 'ember.json': 't-ember', 'twins.vsix': 't-twins' });
/** Open VSX's themes for "twins", as the service's search gives them. */
export const FOUND = [
  { namespace: 'candela-tests', name: 'twins-theme', display_name: 'Twins', description: 'A light and a dark theme that go together.', version: '1.0.0', licence: 'MIT', downloads: 1234 },
  { namespace: 'dracula-theme', name: 'theme-dracula', display_name: 'Dracula Theme Official', description: 'The official Dracula theme.', version: '2.25.1', licence: 'MIT', downloads: 483792 },
];

export const DEFAULTS = {
  mode: 'system', light: 'candela-light', dark: 'candela-dark', light_from: '07:00', dark_from: '19:00', accent: 'theme', exact: [], custom_css: true,
  lighting_from_theme: false, density: 'comfortable', parts: {}, system: { dark: null, accent: null, high_contrast: null }, lighting: null,
  led_accent: '#2669ff',
};

/**
 * A pretend service: the status, what the settings page asks for, the themes,
 * and appearance settings it keeps and changes as the real one does. It reads
 * the fixtures' files (and only those, sent as they are) as expected.json says,
 * keeps the themes picked, and searches and installs from a pretend Open VSX.
 * @param {{ appearance?: Record<string, unknown>, here?: boolean, slow?: Promise<unknown>, mine?: any[] }} [o]
 *   slow: GET /api/appearance waits for it. mine: the user's own themes.
 */
export function service({ appearance = {}, here = true, slow, mine = [] } = {}) {
  const state = { appearance: /** @type {Record<string, any>} */ ({ ...structuredClone(DEFAULTS), ...appearance }), themes: [...THEMES, ...mine], gen: 1 };
  /** An import waiting for the user's pick: saving the picks keeps them as the user's themes. @param {string} file */
  const stage = (file) => {
    const staged = { import: TOKENS[file], ...structuredClone(EXPECTED[file]) };
    api[`POST /api/themes/import/${staged.import}`] = (/** @type {{ body: { pick: number[] } }} */ { body }) => {
      const picks = body.pick.map((i) => structuredClone(staged.themes.find((/** @type {any} */ x) => x.index === i)));
      const ids = picks.map((t) => t.name.toLowerCase().replace(/[^a-z0-9]+/g, '-'));
      picks.forEach((t, n) => {
        // Both halves of a pair picked: each names the other by its new id.
        const other = t.pair === undefined ? -1 : picks.findIndex((o) => o.index === t.pair);
        if (other >= 0) t.pair = ids[other];
        else { delete t.pair; delete t.family; }
        delete t.index;
        const saved = { id: ids[n], ...t };
        state.themes.push(saved);
        api[`/api/themes/${ids[n]}`] = saved;
      });
      state.gen++;
      return { ids };
    };
    return staged;
  };
  /** @type {Record<string, unknown>} */
  const api = {
    '/api/status': { this_pc: here, version: '0.1.19', platform: 'test' },
    '/api/settings': {},
    '/api/screens': [],
    '/api/adapters': {},
    // The shell asks whether there is an update when the status comes.
    '/api/update': {},
    'GET /api/appearance': async () => {
      if (slow) await slow;
      return state.appearance;
    },
    'PUT /api/appearance': (/** @type {{ body: any }} */ { body }) => {
      const a = state.appearance;
      for (const [k, v] of Object.entries(body)) {
        if (k !== 'parts') a[k] = v;
        else for (const [id, p] of Object.entries(/** @type {Record<string, unknown>} */ (v))) if (p === null) delete a.parts[id]; else a.parts[id] = p;
      }
      return a;
    },
    'POST /api/appearance/reset': () => {
      const a = state.appearance;
      Object.assign(a, { mode: 'system', light: 'candela-light', dark: 'candela-dark', accent: 'theme', custom_css: false });
      delete a.parts['candela-light'];
      delete a.parts['candela-dark'];
      a.exact = a.exact.filter((/** @type {string} */ id) => !id.startsWith('candela-'));
      return a;
    },
    '/api/themes': () => ({ themes: state.themes, problems: [], gen: state.gen }),
    'POST /api/themes/import': (/** @type {{ query: URLSearchParams, request: import('playwright-core').Request }} */ { query, request }) => {
      const name = query.get('name') || '';
      const sent = request.postDataBuffer();
      const known = TOKENS[name] && sent && sent.equals(readFileSync(fixture(name)));
      if (!known || request.headers()['content-type'] !== 'application/octet-stream') {
        return reply(400, { error: 'the file is neither a theme (JSON) nor an extension (.vsix)' });
      }
      return stage(name);
    },
    '/api/themes/openvsx/search': (/** @type {{ query: URLSearchParams }} */ { query }) => (query.get('q') === 'fail'
      ? reply(502, { error: 'open-vsx.org didn’t answer within 10 s' })
      : { extensions: query.get('q') === 'twins' ? FOUND : [], closed: query.get('q') === 'twins' ? 3 : query.get('q') === 'night owl' ? 1 : 0 }),
    'POST /api/themes/openvsx/install': (/** @type {{ body: { namespace: string, name: string, version: string } }} */ { body }) => (body.name === 'twins-theme'
      ? stage('twins.vsix')
      : reply(502, { error: 'the package’s checksum isn’t the one Open VSX publishes' })),
  };
  for (const t of state.themes) api[`/api/themes/${t.id}`] = t;
  return { state, api };
}

export const PAGE = '#/settings/appearance';
export const READY = 'cd-appearance-settings svg.ap-orb-art';

/**
 * Waits until every orb of the gallery is drawn: one for each theme (both
 * halves of a pair, one for a theme alone).
 * @param {import('playwright-core').Page} page
 */
export const allDrawn = (page) => until(page, (n) => {
  const orbs = [...document.querySelectorAll('cd-appearance-settings .ap-orb')];
  return orbs.length >= n && orbs.every((o) => o.querySelector('svg.ap-orb-art'));
}, THEMES.length, 6000);
/** The role a theme set on <html> (empty when css/tokens.css draws it). @param {import('playwright-core').Page} page @param {string} [name] */
export const inline = (page, name = '--canvas') => page.evaluate((n) => document.documentElement.style.getPropertyValue(n), name);
/**
 * The theme cards in use, as their keys: a pair's "light+dark" or a theme's id.
 * A pair with one half in use is "light+dark/light" or "light+dark/dark".
 * @param {import('playwright-core').Page} page
 */
export const picked = (page) => page.evaluate(() => [...document.querySelectorAll('cd-appearance-settings .ap-theme')].flatMap((c) => {
  const card = /** @type {HTMLElement} */ (c);
  const pressed = card.querySelector('.ap-theme-pick')?.getAttribute('aria-pressed');
  if (pressed === 'true') return [card.dataset.key ?? ''];
  if (pressed !== 'mixed') return [];
  return [...card.querySelectorAll('button.ap-orb[aria-pressed="true"]')].map((o) => `${card.dataset.key}/${/** @type {HTMLElement} */ (o).dataset.kind}`);
}));
/** A theme card. @param {string} key a pair's "light+dark" or a theme's id */
export const card = (key) => `cd-appearance-settings .ap-theme[data-key="${key}"]`;
/** The colour scheme's segmented control: the value chosen. @param {import('playwright-core').Page} page */
export const schemeOf = (page) => page.locator('#setting-scheme input:checked').getAttribute('value');
/**
 * Opens a side sheet of the Appearance tab by its address and waits for what is in it.
 * @param {import('playwright-core').Page} page @param {'theme-parts' | 'contrast' | 'theme-import'} sheet @param {string} inside
 */
export async function openSheet(page, sheet, inside) {
  await page.evaluate((x) => { location.hash = `#/settings/appearance/${x}`; }, sheet);
  await page.waitForSelector(`cd-appearance-settings cd-sheet dialog:popover-open ${inside}`);
}
/**
 * Opens a theme tile's "…" menu and chooses `item`; without one, gives the menu's items and closes it.
 * @param {import('playwright-core').Page} page @param {string | import('playwright-core').Locator} name  The theme's name, or its tile.
 * @param {string} [item]
 */
export async function tileMenu(page, name, item = '') {
  await (typeof name === 'string' ? page.getByRole('button', { name: `More for ${name}`, exact: true }) : name.locator('.ap-icon-btn')).click();
  const menu = page.locator('[role="menu"]:popover-open');
  await menu.waitFor();
  if (item) {
    await menu.getByRole('menuitem', { name: item, exact: true }).click();
    return [];
  }
  const items = (await menu.getByRole('menuitem').allInnerTexts()).map((s) => s.trim());
  await page.keyboard.press('Escape');
  return items;
}
/** The calls that changed something. @param {{ method: string, path: string, body: unknown }[]} calls */
export const changes = (calls) => calls.filter((c) => c.method !== 'GET').map((c) => `${c.method} ${c.path} ${JSON.stringify(c.body ?? null)}`);
