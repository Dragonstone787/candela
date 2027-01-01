// The Performance page's Tune automatically tab (pages/gpu-tune.js) in the whole website,
// fed with what `candela --demo` answered (test/fixtures/gpu-tune-demo.json; a
// Rust test checks the service still answers every field of it): what installing
// the module brings while it is off; Quick and Thorough tests; the three
// goals, short: each its name, a "?" with what it does, the result as figures
// with a "?" holding the rest, the Efficient result applied through the page's
// own warning and "Keep these values?"; how Candela keeps it safe behind a "?"; a search started (with its length, when the service offers lengths),
// followed with its clock at each voltage, the values tried and its readings over
// time (without them from an older service), and stopped; a proposal after
// a crash applied and dismissed, and named on the other tabs; at 390 and 1440 px,
// every control named. The live side's "On the card": the tuning result on the
// card, a change on trial, and GPU to stock. And the card's note when the service put stock clocks
// back by itself (a driver reset): its values applied again through the page, or
// stock kept; after a voltage above stock, why, and no "Apply again".
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { reply, skipReason, start, unnamedControls, until } from './harness.js';
import { liveService, pretend, real, shows } from './site-service.js';
import { gpu } from './gpu-cards.js';
import { END_WITH } from './gpu-bench-service.js';
import { coverageOf, samples, SEARCH } from './gpu-run.js';

const skip = await skipReason();

/** The demo service's answers. */
const DEMO = JSON.parse(readFileSync(new URL('../fixtures/gpu-tune-demo.json', import.meta.url), 'utf8'));
const ID = 'demo:gpu0';
const PATH = `/api/gpu/${encodeURIComponent(ID)}`;

/** The demo NVIDIA card as `GET /api/gpu` has it, with its clock limit (no limit: the range's top). */
const CARD = gpu(ID, 'Demo NVIDIA GPU', 'nvidia', {}, {
  core_clock_max: { supported: true, writable: true, step: 15, changed: false, field: 'core_clock_max_mhz', unit: 'MHz', current: 3090, default: 3090, min: 210, max: 3090 },
});

/**
 * The service: the tuning's overview (not installed, a result found, a search
 * running, or a proposal after a crash), and what the page sent.
 * @param {'absent' | 'found' | 'running' | 'proposal'} at
 */
function service(at) {
  const state = { at };
  /** @type {{ method: string, path: string, body: unknown }[]} */
  const sent = [];
  /** @param {{ method: string, path: string, body: unknown }} c */
  const note = (c) => { sent.push({ method: c.method, path: c.path, body: c.body }); };
  const overview = () => {
    if (state.at === 'absent') return reply(404, { error: 'the GPU stability test module is off (Modules page)' });
    if (state.at === 'running') return DEMO.running;
    if (state.at === 'proposal') {
      const v = structuredClone(DEMO.found);
      v.cards[0].proposal = DEMO.proposal;
      return v;
    }
    return DEMO.found;
  };
  const api = pretend({
    '/api/gpu': { gpus: [CARD], presets: {}, profile_presets: {}, apply_at_start: false, trials: {} },
    [`PUT ${PATH}`]: (/** @type {any} */ c) => {
      note(c);
      return { gpu: CARD, results: [{ setting: 'core_offset', field: 'core_offset_mhz', ok: true, written: true, requested: c.body.core_offset_mhz, applied: c.body.core_offset_mhz }], trial: { seconds_left: 15 } };
    },
    '/api/gpu-tune': overview,
    'POST /api/gpu-tune/start': (/** @type {any} */ c) => { note(c); state.at = 'running'; return { live: DEMO.running.live }; },
    'POST /api/gpu-tune/stop': (/** @type {any} */ c) => { note(c); state.at = 'found'; return { stopping: true }; },
    'POST /api/gpu-test/start': (/** @type {any} */ c) => { note(c); return { live: null }; },
    [`POST /api/gpu-tune/results/${DEMO.proposal.record_id}/dismiss`]: (/** @type {any} */ c) => { note(c); state.at = 'found'; return { result: {} }; },
  });
  return { api, state, sent };
}

/** Waits here (not in the page) until `fn` holds. @param {() => boolean} fn */
async function soon(fn, timeout = 8000) {
  const end = Date.now() + timeout;
  while (!fn()) {
    if (Date.now() > end) throw new Error(`not in ${timeout} ms: ${fn}`);
    await new Promise((ok) => setTimeout(ok, 50));
  }
}

/** Text with its spaces made one. @param {import('playwright-core').Locator} l */
const text = async (l) => (await l.innerText()).replace(/\s+/g, ' ').trim();

/** Opens the card on a tab (Tune automatically unless said; '' is the card's own address). @param {import('playwright-core').Page} page @param {string} base @param {string} [tab] */
async function openCard(page, base, tab = 'tuning') {
  await liveService(page);
  await page.goto(`${base}/#/performance/${encodeURIComponent(ID)}${tab ? `/${tab}` : ''}`);
  await shows(page, 'performance');
  await page.waitForSelector(`.gpu-card[data-gpu="${ID}"]${tab ? `[data-tab="${tab}"]` : ''}`, { timeout: 8000 });
}

describe('the Performance page’s stability and tuning', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  before(async () => { h = await start({ boot: '/js/main.js' }); });
  after(async () => { await h?.close(); });

  test('without the module: what turning it on brings, and the way there', async () => {
    const { api } = service('absent');
    const { page, problems, context, calls } = await h.page({ api });
    await openCard(page, h.url);
    await soon(() => calls.some((c) => c.path === '/api/gpu-tune'));
    await until(page, () => !!document.querySelector('cd-gpu-tune [data-role="tune-absent"]'), undefined, 8000);
    assert.equal(await page.locator('cd-gpu-tune [data-goal]').count(), 0);
    assert.equal(await page.locator('cd-gpu-tune').getByRole('link', { name: 'Open Modules' }).getAttribute('href'), '#/modules/gpu_stability');
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('while the service’s status says the module is off nothing asks for it; on, at once', async () => {
    const { api } = service('found');
    const first = /** @type {any} */ (api)['/api/status'];
    const mods = { list: /** @type {string[]} */ ([]) };
    /** @type {any} */ (api)['/api/status'] = (/** @type {any} */ c) => ({ ...(typeof first === 'function' ? first(c) : first), optional_modules: mods.list });
    const { page, problems, context, calls } = await h.page({ api });
    await openCard(page, h.url);
    await until(page, () => !!document.querySelector('cd-gpu-tune [data-role="tune-absent"]'), undefined, 8000);
    await page.locator('.gpu-tabs a', { hasText: 'Diagnostics' }).click();
    await page.waitForSelector('cd-gpu-crashes');
    await page.waitForTimeout(2500);
    assert.deepEqual(calls.filter((c) => /^\/api\/gpu-(tune|test)/.test(c.path)).map((c) => c.path), [], 'no 404 to ask for');
    // Installed (the status says so at its next ask): asked at once.
    mods.list = ['gpu_stability'];
    await page.evaluate(() => document.dispatchEvent(new Event('visibilitychange')));
    await soon(() => calls.some((c) => c.path === '/api/gpu-tune') && calls.some((c) => c.path === '/api/gpu-test/crashes'));
    await page.locator('.gpu-tabs a', { hasText: 'Tune automatically' }).click();
    await until(page, () => !!document.querySelector('cd-gpu-tune cd-card[data-goal="efficient"]'), undefined, 8000);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  for (const [width, scheme] of /** @type {const} */ ([[1440, 'light'], [390, 'dark']])) {
    test(`${width} px, ${scheme}: on its tab, tests, three goals, a result applied through the page`, async () => {
      const { api, sent } = service('found');
      const { page, problems, context } = await h.page({ width, height: 1000, scheme, api });
      await openCard(page, h.url);
      const tune = page.locator('cd-gpu-tune');
      await until(page, () => !!document.querySelector('cd-gpu-tune cd-card[data-goal="efficient"]'), undefined, 8000);
      // Tune automatically's one section, the goals first.
      const secs = await page.evaluate(() => [...document.querySelectorAll('.gpu-panel [data-sec]')].map((e) => /** @type {HTMLElement} */ (e).dataset.sec));
      assert.deepEqual(secs, ['tuning']);
      assert.deepEqual(await tune.locator('h3').allInnerTexts(), ['Automatic tuning', 'Stability test']);

      // The goals: names, states and figures; what each does and the rest behind their "?".
      const goal = (/** @type {string} */ g) => tune.locator(`cd-card[data-goal="${g}"]`);
      assert.equal(await text(goal('efficient')), 'Efficient ? Found core +90 MHz · limit 1950 MHz · −21 W ? Apply Start');
      assert.equal(await text(goal('balanced')), 'Balanced ? Not searched yet. Start');
      assert.equal(await text(goal('faster')), 'Faster ? Not searched yet. Start');
      // How the voltage is held at stock, and the rules: behind the head's "?".
      assert.equal(await tune.locator('[data-role="voltage-note"]').count(), 0);
      await tune.getByRole('button', { name: 'How Candela keeps it safe' }).click();
      const tip = page.locator('.tip .tip-body');
      assert.match(await text(tip), /^Every value is checked by the stability test before the next one/);
      assert.match(await text(tip.locator('[data-role="voltage-note"]')), /^The clock offsets Candela uses don't change voltages/);
      assert.ok(await tip.locator('[data-role="tune-rules"] li').count() >= 2, 'the rules every value passes');
      await page.keyboard.press('Escape');
      await tip.waitFor({ state: 'detached' });
      assert.equal(await goal('faster').locator('cd-button[data-role="apply-tune"]').count(), 0, 'nothing to apply before a search');
      // The game step offered; no length choice from a service without lengths.
      assert.equal(await tune.getByRole('switch', { name: 'End with Quake II RTX' }).count(), 1);
      assert.equal(await tune.locator('[data-role="tune-length"]').count(), 0);

      // A Quick test of this card.
      await tune.getByRole('button', { name: /^Quick test/ }).click();
      await soon(() => sent.length === 1);
      assert.equal(await tune.getByRole('link', { name: 'Results and crashes' }).getAttribute('href'), `#/gpu-test/${encodeURIComponent(ID)}`);

      // Apply: the page's warning for a raised clock, then "Keep these values?".
      await page.evaluate(() => localStorage.removeItem('candela.gpu.warned.clocks'));
      await goal('efficient').getByRole('button', { name: 'Apply the “Efficient” result' }).click();
      const raise = page.locator('dialog[open]');
      await raise.waitFor();
      assert.match(await raise.innerText(), /Core clock offset: 0 MHz → \+?90 MHz/);
      await raise.locator('.dlg-foot button', { hasText: 'Apply to' }).click();
      await page.waitForFunction(() => /Keep these values\?/.test(document.querySelector('dialog[open]')?.textContent ?? ''), null, { timeout: 8000 });
      assert.deepEqual(sent.map((s) => [s.method, s.path, s.body]), [
        ['POST', '/api/gpu-test/start', { card: ID, preset: 'quick' }],
        ['PUT', PATH, { core_offset_mhz: 90, core_clock_max_mhz: 1950, confirm_s: 15 }],
      ]);
      await page.keyboard.press('Escape');
      assert.deepEqual(await unnamedControls(page), []);
      assert.deepEqual(real(problems), []);
      await context.close();
    });
  }

  test('the goals are short: a name, a "?" with what the goal means, the state, the result as figures with a "?" for the rest, the buttons; no paragraph explains', async () => {
    const { api } = service('found');
    const { page, problems, context } = await h.page({ width: 1440, height: 1000, scheme: 'dark', api });
    await openCard(page, h.url);
    const tune = page.locator('cd-gpu-tune');
    await until(page, () => !!document.querySelector('cd-gpu-tune cd-card[data-goal="efficient"]'), undefined, 8000);
    const goal = (/** @type {string} */ g) => tune.locator(`cd-card[data-goal="${g}"]`);
    const tip = page.locator('.tip .tip-body');
    // Each goal's "?" says what it means; the card itself doesn't.
    for (const [id, name, about] of /** @type {const} */ ([['efficient', 'Efficient', /^The same clocks at lower voltage/], ['balanced', 'Balanced', /^The most work per watt/], ['faster', 'Faster', /^The highest core and memory clocks/]])) {
      assert.doesNotMatch(await text(goal(id)), about);
      await goal(id).getByRole('button', { name: `About ${name}` }).click();
      assert.match(await text(tip), about);
      await page.keyboard.press('Escape');
      await tip.waitFor({ state: 'detached' });
    }
    // The result: figures on the card; the sentence, when, and the voltage it was held to behind its "?".
    assert.equal(await text(goal('efficient').locator('[data-role="goal-figures"]')), 'core +90 MHz · limit 1950 MHz · −21 W');
    await goal('efficient').getByRole('button', { name: 'About this result' }).click();
    assert.equal(await text(tip.locator('[data-role="result-line"]')), 'core clock offset +90 MHz, core clock limit 1950 MHz · Full load: the same speed, 21 W less; a game at 60 fps: 21 W less.');
    assert.match(await text(tip.locator('[data-role="result-when"]')), /^(?:\d+ \w+|\w+ \d+), \d{1,2}:\d\d(?: [AP]M)?$/);
    assert.equal(await text(tip.locator('[data-role="voltage-line"]')), 'Every reading was held against 923 mV, the most this card used at stock.');
    await page.keyboard.press('Escape');
    await tip.waitFor({ state: 'detached' });
    // No sentence of explanation left in the tab's text: no section intro, no safety paragraph, no paragraph in a goal.
    assert.equal(await tune.locator('.gpu-block-sub, .gpu-goal-about, details').count(), 0);
    // The one line beside Start is a warning (save your work first), so it isn't counted; it stays one sentence.
    const warning = await text(tune.locator('[data-role="save-first"]'));
    assert.equal(warning.split('. ').length, 1, warning);
    const words = (await text(tune)).split(' ').length - warning.split(' ').length;
    assert.ok(words < 60, `the tab says ${words} words`);
    // The three cards are as tall as their content: the found one is no more than a line or two taller.
    const heights = await tune.locator('cd-card[data-goal]').evaluateAll((l) => l.map((c) => Math.round(c.getBoundingClientRect().height)));
    assert.ok(heights.every((h) => h < 200), JSON.stringify(heights));
    assert.deepEqual(await unnamedControls(page), []);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  for (const [width, scheme] of /** @type {const} */ ([[1440, 'dark'], [390, 'light']])) {
    test(`${width} px, ${scheme}: a search with its readings: each value’s clock at its voltage, and power, clock, temperature and pin over time`, async () => {
      const run = samples(SEARCH, { run: DEMO.running.live.run_id, card: ID });
      // The first answer has most of it, the next ones a second more each, as a run goes on.
      const at = run.points[run.points.length - 15].at;
      let more = 0;
      const status = structuredClone(DEMO.running);
      status.live.coverage = coverageOf(run);
      status.live.steps = [{ kind: 'power', name: 'Full power', state: 'running', seconds: 30 }];
      status.live.tune.tried = [[60, true], [120, true], [240, false]].map(([o, held]) => ({ held, setting: 'core_offset', value: o, values: `core clock offset +${o} MHz`, ...(held ? {} : { why: '1 wrong result' }) }));
      const api = pretend({
        // What the search has on the card now.
        '/api/gpu': { gpus: [{ ...CARD, core_offset: { ...CARD.core_offset, current: 180, changed: true } }], presets: {}, profile_presets: {}, apply_at_start: false, trials: {} },
        '/api/gpu-tune': status,
        '/api/gpu-test/samples': (/** @type {any} */ c) => {
          const from = Number(c.query.get('since') ?? 0);
          if (from) more++;
          const points = run.points.filter((p) => p.at > from && p.at <= at + 1000 * more);
          return { ...run, points, next: points.length ? points[points.length - 1].at : from };
        },
      });
      const { page, problems, context, calls } = await h.page({ width, height: 1000, scheme, api });
      await openCard(page, h.url);
      const live = page.locator('cd-gpu-tune .gpu-tune-live');
      await until(page, () => !!document.querySelector('cd-gpu-tune cd-run-charts [role="slider"]'), undefined, 8000);
      assert.equal(await page.locator('[data-role="card-state"]').innerText(), 'Being tuned');
      const label = String(await live.locator('cd-clock-chart').getByRole('slider').getAttribute('aria-label')).replaceAll('\u00a0', ' ');
      assert.match(label, /^Voltage and clock under load: Stock mostly 2,820 MHz at 1,045 mV; \+180 MHz · 2820 MHz mostly 2,\d+ MHz at 9\d\d mV, 70 mV less than stock at the same clock; Held: .*; Didn’t hold: \+240 MHz · 2820 MHz; 1 wrong result$/);
      // What was on the card, stock first, then the newest; why a value didn't hold; no second list of the same.
      const list = await live.getByRole('list', { name: 'What was on the card' }).locator('li').allTextContents();
      assert.deepEqual(list.map((x) => x.replace(/\s+/g, ' ').trim()), ['Stock', '+180 MHz 2820 MHz · Now 70 mV less', '+240 MHz 2820 MHz · 1 wrong result 95 mV less', '+120 MHz 2820 MHz · Held 45 mV less', '+60 MHz 2820 MHz · Held 25 mV less']);
      assert.equal(await live.getByRole('list', { name: 'Values tried' }).count(), 0);
      const heads = await live.locator('.kit-rc-head').allTextContents();
      assert.deepEqual(heads.map((x) => x.replace(/\s+/g, ' ').replace(/[\d,.]+/, '#').trim()), ['Power # W limit 600 W', 'Core clock # MHz', 'GPU temperature # °C', 'Highest pin # A rated 9.5 A']);
      assert.match(String(await live.locator('.kit-rc-where').textContent()), /· \+180 MHz · 2820 MHz · Full power · hot spot \d+ °C · VRAM \d+ °C$/);
      // The axes hold still while the run goes on, and only what is new is asked for.
      const ticks = () => live.locator('.kit-cc-grid text').allTextContents();
      const before = await ticks();
      const n = calls.filter((c) => c.path.startsWith('/api/gpu-test/samples')).length;
      await until(page, (from) => /** @type {any} */ (document.querySelector('cd-gpu-tune cd-run-charts')).points.length > from, run.points.length - 14, 8000);
      assert.deepEqual(await ticks(), before);
      assert.ok(calls.filter((c) => c.path.startsWith('/api/gpu-test/samples')).length > n);
      const wide = await page.evaluate(() => [document.documentElement.scrollWidth - innerWidth, ...[...document.querySelectorAll('.gpu-tune-live :is(cd-clock-chart, cd-run-charts)')].map((e) => Math.round(e.getBoundingClientRect().right - innerWidth))]);
      assert.ok(wide.every((x) => x <= 0), JSON.stringify(wide));
      assert.deepEqual(await unnamedControls(page), []);
      assert.deepEqual(real(problems), []);
      await context.close();
    });
  }

  test('a search ends with a program that is on the PC, and a result leads to the benchmark', async () => {
    const { api, sent } = service('found');
    const { page, problems, context } = await h.page({
      width: 1280, height: 1000,
      api: { ...api, '/api/gpu-tune': { ...DEMO.found, end_with: END_WITH.map((x) => ({ ...x, found: x.id !== 'q2rtx' })) } },
    });
    await openCard(page, h.url);
    const tune = page.locator('cd-gpu-tune');
    await until(page, () => !!document.querySelector('cd-gpu-tune [data-goal="faster"]'), undefined, 8000);
    assert.equal(await tune.getByRole('switch').count(), 0, 'the choice takes the switch’s place');
    const end = tune.getByRole('combobox', { name: 'End with', exact: true });
    assert.deepEqual(await end.locator('option').allInnerTexts(), ['Nothing', 'FurMark 2', '3DMark']);
    assert.equal(await tune.getByLabel('Minutes').count(), 0);
    await end.selectOption({ label: 'FurMark 2' });
    await tune.getByLabel('Minutes').waitFor();
    // Beside Apply, and only where there is something to apply.
    assert.equal(await tune.locator('[data-goal="efficient"]').getByRole('link', { name: 'Benchmark this card' }).getAttribute('href'), `#/performance/${encodeURIComponent(ID)}/bench`);
    assert.equal(await tune.locator('[data-role="to-bench"]').count(), 1);
    await tune.getByRole('button', { name: 'Start “Faster”' }).click();
    await soon(() => sent.length === 1);
    assert.deepEqual(sent[0].body, { card: ID, goal: 'faster', game_minutes: 5, end_with: 'furmark2' });
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('why a search ended stays in its card: no text under the next one, no page wider than the window', async () => {
    for (const width of [1590, 1000, 390]) {
      const found = structuredClone(DEMO.found);
      const card = found.cards[0];
      const base = { ...card.latest[0], result: null, apply: null, gain: null, passed: null, notes: [] };
      card.latest = [
        { ...base, id: 'r-stop', goal: 'balanced', state: 'stopped', reason: 'Candela or the PC stopped during the search with core clock offset +300 MHz, core clock limit 2940 MHz on the card' },
        { ...base, id: 'r-none', goal: 'faster', state: 'nothing', reason: 'Nothing better than stock was found that passed every check' },
      ];
      const api = pretend({ '/api/gpu': { gpus: [CARD], presets: {}, profile_presets: {}, apply_at_start: false, trials: {} }, '/api/gpu-tune': found });
      const { page, problems, context } = await h.page({ width, height: 1000, api });
      await openCard(page, h.url);
      const why = page.locator('cd-gpu-tune [data-goal="balanced"] [data-role="goal-why"]');
      await why.waitFor({ timeout: 8000 });
      const r = await page.evaluate(() => {
        const box = (/** @type {string} */ s) => /** @type {Element} */ (document.querySelector(s)).getBoundingClientRect();
        return { wide: document.documentElement.scrollWidth - innerWidth, over: box('cd-gpu-tune [data-role="goal-why"]').right - box('cd-gpu-tune [data-goal="balanced"]').right };
      });
      assert.equal(r.wide, 0, `${width} px: the page is wider than the window`);
      assert.ok(r.over < 0, `${width} px: the sentence ends ${r.over} px past its card`);
      // That nothing is better the badge says; the sentence is behind the "?".
      assert.equal(await page.locator('cd-gpu-tune [data-goal="faster"] [data-role="goal-why"]').count(), 0);
      assert.deepEqual(real(problems), []);
      await context.close();
    }
  });

  test('a search started, followed with the values tried and where the card was, and stopped', async () => {
    const { api, sent } = service('found');
    const { page, problems, context, calls } = await h.page({ width: 1280, height: 1000, api });
    await openCard(page, h.url);
    const tune = page.locator('cd-gpu-tune');
    await until(page, () => !!document.querySelector('cd-gpu-tune [data-goal="faster"]'), undefined, 8000);
    // With the game: its minutes.
    await tune.getByRole('switch', { name: 'End with Quake II RTX' }).check();
    await tune.getByRole('button', { name: 'Start “Faster”' }).click();
    await until(page, () => !!document.querySelector('cd-gpu-tune cd-progress'), undefined, 8000);
    assert.deepEqual(sent[0], { method: 'POST', path: '/api/gpu-tune/start', body: { card: ID, goal: 'faster', game_minutes: 5 } });
    const live = tune.locator('cd-card').filter({ has: page.locator('cd-progress') });
    assert.equal(await text(live.locator('.kit-card-title')), 'Tuning: Faster');
    assert.equal(await live.locator('cd-progress').getAttribute('label'), 'Trying core clock offset +90 MHz');
    assert.deepEqual(await live.getByRole('list', { name: 'Values tried' }).locator('cd-item .kit-item-heading').allInnerTexts(),
      ['core clock offset +60 MHz', 'core clock offset +30 MHz']);
    // A service without readings of the run: its time at each clock and voltage, and the values tried in a list.
    assert.match(String(await live.locator('cd-clock-chart').getByRole('slider').getAttribute('aria-label')), /^Voltage and clock under load: Now mostly 1,980–1,995 MHz at 925–937\.5 mV$/);
    assert.equal(await live.locator('cd-run-charts').count(), 0);
    // The live side stays beside the search: what is on the card and the readings with their last minutes; the tab marks the run.
    const beside = await page.evaluate(() => {
      const s = document.querySelector('.gpu-side')?.getBoundingClientRect();
      const p = document.querySelector('cd-gpu-tune cd-progress')?.getBoundingClientRect();
      return {
        beside: !!s && !!p && s.right <= p.left + 0.5 && s.top < innerHeight && s.bottom > 0,
        rows: [...document.querySelectorAll('.gpu-side .gpu-trow')].map((r) => r.getAttribute('data-k')),
        onCard: !!document.querySelector('.gpu-side [data-sec="applied"]'),
        dot: document.querySelector('.gpu-tabs .gpu-dot')?.getAttribute('data-state') ?? null,
      };
    });
    assert.deepEqual(beside, { beside: true, rows: ['power', 'clock', 'temp'], onCard: true, dot: 'trial' });
    // Nothing else starts meanwhile.
    assert.equal(await tune.getByRole('button', { name: 'Start “Efficient”' }).isDisabled(), true);
    assert.equal(await tune.getByRole('button', { name: /^Quick test/ }).isDisabled(), true);
    await live.getByRole('button', { name: 'Stop' }).click();
    await until(page, () => !document.querySelector('cd-gpu-tune cd-progress'), undefined, 8000);
    assert.deepEqual(sent[1], { method: 'POST', path: '/api/gpu-tune/stop', body: {} });
    // It was asked for them once.
    assert.equal(calls.filter((c) => c.path.startsWith('/api/gpu-test/samples')).length, 1);
    assert.deepEqual(await unnamedControls(page), []);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  for (const [width, scheme] of /** @type {const} */ ([[1440, 'light'], [390, 'dark']])) {
    test(`${width} px, ${scheme}: stock clocks back after a driver reset, applied again or kept`, async () => {
      /** @type {{ method: string, path: string, body: unknown }[]} */
      const sent = [];
      const note = {
        card_name: 'Demo NVIDIA GPU', cause: 'driver_reset', heading: 'Stock clocks are back after a driver reset; apply again?',
        detail: 'NVIDIA Xid 13 on 01:00: graphics engine exception', at_ms: 1, restored: true, values: { core_offset_mhz: 90, core_clock_max_mhz: 1950 },
      };
      const state = { back: true };
      const api = pretend({
        '/api/gpu': () => ({ gpus: [CARD], presets: {}, profile_presets: {}, apply_at_start: false, trials: {}, stock_back: state.back ? { [ID]: note } : {} }),
        [`PUT ${PATH}`]: (/** @type {any} */ c) => {
          sent.push({ method: c.method, path: c.path, body: c.body });
          return { gpu: CARD, results: [{ setting: 'core_offset', field: 'core_offset_mhz', ok: true, written: true, requested: 90, applied: 90 }], trial: { seconds_left: 15 } };
        },
        [`POST ${PATH}/keep-stock`]: (/** @type {any} */ c) => {
          sent.push({ method: c.method, path: c.path, body: c.body });
          state.back = false;
          return { gpus: [CARD], presets: {}, profile_presets: {}, apply_at_start: false, trials: {}, stock_back: {} };
        },
        '/api/gpu-tune': DEMO.found,
      });
      const { page, problems, context } = await h.page({ width, height: 1000, scheme, api });
      await openCard(page, h.url, '');
      const box = page.locator('cd-note[data-role="stock-back"]');
      await box.waitFor({ timeout: 8000 });
      const said = await text(box);
      assert.match(said, /^Stock clocks are back after a driver reset; apply again\? NVIDIA Xid 13 on 01:00: graphics engine exception\. A clock limit can be gone then while a clock offset stays.*didn’t apply your values again: apply them again, or keep stock/);
      // Above the card's values, before anything else needs a look.
      assert.equal(await page.locator('.gpu-alerts > cd-note').first().getAttribute('data-role'), 'stock-back');

      // Apply again: the page's own warning, then "Keep these values?".
      await page.evaluate(() => localStorage.removeItem('candela.gpu.warned.clocks'));
      await box.getByRole('button', { name: 'Apply again' }).click();
      const raise = page.locator('dialog[open]');
      await raise.waitFor();
      await raise.locator('.dlg-foot button', { hasText: 'Apply to' }).click();
      await page.waitForFunction(() => /Keep these values\?/.test(document.querySelector('dialog[open]')?.textContent ?? ''), null, { timeout: 8000 });
      assert.deepEqual(sent[0], { method: 'PUT', path: PATH, body: { core_offset_mhz: 90, core_clock_max_mhz: 1950, confirm_s: 15 } });
      await page.keyboard.press('Escape');

      // Keep stock: the note goes.
      await box.getByRole('button', { name: 'Keep stock' }).click();
      await until(page, () => !document.querySelector('cd-note[data-role="stock-back"]'), undefined, 8000);
      assert.deepEqual(sent[1], { method: 'POST', path: `${PATH}/keep-stock`, body: null });
      assert.deepEqual(await unnamedControls(page), []);
      assert.deepEqual(real(problems), []);
      await context.close();
    });
  }

  test('stock clocks back after a voltage above stock: why, no "Apply again", stock kept', async () => {
    /** @type {{ method: string, path: string, body: unknown }[]} */
    const sent = [];
    const note = {
      card_name: 'Demo NVIDIA GPU', cause: 'voltage_above', heading: 'Stock clocks are back: the voltage went above what this card uses at stock',
      detail: '1,093 mV at 2,480 MHz; at stock this card used at most 1,076 mV', at_ms: 1, restored: true, values: { core_offset_mhz: 90, core_clock_max_mhz: 1950 },
    };
    const state = { back: true };
    const api = pretend({
      '/api/gpu': () => ({ gpus: [CARD], presets: {}, profile_presets: {}, apply_at_start: false, trials: {}, stock_back: state.back ? { [ID]: note } : {} }),
      [`POST ${PATH}/keep-stock`]: (/** @type {any} */ c) => {
        sent.push({ method: c.method, path: c.path, body: c.body });
        state.back = false;
        return { gpus: [CARD], presets: {}, profile_presets: {}, apply_at_start: false, trials: {}, stock_back: {} };
      },
      '/api/gpu-tune': DEMO.found,
    });
    const { page, problems, context } = await h.page({ width: 1280, height: 1000, api });
    await openCard(page, h.url, '');
    const box = page.locator('cd-note[data-role="stock-back"]');
    await box.waitFor({ timeout: 8000 });
    assert.match(await text(box), /^Stock clocks are back: the voltage went above what this card uses at stock 1,093 mV at 2,480 MHz; at stock this card used at most 1,076 mV\. Values Candela’s tuning found must never make the card use more voltage than at stock.*Run the search again, or keep stock/);
    assert.equal(await box.getByRole('button', { name: 'Apply again' }).count(), 0, 'the same values would do it again');
    await box.getByRole('button', { name: 'Keep stock' }).click();
    await until(page, () => !document.querySelector('cd-note[data-role="stock-back"]'), undefined, 8000);
    assert.deepEqual(sent, [{ method: 'POST', path: `${PATH}/keep-stock`, body: null }]);
    assert.deepEqual(await unnamedControls(page), []);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('after a crash: the proposal one step back, applied through the page, or dismissed', async () => {
    const { api, sent } = service('proposal');
    const { page, problems, context } = await h.page({ width: 1280, height: 1000, api });
    // Another tab names it and leads to Tune automatically; the live side says the card needs attention.
    await openCard(page, h.url, 'manual');
    const named = page.locator('cd-note[data-role="crash-proposal"]');
    await named.waitFor({ timeout: 8000 });
    assert.match(await text(named), /^The card crashed with tuned values on\. The card crashed at 1950 MHz/);
    assert.equal(await text(page.locator('[data-role="card-state"]')), 'Needs attention');
    await named.getByRole('link', { name: 'See the proposal' }).click();
    await page.waitForFunction(() => location.hash.endsWith('/tuning'));
    const tune = page.locator('cd-gpu-tune');
    await until(page, () => !!document.querySelector('cd-gpu-tune [data-role="apply-proposal"]'), undefined, 8000);
    const card = tune.locator('cd-card').filter({ hasText: 'After the crash' });
    assert.match(await text(card), /The card crashed at 1950 MHz, 900 mV while the "Efficient" values were applied.*Lower the core clock offset from \+90 MHz to \+60 MHz\?/);
    await page.evaluate(() => localStorage.setItem('candela.gpu.warned.clocks', 'true'));
    await card.getByRole('button', { name: 'Apply the proposal' }).click();
    await page.waitForFunction(() => /Keep these values\?/.test(document.querySelector('dialog[open]')?.textContent ?? ''), null, { timeout: 8000 });
    assert.deepEqual(sent[0], { method: 'PUT', path: PATH, body: { core_offset_mhz: 60, core_clock_max_mhz: 1950, confirm_s: 15 } });
    await page.keyboard.press('Escape');
    await card.getByRole('button', { name: 'Dismiss' }).click();
    await until(page, () => !document.querySelector('cd-gpu-tune [data-role="apply-proposal"]'), undefined, 8000);
    assert.deepEqual(sent[1], { method: 'POST', path: `/api/gpu-tune/results/${DEMO.proposal.record_id}/dismiss`, body: { crash: DEMO.proposal.crash_id } });
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a search length, when the service offers lengths: chosen, sent, and a result’s length shown', async () => {
    const { api, sent } = service('found');
    const found = structuredClone(DEMO.found);
    found.cards[0].lengths = [
      { id: 'quick', name: 'Quick', seconds: 600 },
      { id: 'standard', name: 'Standard', seconds: 1500, default: true },
      { id: 'thorough', name: 'Thorough', seconds: 3600 },
    ];
    found.cards[0].latest[0].length = 'thorough';
    /** @type {any} */ (api)['/api/gpu-tune'] = () => found;
    const { page, problems, context } = await h.page({ width: 1280, height: 1000, api });
    await openCard(page, h.url);
    const tune = page.locator('cd-gpu-tune');
    const length = tune.locator('cd-segmented[data-role="tune-length"]');
    await length.waitFor({ timeout: 8000 });
    assert.deepEqual(await length.locator('label').allInnerTexts(), ['Quick · 10 min', 'Standard · 25 min', 'Thorough · 60 min']);
    assert.equal(await length.locator('input:checked').getAttribute('value'), 'standard', 'the service’s default');
    await tune.locator('cd-card[data-goal="efficient"]').getByRole('button', { name: 'About this result' }).click();
    assert.match(await text(page.locator('.tip [data-role="result-when"]')), /^Thorough search · /);
    await page.keyboard.press('Escape');
    await length.locator('label', { hasText: 'Thorough' }).click();
    assert.match(await text(length), /Longer heat-soak and more margin/);
    await tune.getByRole('button', { name: 'Start “Balanced”' }).click();
    await soon(() => sent.length === 1);
    assert.deepEqual(sent[0], { method: 'POST', path: '/api/gpu-tune/start', body: { card: ID, goal: 'balanced', length: 'thorough' } });
    assert.deepEqual(await unnamedControls(page), []);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('Apply again after sleep: off unless turned on, next to Apply at start, with what it did after the last wake', async () => {
    /** @type {unknown[]} */
    const sent = [];
    const state = { on: false };
    const answer = () => ({
      gpus: [CARD], presets: {}, profile_presets: {}, apply_at_start: false, apply_after_sleep: state.on, trials: {}, stock_back: {},
      start_delay_s: 20, start_window_s: 60,
      after_sleep: state.on ? { at_ms: 1, applied: true, text: 'After the PC woke from sleep, stock clocks went back on Demo NVIDIA GPU and your saved values were applied again' } : null,
    });
    const api = pretend({
      '/api/gpu': answer,
      'PUT /api/gpu': (/** @type {any} */ c) => { sent.push(c.body); state.on = !!c.body.apply_after_sleep; return answer(); },
      '/api/gpu-tune': DEMO.found,
    });
    const { page, problems, context } = await h.page({ width: 1280, height: 1000, api });
    await openCard(page, h.url, 'start');
    const sw = page.locator('cd-switch[data-role="after-sleep"]');
    await sw.waitFor({ timeout: 8000 });
    assert.equal(await sw.locator('input').isChecked(), false, 'off by default');
    assert.equal(await page.locator('cd-note[data-role="after-sleep-note"]').count(), 0);
    // It sits right after "Apply at start", in the same section.
    assert.deepEqual(await page.locator('[data-sec="start"] cd-switch').evaluateAll((l) => l.map((x) => x.getAttribute('label'))),
      ['Apply at start', 'Apply again after sleep']);
    await sw.locator('input').click();
    await soon(() => sent.length === 1);
    assert.deepEqual(sent[0], { apply_after_sleep: true });
    await until(page, () => /** @type {HTMLInputElement | null} */ (document.querySelector('cd-switch[data-role="after-sleep"] input'))?.checked === true);
    assert.match(await text(page.locator('cd-note[data-role="after-sleep-note"]')), /your saved values were applied again\.$/);
    assert.deepEqual(await unnamedControls(page), []);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('Start: save your work first, and while a game runs it asks by the game’s name', async () => {
    const { api, sent } = service('found');
    const found = structuredClone(DEMO.found);
    found.game_running = 'Quake II RTX';
    /** @type {any} */ (api)['/api/gpu-tune'] = () => found;
    const { page, problems, context } = await h.page({ width: 1280, height: 1000, api });
    await openCard(page, h.url);
    const tune = page.locator('cd-gpu-tune');
    await tune.locator('[data-role="save-first"]').waitFor({ timeout: 8000 });
    assert.equal(await text(tune.locator('[data-role="save-first"]')), 'Save your work first: the screen can go black or the PC restart during a search.');
    const start = tune.getByRole('button', { name: 'Start “Efficient”' });
    await start.click();
    const ask = page.getByRole('dialog');
    await ask.waitFor();
    assert.match(await ask.innerText(), /Quake II RTX is running/);
    await ask.getByRole('button', { name: 'Cancel' }).click();
    await ask.waitFor({ state: 'detached' });
    assert.deepEqual(sent, [], 'nothing started');
    await start.click();
    await page.getByRole('dialog').getByRole('button', { name: 'Start anyway' }).click();
    await soon(() => sent.length === 1);
    assert.deepEqual(sent[0], { method: 'POST', path: '/api/gpu-tune/start', body: { card: ID, goal: 'efficient' } });
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  test('a result that isn’t confirmed: why, Confirm first and Apply second; the search’s notes; saved values again; the start note dismissed', async () => {
    const { api, sent } = service('found');
    const found = structuredClone(DEMO.found);
    const rec = found.cards[0].latest[0];
    Object.assign(rec, { state: 'unconfirmed', confirmed: false, reason: 'stopped', passed: null,
      notes: ['The search stopped at core clock offset +300 MHz, as far as this search goes, with nothing failed: this card’s edge wasn’t reached, so it may have more room than the result uses.'] });
    found.cards[0].saved_left = { core_offset_mhz: 45 };
    found.start_note = 'A search for “Efficient” on Demo NVIDIA GPU was running when the computer stopped. Stock is back on the card.';
    /** @type {any} */ (api)['/api/gpu-tune'] = () => found;
    /** @type {any} */ (api)['POST /api/gpu-tune/start-note/dismiss'] = (/** @type {any} */ c) => { sent.push({ method: c.method, path: c.path, body: c.body }); found.start_note = null; return { dismissed: true }; };
    const { page, problems, context } = await h.page({ width: 1280, height: 1000, api });
    await openCard(page, h.url);
    const tune = page.locator('cd-gpu-tune');
    const goal = tune.locator('cd-card[data-goal="efficient"]');
    await goal.locator('[data-role="unconfirmed-why"]').waitFor({ timeout: 8000 });
    assert.equal(await text(goal.locator('[data-role="unconfirmed-why"]')), 'Not confirmed: Stopped.');
    // What that means, and the search's notes: behind the result's "?".
    await goal.getByRole('button', { name: 'About this result' }).click();
    const tip = page.locator('.tip .tip-body');
    assert.match(await text(tip), /These values held in the search’s short checks only\. Confirm them before you rely on them\./);
    assert.match(await text(tip.locator('[data-role="result-note"]')), /this card’s edge wasn’t reached/);
    await page.keyboard.press('Escape');
    await tip.waitFor({ state: 'detached' });
    // Confirm is the main button and comes first; Apply is the quiet one.
    const roles = await goal.locator('.gpu-goal-actions cd-button').evaluateAll((l) => l.map((b) => [b.getAttribute('data-role') ?? 'start', b.hasAttribute('primary'), b.hasAttribute('ghost')]));
    assert.deepEqual(roles.slice(0, 2), [['confirm-tune', true, false], ['apply-tune', false, true]]);
    await goal.getByRole('button', { name: 'Confirm the “Efficient” result again' }).click();
    await soon(() => sent.length === 1);
    assert.deepEqual(sent[0], { method: 'POST', path: '/api/gpu-tune/start', body: { card: ID, goal: 'efficient', confirm: rec.id } });
    // (The pretend service now says a search runs; back to the result.)
    /** @type {any} */ (api)['/api/gpu-tune'] = () => found;
    // The saved values the search left off the card go on again through the page.
    const saved = tune.locator('[data-role="saved-left"]');
    await saved.waitFor({ timeout: 8000 });
    await page.evaluate(() => localStorage.removeItem('candela.gpu.warned.clocks'));
    await saved.getByRole('button', { name: 'Apply the saved values again' }).click();
    const raise = page.locator('dialog[open]');
    await raise.waitFor();
    assert.match(await raise.innerText(), /Core clock offset: 0 MHz → \+?45 MHz/);
    await raise.locator('.dlg-foot button', { hasText: 'Apply to' }).click();
    await soon(() => sent.some((c) => c.method === 'PUT'));
    assert.deepEqual(/** @type {any} */ (sent.find((c) => c.method === 'PUT'))?.body, { core_offset_mhz: 45, confirm_s: 15 });
    await page.waitForFunction(() => /Keep these values\?/.test(document.querySelector('dialog[open]')?.textContent ?? ''), null, { timeout: 8000 });
    await page.keyboard.press('Escape');
    // The note about the search a crash ended goes when dismissed.
    await tune.locator('[data-role="dismiss-start-note"]').click();
    await soon(() => sent.some((c) => c.path === '/api/gpu-tune/start-note/dismiss'));
    await until(page, () => !document.querySelector('cd-gpu-tune [data-role="start-note"]'), undefined, 8000);
    assert.deepEqual(await unnamedControls(page), []);
    assert.deepEqual(real(problems), []);
    await context.close();
  });

  for (const [width, scheme] of /** @type {const} */ ([[1440, 'light'], [390, 'dark']])) {
    test(`${width} px, ${scheme}: the live side says what is on the card and where it came from; on trial; GPU to stock`, async () => {
      /** @type {{ method: string, path: string, body: unknown }[]} */
      const sent = [];
      const tuned = structuredClone(CARD);
      tuned.core_offset = { ...tuned.core_offset, current: 90, changed: true, saved: 90 };
      tuned.core_clock_max = { ...tuned.core_clock_max, current: 1950, changed: true, saved: 1950 };
      const state = { trial: false };
      const api = pretend({
        '/api/gpu': () => ({ gpus: [tuned], presets: {}, profile_presets: {}, apply_at_start: true, trials: state.trial ? { [ID]: { seconds_left: 12 } } : {} }),
        '/api/gpu-tune': DEMO.found,
        'POST /api/gpu/stock': (/** @type {any} */ c) => { sent.push({ method: c.method, path: c.path, body: c.body }); return { cards: [{ id: ID, name: 'Demo NVIDIA GPU', ok: true }] }; },
        [`POST ${PATH}/revert`]: (/** @type {any} */ c) => { sent.push({ method: c.method, path: c.path, body: c.body }); state.trial = false; return { gpu: CARD, results: [] }; },
      });
      const { page, problems, context } = await h.page({ width, height: 1000, scheme, api });
      await openCard(page, h.url, '');
      const strip = page.locator('[data-sec="applied"]');
      await until(page, () => /Efficient/.test(document.querySelector('[data-role="applied-source"]')?.textContent ?? ''), undefined, 8000);
      assert.equal(await text(strip.locator('[data-role="applied-source"]')), 'The “Efficient” tuning result.');
      assert.deepEqual(await strip.locator('[data-role="applied-values"] li').evaluateAll((l) => l.map((x) => /** @type {HTMLElement} */ (x).innerText.replace(/\s+/g, ' ').trim())),
        ['Core clock offset +90 MHz stock 0 MHz', 'Core clock limit 1,950 MHz stock no limit']);
      // What happens at start is behind the line's "?".
      await strip.getByRole('button', { name: 'About what is on the card' }).click();
      await until(page, () => !!document.querySelector('[data-role="applied-start"]'), undefined, 8000);
      assert.match(await text(page.locator('[data-role="applied-start"]')), /^Candela applies .* each time it starts\./);
      await page.keyboard.press('Escape');
      assert.equal(await text(page.locator('[data-role="card-state"]')), 'Tuned by Candela');
      // The goal it came from says so on Tune automatically, beside the live side.
      await until(page, () => !!document.querySelector('cd-card[data-goal="efficient"] [data-role="goal-on-card"]'), undefined, 8000);
      assert.equal(await strip.count(), 1, 'what is on the card stays beside the tab');

      // GPU to stock asks first, then puts every card back.
      await page.getByRole('button', { name: 'GPU to stock' }).click();
      const ask = page.locator('dialog[open]');
      await ask.waitFor();
      assert.match(await ask.innerText(), /Put every graphics card back to stock\?[\s\S]*Power limits and fans stay/);
      await ask.locator('.dlg-foot button', { hasText: 'GPU to stock' }).click();
      await soon(() => sent.length === 1);
      assert.deepEqual(sent[0], { method: 'POST', path: '/api/gpu/stock', body: null });

      // On trial: the notice and the live side say so ("Keep these values?" opens too).
      state.trial = true;
      await until(page, () => !!document.querySelector('cd-note[data-role="trial"]'), undefined, 8000);
      assert.match(await text(page.locator('cd-note[data-role="trial"]')), /^On trial\. These values go back by themselves in about \d+ s unless they are kept\./);
      assert.equal(await text(page.locator('[data-role="card-state"]')), 'On trial');
      assert.match(await text(strip.locator('[data-role="applied-source"]')), /^On trial: these values go back by themselves/);
      await page.waitForFunction(() => /Keep these values\?/.test(document.querySelector('dialog[open]')?.textContent ?? ''), null, { timeout: 8000 });
      await page.keyboard.press('Escape');
      await soon(() => sent.length === 2);
      assert.deepEqual(sent[1], { method: 'POST', path: `${PATH}/revert`, body: null });
      assert.deepEqual(await unnamedControls(page), []);
      assert.deepEqual(real(problems), []);
      await context.close();
    });
  }
});
