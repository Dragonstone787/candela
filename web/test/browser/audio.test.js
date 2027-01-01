// The Audio page (pages/audio.js, pages/audio/wavelink.js) in a browser: its
// one overview (the two facts, Programs, Stream, Other devices; Programs and
// Stream themselves are audio-programs.test.js's and audio-mixes.test.js's, a
// device's effects audio-effects.test.js's) with its rows in shared columns, a
// device's settings opened in place by a click, the keyboard or the address,
// how the effects stand in words, the two side panels (Game profiles, Lighting
// and screens) and their addresses, whether the lights listen to a device,
// every entry the settings search knows and the old addresses that lead to
// it, Wave Link's card on a Wave microphone, and the page at a phone's width.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { skipReason, start, unnamedControls, until } from './harness.js';
import { changes, service } from './settings-service.js';
import { SETTINGS } from '../../js/pages/settings/search-index.js';

/** The whole chain of effects shown (Advanced), as this browser keeps it. */
const ADVANCED = { 'audio.effects-view': 'advanced' };

const skip = await skipReason();
const BOOT = '/test/browser/audio-boot.js';

/** What shows once the page is ready: the overview's fact cards; Lighting and screens' sources in its panel. */
const READY = {
  overview: '.au-facts .au-fact.heard[data-device]',
  lighting: '.audio-lighting #setting-sound-sources li',
};

/**
 * Opens an address of the Audio page and waits until it shows.
 * @param {import('playwright-core').Page} page @param {string} base @param {string} [hash]
 * @param {keyof typeof READY} [ready]
 */
async function openAudio(page, base, hash = '#/audio', ready = 'overview') {
  await page.goto(`${base}/${hash}`);
  await page.waitForSelector(READY[ready], { timeout: 8000 });
}

/** A device's settings, open in place, with its effects shown. @param {string} id */
const panelOf = (id) => `.au-panel[data-device="${id}"]`;

/**
 * Clicks Undo in the newest toast (one whose Undo was used fades out for a
 * moment), or in the one that says `said` (a change's toast comes once it is saved).
 * @param {import('playwright-core').Page} page @param {string} [said]
 */
const undo = (page, said) => page.locator('cd-toast:not(.out)', said ? { hasText: said } : {}).getByRole('button', { name: 'Undo' }).click();

/** A part's lines, its spaces as one. @param {import('playwright-core').Locator} l */
const text = async (l) => (await l.innerText()).replace(/\s+/g, ' ').trim();

/** The sections of the overview, in order: a fact's role or a section's heading. @param {import('playwright-core').Page} page */
const sections = (page) => page.locator('.au-page > *').evaluateAll((s) => s.map((x) => (x.classList.contains('au-facts')
  ? [...x.querySelectorAll('.au-fact')].map((f) => f.getAttribute('data-role')).join('+') : x.querySelector('h2')?.textContent ?? x.className)));

/** Other devices' groups: their heading and each device's name, what is under it and the effects' words. @param {import('playwright-core').Page} page */
const others = (page) => page.locator('[data-role="au-others"] .au-list > li').evaluateAll((li) => li.filter((x) => !x.classList.contains('au-open-panel')).map((x) => (x.classList.contains('au-sub')
  ? x.textContent?.trim()
  : [x.querySelector('.au-title')?.textContent, x.querySelector('.au-text > small')?.textContent ?? '', x.querySelector('[data-role="afx-state"]')?.textContent ?? null])));

/** A fact's name, its line of state words and its effects' state. @param {import('playwright-core').Page} page @param {'heard' | 'voice'} which */
const fact = (page, which) => page.locator(`[data-role="au-${which}"]`).evaluate((f) => ({
  name: f.querySelector('.au-fact-name')?.textContent,
  line: [...f.querySelectorAll('.au-fact-line > *')].map((x) => x.textContent?.trim()).filter(Boolean),
  state: f.querySelector('[data-role="afx-state"]')?.getAttribute('data-state') ?? null,
}));

describe('Audio', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: BOOT }); });
  after(() => h?.close());

  test('one overview: the two facts, Programs, Stream, Other devices; Game profiles and Lighting and screens in the header; the rows in shared columns; every control named', async () => {
    const { api, state } = service({ settings: { optional_modules: ['micfx'] } });
    Object.assign(state.wavelink, { supported: true, installed: true, state: 'connected', version: '3.2.5.3731', seen: true });
    const { page, problems, context } = await h.page({ width: 1600, height: 1000, api, stored: ADVANCED });
    await openAudio(page, h.url);
    await page.locator('[data-role="au-heard"] [data-role="afx-state"]').waitFor();
    await page.locator('[data-role="au-programs"] li.au-row').first().waitFor();
    assert.equal(await page.title(), 'Audio – Candela');
    assert.equal(await page.locator('cd-tabs').count(), 0, 'no tabs');
    assert.deepEqual(await sections(page), ['au-heard+au-voice', 'Programs', 'Stream', 'Other devices']);
    // The header: the two side panels' buttons, each a link to its address.
    assert.deepEqual(await page.locator('.au-header-actions cd-button').evaluateAll((b) => b.map((x) => [x.getAttribute('data-role'), x.querySelector('a, button')?.textContent?.trim(), x.querySelector('a')?.getAttribute('href')])),
      [['au-profiles', 'Game profiles', '#/audio/profiles'], ['au-lighting', 'Lighting and screens', '#/audio/lighting']]);

    // The facts: the default output, and the microphone the stream mix goes out of; how each stands in words.
    assert.deepEqual(await fact(page, 'heard'), { name: 'Speakers', line: ['Default', 'No effects'], state: 'off' });
    // A long name takes two lines on a wide window too, as on a phone.
    assert.equal(await page.locator('[data-role="au-heard"] .au-fact-name').evaluate((el) => getComputedStyle(el).webkitLineClamp), '2');
    assert.deepEqual(await fact(page, 'voice'), { name: 'Microphone (Wave:3)', line: ['Default', 'In the stream mix', 'No effects'], state: 'off' });
    // Other devices: the rest, by group, each with its effects' words.
    assert.deepEqual(await others(page), ['Playback', ['Headset Earphone', '', 'No effects'], 'Recording', ['Microphone', '', 'No effects']]);
    // The outputs' levels show; the microphones' only once asked for (measuring opens them).
    assert.equal(await page.locator('[data-role="au-heard"] .audio-level[data-level]').count(), 1);
    assert.equal(await page.locator('[data-role="au-others"] [data-kind="output"] .audio-level[data-level]').count(), 1);
    assert.equal(await page.locator('[data-kind="input"] .audio-level[data-level]').count(), 0);
    await page.locator('[data-role="au-others"] cd-button[data-role="audio-measure"]').click();
    await until(page, () => document.querySelectorAll('.au-page [data-kind="input"] .audio-level[data-level]').length === 2);
    // Show level of the voice is apart from its Settings: both in its head, one after the other.
    assert.deepEqual(await page.locator('[data-role="au-voice"] .au-fact-head > :is(cd-button, button)').evaluateAll((b) => b.map((x) => x.getAttribute('data-role'))),
      ['audio-measure-one', 'au-open']);

    // The rows' columns: the level, Me and Stream start at the same place in every row and under their names.
    const starts = await page.evaluate(() => {
      const left = (/** @type {Element | null} */ e) => (e ? Math.round(e.getBoundingClientRect().left) : null);
      const rows = [...document.querySelectorAll('.au-page li.au-row')];
      return {
        cols: [left(document.querySelector('.au-cols .au-level')), left(document.querySelector('.au-cols .au-me')), left(document.querySelector('.au-cols .au-stream'))],
        levels: [...new Set(rows.map((r) => left(r.querySelector(':scope > .au-level'))))],
        me: [...new Set(rows.filter((r) => r.querySelector(':scope > .au-me')).map((r) => left(r.querySelector(':scope > .au-me'))))],
        stream: [...new Set(rows.filter((r) => r.querySelector(':scope > .au-stream')).map((r) => left(r.querySelector(':scope > .au-stream'))))],
      };
    });
    assert.equal(starts.levels.length, 1, `one level column: ${starts.levels}`);
    assert.equal(starts.me.length, 1, `one Me column: ${starts.me}`);
    assert.equal(starts.stream.length, 1, `one Stream column: ${starts.stream}`);
    assert.deepEqual(starts.cols, [starts.levels[0], starts.me[0], starts.stream[0]], 'the columns’ names over them');
    // Other devices' rows end where the list ends: their effects' words take the columns after the level.
    const band = await page.locator('[data-role="au-others"] li.au-dev').first().evaluate((r) => {
      const words = /** @type {Element} */ (r.querySelector('.au-dev-state')).getBoundingClientRect();
      const end = /** @type {Element} */ (r.querySelector('.au-end')).getBoundingClientRect();
      return end.left - words.right;
    });
    assert.ok(band < 40, `no empty band between the words and the chevron: ${band}`);
    assert.deepEqual(await unnamedControls(page), []);
    assert.equal(await page.locator('#set-wavelink, .au-panel').count(), 0, 'no device’s settings until one is opened');
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('on Linux, where nothing can be listened to, Lighting and screens says so rather than “only the default output”', async () => {
    const { api, state } = service({ platform: 'linux' });
    api['/api/status'] = { ...api['/api/status'], demo: false };
    state.audio.supported = { capture: false };
    state.audio.capture = { state: 'unsupported', error: 'listening to the sound played is not supported on linux yet' };
    Object.assign(state.devices, { supported: false, app_capture: false, error: 'choosing sound devices is not supported on linux yet', inputs: [], apps: [] });
    const { page, problems, context } = await h.page({ width: 1440, height: 900, api });
    await openAudio(page, h.url, '#/audio/lighting', 'lighting');
    await until(page, () => !!document.querySelector('.audio-lighting cd-note.settings-in-card'));
    assert.equal(await page.locator('.audio-lighting cd-note.settings-in-card').getAttribute('text'), 'Not supported on this system.');
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('a device’s settings open in place, one at a time: a row clicked, a fact’s Settings with the keyboard, an address; the rows above never move; Back closes them', async () => {
    const { api } = service({ settings: { optional_modules: ['micfx'] } });
    const { page, problems, context } = await h.page({ width: 1440, height: 900, api, stored: ADVANCED });
    await openAudio(page, h.url);
    const top = (/** @type {string} */ sel) => page.locator(sel).first().evaluate((e) => Math.round(e.getBoundingClientRect().top + scrollY));
    const programsTop = await top('[data-role="au-programs"]');
    const othersHead = await top('[data-role="au-others"] .au-head');

    // A row clicked (not on a control): its settings under it, its button says so, the address names it.
    const row = page.locator('[data-role="au-others"] li.au-dev[data-device="headset"]');
    await row.locator('.au-title').click();
    await page.locator(`${panelOf('headset')} .afx-window`).waitFor();
    assert.equal(await page.evaluate(() => location.hash), '#/audio/devices/headset');
    assert.equal(await row.locator('[data-role="au-open"]').getAttribute('aria-expanded'), 'true');
    const panelId = await row.locator('[data-role="au-open"]').getAttribute('aria-controls');
    assert.equal(await page.locator(`#${panelId}`).getAttribute('data-device'), 'headset');
    assert.equal(await row.evaluate((r) => r.nextElementSibling?.querySelector('.au-panel')?.getAttribute('data-device')), 'headset', 'right under its row');
    assert.equal(await top('[data-role="au-programs"]'), programsTop, 'the rows above don’t move');
    assert.equal(await top('[data-role="au-others"] .au-head'), othersHead);
    assert.equal(await page.title(), 'Audio – Candela');

    // The voice's Settings, with the keyboard: the headset's close, the microphone's open under the facts.
    await page.locator('[data-role="au-voice"] [data-role="au-open"]').focus();
    await page.keyboard.press('Enter');
    await page.locator(`.au-fact-panel ${panelOf('wave3')} .afx-window`).waitFor();
    assert.equal(await page.locator('.au-panel').count(), 1, 'one at a time');
    assert.equal(await page.evaluate(() => location.hash), '#/audio/devices/wave3');
    assert.equal(await page.locator('[data-role="au-voice"]').getAttribute('class'), 'au-fact voice open');
    assert.equal(await page.locator('.au-facts').getAttribute('class'), 'au-facts open-voice');
    assert.equal(await page.evaluate(() => document.activeElement?.getAttribute('data-role')), 'au-open', 'the focus stays on the button');
    // Enter again closes them, back to the overview's address.
    await page.keyboard.press('Enter');
    await until(page, () => !document.querySelector('.au-panel') && location.hash === '#/audio');

    // By its address, loaded afresh: the microphone in Other devices.
    await openAudio(page, h.url, '#/audio/devices/mic');
    await page.locator(`[data-role="au-others"] ${panelOf('mic')} .afx-window`).waitFor();
    // Another address and Back: the device again.
    await page.evaluate(() => { location.hash = '#/audio/devices/spk'; });
    await page.locator(`.au-fact-panel ${panelOf('spk')}`).waitFor();
    await page.goBack();
    await page.locator(panelOf('mic')).waitFor();
    assert.equal(await page.locator('.au-panel').count(), 1);
    // The old address of Devices alone is the overview, nothing open.
    await openAudio(page, h.url, '#/audio/devices');
    await until(page, () => location.hash === '#/audio' && !document.querySelector('.au-panel'));
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('how the effects stand, in words from their state: on with a preset, a game profile’s preset in charge, held by Windows, set without the plugin; a device not connected; In the stream mix', async () => {
    const { api, state } = service({ settings: { optional_modules: ['micfx'] } });
    const out = (/** @type {string} */ id) => state.micfx.outputs.find((/** @type {any} */ d) => d.id === id);
    const mic = (/** @type {string} */ id) => state.micfx.microphones.find((/** @type {any} */ d) => d.id === id);
    Object.assign(out('spk'), { enabled: true, plugin: { state: 'running', added: true } });
    Object.assign(mic('wave3'), { enabled: true, plugin: { state: 'running', added: true }, profile_preset: 'broadcast' });
    Object.assign(mic('mic'), { enabled: true, plugin: { state: 'blocked', added: false } });
    Object.assign(out('headset'), { enabled: true, plugin: { state: 'not_added', added: false } });
    state.micfx.outputs.push({ ...structuredClone(out('headset')), id: 'usb-dac', name: 'USB DAC', connected: false, default: false });
    state.mixes.microphone = 'mic';
    const { page, problems, context } = await h.page({ width: 1440, height: 900, api, stored: ADVANCED });
    await openAudio(page, h.url);
    await until(page, () => document.querySelector('[data-role="au-heard"] [data-role="afx-state"]')?.getAttribute('data-state') === 'on');
    const presets = await page.evaluate(() => fetch('/api/micfx').then((r) => r.json()).then((v) => [v.output_presets?.find((/** @type {any} */ p) => p.id === 'flat')?.name, v.presets?.find((/** @type {any} */ p) => p.id === 'broadcast')?.name]));
    // The speakers' own preset; the microphone the stream mix goes out of is the voice now, its preset a game profile's.
    assert.deepEqual(await fact(page, 'heard'), { name: 'Speakers', line: ['Default', `Effects on · ${presets[0]}`], state: 'on' });
    await until(page, () => document.querySelector('[data-role="au-voice"]')?.getAttribute('data-device') === 'mic');
    assert.deepEqual(await fact(page, 'voice'), { name: 'Microphone', line: ['In the stream mix', 'Effects blocked by Windows'], state: 'blocked' });
    assert.deepEqual(await others(page), [
      'Playback', ['Headset Earphone', '', 'Effects set · plugin not on it'],
      'Recording', ['Microphone (Wave:3)', 'Default', `Effects on · ${presets[1]} (game profile)`],
      'Not connected', ['USB DAC', 'Not connected', 'Effects set · plugin not on it'],
    ]);
    // The tones: a warning where something keeps the effects from running.
    assert.deepEqual(await page.locator('[data-role="au-others"] [data-role="afx-state"]').evaluateAll((s) => s.map((x) => [x.getAttribute('data-state'), x.classList.contains('warn')])),
      [['no_plugin', true], ['on', false], ['no_plugin', true]]);
    // Not connected: no level, the row dimmed; its settings still open.
    const gone = page.locator('[data-role="au-others"] li.au-dev[data-device="usb-dac"]');
    assert.equal(await gone.getAttribute('class'), 'au-row au-dev gone');
    assert.equal(await gone.locator('.audio-level').count(), 0);
    await gone.locator('[data-role="au-open"]').click();
    await page.locator(panelOf('usb-dac')).waitFor();
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('what keeps your voice from being heard, worst first and never green, with the button that mends it: muted in Windows, the plugin not on it, an older one', async () => {
    const { api, state } = service({ settings: { optional_modules: ['micfx'] } });
    const mic = state.micfx.microphones.find((/** @type {any} */ d) => d.id === 'wave3');
    Object.assign(mic, { enabled: true, muted: true, plugin: { state: 'running', added: true, outdated: true } });
    const { page, problems, context, calls } = await h.page({ width: 1440, height: 900, api, stored: ADVANCED });
    await openAudio(page, h.url);
    await until(page, () => document.querySelector('[data-role="au-voice"] [data-role="afx-state"]')?.getAttribute('data-state') === 'muted');
    const voice = page.locator('[data-role="au-voice"]');
    assert.deepEqual(await fact(page, 'voice'), { name: 'Microphone (Wave:3)', line: ['Default', 'In the stream mix', 'Muted in Windows', 'Unmute'], state: 'muted' });
    assert.equal(await voice.locator('[data-role="afx-state"]').evaluate((x) => x.classList.contains('warn')), true);
    // By Hold to talk while its key is up: said calmly, and no Unmute that works against the hotkey.
    mic.hold_to_talk = true;
    await until(page, () => document.querySelector('[data-role="au-voice"] [data-role="afx-state"]')?.getAttribute('data-state') === 'held');
    assert.deepEqual((await fact(page, 'voice')).line, ['Default', 'In the stream mix', 'Muted · hold to talk']);
    assert.equal(await voice.locator('[data-role="afx-state"]').evaluate((x) => x.classList.contains('warn')), false);
    mic.hold_to_talk = false;
    await until(page, () => document.querySelector('[data-role="au-voice"] [data-role="afx-state"]')?.getAttribute('data-state') === 'muted');
    // Unmuted: the next thing, an older plugin, with Renew (the service's add).
    await voice.locator('cd-button[data-role="au-unmute"] button').click();
    await until(page, () => document.querySelector('[data-role="au-voice"] [data-role="afx-state"]')?.getAttribute('data-state') === 'outdated');
    assert.deepEqual((await fact(page, 'voice')).line, ['Default', 'In the stream mix', 'Effects on · older version', 'Renew']);
    assert.equal(await voice.locator('.au-panel').count(), 0, 'the button opens nothing');
    // Windows took the plugin off: Use on this device.
    mic.plugin = { state: 'not_loaded', added: true, cause: 'removed', why: 'Windows took Candela’s plugin off this microphone' };
    await until(page, () => document.querySelector('[data-role="au-voice"] [data-role="afx-state"]')?.getAttribute('data-state') === 'no_plugin');
    assert.deepEqual((await fact(page, 'voice')).line, ['Default', 'In the stream mix', 'Effects set · plugin not on it', 'Use on this device']);
    await voice.locator('cd-button[data-role="au-plugin-add"] button').click();
    await until(page, () => document.querySelector('[data-role="au-voice"] [data-role="afx-state"]')?.getAttribute('data-state') === 'on');
    // Nothing since Windows started: on, not blocked, and no button.
    mic.plugin = { state: 'not_loaded', added: true, cause: 'not_reported' };
    await page.waitForTimeout(2500);
    assert.deepEqual(await fact(page, 'voice'), { name: 'Microphone (Wave:3)', line: ['Default', 'In the stream mix', 'Effects on · Clean voice'], state: 'on' });
    assert.deepEqual(changes(calls).filter((c) => /muted|plugin/.test(c)), [
      'PATCH /api/micfx {"microphone":"wave3","muted":false}',
      'POST /api/micfx/plugin {"microphone":"wave3","action":"add"}',
    ]);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('the two side panels: Game profiles and Lighting and screens open from the header and by their addresses, over the overview; closed, the address is the overview’s again', async () => {
    const { api } = service({ settings: { optional_modules: ['micfx'] } });
    const { page, problems, context } = await h.page({ width: 1440, height: 900, api, stored: ADVANCED });
    await openAudio(page, h.url);
    const sheet = (/** @type {string} */ heading) => page.locator('cd-sheet.au-sheet[open]', { hasText: heading });
    await page.locator('cd-button[data-role="au-profiles"]').click();
    await until(page, () => location.hash === '#/audio/profiles');
    await sheet('Game profiles').locator('.audio-profiles-panel #set-game-profiles').waitFor({ timeout: 8000 });
    assert.equal(await page.title(), 'Game profiles – Audio – Candela');
    assert.equal(await page.locator('.au-facts').count(), 1, 'the overview under it');
    assert.deepEqual(await unnamedControls(page), []);
    await page.keyboard.press('Escape');
    await until(page, () => location.hash === '#/audio' && !document.querySelector('cd-sheet.au-sheet[open], cd-sheet.au-sheet dialog[open]'));
    // The page sets its title in its next update, a moment after the address changed.
    await until(page, () => document.title === 'Audio – Candela');
    assert.equal(await page.title(), 'Audio – Candela');

    await page.locator('cd-button[data-role="au-lighting"]').click();
    await until(page, () => location.hash === '#/audio/lighting');
    await page.waitForSelector(READY.lighting);
    assert.equal(await page.title(), 'Lighting and screens – Audio – Candela');
    for (const id of ['sound', 'sound-auto-gain', 'sound-layer-inputs', 'sound-now-playing', 'sound-listening', 'sound-playing', 'sound-sources', 'sound-inputs', 'sound-app']) {
      assert.equal(await page.locator(`.audio-lighting #setting-${id}`).count(), 1, id);
    }
    assert.match(await text(page.locator('#setting-sound-app')), /Spotify/);
    assert.deepEqual(await unnamedControls(page), []);
    // Closed by its button: the overview.
    await sheet('Lighting and screens').getByRole('button', { name: 'Close' }).click();
    await until(page, () => location.hash === '#/audio' && !document.querySelector('cd-sheet.au-sheet[open], cd-sheet.au-sheet dialog[open]'));

    // By their addresses: a row of Lighting and screens marked; Game profiles.
    await openAudio(page, h.url, '#/audio/lighting/sound-app', 'lighting');
    await page.waitForSelector('.audio-lighting #setting-sound-app[highlight]', { timeout: 4000 });
    await openAudio(page, h.url, '#/audio/profiles');
    await sheet('Game profiles').locator('#set-game-profiles').waitFor({ timeout: 8000 });
    // Back from a panel opened from the overview: the overview.
    await openAudio(page, h.url);
    await page.locator('cd-button[data-role="au-lighting"]').click();
    await page.waitForSelector(READY.lighting);
    await page.goBack();
    await until(page, () => location.hash === '#/audio' && !document.querySelector('cd-sheet.au-sheet[open], cd-sheet.au-sheet dialog[open]'));
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('a device’s settings say whether the lights listen to it, and its switch adds it to what they listen to, as Lighting and screens shows', async () => {
    const { api, state } = service();
    const { page, problems, context, calls } = await h.page({ width: 1280, height: 900, api, stored: ADVANCED });
    await openAudio(page, h.url, '#/audio/devices/spk');
    const row = page.locator(`${panelOf('spk')} #setting-audio-listen`);
    await row.waitFor();
    const sw = row.locator('cd-switch[data-role="audio-listen"] input');
    assert.equal(await sw.isChecked(), false);
    assert.match(await text(row), /default output/i, 'heard as the default output');
    await sw.click();
    await until(page, () => document.querySelector('#setting-audio-listen')?.getAttribute('state') === 'saved');
    assert.deepEqual(changes(calls), ['PATCH /api/audio {"sources":[{"kind":"default_output"},{"kind":"output","id":"spk","name":"Speakers"}]}']);
    assert.deepEqual(state.audio.settings.sources.at(-1), { kind: 'output', id: 'spk', name: 'Speakers' });
    await page.locator('cd-button[data-role="au-lighting"]').click();
    await page.waitForSelector(READY.lighting);
    assert.equal(await page.locator('#setting-sound-sources li', { hasText: 'Speakers' }).locator('input').first().isChecked(), true);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('a switch and a source of the lighting are sent at once, and Undo puts them back', async () => {
    const { api, state } = service();
    const { page, problems, context, calls } = await h.page({ width: 1280, height: 900, api, stored: ADVANCED });
    await openAudio(page, h.url, '#/audio/lighting', 'lighting');
    const saved = (/** @type {string} */ id) => document.querySelector(`#setting-${id}`)?.getAttribute('state') === 'saved';
    await page.locator('cd-switch[data-role="sound-auto_gain"] input').click();
    await until(page, saved, 'sound-auto-gain');
    assert.equal(state.audio.settings.auto_gain, false);
    await undo(page);
    await until(page, () => /** @type {HTMLInputElement | null} */ (document.querySelector('cd-switch[data-role="sound-auto_gain"] input'))?.checked === true);
    await page.locator('#setting-sound-sources li', { hasText: 'Headset Earphone' }).locator('input').check();
    await until(page, saved, 'sound-sources');
    assert.deepEqual(changes(calls), [
      'PATCH /api/audio {"auto_gain":false}',
      'PATCH /api/audio {"auto_gain":true}',
      'PATCH /api/audio {"sources":[{"kind":"default_output"},{"kind":"output","id":"headset","name":"Headset Earphone"}]}',
    ]);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('every Audio entry the settings search knows leads to its place, a row of Lighting and screens marked; Settings › Sound’s addresses lead there, its effects’ and Wave Link’s rows to the default microphone’s settings; the old tabs’ addresses lead on', async () => {
    const { api } = service({ settings: { optional_modules: ['micfx'] } });
    const { page, problems, context } = await h.page({ width: 1600, height: 1000, api, stored: ADVANCED });
    const entries = SETTINGS.filter((s) => s.category === 'audio');
    assert.ok(entries.length >= 13);
    const kinds = { output: 'spk', input: 'wave3' };
    for (const s of entries) {
      const [, , where, part] = s.link.split('/');
      await openAudio(page, h.url, s.link, where === 'lighting' ? 'lighting' : 'overview');
      // A kind's address opens its default device's settings, and names it.
      const want = where === 'devices' && part ? `#/audio/devices/${kinds[/** @type {'output' | 'input'} */ (part)]}` : s.link;
      await until(page, (x) => location.hash === x, want);
      if (where === 'devices') await page.locator(`${panelOf(kinds[/** @type {'output' | 'input'} */ (part)])} .afx-window`).waitFor();
      if (where === 'lighting') await page.waitForSelector(`.audio-lighting #setting-${s.id}[highlight]`, { timeout: 4000 });
      if (where === 'profiles') await page.locator('cd-sheet.au-sheet[open] #set-game-profiles').waitFor({ timeout: 8000 });
    }
    for (const [from, to] of [
      ['#/settings/sound', '#/audio/lighting'],
      ['#/settings/sound/sound-sources', '#/audio/lighting/sound-sources'],
      ['#/settings/sound-now-playing', '#/audio/lighting/sound-now-playing'],
      ['#/settings/sound/micfx-preset', '#/audio/devices/wave3'],
      ['#/settings/sound/micfx', '#/audio/devices/wave3'],
      ['#/settings/micfx-eq', '#/audio/devices/wave3'],
      ['#/settings/sound/wavelink-rearm', '#/audio/devices/wave3'],
      ['#/audio/mixes', '#/audio'],
      ['#/audio/mixer', '#/audio'],
      ['#/audio/inputs', '#/audio/devices/wave3'],
      ['#/audio/outputs/headset', '#/audio/devices/headset'],
      ['#/modules/effects', '#/audio'],
    ]) {
      await openAudio(page, h.url, from, to.startsWith('#/audio/lighting') ? 'lighting' : 'overview');
      await until(page, (x) => location.hash === x, to);
      const row = to.startsWith('#/audio/lighting/') && to.split('/')[3];
      if (row) await page.waitForSelector(`#setting-${row}[highlight]`, { timeout: 4000 });
      if (to.startsWith('#/audio/devices/')) await page.locator(panelOf(to.split('/')[3])).waitFor();
    }
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('Settings’ search finds the Audio page’s parts and the effects under Audio, and a result opens its place', async () => {
    const { api } = service({ settings: { optional_modules: ['micfx'] } });
    const { page, problems, context } = await h.page({ width: 1600, height: 1000, api, stored: ADVANCED });
    await page.goto(`${h.url}/#/settings`);
    const search = page.getByRole('searchbox', { name: 'Search settings' });
    await search.fill('speakers');
    await page.waitForSelector('.settings-results');
    assert.deepEqual(await page.locator('.settings-result-cat').allInnerTexts(), ['Audio']);
    const results = () => page.locator('.settings-result').evaluateAll((a) => a.map((x) => [x.textContent, x.getAttribute('href')]));
    assert.deepEqual(await results(), [['Devices', '#/audio'], ['Output effects', '#/audio/devices/output'], ['Listen to playback', '#/audio/lighting/sound-sources']]);
    await page.locator('.settings-result', { hasText: 'Listen to playback' }).click();
    await until(page, () => location.hash === '#/audio/lighting/sound-sources');
    await page.waitForSelector('#setting-sound-sources[highlight]', { timeout: 4000 });
    // The effects' own words find them alone: an output's and a microphone's, each opening its default device's settings.
    await page.goto(`${h.url}/#/settings`);
    await page.getByRole('searchbox', { name: 'Search settings' }).fill('equaliser');
    await page.waitForSelector('.settings-results');
    assert.deepEqual(await results(), [['Output effects', '#/audio/devices/output'], ['Microphone effects', '#/audio/devices/input']]);
    await page.locator('.settings-result', { hasText: 'Microphone effects' }).click();
    await page.locator(`${panelOf('wave3')} .afx-window`).waitFor({ timeout: 8000 });
    await until(page, () => location.hash === '#/audio/devices/wave3');
    // The old Mixer's name finds the programs.
    await page.goto(`${h.url}/#/settings`);
    await page.getByRole('searchbox', { name: 'Search settings' }).fill('mixer');
    await page.waitForSelector('.settings-results');
    assert.deepEqual((await results())[0], ['Programs and stream', '#/audio']);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('on a wide window the header’s buttons and the module’s line end where the page does', async () => {
    const { api } = service();
    const { page, problems, context } = await h.page({ width: 2560, height: 1440, api, stored: ADVANCED });
    await openAudio(page, h.url);
    await page.locator('div[data-role="afx-module"]').waitFor();
    const right = (/** @type {string} */ sel) => page.locator(sel).first().evaluate((el) => Math.round(el.getBoundingClientRect().right));
    const end = await right('.au-page');
    assert.ok(end < 2000, `the page ends at ${end}`);
    assert.deepEqual([await right('.au-header-actions'), await right('div[data-role="afx-module"]')], [end, end]);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('without the effects module: the devices show without effects’ words, the page’s one line says what the module brings, no Stream section; where the effects can’t run the words say so', async () => {
    const { api, state } = service();
    const { page, problems, context, calls } = await h.page({ width: 1280, height: 900, api, stored: ADVANCED });
    await openAudio(page, h.url);
    await page.locator('div[data-role="afx-module"]').waitFor();
    assert.equal(await text(page.locator('div[data-role="afx-module"]')), 'Effects and the stream mix need the Audio effects module. ? Turn on');
    assert.match(await page.locator('div[data-role="afx-module"] cd-help').evaluate((x) => /** @type {any} */ (x).text), /Nothing of it runs until it is on/);
    await until(page, () => !document.querySelector('[data-role="au-stream"]'));
    assert.deepEqual(await sections(page), ['au-heard+au-voice', 'Programs', 'Other devices']);
    assert.equal(await page.locator('[data-role="afx-state"]').count(), 0);
    assert.equal(await page.locator('[data-role="au-in-stream"]').count(), 0, 'no stream mix to be in');
    // A device's settings: the effects say what the module brings, not a second line about it.
    await page.locator('[data-role="au-heard"] [data-role="au-open"]').click();
    await page.locator(panelOf('spk')).waitFor();
    assert.equal(await page.locator('[data-role="afx-status"]').count(), 0, 'said once, not again over the effects');
    assert.equal(await page.locator('div[data-role="afx-module"]').count(), 1);
    assert.deepEqual(changes(calls), [], 'nothing sent');

    // On where the effects can't run (Linux): the words say so.
    state.settings.optional_modules = ['micfx'];
    state.micfx.host = { available: false, why: 'Not available on Linux yet', busy: false, outputs: false, outputs_why: 'Not available on Linux yet', demo: false, status: null };
    for (const d of [...state.micfx.outputs, ...state.micfx.microphones]) d.plugin = null;
    await page.reload();
    await page.waitForSelector(READY.overview, { timeout: 8000 });
    await until(page, () => document.querySelectorAll('.au-page [data-role="afx-state"]').length === 4);
    assert.deepEqual(await page.locator('.au-page [data-role="afx-state"]').evaluateAll((s) => [...new Set(s.map((x) => `${x.getAttribute('data-state')}: ${x.textContent}`))]),
      ['unavailable: Effects not available here']);
    assert.equal(await text(page.locator(`${panelOf('spk')} [data-role="afx-status"]`)), 'Not available on Linux yet.');
    assert.equal(await page.locator('div[data-role="afx-module"]').count(), 0, 'on: no line about the module');
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('Wave Link’s card in the Wave microphone’s settings where it runs: the effects as a grid or a list, switched here, re-armed, and the line to its module without it', async () => {
    const { api, state } = service();
    const MIC = { device: 'dev-1', input: 'in-1' };
    Object.assign(state.wavelink, {
      supported: true, installed: true, state: 'connected', version: '3.2.5.3731', seen: true,
      channels: [{ id: 'ch-1', name: 'Music', rearm: true, effects: [
        { channel: 'ch-1', effect: 'eq', name: 'EQ', on: true, wanted: true, supported: true },
        { channel: 'ch-1', effect: 'comp', name: 'Compressor', on: false, wanted: true, supported: true },
      ] }],
      inputs: [{ ...MIC, id: 'in-1', device_name: 'Wave:3', name: 'Wave:3', wave: true, rearm: true, effects: [
        { ...MIC, effect: 'nr', name: 'Noise removal', on: true, wanted: true, supported: true },
        { ...MIC, effect: 'eq', name: 'EQ', on: false, wanted: false, supported: true },
      ] }],
    });
    const { page, problems, context, calls } = await h.page({ width: 1600, height: 1000, api, stored: ADVANCED });
    await openAudio(page, h.url, '#/audio/devices/wave3');
    const card = page.locator(`${panelOf('wave3')} #set-wavelink`);
    await card.locator('.wl-grid').waitFor();
    assert.match(await card.locator('#setting-wavelink-status').innerText(), /Connected to Wave Link 3\.2\.5\.3731\./);
    // Beside the effects (without the effects module, no test recording nor who hears it): Wave Link's card, then the lights.
    assert.deepEqual(await page.locator(`${panelOf('wave3')} .au-panel-side > *`).evaluateAll((c) => c.map((x) => x.id).filter(Boolean)),
      ['set-wavelink', 'set-audio-listen']);
    // The grid: the effects as rows (EQ shared by name), the input and then the channel as columns.
    const grid = await card.locator('.wl-grid tbody:last-child tr').evaluateAll((rows) => rows.map((tr) => [
      tr.querySelector('th')?.textContent, ...[...tr.querySelectorAll('td')].map((td) => (td.querySelector('input') ? (/** @type {HTMLInputElement} */ (td.querySelector('input')).checked ? 'on' : 'off') : '-')),
    ]));
    assert.deepEqual(grid, [['Noise removal', 'on', '-'], ['EQ', 'off', 'on'], ['Compressor', '-', 'off']]);
    // Off in Wave Link though Candela keeps it on: a numbered note under the grid, with its button.
    assert.match(await card.locator('.wl-notes').innerText(), /Compressor, Music: Off in Wave Link; a re-arm switches it on\./);
    assert.deepEqual(await unnamedControls(page), []);

    // An effect switched here, an input left out of re-arms, all of a channel's effects on, and a re-arm.
    // Each waits for the one before: a switch waits while another change runs.
    const settled = (/** @type {[string, boolean]} */ [sel, want]) => /** @type {HTMLInputElement | null} */ (document.querySelector(sel))?.checked === want
      && !document.querySelector('#set-wavelink [aria-busy="true"]');
    const NR = '[data-role="wavelink-input/dev-1/in-1/nr"]', REARM_IN = '[data-role="wavelink-rearm-input/dev-1/in-1"]', ALL_CH = '[data-role="wavelink-all-channel/ch-1"]';
    await card.locator(NR).click();
    await until(page, settled, [NR, false]);
    await card.locator(REARM_IN).click();
    await until(page, settled, [REARM_IN, false]);
    await card.locator(ALL_CH).click();
    await until(page, settled, [ALL_CH, true]);
    assert.equal(await card.locator('.wl-notes').count(), 0, 'the compressor is on now: no note');
    await card.locator('cd-button[data-role="wavelink-rearm"]').click();
    await until(page, () => !!document.querySelector('#setting-wavelink-rearm')?.textContent?.includes('Re-armed 2 effects.'));
    await card.locator('cd-switch[data-role="wavelink-auto"] input').click();
    await until(page, () => document.querySelector('#setting-wavelink-auto')?.getAttribute('state') === 'saved');
    assert.deepEqual(changes(calls), [
      'PUT /api/wavelink/effect {"device":"dev-1","input":"in-1","effect":"nr","on":false}',
      'PATCH /api/wavelink {"excluded":[{"device":"dev-1","input":"in-1"}]}',
      'PUT /api/wavelink/effect {"channel":"ch-1","effect":"comp","on":true}',
      'POST /api/wavelink/rearm {}',
      'PATCH /api/wavelink {"auto_rearm":false}',
    ]);
    assert.equal(state.wavelink.auto_rearm, false);

    // Narrow, the effects are a list of each input and channel.
    await page.setViewportSize({ width: 390, height: 900 });
    await card.locator('.wl-groups').waitFor();
    assert.deepEqual(await card.locator('.wl-group h3').allInnerTexts(), ['Wave:3', 'Music']);
    assert.equal(await card.locator('.wl-grid').count(), 0);

    // Only in a microphone's settings.
    await page.setViewportSize({ width: 1600, height: 1000 });
    await openAudio(page, h.url, '#/audio/devices/spk');
    await page.locator(panelOf('spk')).waitFor();
    assert.equal(await page.locator('#set-wavelink').count(), 0, 'not in an output’s');
    // The other microphone isn't a Wave one: no card.
    await openAudio(page, h.url, '#/audio/devices/mic');
    await page.locator(panelOf('mic')).waitFor();
    assert.equal(await page.locator('#set-wavelink').count(), 0, 'not in another microphone’s');
    // Without the module: one line to it, nothing of the card.
    state.wavelink.installed = false;
    await openAudio(page, h.url, '#/audio/devices/wave3');
    await until(page, () => !!document.querySelector('#set-wavelink a[href="#/modules/wavelink"]'));
    assert.equal(await card.locator('cd-setting-row').count(), 0);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('on a phone: the overview, a device’s settings open in place and the lighting’s sources fit the width, nothing sticking out; a row’s parts on lines of their own', async () => {
    const { api } = service({ settings: { optional_modules: ['micfx'] } });
    const { page, problems, context } = await h.page({ width: 390, height: 844, api, touch: true, stored: ADVANCED });
    const wide = () => page.evaluate(() => {
      const w = document.documentElement.clientWidth;
      return [...document.querySelectorAll('.au-fact, .au-row, .au-row > *, .au-head, .au-panel, .afx-window, .cm-bar, .audio-module-line, .audio-source, .au-header-actions')]
        .filter((el) => { const r = el.getBoundingClientRect(); return r.width > 0 && (r.left < -0.5 || r.right > w + 0.5); })
        .map((el) => `${el.className || el.tagName}: ${Math.round(el.getBoundingClientRect().left)}–${Math.round(el.getBoundingClientRect().right)}`);
    });
    for (const [hash, ready] of /** @type {const} */ ([['#/audio', 'overview'], ['#/audio/devices/wave3', 'overview'], ['#/audio/devices/headset', 'overview'], ['#/audio/lighting', 'lighting']])) {
      await openAudio(page, h.url, hash, ready);
      if (hash.startsWith('#/audio/devices/')) await page.locator(`${panelOf(hash.split('/')[3])} .afx-window`).waitFor();
      await page.locator('[data-role="au-programs"] li.au-row').first().waitFor();
      assert.deepEqual(await wide(), [], hash);
      assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= document.documentElement.clientWidth), true, hash);
    }
    // The facts one above the other; a program's name, then its level, then Me under it.
    await openAudio(page, h.url);
    await page.locator('[data-role="au-programs"] li.au-row[data-program]').first().waitFor();
    const [heard, voice] = await page.locator('.au-fact').evaluateAll((f) => f.map((x) => x.getBoundingClientRect().top));
    assert.ok(voice > heard, 'the voice under the output');
    const parts = await page.locator('[data-role="au-programs"] li.au-row[data-program]').first().evaluate((r) => ['.au-name', '.au-level', '.au-me'].map((s) => Math.round(/** @type {Element} */ (r.querySelector(s)).getBoundingClientRect().top)));
    assert.ok(parts[0] < parts[1] && parts[1] < parts[2], `on lines of their own: ${parts}`);
    assert.deepEqual(problems, []);
    await context.close();
  });
});
