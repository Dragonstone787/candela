// Settings → Appearance's theme cards and their actions, in a browser, against
// the pretend service of appearance-service.js: Duplicate (a pair stays a pair,
// as the user's own), Delete with Undo, Edit (the parts card shows that theme),
// Export, and the section's Create theme and Add theme. Every console error,
// uncaught error, policy violation or request the pretend service doesn't
// answer fails a test.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { skipReason, start, unnamedControls, until } from './harness.js';
import { allDrawn, byId, canvasOf, card, changes, PAGE, service, tileMenu } from './appearance-service.js';

const skip = await skipReason();

/**
 * Lets the pretend service save and delete these themes of the user's, as the
 * real one does: a theme deleted while in use gives its place to Candela's own.
 * @param {ReturnType<typeof service>} s @param {string[]} ids
 */
function writable({ api, state }, ids) {
  for (const id of ids) {
    api[`PUT /api/themes/${id}`] = (/** @type {{ body: any }} */ { body }) => {
      const saved = { id, origin: 'user', css: false, ...body };
      state.themes = [...state.themes.filter((t) => t.id !== id), saved];
      api[`/api/themes/${id}`] = saved;
      state.gen++;
      return saved;
    };
    api[`DELETE /api/themes/${id}`] = () => {
      state.themes = state.themes.filter((t) => t.id !== id);
      if (state.appearance.light === id) state.appearance.light = 'candela-light';
      if (state.appearance.dark === id) state.appearance.dark = 'candela-dark';
      state.gen++;
      return { ok: true };
    };
  }
}
/** The message of the last toast with an action. @param {import('playwright-core').Page} page @param {RegExp} re */
const told = (page, re) => until(page, (src) => [...document.querySelectorAll('cd-toast[data-action] .toast-msg')].some((t) => new RegExp(src).test(t.textContent || '')), re.source);

describe('Settings → Appearance: the theme cards’ actions', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/test/browser/appearance-boot.js' }); });
  after(() => h?.close());

  test('Duplicate makes a pair the user’s own, still a pair; Delete takes it away and Undo brings it back, in use again', async () => {
    const s = service({ appearance: { light: 'github-light', dark: 'github-dark' } });
    writable(s, ['github-light-copy', 'github-dark-copy']);
    const { page, problems, context, calls } = await h.page({ width: 1600, height: 1000, scheme: 'light', api: s.api });
    await page.goto(`${h.url}/${PAGE}`);
    await allDrawn(page);
    await tileMenu(page, 'GitHub', 'Duplicate');
    const copy = card('github-light-copy+github-dark-copy');
    await page.waitForSelector(copy);
    // Both halves saved, each naming the other, under a family of their own.
    const puts = calls.filter((c) => c.method === 'PUT').map((c) => /** @type {any} */ ({ path: c.path, ...(/** @type {object} */ (c.body)) }));
    assert.deepEqual(puts.map((p) => [p.path, p.name, p.type, p.family, p.pair]), [
      ['/api/themes/github-light-copy', 'GitHub Light copy', 'light', 'GitHub copy', 'github-dark-copy'],
      ['/api/themes/github-dark-copy', 'GitHub Dark copy', 'dark', 'GitHub copy', 'github-light-copy'],
    ]);
    assert.deepEqual(puts[0].colors, byId('github-light').colors, 'the theme’s colours come along');
    await told(page, /^Added GitHub copy\./);
    // The copy is the user's: it can be edited, exported and deleted.
    assert.equal(await page.locator(`${copy} .ap-theme-pick`).getAttribute('aria-label'), 'GitHub copy, Yours');
    assert.deepEqual(await tileMenu(page, 'GitHub copy'), ['Duplicate', 'Edit colours', 'Export', 'Delete']);
    // The same in the tile's context menu.
    await page.locator(copy).click({ button: 'right' });
    const context_ = page.locator('[role="menu"]:popover-open');
    assert.deepEqual((await context_.getByRole('menuitem').allInnerTexts()).map((x) => x.trim()), ['Duplicate', 'Edit colours', 'Export', 'Delete']);
    await page.keyboard.press('Escape');
    await allDrawn(page);
    assert.deepEqual(await unnamedControls(page), []);

    // In use, then deleted: Candela's own takes its place.
    await page.locator(`${copy} .ap-theme-pick`).click();
    await until(page, (c) => document.documentElement.style.getPropertyValue('--canvas') === c, canvasOf('github-light'));
    await tileMenu(page, 'GitHub copy', 'Delete');
    await page.waitForSelector(copy, { state: 'detached' });
    assert.deepEqual(changes(calls).filter((c) => c.startsWith('DELETE')), ['DELETE /api/themes/github-light-copy null', 'DELETE /api/themes/github-dark-copy null']);
    // The service tells every screen, as it does when a theme in use is deleted.
    assert.deepEqual([s.state.appearance.light, s.state.appearance.dark], ['candela-light', 'candela-dark']);
    await page.evaluate((a) => /** @type {any} */ (window).t.emit('live-appearance', { appearance: a }), s.state.appearance);
    await until(page, () => document.documentElement.style.getPropertyValue('--canvas') === '');
    await told(page, /^Deleted GitHub copy\./);
    // Undo: saved again as it was, and in use again.
    await page.locator('cd-toast[data-action]').last().getByRole('button', { name: 'Undo' }).click();
    await page.waitForSelector(`${copy} .ap-theme-pick[aria-pressed="true"]`);
    assert.equal(changes(calls).at(-1), 'PUT /api/appearance {"light":"github-light-copy","dark":"github-dark-copy","parts":{}}');
    assert.deepEqual([s.state.appearance.light, s.state.appearance.dark], ['github-light-copy', 'github-dark-copy']);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('Edit opens the parts of that theme; Export saves it for VS Code; the bundled themes can only be duplicated', async () => {
    const mine = { id: 'ember', origin: 'user', css: false, name: 'Ember', type: 'dark', colors: { 'editor.background': '#1c1815', 'focusBorder': '#ff7a1a' } };
    const s = service({ appearance: { mode: 'dark', dark: 'dracula' }, mine: [mine] });
    const { page, problems, context } = await h.page({ width: 1600, height: 1000, scheme: 'light', api: s.api });
    await page.goto(`${h.url}/${PAGE}`);
    await allDrawn(page);
    assert.deepEqual(await tileMenu(page, 'Dracula'), ['Duplicate']);
    await tileMenu(page, page.locator(card('ember')), 'Edit colours');
    await until(page, () => location.hash === '#/settings/appearance/theme-parts');
    await page.waitForSelector('cd-theme-parts cd-card[heading="Parts of “Ember”"]');
    // Editing doesn't change the theme in use.
    assert.equal(s.state.appearance.dark, 'dracula');
    await page.keyboard.press('Escape');
    await until(page, () => location.hash === '#/settings/appearance');
    const [file] = await Promise.all([
      page.waitForEvent('download'),
      tileMenu(page, page.locator(card('ember')), 'Export'),
    ]);
    assert.equal(file.suggestedFilename(), 'ember.json');
    // Picking a theme leaves the editing: the parts are those of the theme on show.
    await page.locator(`${card('nord')} .ap-theme-pick`).click();
    await page.locator('#setting-theme-parts .st-open').click();
    await page.waitForSelector('cd-theme-parts cd-card[heading="Parts of “Nord”"]');
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('Create theme opens the two-colour editor; Add theme opens a file or goes to the Open VSX search', async () => {
    const { api } = service({ appearance: { mode: 'dark', dark: 'dracula' } });
    const { page, problems, context } = await h.page({ width: 1600, height: 1000, scheme: 'dark', api });
    await page.goto(`${h.url}/${PAGE}`);
    await allDrawn(page);
    const section = page.locator('#setting-theme');
    await section.getByRole('button', { name: 'Create theme' }).click();
    const dialog = page.getByRole('dialog', { name: 'Make my own' });
    await dialog.waitFor();
    assert.equal(await dialog.getByRole('textbox', { name: 'Name' }).inputValue(), 'My theme');
    await dialog.getByRole('button', { name: 'Cancel' }).click();
    await dialog.waitFor({ state: 'detached' });
    // Add theme: a menu of the two ways.
    await section.getByRole('button', { name: 'Add theme' }).click();
    const items = page.getByRole('menuitem');
    assert.deepEqual(await items.allInnerTexts(), ['Open a theme file…', 'Search Open VSX…']);
    const [chooser] = await Promise.all([page.waitForEvent('filechooser'), items.first().click()]);
    assert.equal(chooser.isMultiple(), false);
    // Its sheet is open now, with the file's place and the search.
    await page.keyboard.press('Escape');
    await until(page, () => location.hash === '#/settings/appearance');
    await section.getByRole('button', { name: 'Add theme' }).click();
    await page.getByRole('menuitem', { name: 'Search Open VSX…' }).click();
    await until(page, () => document.activeElement?.getAttribute('aria-label') === 'Search Open VSX' || document.activeElement?.closest('cd-input')?.getAttribute('label') === 'Search Open VSX');
    assert.deepEqual(problems, []);
    await context.close();
  });
});
