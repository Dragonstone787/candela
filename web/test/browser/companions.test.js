// Programs that start with a game (pages/games-companions.js) in the whole website:
// a game's part of its side sheet and the list of all the rules from the ⋯ menu.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { skipReason, start, until } from './harness.js';
import { liveService, real, shows } from './site-service.js';
import { companions, OBS, rule, TRACKIR } from './companions-service.js';

const skip = await skipReason();

/** @param {() => boolean} ok @param {string} what */
async function soon(ok, what) {
  for (let i = 0; i < 100; i++) {
    if (ok()) return;
    await new Promise((r) => { setTimeout(r, 50); });
  }
  assert.fail(`not in time: ${what}`);
}

/** Nothing in `sel` reaches out of the window. @param {import('playwright-core').Page} page @param {string} sel */
async function fits(page, sel) {
  const out = await page.evaluate((q) => [...document.querySelectorAll(`${q}, ${q} *`)].filter((el) => {
    const r = el.getBoundingClientRect();
    return r.width > 0 && (r.right > innerWidth + 1 || r.left < -1);
  }).map((el) => `${el.tagName.toLowerCase()}.${el.getAttribute('class') || ''}`).slice(0, 5), sel);
  assert.deepEqual(out, []);
}

describe('Programs that start with games', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(async () => { await h?.close(); });

  /** @param {ReturnType<typeof companions>} svc @param {string} hash @param {any} [opts] */
  async function open(svc, hash, opts = {}) {
    const p = await h.page({ width: 1280, height: 900, scheme: 'dark', api: svc.api, ...opts });
    await liveService(p.page);
    await p.page.goto(`${h.url}/${hash}`);
    await shows(p.page, 'games');
    await p.page.waitForSelector('cd-games-library [data-part="games"]', { timeout: 8000 });
    return p;
  }

  /** The ⋯ menu's list. @param {import('playwright-core').Page} page */
  async function list(page) {
    await page.getByRole('button', { name: /^More:/ }).click();
    await page.getByRole('menuitem', { name: /Programs that start with games…/ }).click();
    return page.getByRole('dialog', { name: 'Programs that start with games' });
  }

  test('a program is chosen in the sheet from the Start menu, and a second game joins its rule; Undo', async () => {
    const svc = companions();
    const { page, problems, context } = await open(svc, '#/games/this-pc/launcher.exe');
    const part = page.locator('cd-sheet.glib-sheet [data-part="companions"]');
    await part.waitFor();
    assert.match(await part.innerText(), /^Programs\s+\?\s+Add…\s+None yet$/);
    await part.getByRole('button', { name: 'Add a program that starts with War Thunder' }).click();
    const pick = page.getByRole('dialog', { name: 'Choose a program' });
    await pick.locator('cd-item').first().waitFor();
    assert.deepEqual(await pick.locator('.kit-item-heading').allInnerTexts(), ['Discord', 'OBS Studio (64bit)', 'TrackIR 5']);
    await pick.getByRole('searchbox').fill('natural');
    await until(page, () => document.querySelectorAll('.pp-dialog cd-item').length === 1);
    await pick.getByRole('button', { name: /TrackIR 5/ }).click();
    await soon(() => svc.patches.length === 1, 'saved');
    const wt = rule(TRACKIR, ['launcher.exe'], { name: 'TrackIR 5' });
    assert.deepEqual(svc.patches[0], { games: { companions: [wt] } }, 'the rules alone, with the game and none of its other programs');
    await part.locator('.gc-row').waitFor();
    assert.match(await part.innerText(), /TrackIR 5\s+Waiting for the game\s+Close with the game/);
    // Closing with the game: saved at once.
    await part.getByRole('switch', { name: 'Close TrackIR 5 with the game' }).click();
    await soon(() => svc.patches.length === 2, 'saved');
    assert.equal(svc.s.rules[0].close, true);
    // Star Citizen: the same program, the same rule.
    await page.evaluate(() => { location.hash = '#/games/this-pc/StarCitizen.exe'; });
    await part.getByRole('button', { name: 'Add a program that starts with Star Citizen' }).click();
    await pick.getByRole('button', { name: /TrackIR 5/ }).click();
    await soon(() => svc.patches.length === 3, 'saved');
    const both = { ...wt, games: ['launcher.exe', 'StarCitizen.exe'], close: true };
    assert.deepEqual(svc.s.rules, [both]);
    // Removed from Star Citizen only; Undo.
    await part.getByRole('button', { name: 'Remove TrackIR 5' }).click();
    await soon(() => svc.patches.length === 4, 'saved');
    assert.deepEqual(svc.s.rules, [{ ...both, games: ['launcher.exe'] }]);
    await page.locator('cd-toast', { hasText: 'no longer starts with Star Citizen' }).getByRole('button', { name: 'Undo' }).click();
    await soon(() => svc.patches.length === 5, 'Undo saves');
    assert.deepEqual(svc.s.rules, [both]);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a pasted path is taken, one that is no program is not; a save that fails says why', async () => {
    const svc = companions({ refuse: 'games.companions: rule 1: no' });
    const { page, context } = await open(svc, '#/games/this-pc/launcher.exe');
    const part = page.locator('cd-sheet.glib-sheet [data-part="companions"]');
    await part.getByRole('button', { name: /^Add a program/ }).click();
    const pick = page.getByRole('dialog', { name: 'Choose a program' });
    await pick.getByRole('searchbox').fill('C:\\tools\\run.bat');
    await pick.getByText('Needs the full path of an .exe').waitFor();
    await pick.getByRole('searchbox').fill(`"${OBS}"`);
    await pick.getByRole('button', { name: 'Use obs64.exe' }).click();
    await page.getByText(/rule 1: no/).first().waitFor();
    assert.equal(svc.patches[0].games.companions[0].program, OBS);
    assert.match(await part.innerText(), /None yet/);
    await context.close();
  });

  test('the list has every rule with its games and state; one is switched off, edited, removed', async () => {
    const at = 1_800_000_000;
    const svc = companions({
      rules: [
        // From before a rule could name games.
        rule(TRACKIR, [], { when: ['launcher.exe', 'aces.exe', 'StarCitizen.exe'], name: 'TrackIR 5', close: true }),
        rule(OBS, ['eldenring.exe'], { when: ['my-tool.exe'], args: '--startreplaybuffer' }),
        rule('C:\\Tools\\Old.exe', ['eldenring.exe'], { enabled: false }),
      ],
      states: { [TRACKIR]: { state: 'started', at }, [OBS]: { state: 'failed', error: "the file isn't there" } },
    });
    const { page, problems, context } = await open(svc, '#/games');
    const dlg = await list(page);
    await until(page, () => /Started at/.test(document.querySelector('cd-companion-list')?.textContent || ''));
    const rows = dlg.locator('cd-item');
    assert.match(await rows.nth(0).innerText(), /^TrackIR 5\s+War Thunder and Star Citizen\s+Started at \d/);
    assert.match(await rows.nth(1).innerText(), /^obs64\s+ELDEN RING and my-tool\.exe\s+Couldn’t start: the file isn't there$/);
    assert.match(await rows.nth(2).innerText(), /^Old\s+ELDEN RING\s+Off$/);
    await dlg.getByRole('switch', { name: 'Start TrackIR 5 with its games' }).click();
    await soon(() => svc.patches.length === 1, 'saved');
    assert.equal(svc.s.rules[0].enabled, false);
    // The editor: other arguments, and a program that is no known game.
    await dlg.getByRole('button', { name: 'Edit obs64' }).click();
    const edit = page.getByRole('dialog', { name: 'obs64' });
    await edit.getByRole('textbox', { name: 'Arguments' }).fill('--minimize-to-tray');
    await edit.getByRole('button', { name: 'Choose the games it starts with' }).click();
    const games = page.getByRole('dialog', { name: 'Choose the games it starts with' });
    await games.getByRole('checkbox', { name: /ELDEN RING/ }).uncheck();
    await games.getByRole('button', { name: 'Done' }).click();
    await edit.getByRole('button', { name: 'Save' }).click();
    await soon(() => svc.patches.length === 2, 'saved');
    assert.deepEqual(svc.s.rules[1], rule(OBS, [], { when: ['my-tool.exe'], args: '--minimize-to-tray' }));
    await edit.waitFor({ state: 'detached' });
    // Removed, whole.
    await dlg.getByRole('button', { name: 'Remove Old' }).click();
    await soon(() => svc.patches.length === 3, 'saved');
    assert.equal(svc.s.rules.length, 2);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a new entry needs a program and a game', async () => {
    const svc = companions({ rules: [rule(OBS, ['eldenring.exe'])] });
    const { page, problems, context } = await open(svc, '#/games');
    const dlg = await list(page);
    await dlg.getByRole('button', { name: 'New program' }).click();
    const edit = page.getByRole('dialog', { name: 'New program' });
    await edit.getByRole('button', { name: 'Save' }).click();
    await edit.getByText('Needs the full path of an .exe or a shortcut').waitFor();
    assert.equal(await edit.getByText('No game yet').count(), 1);
    await edit.getByRole('textbox', { name: 'Program' }).fill(OBS.toLowerCase());
    await edit.getByRole('button', { name: 'Save' }).click();
    await edit.getByText('Another entry starts this already').waitFor();
    await edit.getByRole('button', { name: 'Choose a program from the Start menu' }).click();
    await page.getByRole('dialog', { name: 'Choose a program' }).getByRole('button', { name: /Discord/ }).click();
    await edit.getByRole('button', { name: 'Choose the games it starts with' }).click();
    const games = page.getByRole('dialog', { name: 'Choose the games it starts with' });
    await games.getByRole('searchbox').fill('my-tool.exe');
    await games.getByRole('button', { name: /Add my-tool\.exe/ }).click();
    await games.getByRole('checkbox', { name: /Star Citizen/ }).check();
    await games.getByRole('button', { name: 'Done' }).click();
    await edit.locator('.pp-chip', { hasText: 'Star Citizen' }).waitFor();
    assert.equal(svc.patches.length, 0);
    await edit.getByRole('button', { name: 'Save' }).click();
    await soon(() => svc.patches.length === 1, 'saved');
    assert.equal(svc.s.rules.length, 2);
    assert.deepEqual(svc.s.rules[1], rule(svc.s.rules[1].program, ['StarCitizen.exe'], { name: 'Discord', when: ['my-tool.exe'] }), 'a game of the library, and a program by its file name');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('390 px: the sheet’s part, the list and the editor fit', async () => {
    const svc = companions({
      rules: [rule(TRACKIR, ['launcher.exe', 'StarCitizen.exe'], { name: 'A program with a rather long name for a phone' }), rule(OBS, ['launcher.exe'])],
      states: { [OBS]: { state: 'failed', error: 'Explorer didn’t start it: a long reason that takes more than one line' } },
    });
    const { page, problems, context } = await open(svc, '#/games/this-pc/launcher.exe', { width: 390, height: 844, scheme: 'light', touch: true });
    await page.locator('cd-sheet.glib-sheet .gc-row').first().waitFor();
    await fits(page, '.gc-rows');
    await page.locator('cd-sheet.glib-sheet').getByRole('button', { name: 'Close', exact: true }).click();
    const dlg = await list(page);
    await dlg.locator('cd-item').first().waitFor();
    await fits(page, 'cd-companion-list');
    await dlg.getByRole('button', { name: 'Edit obs64' }).click();
    await page.locator('.gc-form').waitFor();
    await fits(page, '.gc-form');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('another computer, and a PC without Windows, have neither the part nor the menu entry', async () => {
    for (const o of [{ thisPc: false }, { platform: 'linux' }]) {
      const { page, context } = await open(companions(o), '#/games/this-pc/launcher.exe');
      await page.locator('cd-sheet.glib-sheet [data-part="sound"]').waitFor();
      assert.equal(await page.locator('[data-part="companions"]').count(), 0);
      await page.locator('cd-sheet.glib-sheet').getByRole('button', { name: 'Close', exact: true }).click();
      await until(page, () => location.hash === '#/games');
      await page.getByRole('button', { name: /^More:/ }).click();
      await page.getByRole('menuitem', { name: /Send a test event/ }).waitFor();
      assert.equal(await page.getByRole('menuitem', { name: /Programs that start/ }).count(), 0);
      await context.close();
    }
  });
});
