// The Audio page's stream mix (pages/audio/mixes.js) in a browser, in the
// overview's rows: without the Audio effects module the page's one line offers
// it and there is no Stream section (nor Add channel); with it, the Stream row
// says where the stream mix goes or why not, the microphone it goes out of
// (Your voice says it is in the stream mix), channels added from the window
// (a program that records the microphone and the microphone itself can't be)
// as rows of Programs, their Me and Stream faders and mutes sent once let go,
// the meters moving, Remove, what another computer sees (nothing to change),
// where the stream mix goes out of (a hint to the Virtual cable module without
// one, the microphone or VB-CABLE once it is found), and the rows at a phone's
// width. The pretend service is settings-service.js's.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { skipReason, start, unnamedControls, until } from './harness.js';
import { changes, service } from './settings-service.js';

const skip = await skipReason();
const BOOT = '/test/browser/audio-boot.js';

/** Opens the overview and waits for the Stream row. @param {import('playwright-core').Page} page @param {string} base */
async function openMixes(page, base) {
  await page.goto(`${base}/#/audio`);
  await page.waitForSelector('[data-role="au-stream"] #set-mixes', { timeout: 8000 });
}

/** A part's words, its spaces as one. @param {import('playwright-core').Locator} l */
const text = async (l) => (await l.innerText()).replace(/\s+/g, ' ').trim();

/** The channels as Programs lists them: name, what it is, the state's chip. @param {import('playwright-core').Page} page */
const channels = (page) => page.locator('.mx-channel').evaluateAll((li) => li.map((x) => [
  x.querySelector('.au-title')?.textContent, x.querySelector('.mx-why')?.textContent, x.querySelector('[data-role="mx-chip"]')?.textContent ?? null,
]));

/** The rows of Programs, in order: a channel's id or a program's file. @param {import('playwright-core').Page} page */
const rows = (page) => page.locator('[data-role="au-programs"] .au-list > li').evaluateAll((li) => li.map((x) => /** @type {HTMLElement} */ (x).dataset.channel ?? /** @type {HTMLElement} */ (x).dataset.program));

/** A fader's number field (0…100 %). @param {import('playwright-core').Page} page @param {string} role */
const field = (page, role) => page.locator(`cd-slider[data-role="${role}"] input[type="number"]`);

/** Waits until `fn` (in the test, not the page) is true. @param {() => boolean} fn */
async function settled(fn, timeout = 4000) {
  const end = Date.now() + timeout;
  while (!fn()) {
    if (Date.now() > end) throw new Error('timed out waiting for the pretend service');
    await new Promise((ok) => { setTimeout(ok, 20); });
  }
}

/** Puts Candela's audio plugin on the Wave:3, as its settings would. @param {Record<string, any>} state */
const pluginOn = (state) => {
  state.micfx.microphones[0].plugin = { ...state.micfx.microphones[0].plugin, state: 'running', added: true, slot: 'endpoint', processing: true };
};

/** The boxes of a row's parts. @param {import('playwright-core').Page} page @param {string} sel */
const box = (page, sel) => page.locator(sel).first().evaluate((x) => x.getBoundingClientRect().toJSON());

describe('Audio › stream mix', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: BOOT }); });
  after(() => h?.close());

  test('without the Audio effects module the page’s one line offers the module, and there is no Stream section nor Add channel; Turn on puts it in, and the Stream row says the plugin isn’t on the microphone yet', async () => {
    const { api, state } = service();
    const { page, problems, context, calls } = await h.page({ width: 1280, height: 900, api });
    await page.goto(`${h.url}/#/audio`);
    await page.locator('[data-role="afx-module"]').waitFor({ timeout: 8000 });
    await page.locator('li[data-program="spotify.exe"]').waitFor();
    await settled(() => calls.some((c) => c.path === '/api/mixes'));
    assert.equal(await page.title(), 'Audio – Candela');
    // The module's line is the page's, once: one slim banner with "?"; nothing of the stream mix yet.
    assert.equal(await page.locator('[data-role="afx-module"]').count(), 1);
    assert.equal(await text(page.locator('[data-role="afx-module"]')), 'Effects and the stream mix need the Audio effects module. ? Turn on');
    assert.match(await page.locator('[data-role="afx-module"] cd-help').evaluate((x) => /** @type {any} */ (x).text), /Until then the page has ChatMix and the programs only you hear/);
    assert.equal(await page.locator('[data-role="au-stream"], #setting-mix-microphone, [data-role="mx-add"], [data-role^="ap-add-"]').count(), 0, 'nothing of the stream mix');
    assert.deepEqual(calls.filter((c) => c.path === '/api/mixes/levels'), [], 'its levels aren’t asked for');
    assert.equal(await page.locator('[data-role="au-voice"] [data-role="au-in-stream"]').count(), 0, 'Your voice says nothing of a stream mix');
    // The programs only you hear stay, Me only.
    assert.equal(await text(page.locator('li[data-program="spotify.exe"] .au-none[data-fader="stream"]')), 'Only you hear it');
    assert.deepEqual(await unnamedControls(page), []);

    await page.locator('cd-button[data-role="afx-module-on"] button').click();
    await page.locator('#setting-mix-microphone').waitFor();
    assert.deepEqual(state.settings.optional_modules, ['micfx']);
    assert.equal(await text(page.locator('[data-role="mx-status"]')),
      'Candela\'s audio plugin isn\'t on Microphone (Wave:3): add it on Microphone (Wave:3)\'s page (Audio › Devices), then the stream mix is added to it.');
    // Add channel in the Programs head, Add to stream on each program playing.
    await page.locator('[data-role="au-programs"] .au-head cd-button[data-role="mx-add"]').waitFor();
    await page.locator('cd-button[data-role="ap-add-spotify.exe"]').waitFor();
    assert.equal(await text(page.locator('[data-role="au-voice"] [data-role="au-in-stream"]')), 'In the stream mix');
    assert.deepEqual(changes(calls), ['PUT /api/modules/micfx {"installed":true}']);
    assert.deepEqual(await unnamedControls(page), []);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('channels: added from the window (not Discord, which records the microphone, nor the microphone) as rows of Programs, their Me and Stream faders and mutes sent once let go, the meters, Remove, the microphone chosen', async () => {
    const { api, state } = service({ settings: { optional_modules: ['micfx'] } });
    pluginOn(state);
    const { page, problems, context, calls } = await h.page({ width: 1600, height: 1000, api });
    await openMixes(page, h.url);
    await page.locator('li[data-program="aces.exe"]').waitFor();
    // A state that only echoes the controls is no line on the row: it is the row's tooltip; a problem is a line.
    assert.equal(await page.locator('[data-role="mx-status"]').count(), 0);
    assert.equal(await page.locator('[data-role="mx-state"]').getAttribute('title'), 'Add a channel: its sound goes into the stream mix of Microphone (Wave:3).');
    const mic = page.locator('cd-select[data-role="mx-microphone"] select');
    assert.equal(await mic.inputValue(), 'wave3');
    assert.deepEqual(await mic.locator('option').allInnerTexts(), ['None', 'Microphone (Wave:3)', 'Microphone']);
    // Where it goes: Me is what you hear on (the first fact), Stream goes out of Your voice.
    assert.equal(await text(page.locator('#setting-mix-microphone .au-key')), 'Goes out of');
    assert.equal(await text(page.locator('[data-role="au-heard"] .au-fact-name')), 'Speakers');
    assert.equal(await text(page.locator('[data-role="au-voice"] .au-fact-name')), 'Microphone (Wave:3)');
    assert.equal(await text(page.locator('[data-role="au-voice"] [data-role="au-in-stream"]')), 'In the stream mix');
    assert.equal(await page.locator('.mx-channel').count(), 0, 'no channels yet');

    // The window: the programs playing first, then the others; the outputs; the inputs. Each says why it can't be added when it can't.
    const dialog = page.getByRole('dialog', { name: 'Add a channel' });
    const add = async (/** @type {string} */ kind, /** @type {string} */ id, /** @type {string} */ channel) => {
      await page.locator('cd-button[data-role="mx-add"] button').click();
      await dialog.locator(`cd-button[data-role="mx-add-${kind}-${id}"] button`).click();
      await page.locator(`.mx-channel[data-channel="${channel}"]`).waitFor();
      await dialog.waitFor({ state: 'hidden' });
    };
    await page.locator('cd-button[data-role="mx-add"] button').click();
    await dialog.locator('li[data-add="app:aces.exe"]').waitFor();
    assert.deepEqual(await dialog.locator('li[data-add]').evaluateAll((li) => li.map((x) => [
      /** @type {HTMLElement} */ (x).dataset.add, x.querySelector('small')?.textContent, x.querySelector('button')?.disabled,
    ])), [
      ['app:discord.exe', 'Records Microphone (Wave:3): it would hear itself back', true],
      ['app:spotify.exe', 'spotify.exe · Playing', false],
      ['app:aces.exe', 'aces.exe · Playing', false],
      ['app:firefox.exe', 'firefox.exe', false],
      ['output:spk', 'Default', false],
      ['output:headset', '', false],
      ['input:wave3', 'The microphone the stream mix goes out of', true],
      ['input:mic', '', false],
    ]);
    assert.deepEqual(await unnamedControls(page), []);
    await dialog.locator('cd-button[data-role="mx-add-app-aces.exe"] button').click();
    await page.locator('.mx-channel[data-channel="war-thunder"]').waitFor();
    await dialog.waitFor({ state: 'hidden' });
    await add('output', 'spk', 'speakers');
    await add('input', 'mic', 'microphone');
    // In the mix: no state's chip; War Thunder's tag shows.
    assert.deepEqual(await channels(page), [
      ['War Thunder', 'Program · aces.exe', null],
      ['Speakers', 'Output', null],
      ['Microphone', 'Input', null],
    ]);
    assert.equal(await text(page.locator('[data-channel="war-thunder"] [data-role="mx-tag"]')), 'Game');
    assert.equal(await page.locator('[data-role="mx-state"]').getAttribute('title'), 'Stream mix is added to Microphone (Wave:3).');
    // The channels first, then the programs only you hear (War Thunder is a channel now, not listed again).
    assert.deepEqual(await rows(page), ['war-thunder', 'speakers', 'microphone', 'spotify.exe', 'discord.exe', 'firefox.exe', 'obs64.exe']);
    // Each row's Me and Stream side by side, in the columns every row shares and the column names stand over.
    const [me, stream] = await page.locator('[data-channel="war-thunder"] .au-fader').evaluateAll((f) => f.map((x) => x.getBoundingClientRect().toJSON()));
    assert.ok(stream.left >= me.right - 0.5 && Math.abs(stream.top - me.top) < 2, 'Me and Stream side by side');
    const lefts = await page.locator('[data-role="au-programs"] :is(.au-list > li, .au-cols) > .au-me').evaluateAll((d) => d.map((x) => Math.round(x.getBoundingClientRect().left)));
    assert.equal(new Set(lefts).size, 1, `Me in one column: ${lefts}`);
    // A program's monitor level is its Windows level as it was; an output and an input have none (said in its place and as its title).
    assert.equal(await field(page, 'mx-monitor-war-thunder').inputValue(), '80');
    assert.equal(await field(page, 'mx-stream-war-thunder').inputValue(), '100');
    assert.equal(await page.locator('[data-channel="speakers"] .au-none[data-fader="monitor"]').getAttribute('title'), 'Heard as the output plays it');
    assert.equal(await page.locator('[data-channel="microphone"] .au-none[data-fader="monitor"]').getAttribute('title'), 'Not played back');
    // The numbers always show, lying down.
    assert.equal(await field(page, 'mx-stream-war-thunder').isVisible(), true);
    assert.equal(await page.locator('cd-slider[data-role="mx-stream-war-thunder"]').getAttribute('vertical'), null);
    // Me and Stream each in their own colour.
    const fills = await page.locator('[data-channel="war-thunder"] .au-fader').evaluateAll((f) => f.map((x) => getComputedStyle(x).getPropertyValue('--track-fill').trim()));
    assert.equal(fills.length, 2);
    assert.notEqual(fills[0], fills[1]);
    assert.equal(await page.locator('cd-slider[data-role="mx-monitor-war-thunder"]').getAttribute('label'), 'War Thunder: how loud you hear it');

    // A fader counts once it is let go (here: typed, then Enter); a mute at once.
    await field(page, 'mx-stream-war-thunder').fill('40');
    await field(page, 'mx-stream-war-thunder').press('Enter');
    await settled(() => state.mixes.channels[0].stream.level === 0.4);
    await page.locator('cd-button[data-role="mx-monitor-mute-war-thunder"] button').click();
    await until(page, () => document.querySelector('cd-button[data-role="mx-monitor-mute-war-thunder"] button')?.getAttribute('aria-pressed') === 'true');
    await until(page, () => !!document.querySelector('[data-channel="war-thunder"] .au-fader.muted[data-fader="monitor"]'));
    assert.deepEqual(state.mixes.channels[0].stream, { level: 0.4, muted: false });
    assert.deepEqual(state.mixes.channels[0].monitor, { level: 0.8, muted: true });

    // The meters follow the levels: each channel's and the mix's, lying down.
    state.mixes.levels = { channels: { 'war-thunder': 0.5, speakers: 0.25 }, mix: 0.7 };
    await until(page, () => document.querySelector('[data-mix-level="channel:war-thunder"]')?.getAttribute('aria-valuenow') === '50'
      && document.querySelector('[data-mix-level="mix"]')?.getAttribute('aria-valuenow') === '70');
    assert.equal(await page.locator('[data-mix-level="channel:speakers"]').getAttribute('aria-valuenow'), '25');
    assert.equal(await page.locator('[data-mix-level="channel:microphone"]').getAttribute('aria-valuenow'), '0');
    assert.match(await page.locator('[data-mix-level="mix"] > span').evaluate((x) => /** @type {HTMLElement} */ (x).style.transform), /^scaleX\(/);
    // What you hear on: its level on its fact.
    await until(page, () => document.querySelector('[data-role="au-heard"] [data-level="output:spk"]')?.getAttribute('aria-valuenow') === '50');

    // Remove, in the row's ⋯ menu: the channel goes.
    await page.locator('cd-button[data-role="mx-menu-speakers"] button').click();
    await page.getByRole('menuitem', { name: 'Remove' }).click();
    await until(page, () => !document.querySelector('[data-channel="speakers"]'));
    assert.deepEqual((await channels(page)).map((c) => c[0]), ['War Thunder', 'Microphone']);

    // The microphone: none (Your voice is no longer in it), then the Wave:3 again.
    await mic.selectOption('');
    await until(page, () => document.querySelector('[data-role="mx-state"]')?.getAttribute('title')?.includes('Choose the microphone the stream mix goes out of.') === true);
    assert.equal(await text(page.locator('[data-role="au-voice"] [data-role="au-in-stream"]')), 'Not in the stream mix');
    await mic.selectOption('wave3');
    await until(page, () => document.querySelector('[data-role="mx-state"]')?.getAttribute('title')?.includes('Stream mix is added to Microphone (Wave:3).') === true);
    assert.deepEqual(changes(calls), [
      'POST /api/mixes/channels {"source":{"kind":"app","exe":"aces.exe"}}',
      'POST /api/mixes/channels {"source":{"kind":"output","id":"spk"}}',
      'POST /api/mixes/channels {"source":{"kind":"input","id":"mic"}}',
      'PATCH /api/mixes/channels/war-thunder {"stream":{"level":0.4}}',
      'PATCH /api/mixes/channels/war-thunder {"monitor":{"muted":true}}',
      'DELETE /api/mixes/channels/speakers null',
      'PATCH /api/mixes {"microphone":""}',
      'PATCH /api/mixes {"microphone":"wave3"}',
    ]);
    assert.deepEqual(await unnamedControls(page), []);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('a program only you hear goes into the stream mix from its row: Add to stream makes it a channel, with Me and Stream', async () => {
    const { api, state } = service({ settings: { optional_modules: ['micfx'] } });
    pluginOn(state);
    const { page, problems, context, calls } = await h.page({ width: 1440, height: 900, api });
    await openMixes(page, h.url);
    const add = page.locator('cd-button[data-role="ap-add-spotify.exe"]');
    await add.waitFor();
    assert.equal(await add.getAttribute('title'), 'Only you hear it: not in the stream mix.');
    await add.locator('button').click();
    const row = page.locator('.mx-channel[data-channel="spotify"]');
    await row.waitFor();
    assert.equal(await page.locator('li[data-program="spotify.exe"]').count(), 0, 'listed once, as a channel');
    assert.deepEqual(await row.locator('.au-fader').evaluateAll((f) => f.map((x) => /** @type {HTMLElement} */ (x).dataset.fader)), ['monitor', 'stream']);
    assert.equal(await text(row.locator('[data-role="mx-tag"]')), 'Music');
    assert.deepEqual(changes(calls), ['POST /api/mixes/channels {"source":{"kind":"app","exe":"spotify.exe"}}']);
    assert.deepEqual(await unnamedControls(page), []);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('where it goes: without a cable a hint to the Virtual cable module; with VB-CABLE found the stream mix goes into it and back out of the microphone', async () => {
    const { api, state } = service({ settings: { optional_modules: ['micfx'] } });
    pluginOn(state);
    const { page, problems, context, calls } = await h.page({ width: 1280, height: 900, api });
    await openMixes(page, h.url);
    await page.locator('[data-role="mx-state"]').waitFor();
    // No cable: no choice, a line to the module.
    assert.equal(await page.locator('cd-select[data-role="mx-output"]').count(), 0);
    assert.equal(await page.locator('[data-role="mx-cable-hint"] a').getAttribute('href'), '#/modules/virtual_cable');
    // VB-CABLE installed (found at the next look).
    state.mixes.cables = [{
      id: 'cable-in', name: 'VB-CABLE', family: 'vb_cable',
      playback: { id: 'cable-in', name: 'CABLE Input (VB-Audio Virtual Cable)' },
      recording: { id: 'cable-out', name: 'CABLE Output (VB-Audio Virtual Cable)' },
    }];
    await page.reload();
    await page.waitForSelector('cd-select[data-role="mx-output"] select', { timeout: 8000 });
    const out = page.locator('cd-select[data-role="mx-output"] select');
    assert.equal(await out.inputValue(), 'microphone');
    assert.deepEqual(await out.locator('option').allInnerTexts(), ['The microphone (Candela’s audio plugin adds it)', 'VB-CABLE (virtual cable)']);
    assert.equal(await text(page.locator('#setting-mix-output .au-key')), 'Through');
    assert.equal(await page.locator('[data-role="mx-cable-hint"]').count(), 0);
    await out.selectOption('cable:cable-in');
    await until(page, () => document.querySelector('[data-role="mx-state"]')?.getAttribute('title')?.includes('Stream mix plays into VB-CABLE: programs record it from CABLE Output (VB-Audio Virtual Cable).') === true);
    // Into a cable: the microphone chosen is the voice that goes in; "?" says where to pick it up.
    assert.equal(await text(page.locator('#setting-mix-microphone .au-key')), 'Your voice');
    assert.match((await page.locator('#set-mixes cd-help').evaluate((x) => /** @type {any} */ (x).text)).join(' '), /played into VB-CABLE: choose CABLE Output \(VB-Audio Virtual Cable\) as the microphone/);
    // Back out of the microphone.
    await out.selectOption('microphone');
    await until(page, () => document.querySelector('[data-role="mx-state"]')?.getAttribute('title')?.includes('Add a channel') === true);
    assert.deepEqual(changes(calls), [
      'PATCH /api/mixes {"output":"cable","cable":"cable-in"}',
      'PATCH /api/mixes {"output":"microphone"}',
    ]);
    assert.deepEqual(await unnamedControls(page), []);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('from another computer the stream mix shows, a channel held back where its program records the microphone, and nothing can be changed; the demo says what it pretends', async () => {
    const { api, state } = service({ here: false, settings: { optional_modules: ['micfx'] } });
    pluginOn(state);
    state.mixes.backend = 'demo';
    state.mixes.channels = [
      { id: 'war-thunder', name: 'War Thunder', source: { kind: 'app', exe: 'aces.exe' }, stream: { level: 0.6, muted: false }, monitor: { level: 0.3, muted: false } },
      { id: 'discord', name: 'Discord', source: { kind: 'app', exe: 'discord.exe' }, stream: { level: 1, muted: true }, monitor: { level: 1, muted: false } },
    ];
    const { page, problems, context, calls } = await h.page({ width: 1280, height: 900, api });
    await openMixes(page, h.url);
    await page.locator('.mx-channel[data-channel="discord"]').waitFor();
    assert.equal(await page.locator('[data-role="mx-state"]').getAttribute('title'), 'Stream mix is added to Microphone (Wave:3).');
    assert.equal(await text(page.locator('#set-mixes .au-title')), 'Stream mix Demo');
    assert.equal(await page.locator('#set-mixes .au-title .audio-chip').getAttribute('title'), 'Demo: the programs, their sound and the plugin are only pretended here.');
    assert.deepEqual(await channels(page), [['War Thunder', 'Program · aces.exe', null], ['Discord', 'Discord records Microphone (Wave:3), so it stays out of the stream mix: everyone it sends your voice to would hear themselves back', 'Held back']]);
    // Muted shows greyed with its level kept.
    assert.equal(await page.locator('[data-channel="discord"] .au-fader.muted[data-fader="stream"]').count(), 1);
    assert.equal(await field(page, 'mx-stream-discord').inputValue(), '100');
    // The programs are this PC's: said, not asked for.
    assert.equal(await text(page.locator('[data-role="mx-empty"]')), 'The programs show on the PC Candela runs on.');
    // Every control off: the microphone, Add channel, the faders, the mutes, the ⋯ menus.
    assert.equal(await page.locator('cd-select[data-role="mx-microphone"] select').isDisabled(), true);
    assert.equal(await page.locator('cd-button[data-role="mx-add"] button').isDisabled(), true);
    assert.deepEqual(await page.locator('.mx-channel input, .mx-channel button').evaluateAll((els) => els.filter((e) => !(/** @type {HTMLInputElement} */ (e).disabled)).length), 0);
    assert.deepEqual(await unnamedControls(page), []);
    assert.deepEqual(changes(calls), []);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('at a phone’s width each row stands on lines of its own: the name with its ⋯, the level, then Me over Stream; nothing sticks out; Me and Stream side by side where there is room', async () => {
    const { api, state } = service({ settings: { optional_modules: ['micfx'] } });
    pluginOn(state);
    state.mixes.channels = [
      { id: 'war-thunder', name: 'War Thunder', source: { kind: 'app', exe: 'aces.exe' }, stream: { level: 0.6, muted: false }, monitor: { level: 0.3, muted: false } },
      { id: 'headset-earphone', name: 'Headset Earphone', source: { kind: 'output', id: 'headset' }, stream: { level: 1, muted: false }, monitor: { level: 1, muted: false } },
    ];
    const { page, problems, context } = await h.page({ width: 390, height: 844, api, touch: true });
    await openMixes(page, h.url);
    await page.locator('.mx-channel[data-channel="headset-earphone"]').waitFor();
    const wide = await page.evaluate(() => {
      const w = document.documentElement.clientWidth;
      return [...document.querySelectorAll('.au-row, .au-list, .au-head, .cm-bar, [data-role="mx-status"], cd-select[data-role="mx-microphone"]')]
        .filter((el) => { const r = el.getBoundingClientRect(); return r.width > 0 && (r.left < -0.5 || r.right > w + 0.5); })
        .map((el) => `${el.className || el.tagName}: ${Math.round(el.getBoundingClientRect().left)}–${Math.round(el.getBoundingClientRect().right)}`);
    });
    assert.deepEqual(wide, []);
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= document.documentElement.clientWidth), true);
    const wt = '[data-channel="war-thunder"]';
    const [name, end, level, me, stream] = await Promise.all(['.au-name', '.au-end', '.au-level', '.au-me', '.au-stream'].map((s) => box(page, `${wt} > ${s}`)));
    assert.ok(Math.abs(end.top + end.height / 2 - (name.top + name.height / 2)) < 8, 'the ⋯ beside the name');
    assert.ok(level.top >= name.bottom - 0.5, 'the level under the name');
    assert.ok(me.top >= level.bottom - 0.5 && stream.top >= me.bottom - 0.5, 'Me, then Stream under it');
    // The column names don't show; the window to add a channel fits.
    assert.equal(await page.locator('[data-role="au-programs"] .au-cols').isVisible(), false);
    await page.locator('cd-button[data-role="mx-add"] button').click();
    const dialog = page.getByRole('dialog', { name: 'Add a channel' });
    await dialog.locator('li[data-add="app:aces.exe"]').waitFor();
    assert.equal(await dialog.evaluate((d) => d.getBoundingClientRect().right <= document.documentElement.clientWidth + 0.5), true);
    await page.keyboard.press('Escape');
    await dialog.waitFor({ state: 'hidden' });

    // A little wider (a narrow window): Me and Stream side by side under the level.
    await page.setViewportSize({ width: 640, height: 844 });
    await until(page, () => {
      const r = (/** @type {string} */ s) => document.querySelector(`[data-channel="war-thunder"] > ${s}`)?.getBoundingClientRect();
      const m = r('.au-me'), s = r('.au-stream');
      return !!m && !!s && s.left >= m.right - 0.5 && Math.abs(s.top - m.top) < 2;
    });
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= document.documentElement.clientWidth), true);
    assert.deepEqual(problems, []);
    await context.close();
  });
});
