// A device's settings, open in place on the Audio page's overview, in a browser
// (pages/audio.js, pages/audio/effects.js): opened from its fact or row or by
// its address (`#/audio/devices/<id>`), which follows it, and the old
// addresses that lead there (the Outputs and Inputs tabs, the Modules page's
// Effects tab); its effects (the plugin's state and buttons, a preset, the
// chain of stages with the editor of the one chosen, values saved at once with
// Undo), the equaliser's editor with the pointer and the keys, the demo's
// pretended plugin; without the Audio effects module what it brings and its
// Install button; where the effects can't run; and a device's settings at a
// phone's width.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { skipReason, start, unnamedControls, until } from './harness.js';
import { changes, service } from './settings-service.js';
import { bandText, gainStep, newBand, roundGain, stepHz } from '../../js/lib/eq.js';

/** The whole chain of effects shown (Advanced), as this browser keeps it. */
const ADVANCED = { 'audio.effects-view': 'advanced' };

const skip = await skipReason();
const BOOT = '/test/browser/audio-boot.js';

/** The demo's status line, as the service says it (micfx_host/demo.rs). */
const DEMO = 'Demo: Candela’s audio plugin is only pretended here; nothing on this PC changes';

/**
 * Opens an address of the Audio page and waits until its devices show (and the
 * settings of the device it names, `id`, with its effects or what the module brings).
 * @param {import('playwright-core').Page} page @param {string} base @param {string} [hash] @param {string} [id]
 */
async function openDevices(page, base, hash = '#/audio', id = '') {
  await page.goto(`${base}/${hash}`);
  await page.waitForSelector('.au-facts .au-fact[data-device]', { timeout: 8000 });
  if (id) await page.locator(`.au-panel[data-device="${id}"] .afx-window`).waitFor({ timeout: 8000 });
}

/** A device's fact or row on the overview. @param {import('playwright-core').Page} page @param {string} id */
const deviceOf = (page, id) => page.locator(`[data-anchor][data-device="${id}"]`);

/** How the effects stand on a device, as its fact or row says: its state and its words. @param {import('playwright-core').Page} page @param {string} id */
const fxState = async (page, id) => {
  const l = deviceOf(page, id).locator('[data-role="afx-state"]');
  return [await l.getAttribute('data-state'), await text(l)];
};

/**
 * Opens a device's settings with its button and waits for them with its effects.
 * @param {import('playwright-core').Page} page @param {string} id
 */
async function choose(page, id) {
  await deviceOf(page, id).locator('[data-role="au-open"]').click();
  const pane = page.locator(`.au-panel[data-device="${id}"]`);
  await pane.locator('.afx-window').waitFor();
  return pane;
}

/**
 * Chooses a stage of the chain and waits for its editor.
 * @param {import('playwright-core').Locator} pane @param {string} key
 */
async function stage(pane, key) {
  await pane.locator(`.afx-stage[data-stage="${key}"]`).click();
  await pane.locator(`.afx-editor[data-stage="${key}"]`).waitFor();
}

/** The chain's stages: their key, name, what they say, and the one chosen. @param {import('playwright-core').Locator} pane */
const chain = (pane) => pane.locator('.afx-stage').evaluateAll((b) => b.map((x) => [
  /** @type {HTMLElement} */ (x).dataset.stage, x.querySelector('.afx-stage-name')?.textContent, x.querySelector('.afx-stage-value')?.textContent, x.getAttribute('aria-pressed'),
]));

/**
 * Clicks Undo in the newest toast (one whose Undo was used fades out for a
 * moment), or in the one that says `said` (a change's toast comes once it is saved).
 * @param {import('playwright-core').Page} page @param {string} [said]
 */
const undo = (page, said) => page.locator('cd-toast:not(.out)', said ? { hasText: said } : {}).getByRole('button', { name: 'Undo' }).click();

/** The bands of the last change sent for a device. @param {{ method: string, path: string, body: any }[]} calls */
const lastBands = (calls) => calls.filter((c) => c.method === 'PATCH' && c.path === '/api/micfx' && c.body?.settings?.eq?.bands).at(-1)?.body.settings.eq.bands;

/** How many changes of the bands were sent. @param {{ method: string, path: string, body: any }[]} calls */
const bandChanges = (calls) => calls.filter((c) => c.method === 'PATCH' && c.path === '/api/micfx' && c.body?.settings?.eq?.bands).length;

/**
 * Waits until `n` changes of the bands were sent in all (the keys' once they
 * rest, half a second after the last).
 * @param {{ method: string, path: string, body: any }[]} calls @param {number} n
 */
async function sentBands(calls, n) {
  for (let i = 0; i < 80 && bandChanges(calls) < n; i++) await new Promise((ok) => { setTimeout(ok, 25); });
  assert.equal(bandChanges(calls), n);
}

/** A part's lines, its spaces as one. @param {import('playwright-core').Locator} l */
const text = async (l) => (await l.innerText()).replace(/\s+/g, ' ');

/** A row's words with its "?" help first (the explanations wait behind it). @param {import('playwright-core').Locator} l */
const rowText = async (l) => `${await l.locator('cd-help').evaluateAll((h) => h.map((x) => [/** @type {any} */ (x).text].flat().join(' ')).join(' '))} ${await text(l)}`;

/** A Windows output's id, as the system lists it: braces and dots, encoded in an address. */
const MONITOR = '{0.0.0.00000000}.{6f3a2c51-08e2-4b7e-9d0c-3e1f5a7b9c2d}';

describe('Audio › a device’s page', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: BOOT }); });
  after(() => h?.close());

  test('the overview shows the output you hear on and your voice, the other devices in their groups, nothing open; a device opened with its button, the address naming it; a side panel or another page leaves it, and Back opens it again', async () => {
    const { api } = service({ settings: { optional_modules: ['micfx'] } });
    const { page, problems, context } = await h.page({ width: 1600, height: 1000, api, stored: ADVANCED });
    await openDevices(page, h.url);
    assert.deepEqual(await page.locator('.au-fact').evaluateAll((f) => f.map((x) => [x.getAttribute('data-role'), x.getAttribute('data-device')])), [['au-heard', 'spk'], ['au-voice', 'wave3']]);
    await page.locator('[data-role="au-others"] .au-dev').first().waitFor();
    assert.deepEqual(await page.locator('[data-role="au-others"] ul.au-list').evaluate((ul) => {
      /** @type {[string, string[]][]} */
      const out = [];
      for (const li of ul.children) {
        if (li.classList.contains('au-sub')) out.push([li.querySelector('h3')?.textContent ?? '', []]);
        else if (li.classList.contains('au-dev')) out.at(-1)?.[1].push(li.getAttribute('data-device') ?? '');
      }
      return out;
    }), [['Playback', ['headset']], ['Recording', ['mic']]]);
    // Without a device in the address nothing is open.
    assert.equal(await page.locator('.au-panel').count(), 0);
    assert.deepEqual(await page.locator('[data-role="au-open"]').evaluateAll((b) => b.map((x) => x.getAttribute('aria-expanded'))), ['false', 'false', 'false', 'false']);
    assert.equal(await page.evaluate(() => location.hash), '#/audio');
    assert.equal(await page.title(), 'Audio – Candela');
    assert.deepEqual(await unnamedControls(page), []);

    // A microphone opened: the address names it, its button says it is open.
    const pane = await choose(page, 'wave3');
    assert.equal(await page.evaluate(() => location.hash), '#/audio/devices/wave3');
    assert.equal(await pane.getAttribute('data-kind'), 'input');
    assert.equal(await pane.locator('.afx-window').getAttribute('data-kind'), 'input');
    assert.equal(await deviceOf(page, 'wave3').locator('[data-role="au-open"]').getAttribute('aria-expanded'), 'true');
    assert.equal(await pane.getAttribute('aria-label'), 'Settings of Microphone (Wave:3)');
    // A side panel, then back: the device again.
    await page.evaluate(() => { location.hash = '#/audio/lighting'; });
    await page.waitForSelector('.audio-lighting #setting-sound-sources li');
    assert.equal(await page.evaluate(() => location.hash), '#/audio/lighting');
    await page.goBack();
    await page.locator('.au-panel[data-device="wave3"] .afx-window').waitFor();
    assert.equal(await page.evaluate(() => location.hash), '#/audio/devices/wave3');
    // Another page leaves the address alone.
    await page.evaluate(() => { location.hash = '#/modules/micfx'; });
    await page.locator('.mb-sheet .mbs-top').waitFor();
    await page.waitForTimeout(300);
    assert.equal(await page.evaluate(() => location.hash), '#/modules/micfx');
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('a device by its address, its id encoded, of either kind; the old Outputs and Inputs addresses lead to it, or to their kind’s default; loaded again it shows again; a device not listed is said', async () => {
    const { api, state } = service({ settings: { optional_modules: ['micfx'] } });
    state.micfx.outputs.push({ ...structuredClone(state.micfx.outputs[1]), id: MONITOR, name: 'DELL U2723QE', connected: true });
    const { page, problems, context } = await h.page({ width: 1600, height: 1000, api, stored: ADVANCED });
    await openDevices(page, h.url, `#/audio/devices/${encodeURIComponent(MONITOR)}`, MONITOR);
    assert.equal(await page.locator('.au-panel').getAttribute('aria-label'), 'Settings of DELL U2723QE');
    assert.equal(await page.evaluate(() => location.hash), `#/audio/devices/${encodeURIComponent(MONITOR)}`);
    // Listed from the effects' own look at the devices.
    assert.equal(await page.locator(`[data-role="au-others"] .au-dev[data-device="${MONITOR}"]`).count(), 1);
    // The old tabs: a device under either kind's, and a kind's default.
    for (const [from, to, id] of [
      ['#/audio/outputs/wave3', '#/audio/devices/wave3', 'wave3'],
      ['#/audio/inputs/spk', '#/audio/devices/spk', 'spk'],
      ['#/audio/inputs', '#/audio/devices/wave3', 'wave3'],
      ['#/audio/outputs', '#/audio/devices/spk', 'spk'],
    ]) {
      await page.goto(`${h.url}/${from}`);
      await page.locator(`.au-panel[data-device="${id}"] .afx-window`).waitFor({ timeout: 8000 });
      await until(page, (x) => location.hash === x, to);
    }
    // Loaded again, the device shows again.
    await page.reload();
    await page.locator('.au-panel[data-device="spk"] .afx-window').waitFor({ timeout: 8000 });
    // A device neither list has: said, and the address is the overview's.
    await page.evaluate(() => { location.hash = '#/audio/devices/gone'; });
    await page.locator('cd-toast', { hasText: 'The device the link names isn’t listed now.' }).waitFor();
    await until(page, () => location.hash === '#/audio');
    assert.equal(await page.locator('.au-panel').count(), 0);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('the Modules page has the audio modules that are on under Features, and its old Effects addresses lead to the Audio page, a device’s to its settings by its id; the audio modules open the Audio page', async () => {
    const { api } = service({ settings: { optional_modules: ['micfx', 'wavelink'] } });
    const { page, problems, context } = await h.page({ width: 1600, height: 1000, api, stored: ADVANCED });
    await page.goto(`${h.url}/#/modules/sub-modules/installed`);
    await page.locator('[data-part="features"] .mb-here').first().waitFor();
    assert.deepEqual(await page.locator('[data-part="features"] .mb-here:has(input:checked)').evaluateAll((l) => l.map((e) => e.getAttribute('data-module')).sort()), ['micfx', 'wavelink']);
    for (const from of ['#/modules/effects', '#/modules/devices/effects', '#/modules/features/effects']) {
      await openDevices(page, h.url, from);
      await until(page, () => location.hash === '#/audio');
    }
    await openDevices(page, h.url, '#/modules/effects/wave3', 'wave3');
    await until(page, () => location.hash === '#/audio/devices/wave3');
    await openDevices(page, h.url, '#/modules/devices/effects/mic', 'mic');
    await until(page, () => location.hash === '#/audio/devices/mic');
    // Each audio module's sheet leads to the Audio page: the effects to the overview, Wave Link to the default microphone's settings.
    for (const [id, name, to] of [['micfx', 'Audio effects', '#/audio'], ['wavelink', 'Wave Link', '#/audio/devices/input']]) {
      await page.goto(`${h.url}/#/modules/${id}`);
      const open = page.locator('.mb-sheet').getByRole('link', { name: `Open ${name}` });
      assert.equal(await open.getAttribute('href'), to, id);
    }
    await page.locator('.mb-sheet').getByRole('link', { name: 'Open Wave Link' }).click();
    await page.locator('.au-panel[data-device="wave3"] .afx-window').waitFor({ timeout: 8000 });
    await until(page, () => location.hash === '#/audio/devices/wave3');
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('an output’s effects on Windows: the plugin offered, with what skips the effects and the way back; its chain within an output’s limits, a preset and a value are kept', async () => {
    const { api, state } = service({ settings: { optional_modules: ['micfx'] } });
    const { page, problems, context, calls } = await h.page({ width: 1600, height: 1000, api, stored: ADVANCED });
    await openDevices(page, h.url, '#/audio/devices/spk', 'spk');
    const pane = page.locator('.au-panel[data-device="spk"]');
    assert.match(await text(pane.locator('[data-role="afx-status"]')), /Runs in Candela’s audio plugin on each device you add it to\. Experimental\./);
    // What skips the effects waits under "What to know".
    assert.equal(await pane.locator('#setting-afx-plugin details.afx-notes').getAttribute('open'), null);
    await pane.locator('#setting-afx-plugin details.afx-notes summary').click();
    const plugin = await rowText(pane.locator('#setting-afx-plugin'));
    assert.match(plugin, /Not on this device yet\./);
    assert.match(plugin, /“Audio enhancements” must be on for the output, which also turns the driver’s own effects back on/);
    assert.match(plugin, /apps that take the output for themselves \(exclusive mode/);
    assert.match(plugin, /Dolby or DTS sound sent on as it is to a receiver or sound bar/);
    assert.match(plugin, /turn the output’s “Audio enhancements” off in Windows’ sound settings: the sound comes back without Candela/);
    assert.doesNotMatch(plugin, /Voice Clarity/, 'nothing of microphones on an output');
    assert.deepEqual(await pane.locator('cd-button[data-role^="afx-plugin-"]').evaluateAll((b) => b.map((x) => x.getAttribute('label'))), ['Use on this device']);
    // The plugin, the switch and the preset; then the chain in the order it runs, the first stage's editor under it.
    assert.deepEqual(await pane.locator('.afx-rows > cd-setting-row').evaluateAll((r) => r.map((x) => x.id.replace('setting-', ''))), ['afx-plugin', 'afx-enabled', 'afx-preset']);
    assert.equal(await pane.getByRole('group', { name: 'Effects in the order they run' }).count(), 1);
    assert.deepEqual((await chain(pane)).map((c) => [c[0], c[1], c[3]]), [
      ['pre_gain', 'Before the equaliser', 'false'], ['eq', 'Equaliser', 'true'], ['compressor', 'Compressor', 'false'], ['limiter', 'Limiter', 'false'],
      ['gain', 'Output gain', 'false'],
    ]);
    assert.deepEqual(await pane.locator('.afx-editor cd-setting-row').evaluateAll((r) => r.map((x) => x.id)), ['setting-afx-eq']);
    // An output's own limits: the gain from -30 to +12 dB.
    await stage(pane, 'gain');
    const gain = pane.locator('cd-slider[data-role="afx-gain-db"]');
    assert.deepEqual([await gain.getAttribute('min'), await gain.getAttribute('max')], ['-30', '12']);
    assert.deepEqual(await pane.getByRole('radiogroup', { name: 'Preset' }).getByRole('radio').evaluateAll((r) => r.map((x) => x.closest('label')?.textContent?.trim())),
      ['Flat', 'Bass boost', 'Clear voices', 'Night']);
    assert.deepEqual(await unnamedControls(page), []);

    const saved = (/** @type {string} */ id) => document.querySelector(`#setting-${id}`)?.getAttribute('state') === 'saved';
    await pane.locator('cd-switch[data-role="afx-enabled"] input').click();
    await until(page, saved, 'afx-enabled');
    await pane.getByRole('radiogroup', { name: 'Preset' }).getByRole('radio', { name: 'Night' }).check();
    await until(page, saved, 'afx-preset');
    await stage(pane, 'compressor');
    const threshold = pane.locator('cd-slider[data-role="afx-compressor-threshold_db"] input.num');
    await threshold.fill('-30');
    await threshold.press('Enter');
    await until(page, saved, 'afx-compressor');
    assert.match(await text(pane.locator('#setting-afx-preset')), /Your own values\./);
    // The chain says it at once: the compressor's threshold on its button.
    assert.match((await chain(pane)).find((c) => c[0] === 'compressor')?.[2] ?? '', /^−30 dB/);
    // Undo puts the threshold back, and the preset is Night again.
    await undo(page);
    await until(page, () => !!document.querySelector('cd-segmented[data-role="afx-preset"] input[value="night"]:checked'));
    assert.deepEqual(changes(calls), [
      'PATCH /api/micfx {"output":"spk","enabled":true}',
      'PATCH /api/micfx {"output":"spk","preset":"night"}',
      'PATCH /api/micfx {"output":"spk","settings":{"compressor":{"threshold_db":-30}}}',
      'PATCH /api/micfx {"output":"spk","settings":{"compressor":{"threshold_db":-38}}}',
    ]);
    const out = state.micfx.outputs[0];
    assert.deepEqual([out.enabled, out.preset, out.settings.compressor.threshold_db], [true, 'night', -38]);
    // A preset chosen while the effects are off puts them on.
    await pane.locator('cd-switch[data-role="afx-enabled"] input').click();
    await until(page, () => /** @type {any} */ (document.querySelector('cd-switch[data-role="afx-enabled"]'))?.checked === false);
    await pane.getByRole('radiogroup', { name: 'Preset' }).getByRole('radio', { name: 'Bass boost' }).check();
    await until(page, () => /** @type {any} */ (document.querySelector('cd-switch[data-role="afx-enabled"]'))?.checked === true);
    assert.deepEqual(changes(calls).slice(-2), ['PATCH /api/micfx {"output":"spk","enabled":false}', 'PATCH /api/micfx {"output":"spk","preset":"bass_boost","enabled":true}']);
    // Adding it: refused for another program's effects on the output, named.
    const addOn = 'Sound Widener’s audio effects are on this output; Candela doesn’t add its plugin next to another program’s';
    state.micfxJobs.push({ result: 'add_on', message: addOn, plugin: { state: 'refused', result: 'add_on', message: addOn } });
    await pane.locator('cd-button[data-role="afx-plugin-add"]').click();
    await until(page, (/** @type {string} */ m) => !!document.querySelector('#setting-afx-plugin')?.textContent?.includes(m), addOn);
    assert.deepEqual(await fxState(page, 'spk'), ['no_plugin', 'Effects set · plugin not on it']);
    // Another device starts at its chain's first stage.
    const mic = await choose(page, 'wave3');
    assert.equal(await mic.locator('.afx-editor').getAttribute('data-stage'), 'input_gain');
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('a microphone’s effects: its chain from the input gain to the limiter, each stage’s editor, each change sent at once; a microphone that clips is warned of', async () => {
    const { api, state } = service({ settings: { optional_modules: ['micfx'] } });
    // The plugin runs on the Wave:3, whose sound arrives clipped.
    Object.assign(state.micfx.microphones[0].plugin, { state: 'running', added: true, slot: 'endpoint', processing: true, input_peak_db: -0.02, clipping: true });
    const { page, problems, context, calls } = await h.page({ width: 1600, height: 1000, api, stored: ADVANCED });
    await openDevices(page, h.url, '#/audio/devices/wave3', 'wave3');
    const pane = page.locator('.au-panel[data-device="wave3"]');
    assert.deepEqual((await chain(pane)).map((c) => c[0]), ['input_gain', 'low_cut', 'declick', 'noise', 'gate', 'eq', 'compressor', 'limiter']);
    assert.equal(await text(pane.locator('.afx-chain')), (await chain(pane)).reduce((t, c) => `${t} ${c[1]} ${c[2]}`, 'Microphone').concat(' Apps').replace(/\s+/g, ' '));
    // The level's row: how loud it arrives, and a lamp that says it clips (in its place either way).
    const clip = pane.locator('[data-role="audio-clip"]');
    assert.equal(await clip.getAttribute('data-on'), 'true');
    assert.match(await clip.locator('.vh').textContent() ?? '',
      /^Clipping now: Your microphone is clipping before Candela: turn its level down in Windows \(Sound settings, the microphone’s volume\) or on the microphone\./);
    assert.equal(await text(pane.locator('[data-role="audio-peak"]')), 'Arrives at 0.0 dB');
    assert.match(await rowText(pane.locator('#setting-afx-input-gain')), /before everything else/);
    await stage(pane, 'declick');
    assert.match(await rowText(pane.locator('#setting-afx-declick')), /mouse and keyboard clicks/);
    assert.equal(await pane.locator('cd-slider[data-role="afx-declick-strength"]').getAttribute('unit'), '%');
    await stage(pane, 'noise');
    assert.match(await rowText(pane.locator('#setting-afx-noise')), /Light \(RNNoise\): little CPU\. Strong: better, more CPU\./);
    await stage(pane, 'gate');
    assert.deepEqual(await pane.getByRole('radiogroup', { name: 'Opens on' }).getByRole('radio').evaluateAll((r) => r.map((x) => x.closest('label')?.textContent?.trim())),
      ['Voice', 'Level']);
    assert.deepEqual(await unnamedControls(page), []);
    const saved = (/** @type {string} */ id) => document.querySelector(`#setting-${id}`)?.getAttribute('state') === 'saved';
    /** Waits until `n` changes were sent. @param {number} n */
    const sent = async (n) => {
      for (let i = 0; i < 80 && changes(calls).length < n; i += 1) await page.waitForTimeout(50);
    };
    await stage(pane, 'input_gain');
    // The input gain's editor is the Volume: with the automatic level on (Clean voice's), how loud the voice comes out.
    const gain = pane.locator('cd-slider[data-role="afx-volume"] input.num');
    await gain.fill('-26');
    await gain.press('Enter');
    await until(page, saved, 'afx-input-gain');
    await stage(pane, 'noise');
    // With strengths the model waits under Advanced.
    await pane.locator('details[data-role="afx-noise-advanced"] summary').click();
    await pane.getByRole('radiogroup', { name: 'Noise removal' }).getByRole('radio', { name: 'Light' }).check();
    await until(page, saved, 'afx-noise');
    await stage(pane, 'low_cut');
    await pane.getByRole('radiogroup', { name: 'Low cut frequency' }).getByRole('radio', { name: '120 Hz' }).check();
    await until(page, saved, 'afx-low-cut');
    await stage(pane, 'declick');
    await pane.locator('cd-switch[data-role="afx-declick-on"] input').click();
    await until(page, saved, 'afx-declick');
    await stage(pane, 'gate');
    await pane.locator('cd-switch[data-role="afx-gate-on"] input').click();
    await sent(5);
    await pane.getByRole('radiogroup', { name: 'Opens on' }).getByRole('radio', { name: 'Level' }).check();
    await sent(6);
    assert.deepEqual(changes(calls), [
      'PATCH /api/micfx {"microphone":"wave3","settings":{"input_gain":{"on":true,"target_db":-26}}}',
      'PATCH /api/micfx {"microphone":"wave3","settings":{"noise":{"mode":"light"}}}',
      'PATCH /api/micfx {"microphone":"wave3","settings":{"low_cut":{"hz":120}}}',
      'PATCH /api/micfx {"microphone":"wave3","settings":{"declick":{"on":false}}}',
      'PATCH /api/micfx {"microphone":"wave3","settings":{"gate":{"on":true}}}',
      'PATCH /api/micfx {"microphone":"wave3","settings":{"gate":{"mode":"level"}}}',
    ]);
    await until(page, saved, 'afx-gate');
    const mic = state.micfx.microphones[0].settings;
    assert.deepEqual([mic.input_gain.target_db, mic.noise.mode, mic.low_cut.hz, mic.declick.on, mic.gate.on, mic.gate.mode], [-26, 'light', 120, false, true, 'level']);
    // The chain says each: on or off, and how.
    const said = Object.fromEntries((await chain(pane)).map((c) => [c[0], c[2]]));
    assert.deepEqual([said.input_gain, said.low_cut, said.declick, said.noise, said.gate], ['Auto −26 dB', '120 Hz', 'Off', 'Light', 'Level']);
    // The warning goes once the microphone no longer clips.
    state.micfx.microphones[0].plugin.clipping = false;
    await until(page, () => document.querySelector('[data-role="audio-clip"]')?.getAttribute('data-on') === 'false', undefined, 5000);
    assert.equal(await clip.locator('.vh').textContent(), 'Not clipping');
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('the equaliser: a handle dragged, then moved with the keys, a band added, its type changed and removed; each sent once, with Undo', async () => {
    const { api, state } = service({ settings: { optional_modules: ['micfx'] } });
    const { page, problems, context, calls } = await h.page({ width: 1600, height: 1000, api, stored: ADVANCED });
    await openDevices(page, h.url, '#/audio/devices/wave3', 'wave3');
    const pane = page.locator('.au-panel[data-device="wave3"]');
    await stage(pane, 'eq');
    const eq = pane.locator('cd-eq[data-role="afx-eq-editor"]');
    await eq.locator('.eq-handle').first().waitFor();
    const four = state.micfx.microphones[0].settings.eq.bands;
    assert.deepEqual(await eq.locator('.eq-handle').evaluateAll((g) => g.map((x) => [x.getAttribute('role'), x.getAttribute('aria-label'), x.getAttribute('aria-valuetext')])),
      four.map((/** @type {any} */ b, /** @type {number} */ i) => ['slider', `Band ${i + 1}`, bandText(b)]));
    assert.deepEqual(await unnamedControls(page), []);
    const line = () => eq.locator('.eq-line').getAttribute('d');
    const flat = await line();

    // Dragged right and up: the curve follows while it moves, one change once it is let go.
    const dot = eq.locator('.eq-handle[data-i="1"] .eq-dot');
    await dot.scrollIntoViewIfNeeded();
    const box = /** @type {{ x: number, y: number, width: number, height: number }} */ (await dot.boundingBox());
    const [x, y] = [box.x + box.width / 2, box.y + box.height / 2];
    await page.mouse.move(x, y);
    await page.mouse.down();
    for (let i = 1; i <= 6; i++) await page.mouse.move(x + i * 10, y - i * 6);
    assert.notEqual(await line(), flat, 'the curve follows the drag');
    assert.equal(bandChanges(calls), 0, 'nothing sent while it moves');
    await page.mouse.up();
    await until(page, () => document.querySelector('#setting-afx-eq')?.getAttribute('state') === 'saved');
    assert.equal(bandChanges(calls), 1);
    const dragged = lastBands(calls)[1];
    assert.ok(dragged.hz > 400 && dragged.gain_db > 0, JSON.stringify(dragged));
    assert.deepEqual(lastBands(calls).filter((/** @type {any} */ _, /** @type {number} */ i) => i !== 1), four.filter((/** @type {any} */ _, /** @type {number} */ i) => i !== 1));
    assert.equal(await eq.locator('.eq-handle[data-i="1"]').getAttribute('aria-valuetext'), bandText(dragged));

    // The keys: two twelfths of an octave up and a gain step, sent once the keys rest.
    const third = eq.locator('.eq-handle[data-i="2"]');
    await third.focus();
    await page.keyboard.press('ArrowRight');
    await page.keyboard.press('ArrowRight');
    await page.keyboard.press('ArrowUp');
    const want = { ...four[2], hz: stepHz(stepHz(3000, 1, false), 1, false), gain_db: roundGain(gainStep(0.5, false), 0.5, -18, 18) };
    assert.equal(await third.getAttribute('aria-valuetext'), bandText(want), 'the handle says where it is at once');
    assert.equal(await page.evaluate(() => document.activeElement?.closest('.eq-handle')?.getAttribute('data-i')), '2', 'the focus stays on it');
    await sentBands(calls, 2);
    assert.deepEqual(lastBands(calls)[2], want, 'three keys, one change');
    // Shift: an octave down.
    await page.keyboard.press('Shift+ArrowLeft');
    assert.equal(await third.getAttribute('aria-valuetext'), bandText({ ...want, hz: stepHz(want.hz, -1, true) }));
    await sentBands(calls, 3);

    // A band added in the widest gap, its type changed to a cut (no gain to set), then removed; Undo brings it back.
    const before = structuredClone(lastBands(calls));
    await eq.locator('cd-button[data-role="eq-add"]').click();
    await until(page, () => document.querySelectorAll('cd-eq .eq-handle').length === 5);
    await sentBands(calls, 4);
    assert.deepEqual(lastBands(calls), [...before, newBand(before)]);
    assert.match(await eq.locator('.eq-count').innerText(), /5 of 10 bands/);
    await eq.locator('cd-select[data-role="eq-type-4"] select').selectOption('high_cut');
    await sentBands(calls, 5);
    assert.equal(lastBands(calls)[4].type, 'high_cut');
    assert.equal(await eq.locator('cd-slider[data-role="eq-gain-4"]').count(), 0, 'a cut has no gain');
    await eq.locator('cd-button[data-role="eq-remove-4"]').click();
    await sentBands(calls, 6);
    assert.equal(lastBands(calls).length, 4);
    await undo(page, 'Equaliser: Band 5 removed');
    await until(page, () => document.querySelectorAll('cd-eq .eq-handle').length === 5);
    assert.equal(state.micfx.microphones[0].settings.eq.bands[4].type, 'high_cut');
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('in the demo: the plugin goes on an output, a microphone kept out by protected audio is allowed, then it is removed', async () => {
    const { api, state } = service({ settings: { optional_modules: ['micfx'] }, platform: 'linux' });
    state.micfx.host = { available: true, why: null, busy: false, outputs: true, outputs_why: null, demo: true, status: DEMO };
    for (const d of [...state.micfx.outputs, ...state.micfx.microphones]) d.plugin = { ...d.plugin, state: 'not_added', added: false, message: null };
    state.jobMs = 300;
    state.micfxJobs.push(
      { result: 'done', plugin: { state: 'running', added: true, slot: 'endpoint', processing: true } },
      {
        result: 'blocked', message: 'Windows’ protected audio kept Candela’s unsigned plugin from loading',
        plugin: { state: 'blocked', result: 'blocked', message: 'Windows’ protected audio kept Candela’s unsigned plugin from loading' },
      },
      { result: 'done', plugin: { state: 'running', added: true, slot: 'endpoint', processing: true, latency_ms: 51, noise: 'strong' } },
    );
    const { page, problems, context, calls } = await h.page({ width: 1600, height: 1000, api, stored: ADVANCED });
    await openDevices(page, h.url, '#/audio/devices/spk', 'spk');
    assert.deepEqual(await fxState(page, 'spk'), ['off', 'No effects']);

    // An output: added, busy meanwhile, then running.
    let dialog = page.locator('.au-panel[data-device="spk"]');
    assert.equal(await text(dialog.locator('[data-role="afx-status"]')), 'Demo: the audio plugin is only pretended here.', 'the page’s own sentence, translated, not the service’s');
    const row = dialog.locator('#setting-afx-plugin');
    assert.match(await text(row), /Not on this device yet\./);
    assert.doesNotMatch(await text(row), /Voice Clarity/, 'nothing of microphones on an output');
    await row.locator('cd-button[data-role="afx-plugin-add"]').click();
    await until(page, () => document.querySelector('cd-button[data-role="afx-plugin-add"]')?.hasAttribute('busy'));
    await until(page, () => !!document.querySelector('#setting-afx-plugin cd-button[data-role="afx-plugin-remove"]'));
    assert.match(await text(row), /Running: what apps play on this device gets the effects\./);
    await dialog.locator('cd-switch[data-role="afx-enabled"] input').click();
    await until(page, () => document.querySelector('[data-anchor][data-device="spk"] [data-role="afx-state"]')?.getAttribute('data-state') === 'on');
    assert.deepEqual(await fxState(page, 'spk'), ['on', 'Effects on · Flat']);

    // A microphone the demo keeps out: what allowing unsigned plugins means, its button, then running; removed.
    dialog = await choose(page, 'mic');
    const mic = dialog.locator('#setting-afx-plugin');
    await mic.locator('cd-button[data-role="afx-plugin-add"]').click();
    await mic.locator('[data-role="afx-unsigned"]').waitFor();
    assert.match(await text(mic), /Windows’ protected audio kept Candela’s plugin from loading on this device\./);
    assert.match(await text(mic.locator('[data-role="afx-unsigned"]')), /puts it back as it was when you remove its effects from the last device/);
    assert.deepEqual(await mic.locator('cd-button').evaluateAll((b) => b.map((x) => x.getAttribute('label'))), ['Allow unsigned audio plugins', 'Use on this device']);
    // Its effects off: what keeps the plugin out doesn't matter yet; on, it does.
    assert.deepEqual(await fxState(page, 'mic'), ['off', 'No effects']);
    await dialog.locator('cd-switch[data-role="afx-enabled"] input').click();
    await until(page, () => document.querySelector('[data-anchor][data-device="mic"] [data-role="afx-state"]')?.getAttribute('data-state') === 'blocked');
    assert.deepEqual(await fxState(page, 'mic'), ['blocked', 'Effects blocked by Windows']);
    await mic.locator('cd-button[data-role="afx-plugin-allow_unsigned"]').click();
    await until(page, () => !!document.querySelector('#setting-afx-plugin cd-button[data-role="afx-plugin-remove"]'));
    assert.match(await text(mic), /Running: apps that record from this device get the effects\./);
    assert.match(await text(mic), /Adds 51 ms of delay\./);
    await mic.locator('cd-button[data-role="afx-plugin-remove"]').click();
    await until(page, () => !!document.querySelector('#setting-afx-plugin cd-button[data-role="afx-plugin-add"]:not([busy])'));
    assert.match(await text(mic), /Not on this device yet\./);
    assert.deepEqual(changes(calls).filter((c) => c.startsWith('POST')), [
      'POST /api/micfx/plugin {"output":"spk","action":"add"}',
      'POST /api/micfx/plugin {"microphone":"mic","action":"add"}',
      'POST /api/micfx/plugin {"microphone":"mic","action":"allow_unsigned"}',
      'POST /api/micfx/plugin {"microphone":"mic","action":"remove"}',
    ]);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('without the Audio effects module: the devices without their effects’ state, each device’s effects one line of what the module brings, the banner the only Turn on; turned on from there, the device’s effects show', async () => {
    const { api, state } = service();
    const { page, problems, context, calls } = await h.page({ width: 1280, height: 900, api, stored: ADVANCED });
    await openDevices(page, h.url, '#/audio/devices/wave3', 'wave3');
    let pane = page.locator('.au-panel[data-device="wave3"]');
    const off = pane.locator('[data-role="afx-no-module"]');
    assert.equal(await text(off), 'For this microphone: click removal, noise removal, a noise gate, an equaliser, a compressor and a limiter for every app that records it.');
    // The module is said missing once, by the page's banner, with the one Turn on button.
    assert.equal(await page.locator('[data-role="afx-module"]').count(), 1);
    assert.equal(await page.locator('cd-button[data-role="afx-module-on"]').count(), 1);
    assert.equal(await pane.locator('#set-afx cd-button').count(), 0, 'the Effects card has no button of its own');
    assert.equal(await pane.locator('#setting-afx-enabled, .afx-chain').count(), 0);
    assert.equal(await page.locator('[data-role="afx-state"]').count(), 0);
    assert.deepEqual(await unnamedControls(page), []);

    // An output's says what it brings to an output; Turn on there turns the module on, as the Modules page does.
    pane = await choose(page, 'spk');
    assert.equal(await text(pane.locator('[data-role="afx-no-module"]')), 'For this output: an equaliser, a compressor and a limiter for everything it plays.');
    assert.equal(await page.evaluate(() => location.hash), '#/audio/devices/spk');
    await page.getByRole('button', { name: 'Turn on the Audio effects module' }).click();
    await pane.locator('#setting-afx-enabled').waitFor({ timeout: 8000 });
    await page.locator('cd-toast', { hasText: 'Audio effects is on' }).waitFor();
    assert.deepEqual(changes(calls), ['PUT /api/modules/micfx {"installed":true}']);
    assert.deepEqual(state.settings.optional_modules, ['micfx']);
    assert.equal(await pane.locator('[data-role="afx-no-module"]').count(), 0);
    await until(page, () => document.querySelectorAll('[data-anchor] [data-role="afx-state"]').length === 4);
    assert.deepEqual(await fxState(page, 'spk'), ['off', 'No effects']);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('from another computer, Turn on is disabled, and says why', async () => {
    const { api } = service({ here: false });
    const { page, problems, context, calls } = await h.page({ width: 1280, height: 900, api, stored: ADVANCED });
    await openDevices(page, h.url, '#/audio/devices/spk', 'spk');
    const turnOn = page.locator('cd-button[data-role="afx-module-on"]');
    await turnOn.waitFor({ timeout: 8000 });
    assert.equal(await turnOn.locator('button').isDisabled(), true);
    assert.equal(await turnOn.getAttribute('title'), 'Only on the PC Candela runs on');
    assert.deepEqual(changes(calls), []);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('where the effects can’t run (Linux): the status line, the devices’ effects state and the effects say why; turned off meanwhile, nothing offers the module', async () => {
    const { api, state } = service({ settings: { optional_modules: ['micfx'] }, platform: 'linux' });
    state.micfx.host = { available: false, why: 'Not available on Linux yet', busy: false, outputs: false, outputs_why: 'Not available on Linux yet', demo: false, status: null };
    for (const d of [...state.micfx.outputs, ...state.micfx.microphones]) d.plugin = null;
    const { page, problems, context } = await h.page({ width: 1280, height: 900, api, stored: ADVANCED });
    await openDevices(page, h.url, '#/audio/devices/spk', 'spk');
    const pane = page.locator('.au-panel[data-device="spk"]');
    await until(page, () => document.querySelectorAll('[data-anchor] [data-role="afx-state"]').length === 4);
    assert.deepEqual((await page.locator('[data-anchor] [data-role="afx-state"]').allInnerTexts()).map((t) => t.replace(/\s+/g, ' ')), Array(4).fill('Effects not available here'));
    assert.deepEqual(await page.locator('[data-anchor] [data-role="afx-state"]').evaluateAll((l) => l.map((x) => x.getAttribute('data-state'))), Array(4).fill('unavailable'));
    assert.equal(await text(pane.locator('[data-role="afx-status"]')), 'Not available on Linux yet.');
    assert.equal(await pane.locator('#setting-afx-plugin').count(), 0);
    // The module turned off elsewhere meanwhile: no banner, no Turn on, no Effects card, as it can't run here.
    state.settings.optional_modules = [];
    await pane.locator('#set-afx').waitFor({ state: 'detached', timeout: 6000 });
    assert.equal(await page.locator('[data-role="afx-module"], [data-role="afx-no-module"], cd-button[data-role="afx-module-on"]').count(), 0);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('on a phone: the overview, then a microphone’s settings open right under its fact, its chain and equaliser fitting the width; its button closes them', async () => {
    const { api } = service({ settings: { optional_modules: ['micfx'] } });
    const { page, problems, context } = await h.page({ width: 390, height: 844, api, touch: true, stored: ADVANCED });
    await openDevices(page, h.url);
    const wide = () => page.evaluate(() => {
      const w = document.documentElement.clientWidth;
      return [...document.querySelectorAll('.au-fact, .au-row, .au-panel, .afx-window, .afx-stage, .afx-chain, cd-eq, .eq-band')]
        .filter((el) => { const r = el.getBoundingClientRect(); return r.width > 0 && (r.left < -0.5 || r.right > w + 0.5); })
        .map((el) => `${el.className || el.tagName}: ${Math.round(el.getBoundingClientRect().left)}–${Math.round(el.getBoundingClientRect().right)}`);
    });
    assert.deepEqual(await wide(), []);
    assert.equal(await page.locator('.au-panel').count(), 0, 'nothing open');
    const pane = await choose(page, 'wave3');
    // Right under the voice's fact: nothing between them.
    const [fact, panel] = await Promise.all([deviceOf(page, 'wave3').boundingBox(), pane.boundingBox()]);
    assert.ok(fact && panel && panel.y >= fact.y + fact.height - 2 && panel.y - (fact.y + fact.height) < 24, JSON.stringify([fact, panel]));
    await stage(pane, 'eq');
    await pane.locator('cd-eq .eq-handle').first().waitFor();
    assert.deepEqual(await wide(), []);
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= document.documentElement.clientWidth), true);
    // The stages are 44 px targets on a touch screen.
    assert.ok(((await pane.locator('.afx-stage').first().boundingBox())?.height ?? 0) >= 44);
    await deviceOf(page, 'wave3').locator('[data-role="au-open"]').click();
    await until(page, () => location.hash === '#/audio');
    await until(page, () => !document.querySelector('.au-panel'));
    assert.deepEqual(problems, []);
    await context.close();
  });
});
