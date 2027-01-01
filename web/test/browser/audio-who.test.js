// A microphone's "Who hears this" and "Set up by measuring" on the Audio page
// in a browser: who records from the microphone, through its effects or
// around them, and who records from another input instead; a chat program's
// hint, dismissed for good in this browser; nothing under the list moves as
// programs come and go. Measuring: in Simple only; the room, then the voice,
// then the result before anything changes, nothing moving or changing size
// meanwhile; Apply sends one change (the gain too) and its Undo takes it back
// whole; Cancel forgets it; a Wave:3's dial and a voice too close to the room
// say what to do instead. The pretend service is settings-service.js's.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { skipReason, start, until } from './harness.js';
import { changes, service } from './settings-service.js';

const skip = await skipReason();
const BOOT = '/test/browser/audio-boot.js';

/** The Wave:3 with its effects on and Candela's plugin running on it. */
function withMic() {
  const s = service({ settings: { optional_modules: ['micfx'] } });
  const m = s.state.micfx.microphones[0];
  m.enabled = true;
  m.plugin = { ...m.plugin, state: 'running', added: true, slot: 'endpoint', processing: true };
  s.state.devices.levels['input:wave3'] = 0;
  return { ...s, m };
}

const DISCORD = { exe: 'Discord.exe', name: 'Discord', icon: null, through: 'effects', chat: true };
const OBS = { exe: 'obs64.exe', name: 'OBS Studio', icon: null, through: 'around', chat: false };
const ZOOM = { exe: 'Zoom.exe', name: 'Zoom', icon: null, chat: true, input: 'cable', input_name: 'Wave Link Stream', plugin: 'can_add', plugin_why: null, via: null };

/** @param {import('playwright-core').Page} page @param {string} base */
async function openMic(page, base) {
  await page.goto(`${base}/#/audio/devices/wave3`);
  await page.locator('.au-panel[data-device="wave3"] .afx-window').waitFor({ timeout: 8000 });
  await page.locator('[data-role="afx-who"]').waitFor({ timeout: 5000 });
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

/** Notes where the parts matched are, to compare later (`moved`). @param {import('playwright-core').Page} page @param {string} sel */
const mark = (page, sel) => page.evaluate((s) => {
  /** @type {any} */ (window).__boxes = new Map([...document.querySelectorAll(s)]
    .filter((e) => !e.closest('.audio-level, .tk-playhead, .tk-progress, .ms-progress, cd-toast'))
    .map((e) => [e, e.getBoundingClientRect().toJSON()]));
}, sel);

/** The parts noted that are still there and moved or changed size (a leaf's width may change: its words). @param {import('playwright-core').Page} page */
const moved = (page) => page.evaluate(() => {
  /** @type {string[]} */
  const out = [];
  const boxes = /** @type {Map<Element, DOMRect>} */ (/** @type {any} */ (window).__boxes);
  const name = (/** @type {Element} */ e) => `${e.tagName.toLowerCase()}${e.getAttribute('data-role') ? `[${e.getAttribute('data-role')}]` : ''}.${[...e.classList].join('.')}`;
  for (const [e, a] of boxes) {
    if (!e.isConnected) continue;
    const b = e.getBoundingClientRect();
    const keys = /** @type {const} */ (e.childElementCount ? ['x', 'y', 'width', 'height'] : ['x', 'y', 'height']);
    const off = keys.filter((k) => Math.abs(a[k] - b[k]) > 0.5);
    if (off.length) out.push(`${name(e)} ${off.map((k) => `${k} ${a[k].toFixed(1)}→${b[k].toFixed(1)}`).join(' ')}`);
  }
  return out;
});

describe('Audio › who hears a microphone, and setting it up by measuring', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: BOOT }); });
  after(() => h?.close());

  for (const mode of /** @type {const} */ (['simple', 'advanced'])) {
    test(`who records, through the effects or around them, and elsewhere; the list keeps its size as programs come and go (${mode})`, async () => {
      const { api, state } = withMic();
      const { page, problems, context } = await h.page({ width: 1280, height: 900, api, stored: { 'audio.effects-view': mode } });
      await openMic(page, h.url);
      const who = page.locator('[data-role="afx-who"]');
      await until(page, () => /No program records from this microphone now\./.test(document.querySelector('[data-role="afx-who"]')?.textContent ?? ''), undefined, 5000);
      await who.scrollIntoViewIfNeeded();
      await mark(page, '#set-afx-who, #set-afx-who ~ *, .wh-list');
      // Three programs: Discord through the effects, OBS around them, Zoom on Wave Link's input.
      state.listeners.wave3 = { programs: [DISCORD, OBS], elsewhere: [ZOOM] };
      await until(page, () => document.querySelectorAll('[data-role="afx-who-program"]').length === 2, undefined, 5000);
      assert.deepEqual(await moved(page), [], 'the list keeps its size');
      const rows = who.locator('[data-role="afx-who-program"]');
      assert.match(await text(rows.nth(0)), /^D Discord It records through Candela’s effects\. Gets the effects$/);
      assert.match(await text(rows.nth(1)), /^OS OBS Studio .*exclusive mode.* Goes around them$/);
      assert.match(await text(who.locator('[data-role="afx-who-elsewhere"]')),
        /^Z Zoom on Wave Link Stream Choose Microphone \(Wave:3\) in Zoom to give it the effects, or add Candela’s plugin to Wave Link Stream on its own page\. Not these effects$/);
      assert.match(await text(who.locator('[data-role="afx-who-hint"]')), /^Discord gets Candela’s effects: turn off its own noise suppression, echo cancellation and automatic gain, and set its input volume back to its default\. Got it$/);
      // Many programs: the list scrolls, its size stays.
      state.listeners.wave3 = { programs: [DISCORD, OBS, ...['a', 'b', 'c', 'd'].map((x) => ({ ...OBS, exe: `${x}.exe`, name: x.toUpperCase() }))], elsewhere: [ZOOM] };
      await until(page, () => document.querySelectorAll('[data-role="afx-who-program"]').length === 6, undefined, 5000);
      assert.deepEqual(await moved(page), [], 'with seven rows');
      // Room for six rows; names and the hint in full.
      assert.equal(await page.locator('.wh-list').evaluate((ul) => ul.clientHeight >= 6 * 52 && ul.scrollHeight > ul.clientHeight), true, 'room for six rows, then it scrolls');
      assert.equal(await page.locator('.wh-name, .wh-hint > small').evaluateAll((els) => els.every((el) => el.scrollWidth <= el.clientWidth + 1)), true, 'nothing cut');
      // Nobody again.
      state.listeners.wave3 = { programs: [], elsewhere: [] };
      await until(page, () => !!document.querySelector('[data-role="afx-who-empty"]'), undefined, 5000);
      assert.deepEqual(await moved(page), [], 'with none');
      assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth), true, 'nothing sticks out');
      assert.deepEqual(problems, []);
      await context.close();
    });
  }

  test('a microphone muted in Windows: said first, as nobody hears it', async () => {
    const { api, state } = withMic();
    state.listeners.wave3 = { programs: [DISCORD] };
    const mic = state.micfx.microphones.find((/** @type {any} */ d) => d.id === 'wave3');
    mic.muted = true;
    const { page, problems, context } = await h.page({ width: 1280, height: 900, api });
    await openMic(page, h.url);
    const muted = page.locator('[data-role="afx-who-muted"]');
    await muted.waitFor({ timeout: 5000 });
    assert.equal(await text(muted), 'Muted in Windows: no program hears this microphone until it is unmuted.');
    assert.equal(await muted.evaluate((x) => x.classList.contains('settings-warn')), true);
    // Hold to talk mutes it while its key is up: said calmly, as it is meant so.
    mic.hold_to_talk = true;
    const held = page.locator('[data-role="afx-who-held"]');
    await held.waitFor({ timeout: 5000 });
    assert.equal(await text(held), 'Hold to talk: programs hear this microphone only while you hold the key.');
    assert.equal(await muted.count(), 0);
    mic.hold_to_talk = false;
    mic.muted = false;
    await until(page, () => !document.querySelector('[data-role="afx-who-muted"], [data-role="afx-who-held"]'), undefined, 5000);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('a chat program’s hint is dismissed for good in this browser', async () => {
    const { api, state } = withMic();
    state.listeners.wave3 = { programs: [DISCORD] };
    const { page, problems, context } = await h.page({ width: 1280, height: 900, api });
    await openMic(page, h.url);
    const hint = page.locator('[data-role="afx-who-hint"]');
    await hint.waitFor({ timeout: 5000 });
    await hint.locator('cd-button button').click();
    await until(page, () => !document.querySelector('[data-role="afx-who-hint"]'));
    assert.deepEqual(await page.evaluate(() => JSON.parse(localStorage.getItem('candela.audio.chat-hint-dismissed') ?? 'null')), ['discord.exe']);
    await page.reload();
    await openMic(page, h.url);
    await until(page, () => document.querySelectorAll('[data-role="afx-who-program"]').length === 1, undefined, 5000);
    assert.equal(await hint.count(), 0);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('measuring: in Simple only; the room, the voice, then the result before anything changes, nothing moving meanwhile; Apply is one change its Undo takes back whole; Cancel forgets it', async () => {
    const { api, state, m } = withMic();
    const { page, problems, context, calls } = await h.page({ width: 1280, height: 900, api, stored: { 'audio.effects-view': 'advanced' } });
    await openMic(page, h.url);
    await page.waitForTimeout(600);
    assert.equal(await page.locator('[data-role="afx-measure"]').count(), 0, 'not in Advanced');
    await page.locator('cd-segmented[data-role="afx-mode"]').getByRole('radio', { name: 'Simple' }).check();
    const card = page.locator('[data-role="afx-measure"]');
    await card.waitFor({ timeout: 5000 });
    assert.equal(await text(card.locator('[data-role="afx-measure-state"]')),
      'Quiet for 4 s, then talk for 6 s. For those ten seconds, programs recording this microphone hear it without effects.');
    // Its whole sentence shows, on the two lines it has from the start.
    assert.equal(await card.locator('[data-role="afx-measure-state"]').evaluate((el) => el.scrollHeight <= el.clientHeight + 1 && el.clientHeight > 30), true, 'not cut');
    assert.equal(await card.locator('cd-button[data-role="afx-measure-apply"]').getAttribute('disabled'), '');
    // Measure in view first, so clicking it scrolls nothing.
    await card.locator('cd-button[data-role="afx-measure-start"] button').scrollIntoViewIfNeeded();
    await mark(page, '.au-page *');
    // The service moves one step at each ask; held at each step so each is seen.
    const get = /** @type {(o: any) => any} */ (api['GET /api/micfx/measure']);
    let hold = false;
    api['GET /api/micfx/measure'] = (/** @type {any} */ o) => (hold ? { ...state.measure } : get(o));
    hold = true;
    await card.locator('cd-button[data-role="afx-measure-start"] button').click();
    await until(page, () => document.querySelector('[data-role="afx-measure"]')?.getAttribute('data-state') === 'quiet', undefined, 5000);
    assert.match(await text(card.locator('[data-role="afx-measure-state"]')), /^Stay quiet… 3 s$/);
    assert.deepEqual(await moved(page), [], 'quiet');
    Object.assign(state.measure, { state: 'voice', elapsed_ms: 3000, phase_ms: 6000 });
    await until(page, () => document.querySelector('[data-role="afx-measure"]')?.getAttribute('data-state') === 'voice', undefined, 5000);
    assert.match(await text(card.locator('[data-role="afx-measure-state"]')), /^Talk normally, as in a call… 3 s$/);
    assert.deepEqual(await moved(page), [], 'voice');
    hold = false;
    await until(page, () => document.querySelector('[data-role="afx-measure"]')?.getAttribute('data-state') === 'done', undefined, 5000);
    assert.deepEqual(await moved(page), [], 'the result');
    assert.equal(await text(card.locator('[data-role="afx-measure-state"]')), 'Room −56.2 dB · voice peaks −27 dB · 23 dB apart (before any effect)');
    assert.deepEqual(await card.locator('.ms-row dd').allInnerTexts(), ['Its level in Windows to +15 dB (now 0 dB).', 'Automatic, aiming at −20 dB', 'Medium', 'Off: noise removal quiets the pauses']);
    assert.equal(changes(calls).filter((c) => c.startsWith('PATCH')).length, 0, 'nothing changed before Apply');

    // Apply: one change.
    const was = structuredClone(m.settings);
    await card.locator('cd-button[data-role="afx-measure-apply"] button').click();
    await settled(() => state.micGain.wave3 === 15);
    assert.equal(changes(calls).at(-1), `PATCH /api/micfx ${JSON.stringify({ microphone: 'wave3', ...state.measureResult.apply })}`);
    assert.deepEqual([m.settings.input_gain.auto, m.settings.gate.on], [true, false]);
    await until(page, () => /^Applied/.test(document.querySelector('[data-role="afx-measure-state"]')?.textContent?.trim() ?? ''), undefined, 5000);
    assert.equal(await card.locator('cd-button[data-role="afx-measure-apply"]').getAttribute('disabled'), '');
    // Its Undo: the settings and the gain as they were.
    await page.locator('cd-toast:not(.out)', { hasText: 'Set up from the measurement' }).getByRole('button', { name: 'Undo' }).click();
    await settled(() => state.micGain.wave3 === 0);
    assert.deepEqual(m.settings, was);
    assert.equal(changes(calls).filter((c) => c.startsWith('PATCH')).length, 2, 'one change, one Undo');

    // Cancel forgets the result.
    await card.locator('cd-button[data-role="afx-measure-cancel"] button').click();
    await settled(() => calls.some((c) => c.method === 'DELETE' && c.path === '/api/micfx/measure'));
    await until(page, () => document.querySelector('[data-role="afx-measure"]')?.getAttribute('data-state') === 'idle', undefined, 5000);
    assert.deepEqual(problems, []);
    await context.close();
  });

  test('a Wave:3’s gain follows its dial: the advice says which way, and Apply leaves it; a voice too close to the room has no Apply', async () => {
    const { api, state } = withMic();
    state.measureResult = {
      ...state.measureResult,
      advice: { ...state.measureResult.advice, gain_to_db: null },
      gain: { place: 'dial', name: 'Wave:3', now_db: null, min_db: null, max_db: null },
      apply: { ...state.measureResult.apply, microphone_gain_db: null },
    };
    const { page, problems, context, calls } = await h.page({ width: 1280, height: 900, api });
    await openMic(page, h.url);
    const card = page.locator('[data-role="afx-measure"]');
    await card.locator('cd-button[data-role="afx-measure-start"] button').click();
    await until(page, () => document.querySelector('[data-role="afx-measure"]')?.getAttribute('data-state') === 'done', undefined, 5000);
    assert.equal(await text(card.locator('.ms-row[data-key="gain"] dd')), 'Turn Wave:3’s gain dial up, about 15 dB: Candela doesn’t set it.');
    await card.locator('cd-button[data-role="afx-measure-apply"] button').click();
    await settled(() => changes(calls).some((c) => c.startsWith('PATCH')));
    assert.ok(!changes(calls).find((c) => c.startsWith('PATCH'))?.includes('microphone_gain_db'), 'the gain isn’t sent');
    assert.equal(state.micGain.wave3, undefined);

    state.measureResult = { ...state.measureResult, advice: { ...state.measureResult.advice, too_far: true, distance_db: 6.4 } };
    await card.locator('cd-button[data-role="afx-measure-start"] button').click();
    await until(page, () => /no setting fixes that/.test(document.querySelector('[data-role="afx-measure-verdict"]')?.textContent ?? ''), undefined, 5000);
    assert.equal(await card.locator('cd-button[data-role="afx-measure-apply"]').getAttribute('disabled'), '');
    assert.deepEqual(problems, []);
    await context.close();
  });
});
