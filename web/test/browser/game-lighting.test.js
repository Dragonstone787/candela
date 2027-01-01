// The Games page's "Game lighting" menu and its dialog
// (pages/games-integrations.js) in the whole website: a row per source with its
// state, the switches, the order by keys and by dragging; the apps with their
// source, blocking one; each source's block with its library, Logitech's
// registry entries and what is in the way; installing and removing a library,
// administrator rights, the test; the "?" help over the menu and the dialog.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { skipReason, start, unnamedControls, until } from './harness.js';
import { liveService, real, shows } from './site-service.js';
import { busy, files, gameLighting, nothing, registry, troubled } from './game-lighting-service.js';

const skip = await skipReason();

/** Waits (here, not in the page) until `fn` is true. @param {() => boolean} fn @param {string} what */
async function soon(fn, what, timeout = 6000) {
  const t0 = Date.now();
  while (!fn() && Date.now() - t0 < timeout) await new Promise((ok) => setTimeout(ok, 25));
  assert.ok(fn(), what);
}

describe('Game lighting', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(async () => { await h?.close(); });

  /**
   * The Games page with `state` as its game lighting, and the menu open.
   * @param {any} state @param {Parameters<typeof gameLighting>[1]} [opts] @param {any} [view]
   */
  async function menu(state, opts, view = {}) {
    const service = gameLighting(state, opts);
    const { page, problems, context } = await h.page({ width: 1280, height: 900, api: service.api, ...view });
    await liveService(page);
    await page.goto(`${h.url}/#/games`);
    await shows(page, 'games');
    await page.getByRole('button', { name: 'Game lighting' }).click();
    await page.waitForSelector('.kit-pop:popover-open .gl-row[data-source]');
    return { ...service, page, problems, context };
  }

  /** The same, and then the dialog. @type {typeof menu} */
  async function dialog(state, opts, view) {
    const m = await menu(state, opts, view);
    await m.page.getByRole('button', { name: 'Apps, libraries and test…' }).click();
    await m.page.waitForSelector('cd-dialog dialog[open] [data-source]');
    return m;
  }

  /** The menu's rows: name and badge. @param {import('playwright-core').Page} page */
  const rows = (page) => page.evaluate(() => [...document.querySelectorAll('.gl-rows .gl-row')]
    .map((x) => [x.querySelector('.gl-name')?.textContent, x.querySelector('.gl-badge')?.textContent?.trim()]));
  const order = async (/** @type {import('playwright-core').Page} */ page) => (await rows(page)).slice(0, 6).map(([name]) => name);
  /** A source's block in the dialog. @param {import('playwright-core').Page} page @param {string} id */
  const block = (page, id) => page.locator(`cd-dialog cd-card[data-source="${id}"]`);
  /** What a block says: its facts by label. @param {import('playwright-core').Page} page @param {string} id */
  const facts = (page, id) => block(page, id).evaluate((el) => Object.fromEntries([...el.querySelectorAll('dt')]
    .map((dt) => [dt.textContent, dt.nextElementSibling?.textContent?.trim()])));

  test('the menu: a row per source with its state', async () => {
    const off = await menu(nothing());
    assert.deepEqual(await rows(off.page), [['Razer Chroma', 'Off'], ['Corsair iCUE', 'Off'], ['Logitech G', 'Off'],
      ['SteelSeries GameSense', 'Off'], ['ASUS Aura', 'Off'], ['Alienware LightFX', 'Off']]);
    assert.equal(await off.page.locator('.gl-dot').isVisible(), false);
    assert.equal(await off.page.locator('cd-game-lighting-menu .switch').count(), 6);
    assert.deepEqual(await unnamedControls(off.page), []);

    // The next answer of the poll: all on.
    off.s.state = busy();
    await until(off.page, () => document.querySelector('[data-source="logitech"] .gl-badge')?.textContent?.trim() === 'Showing Civilization VI');
    assert.deepEqual((await rows(off.page)).map(([, b]) => b), ['On', 'On', 'Showing Civilization VI', 'On', 'On', 'On']);
    assert.equal(await off.page.locator('.gl-dot').isVisible(), true);

    off.s.state = troubled();
    await until(off.page, () => document.querySelector('[data-source="corsair"] .gl-badge')?.textContent?.trim() === 'iCUE is running');
    assert.deepEqual((await rows(off.page)).map(([, b]) => b),
      ['Other library', 'iCUE is running', 'Needs its library', 'SteelSeries GG is running', 'Problem', 'Other library']);
    assert.deepEqual(real(off.problems), []);
    await off.context.close();
  });

  test('a switch saves its own setting alone; a refused change goes back', async () => {
    const m = await menu(nothing());
    const sw = (/** @type {string} */ name) => m.page.getByRole('switch', { name: `${name}: lighting from its games` });
    for (const [name, key] of [['Razer Chroma', 'chroma'], ['Corsair iCUE', 'corsair'], ['Logitech G', 'logitech'],
      ['SteelSeries GameSense', 'steelseries'], ['ASUS Aura', 'asus'], ['Alienware LightFX', 'lightfx']]) {
      const n = m.patches.length;
      await sw(name).click();
      await soon(() => m.patches.length === n + 1, `${name} is saved`);
      assert.deepEqual(m.patches[n], { games: { [key]: { enabled: true } } });
      assert.equal(await sw(name).isChecked(), true);
    }
    await sw('Logitech G').click();
    await soon(() => m.patches.length === 7, 'off is saved');
    assert.deepEqual(m.patches[6], { games: { logitech: { enabled: false } } });

    m.s.failPatch = true;
    await sw('Logitech G').click();
    await m.page.getByText('Couldn’t change it').first().waitFor();
    await until(m.page, () => !(/** @type {HTMLInputElement} */ (document.querySelector('[data-source="logitech"] .switch'))).checked);
    await m.context.close();
  });

  test('the order: the arrow keys on a grip, one after the other, and dragging it', async () => {
    const m = await menu(nothing());
    const grip = m.page.locator('[data-source="logitech"] .gl-grip');
    assert.equal(await grip.getAttribute('aria-label'), 'Move Logitech G, 3 of 6');
    await grip.focus();
    await m.page.keyboard.press('ArrowUp');
    await soon(() => m.patches.length === 1, 'the order is saved');
    assert.deepEqual(m.patches[0], { games: { lighting: { order: ['razer', 'logitech', 'corsair', 'steelseries', 'asus', 'lightfx'] } } });
    assert.deepEqual(await order(m.page), ['Razer Chroma', 'Logitech G', 'Corsair iCUE', 'SteelSeries GameSense', 'ASUS Aura', 'Alienware LightFX']);
    // The grip keeps the focus, so the keys go on; screen readers hear where it is.
    await until(m.page, () => !!document.activeElement?.closest('[data-source="logitech"]'));
    assert.equal(await m.page.locator('cd-game-lighting-menu [role="status"]').textContent(), 'Logitech G is 2 of 6 now');
    await m.page.keyboard.press('ArrowUp');
    await soon(() => m.patches.length === 2, 'the second move too');
    assert.deepEqual(m.patches[1].games.lighting.order, ['logitech', 'razer', 'corsair', 'steelseries', 'asus', 'lightfx']);
    await until(m.page, () => !!document.activeElement?.closest('[data-source="logitech"]'));
    await m.page.keyboard.press('ArrowUp');
    await m.page.waitForTimeout(100);
    assert.equal(m.patches.length, 2, 'the first can’t go higher');

    // Dragged: Alienware from the end to above Razer.
    const from = await m.page.locator('[data-source="lightfx"] .gl-grip').boundingBox();
    const to = await m.page.locator('[data-source="razer"]').boundingBox();
    assert.ok(from && to);
    await m.page.mouse.move(from.x + from.width / 2, from.y + from.height / 2);
    await m.page.mouse.down();
    await m.page.mouse.move(from.x + from.width / 2, to.y + 4, { steps: 6 });
    await until(m.page, () => !!document.querySelector('[data-source="razer"].drop-before'));
    await m.page.mouse.up();
    await soon(() => m.patches.length === 3, 'the drop is saved');
    assert.deepEqual(m.patches[2], { games: { lighting: { order: ['logitech', 'lightfx', 'razer', 'corsair', 'steelseries', 'asus'] } } });
    // A click on a grip moves nothing.
    await m.page.locator('[data-source="razer"] .gl-grip').click();
    assert.equal(m.patches.length, 3);
    assert.deepEqual(real(m.problems), []);
    await m.context.close();
  });

  test('the "?" shows its text over the menu and over the dialog, and Escape closes only it', async () => {
    const m = await menu(busy());
    const onTop = () => m.page.evaluate(() => {
      const pop = document.querySelector('.pop.tip');
      const b = pop?.getBoundingClientRect();
      return !!b && !!pop?.contains(document.elementFromPoint(b.x + b.width / 2, b.y + b.height / 2));
    });
    await m.page.getByRole('button', { name: 'About lighting from games' }).click();
    assert.equal(await onTop(), true);
    await m.page.keyboard.press('Escape');
    assert.equal(await m.page.locator('.pop.tip').count(), 0);
    await m.page.getByRole('button', { name: 'Apps, libraries and test…' }).click();
    await m.page.getByRole('button', { name: 'About Logitech G' }).click();
    assert.equal(await onTop(), true);
    await m.page.keyboard.press('Escape');
    assert.equal(await m.page.locator('.pop.tip').count(), 0);
    assert.equal(await m.page.locator('cd-dialog dialog[open]').count(), 1);
    await m.context.close();
  });

  test('the dialog: the apps with their source, and a block per source with what belongs to it', async () => {
    const m = await dialog(busy());
    const apps = await m.page.locator('.gl-app').evaluateAll((list) => list.map((x) => [x.querySelector('strong')?.textContent, x.querySelector('[data-part="source"]')?.textContent]));
    assert.deepEqual(apps, [['Civilization VI', 'Logitech G'], ['Diablo IV', 'Corsair iCUE'], ['Wallpaper Engine', 'Razer Chroma'], ['Guild Wars 2', 'Alienware LightFX']]);
    assert.match(await m.page.locator('.gl-app').first().innerText(), /Showing now/);
    assert.match(await m.page.locator('.gl-app').nth(2).innerText(), /REST API/);

    assert.deepEqual(await facts(m.page, 'razer'), {
      'REST API': 'Listening on localhost:54235', Receiver: 'Listening on 127.0.0.1:47235',
      'Library, 64-bit games': 'Installed', 'Library, 32-bit games': 'Installed, from another Candela version',
    });
    assert.equal(await block(m.page, 'razer').getByRole('button', { name: 'Update the library for Razer Chroma' }).isEnabled(), true);
    assert.deepEqual(await facts(m.page, 'corsair'), { Connection: 'Listening', 'Connected games': '2' });
    assert.match(await block(m.page, 'corsair').innerText(), /Works while iCUE is closed, with games made for Corsair’s older SDKs\./);
    assert.deepEqual(await facts(m.page, 'steelseries'), { Connection: 'Listening', 'Connected games': '1' });
    assert.match(await block(m.page, 'steelseries').innerText(), /Works while SteelSeries GG is closed\./);
    assert.deepEqual(await facts(m.page, 'asus'), { Connection: 'Listening', 'Connected games': '0' });
    for (const id of ['corsair', 'steelseries', 'asus']) assert.equal(await block(m.page, id).locator('[data-action]').count(), 0, 'nothing to install');
    assert.deepEqual(await facts(m.page, 'logitech'), {
      Receiver: 'Listening on 127.0.0.1:47235', 'Library, 64-bit games': 'Installed', 'Library, 32-bit games': 'Installed',
      'Found by 64-bit games': 'Candela’s library', 'Found by 32-bit games': 'Candela’s library',
    });
    assert.match(await block(m.page, 'logitech').innerText(), /Logitech’s own software was registered here before; removing puts it back\./);
    // All in place: nothing to install, only to remove.
    assert.equal(await block(m.page, 'logitech').locator('[data-action="install"] button').isEnabled(), false);
    assert.equal(await block(m.page, 'logitech').locator('[data-action="remove"] button').isEnabled(), true);
    assert.equal(await m.page.locator('[data-part="admin"]').count(), 0);

    // Block one.
    await m.page.getByRole('button', { name: 'Block Diablo IV', exact: true }).click();
    await soon(() => m.patches.length === 1, 'the block is saved');
    assert.deepEqual(m.patches[0], { games: { chroma: { blocked: ['Diablo IV'] } } });
    await m.page.getByRole('button', { name: 'Unblock Diablo IV' }).waitFor();
    assert.deepEqual(await unnamedControls(m.page), []);
    assert.deepEqual(real(m.problems), []);
    await m.context.close();
  });

  test('the dialog says what is in the way: other programs’ files and entries, iCUE, administrator rights', async () => {
    const m = await dialog(troubled(), { admin: false });
    const razer = await facts(m.page, 'razer');
    assert.equal(razer['REST API'], 'port 54235 is in use (is Razer Synapse running?)');
    assert.equal(razer['Library, 64-bit games'], 'Another program’s library (Razer Synapse?); left alone');
    assert.deepEqual(await facts(m.page, 'corsair'), { Connection: 'Corsair iCUE is running: games talk to it, not to Candela' });
    assert.deepEqual(await facts(m.page, 'asus'), { Connection: 'another program already answers on port 27339' });
    const logitech = await facts(m.page, 'logitech');
    assert.equal(logitech['Found by 64-bit games'], 'Another program’s entry');
    assert.doesNotMatch(await block(m.page, 'logitech').innerText(), /registered here before/);
    assert.equal((await facts(m.page, 'lightfx'))['Library, 64-bit games'], 'Alienware’s own library; left alone');
    // A blocked app that sent nothing.
    await m.page.getByRole('button', { name: 'Unblock Wallpaper Engine' }).waitFor();
    // Without the rights nothing can be installed or removed; one button gets them.
    assert.equal(await m.page.locator('[data-action] button:enabled').count(), 0);
    await m.page.getByRole('button', { name: 'Run with administrator rights' }).click();
    await soon(() => m.posts.includes('admin'), 'asked for the rights');

    // With them, Alienware's own file still can't be replaced; Logitech's entry can.
    m.s.state.sources.logitech.files = files('logitech', 'installed');
    m.s.state.sources.logitech.registry = registry('foreign');
    await until(m.page, () => /Installed/.test(document.querySelector('cd-card[data-source="logitech"] dl')?.textContent ?? ''));
    await m.context.close();
    const admin = await dialog(troubled());
    assert.equal(await block(admin.page, 'lightfx').locator('[data-action] button:enabled').count(), 0);
    assert.equal(await block(admin.page, 'logitech').locator('[data-action="install"] button').isEnabled(), true);
    await admin.context.close();
  });

  test('an account that isn’t an administrator gets the reason, not a button that can’t work', async () => {
    const m = await dialog(troubled(), { admin: false, canElevate: false });
    const part = m.page.locator('[data-part="admin"]');
    await part.waitFor();
    assert.match(await part.innerText(), /isn’t an administrator/);
    assert.equal(await m.page.getByRole('button', { name: 'Run with administrator rights' }).count(), 0);
    assert.deepEqual(real(m.problems), []);
    await m.context.close();
  });

  test('installing and removing name the source; the question says it runs inside games; the test pattern', async () => {
    const m = await dialog(nothing());
    for (const [id, name] of [['logitech', 'Logitech G'], ['lightfx', 'Alienware LightFX'], ['razer', 'Razer Chroma']]) {
      const n = m.posts.length;
      await m.page.getByRole('button', { name: `Install the library for ${name}` }).click();
      const ask = m.page.getByRole('dialog', { name: `Install the library for ${name}?` });
      assert.match(await ask.innerText(), /runs inside them\. Some anti-cheat systems refuse unsigned libraries/);
      await ask.getByRole('button', { name: 'Install' }).click();
      await soon(() => m.posts.length === n + 1, `${name} is installed`);
      assert.deepEqual(m.posts[n], { action: 'install', source: id });
      await until(m.page, (/** @type {string} */ s) => document.querySelector(`cd-card[data-source="${s}"] dt + dd`)?.textContent?.trim() === 'Installed', id);
    }
    assert.equal((await facts(m.page, 'logitech'))['Found by 64-bit games'], 'Candela’s library');
    await m.page.getByRole('button', { name: 'Remove the library for Logitech G' }).click();
    await soon(() => m.posts.length === 4, 'removed without a question');
    assert.deepEqual(m.posts[3], { action: 'remove', source: 'logitech' });

    // The question answered with Cancel changes nothing.
    await m.page.getByRole('button', { name: 'Install the library for Logitech G' }).click();
    await m.page.getByRole('dialog', { name: 'Install the library for Logitech G?' }).getByRole('button', { name: 'Cancel' }).click();
    await m.page.getByRole('button', { name: 'Show the test pattern' }).click();
    await soon(() => m.posts.length === 5, 'the test pattern');
    assert.equal(m.posts[4], 'test');
    assert.deepEqual(real(m.problems), []);
    await m.context.close();
  });

  test('on another computer everything shows and nothing can be changed', async () => {
    const m = await dialog(busy(), { thisPc: false });
    await m.page.getByText('Only the PC Candela runs on can change these.').waitFor();
    assert.equal(await m.page.locator('cd-game-lighting-details .switch:enabled, cd-game-lighting-details [data-action] button:enabled').count(), 0);
    assert.equal(await m.page.getByRole('button', { name: /^Block / }).count(), 0);
    assert.equal(await m.page.getByRole('button', { name: 'Show the test pattern' }).isEnabled(), false);
    await m.context.close();
  });

  test('390 px, touch: the menu and the dialog fit the window', async () => {
    const m = await menu(troubled(), { admin: false }, { width: 390, height: 844, touch: true });
    const outside = (/** @type {string} */ sel) => m.page.evaluate((s) => [...document.querySelectorAll(`${s} *`)].filter((el) => {
      const r = el.getBoundingClientRect();
      return r.width > 0 && !el.closest('.vh') && (r.right > innerWidth + 1 || r.left < -1);
    }).map((el) => `${el.tagName}.${el.getAttribute('class')}`).slice(0, 5), sel);
    assert.deepEqual(await outside('cd-game-lighting-menu'), []);
    await m.page.getByRole('button', { name: 'Apps, libraries and test…' }).click();
    await m.page.waitForSelector('cd-dialog dialog[open] [data-source]');
    assert.deepEqual(await outside('cd-dialog'), []);
    assert.deepEqual(real(m.problems), []);
    await m.context.close();
  });
});
