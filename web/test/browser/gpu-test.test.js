// The GPU stability test's page (pages/gpu-test.js) in the whole website, fed
// with what `candela --demo` answered (test/fixtures/gpu-test-demo.json; a Rust
// test checks the service still answers every field of it): the line that it
// writes nothing to the card (behind Test a card's "?"); the cards, one that can't be tested with why; a
// Quick run started, followed (with its readings over time, or the last minute from
// an older service) and failing with its wrong result marked at its clock and
// voltage; one step for some seconds; the results and the crash
// records with where the card crashed and what the watcher can't read; the
// Modules page's Open button; from 390 to 2560 px in both themes, every control
// named and nothing against the content security policy.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { skipReason, start, unnamedControls, until } from './harness.js';
import { coverageOf, samples } from './gpu-run.js';
import { liveService, pretend, real, shows } from './site-service.js';

const skip = await skipReason();

/** The demo service's answers. */
const DEMO = JSON.parse(readFileSync(new URL('../fixtures/gpu-test-demo.json', import.meta.url), 'utf8'));
/** The kernel log as a Linux service that can't read it has it, with how to allow the journal. */
const HOW = 'Add your user to the systemd-journal group, then log in again.';

/**
 * The service: the status, the runs and the crashes as the demo had them; a run
 * once started (its live view running, then failed); what the page sent.
 * @param {{ installed?: boolean }} [o]
 */
function service({ installed = true } = {}) {
  const state = {
    /** null, 'running' or 'failed'. @type {string | null} */
    live: null,
    runs: DEMO.runs,
    crashes: structuredClone(DEMO.crashes),
  };
  state.crashes.watcher.sources[1] = { ...state.crashes.watcher.sources[1], reading: false, problem: 'this user may read only its own journal, not the kernel’s messages', how_to_allow: HOW };
  /** @type {{ method: string, path: string, body: unknown }[]} */
  const sent = [];
  const live = () => (state.live === 'running' ? DEMO.running.live : state.live === 'failed' ? DEMO.failed.live
    : state.live === 'done' ? { ...DEMO.failed.live, state: 'done' } : null);
  const api = pretend({
    '/api/gpu-test': () => (installed ? { ...DEMO.status, live: live() } : { installed: false, demo: true, cards: [], presets: [], steps: [], watcher: { on: false, reading: false, sources: [] } }),
    '/api/gpu-test/live': () => ({ live: live() }),
    '/api/gpu-test/runs': () => state.runs,
    [`/api/gpu-test/runs/${DEMO.run.id}`]: (/** @type {{ method: string, path: string }} */ c) => {
      if (c.method === 'DELETE') { sent.push({ ...c, body: null }); state.runs = { runs: state.runs.runs.filter((r) => r.id !== DEMO.run.id) }; return { ok: true }; }
      return DEMO.run;
    },
    [`/api/gpu-test/runs/${DEMO.run_failed.id}`]: DEMO.run_failed,
    '/api/gpu-test/crashes': () => state.crashes,
    'POST /api/gpu-test/start': (/** @type {{ method: string, path: string, body: unknown }} */ c) => {
      sent.push({ method: c.method, path: c.path, body: c.body });
      state.live = 'running';
      return { live: DEMO.running.live };
    },
    'POST /api/gpu-test/stop': (/** @type {{ method: string, path: string, body: unknown }} */ c) => {
      sent.push({ method: c.method, path: c.path, body: c.body });
      return { stopping: true };
    },
  });
  /** The run fails: its live view says so while the card cools down; then it is done, and the results have it. */
  const fail = () => { state.live = 'failed'; };
  const done = () => { state.live = 'done'; state.runs = DEMO.runs_after; };
  return { api, state, sent, fail, done };
}

/** Opens the page at `hash` and waits for the test-a-card card. @param {import('playwright-core').Page} page @param {string} base */
async function open(page, base, hash = '#/gpu-test') {
  await page.goto(`${base}/${hash}`);
  await shows(page, 'gpu-test');
}

/** Text with its spaces made one. @param {import('playwright-core').Locator} l */
const text = async (l) => (await l.innerText()).replace(/\s+/g, ' ').trim();

describe('the GPU stability test’s page', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(async () => { await h?.close(); });

  test('its module off: it says so and leads to Modules; nothing else is asked', async () => {
    const { api } = service({ installed: false });
    const { page, problems, context, calls } = await h.page({ api });
    await liveService(page);
    await open(page, h.url);
    const empty = page.locator('cd-gpu-test-page cd-empty');
    await empty.waitFor();
    assert.match(await text(empty), /The GPU stability test is off/);
    assert.equal(await empty.getByRole('link', { name: 'Open Modules' }).getAttribute('href'), '#/modules/gpu_stability');
    assert.deepEqual(calls.filter((c) => c.path.startsWith('/api/gpu-test/')), []);
    assert.equal(await page.title(), 'GPU stability test – Candela');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('the cards, that it writes nothing (behind a "?"), the last result’s voltages and clocks, the results and the crashes', async () => {
    const { api } = service();
    const { page, problems, context } = await h.page({ width: 1280, height: 900, scheme: 'dark', api });
    await liveService(page);
    await open(page, h.url);
    // No note on the page: that it writes nothing, what to close first and how it matched the card are behind Test a card's "?".
    await page.getByRole('button', { name: 'About Test a card' }).click();
    const tip = page.locator('.tip .tip-body');
    await tip.waitFor();
    assert.match(await text(tip), /It writes nothing to your card: .*changes nothing on the card: no clock, voltage, power limit or fan, and no driver setting/);
    assert.match(await text(tip), /Close games and other heavy programs first/);
    assert.match(await text(tip), /Tested on the Vulkan device Demo NVIDIA GPU, matched by its UUID\./);
    await page.keyboard.press('Escape');
    await tip.waitFor({ state: 'detached' });

    // The card that can be tested is chosen; the other says why it can't be.
    const card = page.getByRole('combobox', { name: 'Card' });
    assert.equal(await card.inputValue(), 'demo:gpu0');
    const item = page.locator('cd-gpu-test-page cd-item').first();
    assert.match(await text(item), /Demo NVIDIA GPU/);
    assert.match(await text(item), /Vulkan: Demo NVIDIA GPU/);
    const startButton = page.getByRole('button', { name: 'Start' });
    assert.equal(await startButton.isDisabled(), false);
    assert.deepEqual(await page.getByRole('radiogroup', { name: 'What to run' }).locator('label').allInnerTexts(),
      ['Quick · 5 min', 'Thorough · 28 min', 'One step']);

    // The last result of this card: its clock at each voltage, under load only.
    const chart = page.locator('cd-gpu-test-page > cd-page cd-section cd-clock-chart').first();
    await until(page, () => !!document.querySelector('cd-section cd-clock-chart .kit-cc-m'));
    assert.match(String(await chart.getByRole('slider').getAttribute('aria-label')), /^Voltage and clock, Quick on Demo NVIDIA GPU, .+: Now mostly 1,890–1,905 MHz at 900–912\.5 mV$/);
    const drawn = await chart.evaluate((c) => ({
      marks: c.querySelectorAll('.kit-cc-group .kit-cc-m').length,
      clocks: [...c.querySelectorAll('.kit-cc-grid text[data-anchor="end"]:not(.kit-cc-axis)')].map((x) => Number(String(x.textContent).replace(',', ''))),
    }));
    assert.ok(drawn.marks >= 6 && Math.min(...drawn.clocks) >= 1700, `idle clocks aren’t on the axis: ${JSON.stringify(drawn)}`);

    // The results: newest first, the one on show said.
    const results = page.getByRole('list', { name: 'Results' });
    assert.match(await text(results.locator('cd-item').first()), /Quick on Demo NVIDIA GPU.*On show.*Passed/);

    // The watcher: what it reads, what it can't and how to allow it.
    const watched = page.getByRole('list', { name: 'What Candela watches' });
    await until(page, () => /systemd-journal/.test(document.querySelector('[aria-label="What Candela watches"]')?.textContent ?? ''));
    const journal = watched.locator('cd-item').nth(1);
    assert.match(await text(journal), /Kernel messages in the system journal/);
    assert.match(await text(journal), /Can’t read/);
    assert.match(await text(journal), new RegExp(HOW));
    assert.match(await text(watched.locator('cd-item').nth(2)), /NVIDIA driver error events.*Reading/);

    // A crash: where the card was, its last seconds, the crash's place marked.
    const crash = page.locator('cd-gpu-test-page cd-card').filter({ hasText: 'while War Thunder ran' });
    assert.match(await text(crash), /Crashed at 1,783 MHz, 875 mV, 72 °C, 328 W while War Thunder ran: NVIDIA Xid 79/);
    assert.match(await text(crash), /NVRM: Xid \(PCI:0000:01:00\): 79/);
    const where = crash.locator('cd-clock-chart');
    assert.match(String(await where.getByRole('slider').getAttribute('aria-label')), /^Where it crashed: Now mostly .*; Crashed here: 1,783 MHz at 875 mV$/);
    assert.equal(await where.locator('.kit-cc-pin[data-crash]').count(), 1);
    const rows = crash.getByRole('table', { name: 'The last seconds' }).locator('tbody tr');
    assert.equal(await rows.count(), 12);
    assert.equal(await text(rows.first()), 'at the crash 1,783 MHz 875 mV 72 °C 328 W 92 %');
    assert.equal(await crash.locator('[data-role="repeats"]').count(), 0, 'it came once');
    assert.equal(await page.locator('[data-role="corrected"]').count(), 0, 'none corrected');

    assert.deepEqual(await unnamedControls(page), []);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('corrected hardware errors in one line, and a crash that came again in its own record', async () => {
    const { api, state } = service();
    state.crashes.corrected = { count: 1312, last_ms: state.crashes.crashes[0].at_ms };
    Object.assign(state.crashes.crashes[0], { repeats: 2, last_ms: state.crashes.crashes[0].at_ms + 50_000 });
    const { page, problems, context } = await h.page({ width: 1280, height: 900, api });
    await liveService(page);
    await open(page, h.url);
    const line = page.locator('[data-role="corrected"]');
    await line.waitFor();
    assert.match(await text(line), /Corrected hardware errors.*Last .*1,312/);
    const crash = page.locator('cd-gpu-test-page cd-card').filter({ hasText: 'while War Thunder ran' });
    assert.match(await text(crash.locator('[data-role="repeats"]')), /^3 times within a minute of each other, the last /);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a card that can’t be tested, from its address: why, and no Start', async () => {
    const { api } = service();
    const { page, problems, context } = await h.page({ api });
    await liveService(page);
    await open(page, h.url, '#/gpu-test/demo%3Agpu1');
    const card = page.getByRole('combobox', { name: 'Card' });
    await until(page, () => !!document.querySelector('cd-gpu-test-page cd-select'));
    assert.equal(await card.inputValue(), 'demo:gpu1');
    const item = page.locator('cd-gpu-test-page cd-item[tone="warn"]').first();
    assert.match(await text(item), /Demo AMD GPU.*no Vulkan device matches this card for sure/);
    assert.equal(await page.getByRole('button', { name: 'Start' }).isDisabled(), true);
    // Choosing the other card changes the address.
    await card.selectOption('demo:gpu0');
    await until(page, () => location.hash === '#/gpu-test/demo%3Agpu0');
    assert.equal(await page.getByRole('button', { name: 'Start' }).isDisabled(), false);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a Quick run: started, followed with its trace and steps, then failing with its wrong result in its place', async () => {
    const { api, sent, fail, done } = service();
    const { page, problems, context } = await h.page({ width: 1440, height: 1000, api });
    await liveService(page);
    await open(page, h.url);
    await page.getByRole('button', { name: 'Start' }).click();
    await until(page, () => !!document.querySelector('cd-gpu-test-page cd-progress'));
    assert.deepEqual(sent[0], { method: 'POST', path: '/api/gpu-test/start', body: { card: 'demo:gpu0', preset: 'quick' } });
    const live = page.locator('cd-gpu-test-page cd-card').filter({ has: page.locator('cd-progress') });
    assert.equal(await text(live.locator('.kit-card-title')), 'Quick on Demo NVIDIA GPU');
    assert.equal(await live.locator('cd-progress').getAttribute('label'), 'Step 1 of 10: Warm-up, 12 s of 20 s');
    assert.equal(await live.locator('cd-stat[label="Wrong results"] .kit-stat-num').innerText(), '0');
    assert.equal(await live.getByRole('slider', { name: 'Clock and load' }).count(), 1);
    assert.equal(await live.locator('cd-steps li').count(), 10);
    // The voltages and clocks follow the run.
    await until(page, () => /this run so far/.test(document.querySelector('cd-section cd-clock-chart [role="slider"]')?.getAttribute('aria-label') ?? ''));
    // Stop and Start: only Stop while it runs.
    assert.equal(await page.getByRole('button', { name: 'Start' }).count(), 0);
    assert.equal(await page.getByRole('button', { name: 'Stop' }).count(), 1);

    fail();
    await until(page, () => /1 wrong result/.test(document.querySelector('cd-gpu-test-page cd-note[tone="bad"]')?.textContent ?? ''), undefined, 8000);
    assert.match(String(await page.locator('cd-gpu-test-page cd-progress').getAttribute('label')), /^Cooling down after: Game at 60 fps failed: 1 wrong result$/);
    // The wrong result is in its place already.
    await until(page, () => !!document.querySelector('cd-section cd-clock-chart .kit-cc-pin[data-wrong]'));
    done();
    await until(page, () => /Game at 60 fps failed: 1 wrong result/.test(document.querySelector('cd-section cd-clock-chart')?.closest('cd-section')?.textContent ?? ''), undefined, 8000);
    const plot = page.locator('cd-section cd-clock-chart').first().getByRole('slider');
    assert.match(String(await plot.getAttribute('aria-label')), /; 1 wrong result$/);
    assert.equal(await plot.locator('.kit-cc-pin[data-wrong]').count(), 1);
    // The pointer over it: what it is, and where.
    const bad = await plot.locator('.kit-cc-pin[data-wrong] circle').boundingBox();
    assert.ok(bad);
    await page.mouse.move(bad.x + bad.width / 2, bad.y + bad.height / 2);
    assert.match(await text(plot.locator('.kit-cc-tip')), /^1 wrong result 1,905–1,920 MHz at 900–912\.5 mV$/);
    // The failed step says why; the results have the run, failed.
    const steps = page.locator('cd-section cd-steps').first();
    assert.match(await text(steps), /Game at 60 fps.*Failed: 1 wrong result/);
    assert.match(await text(page.getByRole('list', { name: 'Results' }).locator('cd-item').first()), /Quick on Demo NVIDIA GPU.*Failed/);
    assert.equal(await page.getByRole('button', { name: 'Start' }).count(), 1);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a run with its readings: the run over time in place of the last minute, and its result keeps them', async () => {
    const s = service();
    s.state.live = 'running';
    const id = DEMO.running.live.run_id;
    const run = samples([{ kind: 'stock', text: 'Stock', state: 'now', offset: 0, steps: ['warm_up', 'frames_60', 'heavy', 'power'], each: 25 }], { run: id, card: 'demo:gpu0', pins: false });
    const ended = { ...DEMO.run, id, coverage: coverageOf(run) };
    const api = { ...s.api, '/api/gpu-test/samples': (/** @type {any} */ c) => ({ ...run, points: run.points.filter((p) => p.at > Number(c.query.get('since') ?? 0)) }), [`/api/gpu-test/runs/${id}`]: ended };
    const { page, problems, context } = await h.page({ width: 1440, height: 1000, api });
    await liveService(page);
    await open(page, h.url);
    await until(page, () => !!document.querySelector('cd-gpu-test-page cd-run-charts [role="slider"]'));
    const live = page.locator('cd-gpu-test-page cd-card').filter({ has: page.locator('cd-progress') });
    assert.equal(await live.locator('cd-graph').count(), 0);
    // No pin is read on this card: three charts; the step by its name.
    assert.deepEqual((await live.locator('.kit-rc-head').allInnerTexts()).map((x) => x.split(/\s/)[0]), ['Power', 'Core', 'GPU']);
    // What the charts say isn't said twice.
    assert.deepEqual(await live.locator('cd-stat').evaluateAll((l) => l.map((x) => x.getAttribute('label'))), ['Voltage', 'Temperature', 'Wrong results', 'The test’s work']);
    const chart = page.locator('cd-section cd-clock-chart').first().getByRole('slider');
    assert.match(String(await chart.getAttribute('aria-label')), /: Stock mostly 2,820 MHz at 1,045 mV$/);
    // Ended: the result shows its readings, as long as the service has them.
    s.state.runs = { runs: [{ ...DEMO.runs.runs[0], id }, ...DEMO.runs.runs] };
    s.state.live = 'done';
    await until(page, () => /^Voltage and clock, Quick on Demo NVIDIA GPU, (?!this).*: Stock mostly/.test(document.querySelector('cd-section cd-clock-chart [role="slider"]')?.getAttribute('aria-label') ?? ''), undefined, 8000);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('one step for some seconds', async () => {
    const { api, sent } = service();
    const { page, problems, context } = await h.page({ api });
    await liveService(page);
    await open(page, h.url);
    await page.getByRole('radio', { name: 'One step' }).click();
    const step = page.getByRole('combobox', { name: 'Step' });
    await step.waitFor();
    await step.selectOption('frames_144');
    const seconds = page.getByRole('spinbutton', { name: 'Seconds' });
    await seconds.fill('45');
    await seconds.press('Enter');
    await page.getByRole('button', { name: 'Start' }).click();
    await until(page, () => !!document.querySelector('cd-gpu-test-page cd-progress'));
    assert.deepEqual(sent[0].body, { card: 'demo:gpu0', step: 'frames_144', seconds: 45 });
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a result is deleted after asking', async () => {
    const { api, sent } = service();
    const { page, problems, context } = await h.page({ api });
    await liveService(page);
    await open(page, h.url);
    const del = page.locator('cd-section').filter({ has: page.locator('cd-clock-chart') }).first().getByRole('button', { name: /^Delete/ });
    await del.waitFor();
    await del.click();
    await page.getByRole('dialog').getByRole('button', { name: 'Delete' }).click();
    await until(page, () => /No results yet/.test(document.querySelector('cd-gpu-test-page')?.textContent ?? ''));
    assert.deepEqual(sent.map((c) => `${c.method} ${c.path}`), [`DELETE /api/gpu-test/runs/${DEMO.run.id}`]);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('the Modules page’s Open button leads here', async () => {
    const more = {
      '/api/modules': {
        modules: [{
          id: 'gpu_stability', name: 'GPU stability test', vendor: 'Candela', category: 'Tools', kind: 'tool', installed: true,
          connected: [], devices: [], adds: [], about: 'Runs game-like work on a graphics card and checks every result.', found: 0,
        }],
        found: [],
      },
    };
    const { page, problems, context } = await h.page({ api: pretend(more) });
    await liveService(page);
    await page.goto(`${h.url}/#/modules/gpu_stability`);
    await shows(page, 'modules');
    const link = page.locator('.mb-sheet').getByRole('link', { name: 'Open GPU stability test' });
    await link.waitFor();
    assert.equal(await link.getAttribute('href'), '#/gpu-test');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('from 390 to 2560 px in both themes, running and not: nothing wider than the window, the chart in its place', async () => {
    for (const [width, scheme, running] of /** @type {const} */ ([[390, 'dark', false], [390, 'light', true], [1280, 'light', false], [1920, 'dark', true], [2560, 'light', false]])) {
      const s = service();
      if (running) s.state.live = 'running';
      const { page, problems, context } = await h.page({ width, height: 900, scheme, api: s.api });
      await liveService(page);
      await open(page, h.url);
      await until(page, () => !!document.querySelector('cd-section cd-clock-chart .kit-cc-m') && !!document.querySelector('cd-gpu-test-page cd-table'));
      const r = await page.evaluate(() => {
        const out = [];
        for (const el of document.querySelectorAll('cd-gpu-test-page :is(cd-clock-chart, cd-run-charts, cd-card, cd-graph, cd-steps, cd-item, cd-table)')) {
          const b = el.getBoundingClientRect();
          if (b.right > window.innerWidth + 0.5) out.push(`${el.localName} reaches ${b.right.toFixed(0)} px`);
          if (el.localName !== 'cd-table' && el.scrollWidth > el.clientWidth + 1) out.push(`${el.localName} runs ${el.scrollWidth - el.clientWidth} px wider than it is`);
        }
        const g = document.querySelector('cd-section cd-clock-chart .kit-cc-plot')?.getBoundingClientRect();
        return { over: document.documentElement.scrollWidth - window.innerWidth, out, plot: g ? [g.width, g.height] : null };
      });
      assert.ok(r.over <= 0, `${width} px: ${r.over} px too wide`);
      assert.deepEqual(r.out, [], `${width} px`);
      assert.ok(r.plot && r.plot[0] >= 320 && r.plot[1] >= 230, `${width} px: the chart is ${r.plot}`);
      assert.deepEqual(await unnamedControls(page), [], `${width} px`);
      assert.deepEqual(real(problems), [], `${width} px`);
      await context.close();
    }
  });
});
