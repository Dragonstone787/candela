// The fan test run on the Cooling page: "Test fans…" asks which, says why some
// can't be tested, shows the run with Cancel in reach and tells the service it is
// still there; closing the dialog or leaving the page ends it. What was measured
// lets speeds be shown and set in rpm, and speeds to skip are set in Advanced.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { reply, skipReason, start, unnamedControls } from './harness.js';
import { liveService, pretend, real, shows } from './site-service.js';

const skip = await skipReason();

const MEASURED = { at: 1798075004, controller: 'UNI HUB SL-INF', fans: 3, points: [[24, 500], [30, 640], [50, 1060], [100, 2100]], stops_below: 24, starts_at: 30 };
const POINTS = [[40, 35], [60, 45], [75, 70], [85, 100]];

/** A PC with a hub's two ports, a pump and a channel that reports no speed; the test run as the service plays it. */
function pc() {
  const channel = (/** @type {string} */ device, /** @type {string} */ id, /** @type {string} */ name, /** @type {any} */ more = {}) => ({
    device, channel: id, name, device_name: device, kind: id === 'pump' ? 'pump' : 'fan', rpm: 1060, duty: 50, state: 'ok', has_rpm: true, fans: 3, temp: 45,
    limits: { min_duty: 0, max_duty: 100, can_stop: true, can_hand_back: true }, measured: null, no_test: null, off: null,
    config: { mode: 'fixed', duty: 50, curve: null, sensor: 'gpu.temp', sensors: ['gpu.temp'], points: POINTS, smooth: true, response_s: 2, hysteresis: 2, preset: 'balanced', skip: [] }, ...more,
  });
  /** @type {any} */
  const fans = {
    channels: [
      channel('hub', 'port1', 'Port 1'), channel('hub', 'port2', 'Port 2', { no_test: 'mode' }),
      channel('aio', 'pump', 'Pump'), channel('board', 'chassis', 'Chassis', { has_rpm: false, rpm: null, no_test: 'no_rpm' }),
    ],
    curves: [], presets: [], sensors: [{ id: 'gpu.temp', name: 'GPU', unit: '°C', value: 45 }], test: null,
  };
  const s = {
    fans,
    /** What was asked of the service, in order: 'start', 'keep', 'stop', 'forget'. @type {string[]} */ asked: [],
    /** @type {any[]} */ started: [],
    /** @type {any[]} */ puts: [],
    /** @type {any} */ refuse: null,
    /** Ends the run as the service does. @param {any} ended */
    end(ended) {
      for (const c of fans.test.channels) if (c.state === 'running' || c.state === 'waiting') { c.state = 'left'; }
      Object.assign(fans.test, { running: false, ended });
    },
    /** The channel under test is measured, the next begins. */
    next() {
      const i = fans.test.channels.findIndex((/** @type {any} */ c) => c.state === 'running');
      Object.assign(fans.test.channels[i], { state: 'done', measured: MEASURED });
      fans.channels.find((/** @type {any} */ c) => c.channel === fans.test.channels[i].channel).measured = { ...MEASURED, fits: true };
      const then = fans.test.channels[i + 1];
      if (then) Object.assign(then, { state: 'running', step: 'down', duty: 100, rpm: 3500, progress: 0 }); else Object.assign(fans.test, { running: false, ended: { how: 'done' } });
    },
    api: /** @type {Record<string, unknown>} */ ({}),
  };
  s.api = pretend({
    '/api/fans': () => fans,
    'POST /api/fans/test': (/** @type {any} */ { body }) => {
      s.asked.push('start');
      s.started.push(body);
      if (s.refuse) return reply(400, { error: s.refuse });
      fans.test = {
        id: 7, running: true, ended: null, temps: [{ part: 'gpu', temp: 45.2, limit: 80 }, { part: 'coolant', temp: 31, limit: 50 }],
        channels: body.channels.map((/** @type {any} */ c, /** @type {number} */ i) => ({
          ...c, name: fans.channels.find((/** @type {any} */ x) => x.channel === c.channel).name, device_name: c.device,
          ...(i ? { state: 'waiting' } : { state: 'running', step: 'down', duty: 60, rpm: 1268, progress: 30 }),
        })),
      };
      return fans.test;
    },
    'POST /api/fans/test/keep': (/** @type {any} */ { body }) => { s.asked.push('keep'); assert.deepEqual(body, { id: 7 }); return fans.test; },
    'POST /api/fans/test/stop': () => { s.asked.push('stop'); s.end({ how: 'stopped' }); return fans.test; },
    'DELETE /api/fans/hub/port1/measured': () => { s.asked.push('forget'); fans.channels[0].measured = null; return { ok: true }; },
    'PUT /api/fans/hub/port1': (/** @type {any} */ { body }) => {
      s.puts.push(body);
      Object.assign(fans.channels[0].config, body, body.skip === null ? { skip: [] } : {});
      return fans.channels[0];
    },
    '/api/history': { from: 0, to: 0, step_s: 2, t: [], readings: [] },
    '/api/devices': [],
  });
  return s;
}

/** @param {() => boolean} ok @param {string} what */
async function soon(ok, what) {
  for (let i = 0; i < 60; i++) { if (ok()) return; await new Promise((r) => { setTimeout(r, 100); }); }
  assert.fail(what);
}

describe('Cooling: the fan test run', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(async () => { await h?.close(); });

  /** @param {ReturnType<typeof pc>} s @param {{ hash?: string, width?: number, height?: number }} [o] */
  async function open(s, { hash = '#/cooling', width = 1280, height = 900 } = {}) {
    const p = await h.page({ width, height, api: s.api });
    const live = await liveService(p.page);
    await p.page.goto(`${h.url}/${hash}`);
    await shows(p.page, 'cooling');
    await p.page.waitForSelector('cd-channel-row');
    return { ...p, live };
  }

  test('asks which, runs with Cancel in reach, and shows what came out', async () => {
    const s = pc();
    const { page, problems, context } = await open(s);
    await page.click('[data-role="test-fans"]');
    const box = page.locator('dialog[open]');
    await box.waitFor();
    const rows = await box.locator('li').evaluateAll((ls) => ls.map((l) => [/** @type {any} */ (l.querySelector('cd-checkbox')).label, /** @type {any} */ (l.querySelector('cd-checkbox')).checked, l.querySelector('.fan-test-state')?.textContent ?? '']));
    assert.deepEqual(rows, [['Port 1', true, ''], ['Port 2', false, 'Choose a mode first'], ['Pump', true, ''], ['Chassis', false, 'Reports no speed']]);
    assert.equal(await box.locator('li input:disabled').count(), 2);
    assert.match(await box.innerText(), /About 4 minutes/);
    assert.deepEqual(await unnamedControls(page), []);
    // None ticked: nothing to start.
    for (const n of [0, 2]) await box.locator('li').nth(n).locator('label').click();
    assert.equal(await box.locator('[data-role="test-start"] button').isDisabled(), true);
    for (const n of [0, 2]) await box.locator('li').nth(n).locator('label').click();
    assert.deepEqual(s.asked, [], 'started by the click only');
    await box.locator('[data-role="test-start"]').click();
    await box.locator('cd-progress').waitFor();
    assert.deepEqual(s.started, [{ channels: [{ device: 'hub', channel: 'port1' }, { device: 'aio', channel: 'pump' }] }]);
    let text = await box.innerText();
    assert.match(text, /Port 1 \(1 of 2\)/);
    assert.match(text, /60 %: 1,268 rpm/);
    assert.match(text, /Graphics card 45 °C \(ends at 80 °C\)/);
    assert.match(text, /Coolant 31 °C \(ends at 50 °C\)/);
    assert.equal(await page.evaluate(() => document.activeElement?.textContent?.trim()), 'Cancel', 'the focus is on Cancel');
    // The page says it is there, and takes the run's state from the answer.
    await soon(() => s.asked.filter((a) => a === 'keep').length >= 2, 'kept');
    s.next();
    await box.locator('li[data-state="done"]').first().waitFor();
    text = await box.innerText();
    assert.match(text, /500–2,100 rpm, stops below 24 %, starts at 30 %/);
    assert.match(text, /Pump \(2 of 2\)/);
    s.next();
    await box.getByRole('button', { name: 'Close' }).nth(1).waitFor();
    assert.equal(await box.locator('cd-progress').count(), 0);
    assert.equal(await box.locator('li[data-state="done"]').count(), 2);
    await box.locator('[data-role="test-cancel"]').click();
    await page.waitForFunction(() => !document.querySelector('dialog[open]'));
    assert.ok(!s.asked.includes('stop'), 'nothing to stop any more');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('Cancel ends it and says so; a refusal is shown; an end by itself says why', async () => {
    const s = pc();
    const { page, problems, context } = await open(s);
    const box = page.locator('dialog[open]');
    await page.click('[data-role="test-fans"]');
    s.refuse = 'too warm now: let the PC cool down first';
    await box.locator('[data-role="test-start"]').click();
    await box.locator('cd-note[tone="bad"]').waitFor();
    assert.match(await box.innerText(), /too warm now/);
    s.refuse = null;
    await box.locator('[data-role="test-start"]').click();
    await box.locator('cd-progress').waitFor();
    await box.locator('[data-role="test-cancel"]').click();
    await box.locator('.fan-test-end cd-note').waitFor();
    assert.match(await box.innerText(), /Cancelled\. The fans run on their settings again\./);
    assert.equal(await box.locator('li[data-state="left"]').count(), 2);
    assert.equal(s.asked.at(-1), 'stop');
    await box.locator('[data-role="test-cancel"]').click();
    await page.waitForFunction(() => !document.querySelector('dialog[open]'));
    // The next one: too hot, says the service.
    await page.click('[data-role="test-fans"]');
    await box.locator('[data-role="test-start"]').click();
    await box.locator('cd-progress').waitFor();
    s.end({ how: 'hot', what: ['gpu', 80.4] });
    await box.locator('.fan-test-end cd-note').waitFor();
    assert.match(await box.innerText(), /Ended: Graphics card at 80 °C\. The fans run on their settings again\./);
    assert.deepEqual(real(problems).filter((p) => !/400/.test(p)), []);
    await context.close();
  });

  test('without the CPU temperature no fan can be tested, and it says where that is; one that hangs ends the run', async () => {
    const s = pc();
    for (const c of s.fans.channels.slice(0, 2)) c.no_test = 'no_cpu';
    const { page, problems, context } = await open(s);
    const box = page.locator('dialog[open]');
    await page.click('[data-role="test-fans"]');
    await box.waitFor();
    const says = await box.locator('li').evaluateAll((ls) => ls.map((l) => l.querySelector('.fan-test-state')?.textContent ?? ''));
    assert.deepEqual(says, ['No CPU temperature: see Settings › This PC', 'No CPU temperature: see Settings › This PC', '', 'Reports no speed']);
    await box.locator('[data-role="test-start"]').click();
    await box.locator('cd-progress').waitFor();
    s.end({ how: 'frozen' });
    await box.locator('.fan-test-end cd-note').waitFor();
    assert.match(await box.innerText(), /Ended: the CPU temperature stopped changing\. The fans run on their settings again\./);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('Escape and leaving the page end the run', async () => {
    const s = pc();
    const { page, problems, context } = await open(s);
    const box = page.locator('dialog[open]');
    for (const leave of [() => page.keyboard.press('Escape'), () => page.evaluate(() => { location.hash = '#/devices'; })]) {
      s.asked.length = 0;
      await page.click('[data-role="test-fans"]');
      await box.locator('[data-role="test-start"]').click();
      await box.locator('cd-progress').waitFor();
      await leave();
      await soon(() => s.asked.includes('stop'), 'stopped');
      await page.waitForFunction(() => !document.querySelector('dialog[open]'));
      // Nobody keeps it any more.
      const n = s.asked.length;
      await page.waitForTimeout(2500);
      assert.equal(s.asked.length, n, s.asked.join());
    }
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a run of another window is shown, not kept nor ended by closing', async () => {
    const s = pc();
    s.fans.test = { id: 3, running: true, ended: null, temps: [], channels: [{ device: 'hub', channel: 'port1', name: 'Port 1', device_name: 'hub', state: 'running', step: 'start', duty: 27, rpm: 0, progress: 90 }] };
    const { page, problems, context } = await open(s);
    const box = page.locator('dialog[open]');
    await page.click('[data-role="test-fans"]');
    await box.locator('cd-progress').waitFor();
    assert.match(await box.innerText(), /Starting it from standstill, 27 %: 0 rpm/);
    await page.waitForTimeout(2500);
    await page.keyboard.press('Escape');
    await page.waitForFunction(() => !document.querySelector('dialog[open]'));
    assert.deepEqual(s.asked, []);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a measured fan: its speed set in rpm, saved in percent; forgotten again', async () => {
    const s = pc();
    s.fans.channels[0].measured = { ...MEASURED, fits: true };
    const { page, problems, context } = await open(s, { hash: '#/cooling/hub/port1' });
    const unit = page.locator('[data-role="speed-unit"]');
    await unit.waitFor();
    const field = page.locator('.fan-main .fader input.num');
    assert.equal(await field.inputValue(), '50');
    await unit.locator('label', { hasText: 'rpm' }).click();
    await page.waitForFunction(() => /** @type {any} */ (document.querySelector('.fan-main .fader input.num')).value === '1060');
    assert.equal(await page.evaluate(() => /** @type {any} */ (document.activeElement).value), 'rpm', 'the focus stays on the choice');
    await field.fill('1580');
    await field.press('Enter');
    await soon(() => s.puts.length > 0, 'saved');
    assert.deepEqual(s.puts[0], { mode: 'fixed', duty: 75 });
    // A speed it can't turn at becomes one it can.
    await field.fill('400');
    await field.press('Enter');
    assert.equal(await field.inputValue(), '500');
    await soon(() => s.puts.length > 1, 'saved');
    assert.deepEqual(s.puts[1], { mode: 'fixed', duty: 24 });
    // Its measurement in Advanced, with a test of this one alone; forgotten: percent again.
    await page.click('.fan-adv > summary');
    assert.equal(await page.locator('[data-role="measured"]').innerText(), '500–2,100 rpm, stops below 24 %, starts at 30 %');
    await page.click('[data-role="fan-test"]');
    const box = page.locator('dialog[open]');
    await box.waitFor();
    assert.equal(await box.locator('li').count(), 1);
    await page.keyboard.press('Escape');
    await page.waitForFunction(() => !document.querySelector('dialog[open]'));
    await page.getByRole('button', { name: 'Forget the measured speeds of Port 1' }).click();
    await soon(() => s.asked.includes('forget'), 'forgotten');
    await page.waitForFunction(() => !document.querySelector('[data-role="speed-unit"]'));
    assert.equal(await field.inputValue(), '24');
    assert.equal(await page.locator('.fan-adv').getAttribute('open'), '', 'Advanced stays open');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a curve in rpm: its axis, its point and its limit; the points stay in percent', async () => {
    const s = pc();
    Object.assign(s.fans.channels[0], { measured: { ...MEASURED, fits: true } });
    s.fans.channels[0].config.mode = 'curve';
    const { page, problems, context } = await open(s, { hash: '#/cooling/hub/port1' });
    await page.locator('[data-role="speed-unit"]').waitFor();
    assert.match(await page.locator('.c-band-text').textContent() || '', /fan stops below 24 %/);
    const dot = page.locator('.curve-svg .c-pt').first();
    await dot.focus();
    await page.keyboard.press('ArrowUp');
    await page.locator('[data-role="speed-unit"] label', { hasText: 'rpm' }).click();
    await page.waitForFunction(() => document.querySelector('.curve-svg .c-band-text')?.textContent?.includes('rpm'));
    // The edit not applied yet is still there: 36 %.
    assert.deepEqual(await page.locator('.curve-svg .c-grid text[text-anchor="end"]').allTextContents(), ['0', '520', '1060', '1580', '2100']);
    assert.match(await page.locator('.c-band-text').textContent() || '', /fan stops below 500 rpm/);
    assert.equal(await dot.getAttribute('aria-valuetext'), '40 °C, 770 rpm');
    await dot.focus();
    const speed = page.locator('.curve-fields input').nth(1);
    assert.equal(await speed.inputValue(), '770');
    await speed.fill('1060');
    await speed.press('Enter');
    await page.getByRole('button', { name: 'Apply', exact: true }).click();
    await soon(() => s.puts.length > 0, 'applied');
    assert.deepEqual(s.puts[0].points, [[40, 50], [60, 45], [75, 70], [85, 100]]);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('speeds to skip: added around the speed now, changed, taken away', async () => {
    const s = pc();
    const { page, problems, context } = await open(s, { hash: '#/cooling/hub/port1' });
    await page.click('.fan-adv > summary');
    await page.click('[data-role="add-skip"]');
    await soon(() => s.puts.length === 1, 'added');
    assert.deepEqual(s.puts[0], { skip: [[47, 53]] });
    const from = page.getByRole('spinbutton', { name: 'Port 1: skip from, in %' });
    assert.equal(await from.inputValue(), '47');
    await from.fill('40');
    await from.press('Enter');
    await soon(() => s.puts.length === 2, 'changed');
    assert.deepEqual(s.puts[1], { skip: [[40, 53]] });
    await page.getByRole('button', { name: 'Don’t skip 40 to 53 %' }).click();
    await soon(() => s.puts.length === 3, 'gone');
    assert.deepEqual(s.puts[2], { skip: null });
    await from.waitFor({ state: 'detached' });
    assert.deepEqual(await unnamedControls(page), []);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('390 px: the dialog fits, with Cancel on the screen', async () => {
    const s = pc();
    for (let i = 3; i < 12; i++) s.fans.channels.push({ ...structuredClone(s.fans.channels[0]), device: 'more', channel: `f${i}`, name: `Radiator top fan ${i}` });
    const { page, problems, context } = await open(s, { width: 390, height: 700 });
    await page.click('[data-role="test-fans"]');
    const box = page.locator('dialog[open]');
    const fits = async () => {
      const b = await box.locator('[data-role="test-cancel"]').boundingBox();
      assert.ok(b && b.y + b.height <= 700 && b.x >= 0 && b.x + b.width <= 390, `Cancel on the screen: ${JSON.stringify(b)}`);
      assert.equal(await page.evaluate(() => { const d = /** @type {HTMLElement} */ (document.querySelector('dialog[open] .dlg-body')); return d.scrollWidth - d.clientWidth; }), 0);
    };
    await box.waitFor();
    await fits();
    await box.locator('[data-role="test-start"]').click();
    await box.locator('cd-progress').waitFor();
    await fits();
    assert.deepEqual(real(problems), []);
    await context.close();
  });
});
