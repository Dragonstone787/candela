// A microphone's settings, open in place on the Audio page, in a browser, as
// the owner found it broken: nothing moves while sound comes in (its level, how
// loud it arrives, clipping, the noise removal's health, a test recording
// made), nor in Programs and Stream (levels, a channel held back, the stream
// mix's state); the test
// recording stays in view whatever is being set, in Simple and in Advanced,
// and plays in the page (With effects and Effects off switched at the same
// moment, the last take kept to compare); a setting being changed isn't put
// back by the page's polls, nor by an answer that comes while it is sent;
// Simple and Advanced (nothing sent when switching, remembered in this
// browser, Simple's Volume and Noise removal sent as the service takes them,
// Auto once the service has it). The pretend service is settings-service.js's.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { skipReason, start, unnamedControls, until } from './harness.js';
import { changes, service } from './settings-service.js';

const skip = await skipReason();
const BOOT = '/test/browser/audio-boot.js';
const ADVANCED = { 'audio.effects-view': 'advanced' };

/** The Wave:3 with its effects on and Candela's plugin running on it, its sound measured. */
function withMic() {
  const s = service({ settings: { optional_modules: ['micfx'] } });
  const m = s.state.micfx.microphones[0];
  m.enabled = true;
  m.plugin = { ...m.plugin, state: 'running', added: true, slot: 'endpoint', processing: true };
  s.state.devices.levels['input:wave3'] = 0.2;
  s.state.devices.levels['input:mic'] = 0;
  return { ...s, m };
}

/**
 * Opens the Wave:3's page and waits for its effects and its test recording.
 * @param {import('playwright-core').Page} page @param {string} base
 */
async function openMic(page, base) {
  await page.goto(`${base}/#/audio/devices/wave3`);
  await page.locator('.au-panel[data-device="wave3"] .afx-window').waitFor({ timeout: 8000 });
  await page.locator('[data-role="afx-test"]').waitFor();
}

/** A part's words, its spaces as one. @param {import('playwright-core').Locator} l */
const text = async (l) => (await l.innerText()).replace(/\s+/g, ' ').trim();

/** Waits until `fn` (in the test, not the page) is true. @param {() => boolean} fn */
async function settled(fn, timeout = 4000) {
  const end = Date.now() + timeout;
  while (!fn()) {
    if (Date.now() > end) throw new Error('timed out waiting for the pretend service');
    await new Promise((ok) => { setTimeout(ok, 20); });
  }
}

/**
 * Notes where every part of the device's page and the list is, to compare
 * later (`moved`). The level bars' insides and the playhead move by design.
 * @param {import('playwright-core').Page} page @param {string} [within]  Which parts.
 */
const mark = (page, within = '.au-page *') => page.evaluate((sel) => {
  /** @type {any} */ (window).__boxes = new Map([...document.querySelectorAll(sel)]
    .filter((e) => !e.closest('.audio-level, .tk-playhead, .tk-progress, cd-toast'))
    .map((e) => [e, e.getBoundingClientRect().toJSON()]));
}, within);

/**
 * The parts noted by `mark` that are still in the page and moved, grew or
 * shrank (more than half a pixel); a part without parts of its own may change
 * its width (its words), not its place.
 * @param {import('playwright-core').Page} page
 */
const moved = (page) => page.evaluate(() => {
  /** @type {string[]} */
  const out = [];
  const boxes = /** @type {Map<Element, DOMRect>} */ (/** @type {any} */ (window).__boxes);
  const name = (/** @type {Element} */ e) => `${e.tagName.toLowerCase()}${e.id ? `#${e.id}` : ''}${e.getAttribute('data-role') ? `[${e.getAttribute('data-role')}]` : ''}.${[...e.classList].join('.')}`;
  for (const [e, a] of boxes) {
    if (!e.isConnected) continue;
    const b = e.getBoundingClientRect();
    const keys = /** @type {const} */ (e.childElementCount ? ['x', 'y', 'width', 'height'] : ['x', 'y', 'height']);
    const off = keys.filter((k) => Math.abs(a[k] - b[k]) > 0.5);
    if (off.length) out.push(`${name(e)} ${off.map((k) => `${k} ${a[k].toFixed(1)}→${b[k].toFixed(1)}`).join(' ')}`);
  }
  return out;
});

/** A playhead's place along its take, in hundredths of its width. @param {import('playwright-core').Page} page @param {string} slot */
const playhead = (page, slot) => page.locator(`.tk-set[data-slot="${slot}"] .tk-playhead`).evaluate((e) => Number(/cqw/.test(/** @type {HTMLElement} */ (e).style.transform)
  ? /translateX\(([\d.]+)cqw\)/.exec(/** @type {HTMLElement} */ (e).style.transform)?.[1] : 0));

describe('Audio › a microphone’s settings', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: BOOT }); });
  after(() => h?.close());

  for (const [mode, width] of /** @type {const} */ ([['simple', 1600], ['advanced', 1600], ['simple', 390], ['advanced', 1100]])) {
    test(`nothing moves while sound comes in, in ${mode} at ${width} px: its level, how loud it arrives, clipping, the noise removal’s health, a test recording made`, async () => {
      const { api, state, m } = withMic();
      const { page, problems, context } = await h.page({ width, height: 1000, api, stored: { 'audio.effects-view': mode } });
      await openMic(page, h.url);
      if (mode === 'advanced') await page.locator('.afx-stage[data-stage="noise"]').click();
      await page.locator('[data-role="afx-noise-health"]').waitFor();
      // The microphone's level is measured on its page, without asking.
      await until(page, () => !!document.querySelector('.au-fact.voice .audio-level[data-level="input:wave3"]'), undefined, 5000);
      // Only that one is opened: a Bluetooth headset elsewhere keeps its music sound.
      assert.ok(state.devicesAsked.includes('input=wave3') && !state.devicesAsked.some((q) => q.includes('inputs=true')), state.devicesAsked.join(' '));
      // Record in view now, so clicking it later scrolls nothing.
      await page.locator('cd-button[data-role="afx-test-record"] button').scrollIntoViewIfNeeded();
      await page.waitForTimeout(600);
      await mark(page);
      const scrolled = await page.evaluate(() => window.scrollY);

      const steps = [
        async () => { state.devices.levels['input:wave3'] = 0.95; await page.waitForTimeout(400); },
        async () => {
          Object.assign(m.plugin, { input_peak_db: -0.02, clipping: true });
          await until(page, () => document.querySelector('[data-role="audio-clip"]')?.getAttribute('data-on') === 'true', undefined, 5000);
        },
        async () => {
          m.plugin.noise_health = { state: 'working', problem: null, message: null, restarts: 3, last_restart: { at_ms: Date.now(), problem: 'silent_output', reason: 'The noise remover put out silence while the microphone had sound, so it was taken out' } };
          await until(page, () => document.querySelector('[data-role="afx-noise-health"]')?.getAttribute('data-tone') === 'warn', undefined, 5000);
        },
        async () => {
          // (A microphone not at 48 kHz is a lasting state, said in a note of its own: the next test.)
          m.plugin.noise_health = { state: 'not_working', problem: 'not_called', message: null, restarts: 0, last_restart: null };
          await until(page, () => document.querySelector('[data-role="afx-noise-health"]')?.getAttribute('data-tone') === 'bad', undefined, 5000);
        },
        async () => {
          m.plugin.input_gain_db = 11.5;
          if (mode === 'simple') await until(page, () => document.querySelector('[data-role="afx-gain-now"] .afx-gain-now-value')?.textContent === '+11.5 dB', undefined, 5000);
          else await page.waitForTimeout(1200);
        },
        async () => {
          await page.locator('cd-button[data-role="afx-test-record"] button').click();
          await until(page, () => document.querySelector('.tk-set[data-slot="now"]')?.getAttribute('data-take') === 'effects', undefined, 5000);
          await until(page, () => document.querySelector('.tk-set[data-slot="now"] .tk-peak')?.textContent?.trim() === 'peak −11.8 dB', undefined, 5000);
        },
        async () => {
          Object.assign(m.plugin, { input_peak_db: null, input_gain_db: null, clipping: false, noise_health: null });
          state.devices.levels['input:wave3'] = 0;
          await until(page, () => document.querySelector('[data-role="audio-clip"]')?.getAttribute('data-on') === 'false', undefined, 5000);
          await page.waitForTimeout(400);
        },
      ];
      for (const [i, step] of steps.entries()) {
        await step();
        assert.equal(await page.evaluate(() => window.scrollY), scrolled, `not scrolled at step ${i + 1}`);
        assert.deepEqual(await moved(page), [], `after step ${i + 1}`);
      }
      assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth), true, 'nothing sticks out');
      assert.deepEqual(problems, []);
      await context.close();
    });
  }

  test('Programs and Stream: nothing moves while the levels, a channel held back and the stream mix’s state change', async () => {
    const { api, state, m } = withMic();
    state.mixes.channels.push({ id: 'war-thunder', name: 'War Thunder', source: { kind: 'app', exe: 'aces.exe' }, stream: { level: 1, muted: false }, monitor: { level: 0.8, muted: false } });
    for (const [width, height] of [[1600, 1000], [390, 844]]) {
      const { page, problems, context } = await h.page({ width, height, api });
      await page.goto(`${h.url}/#/audio`);
      await page.locator('[data-role="au-programs"] .mx-channel').first().waitFor({ timeout: 8000 });
      await page.waitForTimeout(800);
      await mark(page, '[data-role="au-programs"] *, [data-role="au-stream"] *');
      const steps = [
        async () => { state.mixes.levels = { channels: { 'war-thunder': 0.9 }, mix: 0.7 }; state.devices.levels['app:spotify.exe'] = 0.95; await page.waitForTimeout(600); },
        async () => {
          state.mixes.programs[0].records_microphone = true;
          await until(page, () => !!document.querySelector('.mx-channel[data-channel="war-thunder"] [data-role="mx-chip"]'), undefined, 5000);
        },
        async () => {
          m.plugin = { ...m.plugin, state: 'not_added', added: false, processing: false };
          await until(page, () => /isn’t on|isn't on/.test(document.querySelector('[data-role="mx-status"]')?.textContent ?? ''), undefined, 5000);
        },
        async () => {
          state.mixes.programs[0].records_microphone = false;
          m.plugin = { ...m.plugin, state: 'running', added: true, processing: true };
          state.mixes.levels = { channels: {}, mix: 0 };
          await until(page, () => !document.querySelector('.mx-channel[data-channel="war-thunder"] [data-role="mx-chip"]'), undefined, 5000);
        },
      ];
      for (const [i, step] of steps.entries()) {
        await step();
        assert.deepEqual(await moved(page), [], `at ${width} px, after step ${i + 1}`);
      }
      assert.deepEqual(problems, []);
      await context.close();
    }
  });

  test('the test recording stays in view while every setting is changed, in Simple and in Advanced; it plays in the page, With effects and Effects off switched at the same moment, the last take kept with its settings', async () => {
    const { api, state, m } = withMic();
    const { page, problems, context, calls } = await h.page({ width: 1600, height: 1000, api, stored: ADVANCED });
    await openMic(page, h.url);
    const card = page.locator('#set-afx-test');
    // Every stage's editor: the card stays, where it was.
    const at = await card.boundingBox();
    for (const key of ['input_gain', 'low_cut', 'declick', 'noise', 'gate', 'eq', 'compressor', 'limiter']) {
      await page.locator(`.afx-stage[data-stage="${key}"]`).click();
      await page.locator(`.afx-editor[data-stage="${key}"]`).waitFor();
      assert.deepEqual(await card.boundingBox(), at, key);
    }
    await page.locator('[data-role="afx-mode"]').getByRole('radio', { name: 'Simple' }).check();
    await page.locator('[data-role="afx-volume"]').waitFor();
    assert.deepEqual(await card.boundingBox(), at, 'Simple');
    await page.locator('[data-role="afx-mode"]').getByRole('radio', { name: 'Advanced' }).check();

    // Recorded with a take to compare: both read into the page.
    await card.locator('[data-role="afx-test-compare"]').check();
    await card.locator('cd-button[data-role="afx-test-record"] button').click();
    await until(page, () => document.querySelector('.tk-set[data-slot="now"] .tk-peak')?.textContent?.trim() === 'peak −11.8 dB', undefined, 5000);
    assert.match(await card.locator('.tk-set[data-slot="now"] .tk-set-line small').first().textContent() ?? '', /^\d{1,2}:\d{2}.* · Clean voice/);
    assert.equal(await card.locator('.tk-set[data-slot="now"] .tk-svg path').count(), 1, 'its waveform');
    assert.equal(await card.locator('.tk-set[data-slot="before"]').getAttribute('class'), 'tk-set tk-none');

    // Played in the page: the playhead moves; switched to Effects off it carries on from there.
    await card.locator('cd-button[data-role="afx-test-play-now"] button').click();
    await until(page, () => document.querySelector('.tk-set[data-slot="now"] .tk-wave')?.classList.contains('playing') === true);
    await page.waitForTimeout(700);
    const first = await playhead(page, 'now');
    assert.ok(first > 5, `the playhead moved (${first})`);
    await card.locator('cd-segmented[data-role="afx-test-variant-now"]').getByRole('radio', { name: 'Effects off' }).check();
    await until(page, () => document.querySelector('.tk-set[data-slot="now"]')?.getAttribute('data-take') === 'effects_off');
    const second = await playhead(page, 'now');
    assert.ok(second >= first, `it carried on (${first} → ${second})`);
    assert.equal(await page.locator('.tk-set[data-slot="now"] .tk-wave').evaluate((w) => w.classList.contains('playing')), true);
    // Pause keeps the place; Play goes on from it.
    await card.locator('cd-button[data-role="afx-test-play-now"] button').click();
    await until(page, () => !document.querySelector('.tk-set[data-slot="now"] .tk-wave')?.classList.contains('playing'));
    const paused = await playhead(page, 'now');
    await page.waitForTimeout(300);
    assert.equal(await playhead(page, 'now'), paused, 'paused');
    // It plays every time, also after the page asked again many times.
    await page.waitForTimeout(1200);
    await card.locator('cd-button[data-role="afx-test-play-now"] button').click();
    await until(page, () => document.querySelector('.tk-set[data-slot="now"] .tk-wave')?.classList.contains('playing') === true);
    await page.waitForTimeout(300);
    assert.ok(await playhead(page, 'now') > paused);
    // The take's file is read once, not each time it plays.
    assert.equal(calls.filter((c) => c.path === '/api/micfx/test-recording/effects_off.wav').length, 1);

    // A setting changed and recorded again (the service tells a recording by when it was made): the first is the last take, with its settings.
    await page.locator('.afx-stage[data-stage="noise"]').click();
    await page.getByRole('radiogroup', { name: 'Strength' }).getByRole('radio', { name: 'High' }).check();
    await settled(() => m.settings.noise.reduction_db === 40);
    await page.waitForTimeout(300);
    await card.locator('[data-role="afx-test-compare"]').uncheck();
    await card.locator('cd-button[data-role="afx-test-record"] button').click();
    await until(page, () => document.querySelector('.tk-set[data-slot="before"]')?.getAttribute('data-take') === 'effects_off', undefined, 5000);
    await until(page, () => document.querySelector('.tk-set[data-slot="now"] .tk-peak')?.textContent?.trim() === 'peak −11.8 dB', undefined, 5000);
    assert.match(await card.locator('.tk-set[data-slot="now"] .tk-set-line small').first().textContent() ?? '', /Noise High/);
    assert.match(await card.locator('.tk-set[data-slot="before"] .tk-set-line small').first().textContent() ?? '', /Clean voice/);
    // Without a take with the effects off this time: that choice is there, off, and says why.
    assert.equal(await card.locator('cd-segmented[data-role="afx-test-variant-now"]').getByRole('radio', { name: 'Effects off' }).isDisabled(), true);
    // This take and the last one compared the same way.
    await card.locator('cd-button[data-role="afx-test-play-before"] button').click();
    await until(page, () => document.querySelector('.tk-set[data-slot="before"] .tk-wave')?.classList.contains('playing') === true);
    await page.waitForTimeout(500);
    const before = await playhead(page, 'before');
    await card.locator('cd-button[data-role="afx-test-play-now"] button').click();
    await until(page, () => document.querySelector('.tk-set[data-slot="now"] .tk-wave')?.classList.contains('playing') === true);
    assert.ok(await playhead(page, 'now') >= before);
    assert.equal(await page.locator('.tk-set[data-slot="before"] .tk-wave').evaluate((w) => w.classList.contains('playing')), false, 'one at a time');

    // The service drops its takes (another microphone recorded, or ten minutes): the page keeps them.
    Object.assign(state.recording, { state: 'idle', microphone: null, takes: [], expires_in_ms: null, made_at: null });
    await page.waitForTimeout(800);
    assert.equal(await card.locator('.tk-set.tk-none').count(), 0);
    // Leaving the microphone's page and coming back keeps them too.
    await page.locator('.au-fact.heard [data-role="au-open"]').click();
    await page.locator('.au-panel[data-device="spk"]').waitFor();
    assert.equal(await page.locator('[data-role="afx-test"]').count(), 0, 'an output has none');
    await page.locator('.au-fact.voice [data-role="au-open"]').click();
    await page.locator('[data-role="afx-test"] .tk-set[data-slot="before"][data-take]').waitFor();
    assert.deepEqual(await unnamedControls(page), []);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('a setting being changed stays: a slider held while the page asks again, a choice made while an answer from before it comes', async () => {
    const { api, state, m } = withMic();
    // The effects' answers change each time (how loud it arrives), so the page renders at each.
    let n = 0;
    const get = /** @type {(o: any) => any} */ (api['GET /api/micfx']);
    api['GET /api/micfx'] = (/** @type {any} */ o) => { m.plugin.input_peak_db = -20 + (n++ % 10); return get(o); };
    const { page, problems, context, calls } = await h.page({ width: 1280, height: 900, api });
    await openMic(page, h.url);
    const volume = page.locator('cd-slider[data-role="afx-volume"]');
    await volume.waitFor();
    const range = volume.locator('input[type="range"]');
    await range.scrollIntoViewIfNeeded();
    const box = /** @type {{ x: number, y: number, width: number, height: number }} */ (await range.boundingBox());
    // With Auto on (Clean voice's) the volume is how loud the voice comes out, −36 to −10 dB: held at three
    // quarters (about −16 dB) for three seconds, while the page asks again and renders several times.
    const asked = n;
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await page.mouse.down();
    await page.mouse.move(box.x + box.width * 0.75, box.y + box.height / 2, { steps: 5 });
    const held = await range.inputValue();
    assert.ok(Number(held) > -20 && Number(held) < -10, `dragged (${held})`);
    for (let i = 0; i < 6; i++) {
      await page.waitForTimeout(500);
      assert.equal(await range.inputValue(), held, `still where it is held after ${(i + 1) / 2} s`);
    }
    assert.ok(n - asked >= 2, `the page asked again meanwhile (${n - asked} times)`);
    await page.mouse.up();
    await settled(() => m.settings.input_gain.target_db === Number(held));
    await page.waitForTimeout(1500);
    assert.equal(await range.inputValue(), held, 'and after it is saved');

    // Noise removal High while the change's answer waits: the answers to the page's asking from before it say Medium.
    const patch = /** @type {(o: any) => any} */ (api['PATCH /api/micfx']);
    /** @type {() => void} */
    let release = () => {};
    api['PATCH /api/micfx'] = async (/** @type {any} */ o) => { await new Promise((ok) => { release = () => ok(undefined); }); return patch(o); };
    const noise = page.locator('cd-segmented[data-role="afx-noise-choice"]');
    await noise.getByRole('radio', { name: 'High' }).check();
    for (let i = 0; i < 5; i++) {
      await page.waitForTimeout(400);
      assert.equal(await noise.getByRole('radio', { name: 'High' }).isChecked(), true, `High while it is sent (${i})`);
    }
    assert.equal(m.settings.noise.reduction_db, 24, 'the service has it as before meanwhile');
    release();
    await settled(() => m.settings.noise.reduction_db === 40);
    await page.waitForTimeout(1200);
    assert.equal(await noise.getByRole('radio', { name: 'High' }).isChecked(), true, 'High once it is saved');
    assert.deepEqual(changes(calls), [
      `PATCH /api/micfx {"microphone":"wave3","settings":{"input_gain":{"on":true,"target_db":${held}}}}`,
      'PATCH /api/micfx {"microphone":"wave3","noise_strength":"high"}',
    ]);
    assert.equal(state.micfx.microphones[0].preset, null);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('Simple and Advanced: Simple first; switching sends nothing and is remembered in this browser; Simple’s Volume, Noise removal and preset sent as the service takes them; Auto once the service has it', async () => {
    const { api, m } = withMic();
    const { page, problems, context, calls } = await h.page({ width: 1280, height: 900, api });
    await openMic(page, h.url);
    const pane = page.locator('.au-panel[data-device="wave3"]');
    const modes = page.locator('[data-role="afx-mode"]');
    assert.equal(await modes.getByRole('radio', { name: 'Simple' }).isChecked(), true);
    assert.equal(await pane.locator('.afx-window').getAttribute('data-mode'), 'simple');
    // Simple: the plugin's state in one line, on, the preset, Volume and Noise removal; no chain.
    assert.equal(await pane.locator('.afx-chain, .afx-stage').count(), 0);
    for (const role of ['afx-plugin-state', 'afx-volume', 'afx-noise-choice', 'afx-noise-health']) assert.equal(await pane.locator(`[data-role="${role}"]`).count(), 1, role);
    // Volume with Auto on: how loud the voice comes out, and the gain running now in its place (none while no app records).
    assert.equal(await pane.locator('cd-switch[data-role="afx-volume-auto"] input').isChecked(), true);
    assert.equal(await pane.locator('cd-slider[data-role="afx-volume"]').getAttribute('data-key'), 'target_db');
    assert.equal(await text(pane.locator('[data-role="afx-gain-now"]')), 'Gain now —');
    m.plugin.input_gain_db = 12.04;
    await until(page, () => document.querySelector('[data-role="afx-gain-now"] .afx-gain-now-value')?.textContent === '+12 dB', undefined, 5000);
    assert.deepEqual(await pane.locator('cd-segmented[data-role="afx-noise-choice"] input').evaluateAll((r) => r.map((x) => /** @type {HTMLInputElement} */ (x).value)),
      ['off', 'low', 'medium', 'high']);
    assert.equal(await pane.locator('cd-segmented[data-role="afx-noise-choice"]').getByRole('radio', { name: 'Medium' }).isChecked(), true);

    // Switched to Advanced and back: the chain, nothing sent; remembered after loading again.
    const before = changes(calls).length;
    await modes.getByRole('radio', { name: 'Advanced' }).check();
    await pane.locator('.afx-chain').waitFor();
    assert.equal(await pane.locator('[data-role="afx-noise-choice"]').count(), 0);
    assert.equal(await pane.locator('.afx-editor[data-stage="input_gain"] [data-role="afx-volume"]').count(), 1, 'the input gain’s editor is the same Volume');
    await page.reload();
    await openMic(page, h.url);
    assert.equal(await page.locator('[data-role="afx-mode"]').getByRole('radio', { name: 'Advanced' }).isChecked(), true);
    await pane.locator('.afx-chain').waitFor();
    await page.locator('[data-role="afx-mode"]').getByRole('radio', { name: 'Simple' }).check();
    await pane.locator('[data-role="afx-volume"]').waitFor();
    await page.waitForTimeout(300);
    assert.equal(changes(calls).length, before, 'switching sends nothing');

    // Each sent as the service takes it: the voice's level with Auto on; Auto off, the gain by hand (what was set stays).
    const field = pane.locator('cd-slider[data-role="afx-volume"] input.num');
    await field.fill('-18');
    await field.press('Enter');
    await settled(() => m.settings.input_gain.target_db === -18);
    await pane.locator('cd-switch[data-role="afx-volume-auto"] input').click();
    await settled(() => m.settings.input_gain.auto === false);
    await until(page, () => document.querySelector('cd-slider[data-role="afx-volume"]')?.getAttribute('data-key') === 'db');
    assert.equal(await pane.locator('[data-role="afx-gain-now"]').evaluate((e) => getComputedStyle(e).visibility), 'hidden', 'its place kept');
    await field.fill('30');
    await field.press('Enter');
    await settled(() => m.settings.input_gain.db === 30);
    assert.equal(m.settings.input_gain.target_db, -18, 'the voice’s level stays for when Auto is on again');
    await pane.locator('cd-segmented[data-role="afx-noise-choice"]').getByRole('radio', { name: 'Low' }).check();
    await settled(() => m.settings.noise.reduction_db === 12 && m.settings.noise.pause_db === 12);
    await page.keyboard.press('Tab');
    // A noise reduction of its own: Custom shows, chosen, and can't be picked.
    m.settings.noise.reduction_db = 7;
    await until(page, () => !!document.querySelector('cd-segmented[data-role="afx-noise-choice"] input[value="custom"]:checked'), undefined, 5000);
    assert.equal(await pane.locator('cd-segmented[data-role="afx-noise-choice"]').getByRole('radio', { name: 'Custom' }).isDisabled(), true);
    assert.deepEqual(changes(calls).slice(before), [
      'PATCH /api/micfx {"microphone":"wave3","settings":{"input_gain":{"on":true,"target_db":-18}}}',
      'PATCH /api/micfx {"microphone":"wave3","settings":{"input_gain":{"on":true,"auto":false}}}',
      'PATCH /api/micfx {"microphone":"wave3","settings":{"input_gain":{"on":true,"db":30}}}',
      'PATCH /api/micfx {"microphone":"wave3","noise_strength":"low"}',
    ]);
    assert.deepEqual(await unnamedControls(page), []);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('what the service says of a device: a game profile’s preset in charge (in its fixed line, ended by a change), the plugin to add again after a new id, a microphone not at 48 kHz; Undo puts back only what is still as the change left it; Stop only while recording', async () => {
    const { api, m } = withMic();
    m.profile_preset = 'broadcast';
    const { page, problems, context, calls } = await h.page({ width: 1280, height: 900, api });
    await openMic(page, h.url);
    const pane = page.locator('.au-panel[data-device="wave3"]');
    const charge = pane.locator('[data-role="afx-profile"]');
    await until(page, () => document.querySelector('[data-role="afx-profile"]')?.getAttribute('data-preset') === 'broadcast');
    assert.match(await text(charge), /^A game profile runs Broadcast now; your settings return after the game, or once you change one\.$/);
    await pane.locator('cd-segmented[data-role="afx-noise-choice"]').scrollIntoViewIfNeeded();
    await mark(page);
    // A change here ends it: the line says the device's own settings run, in the same place.
    await pane.locator('cd-segmented[data-role="afx-noise-choice"]').getByRole('radio', { name: 'High' }).check();
    await until(page, () => document.querySelector('[data-role="afx-profile"]')?.getAttribute('data-preset') === '', undefined, 5000);
    assert.equal(await text(charge), 'Your settings for this device run now.');
    assert.deepEqual((await moved(page)).filter((x) => /afx-profile|afx-in-charge/.test(x)), []);

    // Undo: the change to High put the reductions to 40 dB; the reduction changed again since (elsewhere) stays, the rest comes back.
    m.settings.noise.reduction_db = 33;
    await until(page, () => !!document.querySelector('cd-segmented[data-role="afx-noise-choice"] input[value="custom"]:checked'), undefined, 5000);
    await page.locator('cd-toast:not(.out)', { hasText: 'Noise removal: High' }).getByRole('button', { name: 'Undo' }).click();
    await settled(() => m.settings.noise.pause_db === 24);
    assert.equal(changes(calls).at(-1), 'PATCH /api/micfx {"microphone":"wave3","settings":{"noise":{"pause_db":24}}}');
    assert.equal(m.settings.noise.reduction_db, 33, 'the newer change stays');

    // A microphone not at 48 kHz: said under Noise removal, with what to do.
    m.plugin = { ...m.plugin, rate: 44100, noise_health: { state: 'not_working', problem: 'wrong_rate', message: null, restarts: 0, last_restart: null } };
    const rate = pane.locator('cd-note[data-role="afx-noise-rate"]');
    await rate.waitFor({ timeout: 5000 });
    assert.match(await rate.getAttribute('text') ?? '', /records at 44\.1 kHz and it needs 48 kHz\. In Windows open Settings › System › Sound, choose this microphone, set Format to 48,000 Hz/);
    // A Bluetooth microphone: only that it can't run there, in amber; no advice Windows can't follow, also not in the noise line.
    m.bluetooth = true;
    await until(page, () => /Bluetooth/.test(document.querySelector('cd-note[data-role="afx-noise-rate"]')?.getAttribute('text') ?? ''), undefined, 5000);
    assert.equal(await rate.getAttribute('text'), 'Noise removal can’t run on this Bluetooth microphone: Windows hands its sound over at a lower rate than the 48 kHz it needs.');
    assert.equal(await rate.getAttribute('tone'), 'warn');
    assert.doesNotMatch(await text(pane), /48,000 Hz|Set it to 48 kHz/);
    m.bluetooth = false;

    // Windows lists it under a new id: its effects followed it, the plugin didn't. Said in the plugin's line, with the button.
    m.plugin = { ...m.plugin, state: 'not_added', added: false, processing: false, noise_health: null };
    await until(page, () => /Windows lists it under a new id/.test(document.querySelector('[data-role="afx-plugin-state"]')?.textContent ?? ''), undefined, 5000);
    assert.equal(await pane.locator('[data-role="afx-plugin-state"] cd-button[data-role="afx-plugin-add"]').count(), 1);
    // Its settings don't run without the plugin: the line that says they do is gone.
    assert.equal(await charge.count(), 0);

    // A take playing on an output: no Stop (it would drop the takes); Stop only while recording, and it keeps the page's takes.
    m.plugin = { ...m.plugin, state: 'running', added: true, processing: true };
    await charge.waitFor({ timeout: 5000 });
    const card = page.locator('[data-role="afx-test"]');
    await card.locator('cd-button[data-role="afx-test-record"] button').click();
    await until(page, () => document.querySelector('.tk-set[data-slot="now"] .tk-peak')?.textContent?.trim() === 'peak −11.8 dB', undefined, 5000);
    await card.locator('cd-select[data-role="afx-test-output"] select').selectOption('headset');
    await card.locator('cd-button[data-role="afx-test-play-now"] button').click();
    await settled(() => calls.some((c) => c.path === '/api/micfx/test-recording/play'));
    assert.equal(await card.locator('[data-role="afx-test-stop"]').count(), 0, 'no Stop while it plays');
    // A recording that goes on until it is stopped.
    const get = /** @type {(o: any) => any} */ (api['GET /api/micfx/test-recording']);
    const del = /** @type {(o: any) => any} */ (api['DELETE /api/micfx/test-recording']);
    let hold = false;
    api['GET /api/micfx/test-recording'] = (/** @type {any} */ o) => (hold ? { ...get(o), state: 'recording', phase: 'effects', elapsed_ms: 1000, takes: [] } : get(o));
    api['DELETE /api/micfx/test-recording'] = (/** @type {any} */ o) => { hold = false; return del(o); };
    await until(page, () => !document.querySelector('cd-button[data-role="afx-test-record"]')?.hasAttribute('disabled'), undefined, 5000);
    hold = true;
    await card.locator('cd-button[data-role="afx-test-record"] button').click();
    await card.locator('cd-button[data-role="afx-test-stop"] button').click({ timeout: 5000 });
    await settled(() => calls.some((c) => c.method === 'DELETE' && c.path === '/api/micfx/test-recording'));
    await until(page, () => !!document.querySelector('.tk-set[data-slot="now"][data-take="effects"]'), undefined, 5000);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('on a phone (360 px): the microphone’s page in Simple fits, its controls reached with the keyboard in order, the test recording under the effects', async () => {
    const { api } = withMic();
    const { page, problems, context } = await h.page({ width: 360, height: 780, api, touch: true });
    await openMic(page, h.url);
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth), true, 'nothing sticks out');
    const sticking = await page.evaluate(() => [...document.querySelectorAll('.au-panel *')]
      .filter((e) => { const b = e.getBoundingClientRect(); return b.width > 0 && (b.right > window.innerWidth + 0.5 || b.left < -0.5); })
      .filter((e) => !e.closest('.vh, [hidden]') && !e.classList.contains('vh')).map((e) => e.tagName.toLowerCase() + [...e.classList].map((c) => `.${c}`).join('')));
    assert.deepEqual(sticking, []);
    // Below the meter, the test recording, then the effects (one column).
    const y = async (/** @type {string} */ sel) => (await page.locator(sel).first().boundingBox())?.y ?? -1;
    assert.ok(await y('[data-role="audio-meter"]') < await y('#set-afx-test'));
    // The keyboard reaches Record, the takes' Play and the Volume.
    const reached = new Set();
    for (let i = 0; i < 80 && reached.size < 3; i++) {
      await page.keyboard.press('Tab');
      const role = await page.evaluate(() => {
        let e = document.activeElement;
        while (e?.shadowRoot?.activeElement) e = e.shadowRoot.activeElement;
        return e?.closest('[data-role]')?.getAttribute('data-role') ?? '';
      });
      if (['afx-test-record', 'afx-volume', 'afx-noise-choice'].includes(role)) reached.add(role);
    }
    assert.deepEqual([...reached].sort(), ['afx-noise-choice', 'afx-test-record', 'afx-volume']);
    assert.deepEqual(problems, []);
    await context.close();
  });
});
