// The Audio page's parts from the programs', ChatMix's and game profiles' API
// and the microphones' noise removal (pages/audio/programs.js, profiles.js,
// noise.js, through extras.js) in a browser: ChatMix's switch in the Programs
// head and its bar under it while on (its value, the headset's dial, held by a
// game profile, its problems), quieter music's beside it; a program's Plays on and tag in its row's ⋯
// menu; the programs playing outside the stream mix as rows after the
// channels, with their volume and mute as Me and Add to stream; the headset on
// "You hear on"; the Game profiles side panel (listed once it answers, the row
// that applies, each choice sent, a program added from the window or by its
// file, Remove, Everything else) and a game profile's preset in charge of a
// device's effects; a device's linked headset and the card to its settings; a
// microphone's noise strength, its health and its test recording; what another
// computer sees, and the page without the Audio effects module. The pretend
// service is settings-service.js's.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { skipReason, start, unnamedControls, until } from './harness.js';
import { changes, service } from './settings-service.js';

const skip = await skipReason();
const BOOT = '/test/browser/audio-boot.js';

/** A part's words, its spaces as one. @param {import('playwright-core').Locator} l */
const text = async (l) => (await l.innerText()).replace(/\s+/g, ' ').trim();

/** Clicks Undo in the newest toast that says `said`. @param {import('playwright-core').Page} page @param {string} said */
const undo = (page, said) => page.locator('cd-toast:not(.out)', { hasText: said }).getByRole('button', { name: 'Undo' }).click();

/**
 * Opens a row's ⋯ menu and chooses one of its choices.
 * @param {import('playwright-core').Page} page @param {string} role  The ⋯ button's data-role. @param {string} name
 */
async function choose(page, role, name) {
  await page.locator(`cd-button[data-role="${role}"] button`).click();
  await page.getByRole('menuitemradio', { name, exact: true }).click();
}

/** A row's ⋯ menu's choices: each name and whether it is chosen. @param {import('playwright-core').Page} page @param {string} role */
async function menuChoices(page, role) {
  await page.locator(`cd-button[data-role="${role}"] button`).click();
  const menu = page.getByRole('menu');
  await menu.waitFor();
  const out = await menu.locator('[role="menuitemradio"]').evaluateAll((b) => b.map((x) => [x.textContent?.trim(), x.getAttribute('aria-checked') === 'true']));
  await page.keyboard.press('Escape');
  await menu.waitFor({ state: 'hidden' });
  return out;
}

/** Waits until `fn` (in the test, not the page) is true. @param {() => boolean} fn */
async function settled(fn, timeout = 4000) {
  const end = Date.now() + timeout;
  while (!fn()) {
    if (Date.now() > end) throw new Error('timed out waiting for the pretend service');
    await new Promise((ok) => { setTimeout(ok, 20); });
  }
}

/** The Audio effects module installed, the plugin on the Wave:3, War Thunder a channel of the stream mix. */
const withMix = () => {
  const s = service({ settings: { optional_modules: ['micfx'] } });
  const m = s.state.micfx.microphones[0];
  m.plugin = { ...m.plugin, state: 'running', added: true, slot: 'endpoint', processing: true };
  s.state.mixes.channels.push({ id: 'war-thunder', name: 'War Thunder', source: { kind: 'app', exe: 'aces.exe' }, stream: { level: 1, muted: false }, monitor: { level: 0.8, muted: false } });
  return s;
};

describe('Audio › programs, ChatMix, game profiles and noise', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: BOOT }); });
  after(() => h?.close());

  test('a program’s row says where it really plays; playing elsewhere than chosen, in amber with why', async () => {
    const { api, state } = withMix();
    const apps = /** @type {Record<string, any>} */ (state.apps);
    const discord = apps.programs.find((/** @type {any} */ p) => p.exe === 'discord.exe');
    Object.assign(discord, { output: 'headset', output_name: 'Headset Earphone', output_connected: true, output_set: true, plays_on: ['spk'] });
    const { page, problems, context } = await h.page({ width: 1440, height: 900, api });
    await page.goto(`${h.url}/#/audio`);
    const where = page.locator('[data-role="ap-where-discord.exe"]');
    await where.waitFor();
    assert.equal(await text(where), 'Plays on Speakers, chosen Headset Earphone (start Discord again to move it)');
    assert.equal(await where.getAttribute('class'), 'au-away');
    assert.equal(await text(page.locator('[data-role="ap-where-spotify.exe"]')), 'On Speakers', 'the default: its real output');
    // The headset gone: why it plays elsewhere.
    Object.assign(discord, { output: 'usb', output_name: 'USB Speakers', output_set: false });
    await page.reload();
    await where.waitFor();
    assert.equal(await text(where), 'Plays on Speakers, chosen USB Speakers (USB Speakers isn’t connected)');
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('ChatMix: its switch in the Programs head, its bar under it while on with its value and each side’s share, the headset’s dial; a game profile holds it; its problems in words', async () => {
    const { api, state } = withMix();
    state.chatmix.problems = ['discord.exe\'s level can\'t be set: access denied', 'game profiles: the default output can\'t be put back: denied'];
    const { page, problems, context, calls } = await h.page({ width: 1600, height: 1000, api });
    await page.goto(`${h.url}/#/audio`);
    const on = page.locator('[data-role="au-programs"] .au-head cd-switch[data-role="cm-on"]');
    await on.waitFor();
    // Off: the switch alone, saying so; no bar.
    assert.equal(await on.getAttribute('title'), 'Off: every program plays at its own level');
    assert.equal(await page.locator('#set-chatmix, [data-role="cm-balance"], [data-role="cm-source"], cd-switch[data-role="cm-dial"]').count(), 0);
    // Its problems, the game profiles' left to their panel; shown while it is off too.
    assert.deepEqual(await page.locator('[data-role="cm-problems"] li').allInnerTexts(), ['Discord.exe\'s level can\'t be set: access denied.']);

    await on.locator('input').click();
    await settled(() => state.chatmix.enabled);
    const cm = page.locator('#set-chatmix');
    await cm.locator('[data-role="cm-balance"]').waitFor();
    assert.equal(await on.getAttribute('title'), null, 'on, it doesn’t say it is off');
    // The bar between the head and the rows.
    const [head, bar, list] = await Promise.all(['[data-role="au-programs"] .au-head', '#set-chatmix', '[data-role="au-programs"] .au-list']
      .map((sel) => page.locator(sel).evaluate((x) => x.getBoundingClientRect().toJSON())));
    assert.ok(bar.top >= head.bottom - 0.5 && list.top >= bar.bottom - 0.5, 'under the head, over the rows');
    assert.equal(await text(cm.locator('[data-role="cm-shares"]')), 'Game 100 % · Chat 100 %');
    assert.equal(await text(cm.locator('[data-role="cm-source"]')), 'Set here');
    assert.equal(await cm.locator('cd-switch[data-role="cm-dial"]').getAttribute('label'), 'Use the dial on Arctis Nova 7');
    assert.equal(await cm.locator('cd-help').getAttribute('label'), 'About ChatMix');
    assert.equal(await page.locator('[data-role="cm-no-tags"]').count(), 0, 'programs are tagged');
    const value = cm.locator('cd-slider[data-role="cm-value"] input.num');
    await value.fill('-40');
    await value.press('Enter');
    await settled(() => state.chatmix.setting === -40);
    await until(page, () => document.querySelector('[data-role="cm-shares"]')?.textContent?.includes('Chat 60 %'));
    // Discord, tagged Chat, plays at 60 % of its level now: its tag's chip says so.
    assert.equal(await text(page.locator('li[data-program="discord.exe"] [data-role="mx-tag"]')), 'Chat');
    await until(page, () => document.querySelector('[data-program="discord.exe"] [data-role="mx-tag"]')?.getAttribute('title') === 'ChatMix: at 60 %');

    // The dial moved: it drives the value.
    state.chatmix.dialMoved = true;
    await until(page, () => document.querySelector('[data-role="cm-source"]')?.textContent === 'From the dial on Arctis Nova 7', undefined, 5000);
    await cm.locator('cd-switch[data-role="cm-dial"] input').click();
    await settled(() => state.chatmix.dial === false);
    await undo(page, 'no longer moves ChatMix');
    await settled(() => state.chatmix.dial === true);

    // War Thunder's game profile holds it while the game is in front: the slider waits.
    state.profiles.enabled = true;
    await until(page, () => document.querySelector('[data-role="cm-source"]')?.textContent === 'Set by War Thunder’s game profile', undefined, 5000);
    assert.equal(await cm.locator('cd-slider[data-role="cm-value"] input[type="range"]').isDisabled(), true);
    assert.equal(await text(cm.locator('[data-role="cm-shares"]')), 'Game 100 % · Chat 60 %');
    assert.match(await cm.locator('[data-role="cm-shares"]').getAttribute('title') ?? '', /^A game profile holds ChatMix/);

    assert.deepEqual(changes(calls).filter((c) => c.includes('chatmix')), [
      'PATCH /api/audio/chatmix {"enabled":true}',
      'PATCH /api/audio/chatmix {"value":-40}',
      'PATCH /api/audio/chatmix {"dial":false}',
      'PATCH /api/audio/chatmix {"dial":true}',
    ]);
    assert.deepEqual(await unnamedControls(page), []);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('Quieter music: its switch beside ChatMix’s, its bar while on with the level and whether someone talks; a hint without the tags; nothing where the service can’t', async () => {
    const { api, state } = withMix();
    const { page, problems, context, calls } = await h.page({ width: 1600, height: 1000, api });
    await page.goto(`${h.url}/#/audio`);
    const on = page.locator('[data-role="au-programs"] .au-head cd-switch[data-role="qm-on"]');
    await on.waitFor();
    assert.equal(await on.getAttribute('title'), 'Off: music keeps its level while someone talks in voice chat');
    assert.equal(await page.locator('[data-role="qm-bar"]').count(), 0);

    await on.locator('input').click();
    const bar = page.locator('#set-quiet-music');
    await bar.waitFor();
    assert.equal(await text(bar.locator('[data-role="qm-now"]')), 'Music 30 %');
    assert.equal(await page.locator('[data-role="qm-state"], [data-role="qm-no-tags"], [data-role="cm-bar"]').count(), 0, 'no call yet, the tags are there, ChatMix stays off');
    const level = bar.locator('cd-slider[data-role="qm-level"] input.num');
    await level.fill('15');
    await level.press('Enter');
    await settled(() => state.chatmix.quiet_music.level === 15);
    await until(page, () => document.querySelector('[data-role="qm-now"]')?.textContent === 'Music 15 %');

    // A call and music play, then someone talks.
    Object.assign(state.chatmix.quiet_music, { active: true });
    await until(page, () => document.querySelector('[data-role="qm-state"]')?.textContent === 'Nobody talks', undefined, 5000);
    Object.assign(state.chatmix.quiet_music, { talking: true });
    await until(page, () => document.querySelector('[data-role="qm-state"]')?.textContent === 'Someone talks', undefined, 5000);

    // No program is tagged Music any more.
    state.apps.programs.find((/** @type {any} */ p) => p.tag === 'music').tag = null;
    await page.locator('[data-role="qm-no-tags"]').waitFor();

    await on.locator('input').click();
    await settled(() => !state.chatmix.quiet_music.enabled);
    await undo(page, 'Music keeps its level');
    await settled(() => state.chatmix.quiet_music.enabled);
    assert.deepEqual(changes(calls).filter((c) => c.includes('chatmix')), [
      'PATCH /api/audio/chatmix {"quiet_music":{"enabled":true}}',
      'PATCH /api/audio/chatmix {"quiet_music":{"level":15}}',
      'PATCH /api/audio/chatmix {"quiet_music":{"enabled":false}}',
      'PATCH /api/audio/chatmix {"quiet_music":{"enabled":true}}',
    ]);
    assert.deepEqual(await unnamedControls(page), []);

    // Linux can't tell how loud a program plays: no switch.
    state.chatmix.quiet_music.supported = false;
    await on.waitFor({ state: 'detached' });
    assert.equal(await page.locator('[data-role="qm-bar"]').count(), 0);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('programs: Plays on and the tag in a row’s ⋯ menu; the programs playing outside the stream mix as rows after the channels, with their volume and mute as Me and Add to stream; the headset on “You hear on”', async () => {
    const { api, state } = withMix();
    // The headset is the default output now.
    state.devices.outputs[0].default = false;
    state.devices.outputs[1].default = true;
    const { page, problems, context, calls } = await h.page({ width: 1600, height: 1000, api });
    await page.goto(`${h.url}/#/audio`);
    await page.locator('li[data-program]').first().waitFor();

    // War Thunder is a channel: its tag's chip; its output and tag in its ⋯ menu, with Remove; its volume is the Me fader.
    const wt = page.locator('.mx-channel[data-channel="war-thunder"]');
    assert.equal(await text(wt.locator('[data-role="mx-tag"]')), 'Game');
    assert.deepEqual(await menuChoices(page, 'mx-menu-war-thunder'), [
      ['Default (Headset Earphone)', true], ['Speakers', false], ['Headset Earphone', false],
      ['No tag', false], ['Game', true], ['Chat', false], ['Music', false],
    ]);
    assert.equal(await wt.locator('[data-role^="ap-volume"]').count(), 0, 'no second volume');

    // The programs playing: those that aren't channels, then OBS, which isn't running; after the channels in the same list.
    // Stream: Add to stream on each running one; OBS says only you hear it, Me that it isn't running.
    const loose = page.locator('[data-role="au-programs"] li[data-program]');
    assert.deepEqual(await loose.evaluateAll((li) => li.map((x) => [/** @type {HTMLElement} */ (x).dataset.program, x.querySelector('.au-stream')?.textContent?.trim()])), [
      ['spotify.exe', 'Add to stream'], ['discord.exe', 'Add to stream'], ['firefox.exe', 'Add to stream'], ['obs64.exe', 'Only you hear it'],
    ]);
    assert.deepEqual(await page.locator('[data-role="au-programs"] .au-list > li').evaluateAll((li) => li.map((x) => /** @type {HTMLElement} */ (x).dataset.channel ?? /** @type {HTMLElement} */ (x).dataset.program)),
      ['war-thunder', 'spotify.exe', 'discord.exe', 'firefox.exe', 'obs64.exe']);
    assert.equal(await page.locator('li[data-program="obs64.exe"] [data-role^="ap-volume"]').count(), 0, 'no volume while it isn’t running');
    assert.equal(await text(page.locator('li[data-program="obs64.exe"] .au-none[data-fader="monitor"]')), 'Not running');
    assert.deepEqual((await menuChoices(page, 'ap-menu-obs64.exe')).find((c) => c[1])?.[0], 'Headset Earphone', 'its output is kept');
    assert.equal(await page.locator('.mx-channel').count(), 1, 'the stream mix’s rows stay its one channel');

    // Volume, mute, output and tag of Spotify.
    const vol = page.locator('cd-slider[data-role="ap-volume-spotify.exe"] input.num');
    assert.equal(await vol.inputValue(), '50');
    await vol.fill('30');
    await vol.press('Enter');
    await settled(() => state.apps && state.apps.programs[1].volume === 0.3);
    await page.locator('cd-button[data-role="ap-mute-spotify.exe"] button').click();
    await settled(() => state.apps && state.apps.programs[1].muted === true);
    await until(page, () => document.querySelector('cd-button[data-role="ap-mute-spotify.exe"] button')?.getAttribute('aria-pressed') === 'true');
    await choose(page, 'ap-menu-spotify.exe', 'Headset Earphone');
    await settled(() => state.apps && state.apps.programs[1].output === 'headset');
    await undo(page, 'Spotify plays on Headset Earphone');
    await settled(() => state.apps && state.apps.programs[1].output === null);
    await choose(page, 'ap-menu-firefox.exe', 'Chat');
    await settled(() => state.apps && state.apps.programs[3].tag === 'chat');
    // A channel's tag, too.
    await choose(page, 'mx-menu-war-thunder', 'Music');
    await settled(() => state.apps && state.apps.programs[0].tag === 'music');

    // You hear on the headset: the Arctis Nova 7 Candela runs, with its battery, links to its page.
    assert.equal(await text(page.locator('[data-role="au-heard"] .au-fact-name')), 'Headset Earphone');
    const heard = page.locator('[data-role="au-heard"] [data-role="mx-heard-linked"]');
    assert.equal(await text(heard), 'Arctis Nova 7 Battery 80 %');
    assert.equal(await heard.locator('a').getAttribute('href'), '#/devices/steelseries%3A2202%3Ademo');

    assert.deepEqual(changes(calls).filter((c) => c.includes('/api/audio/apps')), [
      'PATCH /api/audio/apps/spotify.exe {"volume":0.3}',
      'PATCH /api/audio/apps/spotify.exe {"muted":true}',
      'PATCH /api/audio/apps/spotify.exe {"output":"headset"}',
      'PATCH /api/audio/apps/spotify.exe {"output":null}',
      'PATCH /api/audio/apps/firefox.exe {"tag":"chat"}',
      'PATCH /api/audio/apps/aces.exe {"tag":"music"}',
    ]);
    assert.deepEqual(await unnamedControls(page), []);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('a right click on a program, a channel and a device shows its menu: a row’s the same as its ⋯, a device’s settings and the device it belongs to', async () => {
    const { api, state } = withMix();
    state.devices.outputs[0].default = false;
    state.devices.outputs[1].default = true;
    const { page, problems, context, calls } = await h.page({ width: 1600, height: 1000, api });
    await page.goto(`${h.url}/#/audio`);
    await page.locator('li[data-program]').first().waitFor();
    const PANEL = 'cd-context-menu [role="menu"]:popover-open';
    /** The open menu's name and items. */
    const shown = () => page.evaluate((sel) => {
      const panel = document.querySelector(sel);
      return panel ? { name: panel.getAttribute('aria-label'), items: [...panel.querySelectorAll('.kit-menu-item, .kit-menu-sep')].map((el) => (el.matches('.kit-menu-sep') ? '—' : el.textContent?.trim())) } : null;
    }, PANEL);
    /** A ⋯ menu's items. @param {string} role */
    const dots = async (role) => {
      await page.locator(`cd-button[data-role="${role}"] button`).click();
      const menu = page.locator('cd-menu [role="menu"]:popover-open');
      await menu.waitFor();
      const out = await menu.locator('.kit-menu-item, .kit-menu-sep').evaluateAll((els) => els.map((el) => (el.matches('.kit-menu-sep') ? '—' : el.textContent?.trim())));
      await page.keyboard.press('Escape');
      await menu.waitFor({ state: 'hidden' });
      return out;
    };

    // A program: the same as its ⋯; a choice there is sent.
    await page.click('li[data-program="spotify.exe"] .au-title', { button: 'right' });
    await page.waitForSelector(PANEL);
    const spotify = await shown();
    assert.equal(spotify?.name, 'Menu for Spotify');
    await page.keyboard.press('Escape');
    assert.deepEqual(spotify?.items, await dots('ap-menu-spotify.exe'));
    await page.click('li[data-program="spotify.exe"] .au-title', { button: 'right' });
    await page.click(`${PANEL} [role="menuitemradio"]:has-text("Chat")`);
    await settled(() => state.apps && state.apps.programs[1].tag === 'chat');

    // A channel of the stream mix: its programs' choices, then Remove.
    await page.click('.mx-channel[data-channel="war-thunder"] .au-title', { button: 'right' });
    await page.waitForSelector(PANEL);
    const wt = await shown();
    assert.equal(wt?.name, 'Menu for War Thunder');
    assert.deepEqual(wt?.items.slice(-2), ['—', 'Remove']);
    await page.keyboard.press('Escape');
    assert.deepEqual(wt?.items, await dots('mx-menu-war-thunder'));

    // You hear on: its settings, and the Candela device it belongs to; Open settings opens them.
    await page.click('[data-role="au-heard"] .au-fact-name', { button: 'right' });
    await page.waitForSelector(PANEL);
    assert.deepEqual(await shown(), { name: 'Menu for Headset Earphone', items: ['Open settings', 'Open Arctis Nova 7'] });
    assert.equal(await page.getAttribute(`${PANEL} a.kit-menu-item`, 'href'), '#/devices/steelseries%3A2202%3Ademo/headset');
    await page.click(`${PANEL} .kit-menu-item:has-text("Open settings")`);
    await until(page, () => location.hash.startsWith('#/audio/devices/'));
    await page.click('[data-role="au-heard"] .au-fact-name', { button: 'right' });
    await page.waitForSelector(PANEL);
    assert.equal((await shown())?.items[0], 'Close settings');
    await page.keyboard.press('Escape');

    assert.deepEqual(changes(calls).filter((c) => c.includes('/api/audio/apps')), ['PATCH /api/audio/apps/spotify.exe {"tag":"chat"}']);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('a row’s picture: the program’s own icon where the service lists one, asked for only then; its letters otherwise, or when it doesn’t load', async () => {
    const { api, state } = withMix();
    if (!state.apps) throw new Error('no programs');
    const own = (/** @type {string} */ exe) => state.apps && state.apps.programs.find((/** @type {any} */ p) => p.exe === exe);
    own('aces.exe').icon = '/api/audio/apps/aces.exe/icon?v=1a2b';
    own('spotify.exe').icon = '/api/audio/apps/spotify.exe/icon?v=3c4d';
    // Discord's address answers with something that isn't a picture.
    own('discord.exe').icon = '/api/audio/apps/discord.exe/icon?v=5e6f';
    api['GET /api/audio/apps/discord.exe/icon'] = { not: 'a picture' };
    const { page, problems, context, calls } = await h.page({ width: 1600, height: 1000, api });
    // 1×1 PNG, as the service's icons are PNGs.
    const png = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==', 'base64');
    for (const exe of ['aces.exe', 'spotify.exe']) {
      await page.route(`**/api/audio/apps/${exe}/icon*`, (r) => { calls.push({ method: 'GET', path: `/api/audio/apps/${exe}/icon`, body: null }); return r.fulfill({ contentType: 'image/png', body: png }); });
    }
    await page.goto(`${h.url}/#/audio`);
    const strip = (/** @type {string} */ sel) => page.locator(sel).locator('.mx-avatar');
    // War Thunder, a channel; Spotify, only you hear it: their own icons, loaded.
    for (const [sel, src] of [['[data-channel="war-thunder"]', '/api/audio/apps/aces.exe/icon?v=1a2b'], ['li[data-program="spotify.exe"]', '/api/audio/apps/spotify.exe/icon?v=3c4d']]) {
      await strip(sel).locator('img').waitFor();
      assert.equal(await strip(sel).locator('img').getAttribute('src'), src, sel);
      await until(page, (q) => /** @type {HTMLImageElement | null} */ (document.querySelector(`${q} .mx-avatar img`))?.naturalWidth === 1, sel);
      assert.equal(await strip(sel).locator('.mx-avatar-letters').isVisible(), false, `${sel}: no letters over its icon`);
    }
    // Firefox has none: its letters, and nothing asked for.
    assert.equal(await text(strip('li[data-program="firefox.exe"]')), 'F');
    assert.equal(await strip('li[data-program="firefox.exe"]').locator('img').count(), 0);
    // Discord's didn't load: hidden, its letters instead.
    await until(page, () => /** @type {HTMLImageElement | null} */ (document.querySelector('li[data-program="discord.exe"] .mx-avatar img'))?.hidden === true);
    assert.equal(await text(strip('li[data-program="discord.exe"]')), 'D');
    const asked = [...new Set(calls.map((c) => c.path).filter((x) => x.endsWith('/icon')))].sort();
    assert.deepEqual(asked, ['/api/audio/apps/aces.exe/icon', '/api/audio/apps/discord.exe/icon', '/api/audio/apps/spotify.exe/icon']);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('Game profiles: in their side panel from the header, listed once the service answers; the row that applies, each choice sent, Everything else, a program added from the window or by its file, Remove; a game profile’s preset in charge of the effects is said on the device', async () => {
    const { api, state } = withMix();
    state.profiles.enabled = true;
    // War Thunder's profile runs Bass boost on the speakers now.
    const spk = state.micfx.outputs[0];
    spk.enabled = true;
    spk.plugin = { ...spk.plugin, state: 'running', added: true, slot: 'endpoint', processing: true };
    spk.profile_preset = 'bass_boost';
    const { page, problems, context, calls } = await h.page({ width: 1600, height: 1000, api });
    await page.goto(`${h.url}/#/audio`);
    const fxState = page.locator('[data-role="au-heard"] [data-role="afx-state"]');
    await fxState.waitFor();
    assert.equal(await text(fxState), 'Effects on · Bass boost (game profile)');
    assert.equal(await fxState.getAttribute('data-state'), 'on');
    await page.locator('cd-button[data-role="au-profiles"] a').click();
    await page.locator('cd-sheet #set-game-profiles .gp-table').waitFor();
    assert.equal(await page.evaluate(() => location.hash), '#/audio/profiles');
    assert.equal(await page.title(), 'Game profiles – Audio – Candela');
    assert.equal(await page.locator('cd-button[data-role="au-profiles"]').getAttribute('pressed'), 'true');
    assert.equal(await text(page.locator('[data-role="gp-now"]')), 'Applies now: War Thunder. In front now: aces.exe');
    assert.deepEqual(await page.locator('.gp-table tbody tr').evaluateAll((tr) => tr.map((x) => [/** @type {HTMLElement} */ (x).dataset.row, x.classList.contains('gp-active')])),
      [['aces', true], ['*', false]]);
    const sel = (/** @type {string} */ role) => page.locator(`cd-select[data-role="${role}"] select`);
    assert.deepEqual(await Promise.all(['gp-headphones-0', 'gp-microphone-0', 'gp-chatmix-0', 'gp-output-0'].map((r) => sel(r).inputValue())), ['bass_boost', 'broadcast', '-40', 'headset']);
    assert.deepEqual(await sel('gp-headphones-else').locator('option').allInnerTexts(), ['Leave as it is', 'Flat', 'Bass boost', 'Clear voices', 'Night']);

    // A choice of a row, and Everything else made by its first choice.
    await sel('gp-chatmix-0').selectOption('-75');
    await settled(() => state.profiles.rows[0].chatmix === -75);
    await sel('gp-output-else').selectOption('spk');
    await settled(() => state.profiles.everything_else?.output === 'spk');
    await undo(page, 'Everything else, Output: ');
    await settled(() => state.profiles.everything_else === null);

    // Added from the window, then by its file; the second time a program can't be added.
    const dialog = page.getByRole('dialog', { name: 'Add a program' });
    await page.locator('cd-button[data-role="gp-add"] button').click();
    assert.equal(await dialog.locator('cd-button[data-role="gp-add-aces.exe"] button').isDisabled(), true, 'War Thunder has a row');
    await dialog.locator('cd-button[data-role="gp-add-spotify.exe"] button').click();
    await settled(() => state.profiles.rows.length === 2);
    await dialog.waitFor({ state: 'hidden' });
    await page.locator('cd-button[data-role="gp-add"] button').click();
    const file = dialog.locator('cd-input[data-role="gp-file"] input');
    await file.fill('C:\\Games\\vlc.exe');
    await until(page, () => document.querySelector('cd-input[data-role="gp-file"]')?.textContent?.includes('without a folder'));
    assert.equal(await dialog.locator('cd-button[data-role="gp-add-file"] button').isDisabled(), true);
    await file.fill('VLC.exe');
    await file.press('Enter');
    await settled(() => state.profiles.rows.length === 3);
    assert.deepEqual(state.profiles.rows.map((/** @type {any} */ r) => [r.program, r.name ?? '']), [['aces.exe', 'War Thunder'], ['spotify.exe', 'Spotify'], ['vlc.exe', '']]);
    await page.locator('.gp-table tbody tr[data-row="vlc"]').waitFor();

    // Removed; the switch off.
    await page.locator('cd-button[data-role="gp-remove-1"] button').click();
    await settled(() => state.profiles.rows.length === 2);
    await page.locator('cd-switch[data-role="gp-on"] input').click();
    await settled(() => !state.profiles.enabled);
    await until(page, () => !document.querySelector('[data-role="gp-now"]'));
    // Off: the switch says it; what that means is behind the row's "?".
    assert.equal(await page.locator('cd-switch[data-role="gp-on"] input').isChecked(), false);
    assert.equal(await page.locator('#setting-game-profiles-on cd-help').evaluate((x) => /** @type {any} */ (x).text), 'Off, nothing here changes your sound.');
    assert.equal(await page.locator('#set-game-profiles cd-help').first().getAttribute('label'), 'About Switch with the game in front');
    // Closed: back to the overview.
    await page.keyboard.press('Escape');
    await until(page, () => location.hash === '#/audio');
    await page.locator('#set-game-profiles').waitFor({ state: 'hidden' });

    // The ChatMix, Everything else and its Undo, two programs added, one removed, the switch.
    assert.equal(changes(calls).filter((c) => c.startsWith('PATCH /api/audio/game-profiles')).length, 7);
    assert.match(changes(calls).find((c) => c.includes('"everything_else":{')) ?? '', /"everything_else":\{"program":"","headphones":null,"microphone":null,"chatmix":null,"output":"spk"\}/);
    assert.deepEqual(await unnamedControls(page), []);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('a device’s settings: the headset it belongs to with its battery, and a card to its settings; a microphone’s noise strength, its health and its test recording', async () => {
    const { api, state } = withMix();
    const m = state.micfx.microphones[0];
    m.enabled = true;
    const { page, problems, context, calls } = await h.page({ width: 1600, height: 1000, api });
    // The whole chain (Advanced), where the strength's editor is.
    await page.addInitScript(() => localStorage.setItem('candela.audio.effects-view', '"advanced"'));
    await page.goto(`${h.url}/#/audio/devices/headset`);
    const head = page.locator('[data-role="audio-linked"]');
    await head.waitFor();
    assert.equal(await text(head), 'Part of Arctis Nova 7 Battery 80 %');
    assert.equal(await head.locator('a').getAttribute('href'), '#/devices/steelseries%3A2202%3Ademo');
    // Its effects in the main column; beside them the headset and whether the lights listen.
    assert.deepEqual(await page.locator('.au-panel[data-device="headset"] .au-panel-main > cd-card').evaluateAll((c) => c.map((x) => x.id)), ['set-afx']);
    assert.deepEqual(await page.locator('.au-panel[data-device="headset"] .au-panel-side > cd-card').evaluateAll((c) => c.map((x) => x.id)), ['set-audio-hardware', 'set-audio-listen']);
    assert.equal(await page.locator('cd-button[data-role="audio-hardware-open"] a').getAttribute('href'), '#/devices/steelseries%3A2202%3Ademo/headset');
    assert.equal(await page.locator('[data-role="afx-test"], [data-role="afx-noise-health"]').count(), 0, 'an output has neither');

    // The Wave:3 (Your voice): no linked device; its noise removal's line in the chain, always there.
    await page.locator('[data-role="au-voice"] button[data-role="au-open"]').click();
    await page.locator('.au-panel[data-device="wave3"]').waitFor();
    assert.equal(await page.evaluate(() => location.hash), '#/audio/devices/wave3');
    const test = page.locator('[data-role="afx-test"]');
    await test.waitFor();
    assert.equal(await page.locator('[data-role="audio-linked"], #set-audio-hardware').count(), 0);
    // The chain marks a noise removal that doesn't work; its editor says how it stands.
    await page.locator('.afx-stage[data-stage="noise"]').click();
    const health = page.locator('[data-role="afx-noise-health"]');
    await health.waitFor();
    // It restarted: said in its line, in words; the whole of it in its title.
    m.plugin.noise_health = { state: 'working', problem: null, message: null, restarts: 2, last_restart: { at_ms: Date.now(), problem: 'silent_output', reason: 'The noise remover put out silence while the microphone had sound, so it was taken out' } };
    await until(page, () => document.querySelector('[data-role="afx-noise-health"]')?.getAttribute('data-tone') === 'warn', undefined, 5000);
    assert.match(await health.getAttribute('title') ?? '', /^Noise removal restarted 2 times since an app started recording, last at .+\. The noise remover put out silence while the microphone had sound, so it was taken out\. It works again\.$/);
    m.plugin.noise_health = { state: 'not_working', problem: 'wrong_rate', message: null, restarts: 0, last_restart: null };
    await until(page, () => document.querySelector('[data-role="afx-noise-health"]')?.getAttribute('data-tone') === 'bad', undefined, 5000);
    assert.equal(await page.locator('.afx-stage[data-stage="noise"]').evaluate((b) => b.classList.contains('bad')), true, 'the chain marks it');

    // The test recording, with a take to compare: its line says what others hear.
    await test.locator('[data-role="afx-test-compare"]').check();
    assert.match(await text(test.locator('[data-role="afx-test-state"]')), /every program recording this microphone .* hears it without effects/);
    await test.locator('cd-button[data-role="afx-test-record"] button').click();
    await until(page, () => document.querySelector('.tk-set[data-slot="now"]')?.getAttribute('data-take') === 'effects', undefined, 5000);
    assert.match(await text(test.locator('.tk-set[data-slot="now"] .tk-peak')), /^(Reading the take…|peak −11\.8 dB)$/);
    await until(page, () => document.querySelector('.tk-set[data-slot="now"] .tk-peak')?.textContent?.trim() === 'peak −11.8 dB', undefined, 5000);
    const variant = test.locator('cd-segmented[data-role="afx-test-variant-now"]');
    await variant.getByRole('radio', { name: 'Effects off' }).check();
    await until(page, () => document.querySelector('.tk-set[data-slot="now"] .tk-peak')?.textContent?.trim() === 'peak −9.2 dB');
    // On an output: the service plays it.
    await test.locator('cd-select[data-role="afx-test-output"] select').selectOption('headset');
    await test.locator('cd-button[data-role="afx-test-play-now"] button').click();
    await settled(() => calls.some((c) => c.path === '/api/micfx/test-recording/play'));
    await until(page, () => !document.querySelector('cd-button[data-role="afx-test-delete"]')?.hasAttribute('disabled'), undefined, 5000);
    await test.locator('cd-button[data-role="afx-test-delete"] button').click();
    await settled(() => state.recording.state === 'idle');
    await until(page, () => document.querySelectorAll('.tk-set.tk-none').length === 2);

    // The noise removal's strength: Medium (Clean voice's); High sent, then a reduction of its own is Custom.
    m.plugin.noise_health = null;
    const strength = page.getByRole('radiogroup', { name: 'Strength' });
    await strength.waitFor();
    // Only the strength shows; the model and the exact reduction wait under Advanced, closed; the chain says the strength.
    assert.equal(await text(page.locator('.afx-stage[data-stage="noise"] .afx-stage-value')), 'Medium');
    const advanced = page.locator('details[data-role="afx-noise-advanced"]');
    assert.equal(await advanced.evaluate((d) => /** @type {HTMLDetailsElement} */ (d).open), false);
    assert.equal(await advanced.locator('cd-segmented[data-role="afx-noise-mode"]').isVisible(), false);
    await advanced.locator('summary').click();
    assert.equal(await advanced.locator('cd-segmented[data-role="afx-noise-mode"]').isVisible(), true);
    assert.equal(await advanced.locator('cd-slider[data-role="afx-noise-reduction_db"] input.num').inputValue(), '24');
    // How much more it takes out in pauses is there too (`pause_db`).
    assert.equal(await advanced.locator('cd-slider[data-role="afx-noise-pause_db"] input.num').inputValue(), '24');
    assert.equal(await strength.getByRole('radio', { name: 'Medium' }).isChecked(), true);
    await strength.getByRole('radio', { name: 'High' }).check();
    await settled(() => m.settings.noise.reduction_db === 40 && m.settings.noise.pause_db === 40);
    m.settings.noise.reduction_db = 30;
    await until(page, () => !!document.querySelector('cd-segmented[data-role="afx-noise-strength"] input[value="custom"]:checked'), undefined, 5000);
    assert.equal(await strength.getByRole('radio', { name: 'Custom' }).isDisabled(), true, 'Custom only shows');

    assert.deepEqual(changes(calls).filter((c) => /test-recording|noise_strength/.test(c)), [
      'POST /api/micfx/test-recording {"microphone":"wave3","compare":true}',
      'POST /api/micfx/test-recording/play {"take":"effects_off","output":"headset"}',
      'DELETE /api/micfx/test-recording null',
      'PATCH /api/micfx {"microphone":"wave3","noise_strength":"high"}',
    ]);
    assert.deepEqual(await unnamedControls(page), []);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('from another computer none of it is asked for (this PC’s only), and the page without the module still has ChatMix and the programs', async () => {
    const away = service({ here: false, settings: { optional_modules: ['micfx'] } });
    const { page, problems, context, calls } = await h.page({ width: 1280, height: 900, api: away.api });
    await page.goto(`${h.url}/#/audio`);
    await page.locator('[data-role="au-stream"] #set-mixes').waitFor({ timeout: 8000 });
    await page.goto(`${h.url}/#/audio/devices/wave3`);
    await page.locator('.au-panel[data-device="wave3"] #set-afx').waitFor();
    await page.waitForTimeout(300);
    assert.deepEqual(calls.filter((c) => /\/api\/audio\/(apps|chatmix|game-profiles)|test-recording/.test(c.path)), []);
    assert.equal(await page.locator('#set-chatmix, cd-switch[data-role="cm-on"], li[data-program], [data-role="afx-test"]').count(), 0);
    assert.equal(await page.locator('cd-button[data-role="au-profiles"]').count(), 0, 'no Game profiles in the header');
    // Its address says they aren't here.
    await page.goto(`${h.url}/#/audio/profiles`);
    await page.locator('.audio-profiles-panel cd-note').waitFor();
    assert.equal(await page.locator('.audio-profiles-panel cd-note').getAttribute('text'), 'Audio profiles per game aren’t in this version of the Candela service.');
    assert.deepEqual(problems, []);
    await context.close();

    const { api } = service();
    const second = await h.page({ width: 390, height: 800, api });
    await second.page.goto(`${h.url}/#/audio`);
    await second.page.locator('[data-role="afx-module"]').waitFor({ timeout: 8000 });
    await second.page.locator('[data-role="au-programs"] cd-switch[data-role="cm-on"]').waitFor();
    assert.ok(await second.page.locator('[data-role="au-programs"] li[data-program]').count() > 0, 'the programs only you hear');
    assert.equal(await second.page.locator('[data-role="au-stream"], [data-role="mx-add"]').count(), 0, 'no stream mix');
    assert.equal(await second.page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth), true, 'nothing sticks out on a phone');
    assert.deepEqual(await unnamedControls(second.page), []);
    assert.deepEqual(second.problems, []);
    await second.context.close();
  });
});
