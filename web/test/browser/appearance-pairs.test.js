// Settings → Appearance with light and dark pairs: GET /api/themes names, for a
// theme that goes with another, that one (`pair`) and their name together
// (`family`). A pair is one card with an orb for each half, each in its own
// theme's colours; the card sets the theme for light and for dark at once and
// leaves the scheme, an orb sets its half alone, and Undo takes them back.
// Themes without a pair, and those that can't be one, have a card of their own.
// Every console error, uncaught error, policy violation or request the pretend
// service doesn't answer fails a test.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { skipReason, start, unnamedControls, until } from './harness.js';
import { allDrawn, canvasOf, card, changes, LONE_DARK, PAGE, PAIRS, picked, schemeOf, service, THEMES } from './appearance-service.js';

const skip = await skipReason();

/**
 * The pretend service with the pairs the theme files name, Solarized's without
 * its family (so the page names it from the two names), and with pairs that
 * can't be: one whose other half isn't there, and two dark themes that name
 * each other.
 * @param {Parameters<typeof service>[0]} [o]
 */
function paired(o) {
  const s = service(o);
  const themes = THEMES.map((t) => structuredClone(t));
  const of = (/** @type {string} */ id) => /** @type {Record<string, unknown>} */ (themes.find((t) => t.id === id));
  delete of('solarized-light').family;
  delete of('solarized-dark').family;
  Object.assign(of('nord'), { family: 'Nord', pair: 'nord-light' });
  Object.assign(of('one-dark-pro'), { family: 'One', pair: 'tokyo-night' });
  Object.assign(of('tokyo-night'), { family: 'One', pair: 'one-dark-pro' });
  s.state.themes = themes;
  for (const t of themes) s.api[`/api/themes/${t.id}`] = t;
  return s;
}

/** The gallery's cards, by key. @param {import('playwright-core').Page} page */
const cards = (page) => page.evaluate(() => [...document.querySelectorAll('cd-appearance-settings .ap-theme')].map((c) => /** @type {HTMLElement} */ (c).dataset.key));
/** The light at an orb's top left: its theme's page colour, half way to white. @param {string} id */
const shineOf = (id) => {
  const c = canvasOf(id);
  return `#${[1, 3, 5].map((i) => Number.parseInt(c.slice(i, i + 2), 16)).map((x) => Math.round(x + (255 - x) * 0.55).toString(16).padStart(2, '0')).join('')}`;
};
/** The canvas the page shows. @param {import('playwright-core').Page} page @param {string} id */
const shows = (page, id) => until(page, (c) => document.documentElement.style.getPropertyValue('--canvas') === c, id.startsWith('candela-') ? '' : canvasOf(id));
/** The message of the last toast with an action. @param {import('playwright-core').Page} page */
const told = async (page) => {
  await page.waitForSelector('cd-toast[data-action]');
  return page.locator('cd-toast[data-action] .toast-msg').last().innerText();
};

describe('Settings → Appearance: light and dark pairs', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/test/browser/appearance-boot.js' }); });
  after(() => h?.close());

  test('a pair is one card with an orb for each half, Candela’s first; the themes without a pair have a card of their own', async () => {
    const { api } = paired();
    const { page, problems, context } = await h.page({ width: 1600, height: 1000, scheme: 'light', api });
    await page.goto(`${h.url}/${PAGE}`);
    await allDrawn(page);
    const keys = await cards(page);
    // Nord's pair isn't there, and One Dark Pro and Tokyo Night are both dark: each stays alone.
    assert.deepEqual(keys.filter((k) => k.includes('+')), PAIRS);
    assert.deepEqual(keys.filter((k) => !k.includes('+')), LONE_DARK);
    const pairs = await page.evaluate(() => [...document.querySelectorAll('.ap-theme')].filter((c) => c.querySelectorAll('.ap-orb').length === 2).map((c) => ({
      key: /** @type {HTMLElement} */ (c).dataset.key,
      text: c.querySelector('.ap-theme-pick')?.textContent,
      halves: [...c.querySelectorAll('.ap-orb')].map((o) => [o.getAttribute('aria-label'), o.querySelector('stop')?.getAttribute('stop-color')]),
      // Side by side, light on the left, the same size.
      row: (() => {
        const [l, d] = [...c.querySelectorAll('.ap-orb')].map((o) => o.getBoundingClientRect());
        return l.top === d.top && l.right < d.left && l.width === d.width;
      })(),
    })));
    // Named by their family, and where they come from: T3 Code's say so (the one named T3 Code needs no tag).
    assert.deepEqual(pairs.map((c) => c.text), ['Candela', 'T3 Code', 'T3 ChatT3 Code', 'GroveT3 Code', 'OceanT3 Code',
      'EmberT3 Code', 'IrisT3 Code', 'CatppuccinVS Code', 'GitHubVS Code', 'GruvboxVS Code', 'Rosé PineVS Code', 'SolarizedVS Code']);
    for (const c of pairs) {
      const [light, dark] = /** @type {string} */ (c.key).split('+');
      assert.deepEqual(c.halves.map((x) => x[1]), [shineOf(light), shineOf(dark)], `${c.key}: each half in its own theme`);
      assert.match(c.halves[0][0] || '', /, for light$/);
      assert.match(c.halves[1][0] || '', /, for dark$/);
      assert.ok(c.row, `${c.key}: the orbs side by side`);
    }
    // A pair reads as its name, where it comes from, and whether it's in use.
    assert.equal(await page.getByRole('button', { name: 'Candela, in use, shows now', exact: true }).getAttribute('aria-pressed'), 'true');
    assert.equal(await page.getByRole('button', { name: 'Catppuccin, VS Code', exact: true }).getAttribute('aria-pressed'), 'false');
    assert.equal(await page.getByRole('button', { name: 'Iris, T3 Code', exact: true }).getAttribute('aria-pressed'), 'false');
    assert.equal(await page.getByRole('button', { name: 'Solarized Light, for light', exact: true }).count(), 1);
    assert.deepEqual(await picked(page), ['candela-light+candela-dark']);
    assert.deepEqual(await unnamedControls(page), []);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('a pair picked sets the theme for light and for dark at once and leaves the scheme; Like the system switches between its halves; Undo takes both back', async () => {
    const { api, state } = paired();
    const { page, problems, context, calls } = await h.page({ width: 1600, height: 1000, scheme: 'dark', api });
    await page.goto(`${h.url}/${PAGE}`);
    await allDrawn(page);
    await page.locator(`${card('github-light+github-dark')} .ap-theme-pick`).click();
    await shows(page, 'github-dark');
    assert.deepEqual(changes(calls), ['PUT /api/appearance {"light":"github-light","dark":"github-dark"}']);
    assert.equal(state.appearance.mode, 'system');
    assert.equal(await told(page), 'Now showing GitHub Dark, and GitHub Light when the system is light.');
    assert.deepEqual(await picked(page), ['github-light+github-dark']);
    assert.equal(await page.getByRole('button', { name: 'GitHub, VS Code, in use, shows now', exact: true }).getAttribute('aria-pressed'), 'true');
    // The device turns light: the light half shows.
    await page.emulateMedia({ colorScheme: 'light' });
    await shows(page, 'github-light');
    // Undo: both themes as they were.
    await page.locator('cd-toast[data-action]').last().getByRole('button', { name: 'Undo' }).click();
    await shows(page, 'candela-light');
    assert.equal(changes(calls).at(-1), 'PUT /api/appearance {"light":"candela-light","dark":"candela-dark"}');
    assert.deepEqual(await picked(page), ['candela-light+candela-dark']);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('an orb sets its half alone and can go with half of another pair; in the Dark scheme a pair picked leaves the scheme', async () => {
    const { api, state } = paired({ appearance: { mode: 'dark', light: 'github-light', dark: 'dracula' } });
    const { page, problems, context, calls } = await h.page({ width: 1600, height: 1000, scheme: 'light', api });
    await page.goto(`${h.url}/${PAGE}`);
    await allDrawn(page);
    // GitHub's light half is in use without its dark one: the card says "mixed", the orb is pressed.
    assert.deepEqual(await picked(page), ['dracula', 'github-light+github-dark/light']);
    assert.equal(await page.locator(`${card('github-light+github-dark')} .ap-theme-pick`).getAttribute('aria-pressed'), 'mixed');
    await page.locator(`${card('solarized-light+solarized-dark')} .ap-theme-pick`).click();
    await shows(page, 'solarized-dark');
    assert.deepEqual(changes(calls), ['PUT /api/appearance {"light":"solarized-light","dark":"solarized-dark"}']);
    assert.equal(state.appearance.mode, 'dark');
    assert.equal(await told(page), 'Now showing Solarized Dark, with Solarized Light for light.');
    assert.deepEqual(await picked(page), ['solarized-light+solarized-dark']);
    // Rosé Pine's dark half with Solarized's light one.
    await page.getByRole('button', { name: 'Rosé Pine, for dark', exact: true }).click();
    await shows(page, 'rose-pine');
    assert.equal(changes(calls).at(-1), 'PUT /api/appearance {"dark":"rose-pine"}');
    assert.deepEqual(await picked(page), ['rose-pine-dawn+rose-pine/dark', 'solarized-light+solarized-dark/light']);
    assert.equal(await page.getByRole('button', { name: 'Rosé Pine, for dark', exact: true }).getAttribute('aria-pressed'), 'true');
    // A light half while the scheme is Dark switches to Light, so it shows, as a light theme picked does.
    await page.getByRole('button', { name: 'Gruvbox Light, for light', exact: true }).click();
    await shows(page, 'gruvbox-light');
    assert.equal(changes(calls).at(-1), 'PUT /api/appearance {"light":"gruvbox-light","mode":"light"}');
    assert.equal(state.appearance.mode, 'light');
    assert.equal(await schemeOf(page), 'light');
    assert.deepEqual(THEMES.length, PAIRS.length * 2 + LONE_DARK.length);
    assert.deepEqual(problems, []);
    await context.close();
  });
});
