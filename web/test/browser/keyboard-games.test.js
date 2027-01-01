// Keyboard › Games (#/keyboard/games) in the whole website, on a pretend PC with a German
// keyboard and made-up games (keyboard-service.js, GAMES): a complete game drawn on the
// user's keyboard in the colours of its groups, with Candela's hotkeys in a corner; its free
// keys instead, with a switch; a key picked, an action picked, a search and a group; a game
// with the player's changes only, and one whose file names keys Candela doesn't know; the
// mouse beside the keyboard with what the game has on its buttons, in words in a list of
// its own, a part of it picked, and where it stands in a wide and in a narrow window; a game
// of many groups and one the size of a real one (1,200 actions); the words on the keys;
// every state a game can be in; an older service; a load that fails and is tried again, a
// reload that fails and keeps what shows; another computer, a phone and a very wide window.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { reply, skipReason, smallTargets, start, unnamedControls, until } from './harness.js';
import { GAMES, actionsOf, bigGame, keyboardService } from './keyboard-service.js';
import { liveService, pretend, real, shows } from './site-service.js';

const skip = await skipReason();

describe('a game’s keys', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(async () => { await h?.close(); });

  /**
   * The tab, with a pretend service. `over`: answers that go before the service's.
   * @param {Parameters<typeof keyboardService>[0]} [o]
   * @param {Parameters<typeof h.page>[0] & { more?: Record<string, unknown>, over?: Record<string, unknown>, hash?: string }} [how]
   */
  async function site(o, { more, over = {}, hash = '#/keyboard/games', ...how } = {}) {
    const svc = keyboardService(o);
    const base = pretend(more);
    const api = new Proxy(base, { get: (t, k) => over[/** @type {string} */ (k)] ?? svc.api[/** @type {string} */ (k)] ?? t[/** @type {string} */ (k)] });
    const p = await h.page({ width: 1280, height: 1100, api, ...how });
    await liveService(p.page);
    await p.page.goto(`${h.url}/${hash}`);
    await shows(p.page, 'keyboard');
    /** How often a path was asked for. @param {string} path */
    const asked = (path) => p.calls.filter((c) => c.method === 'GET' && c.path === path).length;
    const end = async () => {
      assert.deepEqual(real(p.problems), []);
      await p.context.close();
    };
    return { ...p, asked, end };
  }

  /** @param {import('playwright-core').Page} page */
  const drawn = (page) => until(page, () => !!document.querySelector('cd-keyboard-games cd-keymap [data-tone="marked"]'));
  /** The marked keys of the drawing, by id. @param {import('playwright-core').Page} page */
  const marked = (page) => page.evaluate(() => [...document.querySelectorAll('cd-keyboard-games cd-keymap [data-tone="marked"]')].map((k) => k.getAttribute('data-key')).sort());
  /** A key of the drawing. @param {import('playwright-core').Page} page @param {string} id */
  const key = (page, id) => page.locator(`cd-keyboard-games cd-keymap [data-key="${id}"]`);
  /** A part of the drawn mouse. @param {import('playwright-core').Page} page @param {string} id */
  const part = (page, id) => page.locator(`cd-keyboard-games cd-mousemap [data-button="${id}"]`);
  /** The marked parts of the drawn mouse, by name. @param {import('playwright-core').Page} page */
  const markedParts = (page) => page.evaluate(() => [...document.querySelectorAll('cd-keyboard-games cd-mousemap [data-tone="marked"]')].map((k) => k.getAttribute('data-button')).sort());
  /** The mouse's own list: what each part does, then the part. @param {import('playwright-core').Page} page */
  const onMouse = (page) => page.evaluate(() => [...document.querySelectorAll('cd-keyboard-games .kg-mouse cd-item')]
    .map((i) => `${/** @type {any} */ (i).heading} | ${/** @type {HTMLElement} */ (i.querySelector('cd-keys')).innerText}`));
  /** The list's rows: each action's name. @param {import('playwright-core').Page} page */
  const rows = (page) => page.evaluate(() => [...document.querySelectorAll('cd-keyboard-games > cd-section cd-list cd-item')].map((i) => /** @type {any} */ (i).heading));
  /** A row of the list, by the action's name. @param {import('playwright-core').Page} page @param {string} name */
  const row = (page, name) => page.locator('cd-keyboard-games > cd-section cd-list cd-item').filter({ has: page.locator('.kit-item-heading', { hasText: new RegExp(`^${name}$`) }) });
  /** What the tab says, in one text. @param {import('playwright-core').Page} page */
  const said = (page) => page.locator('cd-keyboard-games').innerText();
  /** Types into the search and waits until the list follows (after the tab's pause). @param {import('playwright-core').Page} page @param {string} text */
  const search = async (page, text) => {
    await page.getByRole('searchbox', { name: 'Search the actions' }).fill(text);
    await until(page, (x) => /** @type {any} */ (document.querySelector('cd-keyboard-games')).query === x, text);
  };

  test('a complete game is drawn on the user’s keyboard in the colours of its groups, with Candela’s hotkeys', async () => {
    const { page, end } = await site({ hotkeys: [{ key: 'Ctrl+Alt+J', do: { action: 'lighting_toggle' } }, { key: 'Pause', do: { action: 'profile_next' } }] });
    await drawn(page);
    // The games read first, then the others with their state in words.
    const game = page.getByRole('combobox', { name: 'Game' });
    assert.equal(await game.inputValue(), 'elite');
    assert.deepEqual(await game.locator('option').allInnerTexts(), [
      'Elite Dangerous', 'Star Citizen', 'War Thunder (can’t read)', 'Factorio (no file found)', 'Minecraft (not on this PC)',
    ]);
    assert.equal(await page.locator('cd-keyboard-games > cd-toolbar > cd-badge').getAttribute('title'), 'Nobody has compared what Candela shows with the game yet.');
    // The game's KeyY is the key labelled Z on a German keyboard.
    assert.equal(await key(page, 'KeyY').getAttribute('aria-label'), 'Z: Landing gear');
    assert.equal(await key(page, 'KeyZ').getAttribute('aria-label'), 'Y: Flight assist');
    assert.equal(await key(page, 'KeyN').getAttribute('aria-label'), 'N: Ctrl+N: Night vision');
    assert.equal((await key(page, 'KeyA').locator('.kit-keymap-word').innerText()).replace(/\n/g, ' '), 'Yaw left');
    // Two actions on a key: a count; of two groups: the accent, not a group's colour.
    assert.equal(await key(page, 'KeyW').locator('.kit-keymap-mark').innerText(), '2');
    const colour = (/** @type {string} */ id) => key(page, id).getAttribute('data-color');
    assert.deepEqual(await Promise.all(['KeyA', 'KeyL', 'ShiftLeft', 'ControlLeft', 'KeyW', 'Space'].map(colour)), ['2', '3', '5', '5', null, null]);
    assert.deepEqual(await page.locator('cd-keyboard-games cd-legend .kit-legend-name').allInnerTexts(), ['Ship', 'SRV', 'On foot', 'Several groups']);
    // Shift held with the wheel marks the wheel's turn, on the mouse; Shift itself is marked for Sprint alone.
    assert.equal(await key(page, 'ShiftLeft').getAttribute('aria-label'), 'Shift: Sprint');
    assert.deepEqual(await markedParts(page), ['MouseLeft', 'MouseRight', 'WheelUp']);
    assert.equal(await part(page, 'WheelUp').getAttribute('aria-label'), 'Wheel turned up: Shift+Wheel up: Zoom');
    // One of Candela's hotkeys on a key the game uses: a corner, and its tooltip says both.
    assert.equal(await key(page, 'KeyJ').locator('.kit-keymap-corner').count(), 1);
    assert.equal(await key(page, 'KeyJ').getAttribute('title'), 'Supercruise\nCandela: Ctrl+Alt+J, Lighting on or off');
    // The free keys wait behind their switch.
    assert.equal(await page.getByRole('switch', { name: 'Free keys' }).isChecked(), false);
    // The list, by group in the game's order; a mouse button and a stick's in words.
    assert.deepEqual(await page.locator('cd-keyboard-games cd-section[level="3"]').evaluateAll((s) => s.map((x) => x.getAttribute('heading'))), ['Ship', 'SRV', 'On foot']);
    assert.equal(await row(page, 'Secondary fire').locator('cd-keys').allInnerTexts().then((x) => x.join(' | ')), 'Right mouse button | Joystick 1, button 5');
    assert.equal((await row(page, 'Zoom').locator('cd-keys').innerText()).replace(/\s+/g, ''), 'Shift+Wheelup');
    assert.equal(await row(page, 'Night vision').locator('cd-keys kbd').allInnerTexts().then((x) => x.join('+')), 'Ctrl+N');
    // What the player changed, quietly, on the row's one line; an action without a key, as such.
    assert.equal(await row(page, 'Supercruise').locator('cd-badge').innerText(), 'Changed');
    assert.equal(await row(page, 'Throttle up').locator('cd-badge').count(), 0);
    const tall = (/** @type {string} */ name) => row(page, name).locator('.kit-item-main').evaluate((r) => Math.round(r.getBoundingClientRect().height));
    assert.equal(await tall('Supercruise'), await tall('Throttle up'));
    assert.ok(await tall('Throttle up') <= 40, `a row ${await tall('Throttle up')} px high`);
    assert.equal(await row(page, 'Emote wheel').locator('.kg-no-key').innerText(), 'No key');
    assert.match(await page.locator('cd-section[heading="Actions"] .kit-section-sub').innerText(), /^Custom\.4\.2\.binds · .*2026/);
    assert.deepEqual(await unnamedControls(page), []);
    await end();
  });

  test('a key picked shows what is on it, again all; an action picked shows all of its keys', async () => {
    const { page, end } = await site();
    await drawn(page);
    const all = await rows(page);
    await key(page, 'KeyW').click();
    await until(page, () => document.querySelector('cd-keyboard-games cd-section[heading="On W"]') !== null);
    assert.deepEqual(await rows(page), ['Throttle up', 'Drive forward']);
    assert.equal(await key(page, 'KeyW').getAttribute('aria-pressed'), 'true');
    await key(page, 'KeyW').click();
    await until(page, (n) => document.querySelectorAll('cd-keyboard-games > cd-section cd-list cd-item').length === n, all.length);
    // A modifier finds what it is held for, too.
    await key(page, 'ControlLeft').click();
    await until(page, () => document.querySelector('cd-keyboard-games cd-section[heading="On Ctrl"]') !== null);
    assert.deepEqual(await rows(page), ['Night vision', 'Crouch']);
    await page.getByRole('button', { name: 'Show all' }).click();
    await until(page, (n) => document.querySelectorAll('cd-keyboard-games > cd-section cd-list cd-item').length === n, all.length);
    // Ctrl+N: both keys.
    const night = row(page, 'Night vision').getByRole('button');
    await night.click();
    await until(page, () => document.querySelectorAll('cd-keyboard-games cd-keymap [data-tone="marked"]').length === 2);
    assert.deepEqual(await marked(page), ['ControlLeft', 'KeyN']);
    assert.equal(await night.getAttribute('aria-pressed'), 'true');
    await night.click();
    await until(page, () => document.querySelectorAll('cd-keyboard-games cd-keymap [data-tone="marked"]').length > 2);
    assert.equal(await night.getAttribute('aria-pressed'), 'false');
    // An action without a key has nothing to show.
    assert.equal(await row(page, 'Emote wheel').getByRole('button').count(), 0);
    await end();
  });

  test('a key held with a modifier has its sign in the corner; a modifier held or picked leaves only what works with it', async () => {
    const { page, end } = await site();
    await drawn(page);
    const all = await marked(page);
    assert.equal(await key(page, 'KeyN').locator('.kit-keymap-sign').innerText(), 'Ctrl', 'Night vision is on Ctrl+N');
    assert.equal(await key(page, 'KeyW').locator('.kit-keymap-sign').count(), 0);
    // Ctrl held on the keyboard: N and Ctrl itself (Crouch), and the list with them.
    await page.locator('cd-keyboard-games h2, cd-keyboard-games .kit-section-head').first().click();
    await page.keyboard.down('Control');
    await until(page, () => document.querySelectorAll('cd-keyboard-games cd-keymap [data-tone="marked"]').length === 2);
    assert.deepEqual(await marked(page), ['ControlLeft', 'KeyN']);
    assert.deepEqual(await rows(page), ['Night vision', 'Crouch']);
    assert.match(await said(page), /With Ctrl: only what works with it/);
    await page.keyboard.up('Control');
    await until(page, (n) => document.querySelectorAll('cd-keyboard-games cd-keymap [data-tone="marked"]').length === n, all.length);
    // Picked on the drawing, the same.
    await key(page, 'ControlLeft').click();
    await until(page, () => document.querySelectorAll('cd-keyboard-games cd-keymap [data-tone="marked"]').length === 2);
    assert.deepEqual(await marked(page), ['ControlLeft', 'KeyN']);
    // Typing in the search holds nothing.
    await key(page, 'ControlLeft').click();
    const box = page.getByRole('searchbox', { name: 'Search the actions' });
    await box.focus();
    await page.keyboard.down('Shift');
    assert.deepEqual(await page.evaluate(() => /** @type {any} */ (document.querySelector('cd-keyboard-games')).held), []);
    await page.keyboard.up('Shift');
    assert.deepEqual(await marked(page), all);
    await end();
  });

  test('a search and a group narrow the list and the drawing; actions without a key can be left out', async () => {
    const { page, end } = await site();
    await drawn(page);
    const search = page.getByRole('searchbox', { name: 'Search the actions' });
    await search.fill('drive');
    await until(page, () => document.querySelectorAll('cd-keyboard-games > cd-section cd-list cd-item').length === 1);
    assert.deepEqual(await rows(page), ['Drive forward']);
    assert.deepEqual(await marked(page), ['KeyW']);
    // The words on the keys count: "ctrl" finds Ctrl+N and Ctrl.
    await search.fill('ctrl');
    await until(page, () => document.querySelectorAll('cd-keyboard-games > cd-section cd-list cd-item').length === 2);
    assert.deepEqual(await rows(page), ['Night vision', 'Crouch']);
    await search.fill('nothing like it');
    await until(page, () => !!document.querySelector('cd-keyboard-games cd-empty'));
    assert.equal(await page.locator('cd-keyboard-games cd-empty').innerText(), 'Nothing found');
    await search.fill('');
    // One group: its actions, in the accent, without a legend.
    await page.locator('cd-keyboard-games cd-segmented label', { hasText: 'SRV' }).click();
    await until(page, () => document.querySelectorAll('cd-keyboard-games > cd-section cd-list cd-item').length === 4);
    assert.deepEqual(await rows(page), ['Drive forward', 'Handbrake', 'Turret mode', 'Headlights']);
    assert.deepEqual(await marked(page), ['KeyL', 'KeyU', 'KeyW', 'Space']);
    assert.equal(await page.locator('cd-keyboard-games cd-keymap [data-color]').count(), 0);
    assert.equal(await page.locator('cd-keyboard-games cd-legend').count(), 0);
    await page.locator('cd-keyboard-games cd-segmented label', { hasText: 'All' }).click();
    await until(page, () => (document.querySelector('cd-keyboard-games > cd-section cd-list')?.textContent ?? '').includes('Throttle up'));
    assert.ok((await rows(page)).includes('Emote wheel'));
    await page.getByRole('switch', { name: 'Without a key' }).click();
    await until(page, () => !(document.querySelector('cd-keyboard-games')?.textContent ?? '').includes('Emote wheel'));
    assert.equal((await rows(page)).length, GAMES.elite.actions.length - 1);
    await end();
  });

  test('a game with the player’s changes only offers no free keys, says so, and names its install; picking a game changes the address', async () => {
    const { page, end } = await site(undefined, { hash: '#/keyboard/games/star_citizen' });
    await drawn(page);
    assert.equal(await page.getByRole('combobox', { name: 'Game' }).inputValue(), 'star_citizen');
    const text = await said(page);
    assert.match(text, /Only what you changed is shown\./);
    assert.doesNotMatch(text, /\bFree\b|\bChanged\b/);
    assert.match(await page.locator('cd-section[heading="Actions"] .kit-section-sub').innerText(), /^actionmaps\.xml · LIVE · /);
    // U held with Shift marks U; Star map's key was taken away.
    assert.equal(await key(page, 'KeyU').getAttribute('aria-label'), 'U: Shift+U: Eject');
    assert.equal(await row(page, 'Star map').locator('.kg-no-key').innerText(), 'No key');
    await page.getByRole('combobox', { name: 'Game' }).selectOption('elite');
    await until(page, () => location.hash === '#/keyboard/games/elite');
    await until(page, () => (document.querySelector('cd-keyboard-games')?.textContent ?? '').includes('Custom.4.2.binds'));
    await end();
  });

  test('a game whose file holds all its keys but wasn’t read whole offers no free keys either, in its own words', async () => {
    const cut = { ...GAMES.elite, id: 'minecraft', name: 'Minecraft', complete: false, holds: 'all', layout: null, file: { name: 'options.txt', changed: 1798000000 } };
    const { page, end } = await site({ games: { minecraft: cut } }, { hash: '#/keyboard/games/minecraft' });
    await drawn(page);
    const text = await said(page);
    assert.match(text, /Not all of the game’s keys are shown\./);
    assert.doesNotMatch(text, /Only what you changed|\bFree\b/);
    assert.equal(await page.getByRole('switch', { name: 'Free keys' }).count(), 0);
    await end();
  });

  test('a file of changes with none in it says that nothing was changed, not that nothing was found', async () => {
    const untouched = { ...GAMES.star_citizen, groups: [], actions: [], unknown: 0 };
    const { page, problems, end } = await site({ games: { star_citizen: untouched } }, { hash: '#/keyboard/games/star_citizen' });
    // The keyboard is drawn, with nothing marked on it.
    await until(page, () => !!document.querySelector('cd-keyboard-games cd-keymap [data-key="KeyZ"]') && !!document.querySelector('cd-keyboard-games cd-empty'));
    assert.equal(await page.locator('cd-keyboard-games cd-keymap [data-tone="marked"]').count(), 0);
    const text = await said(page);
    assert.match(text, /No keys changed in Star Citizen/);
    assert.match(text, /Only what you changed is shown\./);
    assert.doesNotMatch(text, /Nothing found/);
    assert.deepEqual(problems, []);
    await end();
  });

  test('the words on the keys are fitted again when the keys change size though the room for the drawing stays', async () => {
    // A narrow window: the keys are as small as they get, the drawing scrolls, and a key has room for one line.
    const { page, end } = await site(undefined, { width: 800, height: 900 });
    await drawn(page);
    const word = (/** @type {string} */ id) => key(page, id).locator('.kit-keymap-word').evaluate((w) => w.textContent ?? '');
    const size = () => key(page, 'KeyZ').evaluate((k) => Math.round(k.getBoundingClientRect().width));
    const small = await size();
    assert.ok(small <= 34, `the smallest keys: ${small}`);
    assert.doesNotMatch(await word('KeyZ'), /\n/, 'one line on a small key');
    // Larger keys in the same room, as a touch screen gets them: two lines now.
    await page.evaluate(() => {
      const larger = new CSSStyleSheet();
      larger.replaceSync('.kit-keymap { --u: 52px !important; }');
      document.adoptedStyleSheets = [...document.adoptedStyleSheets, larger];
    });
    await until(page, () => (document.querySelector('cd-keyboard-games cd-keymap [data-key="KeyZ"] .kit-keymap-word')?.textContent ?? '').includes('\n'));
    assert.equal(await word('KeyZ'), 'Flight\nassist');
    assert.ok(await size() > small);
    // And none of them reaches into what stands on its key.
    const over = await page.evaluate(() => [...document.querySelectorAll('cd-keyboard-games cd-keymap .kit-keymap-word')].filter((w) => {
      const label = w.parentElement?.querySelector('.kit-keymap-label');
      const range = document.createRange();
      range.selectNodeContents(w);
      return !!label && !!w.textContent && range.getBoundingClientRect().top < label.getBoundingClientRect().bottom - 1;
    }).map((w) => w.parentElement?.getAttribute('data-key')));
    assert.deepEqual(over, []);
    await end();
  });

  test('the free keys: a switch at the drawing shows exactly them, in one look, and how many', async () => {
    const { page, end } = await site({ hotkeys: [{ key: 'Pause', do: { action: 'profile_next' } }, { key: 'Ctrl+Alt+Q', do: { action: 'lighting_toggle' } }] });
    await drawn(page);
    await key(page, 'KeyW').click();
    await page.getByRole('switch', { name: 'Free keys' }).click();
    await until(page, () => !document.querySelector('cd-keyboard-games cd-keymap [data-tone="marked"]'));
    // What nothing has; not Windows' keys, not Fn, not a hotkey's key alone (Pause), but a key a hotkey holds with others (Q).
    // Those are drawn as keys are, each saying so, and none can be picked; the others faint, for orientation.
    const free = await page.evaluate(() => [...document.querySelectorAll('cd-keyboard-games cd-keymap button')].map((k) => k.getAttribute('data-key')));
    const buttons = await page.locator('cd-keyboard-games cd-keymap button').evaluateAll((ks) => ks.map((k) => [/** @type {HTMLButtonElement} */ (k).disabled, k.getAttribute('aria-label')]));
    assert.ok(buttons.every(([off, name]) => off === true && / Free$/.test(String(name))), JSON.stringify(buttons.slice(0, 3)));
    for (const k of ['KeyQ', 'F1', 'ScrollLock', 'BracketLeft', 'ControlRight', 'Numpad1', 'NumpadEnter']) assert.ok(free.includes(k), `${k} is free: ${free}`);
    for (const k of ['KeyW', 'KeyY', 'Digit2', 'Pause', 'ControlLeft', 'MetaLeft', 'MetaRight']) assert.ok(!free.includes(k), `${k} isn't free`);
    assert.ok(await page.locator('cd-keyboard-games cd-keymap span.other[data-id="KeyW"]').count() === 1, 'W is drawn for orientation');
    assert.equal(await page.locator('cd-keyboard-games cd-keymap :is([data-tone="marked"], .kit-keymap-corner, [data-color], .kit-keymap-word, .kit-keymap-mark)').count(), 0,
      'nothing of the game, no corners, no colours');
    await key(page, 'KeyQ').click({ force: true });
    await page.waitForTimeout(100);
    assert.equal(await page.locator('cd-keyboard-games cd-section[heading="On Q"]').count(), 0, 'a free key isn’t picked');
    // The count where the legend was; each key's name for a screen reader; the list as before, the picked key let go.
    assert.equal(await page.locator('cd-keyboard-games cd-legend').count(), 0);
    assert.equal((await page.locator('cd-keyboard-games .kg-count').textContent())?.split(':')[0], `${free.length} free`);
    assert.match(await page.locator('cd-keyboard-games .kg-count .kg-sr').textContent() ?? '', /^: .*\bQ\b.*\bNum Enter\b/);
    assert.ok(await page.locator('cd-keyboard-games cd-section[heading="Actions"]').count() === 1);
    // Off: the game's drawing again.
    await page.getByRole('switch', { name: 'Free keys' }).click();
    await drawn(page);
    assert.ok((await marked(page)).includes('KeyW'));
    assert.equal(await page.locator('cd-keyboard-games cd-legend').count(), 1);
    await end();
  });

  test('a file that names keys Candela doesn’t know offers no free keys and says why', async () => {
    const actions = [...GAMES.elite.actions, { id: 'Section', name: 'Comms panel', group: 'ship', changed: false, bindings: [[{ other: 'Key_Section' }]] }];
    for (const [unknown, line] of [[1, 'Free keys aren’t shown: one key name in the file is unknown.'], [3, 'Free keys aren’t shown: 3 key names in the file are unknown.']]) {
      const { page, end } = await site({ games: { elite: { ...GAMES.elite, actions, unknown } } });
      await drawn(page);
      assert.equal(await page.locator('cd-keyboard-games .kit-toolbar-note').innerText(), line);
      assert.equal(await page.getByRole('switch', { name: 'Free keys' }).count(), 0);
      // The legend stays; the name as the file has it, in the list.
      assert.equal(await page.locator('cd-keyboard-games cd-legend').count(), 1);
      assert.equal(await row(page, 'Comms panel').locator('cd-keys').last().innerText(), 'Key_Section');
      await end();
    }
  });

  /** Elite Dangerous with something on every part of the mouse, on one button of two groups, and on what isn't drawn. */
  const MOUSY = {
    ...GAMES.elite,
    actions: [...GAMES.elite.actions, ...actionsOf([
      ['Target', 'Target ahead', 'ship', ['m:middle']], ['NextFire', 'Next fire group', 'ship', ['m:wheel_down']],
      ['Chaff', 'Chaff', 'ship', ['m:back']], ['HeatSink', 'Heat sink', 'ship', ['ControlLeft+m:back']],
      ['Shield', 'Shield cell', 'ship', ['m:forward']], ['Horn', 'Horn', 'srv', ['m:forward']],
      ['Melee', 'Melee', 'foot', ['m:button6']], ['Lean', 'Lean', 'foot', ['AltLeft+m:wheel_left']],
    ])],
  };

  test('the mouse is drawn with what the game has on its parts, said in words beside it; a part picked shows what is on it', async () => {
    const { page, end } = await site({ games: { elite: MOUSY }, hotkeys: [{ key: 'MouseBack', do: { action: 'profile_next' } }] }, { width: 1920 });
    await drawn(page);
    // The parts the tab knows are the parts the kit draws.
    assert.deepEqual(await page.evaluate(async () => {
      const [{ MOUSE_PLACES }, { MOUSE_PARTS }] = await Promise.all([import('/js/lib/game-keys.js'), import('/js/kit/mousemap.js')]);
      return [Object.values(MOUSE_PLACES).sort(), [...MOUSE_PARTS].sort()];
    }).then(([a, b]) => a.join() === b.join()), true);
    // Every part has something: in its group's colour, the accent for two groups, a count for several actions.
    assert.deepEqual(await markedParts(page), ['MouseBack', 'MouseForward', 'MouseLeft', 'MouseMiddle', 'MouseRight', 'WheelDown', 'WheelUp']);
    const colour = (/** @type {string} */ id) => part(page, id).getAttribute('data-color');
    assert.deepEqual(await Promise.all(['MouseLeft', 'MouseMiddle', 'WheelUp', 'MouseBack', 'MouseForward'].map(colour)), ['2', '2', '5', '2', null]);
    assert.equal(await part(page, 'MouseForward').locator('.kit-mousemap-mark').innerText(), '2');
    assert.equal(await part(page, 'MouseLeft').locator('.kit-mousemap-mark').count(), 0);
    // A modifier held with a button is said with it; one of Candela's hotkeys on it: a dot, and the tooltip says both.
    assert.equal(await part(page, 'MouseBack').getAttribute('title'), 'Back button: Chaff\nCtrl+Mouse back: Heat sink\nCandela: Back button, Next profile');
    assert.equal(await part(page, 'MouseBack').locator('.kit-mousemap-corner').count(), 1);
    assert.equal(await page.locator('cd-keyboard-games cd-mousemap .kit-mousemap-corner').count(), 1);
    // Ctrl held with the back button isn't what Ctrl does: the key has only Crouch.
    assert.equal(await key(page, 'ControlLeft').getAttribute('aria-label'), 'Ctrl: Crouch');
    // In words beside it: what each part does, then the part, in a hand's order.
    assert.deepEqual(await onMouse(page), [
      'Primary fire | Left', 'Secondary fire | Right', 'Target ahead | Middle', 'Zoom | Wheel up', 'Next fire group | Wheel down',
      'Shield cell, Horn | Forward', 'Chaff, Heat sink | Back',
    ]);
    // What isn't drawn is in the actions' list only, in words.
    assert.equal(await row(page, 'Melee').locator('cd-keys').innerText(), 'Mouse button 6');
    assert.equal((await row(page, 'Lean').locator('cd-keys').innerText()).replace(/\s+/g, ''), 'Alt+Wheelleft');
    assert.equal(await key(page, 'AltLeft').getAttribute('data-tone'), 'plain');

    // A part picked on the drawing: the list shows what is on it, and its row beside the mouse is pressed.
    const all = await rows(page);
    await part(page, 'MouseForward').click();
    await until(page, () => document.querySelector('cd-keyboard-games cd-section[heading="On Mouse forward"]') !== null);
    assert.deepEqual(await rows(page), ['Shield cell', 'Horn']);
    assert.equal(await part(page, 'MouseForward').getAttribute('aria-pressed'), 'true');
    const beside = (/** @type {string} */ name) => page.locator('cd-keyboard-games .kg-mouse cd-item').filter({ hasText: name }).getByRole('button');
    assert.equal(await beside('Shield cell, Horn').getAttribute('aria-pressed'), 'true');
    assert.equal(await beside('Chaff, Heat sink').getAttribute('aria-pressed'), 'false');
    // Its row beside the mouse picks a part as well, and once more shows all again.
    await beside('Chaff, Heat sink').click();
    await until(page, () => document.querySelector('cd-keyboard-games cd-section[heading="On Mouse back"]') !== null);
    assert.deepEqual(await rows(page), ['Chaff', 'Heat sink']);
    assert.equal(await part(page, 'MouseBack').getAttribute('aria-pressed'), 'true');
    await beside('Chaff, Heat sink').click();
    await until(page, (n) => document.querySelectorAll('cd-keyboard-games > cd-section cd-list cd-item').length === n, all.length);

    // An action picked shows all of its keys, on the keyboard and on the mouse.
    await row(page, 'Heat sink').getByRole('button').click();
    await until(page, () => document.querySelectorAll('cd-keyboard-games cd-mousemap [data-tone="marked"]').length === 1);
    assert.deepEqual([await marked(page), await markedParts(page)], [['ControlLeft'], ['MouseBack']]);
    assert.deepEqual(await onMouse(page), ['Heat sink | Back']);
    await row(page, 'Heat sink').getByRole('button').click();
    await until(page, () => document.querySelectorAll('cd-keyboard-games cd-mousemap [data-tone="marked"]').length === 7);

    // A group narrows the mouse as it does the keyboard.
    await page.getByRole('radio', { name: 'SRV' }).click();
    await until(page, () => document.querySelectorAll('cd-keyboard-games cd-mousemap [data-tone="marked"]').length === 1);
    assert.deepEqual(await onMouse(page), ['Horn | Forward']);
    assert.equal(await part(page, 'MouseForward').locator('.kit-mousemap-mark').count(), 0);
    await page.getByRole('radio', { name: 'All' }).click();
    await until(page, () => document.querySelectorAll('cd-keyboard-games cd-mousemap [data-tone="marked"]').length === 7);

    // The free keys: the mouse only stands there, nothing of it can be picked, and its list is gone; its place stays.
    const placed = () => page.evaluate(() => Math.round(/** @type {HTMLElement} */ (document.querySelector('cd-keyboard-games cd-mousemap')).getBoundingClientRect().left));
    const before = await placed();
    await page.getByRole('switch', { name: 'Free keys' }).click();
    await until(page, () => document.querySelector('cd-keyboard-games cd-keymap')?.hasAttribute('disabled') === true);
    assert.equal(await page.locator('cd-keyboard-games cd-mousemap button').count(), 0);
    assert.equal(await page.locator('cd-keyboard-games cd-mousemap [data-tone="marked"]').count(), 0);
    assert.equal(await page.locator('cd-keyboard-games .kg-mouse cd-item').count(), 0);
    assert.equal(await placed(), before);
    assert.deepEqual(await unnamedControls(page), []);
    await end();
  });

  test('the special keys’ names fit their keys, in German and in Spanish, also where the keys are small', async () => {
    const appearance = /** @type {() => Promise<any>} */ (pretend()['GET /api/appearance']);
    for (const [language, width] of /** @type {[string, number][]} */ ([['de', 800], ['es', 1024], ['de', 1280]])) {
      const { page, end } = await site({ games: { elite: MOUSY } }, { width, more: { 'GET /api/appearance': async () => ({ ...(await appearance()), language }) } });
      await drawn(page);
      const cut = await page.evaluate(() => [...document.querySelectorAll('cd-keyboard-games cd-keymap [data-key] .kit-keymap-label')]
        .filter((l) => /** @type {HTMLElement} */ (l).scrollWidth > /** @type {HTMLElement} */ (l).clientWidth + 1).map((l) => l.textContent));
      assert.deepEqual(cut, [], `${language}, ${width} px`);
      if (language === 'de') assert.equal(await key(page, 'PageUp').innerText().then((t) => t.split('\n')[0]), 'Bild↑');
      await end();
    }
  });

  test('the mouse stands beside the keyboard while the keys keep room for their words, and below it otherwise', async () => {
    /** Where the two are, and how wide a key is. @param {import('playwright-core').Page} page */
    const where = (page) => page.evaluate(() => {
      const box = (/** @type {string} */ sel) => /** @type {HTMLElement} */ (document.querySelector(`cd-keyboard-games ${sel}`)).getBoundingClientRect();
      const [keyboard, mouse] = [box('.kg-keyboard'), box('.kg-mouse')];
      return {
        beside: mouse.left >= keyboard.right && mouse.top === keyboard.top, below: mouse.top >= keyboard.bottom && mouse.left === keyboard.left,
        key: box('cd-keymap [data-key="KeyJ"]').width, fits: document.documentElement.scrollWidth <= innerWidth,
      };
    });
    for (const [width, beside] of /** @type {[number, boolean][]} */ ([[2560, true], [1920, true], [1680, false], [1440, false], [1280, false], [800, false]])) {
      const { page, end } = await site({ games: { elite: MOUSY } }, { width });
      await drawn(page);
      const w = await where(page);
      assert.deepEqual({ beside: w.beside, below: w.below, fits: w.fits }, { beside, below: !beside, fits: true }, `${width} px: ${JSON.stringify(w)}`);
      // Beside the mouse a key is never narrower than the 44 px its words need.
      if (beside) assert.ok(w.key >= 43, `${width} px: a key ${w.key} px wide`);
      await end();
    }
    // A keyboard without a number pad leaves the room sooner.
    const small = await site({ games: { elite: MOUSY }, keyboards: [{ id: 'hid:small', name: 'A small one', size: '80', iso: true, extras: [] }] }, { width: 1680 });
    await drawn(small.page);
    assert.equal((await where(small.page)).beside, true);
    await small.end();
  });

  test('a game of many groups picks one from a list', async () => {
    const twelve = bigGame({ id: 'twelve', name: 'Twelve Groups', actions: 60, groups: 12 });
    const { page, end } = await site({ games: { twelve } });
    await drawn(page);
    assert.equal(await page.locator('cd-keyboard-games cd-segmented').count(), 0);
    const group = page.getByRole('combobox', { name: 'Group' });
    assert.deepEqual((await group.locator('option').allInnerTexts()).slice(0, 3), ['All groups', 'Flight', 'Combat']);
    assert.equal(await group.locator('option').count(), 13);
    assert.equal(await page.locator('cd-keyboard-games cd-section[level="3"]').count(), 12);
    await group.selectOption('g3');
    await until(page, () => document.querySelectorAll('cd-keyboard-games > cd-section cd-list cd-item').length === 5);
    assert.deepEqual(await rows(page), ['Cycle shields 1', 'Raise engines 1', 'Fire weapons 1', 'Next scanner 1', 'Toggle target 1']);
    await group.selectOption({ index: 0 });
    await until(page, () => document.querySelectorAll('cd-keyboard-games > cd-section cd-list cd-item').length === 60);
    // Four groups at most side by side.
    const four = await site({ games: { four: bigGame({ id: 'four', actions: 20, groups: 4 }) } });
    await drawn(four.page);
    assert.deepEqual(await four.page.locator('cd-keyboard-games cd-segmented label').allInnerTexts(), ['All', 'Flight', 'Combat', 'Mining', 'Salvage']);
    await four.end();
    await end();
  });

  test('a game the size of a real one shows, dense, and a search narrows it', async () => {
    const big = bigGame();
    const { page, end } = await site({ games: { big } }, { hash: '#/keyboard/games/big' });
    await until(page, () => document.querySelectorAll('cd-keyboard-games > cd-section cd-list cd-item').length === 1200, undefined, 15000);
    assert.equal(await page.locator('cd-keyboard-games cd-section[level="3"]').count(), 30);
    assert.equal(await page.locator('cd-keyboard-games > cd-section cd-list[dense]').count(), 30);
    await search(page, 'toggle shields 3');
    assert.deepEqual(await rows(page), ['Toggle shields 3']);
    await search(page, 'shields');
    assert.equal((await rows(page)).length, 100);
    await search(page, '');
    assert.equal((await rows(page)).length, 1200);
    await end();
  });

  test('a name that would be cut stands on its key by its short name; a stick’s button and a key by its number are said in words', async () => {
    const actions = [
      ...GAMES.elite.actions.map((a) => (a.id === 'Supercruise' ? { ...a, name: 'Supercruise or hyperspace', short: 'Jump' } : a)),
      { id: 'ID_PTT', name: 'Push to talk', group: 'ship', changed: true, bindings: [[{ stick: { device: '', button: 41 } }], [{ stick: { device: 'Made-up Stick', button: 5 } }]] },
      { id: 'ID_SHOT', name: 'Screenshot', group: 'ship', changed: true, bindings: [[{ code: 250 }]] },
      { id: 'throttle', name: 'Throttle', group: 'ship', changed: true, bindings: [[{ stick_axis: 12 }], [{ mouse_axis: 0 }]] },
    ];
    const { page, end } = await site({ games: { elite: { ...GAMES.elite, actions } } }, { width: 390, height: 844, touch: true });
    await drawn(page);
    await until(page, () => (document.querySelector('cd-keyboard-games cd-keymap [data-key="KeyJ"] .kit-keymap-word')?.textContent ?? '') !== '');
    assert.equal(await key(page, 'KeyJ').locator('.kit-keymap-word').innerText(), 'Jump');
    const keys = (/** @type {string} */ name) => row(page, name).locator('cd-keys').evaluateAll((all) => all.map((k) => /** @type {HTMLElement} */ (k).innerText.trim()));
    assert.deepEqual(await keys('Push to talk'), ['Joystick, button 41', 'Made-up Stick, button 5']);
    assert.deepEqual(await keys('Screenshot'), ['Key 250']);
    assert.deepEqual(await keys('Throttle'), ['Joystick axis 12', 'Mouse axis 0']);
    await end();
  });

  test('the words on the keys: two lines at most, cut only where a word is too long, and no stub', async () => {
    for (const how of [{ width: 1280 }, { width: 390, height: 844, touch: true }, { width: 900 }]) {
      const { page, end } = await site(undefined, how);
      await drawn(page);
      await page.waitForTimeout(100);
      const words = await page.evaluate(() => [...document.querySelectorAll('cd-keyboard-games .kit-keymap-word')].map((w) => ({
        word: /** @type {HTMLElement} */ (w).dataset.short && !(w.textContent ?? '').includes('…') && !(/** @type {HTMLElement} */ (w).dataset.word ?? '').startsWith((w.textContent ?? '').split('\n')[0])
          ? /** @type {HTMLElement} */ (w).dataset.short : /** @type {HTMLElement} */ (w).dataset.word, lines: (w.textContent ?? '').split('\n').filter(Boolean), fits: w.scrollWidth <= w.clientWidth + 1,
        clear: w.getBoundingClientRect().top >= (w.parentElement?.querySelector('.kit-keymap-label')?.getBoundingClientRect().bottom ?? 0) - 1,
      })));
      assert.ok(words.length > 5, `${how.width}: ${words.length} words`);
      for (const w of words) {
        assert.ok(w.lines.length <= 2 && w.fits && w.clear, `${how.width}: ${JSON.stringify(w)}`);
        assert.ok(w.lines.every((l) => !l.endsWith('…') || l.slice(0, -1).length > 3), `${how.width}: a stub ${JSON.stringify(w)}`);
        if (w.lines.length) assert.ok(w.lines.join(' ').replace(/…$/, '').length > 0 && (w.word ?? '').startsWith(w.lines[0].replace(/…$/, '')), JSON.stringify(w));
      }
      // Two lines where a name has two words and the key the room.
      if (how.width === 1280) assert.ok(words.some((w) => w.lines.length === 2), JSON.stringify(words));
      await end();
    }
  });

  test('picking another game forgets the last one’s failure', async () => {
    /** @type {(v: unknown) => void} */
    let answer = () => {};
    const { page, problems, end } = await site(undefined, {
      over: {
        '/api/games/keys/elite': () => reply(500, { error: 'The file is being written.' }),
        '/api/games/keys/star_citizen': () => new Promise((done) => { answer = done; }),
      },
    });
    await until(page, () => /Couldn’t read the keys of Elite Dangerous/.test(document.querySelector('cd-keyboard-games cd-note')?.textContent ?? ''));
    await page.getByRole('combobox', { name: 'Game' }).selectOption('star_citizen');
    await until(page, () => location.hash === '#/keyboard/games/star_citizen');
    await page.waitForTimeout(100);
    const text = await said(page);
    assert.doesNotMatch(text, /Couldn’t read|being written/);
    assert.match(text, /Loading…/);
    answer(GAMES.star_citizen);
    await drawn(page);
    problems.splice(0, problems.length, ...problems.filter((p) => !/status of 500/.test(p)));
    await end();
  });

  test('a reload at the window’s focus that fails keeps what shows; the next focus brings it fresh', async () => {
    let list = 0, one = 0;
    const svc = keyboardService();
    const renamed = { ...GAMES.elite, actions: GAMES.elite.actions.map((a) => (a.id === 'ThrottleUp' ? { ...a, name: 'Throttle forward' } : a)) };
    const { page, problems, asked, end } = await site(undefined, {
      over: {
        '/api/games/keys': (/** @type {any} */ req) => (++list === 2 ? reply(500, { error: 'The service is busy.' }) : /** @type {any} */ (svc.api['/api/games/keys'])(req)),
        '/api/games/keys/elite': () => (++one === 1 ? GAMES.elite : one === 2 ? reply(500, { error: 'The file is being written.' }) : renamed),
      },
    });
    await drawn(page);
    // The list fails: what shows stays.
    await page.evaluate(() => window.dispatchEvent(new Event('focus')));
    await until(page, () => true);
    for (let i = 0; i < 40 && asked('/api/games/keys') < 2; i++) await page.waitForTimeout(25);
    await page.waitForTimeout(150);
    assert.equal(await page.locator('cd-keyboard-games cd-note').count(), 0);
    assert.ok((await rows(page)).includes('Throttle up'));
    // The list now, the game's keys fail: they stay too.
    await page.evaluate(() => window.dispatchEvent(new Event('focus')));
    for (let i = 0; i < 40 && asked('/api/games/keys/elite') < 2; i++) await page.waitForTimeout(25);
    await page.waitForTimeout(150);
    assert.equal(await page.locator('cd-keyboard-games cd-note').count(), 0);
    assert.ok((await rows(page)).includes('Throttle up'));
    // The next focus: fresh.
    await page.evaluate(() => window.dispatchEvent(new Event('focus')));
    await until(page, () => (document.querySelector('cd-keyboard-games > cd-section cd-list')?.textContent ?? '').includes('Throttle forward'));
    assert.deepEqual([asked('/api/games/keys'), asked('/api/games/keys/elite')], [4, 3]);
    problems.splice(0, problems.length, ...problems.filter((p) => !/status of 500/.test(p)));
    await end();
  });

  test('each state of a game says what it is, and with none here, which games can be read', async () => {
    const { page, end } = await site(undefined, { hash: '#/keyboard/games/war_thunder' });
    await until(page, () => !!document.querySelector('cd-keyboard-games cd-note'));
    assert.equal(await page.locator('cd-keyboard-games cd-note').innerText(), 'Candela can’t read the keys of War Thunder The file ends in the middle of a binding. (line 212)');
    assert.equal(await page.locator('cd-keyboard-games cd-note').getAttribute('tone'), 'warn');
    await page.goto(`${h.url}/#/keyboard/games/factorio`);
    await until(page, () => /No file with the keys of Factorio found/.test(document.querySelector('cd-keyboard-games')?.textContent ?? ''));
    await page.goto(`${h.url}/#/keyboard/games/minecraft`);
    await until(page, () => /Minecraft isn’t on this PC/.test(document.querySelector('cd-keyboard-games')?.textContent ?? ''));
    assert.equal(await page.locator('cd-keyboard-games cd-keymap').count(), 0);
    await end();
    const none = await site({ games: { minecraft: GAMES.minecraft, other: { ...GAMES.minecraft, id: 'other', name: 'Truck Simulator' } } });
    await until(none.page, () => !!document.querySelector('cd-keyboard-games cd-empty'));
    assert.equal((await none.page.locator('cd-keyboard-games cd-empty').innerText()).replace(/\n+/g, '\n'), 'None of these games is on this PC\nCandela can read the keys of Minecraft and Truck Simulator.');
    await none.end();
  });

  test('an older service says so', async () => {
    const { page, end } = await site(undefined, { over: { '/api/games/keys': reply(404, null) } });
    await until(page, () => !!document.querySelector('cd-keyboard-games cd-note'));
    assert.equal(await page.locator('cd-keyboard-games cd-note').innerText(), 'A game’s keys need a newer version of the Candela service.');
    await end();
  });

  test('a load that fails says so with Try again, and the window’s focus asks again', async () => {
    let list = 0, one = 0;
    const svc = keyboardService();
    const { page, problems, asked, end } = await site(undefined, {
      over: {
        '/api/games/keys': (/** @type {any} */ req) => (++list === 1 ? reply(500, { error: 'The service is busy.' }) : /** @type {any} */ (svc.api['/api/games/keys'])(req)),
        '/api/games/keys/elite': () => (++one === 1 ? reply(500, { error: 'The file is being written.' }) : GAMES.elite),
      },
    });
    await until(page, () => !!document.querySelector('cd-keyboard-games cd-note[tone="bad"]'));
    assert.equal((await page.locator('cd-keyboard-games cd-note').innerText()).replace(/\n+/g, '\n'), 'Couldn’t read the games’ keys. The service is busy.\nTry again');
    await page.getByRole('button', { name: 'Try again' }).click();
    // The list now; the game's keys fail once in their turn.
    await until(page, () => /Couldn’t read the keys of Elite Dangerous/.test(document.querySelector('cd-keyboard-games cd-note')?.textContent ?? ''));
    assert.equal(await page.getByRole('combobox', { name: 'Game' }).inputValue(), 'elite');
    await page.evaluate(() => window.dispatchEvent(new Event('focus')));
    await drawn(page);
    assert.deepEqual([asked('/api/games/keys'), asked('/api/games/keys/elite')], [3, 2]);
    // And again each time the window gets the focus: the player may have changed keys meanwhile. Nothing at intervals.
    await page.evaluate(() => window.dispatchEvent(new Event('focus')));
    await page.waitForFunction(() => true);
    for (let i = 0; i < 40 && asked('/api/games/keys/elite') < 3; i++) await page.waitForTimeout(25);
    assert.deepEqual([asked('/api/games/keys'), asked('/api/games/keys/elite')], [4, 3]);
    problems.splice(0, problems.length, ...problems.filter((p) => !/status of 500/.test(p)));
    await end();
  });

  test('another computer sees the same', async () => {
    const status = { version: '0.1.0', uptime_s: 10, devices: 0, this_pc: false };
    const { page, end } = await site(undefined, { more: { '/api/status': status } });
    await drawn(page);
    await key(page, 'KeyW').click();
    await until(page, () => document.querySelector('cd-keyboard-games cd-section[heading="On W"]') !== null);
    await end();
  });

  test('on a phone only the drawing scrolls sideways, and everything is big enough to hit', async () => {
    // Every part of the mouse with something on it: a marked part has a wider line, which a finger's room goes by.
    const { page, end } = await site({ games: { elite: MOUSY } }, { width: 390, height: 844, touch: true });
    await drawn(page);
    const fit = await page.evaluate(() => {
      const scroll = /** @type {HTMLElement} */ (document.querySelector('cd-keyboard-games .kit-keymap-scroll'));
      return { inside: scroll.scrollWidth > scroll.clientWidth, page: document.documentElement.scrollWidth <= innerWidth };
    });
    assert.deepEqual(fit, { inside: true, page: true });
    const { count, small } = await smallTargets(page, { within: 'cd-keyboard-games', except: 'cd-help' });
    assert.ok(count > 100, `${count} controls`);
    assert.deepEqual(small, []);
    await end();
  });

  test('in a very wide window the drawing and the list stay a block at the left, each name near its keys', async () => {
    const { page, end } = await site(undefined, { width: 2560, height: 1200 });
    await drawn(page);
    const box = await page.evaluate(() => {
      const right = (/** @type {string} */ sel) => Math.max(...[...document.querySelectorAll(sel)].map((el) => el.getBoundingClientRect().right));
      const left = /** @type {HTMLElement} */ (document.querySelector('cd-keyboard-games')).getBoundingClientRect().left;
      return {
        sections: right('cd-keyboard-games > cd-section') - left, items: right('cd-keyboard-games > cd-section cd-item') - left,
        keys: right('cd-keyboard-games > cd-section cd-item cd-keys') - left, toolbar: right('cd-keyboard-games > cd-toolbar > *') - left,
        switch: right('cd-keyboard-games cd-switch') - left, keyboard: right('cd-keyboard-games cd-keymap') - left,
      };
    });
    assert.ok(Object.values(box).every((x) => x <= 1280), JSON.stringify(box));
    // The mouse with its list stands beside the keyboard, right after it.
    const mouse = await page.evaluate(() => {
      const box = (/** @type {string} */ sel) => /** @type {HTMLElement} */ (document.querySelector(`cd-keyboard-games ${sel}`)).getBoundingClientRect();
      const [keyboard, map, list] = [box('.kg-keyboard'), box('cd-mousemap'), box('.kg-mouse cd-list')];
      return { beside: map.left - keyboard.right, level: Math.abs(box('.kg-mouse').top - keyboard.top), list: list.left - map.right, wide: list.right - map.left };
    });
    assert.deepEqual({ beside: mouse.beside, level: mouse.level }, { beside: 24, level: 0 }, JSON.stringify(mouse));
    assert.ok(mouse.list >= 8 && mouse.wide <= 440, JSON.stringify(mouse));
    await end();
  });
});
